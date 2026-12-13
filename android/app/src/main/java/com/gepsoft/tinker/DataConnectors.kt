package com.gepsoft.tinker

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.foundation.background
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.Alignment
import uniffi.tinker_ffi.LogEntryView
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import uniffi.tinker_ffi.ConnectorField
import uniffi.tinker_ffi.ConnectorInfo
import uniffi.tinker_ffi.ConnectorTool
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.DecodedValues
import uniffi.tinker_ffi.ModelSettings
import uniffi.tinker_ffi.StoredValue
import uniffi.tinker_ffi.connectorCall
import uniffi.tinker_ffi.connectorDecode
import uniffi.tinker_ffi.connectorDescribe
import uniffi.tinker_ffi.connectorEncode
import uniffi.tinker_ffi.connectorList
import uniffi.tinker_ffi.connectorNeedsNoApproval
import uniffi.tinker_ffi.connectorNotSetUpLine
import uniffi.tinker_ffi.connectorPromptLine
import uniffi.tinker_ffi.connectorTest
import uniffi.tinker_ffi.connectorsSetFolders
import uniffi.tinker_ffi.pluginsScan
import uniffi.tinker_ffi.privacyConnectors
import uniffi.tinker_ffi.privacyIsRemote
import uniffi.tinker_ffi.privacyMode
import java.io.File
import java.util.UUID

// The desktop's connectors on Android (`/connectors`; ffi/src/connectors.rs; DataConnectors.swift):
// SQLite, Postgres and SQL Server databases, email (IMAP and SMTP) and an organization's plugins
// (`connector.toml`). Their settings are kept in the library as the desktop keeps them (so they
// follow the account), secrets sealed by the vault (Security.kt). A database's privacy setting
// decides what the model sees of its data (ffi/src/privacy.rs); `/privacy-log` shows what was sent.

class ConnectorStore(private val context: Context) {
    data class State(
        val id: String,
        val enabled: Boolean?,
        val values: List<StoredValue>,
        /** The manifest hash a plugin was approved for. */
        val approval: String?,
    )

    var infos by mutableStateOf<List<ConnectorInfo>>(emptyList()); private set
    var states by mutableStateOf<Map<String, State>>(emptyMap()); private set
    /** What was wrong with the files in the plugins folder that are not plugins. */
    var pluginProblems by mutableStateOf<List<String>>(emptyList()); private set

    /** Where plugins are kept: a folder each, holding its `connector.toml`. */
    val pluginsFolder get() = File(context.filesDir, "Connectors")

    /** Where paths in the SQLite connector's settings start: Tinker's own folder in the device's storage. */
    private val home get() = context.getExternalFilesDir(null) ?: context.filesDir

    init { setUp() }

    /** The folders the SQLite connector uses, and the plugins there are. */
    fun setUp() {
        // "Create database" writes to the Databases folder.
        connectorsSetFolders(home.path, Databases.folder(context).path)
        pluginsFolder.mkdirs()
        pluginProblems = pluginsScan(pluginsFolder.path)
        infos = connectorList()
    }

    // MARK: the library's rows

    suspend fun states(model: AppModel): List<State> {
        val list = model.call { it.rpcJson("connector_states") } as? JSONArray ?: JSONArray()
        return (0 until list.length()).mapNotNull { i ->
            val s = list.optJSONObject(i) ?: return@mapNotNull null
            val id = s.optString("id").ifEmpty { return@mapNotNull null }
            val raw = s.optJSONArray("values") ?: JSONArray()
            val rows = (0 until raw.length()).mapNotNull { j ->
                val r = raw.optJSONArray(j) ?: return@mapNotNull null
                if (r.length() != 3) return@mapNotNull null
                val secret = when (val v = r.opt(2)) {
                    is Boolean -> v
                    is Number -> v.toInt() == 1
                    else -> false
                }
                StoredValue(r.optString(0), r.optString(1), secret)
            }
            State(id, if (s.isNull("enabled") || !s.has("enabled")) null else s.optBoolean("enabled"), rows,
                if (s.isNull("approval")) null else s.optString("approval").ifEmpty { null })
        }
    }

    suspend fun load(model: AppModel) {
        setUp()
        val list = runCatching { states(model) }.getOrNull() ?: return
        states = list.associateBy { it.id }
    }

    fun clear() { states = emptyMap() }

    suspend fun write(model: AppModel, id: String, rows: List<StoredValue>) {
        val raw = JSONArray(rows.map { JSONArray().put(it.key).put(it.value).put(it.secret) })
        model.call { it.rpcJson("set_connector_values", id, raw) }
    }

    // MARK: what a connector is now

    fun info(id: String) = infos.firstOrNull { it.id == id }

    /** The connector that has `tool`. */
    fun owner(tool: String) = infos.firstOrNull { i -> i.tools.any { it.name == tool } }

    fun approved(info: ConnectorInfo) = info.plugin?.let { states[info.id]?.approval == it.hash } ?: true

    fun decoded(id: String, key: String?): DecodedValues? =
        runCatching { connectorDecode(id, states[id]?.values ?: emptyList(), key) }.getOrNull()

    /** The settings a ready connector is used with (JSON); null while it is off, not set up, or locked. */
    fun values(id: String, key: String?): String? {
        val info = info(id) ?: return null
        if (states[id]?.enabled != true || !approved(info)) return null
        val d = decoded(id, key) ?: return null
        if (d.missing.isNotEmpty()) return null
        if (id != "sqlite") return d.values
        // The databases made in the app (Create database, a turn's spreadsheets) are the SQLite connector's too.
        val values = runCatching { JSONObject(d.values) }.getOrNull() ?: return d.values
        val made = listOf(Databases.folder(context), Tabular.attachedFolder(context)).flatMap { dir ->
            (dir.listFiles() ?: emptyArray()).filter { it.isFile && it.extension.lowercase() == "sqlite" }.map { it.path }
        }
        values.put("paths", (listOf(values.optString("paths")) + made).filter { it.isNotBlank() }.joinToString("; "))
        return values.toString()
    }

    /** The SQLite connector's database files (the desktop's `configured_paths`): those its settings name
     *  (relative ones start in Tinker's own folder), and the ones made in the app (Create database, a turn's spreadsheets). */
    fun sqlitePaths(key: String?): List<String> {
        val named = decoded("sqlite", key)?.let { d -> runCatching { JSONObject(d.values).optString("paths") }.getOrNull() }.orEmpty()
            .split(';').map { it.trim() }.filter { it.isNotEmpty() }
            .map { p -> File(p).let { if (it.isAbsolute) it else File(home, p) }.path }
        val made = listOf(Databases.folder(context), Tabular.attachedFolder(context)).flatMap { dir ->
            (dir.listFiles() ?: emptyArray()).filter { it.isFile && it.extension.lowercase() == "sqlite" }.map { it.path }
        }
        return named + made.filter { it !in named }
    }

    /** Whether the full SQLite connector is set up (then it answers the `sqlite_*` tools). */
    fun sqliteReady(key: String?) = values("sqlite", key) != null

    /** Privacy is on for a database the model can use. */
    fun privacyOn(key: String?) = privacyConnectors().any { id -> values(id, key)?.let { privacyMode(it) != "off" } ?: false }

    /** The tools of the ready connectors for a request, less the ones turned off, and their lines
     *  for the system prompt (the others say how to set them up). */
    fun forRequest(off: Set<String>, key: String?): Pair<List<ConnectorTool>, String> {
        val tools = mutableListOf<ConnectorTool>()
        val notes = StringBuilder()
        for (info in infos) {
            val values = values(info.id, key)
            if (values == null) {
                notes.append(connectorNotSetUpLine(info.id))
                continue
            }
            notes.append(connectorPromptLine(info.id, values))
            tools += info.tools.filter { it.name !in off }.map { ConnectorTool(it.name, it.description, it.schema) }
        }
        return tools to notes.toString()
    }

    /** What `tinker.connectors()` lists for them: never any values. */
    fun summary(key: String?): List<JSONObject> = infos.map { info ->
        JSONObject().put("id", info.id).put("name", info.name).put("ready", values(info.id, key) != null)
            .put("tools", JSONArray(info.tools.map { t ->
                JSONObject().put("name", t.name).put("description", t.description)
                    .put("schema", runCatching { JSONObject(t.schema) }.getOrDefault(JSONObject()))
            }))
    }

    // MARK: changes

    /** Save what the form gave: a blank secret keeps the stored one. */
    suspend fun save(model: AppModel, id: String, input: Map<String, String>, enabled: Boolean) {
        val current = decoded(id, model.vault.key)?.values ?: "{}"
        val rows = try {
            connectorEncode(id, JSONObject(input).toString(), current, model.vault.key)
        } catch (e: CoreException) {
            throw ApiError.Server(e.describe())
        }
        write(model, id, rows)
        model.call { it.rpcJson("set_connector_enabled", id, enabled) }
        load(model)
    }

    suspend fun remove(model: AppModel, id: String) {
        runCatching { model.call { it.rpcJson("delete_connector", id) } }
        load(model)
    }

    suspend fun approve(model: AppModel, id: String, hash: String) {
        runCatching { model.call { it.rpcJson("set_plugin_approval", id, hash) } }
        load(model)
    }

    /** Add a plugin from a `connector.toml` picked on the device: it goes in a folder of its own. */
    suspend fun addPlugin(model: AppModel, uri: Uri) {
        val (data, fileName) = withContext(Dispatchers.IO) {
            val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                ?: throw ApiError.Server(tr("Could not read the file."))
            bytes to displayName(uri)
        }
        if (data.size > 128 * 1024) throw ApiError.Server(tr("That file is too large to be a connector."))
        val stem = fileName.substringBeforeLast('.').replace("/", "-")
        val name = if (stem.isEmpty() || stem == "connector") UUID.randomUUID().toString() else stem
        val folder = File(pluginsFolder, name)
        withContext(Dispatchers.IO) {
            folder.mkdirs()
            File(folder, "connector.toml").writeBytes(data)
        }
        load(model)
        pluginProblems.firstOrNull { it.contains(folder.name) }?.let { problem ->
            folder.deleteRecursively()
            setUp()
            throw ApiError.Server(problem)
        }
    }

    /** Take a plugin away: its file and its saved settings. */
    suspend fun removePlugin(model: AppModel, info: ConnectorInfo) {
        info.plugin?.path?.let { path ->
            val file = File(path)
            (if (file.name == "connector.toml") file.parentFile else file)?.deleteRecursively()
        }
        remove(model, info.id)
    }

    private fun displayName(uri: Uri): String = runCatching {
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0) else null
        }
    }.getOrNull() ?: uri.lastPathSegment?.substringAfterLast('/') ?: ""
}

// MARK: running the tools

fun StageSession.isDataTool(name: String): Boolean =
    model.data.owner(name) != null && (!Tabular.isTool(name) || model.data.sqliteReady(model.vault.key))

/** Run a connector's tool for the model or an app. Reads ask once a session, changes once a
 *  session for each tool, and sending something asks every time with what is sent. With a
 *  database's privacy on, the model gets its answer masked (apps get the real data). */
suspend fun StageSession.runDataTool(name: String, args: JSONObject, fromModel: Boolean): Any? {
    val data = model.data
    val info = data.owner(name)
    val tool = info?.tools?.firstOrNull { it.name == name }
    if (info == null || tool == null) throw ApiError.Server("Unknown tool “$name”.")
    if (model.vault.locked) throw ApiError.Server(tr("The vault is locked. Unlock it in %@security.", SlashCommands.slash))
    val values = data.values(info.id, model.vault.key)
        ?: throw ApiError.Server("The ${info.name} connector is not set up. Ask the user to set it up in ${SlashCommands.slash}connectors.")
    try {
        var input = args.toString()
        val database = info.id in privacyConnectors()
        // A placeholder the model saw stands for a real value here.
        if (database) input = model.privacy.detokenize(input)
        if (!connectorNeedsNoApproval(info.id, name, values, input)) {
            val key = when (tool.access) {
                "read" -> "connector:${info.id}:read"
                "change" -> "connector:$name"
                else -> "connector:$name:${UUID.randomUUID()}"
            }
            if (!model.approve(tool.title.ifEmpty { name }, connectorDescribe(info.id, name, input),
                    if (tool.access == "send") "" else tr("Allow this session"), key, grants, fromModel = fromModel)) {
                throw ApiError.Server("The user denied this.")
            }
        }
        var out = connectorCall(info.id, name, values, input)
        if (fromModel && database) out = model.privacy.modelResult(info.id, name, values, input, out)
        val trimmed = out.trim()
        if (trimmed.startsWith("{") || trimmed.startsWith("[") || trimmed.startsWith("\"")) {
            runCatching { JSONTokener(trimmed).nextValue() }.getOrNull()?.let { return it }
        }
        return out
    } catch (e: CoreException) {
        throw ApiError.Server(e.describe())
    }
}

/** Text going to a model elsewhere while a database's privacy is on goes through the
 *  scrubber, and into the privacy log (`kind`: `request`, `tool`, `app`, `chat` or `name`).
 *  `clarifier`: the prompt clarifier sees it too, so a clarifier elsewhere has it scrubbed
 *  even when the model runs on this device (as the desktop's turn, `guards_endpoint`). */
fun AppModel.guarded(text: String, kind: String, source: String, settings: ModelSettings, clarifier: Boolean = false): String {
    val model = guards(settings)
    // Worked out every time, so the clarifier's questions are logged as they should be (`clarifierGuarded`).
    val toClarifier = clarifierGuarded
    if (!model && !(clarifier && toClarifier)) return text
    val masked = try { privacy.scrub(text) } catch (e: CoreException) { throw ApiError.Server(e.describe()) }
    if (model) privacy.record(0UL, kind, source, "${settings.provider}/${settings.model}", masked)
    return masked
}

/** Does text for this model go through the scrubber (a database's privacy on, the model elsewhere)? */
fun AppModel.guards(settings: ModelSettings): Boolean {
    val base = settings.baseUrl.ifEmpty { config.info(settings.provider)?.defaultBaseUrl ?: "" }
    return data.privacyOn(vault.key) && privacyIsRemote(base)
}

/** `text` scrubbed for this model when it is guarded (`guards`), as it is otherwise; throws
 *  when the placeholders can't be opened, so nothing is sent. Not logged: the caller says what to log. */
fun AppModel.scrubbedFor(settings: ModelSettings, text: String): String =
    if (guards(settings)) scrub(text) else text

/** Through the scrubber, its refusal as an error the screen can show. */
fun AppModel.scrub(text: String): String =
    try { privacy.scrub(text) } catch (e: CoreException) { throw ApiError.Server(e.describe()) }

/** Does text for the prompt clarifier go through the scrubber (a database's privacy on, the clarifier elsewhere)?
 *  The engine is told each time, so its questions then go in the privacy log too (as on the desktop):
 *  work this out before every question to the clarifier. */
val AppModel.clarifierGuarded: Boolean
    get() {
        val c = clarifier
        val on = c != null && data.privacyOn(vault.key) && privacyIsRemote(c.endpoint())
        privacy.setClarifierGuarded(on)
        return on
    }

/** `text` as the prompt clarifier may see it: scrubbed when it is guarded, null when it
 *  can't be (then the clarifier is not asked). */
fun AppModel.forClarifier(text: String): String? =
    if (clarifierGuarded) runCatching { privacy.scrub(text) }.getOrNull() else text

/** What the model wrote, its placeholders back to the real values (for the screen only).
 *  Text with no placeholder, or a device that never made one, comes back as it is. */
fun AppModel.revealed(text: String): String = privacy.reverse(text)

/** For an app page the model wrote placeholders into: the script that shows their real
 *  values on screen (`reveal.js`); the page as kept keeps the placeholders. */
fun AppModel.revealScript(html: String): String? = privacy.revealScript(html)

// MARK: the screens

/** The connectors' rows in `/connectors`; `open` shows a page (a connector's form, the vault, the privacy log). */
fun LazyListScope.dataConnectorsSection(model: AppModel, open: (ConnectorPage) -> Unit, addPlugin: () -> Unit, error: String?) {
    val data = model.data
    item {
        ConnectorsTitle(tr("Databases, email and plugins"))
        if (model.vault.locked) {
            ListItem(
                modifier = Modifier.clickable { open(ConnectorPage.Security) },
                leadingContent = { Icon(Icons.Default.Lock, contentDescription = null, tint = Warning) },
                headlineContent = { Text(tr("The vault is locked: unlock it to use the connectors"), color = Warning) },
            )
        }
    }
    items(data.infos, key = { "data-${it.id}" }) { info ->
        ListItem(
            modifier = Modifier.clickable { open(ConnectorPage.Form(info.id)) },
            headlineContent = { Text(info.name, fontWeight = FontWeight.SemiBold) },
            supportingContent = { Text(status(model, info), color = MaterialTheme.colorScheme.onSurfaceVariant) },
        )
    }
    item {
        ListItem(modifier = Modifier.clickable(onClick = addPlugin), leadingContent = { Icon(Icons.Default.Add, contentDescription = null) },
            headlineContent = { Text(tr("Add a plugin…")) })
        error?.let { Text(it, Modifier.padding(horizontal = 16.dp), color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
        for (p in data.pluginProblems) {
            Text(p, Modifier.padding(horizontal = 16.dp, vertical = 2.dp), color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
        }
        ListItem(modifier = Modifier.clickable { open(ConnectorPage.PrivacyLog) }, headlineContent = { Text(tr("Privacy log")) })
        ConnectorsFooter(tr("Their settings are kept in your library, passwords sealed by the vault (%@security). A plugin is a connector.toml file your organization gives you.", SlashCommands.slash))
        HorizontalDivider(Modifier.padding(horizontal = 16.dp))
    }
}

/** A page of `/connectors` beyond the list. */
sealed interface ConnectorPage {
    data class Form(val id: String) : ConnectorPage
    data object Security : ConnectorPage
    data object PrivacyLog : ConnectorPage
}

/** One of those pages, with a way back. */
@Composable
fun ConnectorPageView(model: AppModel, page: ConnectorPage, back: () -> Unit) {
    BackHandler(onBack = back)
    Column(Modifier.fillMaxSize()) {
        val title = when (page) {
            is ConnectorPage.Form -> model.data.info(page.id)?.name ?: ""
            ConnectorPage.Security -> tr("Security")
            ConnectorPage.PrivacyLog -> tr("Privacy log")
        }
        ListItem(
            modifier = Modifier.clickable(onClick = back),
            leadingContent = { Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = tr("Back")) },
            headlineContent = { Text(title, style = MaterialTheme.typography.titleMedium) },
        )
        when (page) {
            is ConnectorPage.Form -> ConnectorForm(model, page.id, back)
            ConnectorPage.Security -> SecurityView(model)
            ConnectorPage.PrivacyLog -> PrivacyLogView(model)
        }
    }
}

/** A `connector.toml` from the device's files, for Add a plugin. */
@Composable
fun rememberPluginPicker(model: AppModel, failed: (String?) -> Unit): () -> Unit {
    val scope = rememberCoroutineScope()
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) scope.launch {
            try { model.data.addPlugin(model, uri); failed(null) } catch (e: ApiError) { failed(e.message) }
        }
    }
    return { pick.launch(arrayOf("application/toml", "text/plain", "application/octet-stream", "*/*")) }
}

private val Warning = Color(0xFFE08A00)

private fun status(model: AppModel, info: ConnectorInfo): String {
    val data = model.data
    if (!data.approved(info)) return tr("Needs your approval")
    val on = data.states[info.id]?.enabled ?: return tr("Not set up")
    if (!on) return tr("Off")
    val values = data.values(info.id, model.vault.key) ?: return tr("Needs attention")
    if (info.id !in privacyConnectors()) return tr("On")
    val mode = privacyMode(values)
    return if (mode == "off") tr("On") else tr("On, privacy: %@", mode)
}

/** One connector's settings, its approval (a plugin), Test and Remove. */
@Composable
private fun ConnectorForm(model: AppModel, id: String, back: () -> Unit) {
    val data = model.data
    val info = data.info(id) ?: return
    val scope = rememberCoroutineScope()
    var input by remember(id) { mutableStateOf<Map<String, String>>(emptyMap()) }
    var enabled by remember(id) { mutableStateOf(true) }
    var working by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<String?>(null) }
    var failed by remember { mutableStateOf(false) }
    var unreadable by remember { mutableStateOf<List<String>>(emptyList()) }
    fun fill() {
        enabled = data.states[id]?.enabled ?: true
        val decoded = data.decoded(id, model.vault.key)
        unreadable = decoded?.unreadable ?: emptyList()
        val values = decoded?.let { runCatching { JSONObject(it.values) }.getOrNull() } ?: JSONObject()
        // Secrets are never shown: an empty one keeps what is stored.
        input = info.fields.associate { f -> f.key to if (f.kind == "password") "" else values.optString(f.key, f.defaultValue) }
    }
    LaunchedEffect(id, model.vault.key) { fill() }

    Column(
        Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(info.description, style = MaterialTheme.typography.bodyMedium)
        val plugin = info.plugin
        if (plugin != null && !data.approved(info)) {
            ConnectorsTitle(tr("Approve it first"))
            Labeled(tr("Publisher"), plugin.publisher)
            Labeled(tr("Version"), plugin.version)
            Labeled(tr("May call"), plugin.hosts.joinToString(", "))
            for (t in info.tools) Text("${t.name} (${t.access})", fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
            Button(onClick = { scope.launch { data.approve(model, id, plugin.hash) } }) { Text(tr("Approve this plugin")) }
            Footer(tr("A plugin calls only the hosts it lists. A changed file has to be approved again."))
            return@Column
        }
        if (model.vault.locked) {
            Text(tr("The vault is locked. Unlock it in %@security to see and change these settings.", SlashCommands.slash), color = Warning)
        }
        if (unreadable.isNotEmpty()) {
            Text(tr("%@ was saved on another device and can't be opened here. Enter it again, or set a password in %@security on both devices so they share their secrets.",
                unreadable.joinToString(", "), SlashCommands.slash), color = Warning, style = MaterialTheme.typography.bodyMedium)
        }
        Row(Modifier.fillMaxWidth().clickable { enabled = !enabled }, horizontalArrangement = Arrangement.SpaceBetween) {
            Text(tr("On"), Modifier.padding(vertical = 12.dp))
            Switch(enabled, { enabled = it })
        }
        for (f in info.fields) {
            Field(f, input[f.key] ?: "", stored = data.states[id]?.values?.any { it.key == f.key } == true) { input = input + (f.key to it) }
        }
        message?.let { Text(it, color = if (failed) MaterialTheme.colorScheme.error else Color(0xFF2E7D32), style = MaterialTheme.typography.bodyMedium) }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(enabled = !working && !model.vault.locked, onClick = {
                working = true
                scope.launch {
                    try {
                        data.save(model, id, input, enabled)
                        message = tr("Saved.")
                        failed = false
                        fill()
                    } catch (e: ApiError) {
                        message = e.message
                        failed = true
                    } finally {
                        working = false
                    }
                }
            }) { Text(tr("Save")) }
            OutlinedButton(enabled = !working && data.states[id] != null, onClick = {
                working = true
                scope.launch {
                    try {
                        val d = data.decoded(id, model.vault.key) ?: throw ApiError.Server(tr("Save the settings first."))
                        message = connectorTest(id, d.values)
                        failed = false
                    } catch (e: CoreException) {
                        message = e.describe()
                        failed = true
                    } catch (e: ApiError) {
                        message = e.message
                        failed = true
                    } finally {
                        working = false
                    }
                }
            }) { Text(tr("Test the connection")) }
        }
        if (data.states[id] != null || plugin != null) {
            TextButton(onClick = {
                scope.launch {
                    if (plugin != null) data.removePlugin(model, info) else data.remove(model, id)
                    back()
                }
            }) { Text(if (plugin == null) tr("Forget these settings") else tr("Remove this plugin"), color = MaterialTheme.colorScheme.error) }
        }
    }
}

/** What a privacy log entry was (the desktop's `kindText`, ui/js/commands/privacy-log.js). */
private fun privacyKindText(e: JSONObject): String = when (e.optString("kind")) {
    "tool" -> tr("Result of %@", e.optString("source"))
    "app" -> tr("A question from an app")
    "chat" -> tr("A question in Ask a question")
    "name" -> tr("Asking for an app's name")
    "explain" -> tr("Explaining an app's code")
    "clarifier" -> tr("Asking the classification model")
    else -> tr("Your request")
}

@Composable
private fun Field(f: ConnectorField, value: String, stored: Boolean, change: (String) -> Unit) {
    when (f.kind) {
        "bool" -> Row(Modifier.fillMaxWidth().clickable { change(if (value == "true") "false" else "true") }, horizontalArrangement = Arrangement.SpaceBetween) {
            Text(f.label, Modifier.padding(vertical = 12.dp).weight(1f))
            Switch(value == "true", { change(if (it) "true" else "false") })
        }
        "select" -> {
            var open by remember { mutableStateOf(false) }
            Column {
                ListItem(
                    modifier = Modifier.clickable { open = true },
                    headlineContent = { Text(f.label) },
                    trailingContent = { Text(value.ifEmpty { "—" }) },
                )
                DropdownMenu(open, { open = false }) {
                    for (o in f.options) DropdownMenuItem(text = { Text(o) }, onClick = { change(o); open = false })
                }
            }
        }
        else -> OutlinedTextField(
            value, change, Modifier.fillMaxWidth(), singleLine = true,
            label = { Text(f.label + if (f.required) " *" else "") },
            placeholder = when {
                f.kind == "password" && stored -> ({ Text(tr("Leave empty to keep the stored one")) })
                f.placeholder.isNotEmpty() -> ({ Text(f.placeholder) })
                else -> null
            },
            visualTransformation = if (f.kind == "password") PasswordVisualTransformation() else androidx.compose.ui.text.input.VisualTransformation.None,
            keyboardOptions = KeyboardOptions(
                capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false,
                keyboardType = when (f.kind) { "password" -> KeyboardType.Password; "number" -> KeyboardType.Number; else -> KeyboardType.Text },
            ),
        )
    }
    if (f.help.isNotEmpty()) Footer(f.help)
}

/** `/privacy-log`: what was sent to the model while a database had privacy on, with the
 *  placeholders marked; the real values can be shown here, on screen only. */
@Composable
fun PrivacyLogView(model: AppModel) {
    var entries by remember { mutableStateOf<List<JSONObject>>(emptyList()) }
    var keepDays by remember { mutableStateOf(30) }
    var error by remember { mutableStateOf<String?>(null) }
    var confirmingClear by remember { mutableStateOf(false) }
    var open by remember { mutableStateOf<Long?>(null) }
    // The search: what is typed, and the entries whose text has it in it (as sent, or a placeholder's real value).
    var query by remember { mutableStateOf("") }
    var found by remember { mutableStateOf<Set<Long>?>(null) }
    // Only the entries that hid something (a placeholder, a value withheld, rows or groups left out), kept for next time.
    val prefs = LocalContext.current.getSharedPreferences("tinker", Context.MODE_PRIVATE)
    var onlyHid by remember { mutableStateOf(prefs.getBoolean("privacyLogOnlyHid", false)) }
    LaunchedEffect(query) {
        val q = query.trim().lowercase()
        if (q.isEmpty()) {
            found = null
            return@LaunchedEffect
        }
        delay(200)
        found = withContext(Dispatchers.Default) { runCatching { model.privacy.logSearch(q).toSet() }.getOrDefault(emptySet()) }
    }
    fun load() {
        try {
            val o = JSONObject(model.privacy.logList(model.data.privacyOn(model.vault.key)))
            val list = o.optJSONArray("entries") ?: JSONArray()
            entries = List(list.length()) { list.getJSONObject(it) }
            keepDays = o.optInt("keep_days", 30)
            error = null
        } catch (e: CoreException) {
            error = e.describe()
        }
    }
    LaunchedEffect(Unit) { load() }
    open?.let { id ->
        PrivacyEntryView(model, id, query.trim()) { open = null }
        return
    }
    val q = query.trim().lowercase()
    val kept = if (onlyHid) entries.filter(::privacyHidSomething) else entries
    val shown = if (q.isEmpty()) kept else kept.filter { e ->
        "${privacyKindText(e)} ${e.optString("model")} ${e.optString("source")} ${e.optString("prompt")}".lowercase().contains(q) ||
            found?.contains(e.optLong("id")) == true
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            error?.let { Text(it, Modifier.padding(16.dp), color = MaterialTheme.colorScheme.error) }
            if (entries.isEmpty() && error == null) {
                Text(tr("Nothing was sent with privacy on."), Modifier.padding(16.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (entries.isNotEmpty()) {
                OutlinedTextField(
                    query, { query = it }, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                    placeholder = { Text(tr("Search what was sent, or a real name")) }, singleLine = true,
                )
                Row(
                    Modifier.fillMaxWidth().clickable { onlyHid = !onlyHid; prefs.edit().putBoolean("privacyLogOnlyHid", onlyHid).apply() }
                        .padding(horizontal = 16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(tr("Only entries that hid something"), Modifier.weight(1f).padding(vertical = 12.dp))
                    Switch(onlyHid, { onlyHid = it; prefs.edit().putBoolean("privacyLogOnlyHid", it).apply() })
                }
                if (shown.isEmpty()) {
                    Text(tr("Nothing in the log matches."), Modifier.padding(16.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
        items(shown) { e ->
            ListItem(
                modifier = Modifier.clickable { open = e.optLong("id") },
                headlineContent = { Text(privacyKindText(e), fontWeight = FontWeight.SemiBold) },
                supportingContent = {
                    Column {
                        e.optString("prompt").takeIf { it.isNotEmpty() }?.let {
                            Text(it, maxLines = 2, overflow = TextOverflow.Ellipsis, color = MaterialTheme.colorScheme.onSurface)
                        }
                        Text(e.optString("model"))
                    }
                },
            )
        }
        item {
            Footer(tr("Kept on this device for %lld days.", keepDays), Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
            if (entries.isNotEmpty()) {
                TextButton(onClick = { confirmingClear = true }, Modifier.padding(horizontal = 8.dp)) {
                    Text(tr("Clear"), color = MaterialTheme.colorScheme.error)
                }
            }
        }
    }
    if (confirmingClear) {
        AlertDialog(
            onDismissRequest = { confirmingClear = false },
            title = { Text(tr("Clear the privacy log?")) },
            confirmButton = {
                TextButton(onClick = {
                    confirmingClear = false
                    runCatching { model.privacy.logClear() }
                    load()
                }) { Text(tr("Clear"), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { confirmingClear = false }) { Text(tr("Cancel")) } },
        )
    }
}

/** Did this entry hide anything (the desktop's `hidSomething`)? */
private fun privacyHidSomething(e: JSONObject): Boolean {
    val counts = e.optJSONObject("counts") ?: return false
    return counts.keys().asSequence().any { counts.optInt(it) > 0 }
}

/** The look of a privacy log entry's runs (`LogSpan.style`), as the desktop's code colors: a hue mixed
 *  with the text color, so it reads on light and dark themes alike. */
@Composable
private fun privacySpanStyles(): Map<String, SpanStyle> {
    val fg = MaterialTheme.colorScheme.onSurface
    val hue = { c: Long, amount: Float -> lerp(fg, Color(c), amount) }
    val accent = MaterialTheme.colorScheme.primary
    val danger = MaterialTheme.colorScheme.error
    return mapOf(
        "key" to SpanStyle(color = hue(0xFF9333EA, 0.65f)),
        "string" to SpanStyle(color = hue(0xFF16A34A, 0.7f)),
        "number" to SpanStyle(color = hue(0xFFD97706, 0.75f)),
        "literal" to SpanStyle(color = hue(0xFFD97706, 0.75f)),
        "punct" to SpanStyle(color = MaterialTheme.colorScheme.onSurfaceVariant),
        "placeholder" to SpanStyle(background = accent.copy(alpha = 0.18f)),
        "withheld" to SpanStyle(background = accent.copy(alpha = 0.18f)),
        "real" to SpanStyle(background = danger.copy(alpha = 0.18f)),
    )
}

@Composable
private fun PrivacyEntryView(model: AppModel, id: Long, query: String, back: () -> Unit) {
    BackHandler(onBack = back)
    var reveal by remember { mutableStateOf(false) }
    // The placeholder picked in the list: its places are marked in the text.
    var picked by remember { mutableStateOf<String?>(null) }
    val styles = privacySpanStyles()
    val hit = SpanStyle(background = Color(0xFFFACC15).copy(alpha = 0.45f))
    val pick = SpanStyle(background = Color(0xFFF97316).copy(alpha = 0.5f), textDecoration = TextDecoration.Underline)
    val view = remember(id, reveal, query) { runCatching { model.privacy.logEntryView(id, reveal, query) }.getOrNull() }
    LaunchedEffect(view) { if (view?.replacements?.none { it.mark == picked } != false) picked = null }
    val text = buildAnnotatedString {
        for (s in view?.spans.orEmpty()) {
            val style = styles[s.style]
            val marked = picked != null && s.mark == picked
            if (style != null) pushStyle(style)
            if (s.hit) pushStyle(hit)
            if (marked) pushStyle(pick)
            append(s.text)
            if (marked) pop()
            if (s.hit) pop()
            if (style != null) pop()
        }
    }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), horizontalArrangement = Arrangement.SpaceBetween) {
            TextButton(onClick = back) { Text(tr("Back")) }
            Row(Modifier.clickable { reveal = !reveal }) {
                Text(tr("Show the real values"), Modifier.padding(vertical = 12.dp, horizontal = 8.dp))
                Switch(reveal, { reveal = it })
            }
        }
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            if (view != null && (view.replacements.isNotEmpty() || view.rowsWithheld > 0uL || view.groupsWithheld > 0uL)) {
                PrivacyReplaced(view, reveal, picked) { mark -> picked = if (picked == mark) null else mark }
            }
            SelectionContainer {
                Text(text, Modifier.fillMaxWidth(), fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

/** What was replaced (the desktop's list): each placeholder once, its real value once shown, how often it
 *  appears; tapping one marks its places in the text. Rows and groups left out altogether below. */
@Composable
private fun PrivacyReplaced(view: LogEntryView, reveal: Boolean, picked: String?, pick: (String) -> Unit) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val small = MaterialTheme.typography.bodySmall
    Column(
        Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.5f), RoundedCornerShape(10.dp)).padding(10.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Text(tr("What was replaced"), fontWeight = FontWeight.SemiBold)
        for (r in view.replacements) {
            val on = picked == r.mark
            Row(
                Modifier.fillMaxWidth()
                    .background(if (on) Color(0xFFF97316).copy(alpha = 0.2f) else Color.Transparent, RoundedCornerShape(6.dp))
                    .selectable(selected = on, onClick = { pick(r.mark) })
                    .padding(horizontal = 8.dp, vertical = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(r.mark, Modifier.weight(1f), fontFamily = FontFamily.Monospace, style = small)
                val real = r.real
                Text(
                    when {
                        r.withheld -> tr("Left out: not sent")
                        !reveal -> "—"
                        real != null -> real
                        else -> tr("Not known on this device")
                    },
                    Modifier.weight(1f), style = small,
                    color = if (reveal && real != null) MaterialTheme.colorScheme.onSurface else muted,
                )
                Text("${r.count}×", style = small, color = muted)
            }
        }
        if (view.rowsWithheld > 0uL) Text(tr("Rows not shown: %lld", view.rowsWithheld.toLong()), style = small, color = muted)
        if (view.groupsWithheld > 0uL) Text(tr("Small groups left out: %lld", view.groupsWithheld.toLong()), style = small, color = muted)
        if (view.replacements.isNotEmpty()) Text(tr("Tap one to mark where it is in the text."), style = MaterialTheme.typography.labelSmall, color = muted)
    }
}

@Composable
private fun Labeled(label: String, value: String) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(label, Modifier.weight(1f))
        Text(value, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun Footer(text: String, modifier: Modifier = Modifier) {
    Text(text, modifier, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
internal fun ConnectorsTitle(text: String) {
    Text(
        text.uppercase(), Modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 4.dp),
        style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun ConnectorsFooter(text: String) {
    Text(text, Modifier.padding(horizontal = 16.dp, vertical = 8.dp), style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
}
