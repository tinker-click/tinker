import Foundation
import Observation
import UIKit
import WebKit

/// One conversation on the stage, as on the desktop (`agent/turn.rs` and
/// `ui/js/agent.js`): a request first looks for a saved app; otherwise the
/// shared engine builds one, which is saved to the library. Follow-ups refine
/// the app on screen; its errors can go back to the model (auto-fix).
@MainActor
@Observable
final class StageSession {
    /// The interface on screen.
    struct Shown: Equatable {
        /// Its library row, once saved.
        var appID: Int?
        var title: String
        var html: String
        /// Changes with every render, so the web view starts afresh.
        var version: Int
    }

    private(set) var shown: Shown? {
        didSet { if shown?.version != oldValue?.version { peers[mainPeer] = nil } }
    }
    /// The model's text: streamed while it works, then the final answer.
    private(set) var answer = ""
    /// What the engine is doing, while it works.
    private(set) var activity: String?
    private(set) var busy = false
    /// A problem to show; `needsSetup`: Model settings can fix it.
    private(set) var problem: String?
    private(set) var needsSetup = false
    /// Saved apps that may be what was asked for, while the person picks one.
    private(set) var choices: [RankedApp]?
    /// The requests of this conversation, in order (the first is what Rebuild repeats).
    private(set) var prompts: [String] = []

    /// An extra window (1, 2, …) beside the app: opened by the model (`split_ui`)
    /// or with Open Beside, and saved with the app.
    struct Pane: Identifiable, Equatable {
        /// Changes when the window gets new HTML, so its web view starts afresh.
        let id: UUID
        var title: String
        var html: String
    }

    /// Windows 1, 2, … in order; window 0 is `shown`.
    private(set) var panes: [Pane] = []
    /// How the windows are tiled.
    private(set) var tile: Tile = .pane(0)
    /// The window a phone shows (0 is the app).
    var page = 0
    /// Window 0's address for messages between windows (`tinker.peer`).
    @ObservationIgnored let mainPeer = UUID()
    @ObservationIgnored private var screen = Screen()
    /// The windows changed since they were last saved with the app.
    @ObservationIgnored private var windowsDirty = false
    @ObservationIgnored private var peers: [UUID: WeakPeer] = [:]
    @ObservationIgnored private var peerQueue: [UUID: [[String: Any]]] = [:]
    /// A picture of the app on screen, for the multitasking rail.
    var snapshot: UIImage?
    /// A web page over the stage (Browser.swift); the app keeps running beneath it.
    var browser: BrowserPage?

    static let maxAutoFixes = 3

    let model: AppModel
    /// What the user allowed for this stage's session ("Allow this session").
    @ObservationIgnored var grants: Set<String> = []
    private let conversation = Conversation()
    /// The current request is the statistics report.
    private var statsTurn = false
    /// The saved app on screen in this conversation (`Conversation::app` on the desktop).
    private var current: (id: Int, title: String)?
    private var lastPromptID: Int?
    /// The conversation's first logged request: later ones are its follow-ups (the desktop's /prompts-show).
    private var rootPromptID: Int?
    /// Sources from `set_citations`, saved once the app they belong to is in the library.
    private var citations: String?
    /// Text for the message box to take (`/prompts-show`).
    var draft: String?
    /// Documents attached to the message box, for the next request (Attachments.swift).
    var attachments: [Attachment] = []
    private var widgetErrors: [String] = []
    private var autoFixes = 0
    private var fixTask: Task<Void, Never>?
    private var choice: CheckedContinuation<RankedApp?, Never>?
    /// The choice asked for is a `/like-app` name's, not a saved app to open instead.
    private(set) var choosingLike = false
    /// The tools the prompt clarifier picked for this request and those it left out, while the
    /// person turns them on or off (the `/model-tools` review, `ToolReviewSheet`).
    private(set) var toolReview: ToolReview?
    private var reviewAnswer: CheckedContinuation<[String]?, Never>?
    /// The parts of the prompt the prompt clarifier picked for this request and the others, while
    /// the person turns them on or off (the `/prompt-select-system` review, `PartReviewSheet`).
    private(set) var partReview: [PromptPartChoice]?
    private var partAnswer: CheckedContinuation<[UInt32]?, Never>?

    struct ToolReview {
        let selected: [String]
        let unselected: [String]
        /// What the prompt clarifier said of each tool, by name.
        var said: [String: ClarifierSaid] = [:]
    }
    /// The saved apps named with `/like-app` in this conversation, whose pages `read_reference_app` may read.
    private var referenceIDs = Set<Int>()
    private var stopped = false

    init(model: AppModel) {
        self.model = model
    }

    var title: String { shown?.title ?? "" }
    var canRebuild: Bool { !busy && !prompts.isEmpty }
    /// Nothing on the stage yet: no app, no answer, nothing in progress.
    var isIdle: Bool { shown == nil && answer.isEmpty && !busy && problem == nil }

    // MARK: pictures

    /// The web view showing the app, for its picture.
    @ObservationIgnored private weak var web: WKWebView?
    @ObservationIgnored private var thumbTried: Set<Int> = []

    /// The app on screen has loaded.
    func attach(_ web: WKWebView) {
        self.web = web
        autoThumb()
        // For the multitasking rail, once the app has settled.
        let version = shown?.version
        Task {
            try? await Task.sleep(for: .milliseconds(1500))
            if shown?.version == version { await takeSnapshot() }
        }
    }

    /// A saved app without a picture gets one, taken once it has settled.
    private func autoThumb() {
        guard let id = shown?.appID, model.thumbs[id] == nil, web != nil, !thumbTried.contains(id) else { return }
        thumbTried.insert(id)
        Task {
            try? await Task.sleep(for: .milliseconds(1500))
            guard shown?.appID == id, let web, let image = await Thumbnail.capture(web) else { return }
            await model.saveThumb(image, for: id)
        }
    }

    /// A picture of what is on screen now, for the multitasking rail.
    func takeSnapshot() async {
        guard shown != nil, let web else { return }
        if let image = await Thumbnail.capture(web) { snapshot = image }
    }

    /// What is on screen as a page that opens in any browser (the desktop's
    /// /export-answer): the app, or the model's answer. Shared with the share sheet.
    func exportAnswer() {
        let title: String, page: String
        if let shown {
            title = shown.title.isEmpty ? "App" : shown.title
            page = Runtime.standalone(shown.html)
        } else if !answer.isEmpty {
            title = "Answer"
            let text = answer.replacingOccurrences(of: "&", with: "&amp;").replacingOccurrences(of: "<", with: "&lt;")
            page = Runtime.standalone("<body style=\"font-family:var(--tk-font);color:var(--tk-fg);max-width:42rem;margin:2rem auto;padding:0 1rem\"><pre style=\"white-space:pre-wrap;font:inherit\">\(text)</pre></body>")
        } else {
            return model.show(String(localized: "There is nothing on screen to export."))
        }
        let url = FileManager.default.temporaryDirectory.appending(path: "\(fileStem(title: title, fallback: "Tinker")).html")
        do {
            try Data(page.utf8).write(to: url)
            model.share(url)
        } catch {
            model.show(String(localized: "Could not export: \(describe(error))"))
        }
    }

    /// The desktop's /export-to-powerpoint: the model describes the app on screen as a deck.
    func exportToPowerPoint() {
        guard shown != nil else { return model.show(String(localized: "There is no app on screen to export.")) }
        send("Export the app that is on screen to a PowerPoint presentation. Call create_presentation once: "
             + "a title slide with the app's name, a slide on what it does and who it is for, one slide per main "
             + "feature or screen, and a closing slide with how to use it. Use the app's own colors and real "
             + "content or sample data, not placeholders. Then call vfile_export so I can save the .pptx. "
             + "Do not change the app on screen.")
    }

    /// Use what is on screen now as the app's picture.
    func useAsPicture() async {
        guard let id = shown?.appID, let web, let image = await Thumbnail.capture(web) else {
            model.show(String(localized: "There is no saved app on screen to take a picture of."))
            return
        }
        await model.saveThumb(image, for: id)
        model.show(String(localized: "Saved as the app's picture."))
    }

    /// Bumped to start the app on screen again from scratch.
    private(set) var reloads = 0
    /// Show a web page on the stage, in the page already open if there is one.
    func openBrowser(_ url: URL) {
        if let browser { browser.load(url) } else { browser = BrowserPage(url: url) }
    }

    func closeBrowser() { browser = nil }

    func restart() {
        forgetMainPeer()
        reloads += 1
    }

    /// Bumped to ask the message box to take the keyboard (⌘L).
    private(set) var focusRequests = 0
    func focusComposer() { focusRequests += 1 }

    /// The saved app this stage was opened for, shown once.
    private var started = false
    func start(with app: AppSummary?) {
        guard !started else { return }
        started = true
        if let app { open(app) }
    }

    // MARK: requests

    /// Process what the person typed.
    func send(_ text: String) {
        let request = RequestFlags(text, titles: model.apps.map(\.title))
        let prompt = request.prompt
        guard !busy else { return }
        if request.likeAlone { return model.show(String(localized: "Say what to build too, for example “a countdown for my workouts /like-app pomodoro”.")) }
        guard !prompt.isEmpty else { return }
        autoFixes = 0
        Welcome.done = true
        if request.inWindow, shown != nil {
            Task { await openMatching(request) }
            return
        }
        // Attached documents go to the model only; a request about them is never answered by a saved app.
        let documents = attachedContext
        let sheets = attachedSheets
        let pictures = attachedPictures
        let attached = !attachments.isEmpty
        attachments = []
        // A `/scholar` or `/open-ui` request must answer with its own guide, so a saved app never stands in for it.
        let liked = !request.likeApps.isEmpty
        Task {
            var references: [ReferenceApp] = []
            if liked {
                guard let found = await resolveLikes(request.likeApps) else { return }
                references = found
            }
            // Attached spreadsheets go into one database as the turn starts (the desktop's `attach_database`).
            var tables = ""
            if !sheets.isEmpty {
                busy = true
                activity = String(localized: "Thinking…")
                tables = await attachDatabase(sheets)
                busy = false
                activity = nil
            }
            await run(prompt, skipCache: request.rebuild || request.scholar || request.office || attached || liked,
                      context: documents + tables, scholar: request.scholar, office: request.office, references: references,
                      pictures: pictures)
        }
    }

    /// The saved apps named with `/like-app`, asking which when several fit as well; nil (with a message)
    /// when a name matches nothing or no app is picked.
    private func resolveLikes(_ names: [String]) async -> [ReferenceApp]? {
        let apps = model.apps
        var out: [ReferenceApp] = []
        for name in names {
            let named = apps.map { NamedApp(id: Int64($0.id), title: $0.title, prompt: $0.prompt) }
            let id: Int
            switch likeResolve(name: name, apps: named) {
            case .one(let found): id = Int(found)
            case .several(let ids):
                busy = true
                activity = String(localized: "Pick the app you meant")
                let picked = await withCheckedContinuation { c in
                    choice = c
                    choosingLike = true
                    choices = ids.compactMap { id in apps.first { Int64($0.id) == id } }.map { RankedApp(app: $0, score: 0) }
                }
                choices = nil
                choosingLike = false
                busy = false
                activity = nil
                guard let picked else {
                    model.show(String(localized: "Stopped: no app picked for /like-app \(name)."))
                    return nil
                }
                id = picked.app.id
            case .none:
                model.show(String(localized: "No saved app matches “\(name)”. Type /like-app and a space to see your apps."))
                return nil
            }
            guard !out.contains(where: { $0.id == Int64(id) }) else { continue }
            guard let app = apps.first(where: { $0.id == id }), let hit = try? await model.call({ try await $0.app(id: id) }) else {
                model.show(String(localized: "The app “\(name)” is no longer in the library."))
                return nil
            }
            out.append(ReferenceApp(id: Int64(id), title: hit.title, prompt: app.prompt, html: hit.html))
        }
        return out
    }

    /// `/w` and `/ws`: open the saved app that matches the request in a window
    /// beside the app; `/ws` keeps nothing (the windows saved with the app stay
    /// as they were). With no match, the model is asked for it in a new window.
    private func openMatching(_ request: RequestFlags) async {
        let q = rankQuery(strict: false)
        let ranked = (try? await model.call { try await $0.rank(request.prompt, minScore: q.minScore, limit: Int(q.limit)) }) ?? []
        var found: AppSummary?
        if !ranked.isEmpty {
            busy = true
            activity = String(localized: "Checking your saved apps…")
            let (clarifier, asked, candidates) = forLookup(request.prompt, ranked)
            let decision = await decideLookup(clarifier: clarifier, prompt: asked, lang: Self.language,
                                              candidates: candidates, strict: false, listener: LookupBridge {})
            busy = false
            activity = nil
            switch decision {
            case .open(let i): found = ranked[Int(i)].app
            case .choose(let indexes): found = indexes.first.map { ranked[Int($0)].app }
            default: break
            }
        }
        if let found {
            openBeside(found, beside: request.place?.beside, side: request.place?.side, keep: !request.shell)
        } else {
            model.show(String(localized: "No saved app matches; the model makes one beside the app."))
            await run(request.prompt + " (in a new window beside the app, with split_ui)", skipCache: true)
        }
    }

    /// `/clear`: an empty stage, the conversation forgotten.
    func clear() async {
        stop()
        await startOver()
    }

    /// `/app-save`: put what is on screen in the library (an app made by a
    /// request is there already; a statistics report or a layout is not).
    func saveShown() async {
        guard let shown, shown.appID == nil else { return }
        let request = prompts.first ?? shown.title
        let html = shown.html, title = shown.title
        do {
            let id = try await model.call {
                try await $0.insertApp(prompt: request, title: title, html: html, provider: "", model: "", language: Self.language)
            }
            current = (id, title)
            self.shown?.appID = id
            await model.refresh()
            model.show(String(localized: "\(title) is in your library now."))
        } catch {
            model.show(describe(error))
        }
    }

    /// `/export-to-pdf`: the app on screen as it looks now, as a PDF for the share sheet.
    func exportPDF() async {
        guard let shown, let web else { return model.show(String(localized: "There is no app on screen.")) }
        do {
            let data = try await web.pdf()
            let url = FileManager.default.temporaryDirectory.appending(path: "\(fileStem(title: shown.title, fallback: "Tinker")).pdf")
            try data.write(to: url)
            model.share(url)
        } catch {
            model.show(String(localized: "Could not make the PDF: \(describe(error))"))
        }
    }

    // MARK: citations (the Scholar guide's `set_citations`)

    /// The sources the model gave for the interface on screen: kept with the app.
    func recordCitations(_ input: String) async -> ToolOutcome {
        do {
            let list = try checkCitations(input: input)
            citations = list
            await saveCitations()
            let n = (try? JSONSerialization.jsonObject(with: Data(list.utf8)) as? [Any])?.count ?? 0
            return ToolOutcome(content: "\(n) citations recorded with the app.", isError: false)
        } catch {
            return ToolOutcome(content: describe(error), isError: true)
        }
    }

    private func saveCitations() async {
        guard !statsTurn, let list = citations, let id = current?.id else { return }
        if (try? await model.call({ try await $0.rpcJSON("set_app_citations", [id, list]) })) != nil {
            citations = nil
        }
    }

    /// `read_reference_app`: more of a page named with `/like-app`.
    func readReference(_ input: String) async -> ToolOutcome {
        let args = (try? JSONSerialization.jsonObject(with: Data(input.utf8))) as? [String: Any] ?? [:]
        let id = (args["id"] as? Int) ?? -1
        guard referenceIDs.contains(id) else {
            return ToolOutcome(content: "App \(id) was not named with /like-app in this conversation.", isError: true)
        }
        guard let hit = (try? await model.call { try await $0.app(id: id) }) ?? nil else {
            return ToolOutcome(content: "App \(id) is no longer in the library.", isError: true)
        }
        let offset = UInt64(max((args["offset"] as? Int) ?? 0, 0))
        return ToolOutcome(content: readReferencePart(id: Int64(id), html: hit.html, offset: offset), isError: false)
    }

    /// The usage statistics, drawn by the model as a dashboard (the desktop's
    /// `/stats`): not looked up in the library, not saved, not counted.
    func showStats() {
        guard !busy else { return }
        Task {
            await startOver()
            guard let data = try? await model.call({ try await $0.rpcJSON("stats", []) }),
                  let json = try? JSONSerialization.data(withJSONObject: data, options: [.prettyPrinted, .sortedKeys]) else {
                problem = String(localized: "Could not read the statistics from the server.")
                return
            }
            await run("Show my usage statistics", skipCache: true,
                      context: statsBrief() + String(decoding: json, as: UTF8.self), stats: true)
        }
    }

    /// `/prompt-test` (the desktop's Model > Test…): `text` under the system prompt `promptID` sent
    /// whole and composed by the prompt clarifier, each sent once; the report takes the stage like
    /// the statistics (not looked up, saved or counted).
    func showPromptTest(_ text: String, promptID: String, parallel: Bool) {
        guard !busy else { return }
        Task {
            await startOver()
            let settings: ModelSettings
            switch await model.resolveModel() {
            case .success(let s): settings = s
            case .failure(let p):
                problem = p.text
                needsSetup = { if case .setUp = p { true } else { false } }()
                return
            }
            busy = true
            statsTurn = true
            problem = nil
            answer = ""
            activity = String(localized: "Testing the prompts…")
            defer { busy = false; activity = nil }
            let off = await model.toolsOff()
            await model.mcp.prepare()
            let connectors = model.mcp.forRequest(off: off)
            // The SQLite connector, once set up, answers the database reads (a turn's spreadsheets too).
            let data = model.data.forRequest(off: off, key: model.vault.key)
            let sqlite = model.data.sqliteReady(key: model.vault.key)
                ? SqliteConnector(tools: [], notes: "")
                : sqliteConnector(attached: Databases.attachedFolder.path, folder: Databases.folder.path, off: off)
            let dark = UITraitCollection.current.userInterfaceStyle == .dark
            let design = off.contains("get_design_system") ? "" : (try? await model.call { await self.model.designs.promptSection($0) }) ?? ""
            // As in a turn: with a database's privacy on and the model (or the prompt clarifier)
            // elsewhere, the request goes scrubbed.
            let sent: String
            do {
                let toClarifier = model.clarifierGuarded // worked out first: it tells the engine whether to log its questions
                sent = model.guards(settings) || toClarifier ? try model.privacy.scrub(text: text) : text
            } catch {
                problem = describe(error)
                return
            }
            let request = TurnRequest(
                text: sent, theme: model.themes.brief(dark: dark), language: Self.language,
                device: DeviceKind.promptName, windows: 0,
                tools: offeredTools.filter { !off.contains($0) }, promptsFolder: model.config.promptsFolder,
                autoPrompt: false, folders: model.folders.names, scholar: false, design: design, office: false, stats: false,
                connectorTools: connectors.tools + sqlite.tools + data.tools, connectorNotes: connectors.notes + sqlite.notes + data.notes,
                clarifier: model.clarifier, references: [], referenceTool: false)
            do {
                let report = try await promptTest(settings: settings, request: request, promptId: promptID,
                                                  parallel: parallel, pages: StandalonePages())
                await show(CachedApp(id: 0, title: String(localized: "Prompt test"), html: report.html), request: text)
                shown?.appID = nil
                current = nil
                answer = report.summary
            } catch {
                problem = describe(error)
            }
        }
    }

    /// A sample of the welcome tour, as if its request had been typed: on screen
    /// before any model is set up, in the library (once) when the account may add
    /// apps, and ready to refine.
    func openSample(_ sample: Sample) {
        guard !busy, let html = sample.html else { return }
        Task {
            await startOver()
            busy = true
            activity = String(localized: "Thinking…")
            defer { busy = false; activity = nil }
            try? await Task.sleep(for: .milliseconds(3000))
            var id: Int?
            if model.config.role.createsApps {
                id = try? await model.call { client -> Int in
                    if let found = try await client.findByHTML(html) { return found }
                    return try await client.insertApp(prompt: sample.prompt, title: sample.title, html: html,
                                                      provider: "sample", model: "", language: "")
                }
            }
            let app = CachedApp(id: id ?? 0, title: sample.title, html: html)
            await show(app, request: sample.prompt)
            if id == nil { shown?.appID = nil; current = nil }
            answer = String(localized: "This one was made earlier, so you could see the idea. Try asking for a change, like “\(sample.refine)”.")
                + (model.config.isReady ? "" : String(localized: " First, set up a model in Model and settings."))
            if id != nil { await model.refresh() }
        }
    }

    /// Build the conversation's first request again from scratch, bypassing the library.
    func rebuild() {
        guard canRebuild, let first = prompts.first else { return }
        Task {
            await startOver()
            await run(first, skipCache: true)
        }
    }

    /// Show a saved app, ready to be refined.
    func open(_ app: AppSummary) {
        Task {
            await startOver()
            busy = true
            activity = String(localized: "Opening…")
            defer { busy = false; activity = nil }
            do {
                let found = try await model.load(id: app.id)
                // Rebuild repeats the request the app was first built from.
                let original = app.prompt.components(separatedBy: " → ").first ?? ""
                await show(found, request: original.isEmpty ? app.title : original)
                answer = ""
            } catch {
                problem = describe(error)
            }
        }
    }

    /// Stop the request in progress.
    func stop() {
        stopped = true
        conversation.cancel()
        choice?.resume(returning: nil)
        choice = nil
        answerToolReview(nil)
        answerPartReview(nil)
    }

    /// The engine asks which parts of the prompt to send (`TurnBridge.reviewParts`); nil stops the request.
    func reviewParts(_ parts: [PromptPartChoice]) async -> [UInt32]? {
        if stopped { return nil }
        activity = String(localized: "Choose the parts of the prompt for this request")
        return await withCheckedContinuation { c in
            partAnswer = c
            partReview = parts
        }
    }

    /// The indexes of the parts to send (Continue), or nil to stop the request.
    func answerPartReview(_ on: [UInt32]?) {
        partReview = nil
        partAnswer?.resume(returning: on)
        partAnswer = nil
    }

    /// The engine asks which tools to offer (`TurnBridge.reviewTools`); nil stops the request.
    func reviewTools(selected: [String], unselected: [String], said: [String: ClarifierSaid]) async -> [String]? {
        if stopped { return nil }
        activity = String(localized: "Choose the tools for this request")
        return await withCheckedContinuation { c in
            reviewAnswer = c
            toolReview = ToolReview(selected: selected, unselected: unselected, said: said)
        }
    }

    /// The tools to offer (Continue), or nil to stop the request.
    func answerToolReview(_ on: [String]?) {
        toolReview = nil
        reviewAnswer?.resume(returning: on)
        reviewAnswer = nil
    }

    /// The person picked a saved app (or `nil`: create a new one).
    func choose(_ app: RankedApp?) {
        choice?.resume(returning: app)
        choice = nil
    }

    private func startOver() async {
        await conversation.reset()
        current = nil
        prompts = []
        lastPromptID = nil
        rootPromptID = nil
        citations = nil
        shown = nil
        resetWindows()
        answer = ""
        problem = nil
        widgetErrors = []
        autoFixes = 0
        referenceIDs = []
    }

    /// `context`: what the model gets after the request (the statistics); `stats`:
    /// the statistics report, which is not logged, saved or counted. `scholar` and `office`:
    /// the request answers with the Scholar or OpenUI guide (the engine keeps them for the follow-ups).
    private func run(_ prompt: String, skipCache: Bool, fixing: Bool = false, context: String = "", stats: Bool = false,
                     scholar: Bool = false, office: Bool = false, references: [ReferenceApp] = [],
                     pictures: [TurnImage] = []) async {
        let settings: ModelSettings
        switch await model.resolveModel() {
        case .success(let s): settings = s
        case .failure(let p):
            problem = p.text
            needsSetup = { if case .setUp = p { true } else { false } }()
            return
        }
        busy = true
        chatterNewTurn()
        stopped = false
        problem = nil
        needsSetup = false
        answer = ""
        activity = fixing ? String(localized: "Fixing errors (\(autoFixes) of \(Self.maxAutoFixes))…") : String(localized: "Thinking…")
        // Left running in the background, it says when it is done (TurnNotice.swift).
        let hold = TurnNotice.started()
        defer {
            busy = false
            activity = nil
            TurnNotice.ended(hold, title: title, failed: problem != nil, stopped: stopped)
        }

        var record = TurnRecord(started: Date(), settings: settings)
        let fresh = await conversation.isEmpty()
        record.fresh = fresh
        prompts.append(prompt)
        statsTurn = stats
        if !stats {
            lastPromptID = try? await model.call { try await $0.logPrompt(prompt) }
            if let p = lastPromptID {
                if fresh || rootPromptID == nil {
                    rootPromptID = p
                } else if let root = rootPromptID {
                    try? await model.call { try await $0.setPromptRoot(p, root: root) }
                }
            }
        }
        record.promptID = lastPromptID

        // Only a conversation's first request looks in the library: a message while an app is on
        // screen improves that app, however much it sounds like another saved one. It never opens
        // another app, never puts up "Pick a saved app", and the prompt clarifier is not asked which fits.
        if model.config.reuseApps && !skipCache && fresh {
            let looked = Date()
            let (hit, newRequest) = await lookUp(prompt, fresh: fresh, record: &record)
            record.lookupMs = ms(since: looked) - record.waitMs
            if stopped { return await finish(&record, outcome: "cancelled") }
            if newRequest && !fresh {
                // Leave the app that was on screen behind: start a new conversation.
                await conversation.reset()
                current = nil
                prompts = [prompt]
                if let p = lastPromptID {
                    // It starts the new conversation: no longer a follow-up of the old one.
                    rootPromptID = p
                    try? await model.call { try await $0.setPromptRoot(p, root: nil) }
                }
                shown = nil
                resetWindows()
                widgetErrors = []
            }
            if let hit {
                do {
                    let app = try await model.load(id: hit.id)
                    await show(app, request: prompt)
                    answer = "Opened from your library. Use Rebuild to generate a fresh one."
                    record.fromLibrary = true
                    record.appID = app.id
                    record.htmlBytes = app.html.utf8.count
                    if let p = lastPromptID {
                        try? await model.call { try await $0.linkPrompt(p, app: app.id, fromCache: true) }
                    }
                    return await finish(&record, outcome: "ok")
                } catch {
                    problem = describe(error)
                    return await finish(&record, outcome: "error")
                }
            }
        }

        // A locked app stays as it is (App > Lock): a request that would change it, auto-fix
        // included, stops here, before the model is asked, as on the desktop.
        if !stats, let id = shown?.appID, model.apps.first(where: { $0.id == id })?.isLocked == true {
            problem = String(localized: "This app is locked. Choose Edit in its menu to change it.")
            return await finish(&record, outcome: "error")
        }

        let errors = widgetErrors
        widgetErrors = []
        referenceIDs.formUnion(references.map { Int($0.id) })
        let off = await model.toolsOff()
        await model.mcp.prepare()
        let connectors = model.mcp.forRequest(off: off)
        // Reads of the databases (a turn's attached spreadsheets), as the desktop's SQLite connector.
        // The SQLite connector, once set up, answers the database reads (a turn's spreadsheets too).
        let data = model.data.forRequest(off: off, key: model.vault.key)
        let sqlite = model.data.sqliteReady(key: model.vault.key)
            ? SqliteConnector(tools: [], notes: "")
            : sqliteConnector(attached: Databases.attachedFolder.path, folder: Databases.folder.path, off: off)
        let dark = UITraitCollection.current.userInterfaceStyle == .dark
        // The design system new apps use goes in the system prompt whole.
        let design = stats || off.contains("get_design_system") ? "" : (try? await model.call { await self.model.designs.promptSection($0) }) ?? ""
        let sent: String
        do {
            sent = stats ? prompt + context : try model.guarded(prompt + errorContext(errors: errors) + context, kind: "request", source: "request", settings: settings, clarifier: true)
        } catch {
            // The placeholders can't be opened: nothing goes to the model.
            problem = describe(error)
            return await finish(&record, outcome: "error")
        }
        // Asked here: an `await` can't go on the right of `&&`.
        let reviewTools = stats ? false : await model.reviewTools()
        let reviewParts = stats ? false : await model.reviewParts()
        let request = TurnRequest(
            text: sent,
            theme: stats ? "" : model.themes.brief(dark: dark),
            language: Self.language,
            device: DeviceKind.promptName,
            // The app on screen and the windows beside it, for the prompt's `<window_count/>`.
            windows: UInt32((shown == nil ? 0 : 1) + screen.windows().count),
            tools: offeredTools.filter { !off.contains($0) },
            promptsFolder: model.config.promptsFolder,
            autoPrompt: await model.autoPrompt(),
            folders: model.folders.names,
            scholar: scholar, design: design, office: office, stats: stats,
            connectorTools: stats ? [] : connectors.tools + sqlite.tools + data.tools, connectorNotes: connectors.notes + sqlite.notes + (stats ? "" : data.notes),
            // The prompt clarifier may pick the system prompt (Chat, Scholar, OpenUI).
            clarifier: model.clarifier,
            references: references, referenceTool: !referenceIDs.isEmpty,
            // Long pictures in the app's code go to the model as placeholders (Settings > Pictures).
            stubImages: model.config.stubAppImages,
            // Attached pictures go to the model ahead of the request, each named (Attachments.swift).
            images: pictures,
            // The `/model-tools` review: the tools picked for this request, to change first.
            reviewTools: reviewTools,
            // The `/prompt-select-system` review (the engine asks only in the automatic mode).
            reviewParts: reviewParts)
        let (events, sink) = AsyncStream.makeStream(of: TurnEvent.self)
        // The engine's callbacks, handled one after another in the order they came.
        let handler = Task {
            for await event in events {
                switch event {
                case .activity(let label): activity = model.revealed(label)
                case .delta(let text): answer = model.revealed(answer + text)
                case .render(let title, let html): await render(rawTitle: title, html: html, request: prompt, settings: settings)
                case .done(let text): answer = model.revealed(text)
                }
            }
        }
        do {
            let stats = try await conversation.send(settings: settings, request: request, listener: TurnBridge(sink, session: self))
            sink.finish()
            await handler.value
            record.apply(stats)
            record.appID = shown?.appID
            record.htmlBytes = shown?.html.utf8.count ?? 0
            if let error = stats.error { problem = inOwnWords(error) }
            await finish(&record, outcome: stats.outcome)
        } catch {
            sink.finish()
            await handler.value
            // It never started (no model, no key): nothing to record.
            problem = describe(error)
        }
    }

    /// Look for a saved app. Returns the one to open, if any, and whether the
    /// request turned out to be a new one (something in the library matched).
    /// What the library lookup asks the prompt clarifier: the library is searched for the request
    /// as typed, but with a database's privacy on and the clarifier elsewhere it gets the request
    /// and the saved apps scrubbed, and is not asked (nil) when they can't be. As Android's.
    private func forLookup(_ prompt: String, _ ranked: [RankedApp]) -> (Clarifier?, String, [LookupCandidate]) {
        let candidates = ranked.map { LookupCandidate(title: $0.app.title, prompt: $0.app.prompt, score: $0.score) }
        guard model.clarifierGuarded else { return (model.clarifier, prompt, candidates) }
        if let asked = model.forClarifier(prompt),
           let scrubbed = try? candidates.map({ LookupCandidate(title: try model.privacy.scrub(text: $0.title), prompt: try model.privacy.scrub(text: $0.prompt), score: $0.score) }) {
            return (model.clarifier, asked, scrubbed)
        }
        return (nil, prompt, candidates)
    }

    private func lookUp(_ prompt: String, fresh: Bool, record: inout TurnRecord) async -> (AppSummary?, Bool) {
        let strict = !fresh
        let q = rankQuery(strict: strict)
        guard let ranked = try? await model.call({ try await $0.rank(prompt, minScore: q.minScore, limit: Int(q.limit)) }),
              !ranked.isEmpty else { return (nil, false) }
        let (clarifier, asked, candidates) = forLookup(prompt, ranked)
        let listener = LookupBridge { [weak self] in
            Task { @MainActor in self?.activity = String(localized: "Checking your saved apps…") }
        }
        let decision = await decideLookup(clarifier: clarifier, prompt: asked, lang: Self.language, candidates: candidates, strict: strict, listener: listener)
        switch decision {
        case .nothing:
            return (nil, false)
        case .open(let i):
            return (ranked[Int(i)].app, true)
        case .choose(let indexes):
            activity = String(localized: "Pick a saved app, or create a new one")
            let asked = Date()
            let picked = await withCheckedContinuation { c in
                choice = c
                choices = indexes.map { ranked[Int($0)] }
            }
            choices = nil
            activity = String(localized: "Thinking…")
            record.waitMs += ms(since: asked)
            return (picked?.app, true)
        }
    }

    private func finish(_ record: inout TurnRecord, outcome: String) async {
        await ErrorReports.shared.flush(model)
        if statsTurn { return } // the report is not counted
        await saveWindows()
        record.outcome = outcome
        record.durationMs = ms(since: record.started)
        let json = record.json
        try? await model.call { try await $0.insertTurn(json) }
        if record.appID != nil { await model.refresh() }
    }

    /// Put a saved app on screen and into the history, so follow-ups refine it.
    private func show(_ app: CachedApp, request: String) async {
        loadWindows(app.windows)
        await conversation.seedSavedApp(appId: Int64(app.id), title: app.title, html: app.html, prompt: request,
                                        extra: screen.windows())
        if prompts.isEmpty { prompts = [request] }
        current = (app.id, app.title)
        shown = Shown(appID: app.id, title: app.title, html: app.html, version: (shown?.version ?? 0) + 1)
    }

    /// A saved app in window 0 from the app library tools (`apps_open`): nothing
    /// is saved, the conversation and the other windows stay.
    func showFromLibrary(_ app: CachedApp) {
        current = (app.id, app.title)
        shown = Shown(appID: app.id, title: app.title, html: app.html, version: (shown?.version ?? 0) + 1)
    }

    // MARK: saving

    /// Show an interface, then save it: with an app on screen it is a new
    /// version of that app (only /app-duplicate makes a new app from it),
    /// otherwise a new app.
    private func render(rawTitle: String, html: String, request: String, settings: ModelSettings) async {
        // What the screen shows has the real values, not privacy placeholders (the page's own
        // text gets them from its reveal script, WidgetWebView).
        // A new version of the app on screen keeps that app's name (only /rename changes it).
        let title = current?.title ?? cleanTitle(raw: model.revealed(rawTitle), html: html, prompt: request)
        shown = Shown(appID: current?.id, title: title, html: html, version: (shown?.version ?? 0) + 1)
        answer = ""
        if statsTurn { return } // the statistics report is not saved
        let mayCreate = model.config.role.createsApps
        let action = saveAction(currentId: current.map { Int64($0.id) }, currentTitle: current?.title ?? "", title: title, mayCreate: mayCreate)
        var saved: Int?
        if case .update(let id) = action {
            do {
                try await model.call { try await $0.updateApp(id: Int(id), refinement: request, html: html, provider: settings.provider, model: settings.model) }
                saved = Int(id)
            } catch {
                // If the app was deleted from the library meanwhile, save it as new.
                if !mayCreate { return }
            }
        }
        if saved == nil, action != .skip {
            let language = Self.language
            // An app saved as new while another is on screen (that one was deleted
            // meanwhile) carries on its requests, so it keeps the request that started it
            // (`tinker_core::library::follow_on`).
            var prompt = request
            if let id = current?.id, let found = try? await model.call({ try await $0.appPrompt(id) }) {
                let chain = found.trimmingCharacters(in: .whitespaces)
                if !chain.isEmpty { prompt = "\(chain) → \(request.trimmingCharacters(in: .whitespaces))" }
            }
            saved = try? await model.call {
                try await $0.insertApp(prompt: prompt, title: title, html: html, provider: settings.provider, model: settings.model, language: language)
            }
        }
        guard let saved else { return }
        if let p = lastPromptID {
            try? await model.call { try await $0.linkPrompt(p, app: saved, fromCache: false) }
        }
        _ = try? await model.call { await self.model.designs.record(on: saved, $0) }
        current = (saved, title)
        if !panes.isEmpty { windowsDirty = true }
        await saveWindows()
        if shown?.html == html {
            shown?.appID = saved
            autoThumb()
        }
        await saveCitations()
    }

    // MARK: windows

    /// How many windows a row holds while the screen is a plain grid (the desktop's default).
    static let columns: UInt32 = 4

    /// The model's `split_ui`: the engine applies it, the stage shows the result.
    func splitUI(_ input: String) -> ToolOutcome {
        do {
            let result = try screen.splitUi(input: input, columns: Self.columns)
            syncWindows(opened: result.opened.map(Int.init), closed: result.closed.map(Int.init), all: result.closedAll)
            return ToolOutcome(content: result.note, isError: false)
        } catch {
            return ToolOutcome(content: describe(error), isError: true)
        }
    }

    /// The model's `read_window`: the title and HTML a window shows (window 0 is the app on screen).
    func readWindow(_ input: String) -> ToolOutcome {
        do {
            return ToolOutcome(content: try screen.readWindow(input: input, app: shown.map { ExtraWindow(title: $0.title, html: $0.html, shell: false) }), isError: false)
        } catch {
            return ToolOutcome(content: describe(error), isError: true)
        }
    }

    /// Open a saved app in a window beside the app on screen (the desktop's `/w`),
    /// next to window `beside` when given. The model is told, so follow-ups know.
    func openBeside(_ app: AppSummary, beside: Int? = nil, side: WindowSide? = nil, keep: Bool = true) {
        guard shown != nil else { return open(app) }
        guard !busy else { return model.show(String(localized: "Wait for the current request to finish first.")) }
        Task {
            do {
                let found = try await model.load(id: app.id)
                let index = try screen.openNext(window: ExtraWindow(title: found.title, html: found.html, shell: false),
                                                beside: beside.map(UInt32.init), side: side, columns: Self.columns)
                syncWindows(opened: Int(index))
                page = Int(index)
                // `/ws`: nothing kept, nor told to the model.
                guard keep else { return }
                await conversation.recordOpenedWindow(appId: Int64(found.id), prompt: "Open “\(found.title)” beside it.",
                                                      index: index, title: found.title, html: found.html, note: screen.note())
                await saveWindows()
            } catch {
                model.show(String(localized: "Could not open it beside: \(describe(error))"))
            }
        }
    }

    /// Save the screen (this app and the windows beside it) as a layout. Returns
    /// the name it was saved under, or nil when the name is taken (and `replace` is off).
    func saveLayout(named name: String, replace: Bool) throws -> String? {
        guard let shown else { throw APIError.server("There is nothing on screen to save.") }
        return try model.layoutShelf.save(name: name, title: shown.title, html: shown.html, screen: screen, replace: replace)
    }

    /// Show a saved layout on this stage, ready to refine.
    func openLayout(_ layout: LayoutData) {
        Task {
            await startOver()
            loadWindows(layout.windowsJson)
            let prompt = "Open the layout “\(layout.name)”."
            await conversation.seedLayout(title: layout.title, html: layout.html, prompt: prompt, extra: screen.windows())
            prompts = [prompt]
            shown = Shown(appID: nil, title: layout.title, html: layout.html, version: (shown?.version ?? 0) + 1)
            answer = "Opened the layout “\(layout.name)”."
        }
    }

    func closeWindow(_ n: Int) {
        arrange(closed: n) { try $0.close(index: UInt32(n)) }
    }

    func moveWindow(_ n: Int, beside: Int, side: WindowSide) {
        arrange { try $0.moveTo(n: UInt32(n), beside: UInt32(beside), side: side) }
    }

    func swapWindows(_ a: Int, _ b: Int) {
        guard a != b else { return }
        arrange { try $0.swap(a: UInt32(a), b: UInt32(b)) }
    }

    /// A divider was dragged: the sizes of the split at `path`, in percent.
    func resize(path: [Int], sizes: [Double]) {
        arrange { try $0.resize(path: path.map(UInt32.init), weights: sizes) }
    }

    /// Sizes shown while a divider is being dragged (`resize` keeps them).
    func previewResize(path: [Int], sizes: [Double]) {
        tile = tile.resized(at: path, sizes: sizes)
    }

    private func arrange(closed: Int? = nil, _ change: (Screen) throws -> Void) {
        do {
            try change(screen)
            syncWindows(closed: closed)
            Task { await saveWindows() }
        } catch {
            model.show(describe(error))
            tile = Tile(layoutJSON: screen.layoutJson()) // undo a preview
        }
    }

    private func resetWindows() {
        screen = Screen()
        panes = []
        tile = .pane(0)
        page = 0
        windowsDirty = false
        pushPeerState()
    }

    private func loadWindows(_ json: String?) {
        screen = json.map { Screen.fromSaved(json: $0) } ?? Screen()
        panes = screen.windows().map { Pane(id: UUID(), title: $0.title, html: $0.html) }
        tile = Tile(layoutJSON: screen.layoutJson())
        page = 0
        windowsDirty = false
        pushPeerState()
    }

    /// Bring the panes in line with the screen after a change: a window opened
    /// (or given new HTML), closed, or all of them closed.
    private func syncWindows(opened: Int? = nil, closed: Int? = nil, all: Bool = false) {
        let windows = screen.windows()
        if all { panes = [] }
        if let closed, closed >= 1, closed <= panes.count {
            let gone = panes.remove(at: closed - 1)
            peers[gone.id] = nil
            peerQueue[gone.id] = nil
        }
        if let opened, opened >= 1 {
            let fresh = Pane(id: UUID(), title: "", html: "")
            if opened <= panes.count { panes[opened - 1] = fresh } else { panes.append(fresh) }
        }
        // The engine's list is the truth; keep the identities that still line up.
        panes = windows.enumerated().map { i, w in
            Pane(id: i < panes.count ? panes[i].id : UUID(), title: w.title, html: w.html)
        }
        tile = Tile(layoutJSON: screen.layoutJson())
        page = min(page, panes.count)
        windowsDirty = true
        pushPeerState()
    }

    /// Save the windows with the app on screen, once it is in the library.
    private func saveWindows() async {
        guard windowsDirty, !statsTurn, let id = current?.id else { return }
        windowsDirty = false
        let saved = (try? JSONSerialization.jsonObject(with: Data(screen.persistedJson().utf8), options: [.fragmentsAllowed])) ?? NSNull()
        do {
            try await model.call { try await $0.setWindows(id, saved) }
        } catch {
            windowsDirty = true
        }
    }

    // MARK: messages between windows

    /// Window addresses in order: 0 is the app.
    private var peerOrder: [UUID] { [mainPeer] + panes.map(\.id) }

    /// A window's runtime started: it can take messages now.
    func peerReady(_ id: UUID, _ peer: PeerEndpoint) {
        peers[id] = WeakPeer(peer)
        pushPeerState()
        for message in peerQueue.removeValue(forKey: id) ?? [] { peer.post(message) }
    }

    /// Pass a window's message on: to window `to`, or to every other window.
    func relayPeer(from id: UUID, payload: Any, to: Int?) {
        let order = peerOrder
        guard let src = order.firstIndex(of: id) else { return }
        let targets = to.map { $0 >= 0 && $0 < order.count ? [order[$0]] : [] } ?? order.filter { $0 != id }
        let message: [String: Any] = ["__tenkts": "peer", "payload": payload, "from": src]
        for target in targets where target != id {
            if let peer = peers[target]?.peer {
                peer.post(message)
            } else if (peerQueue[target]?.count ?? 0) < 200 {
                peerQueue[target, default: []].append(message)
            }
        }
    }

    /// Tell every window its number, how many there are, and its role.
    private func pushPeerState() {
        let order = peerOrder
        for (index, id) in order.enumerated() {
            peers[id]?.peer?.post(["__tenkts": "peer-state", "index": index, "count": order.count,
                                   "role": index == 0 ? "main" : "second", "open": order.count > 1])
        }
    }

    /// Window 0 starts afresh (a new version, or Restart): it registers again once ready.
    private func forgetMainPeer() {
        peers[mainPeer] = nil
    }

    // MARK: auto-fix

    /// Errors the model cannot repair by changing the code (`ui/js/widgets/autofix.js`).
    private static let unfixable = [
        "ResizeObserver loop", "^Script error\\.?$", "user denied",
        "NotAllowedError|NotFoundError|Permission denied", "not set up", "turned off",
        "/connectors", "locked", "signed_out", "not available in the iOS app",
    ].compactMap { try? NSRegularExpression(pattern: $0, options: .caseInsensitive) }

    /// The app on screen reported an error. With auto-fix on, the model is
    /// asked to repair it once the burst of errors ends; otherwise the errors
    /// go with the next message.
    func widgetError(_ message: String) {
        guard !widgetErrors.contains(message), widgetErrors.count < 20 else { return }
        widgetErrors.append(message)
        scheduleAutoFix()
    }

    /// The app on screen is locked (App > Lock): no request or repair changes it.
    var locked: Bool {
        guard let id = shown?.appID else { return false }
        return model.apps.first { $0.id == id }?.isLocked ?? false
    }

    private func scheduleAutoFix() {
        fixTask?.cancel()
        guard model.config.autoFix, autoFixes < Self.maxAutoFixes else { return }
        let fixable = widgetErrors.filter { m in
            !Self.unfixable.contains { $0.firstMatch(in: m, range: NSRange(m.startIndex..., in: m)) != nil }
        }
        guard !fixable.isEmpty, let version = shown?.version, !locked else { return }
        fixTask = Task { [weak self] in
            for _ in 0..<30 {
                try? await Task.sleep(for: .milliseconds(1500))
                guard let self, !Task.isCancelled, self.shown?.version == version else { return }
                if self.busy || self.choices != nil { continue }
                self.autoFixes += 1
                self.widgetErrors = fixable
                await self.run("Fix the errors this app reported.", skipCache: true, fixing: true)
                return
            }
        }
    }

    // MARK: helpers

    /// The language the model should answer in: the app's (Settings → Tinker →
    /// Language on iOS), else the device's.
    static var language: String {
        let supported = ["en", "de", "fr", "fr-ca", "pt", "pt-br", "nl", "es"]
        for id in Bundle.main.preferredLocalizations + Locale.preferredLanguages {
            let code = id.lowercased()
            if supported.contains(code) { return Tone.modelCode(code) }
            let base = String(code.prefix { $0 != "-" })
            if supported.contains(base) { return Tone.modelCode(base) }
        }
        return "en"
    }
}

private func ms(since date: Date) -> Int { Int(Date().timeIntervalSince(date) * 1000) }

/// What a request cost, for the library's statistics (`TurnRecord` in store/src/model.rs).
private struct TurnRecord {
    let started: Date
    var promptID: Int?
    var appID: Int?
    var provider: String
    var model: String
    var effort: String
    var fromLibrary = false
    var fresh = false
    var outcome = "cancelled"
    var durationMs = 0
    var waitMs = 0
    var lookupMs = 0
    var firstTokenMs: Int?
    var steps = 0
    var toolCalls = 0
    var renders = 0
    var htmlBytes = 0
    var usage = (input: UInt64(0), output: UInt64(0), cacheRead: UInt64(0), cacheWrite: UInt64(0))
    /// The system prompt the request got (its id in the library, the marked sections it kept, a hash of its text).
    var systemPrompt: String?
    var promptSections: [String] = []
    var promptHash: String?

    init(started: Date, settings: ModelSettings) {
        self.started = started
        provider = settings.provider
        model = settings.model
        effort = settings.effort
    }

    mutating func apply(_ s: TurnStats) {
        provider = s.provider
        model = s.model
        effort = s.effort
        steps = Int(s.steps)
        toolCalls = Int(s.toolCalls)
        renders = Int(s.renders)
        firstTokenMs = s.firstTokenMs.map(Int.init)
        usage = (s.inputTokens, s.outputTokens, s.cacheReadTokens, s.cacheWriteTokens)
        systemPrompt = s.systemPrompt
        promptSections = s.promptSections
        promptHash = s.promptHash
    }

    var json: [String: Any] {
        [
            "prompt_id": promptID as Any? ?? NSNull(),
            "app_id": appID as Any? ?? NSNull(),
            "provider": provider, "model": model, "effort": effort,
            "from_library": fromLibrary, "fresh": fresh, "outcome": outcome,
            "started_at": Int(started.timeIntervalSince1970),
            "duration_ms": durationMs, "wait_ms": waitMs, "lookup_ms": lookupMs,
            "first_token_ms": firstTokenMs as Any? ?? NSNull(),
            "steps": steps, "tool_calls": toolCalls, "renders": renders, "html_bytes": htmlBytes,
            "usage": ["input": usage.input, "output": usage.output,
                      "cache_read": usage.cacheRead, "cache_write": usage.cacheWrite],
            "system_prompt": systemPrompt as Any? ?? NSNull(),
            "prompt_sections": promptSections,
            "prompt_hash": promptHash as Any? ?? NSNull(),
        ]
    }
}

/// What the engine reports while it works.
private enum TurnEvent: Sendable {
    case activity(String)
    case delta(String)
    case render(title: String, html: String)
    case done(String)
}

/// Receives the engine's callbacks (on a background thread) and queues them
/// for the session, in order.
private final class TurnBridge: TurnListener, @unchecked Sendable {
    private let sink: AsyncStream<TurnEvent>.Continuation
    private weak var session: StageSession?

    init(_ sink: AsyncStream<TurnEvent>.Continuation, session: StageSession) {
        self.sink = sink
        self.session = session
    }

    func onActivity(label: String) { sink.yield(.activity(label)) }
    func onDelta(text: String) { sink.yield(.delta(text)) }
    func onRender(title: String, html: String) { sink.yield(.render(title: title, html: html)) }
    func onDone(text: String, rendered: Bool) { sink.yield(.done(text)) }

    /// The engine waits here (on its own thread) while the tool runs on the main
    /// actor, approval prompt included.
    func executeTool(name: String, input: String) -> ToolOutcome {
        let done = DispatchSemaphore(value: 0)
        var outcome = ToolOutcome(content: "The app closed before “\(name)” could run.", isError: true)
        Task { @MainActor [weak session] in
            if let session { outcome = await session.runTool(name, input) }
            done.signal()
        }
        done.wait()
        return outcome
    }

    /// The `/model-tools` review: the engine waits here while the person picks the tools.
    func reviewTools(selected: [String], unselected: [String], said: [String: ClarifierSaid]) -> [String]? {
        let done = DispatchSemaphore(value: 0)
        var on: [String]?
        Task { @MainActor [weak session] in
            if let session { on = await session.reviewTools(selected: selected, unselected: unselected, said: said) }
            done.signal()
        }
        done.wait()
        return on
    }

    /// The `/prompt-select-system` review: the engine waits here while the person picks the parts.
    func reviewParts(parts: [PromptPartChoice]) -> [UInt32]? {
        let done = DispatchSemaphore(value: 0)
        var on: [UInt32]?
        Task { @MainActor [weak session] in
            if let session { on = await session.reviewParts(parts) }
            done.signal()
        }
        done.wait()
        return on
    }
}

private final class LookupBridge: LookupListener, @unchecked Sendable {
    private let check: () -> Void
    init(_ check: @escaping () -> Void) { self.check = check }
    func onCheck() { check() }
}

/// A window that takes relayed messages (its web view's coordinator).
@MainActor
protocol PeerEndpoint: AnyObject {
    func post(_ message: [String: Any])
}

struct WeakPeer {
    weak var peer: PeerEndpoint?
    init(_ peer: PeerEndpoint) { self.peer = peer }
}
