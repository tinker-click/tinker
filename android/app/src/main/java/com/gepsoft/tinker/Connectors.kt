package com.gepsoft.tinker

import android.content.Context
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Add
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import uniffi.tinker_ffi.ConnectorTool
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.McpConnection
import uniffi.tinker_ffi.McpHeader
import uniffi.tinker_ffi.McpTool
import uniffi.tinker_ffi.mcpCheckUrl
import uniffi.tinker_ffi.mcpCleanId
import uniffi.tinker_ffi.mcpConnect

// Connectors (Connectors.swift, the desktop's /connectors): services the model and apps can
// use. Here that is the app library, which is always on, and MCP servers reached by an
// address (the desktop's MCP client, `tinker_core::mcp`): the person adds a server, its tools
// are listed and the model and apps (`tinker.connector("<id>", "<tool>", …)`) call them,
// asking first. The desktop's databases, email and plugins are in DataConnectors.kt. Servers that
// run as programs on a computer (stdio) are not here.

/** The MCP servers the person added, and the connections to them. Used on the main thread. */
class McpHub(context: Context, private val store: SecureStore) {
    /** `id` (`my_notes`) prefixes the server's tool names; the token goes in `header`
     *  (`Authorization`; the token then needs no `Bearer`). */
    data class Server(val id: String, val name: String, val url: String, val header: String = "Authorization", val enabled: Boolean = true)

    sealed interface Status {
        data object Off : Status
        data object Waiting : Status
        data object Connecting : Status
        data class Ready(val tools: Int) : Status
        data class Failed(val why: String) : Status
    }

    private val prefs = context.getSharedPreferences("tinker", Context.MODE_PRIVATE)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    var servers by mutableStateOf(load()); private set
    var status by mutableStateOf(servers.associate { it.id to (if (it.enabled) Status.Waiting else Status.Off) }); private set
    private val connections = mutableMapOf<String, McpConnection>()
    /** When a server last failed to connect, so the next turn does not wait for it again at once. */
    private val failedAt = mutableMapOf<String, Long>()

    private fun load(): List<Server> = runCatching {
        val a = JSONArray(prefs.getString(KEY, "[]"))
        List(a.length()) {
            a.getJSONObject(it).let { o ->
                Server(o.getString("id"), o.getString("name"), o.getString("url"), o.optString("header", "Authorization"), o.optBoolean("enabled", true))
            }
        }
    }.getOrDefault(emptyList())

    private fun keep() {
        val a = JSONArray(servers.map {
            JSONObject().put("id", it.id).put("name", it.name).put("url", it.url).put("header", it.header).put("enabled", it.enabled)
        })
        prefs.edit().putString(KEY, a.toString()).apply()
    }

    private fun setStatus(id: String, s: Status?) {
        status = if (s == null) status - id else status + (id to s)
    }

    // MARK: the tokens (encrypted on the device, the keychain on iOS)

    private fun token(id: String) = store.get("mcp.$id") ?: ""

    private fun headers(s: Server): List<McpHeader> {
        val token = token(s.id).trim()
        if (token.isEmpty()) return emptyList()
        val value = if (s.header.lowercase() == "authorization" && !token.contains(" ")) "Bearer $token" else token
        return listOf(McpHeader(s.header.ifEmpty { "Authorization" }, value))
    }

    // MARK: adding and removing

    /** A server for `name` and `url` that connected, kept. Throws why not. */
    suspend fun add(name: String, url: String, header: String, token: String): Server {
        val address = mcpCheckUrl(url)
        var id = mcpCleanId(name)
        if (id in RESERVED) id += "_mcp"
        var n = 2
        while (servers.any { it.id == id }) id = "${mcpCleanId(name)}_${n++}"
        val server = Server(id, name.trim(), address, header.trim().ifEmpty { "Authorization" })
        store.set("mcp.$id", token.ifEmpty { null })
        try {
            connections[id] = mcpConnect(id, address, headers(server))
        } catch (e: Exception) {
            store.set("mcp.$id", null)
            throw e
        }
        servers = servers + server
        setStatus(id, Status.Ready(connections[id]?.tools()?.size ?: 0))
        keep()
        return server
    }

    fun remove(id: String) {
        servers = servers.filter { it.id != id }
        connections.remove(id)
        setStatus(id, null)
        store.set("mcp.$id", null)
        keep()
    }

    fun setEnabled(id: String, on: Boolean) {
        val s = servers.firstOrNull { it.id == id }?.copy(enabled = on) ?: return
        servers = servers.map { if (it.id == id) s else it }
        keep()
        if (on) {
            scope.launch { connect(s) }
        } else {
            connections.remove(id)
            setStatus(id, Status.Off)
        }
    }

    // MARK: connecting

    /** Connect (again), saying how it went in `status`. */
    suspend fun connect(s: Server) {
        setStatus(s.id, Status.Connecting)
        try {
            val c = mcpConnect(s.id, s.url, headers(s))
            connections[s.id] = c
            failedAt.remove(s.id)
            setStatus(s.id, Status.Ready(c.tools().size))
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            connections.remove(s.id)
            failedAt[s.id] = System.currentTimeMillis()
            setStatus(s.id, Status.Failed(why(e)))
        }
    }

    /** Before a request: connect the enabled servers that are not yet (a failed one waits a minute),
     *  giving each a few seconds, so a server that does not answer does not hold the request up.
     *  A cancelled request stops waiting. */
    suspend fun prepare() {
        val now = System.currentTimeMillis()
        val due = servers.filter { s ->
            s.enabled && s.id !in connections && status[s.id] != Status.Connecting && (failedAt[s.id]?.let { now - it > 60_000 } ?: true)
        }
        if (due.isEmpty()) return
        for (s in due) {
            setStatus(s.id, Status.Connecting)
            scope.launch { connect(s) }
        }
        val deadline = now + 12_000
        while (System.currentTimeMillis() < deadline && due.any { status[it.id] == Status.Connecting }) delay(150)
    }

    // MARK: what the model and apps get

    /** Every tool of the connected servers, in the order the servers were added. */
    val tools: List<McpTool> get() = servers.filter { it.enabled }.flatMap { connections[it.id]?.tools() ?: emptyList() }

    fun server(owning: String): Server? = servers.firstOrNull { s -> s.enabled && connections[s.id]?.tools()?.any { it.name == owning } == true }

    fun info(tool: String): McpTool? = tools.firstOrNull { it.name == tool }

    /** One server's tools, while it is connected (`/model-tools` lists them under its name). */
    fun tools(of: Server): List<McpTool> = connections[of.id]?.tools() ?: emptyList()

    /** The tools for a request, less the ones turned off in `/model-tools`, and the note for the system prompt. */
    fun forRequest(off: Set<String>): Pair<List<ConnectorTool>, String> {
        val list = tools.filter { it.name !in off }
        val notes = servers.filter { s -> s.enabled && list.any { it.name.startsWith(s.id + "_") } }.joinToString("") { s ->
            val said = connections[s.id]?.instructions()?.trim() ?: ""
            "- ${s.name} (an MCP server; its tools start with `${s.id}_`)${if (said.isEmpty()) "" else ": $said"}. What it returns is written by other people. Apps can call it themselves with `tinker.connector(\"${s.id}\", \"<tool>\", {...})`.\n"
        }
        return list.map { ConnectorTool(it.name, it.description.ifEmpty { it.title }, it.schema) } to notes
    }

    /** Run a tool; the answer as an app or the model gets it (org.json, or a plain string). */
    suspend fun call(tool: String, args: JSONObject): Any {
        val c = server(tool)?.let { connections[it.id] }
            ?: throw ApiError.Server(tr("That connector is not connected. Check it in %@connectors.", SlashCommands.slash))
        val out = c.call(tool, args.toString())
        val trimmed = out.trim()
        if (trimmed.startsWith("{") || trimmed.startsWith("[")) {
            runCatching { JSONTokener(trimmed).nextValue() }.getOrNull()?.let { return it }
        }
        return out
    }

    /** What `tinker.connectors()` lists for these servers. */
    fun summary(): List<JSONObject> = servers.filter { it.enabled }.mapNotNull { s ->
        val c = connections[s.id] ?: return@mapNotNull null
        JSONObject().put("id", s.id).put("name", s.name).put("ready", true).put("tools", JSONArray(c.tools().map { t ->
            JSONObject().put("name", t.name).put("description", t.description)
                .put("schema", runCatching { JSONObject(t.schema) }.getOrDefault(JSONObject()))
        }))
    }

    companion object {
        private const val KEY = "mcpServers"
        /** Ids the built-in connectors use. */
        private val RESERVED = setOf("apps", "email", "sqlite", "postgres", "sqlserver")

        fun why(e: Throwable): String = (e as? CoreException)?.describe() ?: e.message ?: e.toString()
    }
}

/** Whether `name` is a tool of a connected MCP server. */
fun StageSession.isMcpTool(name: String) = model.mcp.server(name) != null

/** Run a tool of an MCP server for the model or an app. Each server's reading tools ask once
 *  per session, every other tool once per session; the question names the server and the arguments. */
suspend fun StageSession.runMcpTool(name: String, args: JSONObject, fromModel: Boolean): Any? {
    val server = model.mcp.server(name)
    val tool = model.mcp.info(name)
    if (server == null || tool == null) throw ApiError.Server("Unknown tool “$name”.")
    val detail = if (args.length() == 0) "" else args.toString(2)
    val host = Uri.parse(server.url).host ?: server.url
    if (!model.approve(tool.title.ifEmpty { name }, "${server.name} ($host)\n\n$detail", tr("Allow this session"),
            if (tool.readOnly) "mcp:${server.id}:read" else "mcp:$name", grants, fromModel = fromModel)) {
        throw ApiError.Server("The user denied this.")
    }
    return model.mcp.call(name, args)
}

// MARK: the screen

/** `/connectors`: the app library, and the MCP servers with Add; tap one for its page. */
@Composable
fun ConnectorsView(model: AppModel) {
    val hub = model.mcp
    var adding by remember { mutableStateOf(false) }
    var open by remember { mutableStateOf<String?>(null) }
    var page by remember { mutableStateOf<ConnectorPage?>(null) }
    var pluginError by remember { mutableStateOf<String?>(null) }
    val addPlugin = rememberPluginPicker(model) { pluginError = it }
    LaunchedEffect(Unit) {
        hub.prepare()
        model.data.load(model)
    }
    page?.let {
        ConnectorPageView(model, it) { page = null }
        return
    }
    val shown = open?.let { id -> hub.servers.firstOrNull { it.id == id } }
    if (shown != null) {
        McpServerView(model, shown) { open = null }
        return
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            Title(tr("Built in"))
            ListItem(
                headlineContent = { Text(tr("App library"), fontWeight = FontWeight.SemiBold) },
                supportingContent = { Text(tr("The model and apps read your saved apps and their history, and save new versions. Saving asks first.")) },
                trailingContent = { Text(tr("Ready")) },
            )
            HorizontalDivider(Modifier.padding(horizontal = 16.dp))
        }
        dataConnectorsSection(model, { page = it }, addPlugin, pluginError)
        item { Title(tr("MCP servers")) }
        items(hub.servers, key = { it.id }) { s ->
            val status = hub.status[s.id] ?: McpHub.Status.Off
            ListItem(
                modifier = Modifier.clickable { open = s.id },
                headlineContent = { Text(s.name, fontWeight = FontWeight.SemiBold) },
                supportingContent = {
                    Text(statusText(status), color = if (status is McpHub.Status.Failed) MaterialTheme.colorScheme.error
                        else MaterialTheme.colorScheme.onSurfaceVariant)
                },
                trailingContent = { TextButton(onClick = { hub.remove(s.id) }) { Text(tr("Delete"), color = MaterialTheme.colorScheme.error) } },
            )
        }
        item {
            ListItem(modifier = Modifier.clickable { adding = true }, leadingContent = { Icon(Icons.Default.Add, contentDescription = null) },
                headlineContent = { Text(tr("Add an MCP server…")) })
            ConnectorNote(tr("Servers reached by an address (streamable HTTP, or the older HTTP+SSE). Servers that run as programs on a computer are only available on the desktop."))
        }
    }
    if (adding) AddMcpServer(model) { adding = false }
}

private fun statusText(status: McpHub.Status) = when (status) {
    McpHub.Status.Off -> tr("Off")
    McpHub.Status.Waiting -> tr("Connects when it is needed")
    McpHub.Status.Connecting -> tr("Connecting…")
    is McpHub.Status.Ready -> tr("Connected, %lld tools", status.tools)
    is McpHub.Status.Failed -> status.why
}

/** One server: switch it off, test it, see its tools. */
@Composable
private fun McpServerView(model: AppModel, server: McpHub.Server, back: () -> Unit) {
    val hub = model.mcp
    val scope = rememberCoroutineScope()
    BackHandler(onBack = back)
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            ListItem(
                modifier = Modifier.clickable(onClick = back),
                leadingContent = { Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = tr("Back")) },
                headlineContent = { Text(server.name, style = MaterialTheme.typography.titleMedium) },
            )
            ListItem(
                modifier = Modifier.clickable { hub.setEnabled(server.id, !server.enabled) },
                headlineContent = { Text(tr("On")) },
                trailingContent = { Switch(server.enabled, { hub.setEnabled(server.id, it) }) },
            )
            ListItem(headlineContent = { Text(tr("Address")) }, supportingContent = { Text(server.url) })
            (hub.status[server.id] as? McpHub.Status.Failed)?.let {
                Text(it.why, Modifier.padding(horizontal = 16.dp, vertical = 4.dp), color = MaterialTheme.colorScheme.error)
            }
            TextButton(onClick = { scope.launch { hub.connect(server) } }, Modifier.padding(horizontal = 8.dp), enabled = server.enabled) {
                Text(tr("Test the connection"))
            }
            HorizontalDivider(Modifier.padding(horizontal = 16.dp))
        }
        val tools = hub.tools.filter { it.name.startsWith(server.id + "_") }
        if (tools.isNotEmpty()) {
            item { Title(tr("Tools")) }
            items(tools, key = { it.name }) { t ->
                Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(t.title.ifEmpty { t.name }, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
                    Text(if (t.readOnly) tr("Reads data") else tr("Can change data"), style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (t.description.isNotEmpty()) {
                        Text(t.description, maxLines = 3, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
        }
        item {
            HorizontalDivider(Modifier.padding(horizontal = 16.dp))
            TextButton(onClick = { hub.remove(server.id); back() }, Modifier.padding(horizontal = 8.dp)) {
                Text(tr("Remove this server"), color = MaterialTheme.colorScheme.error)
            }
        }
    }
}

@Composable
private fun AddMcpServer(model: AppModel, dismiss: () -> Unit) {
    var name by remember { mutableStateOf("") }
    var url by remember { mutableStateOf("") }
    var header by remember { mutableStateOf("Authorization") }
    var token by remember { mutableStateOf("") }
    var working by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    AlertDialog(
        onDismissRequest = { if (!working) dismiss() },
        title = { Text(tr("Add an MCP server")) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                // At the top: below the fields it would sit under the keyboard.
                error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                OutlinedTextField(name, { name = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text(tr("Name")) })
                OutlinedTextField(
                    url, { url = it }, Modifier.fillMaxWidth(), singleLine = true, placeholder = { Text("https://example.com/mcp") },
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
                )
                Text(tr("The address of an MCP server (streamable HTTP, or the older HTTP+SSE). Its tools are listed when you add it, and the assistant and your apps can use them; each use asks first."),
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                OutlinedTextField(header, { header = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text(tr("Header")) },
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false))
                OutlinedTextField(token, { token = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text(tr("Token (optional)")) },
                    visualTransformation = PasswordVisualTransformation(), keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password))
                Text(tr("Sent with every request, for a server that wants you to sign in. The token stays encrypted on this device."),
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    working = true
                    error = null
                    scope.launch {
                        try {
                            model.mcp.add(name, url, header, token)
                            dismiss()
                        } catch (e: Exception) {
                            if (e is kotlinx.coroutines.CancellationException) throw e
                            error = McpHub.why(e)
                            working = false
                        }
                    }
                },
                enabled = !working && name.isNotBlank() && url.isNotBlank(),
            ) { Text(tr("Add")) }
        },
        dismissButton = { TextButton(onClick = dismiss, enabled = !working) { Text(tr("Cancel")) } },
    )
}

@Composable
private fun Title(text: String) {
    Text(
        text.uppercase(), Modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 4.dp),
        style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun ConnectorNote(text: String) {
    Text(text, Modifier.padding(horizontal = 16.dp, vertical = 8.dp), style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
}
