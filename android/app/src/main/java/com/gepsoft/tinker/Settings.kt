package com.gepsoft.tinker

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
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
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.launch
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.ModelInfo
import uniffi.tinker_ffi.coreVersion
import uniffi.tinker_ffi.listModels
import uniffi.tinker_ffi.parseContextWindow
import uniffi.tinker_ffi.usualContextWindow

/** The screens of Settings. */
internal sealed interface Page {
    data object Main : Page
    data object Theme : Page
    data object Prompts : Page
    /** `draft`: the prompt as its parts, kept while the screens below are open over it (Prompts.kt). */
    data class Prompt(val id: String) : Page { val draft = PromptDraft(id) }
    data class Part(val draft: PromptDraft, val key: Long) : Page
    data class Blocks(val draft: PromptDraft) : Page
    data class Sent(val draft: PromptDraft) : Page
    data object Folders : Page
    data object SoundFonts : Page
    data object Speech : Page
    data object Debug : Page
    data object Classification : Page
    data object AllowedDomains : Page
}

/**
 * Settings (ModelSettingsView.swift, Prompts.swift): the model (the desktop's
 * `/model-login`, `/model`, `/effort`), the theme (`/theme`), the library,
 * auto-fix switch (`/settings`, `/auto-fix`), the system
 * prompt (`/prompt-select-system`), and what is running (`/status`).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(model: AppModel, dismiss: () -> Unit) {
    // A command can open it on one of its screens (/theme, /folders, /debug, …).
    var stack by remember {
        mutableStateOf(listOfNotNull(Page.Main, when (model.workbench.settingsPage) {
            SettingsPage.Theme -> Page.Theme
            SettingsPage.Prompts -> Page.Prompts
            SettingsPage.Folders -> Page.Folders
            SettingsPage.SoundFonts -> Page.SoundFonts
            SettingsPage.Speech -> Page.Speech
            SettingsPage.Debug -> Page.Debug
            SettingsPage.Classification -> Page.Classification
            SettingsPage.AllowedDomains -> Page.AllowedDomains
            null -> null
        }))
    }
    val page = stack.last()
    val back = { if (stack.size > 1) stack = stack.dropLast(1) else { model.config.save(); dismiss() } }
    val open = { p: Page -> stack = stack + p }
    Dialog(onDismissRequest = { model.config.save(); dismiss() }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.widthIn(max = 820.dp).fillMaxWidth(0.96f).fillMaxSize(0.94f), shape = RoundedCornerShape(22.dp)) {
            BackHandler { back() }
            Scaffold(
                topBar = {
                    TopAppBar(
                        title = {
                            Text(when (page) {
                                Page.Main -> tr("Model and settings")
                                Page.Theme -> tr("Theme")
                                Page.Prompts -> tr("System prompts")
                                is Page.Prompt -> model.config.prompts.name(page.id) ?: tr("Prompt")
                                is Page.Part -> page.draft.partTitle(page.key)
                                is Page.Blocks -> tr("Add block")
                                is Page.Sent -> tr("The prompt as sent")
                                Page.Folders -> tr("Shared folders")
                                Page.SoundFonts -> tr("SoundFonts")
                                Page.Speech -> tr("Speech recognition")
                                Page.Debug -> tr("Debug log")
                                Page.Classification -> tr("Classification login")
                                Page.AllowedDomains -> tr("Allowed domains")
                            }, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        },
                        navigationIcon = {
                            if (stack.size > 1) IconButton(onClick = back) { Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = tr("Back")) }
                        },
                        actions = { if (stack.size == 1) TextButton(onClick = back) { Text(tr("Done")) } },
                    )
                },
            ) { padding ->
                Box(Modifier.padding(padding).fillMaxSize()) {
                    when (page) {
                        Page.Main -> MainSettings(model, open)
                        Page.Theme -> ThemeList(model)
                        Page.Prompts -> PromptList(model, open)
                        is Page.Prompt -> PromptEditor(model, page.draft, open)
                        is Page.Part -> PartEditor(model, page.draft, page.key)
                        is Page.Blocks -> BlockPicker(page.draft, back)
                        is Page.Sent -> SentPrompt(model, page.draft)
                        Page.Folders -> SharedFoldersPage(model)
                        Page.SoundFonts -> SoundFontsPage(model)
                        Page.Speech -> SpeechPage(model)
                        Page.Debug -> DebugLogView()
                        Page.Classification -> ClassificationPage(model, back)
                        Page.AllowedDomains -> AllowedDomainsPage(model)
                    }
                }
            }
        }
    }
}

@Composable
private fun MainSettings(model: AppModel, open: (Page) -> Unit) {
    val config = model.config
    LazyColumn(Modifier.fillMaxSize(), contentPadding = androidx.compose.foundation.layout.PaddingValues(bottom = 24.dp)) {
        // Anyone but a guest may use a provider of their own instead of the server's login.
        if (config.role.picksProvider) {
            providerSection(model)
            if (config.role.changesModel) item(key = "classification") {
                ListItem(
                    modifier = Modifier.clickable { open(Page.Classification) },
                    headlineContent = { Text(tr("Classification login")) },
                    trailingContent = { Text(config.ownClarifierLogin?.name ?: tr("None")) },
                )
            }
        } else {
            section(tr("Model"), tr("Your account has no access to the model.")) {
                Info(tr("Model"), config.serverModelSummary ?: tr("None"))
            }
        }
        if (config.picksEffort) {
            section(tr("Effort"), tr("How hard Claude models think before answering. Higher is slower and costs more.")) {
                Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (e in config.efforts) {
                        FilterChip(selected = config.effort == e, onClick = { config.effort = e; config.save() },
                            label = { Text(e.replaceFirstChar { it.uppercase() }) })
                    }
                }
            }
        }
        if (config.role.usesTools) item(key = "allowed-domains") {
            ListItem(
                modifier = Modifier.clickable { open(Page.AllowedDomains) },
                headlineContent = { Text(tr("Allowed domains")) },
            )
        }
        section(tr("Appearance")) {
            ListItem(
                modifier = Modifier.clickable { open(Page.Theme) },
                headlineContent = { Text(tr("Theme")) },
                trailingContent = { Text(model.themes.current?.name ?: "") },
            )
            Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) {
                Choice(tr("Reduce motion"), Motion.choices.map { it to Motion.label(it) }, Motion.choice) { Motion.set(it) }
            }
            Note(tr("Turn off animations, which helps on slower devices. System follows your system's setting."))
            // Sie / du, usted / tú, u / je, você / tu: the desktop's variants of de, es, nl and pt (Tone in Strings.kt).
            if (Tone.available) {
                Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) {
                    Choice(tr("Form of address"), listOf("informal" to tr("Informal"), "formal" to tr("Formal")), Tone.current) { Tone.set(it) }
                }
                Note(tr("Formal or informal wording, also in the model’s answers. It applies to new screens; reopen the app for the rest."))
            }
        }
        // Only a server has other people to send you apps.
        if (!model.onDevice) section(
            tr("Inbox"),
            tr("How often to look for apps people sent you, with a notification when one arrives. At least 3 minutes."),
        ) {
            val context = androidx.compose.ui.platform.LocalContext.current
            var minutes by remember { mutableStateOf(InboxWatch.minutes(context).toString()) }
            OutlinedTextField(
                minutes, { minutes = it.filter(Char::isDigit).take(4) },
                Modifier.fillMaxWidth().padding(horizontal = 16.dp).onFocusChanged { f ->
                    if (!f.isFocused) {
                        val n = (minutes.toIntOrNull() ?: InboxWatch.minutes(context)).coerceIn(InboxWatch.MIN_MINUTES, InboxWatch.MAX_MINUTES)
                        if (n != InboxWatch.minutes(context)) {
                            InboxWatch.setMinutes(context, n)
                            model.watchInbox()
                        }
                        minutes = n.toString()
                    }
                },
                label = { Text(tr("Check the inbox every (minutes)")) }, singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
            )
        }
        section(
            tr("Requests"),
            tr("Auto-fix: when an app reports an error, the model repairs it (up to %lld times in a row).", StageSession.MAX_AUTO_FIXES),
        ) {
            toggle(tr("Fix app errors automatically"), config.autoFix) { config.autoFix = it; config.save() }
            if (model.wideScreen) {
                // The desktop's multitasking (/mode): the other open apps in a rail.
                toggle(tr("Show other open apps beside the stage"), model.rail) { model.showRail(it) }
            }
        }
        if (config.role.usesModel) {
            // The prompt coach (/coach), without a title of its own, as on iOS.
            item(key = "coach") {
                Column(Modifier.padding(vertical = 8.dp)) {
                    toggle(tr("Questions for short requests"), config.coach) { config.coach = it }
                    ListItem(
                        modifier = Modifier.clickable(enabled = config.coach) { config.coachAsks = !config.coachAsks },
                        headlineContent = { Text(tr("Ask before sending")) },
                        trailingContent = { Switch(config.coachAsks, { config.coachAsks = it }, enabled = config.coach) },
                    )
                    Note(tr("The prompt coach (/coach): for a short first request, a few questions that make it better. With Ask before sending, they show as buttons above the message box and the request goes once they are answered; otherwise they are a suggestion while you type."))
                }
                HorizontalDivider(Modifier.padding(horizontal = 16.dp))
            }
            // Pictures in an app's code go to the model as placeholders (core llm/stubs.rs), as on the desktop.
            item(key = "stub-images") {
                Column(Modifier.padding(vertical = 8.dp)) {
                    toggle(tr("Leave app pictures out of the context"), config.stubImages) { config.stubImages = it }
                    Note(tr("Pictures written into an app's code go to the assistant as short placeholders and are put back when the app is shown, so large apps use far less of its context. The assistant cannot see these pictures either way."))
                }
                HorizontalDivider(Modifier.padding(horizontal = 16.dp))
            }
            // The largest web picture in the model's context (the desktop's web_image_kb): 10 to 150 KB.
            item(key = "webImageKb") {
                Column(Modifier.padding(vertical = 8.dp)) {
                    var kb by remember { mutableStateOf(config.webImageKb.toString()) }
                    OutlinedTextField(
                        kb, { kb = it.filter(Char::isDigit).take(3) },
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp).onFocusChanged { f ->
                            if (!f.isFocused) {
                                config.webImageKb = kb.toIntOrNull() ?: config.webImageKb
                                kb = config.webImageKb.toString()
                            }
                        },
                        label = { Text(tr("Largest web picture for the assistant (KB)")) }, singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    )
                    Note(tr("Pictures the assistant fetches from the web are scaled down to fit this size before they go into its context. Smaller uses less of it; at most 150 KB."))
                }
                HorizontalDivider(Modifier.padding(horizontal = 16.dp))
            }
        }
        if (config.role.usesModel) {
            section(tr("Always add citations"), tr("Answer every request with the Scholar prompt, which cites its sources. When off, the Compact prompt is used.")) {
                // Scholar as the default prompt, or Compact when off (see the system prompts).
                val scholar = config.defaultPromptName.let { config.prompts.defaultId() == "scholar" }
                toggle(tr("Always add citations"), scholar) { on ->
                    try {
                        config.changePrompts { it.setDefault(if (on) "scholar" else "compact") }
                    } catch (e: CoreException) {
                        model.show(e.describe())
                    }
                }
            }
        }
        if (config.role.changesModel) {
            section(tr("System prompt"), tr("The guide the model follows when it builds apps. Keep several and pick the one to use.")) {
                ListItem(
                    modifier = Modifier.clickable { open(Page.Prompts) },
                    headlineContent = { Text(tr("System prompt")) },
                    trailingContent = { Text(config.defaultPromptName) },
                )
            }
        }
        section(
            tr("Tour"),
            tr("Statistics: the model draws a dashboard of how Tinker has been doing, with its own analysis. Welcome tour: sample apps you can open, even before a model is set up."),
        ) {
            // Each starts on a new stage, with Settings closed.
            fun start(then: (StageSession) -> Unit) {
                model.config.save()
                model.workbench.showSettings = false
                model.workbench.newApp()
                then(model.session(model.workbench.newDestination))
            }
            if (config.role.usesModel) {
                ListItem(modifier = Modifier.clickable { start { it.showStats() } }, headlineContent = { Text(tr("Usage statistics")) })
            }
            ListItem(modifier = Modifier.clickable { model.welcome(done = false); start { } }, headlineContent = { Text(tr("Welcome tour")) })
        }
        // The desktop's Tools menu: an administrator and a power user only.
        if (config.role.usesTools) section(
            tr("Library"),
            tr("Export: everything (apps, versions, files, statistics) as one file, to keep or move (the desktop's /export-all). Add: everything from such a file joins your library; nothing is replaced (/import-local-db)."),
        ) {
            ListItem(
                modifier = Modifier.clickable { open(Page.Folders) },
                headlineContent = { Text(tr("Shared folders")) },
                trailingContent = { Text(if (model.folders.entries.isEmpty()) tr("None") else "${model.folders.entries.size}") },
            )
            ListItem(
                modifier = Modifier.clickable { open(Page.SoundFonts) },
                headlineContent = { Text(tr("SoundFonts")) },
                trailingContent = { Text(SoundFontStore.currentName) },
            )
            ListItem(
                modifier = Modifier.clickable { open(Page.Speech) },
                headlineContent = { Text(tr("Speech recognition")) },
                trailingContent = { Text(SpeechStore.currentName ?: tr("None")) },
            )
            ListItem(modifier = Modifier.clickable { model.workbench.showFiles = true }, headlineContent = { Text(tr("Stored Files")) })
            var exporting by remember { mutableStateOf(false) }
            ListItem(
                modifier = Modifier.clickable(enabled = !exporting) {
                    exporting = true
                    model.launch { model.exportLibrary(); exporting = false }
                },
                headlineContent = { Text(if (exporting) tr("Exporting…") else tr("Export the whole library…")) },
            )
            ListItem(modifier = Modifier.clickable { model.workbench.importingLibrary = true }, headlineContent = { Text(tr("Add a library file…")) })
        }
        if (config.role.createsApps) section(tr("Files")) { StoredFilesRow(model) }
        section(
            tr("Problems"),
            tr("Error reports go to your server so its administrator can fix what went wrong: only the error, where it happened, the app's version and the system, never your apps or data."),
        ) {
            val context = androidx.compose.ui.platform.LocalContext.current
            var reports by remember { mutableStateOf(ErrorReports.enabled(context)) }
            if (model.onDevice) Note(tr("A library on this device never sends error reports."))
            else toggle(tr("Send error reports"), reports) { reports = it; ErrorReports.setEnabled(context, it) }
            if (config.role.usesTools) {
                ListItem(modifier = Modifier.clickable { open(Page.Debug) }, headlineContent = { Text(tr("Debug log")) })
            }
        }
        section(tr("About")) {
            if (!model.onDevice) {
                var feedback by remember { mutableStateOf(false) }
                ListItem(modifier = Modifier.clickable { feedback = true }, headlineContent = { Text(tr("Send feedback…")) })
                if (feedback) FeedbackDialog(model) { feedback = false }
            }
            // The account's credit, usage and data (/my-account), over Settings' place.
            ListItem(
                modifier = Modifier.clickable {
                    model.config.save()
                    model.workbench.closeSettings()
                    model.workbench.commandSheet = CommandSheet.MyAccount
                },
                headlineContent = { Text(tr("My account")) },
                supportingContent = { Text(tr("Your account: credit, usage and your data")) },
            )
            val uriHandler = androidx.compose.ui.platform.LocalUriHandler.current
            ListItem(
                modifier = Modifier.clickable { uriHandler.openUri(PRIVACY_NOTICE_URL) },
                headlineContent = { Text(tr("Privacy notice")) },
                supportingContent = { Text(tr("What Tinker does with your data, and your rights.")) },
            )
            Info(tr("Version"), BuildConfigVersion.name)
            Info(tr("Engine"), coreVersion())
            Info(tr("Library"), if (model.onDevice) tr("On this device") else model.serverUrl)
            if (!model.onDevice) model.user?.let { u ->
                Info(tr("Account"), u.email)
                Info(tr("Role"), u.accountRole.wire.replace('-', ' ').replaceFirstChar { it.uppercase() })
            }
        }
    }
}

/** The provider, its key and address, and the model. */
private fun LazyListScope.providerSection(model: AppModel) {
    item(key = "provider") {
        val config = model.config
        // The provider the fields edit: the server's when it gives one, else the device's choice.
        val editing = config.activeServerLogin?.provider ?: config.provider
        val own = config.ownLogin
        var key by remember(editing, own) { mutableStateOf(config.apiKey(editing) ?: "") }
        var baseUrl by remember(editing, own) { mutableStateOf(config.baseUrl(editing)) }
        var modelId by remember(editing, own) { mutableStateOf(config.model(editing)) }
        // The context window of the model in `modelId`, as typed; empty: the usual one.
        var window by remember(editing, modelId) {
            mutableStateOf(config.contextWindow(editing, modelId).let { if (it == 0) "" else it.toString() })
        }
        var steps by remember(editing) { mutableStateOf(config.maxSteps(editing).toString()) }
        var models by remember(editing) { mutableStateOf<List<ModelInfo>>(emptyList()) }
        var loading by remember { mutableStateOf(false) }
        var error by remember(editing) { mutableStateOf<String?>(null) }
        val scope = rememberCoroutineScope()
        val info = config.info(config.provider)
        val save = {
            if (config.activeServerLogin == null) {
                config.setApiKey(key, editing)
                config.setBaseUrl(baseUrl, editing)
                steps.toIntOrNull()?.let { config.setMaxSteps(it, editing) }
            }
            config.setModel(modelId, editing)
            parseContextWindow(window)?.let { if (modelId.isNotBlank()) config.setContextWindow(it.toInt(), editing, modelId) }
            config.save()
        }
        // Whatever was typed is kept when Settings closes.
        androidx.compose.runtime.DisposableEffect(editing, own) { onDispose { save() } }

        // The server's model login, asked again on opening (`refreshModelLogin`): when it arrives only now,
        // `editing` changes and the fields show its provider instead of this device's.
        androidx.compose.runtime.LaunchedEffect(Unit) { model.refreshModelLogin() }

        Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            if (config.waitsForConfirmation) Note(ModelConfig.UNCONFIRMED)
            Header(tr("Provider"))
            // Anyone but a guest may use a provider of their own instead of the server's login.
            if (config.serverLogin != null) {
                ListItem(
                    headlineContent = { Text(tr("Use my own provider")) },
                    trailingContent = {
                        Switch(config.ownLogin, { on -> save(); config.useOwnProvider(on) })
                    },
                )
            }
            val summary = config.serverModelSummary
            if (summary != null) {
                ListItem(headlineContent = { Text(if (model.onOwnNode) tr("Your server") else tr("From the server")) }, trailingContent = { Text(summary) })
                Note(tr("The server chooses the model for your account. Turn on Use my own provider to use a key of your own."))
            } else {
                if (model.onOwnNode) Note(tr("Your server gives you no model login yet. On the server, add one with tinker-cli model-logins add and confirm your address with tinker-cli users verify."))
                Choice(tr("Provider"), config.providers.map { it.key to it.label }, config.provider) { save(); config.provider = it; config.save() }
                if (info?.needsKey == true) {
                    OutlinedTextField(
                        key, { key = it }, Modifier.fillMaxWidth(), label = { Text(tr("API key")) }, singleLine = true,
                        visualTransformation = PasswordVisualTransformation(),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                    )
                }
                OutlinedTextField(
                    baseUrl, { baseUrl = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text(tr("Address")) },
                    placeholder = { Text(info?.defaultBaseUrl?.ifEmpty { null } ?: "https://…/v1") },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, autoCorrectEnabled = false),
                )
                Note(
                    if (info?.defaultBaseUrl?.isNotEmpty() == true) tr("Leave the address empty for the provider's own. Keys stay encrypted on this device.")
                    else tr("The address of an OpenAI-compatible endpoint, ending in /v1."),
                )
                OutlinedTextField(
                    steps, { steps = it.filter(Char::isDigit).take(4) }, Modifier.fillMaxWidth(), singleLine = true,
                    label = { Text(tr("Maximum steps per request")) }, placeholder = { Text(ModelConfig.DEFAULT_MAX_STEPS.toString()) },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                )
            }
            // On the server's login only an administrator picks a model it leaves open.
            if (summary == null || (config.activeServerLogin?.model?.isEmpty() == true && config.role.changesModel)) {
                Header(tr("Model"))
                OutlinedTextField(
                    modelId, { modelId = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text(tr("Model id")) },
                    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
                )
                if (models.isNotEmpty()) {
                    Choice(tr("Available models"), models.map { it.id to it.name.ifEmpty { it.id } }, modelId) { modelId = it; save() }
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    OutlinedButton(onClick = {
                        save()
                        loading = true
                        scope.launch {
                            var settings = config.ownSettings(editing)
                            config.activeServerLogin?.let { l -> settings = settings.copy(apiKey = l.apiKey.ifEmpty { null }, baseUrl = l.baseUrl) }
                            try {
                                models = listModels(settings).sortedBy { it.id }
                                error = if (models.isEmpty()) tr("The provider lists no models; type an id instead.") else null
                            } catch (e: CoreException) {
                                error = e.describe()
                            }
                            loading = false
                        }
                    }, enabled = !loading) { Text(if (models.isEmpty()) tr("Load the model list") else tr("Reload the model list")) }
                    if (loading) CircularProgressIndicator(Modifier.padding(start = 12.dp).size(18.dp), strokeWidth = 2.dp)
                }
                error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
                OutlinedTextField(
                    window, { window = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text(tr("Context window (tokens)")) },
                    isError = parseContextWindow(window) == null,
                    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
                )
                if (parseContextWindow(window) == null) {
                    Text(
                        tr("Type a number of tokens from 8,192 to 10,000,000 (such as 200k or 1m), or leave it empty."),
                        color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall,
                    )
                }
                Note(
                    tr(
                        "How much the model reads at once; longer conversations are shortened to fit. Empty: the usual figure for this model, %@ tokens.",
                        "%,d".format(usualContextWindow(editing, modelId).toLong()),
                    ),
                )
            }
        }
    }
}

// MARK: theme

@Composable
private fun ThemeList(model: AppModel) {
    var deleting by remember { mutableStateOf<Theme?>(null) }
    LaunchedEffect(Unit) { model.themes.loadPublic(model.client) }
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 12.dp)) {
        if (model.themes.current?.logo != null) item(key = "corner-picture") {
            Header(tr("Corner picture"))
            CornerArtSettings(model)
            HorizontalDivider(Modifier.padding(vertical = 8.dp))
        }
        items(model.themes.themes.filter { !it.shared }, key = { it.id }) { theme ->
            val chosen = theme.id == model.themes.current?.id
            var menu by remember { mutableStateOf(false) }
            ListItem(
                modifier = Modifier.clip(RoundedCornerShape(12.dp)).clickable { model.themes.select(theme.id) },
                leadingContent = { Swatches(theme) },
                headlineContent = { Text(theme.name, fontWeight = if (chosen) FontWeight.SemiBold else FontWeight.Normal) },
                supportingContent = { themeDetail(theme).takeIf { it.isNotEmpty() }?.let { Text(it, maxLines = 2, overflow = TextOverflow.Ellipsis) } },
                trailingContent = {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        if (chosen) Icon(Icons.Default.Check, contentDescription = tr("In use"), tint = MaterialTheme.colorScheme.primary)
                        if (theme.custom) Box {
                            IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, contentDescription = tr("More")) }
                            DropdownMenu(menu, { menu = false }) {
                                DropdownMenuItem(text = { Text(tr("Delete"), color = MaterialTheme.colorScheme.error) }, onClick = { menu = false; deleting = theme })
                                if (!model.onDevice) ThemePublicItem(model, theme) { menu = false }
                            }
                        }
                    }
                },
            )
        }
        // What other people on the server made public (a server only).
        if (!model.onDevice) sharedThemes(model)
    }
    deleting?.let { t ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text(tr("Delete the theme “%@”?", t.name)) },
            confirmButton = {
                TextButton(onClick = { deleting = null; model.launch { model.themes.removeCustom(t.id, model.client) } }) {
                    Text(tr("Delete"), color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text(tr("Cancel")) } },
        )
    }
}

/** A theme as two small swatches, light and dark: its background with its accent. */
@Composable
fun Swatches(theme: Theme) {
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        for (dark in listOf(false, true)) {
            Box(Modifier.size(28.dp).clip(RoundedCornerShape(8.dp)).background(theme.color("--tk-bg", dark) ?: Color.Gray), Alignment.Center) {
                Box(Modifier.size(12.dp).clip(RoundedCornerShape(50)).background(theme.color("--tk-accent", dark) ?: Color.Gray))
            }
        }
    }
}

// MARK: shared folders

/** Settings → Shared folders (SharedFoldersView in SharedFolders.swift). */
@Composable
private fun SharedFoldersPage(model: AppModel) {
    val folders = model.folders
    var picked by remember { mutableStateOf<android.net.Uri?>(null) }
    var name by remember { mutableStateOf("") }
    var stopping by remember { mutableStateOf<SharedFolders.Entry?>(null) }
    val pick = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree(),
    ) { uri ->
        if (uri != null) {
            picked = uri
            name = uniffi.tinker_ffi.folderName(runCatching { folders.placeOf(uri) }.getOrDefault(""))
        }
    }
    LazyColumn(Modifier.fillMaxSize()) {
        items(folders.entries, key = { it.name }) { e ->
            ListItem(
                headlineContent = { Text(e.name) },
                supportingContent = { Text(e.place) },
                trailingContent = { TextButton(onClick = { stopping = e }) { Text(tr("Stop sharing")) } },
            )
        }
        item {
            ListItem(modifier = Modifier.clickable { pick.launch(null) }, leadingContent = { Icon(Icons.Default.Add, contentDescription = null) },
                headlineContent = { Text(tr("Share a folder…")) })
            Note(tr("The assistant and your apps can list, search, read and add files in these folders, and nothing outside them. Deleting a file asks every time."))
        }
    }
    picked?.let { uri ->
        AlertDialog(
            onDismissRequest = { picked = null },
            title = { Text(tr("Name for the folder")) },
            text = {
                Column {
                    Text(tr("The assistant and apps use this name."))
                    OutlinedTextField(name, { name = it }, Modifier.padding(top = 12.dp), singleLine = true, label = { Text(tr("Name")) })
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    picked = null
                    try {
                        folders.add(uri, name)
                    } catch (e: SecurityException) {
                        model.show(tr("Could not share it: %@", e.message))
                    }
                }) { Text(tr("Share")) }
            },
            dismissButton = { TextButton(onClick = { picked = null }) { Text(tr("Cancel")) } },
        )
    }
    stopping?.let { e ->
        AlertDialog(
            onDismissRequest = { stopping = null },
            title = { Text(tr("Stop sharing “%@”?", e.name)) },
            text = { Text(tr("The assistant and apps can no longer reach it. The folder and its files stay as they are.")) },
            confirmButton = { TextButton(onClick = { stopping = null; folders.remove(e.name) }) { Text(tr("Stop sharing")) } },
            dismissButton = { TextButton(onClick = { stopping = null }) { Text(tr("Cancel")) } },
        )
    }
}

// MARK: files

/** How many files and folders are stored, and "Delete all my files" behind a warning whose
 *  Delete forever stays off until "I understand" is ticked (the desktop's Settings > Library > Files). */
@Composable
internal fun StoredFilesRow(model: AppModel) {
    var count by remember { mutableStateOf<FileCount?>(null) }
    var warning by remember { mutableStateOf(false) }
    // Counted after the page shows, as the library may be a server.
    LaunchedEffect(Unit) { count = runCatching { model.call { it.countFiles() } }.getOrNull() }
    val n = count
    fun files(c: FileCount) = if (c.files == 1) tr("1 file") else tr("%lld files", c.files)
    fun folders(c: FileCount) = if (c.folders == 1) tr("1 folder") else tr("%lld folders", c.folders)
    ListItem(
        headlineContent = { Text(tr("Delete all my files")) },
        supportingContent = { Text(n?.let { "${files(it)} · ${folders(it)}" } ?: "…") },
        trailingContent = {
            TextButton(onClick = { warning = true }, enabled = n != null && (n.files > 0 || n.folders > 0)) {
                Text(tr("Delete…"), color = MaterialTheme.colorScheme.error)
            }
        },
    )
    if (warning && n != null) {
        var understood by remember { mutableStateOf(false) }
        AlertDialog(
            onDismissRequest = { warning = false },
            icon = { Text("⚠", style = MaterialTheme.typography.headlineMedium, color = MaterialTheme.colorScheme.error) },
            title = { Text(tr("Delete all your files?"), color = MaterialTheme.colorScheme.error) },
            text = {
                Column {
                    Text(tr("This will permanently delete %@ and %@, including every file you added in /files or attached to a request. They cannot be recovered. They are gone forever, with no undo and no trash. Apps that use these files will no longer find them.", files(n), folders(n)))
                    Row(Modifier.padding(top = 12.dp).clickable { understood = !understood }, verticalAlignment = Alignment.CenterVertically) {
                        androidx.compose.material3.Checkbox(understood, { understood = it })
                        Text(tr("I understand my files will be deleted forever"), fontWeight = FontWeight.SemiBold)
                    }
                }
            },
            confirmButton = {
                TextButton(enabled = understood, onClick = {
                    warning = false
                    model.launch {
                        try {
                            count = model.call { it.clearFiles() }
                        } catch (e: ApiError) {
                            model.show(e.message ?: "")
                        }
                    }
                }) { Text(tr("Delete forever"), color = if (understood) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant) }
            },
            // Cancel is the default: nothing confirms it by accident.
            dismissButton = { TextButton(onClick = { warning = false }) { Text(tr("Cancel")) } },
        )
    }
}

// MARK: pieces

private fun LazyListScope.section(title: String, footer: String? = null, content: @Composable () -> Unit) {
    item(key = title) {
        Column(Modifier.padding(vertical = 8.dp)) {
            Header(title)
            content()
            footer?.let { Note(it) }
        }
        HorizontalDivider(Modifier.padding(horizontal = 16.dp))
    }
}

/** A label and its value, on one line. */
@Composable
private fun Info(label: String, value: String) {
    ListItem(headlineContent = { Text(label) }, trailingContent = { Text(value) })
}

@Composable
internal fun Header(text: String) {
    Text(
        text.uppercase(), Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
        style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
internal fun Note(text: String) {
    Text(text, Modifier.padding(horizontal = 16.dp, vertical = 4.dp), style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun toggle(label: String, on: Boolean, set: (Boolean) -> Unit) {
    ListItem(
        modifier = Modifier.clickable { set(!on) },
        headlineContent = { Text(label) },
        trailingContent = { Switch(on, set) },
    )
}

/** A value from a list, in a menu: `options` are (value, label). */
@Composable
private fun Choice(label: String, options: List<Pair<String, String>>, value: String, choose: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        OutlinedButton(onClick = { open = true }, Modifier.fillMaxWidth()) {
            Text(label, Modifier.weight(1f), color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(options.firstOrNull { it.first == value }?.second ?: value, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Icon(Icons.Default.ArrowDropDown, contentDescription = null)
        }
        DropdownMenu(open, { open = false }, Modifier.heightIn(max = 420.dp)) {
            for ((v, l) in options) DropdownMenuItem(text = { Text(l) }, onClick = { open = false; choose(v) })
        }
    }
}
