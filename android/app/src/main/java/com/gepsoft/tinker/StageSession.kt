package com.gepsoft.tinker

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.os.LocaleListCompat
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import uniffi.tinker_ffi.Clarifier
import uniffi.tinker_ffi.ConnectorTool
import uniffi.tinker_ffi.Conversation
import uniffi.tinker_ffi.PageMaker
import uniffi.tinker_ffi.promptTest
import uniffi.tinker_ffi.ExtraWindow
import uniffi.tinker_ffi.LayoutData
import uniffi.tinker_ffi.Screen
import uniffi.tinker_ffi.WindowSide
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.LikeMatch
import uniffi.tinker_ffi.LookupCandidate
import uniffi.tinker_ffi.LookupDecision
import uniffi.tinker_ffi.LookupListener
import uniffi.tinker_ffi.ModelSettings
import uniffi.tinker_ffi.NamedApp
import uniffi.tinker_ffi.ReferenceApp
import uniffi.tinker_ffi.SaveAction
import uniffi.tinker_ffi.ToolOutcome
import uniffi.tinker_ffi.TurnListener
import uniffi.tinker_ffi.TurnImage
import uniffi.tinker_ffi.TurnRequest
import uniffi.tinker_ffi.TurnStats
import uniffi.tinker_ffi.checkCitations
import uniffi.tinker_ffi.cleanTitle
import uniffi.tinker_ffi.decideLookup
import uniffi.tinker_ffi.emptyWindow
import uniffi.tinker_ffi.isEmptyWindow
import uniffi.tinker_ffi.errorContext
import uniffi.tinker_ffi.likeResolve
import uniffi.tinker_ffi.readReferencePart
import uniffi.tinker_ffi.rankQuery
import uniffi.tinker_ffi.saveAction
import uniffi.tinker_ffi.statsBrief

/**
 * One conversation on the stage, as on the desktop (`agent/turn.rs`,
 * `ui/js/agent.js`; StageSession.swift): a request first looks for a saved app;
 * otherwise the shared engine builds one, which is saved to the library.
 * Follow-ups refine the app on screen; its errors can go back to the model
 * (auto-fix). `appId`: the saved app this stage was opened for.
 */
class StageSession(val model: AppModel, appId: Int?) {
    /** The interface on screen. `version` changes with every render, so the web view starts afresh. */
    data class Shown(val appId: Int?, val title: String, val html: String, val version: Int)

    var shown by mutableStateOf<Shown?>(null); private set
    /** The model's text: streamed while it works, then the final answer. */
    var answer by mutableStateOf(""); private set
    /** What the engine is doing, while it works. */
    var activity by mutableStateOf<String?>(null); private set
    var busy by mutableStateOf(false); private set
    /** A problem to show; `needsSetup`: Model settings can fix it. */
    var problem by mutableStateOf<String?>(null); private set
    var needsSetup by mutableStateOf(false); private set
    /** Saved apps that may be what was asked for, while the person picks one. */
    var choices by mutableStateOf<List<RankedApp>?>(null); private set
    /** Those choices are for a `/like-app` name that fits several apps. */
    var choosingLike by mutableStateOf(false); private set
    /** The tools the prompt clarifier picked for this request and those it left out, while the
     *  person turns them on or off (the `/model-tools` review, `ToolReviewDialog`). */
    var toolReview by mutableStateOf<ToolReview?>(null); private set
    private var reviewAnswer: CompletableDeferred<List<String>?>? = null
    /** The parts of the prompt the prompt clarifier picked for this request and the others, while
     *  the person turns them on or off (the `/prompt-select-system` review, `PartReviewDialog`). */
    var partReview by mutableStateOf<List<uniffi.tinker_ffi.PromptPartChoice>?>(null); private set
    private var partAnswer: CompletableDeferred<List<UInt>?>? = null

    /** `said`: what the prompt clarifier said of each tool, by name. */
    class ToolReview(
        val selected: List<String>,
        val unselected: List<String>,
        val said: Map<String, uniffi.tinker_ffi.ClarifierSaid> = emptyMap(),
    )
    /** The saved apps named with `/like-app` in this conversation, whose pages `read_reference_app` may read. */
    private val referenceIds = mutableSetOf<Int>()
    /** The requests of this conversation, in order (the first is what Rebuild repeats). */
    var prompts by mutableStateOf<List<String>>(emptyList()); private set
    /** Bumped to start the app on screen again from scratch. */
    var reloads by mutableIntStateOf(0); private set
    /** What the message box holds (a command can put an earlier request there). */
    var draft by mutableStateOf("")
    /** Documents attached to the message box, for the next request (Attachments.kt). */
    var attachments by mutableStateOf<List<Attachment>>(emptyList())
    /** A web page over the stage (Browser.kt); the app keeps running beneath it. */
    var browser by mutableStateOf<BrowserPage?>(null); private set

    fun openBrowser(url: android.net.Uri) {
        browser?.load(url) ?: run { browser = BrowserPage(model.getApplication(), url) }
    }

    fun closeBrowser() {
        browser?.destroy()
        browser = null
    }

    /** Window 0's web view, on screen or parked (for printing it). */
    internal var mainWeb: java.lang.ref.WeakReference<android.webkit.WebView>? = null

    /** What tells window `peer`'s page from the ones before it: it changes when the page must start
     *  afresh (a new version, Restart, the library changing). Null: the window no longer has a page (LiveWebs.kt). */
    internal fun pageKey(peer: String): String? {
        val library = model.workbench.reloads
        return when {
            peer == mainPeer -> shown?.let { "${it.version}-$reloads-$library" }
            panes.any { it.id == peer } -> "$peer-$library"
            else -> null
        }
    }

    // MARK: what the commands do with the stage

    /** `/clear`: an empty stage, the conversation forgotten. */
    fun clear() = model.launch {
        stop()
        startOver()
    }

    /** `/app-save`: put what is on screen in the library (an app made by a request is
     *  there already; a statistics report or a sample without an account is not). */
    fun saveShown() = model.launch {
        val s = shown ?: return@launch
        if (s.appId != null) return@launch
        val request = prompts.firstOrNull() ?: s.title
        model.perform(tr("Could not save it")) {
            val id = model.call { it.insertApp(request, s.title, s.html, "", "", language) }
            current = id to s.title
            shown = s.copy(appId = id)
            model.refreshNow()
            model.show("${s.title} is in your library now.")
        }
    }

    /** What is on screen as a page that opens in any browser (the desktop's
     *  /export-answer): the app, or the model's answer, through the share sheet. */
    fun exportAnswer() {
        val context: android.content.Context = model.getApplication()
        val s = shown
        val (title, page) = when {
            s != null -> s.title.ifEmpty { tr("App") } to Runtime.standalone(context, s.html)
            answer.isNotEmpty() -> {
                val text = answer.replace("&", "&amp;").replace("<", "&lt;")
                tr("Answer") to Runtime.standalone(context, "<body style=\"font-family:var(--tk-font);color:var(--tk-fg);max-width:42rem;margin:2rem auto;padding:0 1rem\"><pre style=\"white-space:pre-wrap;font:inherit\">$text</pre></body>")
            }
            else -> return model.show(tr("There is nothing on screen to export."))
        }
        try {
            val dir = java.io.File(context.cacheDir, "export").apply { mkdirs() }
            val stem = title.replace(Regex("[^\\p{L}\\p{N} _-]"), "").trim().ifEmpty { "Tinker" }
            val file = java.io.File(dir, "$stem.html").apply { writeText(page) }
            shareFile(context, file, "text/html")
        } catch (e: java.io.IOException) {
            model.show(tr("Could not export: %@", e.message))
        }
    }

    /** The desktop's /export-to-powerpoint: the model describes the app on screen as a deck. */
    fun exportToPowerPoint() {
        if (shown == null) return model.show(tr("There is no app on screen to export."))
        send(
            "Export the app that is on screen to a PowerPoint presentation. Call create_presentation once: " +
                "a title slide with the app's name, a slide on what it does and who it is for, one slide per main " +
                "feature or screen, and a closing slide with how to use it. Use the app's own colors and real " +
                "content or sample data, not placeholders. Then call vfile_export so I can save the .pptx. " +
                "Do not change the app on screen.",
        )
    }

    /** `/export-to-pdf`: the app on screen as it looks now, through Android's print dialog (Save as PDF). */
    fun exportPdf() {
        val s = shown
        val web = mainWeb?.get()
        if (s == null || web == null) return model.show(tr("There is no app on screen."))
        val title = s.title.ifEmpty { "Tinker" }
        val printer = web.context.getSystemService(android.content.Context.PRINT_SERVICE) as? android.print.PrintManager
            ?: return model.show(tr("This device cannot print."))
        printer.print(title, web.createPrintDocumentAdapter(title), null)
    }

    /** An extra window (1, 2, …) beside the app: opened by the model (`split_ui`) or with
     *  Open Beside, and saved with the app. `id` changes when it gets new HTML (its web view starts afresh). */
    data class Pane(val id: String, val title: String, val html: String)

    /** Windows 1, 2, … in order; window 0 is `shown`. */
    var panes by mutableStateOf<List<Pane>>(emptyList()); private set
    /** How the windows are tiled. */
    var tile by mutableStateOf<Tile>(Tile.Pane(0)); private set
    /** The selected window (0 is the app): the one a phone shows, and on a tablet the one a
     *  new app or request goes to, as on the desktop. A press in a window or on its bar selects it. */
    var page by mutableIntStateOf(0)
    /** The extra window the request in progress makes its app for (`targetWindow`), or null for window 0. */
    private var target: Int? = null
    private var targetIn = false
    /** Window 0's address for messages between windows (`tinker.peer`). */
    val mainPeer = "main-${java.util.UUID.randomUUID()}"
    private var screen = Screen()
    /** The windows changed since they were last saved with the app. */
    private var windowsDirty = false
    private val peers = mutableMapOf<String, java.lang.ref.WeakReference<PeerEndpoint>>()
    private val peerQueue = mutableMapOf<String, MutableList<JSONObject>>()

    /** What the user allowed for this stage's session ("Allow this session"). */
    val grants = mutableSetOf<String>()
    /** What the app on screen and the model's tools reach. */
    val bridge = Bridge(model, this)

    val title get() = shown?.title ?: ""
    val canRebuild get() = !busy && prompts.isNotEmpty()
    /** Nothing on the stage yet: no app, no answer, nothing in progress. */
    val isIdle get() = shown == null && answer.isEmpty() && !busy && problem == null

    private val conversation = Conversation()
    /** The saved app on screen in this conversation (`Conversation::app` on the desktop). */
    private var current: Pair<Int, String>? = null
    private var lastPromptId: Int? = null
    /** The conversation's first logged request: later ones are its follow-ups. */
    private var rootPromptId: Int? = null
    /** Sources from `set_citations`, saved once the app they belong to is in the library. */
    private var citations: String? = null
    private val widgetErrors = mutableListOf<String>()
    private var autoFixes = 0
    private var fixJob: Job? = null
    private var choice: CompletableDeferred<RankedApp?>? = null
    private var stopped = false
    /** This turn draws the usage statistics: nothing of it is logged, saved or counted. */
    private var statsTurn = false

    init {
        appId?.let { id -> model.apps.firstOrNull { it.id == id }?.let(::open) }
    }

    fun restart() {
        forgetMainPeer()
        reloads++
    }

    // MARK: requests

    /** Process what the person typed. */
    fun send(text: String) {
        val request = RequestFlags(text, model.apps.map { it.title })
        if (busy) return
        if (request.likeAlone) return model.show(tr("Say what to build too, for example “a countdown for my workouts /like-app pomodoro”."))
        if (request.prompt.isEmpty()) return
        model.welcome(done = true)
        autoFixes = 0
        if (request.inWindow && shown != null) {
            model.launch { openMatching(request) }
            return
        }
        // Attached documents go to the model only; a request about them is never answered by a saved app.
        val documents = attachedContext
        val sheets = attachedSheets
        val pictures = attachedPictures
        val attached = attachments.isNotEmpty()
        val attachedFiles = attachments
        attachments = emptyList()
        // A `/scholar` or `/open-ui` request must answer with its own guide, so a saved app never stands in for it.
        val liked = request.likeApps.isNotEmpty()
        model.launch {
            val references = if (liked) {
                // No app for a name: the request and what was attached go back in the box.
                resolveLikes(request.likeApps) ?: run {
                    attachments = attachedFiles
                    if (draft.isEmpty()) draft = text
                    return@launch
                }
            } else emptyList()
            // Attached spreadsheets go into one database as the turn starts (the desktop's `attach_database`).
            val tables = if (sheets.isEmpty()) "" else {
                busy = true
                activity = tr("Thinking…")
                try { Tabular.attachDatabase(model, sheets) } finally { busy = false; activity = null }
            }
            run(request.prompt, skipCache = request.rebuild || request.scholar || request.office || attached || liked,
                context = documents + tables, scholar = request.scholar, office = request.office, window = targetWindow(false), references = references,
                pictures = pictures)
        }
    }

    /** The saved apps named with `/like-app`, asking which when several fit as well; null (with a message)
     *  when a name matches nothing or no app is picked. */
    private suspend fun resolveLikes(names: List<String>): List<ReferenceApp>? {
        val apps = model.apps
        val out = mutableListOf<ReferenceApp>()
        for (name in names) {
            val named = apps.map { NamedApp(it.id.toLong(), it.title, it.prompt) }
            val id = when (val match = likeResolve(name, named)) {
                is LikeMatch.One -> match.id.toInt()
                is LikeMatch.Several -> {
                    busy = true
                    activity = tr("Pick the app you meant")
                    val answer = CompletableDeferred<RankedApp?>().also { choice = it }
                    choosingLike = true
                    choices = match.ids.mapNotNull { id -> apps.firstOrNull { it.id.toLong() == id } }.map { RankedApp(it, 0f) }
                    val picked = answer.await()
                    choices = null
                    choosingLike = false
                    busy = false
                    activity = null
                    picked?.app?.id ?: run {
                        model.show(tr("Stopped: no app picked for /like-app %@.", name))
                        return null
                    }
                }
                is LikeMatch.None -> {
                    model.show(tr("No saved app matches “%@”. Type /like-app and a space to see your apps.", name))
                    return null
                }
            }
            if (out.any { it.id == id.toLong() }) continue
            val app = apps.firstOrNull { it.id == id }
            val hit = runCatching { model.call { it.app(id) } }.getOrNull()
            if (app == null || hit == null) {
                model.show(tr("The app “%@” is no longer in the library.", name))
                return null
            }
            out += ReferenceApp(id.toLong(), hit.title, app.prompt, hit.html)
        }
        return out
    }

    /** `read_reference_app`: more of a page named with `/like-app`. */
    private suspend fun readReference(input: String): ToolOutcome {
        val args = runCatching { JSONObject(input) }.getOrDefault(JSONObject())
        val id = args.optInt("id", -1)
        if (id !in referenceIds) return ToolOutcome("App $id was not named with /like-app in this conversation.", true)
        val hit = runCatching { model.call { it.app(id) } }.getOrNull()
            ?: return ToolOutcome("App $id is no longer in the library.", true)
        return ToolOutcome(readReferencePart(id.toLong(), hit.html, maxOf(args.optLong("offset", 0), 0).toULong()), false)
    }

    /** Where an app opened or created goes: the selected window, or with `/w` (`inWindow`) the
     *  one after it (a new window past the last). Null is window 0, the app itself (the desktop's `target_window`). */
    private fun targetWindow(inWindow: Boolean): Int? {
        if (shown == null) return null
        val count = panes.size + 1
        val selected = if (page < count) page else 0
        return if (inWindow) minOf(selected + 1, count) else selected.takeIf { it > 0 }
    }

    /** For the model: the window the request is meant for, when it is not the app itself. */
    private fun targetNote(window: Int, inWindow: Boolean): String {
        val what = if (window <= panes.size) "replacing what window $window shows" else "as a new window $window"
        val about = if (inWindow) "" else " Changes the user asks for are about window $window, unless they say otherwise."
        return " The user means window $window for this: an app you make with `render_ui` goes there, $what; window 0 and the other windows stay as they are.$about"
    }

    /** `/w` and `/ws`: open the saved app that matches the request in a window beside
     *  the app; `/ws` keeps nothing (the windows saved with the app stay as they were).
     *  With no match, the model is asked for it in a new window. */
    private suspend fun openMatching(request: RequestFlags) {
        val q = rankQuery(false)
        val ranked = runCatching { model.call { it.rank(request.prompt, q.minScore, q.limit.toInt()) } }.getOrDefault(emptyList())
        var found: AppSummary? = null
        if (ranked.isNotEmpty()) {
            busy = true
            activity = tr("Checking your saved apps…")
            val (clarifier, asked, candidates) = forLookup(request.prompt, ranked)
            val decision = decideLookup(clarifier, asked, language, candidates, false,
                object : LookupListener { override fun onCheck() {} })
            busy = false
            activity = null
            found = when (decision) {
                is LookupDecision.Open -> ranked[decision.index.toInt()].app
                is LookupDecision.Choose -> decision.indexes.firstOrNull()?.let { ranked[it.toInt()].app }
                else -> null
            }
        }
        if (found != null) {
            openBeside(found, request.beside, request.side, keep = !request.shell)
        } else if (request.beside != null) {
            model.show(tr("No saved app matches; the model makes one beside the app."))
            run(request.prompt + " (in a new window beside the app, with split_ui)", skipCache = true)
        } else {
            // The window after the selected one: the model's app goes there.
            model.show(tr("No saved app matches; the model makes one beside the app."))
            run(request.prompt, skipCache = true, inWindow = true, window = targetWindow(true))
        }
    }

    /** Build the conversation's first request again from scratch, bypassing the library. */
    fun rebuild() {
        val first = prompts.firstOrNull()
        if (!canRebuild || first == null) return
        model.launch {
            startOver()
            run(first, skipCache = true)
        }
    }

    /** Show a saved app, ready to be refined. */
    fun open(app: AppSummary) = model.launch {
        startOver()
        busy = true
        activity = tr("Opening…")
        try {
            val found = model.load(app)
            // Rebuild repeats the request the app was first built from.
            show(found, app.prompt.split(" → ").first().ifEmpty { app.title })
            answer = ""
        } catch (e: ApiError) {
            problem = e.message
        } finally {
            busy = false
            activity = null
        }
    }

    /** Stop the request in progress. */
    fun stop() {
        stopped = true
        conversation.cancel()
        choice?.complete(null)
        choice = null
        answerToolReview(null)
        answerPartReview(null)
    }

    /** The engine asks which parts of the prompt to send (`Listener.reviewParts`); null stops the request. */
    suspend fun reviewParts(parts: List<uniffi.tinker_ffi.PromptPartChoice>): List<UInt>? {
        if (stopped) return null
        activity = tr("Choose the parts of the prompt for this request")
        val answer = CompletableDeferred<List<UInt>?>().also { partAnswer = it }
        partReview = parts
        return answer.await()
    }

    /** The indexes of the parts to send (Continue), or null to stop the request. */
    fun answerPartReview(on: List<UInt>?) {
        partReview = null
        partAnswer?.complete(on)
        partAnswer = null
    }

    /** The engine asks which tools to offer (`Listener.reviewTools`); null stops the request. */
    suspend fun reviewTools(
        selected: List<String>,
        unselected: List<String>,
        said: Map<String, uniffi.tinker_ffi.ClarifierSaid>,
    ): List<String>? {
        if (stopped) return null
        activity = tr("Choose the tools for this request")
        val answer = CompletableDeferred<List<String>?>().also { reviewAnswer = it }
        toolReview = ToolReview(selected, unselected, said)
        return answer.await()
    }

    /** The tools to offer (Continue), or null to stop the request. */
    fun answerToolReview(on: List<String>?) {
        toolReview = null
        reviewAnswer?.complete(on)
        reviewAnswer = null
    }

    /** The person picked a saved app (or null: create a new one). */
    fun choose(app: RankedApp?) {
        choice?.complete(app)
        choice = null
    }

    private suspend fun startOver() {
        conversation.reset()
        current = null
        prompts = emptyList()
        lastPromptId = null
        rootPromptId = null
        citations = null
        referenceIds.clear()
        shown = null
        resetWindows()
        answer = ""
        problem = null
        widgetErrors.clear()
        autoFixes = 0
    }

    /** The usage statistics, drawn by the model as a dashboard (the desktop's `/stats`):
     *  not looked up in the library, not saved, not counted. */
    fun showStats() {
        if (busy) return
        model.launch {
            startOver()
            val data = runCatching { model.call { it.rpcJson("stats") } }.getOrNull()
            val json = when (data) {
                is JSONObject -> data.toString(2)
                is JSONArray -> data.toString(2)
                else -> null
            }
            if (json == null) {
                problem = tr("Could not read the statistics from the library.")
                return@launch
            }
            run("Show my usage statistics", skipCache = true, context = statsBrief() + json, stats = true)
        }
    }

    /** `/prompt-test` (the desktop's Model > Test…): `text` under the system prompt `promptId` sent
     *  whole and composed by the prompt clarifier, each sent once; the report takes the stage like
     *  the statistics (not looked up, saved or counted). */
    fun showPromptTest(text: String, promptId: String, parallel: Boolean) {
        if (busy) return
        model.launch {
            startOver()
            val settings = when (val r = model.resolveModel()) {
                is Resolved.Ready -> r.settings
                is Resolved.Problem -> {
                    problem = r.text
                    needsSetup = r.setUp
                    return@launch
                }
            }
            busy = true
            statsTurn = true
            problem = null
            answer = ""
            activity = tr("Testing the prompts…")
            try {
                val off = model.toolsOff()
                model.mcp.prepare()
                val connectors = model.mcp.forRequest(off)
                // The SQLite connector, once set up, answers the database reads (a turn's spreadsheets too).
                val data = model.data.forRequest(off, model.vault.key)
                val sqlite = if (model.data.sqliteReady(model.vault.key)) emptyList<ConnectorTool>() to "" else Tabular.forRequest(model.getApplication(), off)
                val design = if ("get_design_system" in off) "" else runCatching { model.call { model.designs.promptSection(it) } }.getOrDefault("")
                // As in a turn: with a database's privacy on and the model (or the prompt clarifier)
                // elsewhere, the request goes scrubbed.
                val toClarifier = model.clarifierGuarded // worked out first: it tells the engine whether to log its questions
                val sent = if (model.guards(settings) || toClarifier) model.scrub(text) else text
                val request = TurnRequest(
                    text = sent,
                    theme = model.themes.current?.let { brief(it) } ?: "",
                    language = language,
                    device = if (model.wideScreen) "Android tablet" else "Android phone",
                    windows = 0u,
                    tools = offeredTools.filter { it !in off },
                    promptsFolder = model.config.promptsFolder,
                    autoPrompt = false,
                    folders = model.folders.names,
                    scholar = false,
                    design = design,
                    office = false,
                    stats = false,
                    connectorTools = connectors.first + sqlite.first + data.first,
                    connectorNotes = connectors.second + sqlite.second + data.second,
                    clarifier = model.clarifier,
                    references = emptyList(),
                    referenceTool = false,
                )
                val context: android.content.Context = model.getApplication()
                // The engine asks for each app it shows as a page that stands on its own.
                val pages = object : PageMaker {
                    override fun standalone(html: String) = Runtime.standalone(context, html)
                }
                val report = withContext(Dispatchers.IO) { promptTest(settings, request, promptId, parallel, pages) }
                show(CachedApp(0, tr("Prompt test"), report.html), text)
                shown = shown?.copy(appId = null)
                current = null
                answer = report.summary
            } catch (e: CoreException) {
                problem = e.describe()
            } catch (e: ApiError) {
                // The placeholders can't be opened: nothing goes to the model.
                problem = e.message
            } finally {
                busy = false
                activity = null
            }
        }
    }

    /** A sample of the welcome tour, as if its request had been typed: on screen before
     *  any model is set up, in the library (once) when the account may add apps, and
     *  ready to refine. */
    fun openSample(sample: Sample) {
        if (busy) return
        val html = sample.html(model.getApplication()) ?: return
        model.launch {
            startOver()
            busy = true
            activity = tr("Thinking…")
            try {
                delay(3000)
                val id = if (model.role.createsApps) runCatching {
                    model.call { c -> c.findByHtml(html) ?: c.insertApp(sample.prompt, sample.title, html, "sample", "", "") }
                }.getOrNull() else null
                show(CachedApp(id ?: 0, sample.title, html), sample.prompt)
                if (id == null) {
                    shown = shown?.copy(appId = null)
                    current = null
                }
                answer = tr("This one was made earlier, so you could see the idea. Try asking for a change, like “%@”.", sample.refine) +
                    if (model.config.isReady) "" else " " + tr("First, set up a model in Model and settings.")
                if (id != null) model.refreshNow()
            } finally {
                busy = false
                activity = null
            }
        }
    }

    /** `context`: what the model gets after the request (the statistics); `stats`: the
     *  statistics report, which is not logged, saved or counted. `scholar` and `office`: the
     *  request answers with the Scholar or OpenUI guide (the engine keeps them for the follow-ups). */
    private suspend fun run(prompt: String, skipCache: Boolean, fixing: Boolean = false, context: String = "", stats: Boolean = false,
                            scholar: Boolean = false, office: Boolean = false, inWindow: Boolean = false, window: Int? = null,
                            references: List<ReferenceApp> = emptyList(), pictures: List<TurnImage> = emptyList()) {
        val settings = when (val r = model.resolveModel()) {
            is Resolved.Ready -> r.settings
            is Resolved.Problem -> {
                problem = r.text
                needsSetup = r.setUp
                return
            }
        }
        busy = true
        uniffi.tinker_ffi.chatterNewTurn()
        stopped = false
        problem = null
        needsSetup = false
        answer = ""
        activity = if (fixing) tr("Fixing errors (%lld of %lld)…", autoFixes, MAX_AUTO_FIXES) else tr("Thinking…")
        statsTurn = stats
        // A fix is for the app that reported the errors, in window 0.
        target = if (fixing || stats) null else window
        targetIn = inWindow
        conversation.setRenderWindow(target?.toUInt())
        conversation.setMaxSteps(model.config.requestSteps.toUInt())
        TurnNotice.askOnce(model.getApplication())
        try {
            turn(prompt, skipCache, settings, context, scholar, office, references, pictures)
            if (!stopped) TurnNotice.turnEnded(model.getApplication(), title.ifEmpty { prompt }, failed = problem != null)
        } finally {
            busy = false
            activity = null
        }
    }

    private suspend fun turn(prompt: String, skipCache: Boolean, settings: ModelSettings, context: String,
                             scholar: Boolean, office: Boolean, references: List<ReferenceApp>, pictures: List<TurnImage>) {
        val record = TurnRecord(System.currentTimeMillis(), settings)
        val fresh = conversation.isEmpty()
        record.fresh = fresh
        prompts = prompts + prompt
        if (!statsTurn) lastPromptId = runCatching { model.call { it.logPrompt(prompt) } }.getOrNull()
        if (!statsTurn) lastPromptId?.let { p ->
            val root = rootPromptId
            if (fresh || root == null) rootPromptId = p
            else runCatching { model.call { it.setPromptRoot(p, root) } }
        }
        record.promptId = lastPromptId

        // Only a conversation's first request, or `/w` (any saved app may fit the new window), looks
        // in the library: a message while an app is on screen improves that app, however much it
        // sounds like another saved one. It never opens another app, never puts up "Pick a saved app",
        // and the prompt clarifier is not asked which fits.
        if (!skipCache && (fresh || targetIn)) {
            val looked = System.currentTimeMillis()
            val (hit, newRequest) = lookUp(prompt, true, record)
            record.lookupMs = (System.currentTimeMillis() - looked - record.waitMs).toInt()
            if (stopped) return finish(record, "cancelled")
            // A request for an extra window leaves window 0 and its conversation as they are.
            if (newRequest && !fresh && target == null) {
                // Leave the app that was on screen behind: start a new conversation.
                conversation.reset()
                current = null
                prompts = listOf(prompt)
                lastPromptId?.let { p ->
                    // It starts the new conversation: no longer a follow-up of the old one.
                    rootPromptId = p
                    runCatching { model.call { it.setPromptRoot(p, null) } }
                }
                shown = null
                resetWindows()
                widgetErrors.clear()
            }
            if (hit != null) {
                try {
                    val app = model.load(hit)
                    val k = target
                    if (k != null) {
                        screen.put(k.toUInt(), ExtraWindow(app.title, app.html, false), COLUMNS)
                        syncWindows(opened = k)
                        page = k
                        conversation.recordOpenedWindow(app.id.toLong(), prompt, k.toUInt(), app.title, app.html, screen.note())
                        saveWindows()
                        answer = tr("Opened “%@” in window %lld.", app.title, k)
                    } else {
                        show(app, prompt)
                        answer = tr("Opened from your library. Use Rebuild to generate a fresh one.")
                    }
                    record.fromLibrary = true
                    record.appId = app.id
                    record.htmlBytes = app.html.toByteArray().size
                    lastPromptId?.let { p -> runCatching { model.call { it.linkPrompt(p, app.id, true) } } }
                    return finish(record, "ok")
                } catch (e: ApiError) {
                    problem = e.message
                    return finish(record, "error")
                } catch (e: CoreException) {
                    problem = e.describe()
                    return finish(record, "error")
                }
            }
        }

        referenceIds += references.map { it.id.toInt() }
        val errors = widgetErrors.toList()
        widgetErrors.clear()
        val off = model.toolsOff()
        model.mcp.prepare()
        val connectors = model.mcp.forRequest(off)
        // The SQLite connector, once set up, answers the database reads (a turn's spreadsheets too).
        val data = model.data.forRequest(off, model.vault.key)
        val sqlite = if (model.data.sqliteReady(model.vault.key)) emptyList<ConnectorTool>() to "" else Tabular.forRequest(model.getApplication(), off)
        // The design system new apps use goes in the system prompt whole.
        val design = if (statsTurn || "get_design_system" in off) "" else runCatching { model.call { model.designs.promptSection(it) } }.getOrDefault("")
        val whole = prompt + (target?.let { targetNote(it, targetIn) } ?: "") + errorContext(errors) + context
        val sent = try {
            if (statsTurn) whole else model.guarded(whole, "request", "request", settings, clarifier = true)
        } catch (e: ApiError) {
            // The placeholders can't be opened: nothing goes to the model.
            problem = e.message
            return finish(record, "error")
        }
        val request = TurnRequest(
            text = sent,
            theme = if (statsTurn) "" else model.themes.current?.let { brief(it) } ?: "",
            language = language,
            device = if (model.wideScreen) "Android tablet" else "Android phone",
            // The app on screen and the windows beside it, for the prompt's `<window_count/>`.
            windows = ((if (shown == null) 0 else 1) + screen.windows().size).toUInt(),
            tools = offeredTools.filter { it !in off },
            promptsFolder = model.config.promptsFolder,
            autoPrompt = model.autoPrompt(),
            folders = model.folders.names,
            scholar = scholar,
            design = design,
            office = office,
            stats = statsTurn,
            // Reads of the databases (a turn's attached spreadsheets), as the desktop's SQLite connector.
            connectorTools = if (statsTurn) emptyList() else connectors.first + sqlite.first + data.first,
            connectorNotes = connectors.second + sqlite.second + if (statsTurn) "" else data.second,
            // The prompt clarifier may pick the system prompt (Chat, Scholar, OpenUI).
            clarifier = model.clarifier,
            references = references,
            referenceTool = referenceIds.isNotEmpty(),
            stubImages = model.config.stubImages,
            // Attached pictures go to the model ahead of the request, each named (Attachments.kt).
            images = pictures,
            // The `/model-tools` review: the tools picked for this request, to change first.
            reviewTools = !statsTurn && model.reviewTools(),
            // The `/prompt-select-system` review (the engine asks only in the automatic mode).
            reviewParts = !statsTurn && model.reviewParts(),
        )
        // The engine's callbacks (on its own threads), handled one after another in the order they came.
        val events = Channel<TurnEvent>(Channel.UNLIMITED)
        val handler = kotlinx.coroutines.CoroutineScope(Dispatchers.Main).launch {
            for (event in events) when (event) {
                is TurnEvent.Activity -> activity = model.revealed(event.label)
                is TurnEvent.Delta -> answer = model.revealed(answer + event.text)
                is TurnEvent.Render -> target?.let { renderInWindow(it, event.title, event.html, prompt) }
                    ?: render(event.title, event.html, prompt, settings)
                is TurnEvent.Done -> answer = model.revealed(event.text)
            }
        }
        try {
            // Off the main thread: UniFFI polls the engine on the caller's thread, and the
            // engine's tool callbacks wait for the main thread (Listener.executeTool).
            val stats = withContext(Dispatchers.IO) { conversation.send(settings, request, Listener(events, this@StageSession)) }
            events.close()
            handler.join()
            record.apply(stats)
            record.appId = shown?.appId
            record.htmlBytes = shown?.html?.toByteArray()?.size ?: 0
            stats.error?.let { problem = it }
            finish(record, stats.outcome)
        } catch (e: CoreException) {
            events.close()
            handler.join()
            // It never started (no model, no key): nothing to record.
            problem = e.describe()
        }
    }

    /** What the library lookup asks the prompt clarifier: the library is searched for the request
     *  as typed, but with a database's privacy on and the clarifier elsewhere it gets the request
     *  and the saved apps scrubbed, and is not asked (null) when they can't be. */
    private fun forLookup(prompt: String, ranked: List<RankedApp>): Triple<Clarifier?, String, List<LookupCandidate>> {
        val candidates = ranked.map { LookupCandidate(it.app.title, it.app.prompt, it.score) }
        if (!model.clarifierGuarded) return Triple(model.clarifier, prompt, candidates)
        val asked = model.forClarifier(prompt)
        val scrubbed = runCatching {
            candidates.map { LookupCandidate(model.privacy.scrub(it.title), model.privacy.scrub(it.prompt), it.score) }
        }.getOrNull()
        return if (asked != null && scrubbed != null) Triple(model.clarifier, asked, scrubbed) else Triple(null, prompt, candidates)
    }

    /** Look for a saved app. Returns the one to open, if any, and whether the
     *  request turned out to be a new one (something in the library matched). */
    private suspend fun lookUp(prompt: String, fresh: Boolean, record: TurnRecord): Pair<AppSummary?, Boolean> {
        val strict = !fresh
        val q = rankQuery(strict)
        val ranked = runCatching { model.call { it.rank(prompt, q.minScore, q.limit.toInt()) } }.getOrNull()
        if (ranked.isNullOrEmpty()) return null to false
        val (clarifier, asked, candidates) = forLookup(prompt, ranked)
        val listener = object : LookupListener {
            override fun onCheck() {
                model.launch { activity = tr("Checking your saved apps…") }
            }
        }
        val decision = decideLookup(clarifier, asked, language, candidates, strict, listener)
        return when (decision) {
            is LookupDecision.Nothing -> null to false
            is LookupDecision.Open -> ranked[decision.index.toInt()].app to true
            is LookupDecision.Choose -> {
                activity = tr("Pick a saved app, or create a new one")
                val asked = System.currentTimeMillis()
                val answer = CompletableDeferred<RankedApp?>().also { choice = it }
                choices = decision.indexes.map { ranked[it.toInt()] }
                val picked = answer.await()
                choices = null
                activity = tr("Thinking…")
                record.waitMs += (System.currentTimeMillis() - asked).toInt()
                picked?.app to true
            }
        }
    }

    private suspend fun finish(record: TurnRecord, outcome: String) {
        ErrorReports.flush(model)
        if (statsTurn) return // the report is not counted
        saveWindows()
        record.outcome = outcome
        record.durationMs = (System.currentTimeMillis() - record.started).toInt()
        runCatching { model.call { it.insertTurn(record.json()) } }
        if (record.appId != null) model.refreshNow()
    }

    /** Put a saved app on screen and into the history, so follow-ups refine it. */
    private suspend fun show(app: CachedApp, request: String) {
        loadWindows(app.windows)
        conversation.seedSavedApp(app.id.toLong(), app.title, app.html, request, screen.windows())
        if (prompts.isEmpty()) prompts = listOf(request)
        current = app.id to app.title
        shown = Shown(app.id, app.title, app.html, (shown?.version ?: 0) + 1)
    }

    /** A saved app in window 0 from the app library tools (`apps_open`): nothing is saved,
     *  the conversation and the other windows stay. */
    fun showFromLibrary(app: CachedApp) {
        forgetMainPeer()
        current = app.id to app.title
        shown = Shown(app.id, app.title, app.html, (shown?.version ?: 0) + 1)
    }

    // MARK: saving

    /** Show an interface, then save it: with an app on screen it is a new version of
     *  that app (only /app-duplicate makes a new app from it), otherwise a new app. */
    private suspend fun render(rawTitle: String, html: String, request: String, settings: ModelSettings) {
        // What the screen shows has the real values, not privacy placeholders (the page's own
        // text gets them from its reveal script, WidgetWebView).
        // A new version of the app on screen keeps that app's name (only /rename changes it).
        val title = current?.second ?: cleanTitle(model.revealed(rawTitle), html, request)
        shown = Shown(current?.first, title, html, (shown?.version ?: 0) + 1)
        answer = ""
        if (statsTurn) return // the statistics report is not saved
        val mayCreate = model.role.createsApps
        val action = saveAction(current?.first?.toLong(), current?.second ?: "", title, mayCreate)
        var saved: Int? = null
        if (action is SaveAction.Update) {
            try {
                model.call { it.updateApp(action.id.toInt(), request, html, settings.provider, settings.model) }
                saved = action.id.toInt()
            } catch (e: ApiError) {
                // If the app was deleted from the library meanwhile, save it as new.
                if (!mayCreate) return
            }
        }
        if (saved == null && action !is SaveAction.Skip) {
            // An app saved as new while another is on screen (deleted meanwhile) carries on its requests.
            val chain = current?.first?.let { id -> runCatching { model.call { it.appPrompt(id) } }.getOrNull() }
            val prompt = followOn(chain, request)
            saved = runCatching { model.call { it.insertApp(prompt, title, html, settings.provider, settings.model, language) } }.getOrNull()
        }
        saved ?: return
        lastPromptId?.let { p -> runCatching { model.call { it.linkPrompt(p, saved, false) } } }
        runCatching { model.call { model.designs.record(saved, it) } }
        current = saved to title
        if (panes.isNotEmpty()) windowsDirty = true
        saveWindows()
        if (shown?.html == html) shown = shown?.copy(appId = saved)
        saveCitations()
    }

    // MARK: the model's tools

    /** Run one of the model's tools; the answer goes back to the model as text. */
    suspend fun runTool(name: String, input: String): ToolOutcome {
        if (name == "split_ui") return splitUi(input)
        if (name == "read_window") return readWindow(input)
        if (name == "set_citations") return recordCitations(input)
        if (name == "read_reference_app") return readReference(input)
        // Reads of the databases need no approval (the desktop's SQLite connector); once the
        // SQLite connector is set up, it answers them (with its privacy and its other files).
        if (Tabular.isTool(name) && !model.data.sqliteReady(model.vault.key)) return Tabular.runTool(model.getApplication(), name, input)
        return try {
            val args = runCatching { JSONObject(input) }.getOrDefault(JSONObject())
            val value = bridge.handle(name, args, fromModel = true)
            var text = when (value) {
                null -> "null"
                is String -> value
                else -> Bridge.json(value)
            }
            // A web picture was fitted to its own limit (webRequestForModel): cutting it short would break it.
            val picture = (value as? JSONObject)?.takeIf { name == "http_request" && it.has("encoding") }
            val room = 100_000 + (picture?.optString("body")?.length ?: 0)
            if (text.length > room) text = text.take(room) + "\n…[truncated]"
            (model.config.resolve() as? Resolved.Ready)?.let { text = model.guarded(text, "tool", name, it.settings) }
            if (name == "open_url") {
                text = "Opened ${args.optString("url", "the page")} in the browser on the stage, over the app. The user can browse from there and close it to return; keep any reply to one short sentence."
            }
            ToolOutcome(text, false)
        } catch (e: ApiError) {
            ToolOutcome(e.message ?: "Failed.", true)
        }
    }

    /** The sources the model gave for the interface on screen: kept with the app. */
    private suspend fun recordCitations(input: String): ToolOutcome = try {
        val list = checkCitations(input)
        citations = list
        saveCitations()
        ToolOutcome("${runCatching { JSONArray(list).length() }.getOrDefault(0)} citations recorded with the app.", false)
    } catch (e: CoreException) {
        ToolOutcome(e.describe(), true)
    }

    private suspend fun saveCitations() {
        if (statsTurn) return
        val list = citations ?: return
        val id = current?.first ?: return
        if (runCatching { model.call { it.rpcJson("set_app_citations", id, list) } }.isSuccess) citations = null
    }

    // MARK: windows

    /** The model's `split_ui`: the engine applies it, the stage shows the result. */
    fun splitUi(input: String): ToolOutcome = try {
        val result = screen.splitUi(input, COLUMNS)
        syncWindows(opened = result.opened?.toInt(), closed = result.closed?.toInt(), all = result.closedAll)
        ToolOutcome(result.note, false)
    } catch (e: CoreException) {
        ToolOutcome(e.describe(), true)
    }

    /** The model's `read_window`: the page a window shows, window 0 being the app on screen. */
    private fun readWindow(input: String): ToolOutcome = try {
        ToolOutcome(screen.readWindow(input, shown?.let { ExtraWindow(it.title, it.html, false) }), false)
    } catch (e: CoreException) {
        ToolOutcome(e.describe(), true)
    }

    /** Open a saved app in a window beside the app on screen (the desktop's `/w`), next to
     *  window `beside` when given. The model is told, so follow-ups know (unless `keep` is off: `/ws`). */
    fun openBeside(app: AppSummary, beside: Int? = null, side: WindowSide? = null, keep: Boolean = true) {
        if (shown == null) {
            open(app)
            return
        }
        if (busy) return model.show("Wait for the current request to finish first.")
        model.launch {
            try {
                val found = model.load(app)
                val index = screen.openNext(ExtraWindow(found.title, found.html, false), beside?.toUInt(), side, COLUMNS)
                syncWindows(opened = index.toInt())
                page = index.toInt()
                if (!keep) return@launch
                conversation.recordOpenedWindow(found.id.toLong(), "Open “${found.title}” beside it.", index, found.title, found.html, screen.note())
                saveWindows()
            } catch (e: CoreException) {
                model.show(tr("Could not open it beside: %@", e.describe()))
            } catch (e: ApiError) {
                model.show(tr("Could not open it beside: %@", e.message))
            }
        }
    }

    fun closeWindow(n: Int) = arrange(closed = n) { it.close(n.toUInt()) }

    /** The set-aside arrow on extra window `n`, which shows saved app `id`: the app goes to a stage of
     *  its own in the rail, and the window stays, empty, where it is (the desktop's `set_aside_app`). */
    fun setAside(n: Int, id: Int) {
        if (busy) return model.show(tr("Wait for the current request to finish first."))
        val pane = panes.getOrNull(n - 1) ?: return
        arrange(opened = n) { it.put(n.toUInt(), emptyWindow(n.toUInt()), COLUMNS) }
        model.workbench.setAside(Workbench.Destination.App(id))
        model.launch { conversation.noteScreenChange("(I set “${pane.title}” aside from window $n; the window is empty now, where it was. The windows are tiled as before.)") }
    }

    /** A saved app dropped on the middle of window 0 while other windows are open: it takes the
     *  window's place and the others stay. The model hears of it with the next request. */
    fun replaceMain(app: AppSummary) {
        if (busy) return model.show(tr("Wait for the current request to finish first."))
        model.launch {
            try {
                val found = model.load(app)
                showFromLibrary(found)
                conversation.noteScreenChange("(I put “${found.title}” in window 0, in place of what was there, which is gone. The windows are tiled as before.)")
            } catch (e: ApiError) {
                model.show(e.message ?: "")
            }
        }
    }

    /** An interface the model made for extra window `k`: it takes the place of what the window
     *  showed (or opens it, when it is the next one); window 0 and its app stay as they are. */
    private suspend fun renderInWindow(k: Int, rawTitle: String, html: String, request: String) {
        val title = cleanTitle(model.revealed(rawTitle), html, request)
        try {
            screen.put(k.toUInt(), ExtraWindow(title, html, false), COLUMNS)
            syncWindows(opened = k)
            page = k
            answer = ""
            saveWindows()
        } catch (e: CoreException) {
            problem = e.describe()
        }
    }

    /** The close button on extra window `n`: close the app in it and leave the window, empty, where
     *  it is; on an empty window, close the window (the desktop's `close_in_window`). */
    fun closeInWindow(n: Int) {
        val pane = panes.getOrNull(n - 1) ?: return
        if (isEmptyWindow(ExtraWindow(pane.title, pane.html, false))) return closeWindow(n)
        arrange(opened = n) { it.put(n.toUInt(), emptyWindow(n.toUInt()), COLUMNS) }
        model.launch { conversation.noteScreenChange("(I closed “${pane.title}” in window $n; the window is empty now, where it was.)") }
    }

    /** A split arrow: an empty window beside window `beside`, taking half of it, selected
     *  (the desktop's `add_window`). The model hears of it with the next request. */
    fun addWindow(beside: Int, side: WindowSide) {
        if (shown == null) return
        val index = panes.size + 1
        try {
            screen.openNext(emptyWindow(index.toUInt()), beside.toUInt(), side, COLUMNS)
        } catch (e: CoreException) {
            return model.show(e.describe())
        }
        syncWindows(opened = index)
        page = index
        model.launch {
            saveWindows()
            val where = when (side) {
                WindowSide.RIGHT -> "right of"
                WindowSide.LEFT -> "left of"
                WindowSide.BELOW -> "below"
                WindowSide.ABOVE -> "above"
            }
            conversation.noteScreenChange("(I added an empty window $index $where window $beside. ${screen.note()})")
        }
    }

    /** A saved app picked (My apps, the gallery) while extra window `k` is selected: it goes
     *  there in place of what it showed, and the other windows stay (the desktop's `show_in_window`). */
    fun showInWindow(app: AppSummary, k: Int) {
        if (busy) return model.show(tr("Wait for the current request to finish first."))
        model.launch {
            try {
                val found = model.load(app)
                screen.put(k.toUInt(), ExtraWindow(found.title, found.html, false), COLUMNS)
                syncWindows(opened = k)
                page = k
                conversation.recordOpenedWindow(found.id.toLong(), "Open “${found.title}” in window $k.", k.toUInt(), found.title, found.html, screen.note())
                saveWindows()
            } catch (e: CoreException) {
                model.show(e.describe())
            } catch (e: ApiError) {
                model.show(e.message ?: "")
            }
        }
    }

    /** A press in the window whose page is `peer` (or on its bar): it becomes the selected one. */
    fun select(peer: String) {
        val n = peerOrder.indexOf(peer)
        if (n >= 0 && n != page) page = n
    }

    fun moveWindow(n: Int, beside: Int, side: WindowSide) = arrange { it.moveTo(n.toUInt(), beside.toUInt(), side) }

    fun swapWindows(a: Int, b: Int) {
        if (a != b) arrange { it.swap(a.toUInt(), b.toUInt()) }
    }

    /** A divider was dragged: the sizes of the split at `path`, in percent. */
    fun resize(path: List<Int>, sizes: List<Double>) = arrange { it.resize(path.map { p -> p.toUInt() }, sizes) }

    /** Sizes shown while a divider is being dragged (`resize` keeps them). */
    fun previewResize(path: List<Int>, sizes: List<Double>) {
        tile = tile.resized(path, sizes)
    }

    private fun arrange(closed: Int? = null, opened: Int? = null, change: (Screen) -> Unit) {
        try {
            change(screen)
            syncWindows(opened = opened, closed = closed)
            model.launch { saveWindows() }
        } catch (e: CoreException) {
            model.show(e.describe())
            tile = Tile.parse(screen.layoutJson()) // undo a preview
        }
    }

    private fun resetWindows() {
        screen = Screen()
        panes = emptyList()
        tile = Tile.Pane(0)
        page = 0
        windowsDirty = false
        pushPeerState()
    }

    private fun loadWindows(json: String?) {
        screen = json?.let { Screen.fromSaved(it) } ?: Screen()
        panes = screen.windows().map { Pane(java.util.UUID.randomUUID().toString(), it.title, it.html) }
        tile = Tile.parse(screen.layoutJson())
        page = 0
        windowsDirty = false
        pushPeerState()
    }

    /** Bring the panes in line with the screen after a change: a window opened (or
     *  given new HTML), closed, or all of them closed. */
    private fun syncWindows(opened: Int? = null, closed: Int? = null, all: Boolean = false) {
        val windows = screen.windows()
        var list = if (all) emptyList() else panes
        if (closed != null && closed >= 1 && closed <= list.size) {
            val gone = list[closed - 1]
            peers.remove(gone.id)
            peerQueue.remove(gone.id)
            list = list.toMutableList().apply { removeAt(closed - 1) }
        }
        if (opened != null && opened >= 1) {
            val fresh = Pane(java.util.UUID.randomUUID().toString(), "", "")
            list = if (opened <= list.size) list.toMutableList().apply { set(opened - 1, fresh) } else list + fresh
        }
        // The engine's list is the truth; keep the identities that still line up.
        panes = windows.mapIndexed { i, w -> Pane(list.getOrNull(i)?.id ?: java.util.UUID.randomUUID().toString(), w.title, w.html) }
        tile = Tile.parse(screen.layoutJson())
        page = minOf(page, panes.size)
        windowsDirty = true
        pushPeerState()
    }

    /** Save the windows with the app on screen, once it is in the library. */
    private suspend fun saveWindows() {
        val id = current?.first ?: return
        if (!windowsDirty || statsTurn) return
        windowsDirty = false
        val saved = JSONTokener(screen.persistedJson()).nextValue()
        if (runCatching { model.call { it.setWindows(id, saved) } }.isFailure) windowsDirty = true
    }

    /** Save the screen (this app and the windows beside it) as a layout. Returns the name
     *  it was saved under, or null when the name is taken (and `replace` is off). */
    fun saveLayout(name: String, replace: Boolean): String? {
        val s = shown ?: throw ApiError.Server(tr("There is nothing on screen to save."))
        return try {
            model.layoutShelf.save(name, s.title, s.html, screen, replace)
        } catch (e: CoreException) {
            throw ApiError.Server(e.describe())
        }
    }

    /** Show a saved layout on this stage, ready to refine. */
    fun openLayout(layout: LayoutData) = model.launch {
        startOver()
        loadWindows(layout.windowsJson)
        val prompt = "Open the layout “${layout.name}”."
        conversation.seedLayout(layout.title, layout.html, prompt, screen.windows())
        prompts = listOf(prompt)
        shown = Shown(null, layout.title, layout.html, (shown?.version ?: 0) + 1)
        answer = tr("Opened the layout “%@”.", layout.name)
    }

    // MARK: messages between windows (tinker.peer)

    /** Window addresses in order: 0 is the app. */
    private val peerOrder get() = listOf(mainPeer) + panes.map { it.id }

    /** A window's runtime started: it can take messages now. */
    fun peerReady(id: String, peer: PeerEndpoint) {
        peers[id] = java.lang.ref.WeakReference(peer)
        pushPeerState()
        peerQueue.remove(id)?.forEach(peer::post)
    }

    /** Pass a window's message on: to window `to`, or to every other window. */
    fun relayPeer(from: String, payload: Any?, to: Int?) {
        val order = peerOrder
        val src = order.indexOf(from).takeIf { it >= 0 } ?: return
        val targets = if (to != null) listOfNotNull(order.getOrNull(to)) else order.filter { it != from }
        val message = JSONObject().put("__tenkts", "peer").put("payload", payload ?: JSONObject.NULL).put("from", src)
        for (target in targets) {
            if (target == from) continue
            val peer = peers[target]?.get()
            if (peer != null) peer.post(message)
            else peerQueue.getOrPut(target) { mutableListOf() }.takeIf { it.size < 200 }?.add(message)
        }
    }

    /** Tell every window its number, how many there are, and its role. */
    private fun pushPeerState() {
        val order = peerOrder
        order.forEachIndexed { index, id ->
            peers[id]?.get()?.post(
                JSONObject().put("__tenkts", "peer-state").put("index", index).put("count", order.size)
                    .put("role", if (index == 0) "main" else "second").put("open", order.size > 1),
            )
        }
    }

    /** Window 0 starts afresh (a new version, or Restart): it registers again once ready. */
    private fun forgetMainPeer() {
        peers.remove(mainPeer)
    }

    /** A window's page is gone for good (LiveWebs.kt): messages wait for the page that takes its place. */
    internal fun forgetPeer(id: String, peer: PeerEndpoint) {
        if (peers[id]?.get() === peer) peers.remove(id)
    }

    // MARK: auto-fix

    /** The app on screen reported an error. With auto-fix on, the model is asked to
     *  repair it once the burst of errors ends; otherwise the errors go with the next message. */
    fun widgetError(message: String) {
        if (message in widgetErrors || widgetErrors.size >= 20) return
        widgetErrors += message
        scheduleAutoFix()
    }

    private fun scheduleAutoFix() {
        fixJob?.cancel()
        if (!model.config.autoFix || autoFixes >= MAX_AUTO_FIXES) return
        val fixable = widgetErrors.filter { m -> UNFIXABLE.none { it.containsMatchIn(m) } }
        val version = shown?.version
        if (fixable.isEmpty() || version == null) return
        fixJob = kotlinx.coroutines.CoroutineScope(Dispatchers.Main).launch {
            repeat(30) {
                delay(1500)
                if (shown?.version != version) return@launch
                if (busy || choices != null) return@repeat
                autoFixes++
                widgetErrors.clear()
                widgetErrors += fixable
                run("Fix the errors this app reported.", skipCache = true, fixing = true)
                return@launch
            }
        }
    }

    /** The theme described for the model, so the apps it makes match it (`themeBrief` in ui/js/theme-sync.js). */
    private fun brief(t: Theme): String {
        val dark = model.darkMode
        val keys = listOf("--tk-bg", "--tk-surface", "--tk-surface-2", "--tk-fg", "--tk-muted", "--tk-border",
            "--tk-accent", "--tk-accent-fg", "--tk-danger")
        val list = { v: Map<String, String> -> keys.joinToString(" ") { "$it: ${v[it] ?: ""};" } }
        val v = t.light
        val shadow = (v["--tk-shadow"] ?: "none").let { if (it == "none") "none (flat)" else it }
        return listOf(
            "Theme: ${t.name}${if (t.about.isEmpty()) "" else " (${t.about})"}. The user's appearance is currently ${if (dark) "dark" else "light"}.",
            "Light: ${list(t.light)}",
            "Dark: ${list(t.dark)}",
            "Text font (--tk-font): ${v["--tk-font"] ?: ""}",
            "Display font for titles and headings (--tk-font-display): ${v["--tk-font-display"] ?: ""}",
            "Mono font (--tk-mono): ${v["--tk-mono"] ?: ""}",
            "Shape: corner radius ${v["--tk-radius"] ?: "12px"} on inputs, cards and buttons (--tk-radius), border width ${v["--tk-border-width"] ?: "1px"} in --tk-border, shadow $shadow.",
        ).joinToString("\n")
    }

    /** The model's tools for this person: the invite tools only for an administrator on a server. */
    private val offeredTools: List<String> get() = MODEL_TOOLS + if (model.managesInvites) INVITE_TOOLS else emptyList()

    companion object {
        const val MAX_AUTO_FIXES = 3
        /** How many windows a row holds while the screen is a plain grid (the desktop's default). */
        val COLUMNS = 4u

        /** The two tools that show an app: every request gets exactly one of them (`tinker_core::tools::SHOW_APP`). */
        val SHOW_APP = listOf("render_ui", "render_openui")

        /** The model's tools besides `render_ui` that run on Android (`tinker_core::tools::specs`);
         *  `render_openui` is offered only while it is listed (not turned off). */
        val MODEL_TOOLS = listOf("render_openui", "split_ui", "read_window", "create_theme", "create_presentation") + SharedFolders.TOOLS + listOf("http_request", "open_url", "vfile_save", "vfile_list", "vfile_info",
            "vfile_read", "vfile_open", "vfile_export", "vfile_delete", "database_exists", "convert_datafile_to_db") + DesignSystems.TOOLS + Bridge.LIBRARY_TOOLS.map { it.name }

        /** Errors the model cannot repair by changing the code (`ui/js/widgets/autofix.js`). */
        private val UNFIXABLE = listOf(
            "ResizeObserver loop", "^Script error\\.?$", "user denied", "NotAllowedError|NotFoundError|Permission denied",
            "not set up", "turned off", "/connectors", "locked", "signed_out", "not available in the Android app",
            "not available on Android",
        ).map { Regex(it, RegexOption.IGNORE_CASE) }

        /** The language the model should answer in: the app's, else the device's. */
        val language: String
            get() = when (val l = Strings.language) {
                "pt-PT" -> "pt"
                else -> l.lowercase()
            }.let(Tone::modelCode)
    }
}

/** What the engine reports while it works. */
private sealed interface TurnEvent {
    data class Activity(val label: String) : TurnEvent
    data class Delta(val text: String) : TurnEvent
    data class Render(val title: String, val html: String) : TurnEvent
    data class Done(val text: String) : TurnEvent
}

/** Receives the engine's callbacks (on its threads) and queues them for the session, in order. */
private class Listener(private val events: Channel<TurnEvent>, private val session: StageSession) : TurnListener {
    override fun onActivity(label: String) { events.trySend(TurnEvent.Activity(label)) }
    override fun onDelta(text: String) { events.trySend(TurnEvent.Delta(text)) }
    override fun onRender(title: String, html: String) { events.trySend(TurnEvent.Render(title, html)) }
    override fun onDone(text: String, rendered: Boolean) { events.trySend(TurnEvent.Done(text)) }

    /** The engine waits here (on its own thread) while the tool runs on the main thread, approval included. */
    override fun executeTool(name: String, input: String): ToolOutcome = runBlocking {
        withContext(Dispatchers.Main) { session.runTool(name, input) }
    }

    /** The `/model-tools` review: the engine waits here while the person picks the tools. */
    override fun reviewTools(
        selected: List<String>,
        unselected: List<String>,
        said: Map<String, uniffi.tinker_ffi.ClarifierSaid>,
    ): List<String>? = runBlocking {
        withContext(Dispatchers.Main) { session.reviewTools(selected, unselected, said) }
    }

    /** The `/prompt-select-system` review: the engine waits here while the person picks the parts. */
    override fun reviewParts(parts: List<uniffi.tinker_ffi.PromptPartChoice>): List<UInt>? = runBlocking {
        withContext(Dispatchers.Main) { session.reviewParts(parts) }
    }
}

/** What a request cost, for the library's statistics (`TurnRecord` in store/src/model.rs). */
private class TurnRecord(val started: Long, settings: ModelSettings) {
    var promptId: Int? = null
    var appId: Int? = null
    var provider = settings.provider
    var model = settings.model
    var effort = settings.effort
    var fromLibrary = false
    var fresh = false
    var outcome = "cancelled"
    var durationMs = 0
    var waitMs = 0
    var lookupMs = 0
    var firstTokenMs: Long? = null
    var steps = 0L
    var toolCalls = 0L
    var renders = 0L
    var htmlBytes = 0
    var usage = listOf(0UL, 0UL, 0UL, 0UL)
    /** The system prompt the request got (its id in the library, the marked sections it kept, a hash of its text). */
    var systemPrompt: String? = null
    var promptSections: List<String> = emptyList()
    var promptHash: String? = null

    fun apply(s: TurnStats) {
        provider = s.provider
        model = s.model
        effort = s.effort
        steps = s.steps
        toolCalls = s.toolCalls
        renders = s.renders
        firstTokenMs = s.firstTokenMs
        usage = listOf(s.inputTokens, s.outputTokens, s.cacheReadTokens, s.cacheWriteTokens)
        systemPrompt = s.systemPrompt
        promptSections = s.promptSections
        promptHash = s.promptHash
    }

    fun json(): JSONObject = JSONObject()
        .put("prompt_id", promptId ?: JSONObject.NULL).put("app_id", appId ?: JSONObject.NULL)
        .put("provider", provider).put("model", model).put("effort", effort)
        .put("from_library", fromLibrary).put("fresh", fresh).put("outcome", outcome)
        .put("started_at", started / 1000).put("duration_ms", durationMs).put("wait_ms", waitMs).put("lookup_ms", lookupMs)
        .put("first_token_ms", firstTokenMs ?: JSONObject.NULL)
        .put("steps", steps).put("tool_calls", toolCalls).put("renders", renders).put("html_bytes", htmlBytes)
        .put("usage", JSONObject().put("input", usage[0].toLong()).put("output", usage[1].toLong())
            .put("cache_read", usage[2].toLong()).put("cache_write", usage[3].toLong()))
        .put("system_prompt", systemPrompt ?: JSONObject.NULL)
        .put("prompt_sections", JSONArray(promptSections))
        .put("prompt_hash", promptHash ?: JSONObject.NULL)
}

/** A request with its flags (SlashCommands.swift's RequestFlags): `/r` rebuild,
 *  `/scholar`, `/open-ui` (the OpenUI guide), `/w` / `/ws` (the saved app that matches, in a window beside the
 *  app; `/w right of 2` places it), and `/like-app name` (the new app takes after a saved one).
 *  `titles`: the saved apps' titles, to tell where a `/like-app` name ends. */
class RequestFlags(typed: String, titles: List<String> = emptyList()) {
    val prompt: String
    val rebuild: Boolean
    val inWindow: Boolean
    val shell: Boolean
    val scholar: Boolean
    val office: Boolean
    var beside: Int? = null; private set
    var side: WindowSide? = null; private set
    /** The saved apps named with `/like-app` (as typed), the new app taking after them. */
    val likeApps: List<String>
    /** `/like-app pomodoro` with nothing else asked. */
    val likeAlone: Boolean
    /** A request with a flag, not a command. */
    val isRequest get() = (rebuild || inWindow || scholar || office || likeApps.isNotEmpty()) && prompt.isNotEmpty()

    init {
        var text = typed.trim()
        text = Regex("""(^|\s)\\(?=(r|rebuild|w|window|ws|scholar|open-ui|like-app)(\s|$))""").replace(text, "$1/")
        val like = takeLikeApps(text, titles)
        text = like.text
        likeApps = like.names
        likeAlone = like.alone
        if (text.startsWith("\\")) text = "/" + text.drop(1)
        val place = Regex("""(^|\s)/(w|window|ws)\s+(right|left|below|above)(\s+of)?\s+(\d+)(?=\s|$)""", RegexOption.IGNORE_CASE).find(text)
        if (place != null) {
            beside = place.groupValues[5].toIntOrNull()
            side = when (place.groupValues[3].lowercase()) {
                "left" -> WindowSide.LEFT
                "below" -> WindowSide.BELOW
                "above" -> WindowSide.ABOVE
                else -> WindowSide.RIGHT
            }
            text = text.replaceRange(place.range, "${place.groupValues[1]}/${place.groupValues[2]}")
        }
        fun flag(pattern: String): Boolean {
            val re = Regex("""(^|\s)/($pattern)(?=\s|$)""")
            val found = re.containsMatchIn(text)
            if (found) text = re.replace(text, " ")
            return found
        }
        rebuild = flag("r|rebuild")
        shell = flag("ws")
        inWindow = shell || flag("w|window")
        scholar = flag("scholar")
        office = flag("open-ui")
        prompt = text.split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
        if (prompt.isEmpty()) { beside = null; side = null }
    }

    private class Likes(val text: String, val names: List<String>, val alone: Boolean)

    private companion object {
        fun words(s: String) = s.lowercase().split(Regex("""[^\p{L}\p{N}]+""")).filter { it.isNotEmpty() }

        /** Every word of `name` starts a word of `title`. */
        fun startsWords(name: String, title: String): Boolean {
            val n = words(name)
            val t = words(title)
            return n.isNotEmpty() && n.all { w -> t.any { it.startsWith(w) } }
        }

        /** The `/like-app` names in a request, as the desktop's `takeLikeApps`: a name is in quotes, or else the
         *  longest run of words that each start a word of one saved app's title (at least one word). The text
         *  has each as `like “name”`; `alone`: nothing is asked besides them. */
        fun takeLikeApps(text: String, titles: List<String>): Likes {
            val names = mutableListOf<String>()
            val out = StringBuilder()
            val rest = StringBuilder()
            var last = 0
            for (m in Regex("""(^|\s)/like-app(?=\s|$)""", RegexOption.IGNORE_CASE).findAll(text)) {
                if (m.range.first < last) continue
                val before = text.substring(last, m.range.first) + m.groupValues[1]
                out.append(before)
                rest.append(before)
                var at = m.range.last + 1
                while (at < text.length && text[at].isWhitespace()) at++
                val after = text.substring(at)
                var name = ""
                val quoted = Regex("""^["“]([^"”]*)["”]?""").find(after)
                if (quoted != null) {
                    name = quoted.groupValues[1].trim()
                    at += quoted.value.length
                } else {
                    val tokens = Regex("""\S+""").findAll(after).toList()
                    var n = 0
                    while (n < tokens.size && !tokens[n].value.startsWith("/")) {
                        val run = tokens.take(n + 1).joinToString(" ") { it.value }
                        if (n > 0 && titles.none { startsWords(run, it) }) break
                        n++
                    }
                    if (n > 0) {
                        name = tokens.take(n).joinToString(" ") { it.value }
                        at += tokens[n - 1].range.last + 1
                    }
                }
                if (name.isNotEmpty()) {
                    names += name
                    out.append("like “$name”")
                }
                last = at
            }
            val tail = text.substring(minOf(last, text.length))
            out.append(tail)
            rest.append(tail)
            val request = Regex("""(^|\s)/[\w-]+""").replace(rest, " ").isNotBlank()
            return Likes(if (names.isEmpty()) text else out.toString(), names, names.isNotEmpty() && !request)
        }
    }
}

/** A window that takes relayed messages (its web view's host). */
interface PeerEndpoint {
    fun post(message: JSONObject)
}
