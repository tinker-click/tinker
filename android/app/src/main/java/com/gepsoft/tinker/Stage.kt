package com.gepsoft.tinker

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.material3.TextButton
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.offset
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics

/**
 * The stage (StageView.swift): the app on screen, the model's answer while it
 * works, and the message box. Empty, it shows only the wordmark and the message
 * box, which moves to the bottom once a request is sent.
 */
@Composable
fun StageView(model: AppModel, session: StageSession, modifier: Modifier = Modifier) {
    val shown = session.shown
    val full = model.workbench.fullScreen && shown != null
    var answerHidden by remember(shown?.version) { mutableStateOf(false) }
    // "Let me see the application": the panel steps aside for the rest of the turn; each turn starts with it again.
    var peeking by remember(session) { mutableStateOf(false) }
    LaunchedEffect(session.busy) { peeking = false }
    Box(modifier.fillMaxSize()) {
        // The theme's picture in its corner, while no app covers the stage.
        if (shown == null) CornerArt(model)
        Column(Modifier.fillMaxSize().imePadding()) {
            Box(Modifier.weight(1f).fillMaxWidth()) {
                when {
                    shown != null -> WindowsStage(model, session, shown)
                    session.isIdle -> BoxWithConstraints(Modifier.fillMaxSize()) {
                        // With the keyboard up on a phone the height is short: the message box and its
                        // suggestions keep it, and the wordmark and welcome tour step aside.
                        val roomy = maxHeight >= 420.dp
                        Column(
                            Modifier.fillMaxSize().padding(horizontal = 24.dp, vertical = if (roomy) 24.dp else 8.dp),
                            verticalArrangement = Arrangement.Center,
                            horizontalAlignment = Alignment.CenterHorizontally,
                        ) {
                            // Files added from here being stored (a camera raw photo or a large picture made
                            // fit): the fire, in the wordmark's place, with what is going on under it.
                            val processing = model.processing
                            if (processing != null) {
                                Fire(size = if (roomy) 160.dp else 72.dp)
                                Text(processing, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 8.dp, bottom = 16.dp))
                            } else if (roomy) {
                                Wordmark(Modifier.height(56.dp))
                                Spacer(Modifier.height(32.dp))
                            }
                            Composer(model, session, Modifier.widthIn(max = 720.dp).fillMaxWidth())
                            // The welcome tour, until the person sends a request of their own or skips it.
                            if (!model.welcomed && roomy) SampleChips(model, session, Modifier.padding(top = 24.dp).widthIn(max = 720.dp))
                        }
                    }
                    // No app yet: the answer has the stage, and the fire until it comes (the desktop's thinking orb).
                    else -> Box(Modifier.fillMaxSize()) {
                        if (session.busy && session.answer.isBlank()) Fire(Modifier.align(Alignment.Center), size = 220.dp)
                        Column(
                            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 16.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                        ) {
                            Column(Modifier.widthIn(max = 760.dp).fillMaxWidth()) { Progress(model, session, full = true) }
                        }
                    }
                }
                // While the model works on an app: the fire over it, which fades and stops taking taps, as on
                // the desktop; a tap lifts it for the rest of the turn (the desktop's "let me see the application").
                if (shown != null && session.busy && !peeking && model.processing == null) FireVeil(null, onTap = { peeking = true })
                // Files added from the message box being stored: the fire over the stage, as on the desktop.
                if (!session.isIdle) model.processing?.let { FireVeil(it) }
                // Over the app: what the model is doing, its answer, or a problem.
                if (shown != null && !answerHidden && !(peeking && session.busy) && (session.busy || session.answer.isNotBlank() || session.problem != null)) {
                    Surface(
                        Modifier.align(Alignment.BottomCenter).padding(start = LocalCornerInset.current).padding(12.dp).widthIn(max = 760.dp).fillMaxWidth().heightIn(max = 280.dp),
                        shape = RoundedCornerShape(18.dp), tonalElevation = 3.dp, shadowElevation = 8.dp,
                    ) {
                        Box {
                            Column(Modifier.verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 40.dp, top = 12.dp, bottom = 12.dp)) {
                                Progress(model, session, full = false)
                                if (session.busy) PeekOffer { peeking = true }
                            }
                            if (!session.busy) {
                                IconButton(onClick = { answerHidden = true }, Modifier.align(Alignment.TopEnd)) {
                                    Icon(Icons.Default.Close, contentDescription = tr("Hide"), Modifier.size(18.dp))
                                }
                            }
                        }
                    }
                }
            }
            session.choices?.let {
                Box(Modifier.fillMaxWidth(), Alignment.Center) { ChoicePanel(model, session, it) }
            }
            session.toolReview?.let { key(it) { ToolReviewDialog(session, it) } }
            session.partReview?.let { key(it) { PartReviewDialog(session, it) } }
            if (!session.isIdle && !full) {
                Composer(
                    model, session,
                    // Clear of the person's picture in the corner on a wide screen (LocalCornerInset).
                    Modifier.align(Alignment.CenterHorizontally).padding(start = LocalCornerInset.current)
                        .padding(horizontal = 16.dp, vertical = 10.dp).widthIn(max = 760.dp).fillMaxWidth(),
                )
            }
        }
        // Full screen: the app alone, until Back or this button.
        if (full) {
            Surface(
                onClick = { model.workbench.fullScreen = false }, Modifier.align(Alignment.TopEnd).padding(10.dp),
                shape = RoundedCornerShape(50), tonalElevation = 3.dp, shadowElevation = 4.dp,
            ) {
                Text(tr("Exit full screen"), Modifier.padding(horizontal = 14.dp, vertical = 8.dp), style = MaterialTheme.typography.labelLarge)
            }
        }
        // A web page over the stage; the app keeps running beneath it.
        session.browser?.let { page ->
            BrowserPane(page, model.wideScreen, close = { session.closeBrowser() }, Modifier.imePadding(),
                save = if (model.role.createsApps) ({ model.launch { model.saveWebPage(page.url) } }) else null)
            androidx.activity.compose.BackHandler {
                if (page.canGoBack) page.webView.goBack() else session.closeBrowser()
            }
        }
    }
}

/** Every 15 s of a turn, a quiet offer shows for 4 s to move the panel off the app while the work goes on
 *  (the desktop's "Continue processing but let me see the application" over its waiting veil). */
@Composable
private fun PeekOffer(peek: () -> Unit) {
    var showing by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        while (true) {
            kotlinx.coroutines.delay(15_000)
            showing = true
            kotlinx.coroutines.delay(4_000)
            showing = false
        }
    }
    if (showing) {
        TextButton(onClick = peek, Modifier.padding(top = 4.dp)) {
            Text(tr("Continue processing but let me see the application"), style = MaterialTheme.typography.bodySmall)
        }
    }
}

/** What the model is doing, its answer, and any problem (with Model settings when it can fix it). */
@Composable
private fun Progress(model: AppModel, session: StageSession, full: Boolean) {
    // Tapping what the model is doing shows what it is saying (Chatter.kt), until the turn ends.
    var chatter by remember { mutableStateOf(false) }
    LaunchedEffect(session.busy) { if (!session.busy) chatter = false }
    session.activity?.let { label ->
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.padding(bottom = 8.dp).clip(RoundedCornerShape(8.dp))
                .clickable(onClickLabel = tr("Shows what the model is saying")) { chatter = !chatter },
        ) {
            CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
            Spacer(Modifier.width(10.dp))
            Text(label, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (chatter) ChatterBox(Modifier.padding(bottom = 8.dp))
    }
    if (session.answer.isNotBlank()) {
        MarkdownText(session.answer, style = if (full) MaterialTheme.typography.bodyLarge else MaterialTheme.typography.bodyMedium)
    }
    session.problem?.let { text ->
        Text(text, color = MaterialTheme.colorScheme.error, modifier = Modifier.padding(top = 6.dp))
        if (session.needsSetup) {
            OutlinedButton(onClick = { model.workbench.showSettings = true }, Modifier.padding(top = 8.dp)) { Text(tr("Model settings")) }
        }
    }
}

/** A suggestion while typing a request: an earlier request, or a saved app to open. */
private sealed interface Suggestion {
    data class Prompt(val text: String) : Suggestion
    data class App(val app: AppSummary) : Suggestion
    /** The prompt coach has questions for the request (Coach.kt). */
    data object Coach : Suggestion
}

/** The message box: send a request (Return or the arrow), run a slash command, or stop the
 *  request in progress. Typing "/" lists the commands that match; ☰ shows them all. While a
 *  request is typed, earlier requests and saved apps that match are suggested, and ↑/↓ on a
 *  hardware keyboard step through earlier requests (StageView.swift's Composer). */
@Composable
private fun Composer(model: AppModel, session: StageSession, modifier: Modifier = Modifier) {
    var text by remember(session) { mutableStateOf(TextFieldValue(session.draft)) }
    // A command can put an earlier request in the box (/prompts-show).
    LaunchedEffect(session.draft) {
        if (session.draft != text.text) text = TextFieldValue(session.draft, TextRange(session.draft.length))
    }
    val set = { v: String -> text = TextFieldValue(v, TextRange(v.length)); session.draft = v }
    val ctx = remember(session) { CommandContext(model, session) }
    val focus = LocalFocusManager.current
    // A command name being typed (no space yet): the commands it may be.
    val typing = text.text.trimStart().takeIf { (it.startsWith("/") || it.startsWith("\\")) && it.none { c -> c.isWhitespace() } }
    val suggestions = typing?.let { t -> SlashCommands.matching(t, ctx).filter { SlashCommands.plain(SlashCommands.shownName(it)) != SlashCommands.plain(t) } } ?: emptyList()
    var menu by remember { mutableStateOf(false) }
    /** The message box in the window: the hamburger's menus are placed around it (ComposerMenus.kt). */
    var boxBounds by remember { mutableStateOf<androidx.compose.ui.geometry.Rect?>(null) }
    // The prompt coach's questions for what is in the box (Coach.kt); typing takes over from them.
    val coach = remember(session) { ComposerCoach(model, session) }
    LaunchedEffect(text.text) {
        coach.typed(text.text)
        coach.clarify(text.text)
    }
    // Word, text and code files picked to go to the model with the next request (Attachments.kt).
    val context = androidx.compose.ui.platform.LocalContext.current
    val attach = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.OpenMultipleDocuments(),
    ) { uris -> if (uris.isNotEmpty()) model.launch { session.attachFiles(context, uris) } }
    // Pictures from the system's photo picker (no permission needed), up to the limit of one request.
    val photos = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.PickMultipleVisualMedia(AttachedPictures.MAX),
    ) { uris -> if (uris.isNotEmpty()) model.launch { session.attachPhotos(context, uris) } }
    /** The paperclip's menu: Photos, Files, and Paste Picture when the clipboard holds one. */
    var attachMenu by remember { mutableStateOf(false) }

    // Earlier requests, newest first: suggested while typing, and ↑/↓ steps through them.
    var recent by remember { mutableStateOf<List<String>>(emptyList()) }
    LaunchedEffect(Unit) { recent = runCatching { model.call { it.recentPrompts(50) } }.getOrDefault(emptyList()) }
    var focused by remember { mutableStateOf(false) }
    /** While stepping through earlier requests: which one, and what was typed before. */
    var historyIndex by remember { mutableStateOf<Int?>(null) }
    var typedBefore by remember { mutableStateOf("") }
    val q = text.text.trim()
    val matches: List<Suggestion> = if (!focused || historyIndex != null || q.length < 2 || session.busy || typing != null || q.startsWith("/") || q.startsWith("\\")) {
        emptyList()
    } else {
        val apps = model.apps.filter { it.title.contains(q, ignoreCase = true) }.take(3).map { Suggestion.App(it) }
        val prompts = recent.filter { it.contains(q, ignoreCase = true) && !it.equals(q, ignoreCase = true) }
            .take(4 - apps.size).map { Suggestion.Prompt(it) }
        // The coach's ✎ row: after the apps, before earlier requests.
        val hint = listOfNotNull(Suggestion.Coach.takeIf { coach.hint(text.text) != null })
        apps + hint + prompts
    }
    val choose = { s: Suggestion ->
        when (s) {
            is Suggestion.Prompt -> set(s.text)
            is Suggestion.App -> {
                set("")
                focus.clearFocus()
                model.workbench.open(s.app.id)
            }
            Suggestion.Coach -> coach.hint(text.text)?.let { set(coach.suggest(it, text.text)) }
        }
    }
    /** ↑ (1) goes back through earlier requests, ↓ (-1) forward; past the newest is what was being typed. */
    val step = step@{ by: Int ->
        val i = historyIndex
        if (recent.isEmpty()) return@step false
        if (i == null) {
            if (by != 1 || text.text.contains('\n')) return@step false
            typedBefore = text.text
            historyIndex = 0
            set(recent[0])
            return@step true
        }
        val n = i + by
        when {
            n < 0 -> { historyIndex = null; set(typedBefore) }
            n < recent.size -> { historyIndex = n; set(recent[n]) }
        }
        true
    }

    val run = { typed: String ->
        set("")
        SlashCommands.handle(typed, ctx)
        focus.clearFocus()
    }
    /** A command from the list: one that takes an argument waits for it. */
    val pick = { c: SlashCommand ->
        menu = false
        if (c.argument != null) set(SlashCommands.shownName(c) + " ") else run(SlashCommands.shownName(c))
    }
    val submit = submit@{
        val typed = text.text
        if (typed.isBlank()) return@submit
        // With the coach asking first, a short first request opens its questions instead of going.
        if (coach.holds(typed) { set(it) }) return@submit
        if (suggestions.isNotEmpty() && SlashCommands.find(typed.trim()) == null) return@submit pick(suggestions.first())
        if (SlashCommands.handle(typed, ctx)) {
            set("")
            focus.clearFocus()
        } else if (!session.busy) {
            session.send(typed)
            recent = listOf(typed.trim()) + recent.filter { it != typed.trim() }
            historyIndex = null
            set("")
            // The keyboard goes away after sending, so the result is visible.
            focus.clearFocus()
        }
    }
    // The suggestions take only the height left once the message box has its own, so the
    // on-screen keyboard shortens the list (it scrolls) instead of squashing the box.
    Column(modifier) {
        if (suggestions.isNotEmpty()) {
            Surface(Modifier.weight(1f, fill = false).fillMaxWidth().padding(bottom = 8.dp), shape = RoundedCornerShape(18.dp), tonalElevation = 3.dp, shadowElevation = 4.dp) {
                Column(Modifier.heightIn(max = 300.dp).verticalScroll(rememberScrollState()).padding(vertical = 6.dp)) {
                    for (c in suggestions) CommandRow(c, Modifier.clickable { pick(c) })
                }
            }
        } else if (matches.isNotEmpty()) {
            Surface(Modifier.weight(1f, fill = false).fillMaxWidth().padding(bottom = 8.dp), shape = RoundedCornerShape(18.dp), tonalElevation = 3.dp, shadowElevation = 4.dp) {
                Column(Modifier.heightIn(max = 300.dp).verticalScroll(rememberScrollState()).padding(vertical = 4.dp)) {
                    for (s in matches) {
                        if (s is Suggestion.Coach) Row(
                            Modifier.fillMaxWidth().clickable { choose(s) }.padding(horizontal = 16.dp, vertical = 10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) { CoachSuggestionRow() }
                        else Row(
                            Modifier.fillMaxWidth().clickable { choose(s) }.padding(horizontal = 16.dp, vertical = 10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(
                                if (s is Suggestion.App) Icons.AutoMirrored.Filled.List else Icons.Default.Refresh,
                                contentDescription = null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            Text(
                                when (s) { is Suggestion.App -> s.app.title; is Suggestion.Prompt -> s.text; Suggestion.Coach -> "" },
                                Modifier.padding(start = 12.dp), maxLines = 1, overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
            }
        }
        DesignAsk(model, session)
        coach.flow?.takeIf { it.ask }?.let { flow ->
            CoachStrip(flow, { q, o -> coach.pick(q, o)?.let(set) }, { coach.send(anyway = false) { submit() } },
                { coach.send(anyway = true) { submit() } }, { coach.flow = null }, Modifier.padding(bottom = 8.dp))
        }
        AttachmentChips(session, Modifier.padding(bottom = 6.dp))
        // The box.
        Box {
        Surface(
            Modifier.fillMaxWidth().onGloballyPositioned { boxBounds = it.boundsInWindow() },
            shape = RoundedCornerShape(26.dp), tonalElevation = 2.dp, shadowElevation = 2.dp,
        ) {
            val tools = @Composable {
                Box(Modifier.padding(bottom = 4.dp)) {
                    IconButton(onClick = { focus.clearFocus(); menu = !menu }) { Icon(Icons.Default.Menu, contentDescription = tr("Commands")) }
                    if (menu) boxBounds?.let { box -> ComposerMenus(model, session, box, { typed -> run(typed) }, { menu = false }) {
                        for ((title, commands) in SlashCommands.menu(ctx)) {
                            Text(title.uppercase(), Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                                style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            for (c in commands) {
                                DropdownMenuItem(
                                    text = { Text(SlashCommands.about(c).ifEmpty { SlashCommands.shownName(c) }, maxLines = 1) },
                                    leadingIcon = { Text(SlashCommands.shownName(c), fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall) },
                                    onClick = { pick(c) },
                                )
                            }
                        }
                    } }
                }
                Box(Modifier.padding(bottom = 4.dp)) {
                    IconButton(onClick = { attachMenu = true }) {
                        Icon(PaperclipIcon, contentDescription = tr("Attach files"), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    DropdownMenu(attachMenu, { attachMenu = false }) {
                        DropdownMenuItem(text = { Text(tr("Photos")) }, onClick = {
                            attachMenu = false
                            photos.launch(androidx.activity.result.PickVisualMediaRequest(
                                androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia.ImageOnly))
                        })
                        DropdownMenuItem(text = { Text(tr("Files")) }, onClick = {
                            attachMenu = false
                            attach.launch(arrayOf("*/*"))
                        })
                        if (clipboardHasPicture(context)) {
                            DropdownMenuItem(text = { Text(tr("Paste Picture")) }, onClick = {
                                attachMenu = false
                                model.launch { session.pastePictures(context) }
                            })
                        }
                    }
                }
                if (model.role.usesModel && model.chatOn) {
                    IconButton(onClick = { model.workbench.commandSheet = CommandSheet.Chat }, Modifier.padding(bottom = 4.dp)) {
                        Icon(AskIcon, contentDescription = tr("Ask a question"), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                // The prompts that made the app on screen, once it is in the library.
                if (session.shown?.appId != null) {
                    IconButton(onClick = { model.workbench.commandSheet = CommandSheet.AppPrompts }, Modifier.padding(bottom = 4.dp)) {
                        Icon(DocumentIcon, contentDescription = tr("This app's prompts"), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
            val field = @Composable { modifier: Modifier ->
                TextField(
                    text, {
                        // Typing over an earlier request makes it a new one.
                        historyIndex?.let { i -> if (it.text != recent.getOrNull(i)) historyIndex = null }
                        text = it
                        session.draft = it.text
                    },
                    // A hardware keyboard (or the on-screen one's Enter) sends; Shift+Enter adds a line;
                    // ↑/↓ step through earlier requests.
                    modifier.onFocusChanged { focused = it.isFocused }.onPreviewKeyEvent { e ->
                        when {
                            e.key == Key.Enter && !e.isShiftPressed -> {
                                if (e.type == KeyEventType.KeyDown) submit()
                                true
                            }
                            (e.key == Key.DirectionUp || e.key == Key.DirectionDown) && suggestions.isEmpty() ->
                                if (e.type == KeyEventType.KeyDown) step(if (e.key == Key.DirectionUp) 1 else -1)
                                else historyIndex != null
                            else -> false
                        }
                    },
                    placeholder = { Text(if (session.shown == null) tr("Make something new today…") else tr("Ask for a change…")) },
                    maxLines = 6,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                    keyboardActions = KeyboardActions(onSend = { submit() }),
                    colors = TextFieldDefaults.colors(
                        focusedContainerColor = Color.Transparent, unfocusedContainerColor = Color.Transparent,
                        focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
                    ),
                )
            }
            val send = @Composable {
                val canSend = session.busy || text.text.isNotBlank()
                FilledIconButton(
                    onClick = { if (session.busy) session.stop() else submit() },
                    enabled = canSend, modifier = Modifier.padding(bottom = 6.dp),
                ) {
                    if (session.busy) {
                        Box(Modifier.size(12.dp).background(MaterialTheme.colorScheme.onPrimary, RoundedCornerShape(2.dp)))
                    } else {
                        Icon(Icons.AutoMirrored.Filled.Send, contentDescription = tr("Send"))
                    }
                }
            }
            // On a narrow phone the buttons leave the text too little room, so they move
            // under it, with Send at the right.
            val buttons = 2 + (if (model.role.usesModel && model.chatOn) 1 else 0) + (if (session.shown?.appId != null) 1 else 0)
            BoxWithConstraints {
                if (maxWidth - 12.dp - 48.dp * (buttons + 1) < 220.dp) {
                    Column(Modifier.padding(start = 6.dp, end = 6.dp, top = 4.dp)) {
                        field(Modifier.fillMaxWidth())
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            tools()
                            Spacer(Modifier.weight(1f))
                            send()
                        }
                    }
                } else {
                    Row(verticalAlignment = Alignment.Bottom, modifier = Modifier.padding(start = 6.dp, end = 6.dp)) {
                        tools()
                        field(Modifier.weight(1f))
                        send()
                    }
                }
            }
        }
        }
        coach.flow?.takeIf { !it.ask }?.let { flow ->
            CoachStrip(flow, { q, o -> coach.pick(q, o)?.let(set) }, {}, {}, { coach.flow = null }, Modifier.padding(top = 8.dp))
        }
    }
    if (!model.config.isReady && session.isIdle && model.role.usesModel) {
        Text(
            tr("Set up a model in Model and settings to make apps."),
            Modifier.padding(top = 10.dp).clickable { model.workbench.showSettings = true },
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary,
        )
    }
}

/** Saved apps that may already do what was asked: open one, or create a new one. */
@Composable
private fun ChoicePanel(model: AppModel, session: StageSession, choices: List<RankedApp>) {
    Surface(
        Modifier.padding(horizontal = 16.dp).widthIn(max = 760.dp).fillMaxWidth(),
        shape = RoundedCornerShape(18.dp), tonalElevation = 3.dp,
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(if (session.choosingLike) tr("Several saved apps fit that name.") else tr("These saved apps may already do what you asked."), style = MaterialTheme.typography.titleSmall)
            choices.forEachIndexed { n, c ->
                Row(
                    Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).clickable { session.choose(c) }.padding(6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("${n + 1}", fontWeight = FontWeight.SemiBold, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.width(24.dp))
                    AppPicture(c.app.title, model.thumbs[c.app.id], Modifier.width(72.dp), corner = 8.dp)
                    Column(Modifier.padding(start = 12.dp).weight(1f)) {
                        Text(c.app.title, fontWeight = FontWeight.Medium)
                        Text(c.app.prompt.split(" → ").first(), style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                    }
                }
            }
            Button(onClick = { session.choose(null) }) { Text(if (session.choosingLike) tr("Cancel") else tr("Create a new one")) }
        }
    }
}

/** What the prompt clarifier said of a tool or a part, for the reviews: its chance that the request
 *  needs it, when it was asked, and what was decided ("Clarifier: 82% · Needed"); null for nothing. */
private fun saidText(said: uniffi.tinker_ffi.ClarifierSaid?): String? {
    if (said == null) return null
    val note = when (said.note) {
        "needed" -> tr("Needed")
        "not_needed" -> tr("Not needed")
        "silent" -> tr("The clarifier did not say")
        "unanswered" -> tr("No answer from the clarifier")
        "used" -> tr("Already used in this conversation")
        "kept" -> tr("Asked for, or needed by the app on screen")
        "always" -> tr("Always included")
        "shows" -> tr("Shows the app")
        "other_shows" -> tr("The other tool shows the app")
        "inside" -> tr("Inside a part that is left out")
        "windows" -> tr("Only with more than one window")
        "no_tools" -> tr("None of its tools is offered")
        "guide" -> tr("The guide to the tool that shows the app")
        else -> null
    }
    val p = said.p ?: return note
    val chance = "${tr("Clarifier")}: ${Math.round(p * 100)}%"
    return if (note != null) "$chance · $note" else chance
}

/** The line under a review row with what the prompt clarifier said, if anything. */
@Composable
private fun SaidLine(said: uniffi.tinker_ffi.ClarifierSaid?) {
    saidText(said)?.let {
        Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** The `/model-tools` review: the tools the prompt clarifier picked for this request, on, above
 *  those it left out, off, each with what the clarifier said of it. Continue asks the model with the
 *  tools that are on; Stop ends the request. */
@Composable
private fun ToolReviewDialog(session: StageSession, review: StageSession.ToolReview) {
    var on by remember { mutableStateOf(review.selected.toSet()) }
    val about = remember(review) {
        uniffi.tinker_ffi.modelToolInfos(review.selected + review.unselected).associate { it.name to it.description }
    }
    // The tools that show an app, together at the top: exactly one of them stays on.
    val all = review.selected + review.unselected
    val shows = StageSession.SHOW_APP.filter { it in all }
    val selected = review.selected.filter { it !in StageSession.SHOW_APP }
    val unselected = review.unselected.filter { it !in StageSession.SHOW_APP }
    @Composable fun row(name: String) {
        Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(name, fontFamily = FontFamily.Monospace)
                about[name]?.takeIf { it.isNotEmpty() }?.let {
                    Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 3, overflow = TextOverflow.Ellipsis)
                }
                SaidLine(review.said[name])
            }
            androidx.compose.material3.Switch(name in on,
                onCheckedChange = { want ->
                    on = if (name in shows) {
                        // Never both and never neither: the other one takes the opposite state.
                        val other = shows.firstOrNull { it != name }
                        when {
                            other == null -> on
                            want -> on + name - other
                            else -> on - name + other
                        }
                    } else if (want) on + name else on - name
                })
        }
    }
    androidx.compose.material3.AlertDialog(
        onDismissRequest = {},
        properties = androidx.compose.ui.window.DialogProperties(dismissOnBackPress = false, dismissOnClickOutside = false),
        title = { Text(tr("Tools for this request")) },
        text = {
            Column(Modifier.heightIn(max = 480.dp).verticalScroll(rememberScrollState())) {
                Text(tr("The prompt clarifier picked the tools at the top for this request. Turn any tool on or off, then continue. This only changes this request."),
                    style = MaterialTheme.typography.bodySmall)
                if (shows.isNotEmpty()) {
                    Spacer(Modifier.height(12.dp))
                    Text(tr("Shows the app (one of the two)"), style = MaterialTheme.typography.titleSmall)
                    shows.forEach { row(it) }
                }
                Spacer(Modifier.height(12.dp))
                Text(tr("Selected by the clarifier"), style = MaterialTheme.typography.titleSmall)
                selected.forEach { row(it) }
                Spacer(Modifier.height(12.dp))
                Text(tr("Not selected"), style = MaterialTheme.typography.titleSmall)
                if (unselected.isEmpty()) Text(tr("None."), color = MaterialTheme.colorScheme.onSurfaceVariant)
                unselected.forEach { row(it) }
            }
        },
        confirmButton = { Button(onClick = { session.answerToolReview(on.toList()) }) { Text(tr("Continue")) } },
        dismissButton = { TextButton(onClick = { session.stop() }) { Text(tr("Stop")) } },
    )
}

/** The `/prompt-select-system` review: the parts of the prompt the prompt clarifier picked for this
 *  request, on, above those it left out, off, each with what the clarifier said of it; a part inside
 *  another is named after it. Continue sends the parts that are on; Stop ends the request. */
@Composable
private fun PartReviewDialog(session: StageSession, parts: List<uniffi.tinker_ffi.PromptPartChoice>) {
    var on by remember { mutableStateOf(parts.filter { it.selected }.map { it.index }.toSet()) }
    // Each part with its name ("Games › Scores"), from the levels of the headings before it.
    val named = remember(parts) {
        val path = ArrayDeque<uniffi.tinker_ffi.PromptPartChoice>()
        parts.map { p ->
            while (path.isNotEmpty() && path.last().level >= p.level) path.removeLast()
            val name = (path.map { it.title } + p.title).joinToString(" › ")
            path.addLast(p)
            p to name
        }
    }
    @Composable fun row(p: uniffi.tinker_ffi.PromptPartChoice, name: String) {
        Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(name)
                SaidLine(p.said)
            }
            androidx.compose.material3.Switch(p.index in on,
                onCheckedChange = { want -> on = if (want) on + p.index else on - p.index })
        }
    }
    androidx.compose.material3.AlertDialog(
        onDismissRequest = {},
        properties = androidx.compose.ui.window.DialogProperties(dismissOnBackPress = false, dismissOnClickOutside = false),
        title = { Text(tr("Prompt parts for this request")) },
        text = {
            Column(Modifier.heightIn(max = 480.dp).verticalScroll(rememberScrollState())) {
                Text(tr("The prompt clarifier picked the parts at the top for this request. Turn any part on or off, then continue. A part inside one that is off is left out with it. This only changes this request."),
                    style = MaterialTheme.typography.bodySmall)
                Spacer(Modifier.height(12.dp))
                Text(tr("Selected by the clarifier"), style = MaterialTheme.typography.titleSmall)
                named.filter { it.first.selected }.forEach { (p, name) -> row(p, name) }
                Spacer(Modifier.height(12.dp))
                Text(tr("Not selected"), style = MaterialTheme.typography.titleSmall)
                val left = named.filter { !it.first.selected }
                if (left.isEmpty()) Text(tr("None."), color = MaterialTheme.colorScheme.onSurfaceVariant)
                left.forEach { (p, name) -> row(p, name) }
            }
        },
        confirmButton = {
            Button(onClick = { session.answerPartReview(parts.map { it.index }.filter { it in on }) }) { Text(tr("Continue")) }
        },
        dismissButton = { TextButton(onClick = { session.stop() }) { Text(tr("Stop")) } },
    )
}

// MARK: Markdown

/** The model's answer, with the Markdown it uses: headings, lists, bold, italics,
 *  inline code and code blocks (MarkdownView.swift). */
@Composable
fun MarkdownText(source: String, style: androidx.compose.ui.text.TextStyle = MaterialTheme.typography.bodyLarge) {
    val code = MaterialTheme.colorScheme.surfaceVariant
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        for (block in blocks(source)) {
            when (block) {
                is Block.Code -> Text(
                    block.text,
                    Modifier.fillMaxWidth().background(code, RoundedCornerShape(8.dp)).horizontalScroll(rememberScrollState()).padding(10.dp),
                    style = style.copy(fontFamily = FontFamily.Monospace, fontSize = 13.sp), softWrap = false,
                )
                is Block.Heading -> Text(
                    inline(block.text, code), fontWeight = FontWeight.Bold,
                    style = when (block.level) {
                        1 -> MaterialTheme.typography.titleLarge
                        2 -> MaterialTheme.typography.titleMedium
                        else -> MaterialTheme.typography.titleSmall
                    },
                )
                is Block.Item -> Row(Modifier.padding(start = (block.depth * 16).dp)) {
                    Text(block.marker, style = style, modifier = Modifier.width(22.dp))
                    Text(inline(block.text, code), style = style)
                }
                is Block.Paragraph -> Text(inline(block.text, code), style = style)
            }
        }
    }
}

private sealed interface Block {
    data class Paragraph(val text: String) : Block
    data class Heading(val level: Int, val text: String) : Block
    data class Item(val marker: String, val depth: Int, val text: String) : Block
    data class Code(val text: String) : Block
}

private fun blocks(source: String): List<Block> {
    val out = mutableListOf<Block>()
    val para = StringBuilder()
    fun flush() {
        if (para.isNotBlank()) out += Block.Paragraph(para.toString().trim())
        para.clear()
    }
    val lines = source.lines()
    var i = 0
    while (i < lines.size) {
        val line = lines[i]
        val trimmed = line.trim()
        when {
            trimmed.startsWith("```") -> {
                flush()
                val body = StringBuilder()
                i++
                while (i < lines.size && !lines[i].trim().startsWith("```")) body.appendLine(lines[i++])
                out += Block.Code(body.toString().trimEnd())
            }
            trimmed.isEmpty() -> flush()
            Regex("^#{1,6}\\s").containsMatchIn(trimmed) -> {
                flush()
                out += Block.Heading(trimmed.takeWhile { it == '#' }.length, trimmed.dropWhile { it == '#' }.trim())
            }
            Regex("^\\s*([-*+]|\\d+[.)])\\s+").containsMatchIn(line) -> {
                flush()
                val m = Regex("^(\\s*)([-*+]|\\d+[.)])\\s+(.*)$").find(line)!!
                val marker = m.groupValues[2].let { if (it[0].isDigit()) it else "•" }
                out += Block.Item(marker, m.groupValues[1].length / 2, m.groupValues[3])
            }
            else -> para.append(if (para.isEmpty()) trimmed else " $trimmed")
        }
        i++
    }
    flush()
    return out
}

/** `**bold**`, `*italic*` / `_italic_`, `` `code` `` and `[text](link)` (shown as its text). */
private fun inline(text: String, codeBackground: Color): AnnotatedString = buildAnnotatedString {
    val re = Regex("""\*\*(.+?)\*\*|__(.+?)__|`([^`]+)`|\*(?!\s)(.+?)\*|_(?!\s)(.+?)_|\[([^\]]+)]\([^)]*\)""")
    var at = 0
    for (m in re.findAll(text)) {
        append(text.substring(at, m.range.first))
        val g = m.groupValues
        when {
            g[1].isNotEmpty() || g[2].isNotEmpty() -> withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { append(g[1].ifEmpty { g[2] }) }
            g[3].isNotEmpty() -> withStyle(SpanStyle(fontFamily = FontFamily.Monospace, background = codeBackground)) { append(g[3]) }
            g[4].isNotEmpty() || g[5].isNotEmpty() -> withStyle(SpanStyle(fontStyle = FontStyle.Italic)) { append(g[4].ifEmpty { g[5] }) }
            else -> withStyle(SpanStyle(fontWeight = FontWeight.Medium)) { append(g[6]) }
        }
        at = m.range.last + 1
    }
    append(text.substring(at))
}

/** The coach's ✎ row among the suggestions. */
@Composable
private fun CoachSuggestionRow() {
    Icon(Icons.Default.Edit, contentDescription = null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.primary)
    Text(tr("Make this request better…"), Modifier.padding(start = 12.dp), color = MaterialTheme.colorScheme.primary, maxLines = 1)
    Text(tr("a few questions"), Modifier.padding(start = 8.dp), style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
}

/** What waits in the inbox, counted on the top-right of the person's picture (Avatar.kt `AccountAvatar`), as on
 *  the desktop (the `#inbox-dot` of `ui/js/inbox-watch.js`); a tap opens the inbox. Nothing when nothing waits. */
@Composable
internal fun InboxBadge(model: AppModel, modifier: Modifier = Modifier) {
    val n = model.inboxWaiting
    if (n <= 0) return
    val label = tr("Inbox: %lld waiting", n)
    Surface(
        onClick = { model.workbench.sharing = SharingSheet.Inbox },
        modifier = modifier.semantics { contentDescription = label },
        shape = RoundedCornerShape(50),
        color = MaterialTheme.colorScheme.primary,
        contentColor = MaterialTheme.colorScheme.onPrimary,
        border = androidx.compose.foundation.BorderStroke(2.dp, MaterialTheme.colorScheme.surface),
    ) {
        Text(
            if (n > 99) "99+" else "$n",
            Modifier.defaultMinSize(minWidth = 20.dp).padding(horizontal = 6.dp, vertical = 1.dp),
            style = MaterialTheme.typography.labelSmall.copy(fontWeight = androidx.compose.ui.text.font.FontWeight.Bold),
            textAlign = androidx.compose.ui.text.style.TextAlign.Center,
        )
    }
}
