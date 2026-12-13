package com.gepsoft.tinker

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.coreVersion
import uniffi.tinker_ffi.modelToolInfos
import uniffi.tinker_ffi.toolsOffKey
import java.io.File
import java.time.LocalDate

// What the slash commands show (CommandViews.swift): the screens of Settings they
// open, their own dialogs, and the library as one file (/export-all, /import-local-db).

/** A screen of Settings a command opens on. */
enum class SettingsPage { Theme, Prompts, Folders, SoundFonts, Speech, Debug, Classification, AllowedDomains }

/** A slash command's dialog. */
sealed interface CommandSheet {
    data object Help : CommandSheet
    data object Status : CommandSheet
    data object Synonyms : CommandSheet
    data object ModelTools : CommandSheet
    data object Prompts : CommandSheet
    data object Databases : CommandSheet
    data object Connectors : CommandSheet
    data object DesignSystems : CommandSheet
    data class Citations(val app: AppSummary) : CommandSheet
    data object Chat : CommandSheet
    data object AppPrompts : CommandSheet
    data object PromptTest : CommandSheet
    data object Security : CommandSheet
    data object PrivacyLog : CommandSheet
    data object MyAccount : CommandSheet
}

// MARK: the library as one file

/** `GET /v1/export`: the whole library as a SQLite file. */
suspend fun ApiClient.exportLibrary(): ByteArray = local?.let { lib ->
    withContext(Dispatchers.IO) {
        try { lib.export() } catch (e: CoreException) { throw ApiError.Server(e.describe()) }
    }
} ?: download("v1/export") ?: throw ApiError.Server("The server does not export libraries.")

/** `POST /v1/merge`: add everything from a library file; answers what was added. */
suspend fun ApiClient.mergeLibrary(data: ByteArray): JSONObject {
    val text = local?.let { lib -> withContext(Dispatchers.IO) { lib.merge(data) } }
        ?: upload("v1/merge", data, emptyMap(), readTimeout = 600_000)
    val o = parse(text)
    o.optJSONObject("error")?.let { throw ApiError.Server(it.optString("message", "Failed.")) }
    return o.optJSONObject("ok") ?: JSONObject()
}

suspend fun ApiClient.recentPrompts(limit: Int): List<String> =
    (rpcJson("recent_prompts", limit) as? JSONArray)?.let { a -> List(a.length()) { a.optString(it) } } ?: emptyList()

/** The tools turned off in `/model-tools`, kept in the library like the desktop's. */
suspend fun AppModel.setToolsOff(names: Set<String>) {
    runCatching { call { it.metaSet(toolsOffKey(), JSONArray(names.sorted()).toString()) } }
}

/** The whole library as one file, for the share sheet (`/export-all`). */
suspend fun AppModel.exportLibrary() = perform(tr("Could not export")) {
    val data = call { it.exportLibrary() }
    val context: Context = getApplication()
    val dir = File(context.cacheDir, "export").apply { mkdirs() }
    val file = File(dir, "tinker-library-${LocalDate.now()}.sqlite")
    withContext(Dispatchers.IO) { file.writeBytes(data) }
    shareFile(context, file, "application/vnd.sqlite3")
}

/** Everything from a library file joins this library (`/import-local-db`). */
suspend fun AppModel.importLibrary(uri: Uri) = perform(tr("Could not add it")) {
    val context: Context = getApplication()
    val data = withContext(Dispatchers.IO) { context.contentResolver.openInputStream(uri)?.use { it.readBytes() } }
        ?: throw ApiError.Server(tr("Could not read the file."))
    val added = call { it.mergeLibrary(data) }
    refreshNow()
    val apps = added.optInt("apps")
    show(if (apps == 1) tr("Added 1 app from the file.") else tr("Added %lld apps from the file.", apps))
}

/** `/import-all`: the library on the device becomes the one in the file (a server's is never replaced). */
suspend fun AppModel.replaceLibrary(uri: Uri) {
    val local = client?.local
    if (!onDevice || local == null) return show(tr("Only a library on this device can be replaced."))
    val context: Context = getApplication()
    try {
        val data = withContext(Dispatchers.IO) { context.contentResolver.openInputStream(uri)?.use { it.readBytes() } }
            ?: throw ApiError.Server(tr("Could not read the file."))
        withContext(Dispatchers.IO) {
            try { local.replace(data) } catch (e: CoreException) { throw ApiError.Server(e.describe()) }
        }
        allowedHosts = null
        refreshNow()
        show(tr("The library is now the one from the file."))
    } catch (e: ApiError) {
        show(tr("Could not import: %@", e.message ?: ""))
    }
}

private fun copy(context: Context, text: String) {
    (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("Tinker", text))
}

// MARK: the dialogs

/** The commands' dialogs and pickers, beside the library's (`LibraryChrome`). */
@Composable
fun CommandChrome(model: AppModel, session: () -> StageSession?) {
    val workbench = model.workbench
    workbench.commandSheet?.let { sheet ->
        val close = { workbench.commandSheet = null }
        when (sheet) {
            CommandSheet.Help -> CommandDialog(tr("Commands"), close) { CommandHelp(model, session()) }
            CommandSheet.Status -> CommandDialog(tr("Status"), close) { StatusView(model) }
            CommandSheet.Synonyms -> CommandDialog(tr("Synonyms"), close) { SynonymsView(model) }
            CommandSheet.ModelTools -> CommandDialog(tr("Model tools"), close) { ModelToolsView(model) }
            CommandSheet.Prompts -> CommandDialog(tr("Earlier requests"), close) { EarlierRequests(model, session()) }
            CommandSheet.Databases -> CommandDialog(tr("Databases"), close) { DatabasesView(model) }
            CommandSheet.Connectors -> CommandDialog(tr("Connectors"), close) { ConnectorsView(model) }
            CommandSheet.DesignSystems -> DesignSystemsView(model, close)
            is CommandSheet.Citations -> CommandDialog(sheet.app.title, close) { CitationsView(model, sheet.app) }
            CommandSheet.Chat -> CommandDialog(tr("Ask a question"), close, actions = { NewChatButton(model) }) { ChatView(model, session()) }
            CommandSheet.AppPrompts -> CommandDialog(session()?.shown?.title?.ifEmpty { null } ?: tr("This app's prompts"), close) { AppPromptsView(model, session()) }
            CommandSheet.PromptTest -> CommandDialog(tr("Prompt test"), close) { PromptTestView(model) }
            CommandSheet.Security -> CommandDialog(tr("Security"), close) { SecurityView(model) }
            CommandSheet.PrivacyLog -> CommandDialog(tr("Privacy log"), close) { PrivacyLogView(model) }
            CommandSheet.MyAccount -> CommandDialog(tr("My account"), close) { MyAccountView(model, close) }
        }
    }
    CreditChrome(model)
    if (workbench.showFiles) FilesView(model) { workbench.showFiles = false }

    // /import-all: asked first, then the file that replaces the library on the device.
    val replace = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) model.launch { model.replaceLibrary(uri) }
    }
    if (workbench.confirmingReplace) {
        AlertDialog(
            onDismissRequest = { workbench.confirmingReplace = false },
            title = { Text(tr("Replace the whole library?")) },
            text = { Text(tr("Everything in the library on this device (apps, versions, files, statistics) is replaced by what is in the file. Export the library first to keep a copy.")) },
            confirmButton = {
                TextButton(onClick = {
                    workbench.confirmingReplace = false
                    replace.launch(arrayOf("application/vnd.sqlite3", "application/x-sqlite3", "application/octet-stream"))
                }) { Text(tr("Choose a library file…"), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { workbench.confirmingReplace = false }) { Text(tr("Cancel")) } },
        )
    }

    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) model.launch { model.importLibrary(uri) }
    }
    LaunchedEffect(workbench.importingLibrary) {
        if (workbench.importingLibrary) {
            workbench.importingLibrary = false
            pick.launch(arrayOf("application/vnd.sqlite3", "application/x-sqlite3", "application/octet-stream"))
        }
    }
}

/** A dialog the size of Settings, with a title and Done. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CommandDialog(title: String, dismiss: () -> Unit, actions: @Composable () -> Unit = {}, content: @Composable ColumnScope.() -> Unit) {
    Dialog(onDismissRequest = dismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.widthIn(max = 820.dp).fillMaxWidth(0.96f).fillMaxSize(0.94f), shape = RoundedCornerShape(22.dp)) {
            BackHandler(onBack = dismiss)
            Scaffold(
                topBar = {
                    TopAppBar(
                        title = { Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        actions = {
                            actions()
                            TextButton(onClick = dismiss) { Text(tr("Done")) }
                        },
                    )
                },
            ) { padding -> Column(Modifier.padding(padding).fillMaxSize(), content = content) }
        }
    }
}

@Composable
private fun SectionTitle(text: String) {
    Text(
        text.uppercase(), Modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 4.dp),
        style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun Footnote(text: String) {
    Text(text, Modifier.padding(horizontal = 16.dp, vertical = 8.dp), style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
fun CommandRow(c: SlashCommand, modifier: Modifier = Modifier, trailing: @Composable (() -> Unit)? = null) {
    ListItem(
        modifier = modifier,
        headlineContent = {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(SlashCommands.shownName(c), fontFamily = FontFamily.Monospace, fontWeight = FontWeight.Medium)
                c.argument?.let { Text(it, fontFamily = FontFamily.Monospace, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            }
        },
        supportingContent = { Text(SlashCommands.about(c), maxLines = 3, overflow = TextOverflow.Ellipsis) },
        trailingContent = trailing,
    )
}

// MARK: /help

@Composable
private fun CommandHelp(model: AppModel, session: StageSession?) {
    val ctx = session?.let { CommandContext(model, it) }
    val s = SlashCommands.slash
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        for (section in SlashCommand.Section.entries) {
            val commands = section.names.mapNotNull { n -> SlashCommands.all.firstOrNull { it.name == n } }
                .filter { c -> ctx?.let(c.available) ?: true }
            if (commands.isEmpty()) continue
            item(key = section.name) { SectionTitle(section.title) }
            items(commands, key = { it.name }) { CommandRow(it) }
        }
        item {
            SectionTitle(tr("Inside a request"))
            Footnote(tr("Add %@r to skip the library and build afresh, %@w to open the matching saved app in a window beside the app (%@w below 1 says where), %@ws to do so without keeping it, and %@scholar for an answer that cites its sources.", s, s, s, s, s))
        }
    }
}

// MARK: /status

@Composable
private fun StatusView(model: AppModel) {
    val config = model.config
    val settings = (config.resolve() as? Resolved.Ready)?.settings
    fun on(b: Boolean) = if (b) tr("On") else tr("Off")
    @Composable fun row(label: String, value: String) = ListItem(headlineContent = { Text(label) }, trailingContent = { Text(value) })
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            SectionTitle(tr("Model"))
            row(tr("Provider"), settings?.let { config.info(it.provider)?.label ?: it.provider } ?: "—")
            row(tr("Model"), settings?.model ?: "—")
            if (config.picksEffort) row(tr("Effort"), config.effort.replaceFirstChar { it.uppercase() })
            row(tr("System prompt"), config.defaultPromptName)
            // This device's (/classification-login) or the server's, as the desktop's status card.
            row(tr("Classification model"), model.clarifier?.model() ?: tr("None"))
            (config.resolve() as? Resolved.Problem)?.let { Footnote(it.text) }
        }
        item {
            SectionTitle(tr("Settings"))
            row(tr("Fix app errors automatically"), on(config.autoFix))
            row(tr("Theme"), model.themes.current?.name ?: "")
            row(tr("Shared folders"), "${model.folders.entries.size}")
        }
        item {
            SectionTitle(tr("Library"))
            row(tr("Library"), if (model.onDevice) tr("On this device") else model.serverUrl)
            if (!model.onDevice) model.user?.let { u ->
                row(tr("Account"), u.email)
                row(tr("Role"), u.accountRole.wire.replace('-', ' ').replaceFirstChar { it.uppercase() })
            }
            row(tr("Apps"), "${model.apps.size}")
        }
        item {
            SectionTitle(tr("About"))
            row(tr("Version"), BuildConfigVersion.name)
            row(tr("Engine"), coreVersion())
        }
    }
}

// MARK: /synonyms

@Composable
private fun SynonymsView(model: AppModel) {
    var editing by remember { mutableStateOf<SlashCommand?>(null) }
    var name by remember { mutableStateOf("") }
    var revision by remember { mutableIntStateOf(0) }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item { Footnote(tr("A synonym replaces the command's name in the list; the name still works.") + " " + tr("Tap a command to give it one.")) }
        val commands = SlashCommands.all.filter { !it.alias && it.name != "/synonyms" }
        items(commands, key = { "${it.name}-$revision" }) { c ->
            CommandRow(
                c, Modifier.clickable { name = SlashCommands.aliases[c.name] ?: ""; editing = c },
                trailing = if (SlashCommands.aliases[c.name] != null) {
                    { Text(c.name, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.outline) }
                } else null,
            )
        }
    }
    editing?.let { c ->
        AlertDialog(
            onDismissRequest = { editing = null },
            title = { Text(c.name) },
            text = {
                Column {
                    Text(tr("Another name for this command, such as /prefs."))
                    OutlinedTextField(name, { name = it }, Modifier.padding(top = 12.dp), singleLine = true, placeholder = { Text(tr("/synonym")) })
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    SlashCommands.setAlias(name, c)?.let { model.show(it) }
                    editing = null
                    revision++
                }) { Text(tr("Save")) }
            },
            dismissButton = {
                Row {
                    if (SlashCommands.aliases[c.name] != null) {
                        TextButton(onClick = { SlashCommands.setAlias("", c); editing = null; revision++ }) {
                            Text(tr("Remove"), color = MaterialTheme.colorScheme.error)
                        }
                    }
                    TextButton(onClick = { editing = null }) { Text(tr("Cancel")) }
                }
            },
        )
    }
}

// MARK: /model-tools

@Composable
private fun ModelToolsView(model: AppModel) {
    var off by remember { mutableStateOf<Set<String>?>(null) }
    var review by remember { mutableStateOf<Boolean?>(null) }
    val tools = remember { modelToolInfos(StageSession.MODEL_TOOLS.filter { it !in StageSession.SHOW_APP } + "set_citations") }
    // The two tools that show an app, together at the top: every request gets one of them.
    val showApp = remember { modelToolInfos(StageSession.SHOW_APP) }
    LaunchedEffect(Unit) {
        off = model.toolsOff()
        review = model.reviewTools()
        model.mcp.prepare()
    }
    @Composable fun toggle(name: String, about: String, locked: Boolean = false) {
        val on = locked || off?.contains(name) != true
        ListItem(
            headlineContent = { Text(name, fontFamily = FontFamily.Monospace) },
            supportingContent = { Text(about, maxLines = 3, overflow = TextOverflow.Ellipsis) },
            trailingContent = {
                Switch(on, enabled = off != null && !locked, onCheckedChange = { want ->
                    val now = (off ?: emptySet()).let { if (want) it - name else it + name }
                    off = now
                    model.launch { model.setToolsOff(now) }
                })
            },
        )
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item(key = "review") {
            ListItem(
                headlineContent = { Text(tr("Review the tools before each request")) },
                supportingContent = { Text(tr("Off by default. When on, every request you send first shows the tools the prompt clarifier picked for it, then the ones it left out, and you can turn any of them on or off for that request.")) },
                trailingContent = {
                    Switch(review == true, enabled = review != null, onCheckedChange = { want ->
                        review = want
                        model.launch { model.setReviewTools(want) }
                    })
                },
            )
        }
        item(key = "show-title") { SectionTitle(tr("Showing the app")) }
        items(showApp, key = { it.name }) { t -> toggle(t.name, t.description, locked = t.name == "render_ui") }
        item(key = "show-note") {
            Footnote(tr("Every request gets one of these two, never both: the prompt clarifier picks it in the automatic prompt mode, otherwise render_openui goes with the OpenUI prompt. render_ui is always on; with render_openui off, every request gets render_ui."))
        }
        items(tools, key = { it.name }) { t -> toggle(t.name, t.description) }
        item {
            Footnote(tr("A tool turned off is not offered to the model. The switches are kept in your library, so they are the same in Tinker on your computer."))
        }
        // The MCP servers in /connectors: each connected one's tools, under its name.
        for (server in model.mcp.servers.filter { it.enabled }) {
            val list = model.mcp.tools(server)
            item(key = "mcp-${server.id}") {
                SectionTitle(server.name)
                if (list.isEmpty()) {
                    Footnote(if (model.mcp.status[server.id] == McpHub.Status.Connecting) tr("Connecting…") else tr("Not connected"))
                }
            }
            items(list, key = { "mcp-${server.id}-${it.name}" }) { t -> toggle(t.name, t.description.ifEmpty { t.title }) }
            item(key = "mcp-${server.id}-note") {
                Footnote(tr("An MCP server from %@connectors. Its tools are offered while it is connected and turned on.", SlashCommands.slash))
            }
        }
    }
}

// MARK: /prompt-test

/** The desktop's Model > Test…: a request and the system prompt to test it under; the report
 *  takes a new stage (`StageSession.showPromptTest`). */
@Composable
private fun PromptTestView(model: AppModel) {
    val context = LocalContext.current
    val prefs = remember { context.getSharedPreferences("tinker", Context.MODE_PRIVATE) }
    val entries = remember { model.config.prompts.list() }
    var promptId by remember { mutableStateOf(entries.firstOrNull { it.isDefault }?.id ?: entries.firstOrNull()?.id ?: "") }
    var text by remember { mutableStateOf("") }
    var parallel by remember { mutableStateOf(prefs.getBoolean("ptest.parallel", true)) }
    var choosing by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(tr("One request under the prompt sent whole and composed by the prompt clarifier, side by side."))
        Box {
            ListItem(
                modifier = Modifier.clickable { choosing = true },
                headlineContent = { Text(tr("System prompt")) },
                trailingContent = { Text(entries.firstOrNull { it.id == promptId }?.name ?: "—") },
            )
            DropdownMenu(choosing, { choosing = false }) {
                for (e in entries) DropdownMenuItem(text = { Text(e.name) }, onClick = { promptId = e.id; choosing = false })
            }
        }
        OutlinedTextField(text, { text = it }, Modifier.fillMaxWidth(), minLines = 3, maxLines = 6,
            placeholder = { Text(tr("A request, e.g. a pomodoro timer")) })
        Row(Modifier.fillMaxWidth().clickable { parallel = !parallel; prefs.edit().putBoolean("ptest.parallel", parallel).apply() },
            horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text(tr("At the same time"))
            Switch(parallel, { parallel = it; prefs.edit().putBoolean("ptest.parallel", it).apply() })
        }
        Text(tr("At the same time: both go to the model together. Off: one after the other, so neither slows the other down."),
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Button(enabled = text.isNotBlank() && promptId.isNotEmpty(), onClick = {
            val workbench = model.workbench
            workbench.commandSheet = null
            workbench.newApp()
            model.session(workbench.newDestination).showPromptTest(text.trim(), promptId, parallel)
        }) { Text(tr("Run the test")) }
    }
}

// MARK: /citations

@Composable
private fun CitationsView(model: AppModel, app: AppSummary) {
    val context = LocalContext.current
    var citations by remember { mutableStateOf<List<JSONObject>?>(null) }
    LaunchedEffect(app.id) {
        val stored = runCatching { model.call { it.rpcJson("app_citations", app.id) } as? String }.getOrNull()
        citations = stored?.let { s -> runCatching { JSONArray(s).let { a -> List(a.length()) { a.getJSONObject(it) } } }.getOrNull() } ?: emptyList()
    }
    val list = citations
    Box(Modifier.fillMaxSize()) {
        when {
            list == null -> CircularProgressIndicator(Modifier.align(Alignment.Center))
            list.isEmpty() -> Text(
                tr("This app cites none. Ask with %@scholar for an answer that cites its sources.", SlashCommands.slash),
                Modifier.align(Alignment.Center).padding(32.dp), color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            else -> LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
                item {
                    TextButton(onClick = { copy(context, list.joinToString("\n") { reference(it) }); model.show(tr("Copied the reference list.")) },
                        Modifier.padding(horizontal = 8.dp)) { Text(tr("Copy all")) }
                }
                items(list) { c ->
                    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(reference(c), style = MaterialTheme.typography.bodyMedium)
                        c.optString("claim").ifEmpty { null }?.let {
                            Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        c.optString("url").ifEmpty { null }?.let { url ->
                            Text(url, Modifier.clickable { openPage(context, Uri.parse(url)) }, maxLines = 1, overflow = TextOverflow.Ellipsis,
                                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary)
                        }
                    }
                    HorizontalDivider(Modifier.padding(horizontal = 16.dp))
                }
            }
        }
    }
}

/** `[1] Authors (date). Title. Publisher. Locator. URL` */
private fun reference(c: JSONObject): String {
    val parts = mutableListOf<String>()
    val authors = c.optJSONArray("authors")?.let { a -> List(a.length()) { a.optString(it) } }?.joinToString(", ") ?: ""
    val date = c.optString("published")
    if (authors.isNotEmpty()) parts += if (date.isEmpty()) "$authors." else "$authors ($date)."
    else if (date.isNotEmpty()) parts += "($date)."
    parts += "${c.optString("title")}."
    for (key in listOf("publisher", "locator")) c.optString(key).ifEmpty { null }?.let { parts += "$it." }
    c.optString("url").ifEmpty { null }?.let { parts += it }
    return "[${c.opt("id") ?: ""}] " + parts.joinToString(" ")
}
