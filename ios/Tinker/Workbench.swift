import SwiftUI
import Observation

/// What is open, independent of the layout: the iPad workspace and the phone
/// tabs both read it, so a running app survives a change of size class (Split
/// View, Slide Over, rotating a small iPad).
@MainActor
@Observable
final class Workbench {
    /// A stage: a new conversation, or a saved app.
    enum Destination: Hashable {
        /// Each New App gets its own number, so it starts empty.
        case new(Int)
        case app(Int)
    }

    /// What the middle column (iPad) shows.
    enum Filter: Hashable {
        case all
        /// Used in the last seven days.
        case recent
        case category(String)
        /// Apps other people on the server share.
        case discover
        /// Deleted apps and versions, to restore or delete for good.
        case deleted
    }

    enum PhoneTab: Hashable { case library, discover, groups, new }

    /// The stage in the iPad workspace's detail column. The one it replaces is
    /// parked in the rail while it has something on it.
    var selection: Destination? {
        didSet { if oldValue != selection { park(oldValue) } }
    }
    /// Stages parked beside the one in front, most recent first (the multitasking rail).
    private(set) var parked: [Destination] = []
    var filter: Filter = .all
    /// The iPad columns; the library button hides or shows the list beside the stage.
    var columns: NavigationSplitViewVisibility = .automatic
    /// The app on the iPad stage has the whole screen: no columns, bar or message box.
    private(set) var fullScreen = false
    @ObservationIgnored private var columnsBeforeFullScreen: NavigationSplitViewVisibility = .automatic
    var phoneTab: PhoneTab = .library
    /// The iPad workspace is showing (not the phone layout, which an iPad uses in a narrow window).
    var wide = false
    /// The saved app open full screen on the phone.
    var phoneApp: AppSummary?
    /// Bumped when apps change under the open stages, so they show them afresh.
    var reloads = 0

    // What the library's menus asked for (shown by `LibraryChrome`).
    var renaming: AppSummary?
    var duplicating: AppSummary?
    /// A name for the Rename alert to start with, in place of the app's own (`/rename` with the model's suggestion).
    var renameHint: String?
    var versionsOf: AppSummary?
    /// The app whose code View source shows.
    var sourceOf: AppSummary?
    var publishing: AppSummary?
    /// The Share menu's screens: make public, publish, send, the lists.
    var sharing: SharingSheet?
    /// Groups (Groups.swift): the group open in the Groups tab or card, the form or list over it,
    /// and a count bumped when groups change, for the screens showing them to load again.
    var openGroup: String?
    var groupSheet: GroupSheet?
    var groupsChanged = 0
    var exported: URL?
    var importing = false
    /// The saved layouts sheet.
    var showLayouts = false
    var showChat = false
    /// Help > Send feedback… from the menu bar.
    var showFeedback = false
    /// The chat of Ask a question, kept while the app runs.
    let chat = ChatModel()
    /// The stored files sheet.
    var showFiles = false
    /// Settings, from the account menu. Kept here, not in the menu: the menu's
    /// column can go away (iPad portrait) while Settings is open.
    var showSettings = false
    /// The stage whose screen is being saved as a layout (its name is asked).
    var savingLayout: StageSession?
    /// A public app chosen in Discover (the iPad shows it in the detail column).
    var publicApp: PublicApp?
    /// The screen of Settings to open on (a slash command's).
    var settingsPage: SettingsPage?
    /// A slash command's sheet (/help, /status, …).
    var commandSheet: CommandSheet?
    /// Adding a library file (`/import-local-db`).
    var importingLibrary = false
    /// `/import-all`: asking, then picking the file that replaces the library on the device.
    var confirmingReplace = false
    var replacingLibrary = false
    /// The phone's library shows Recently Deleted.
    var showDeleted = false

    /// What the iPad shows over the stage, as the desktop does: My apps, the Gallery or Groups.
    enum Overlay: Hashable { case apps, gallery, groups }
    var overlay: Overlay?
    /// The screens open in My apps (Recently Deleted).
    var overlayPath: [OverlayPage] = []
    enum OverlayPage: Hashable { case deleted }

    private(set) var newCount = 0
    @ObservationIgnored private var sessions: [Destination: StageSession] = [:]
    @ObservationIgnored private var recent: [Destination] = []
    @ObservationIgnored let model: AppModel

    /// Stages kept alive besides the one on screen (a busy one is never dropped).
    private static let kept = 6

    init(model: AppModel) {
        self.model = model
        // Start with only the message box: an empty stage, the columns put away
        // (the sidebar button brings them back). The phone starts on New.
        if model.config.role.usesModel {
            selection = .new(0)
            columns = .detailOnly
            phoneTab = .new
        }
    }

    /// The current New App stage.
    var newDestination: Destination { .new(newCount) }

    /// The stage for a destination, made the first time it is asked for.
    func session(for d: Destination) -> StageSession {
        if let s = sessions[d] {
            touch(d)
            return s
        }
        let s = StageSession(model: model)
        sessions[d] = s
        touch(d)
        return s
    }

    /// Start a new, empty conversation and show it.
    func newApp() {
        overlay = nil
        newCount += 1
        selection = newDestination
        phoneTab = .new
        phoneApp = nil
    }

    func open(_ app: AppSummary) {
        overlay = nil
        selection = .app(app.id)
        phoneApp = app
    }

    func summary(_ id: Int) -> AppSummary? { model.apps.first { $0.id == id } }

    /// The window changed between the workspace and the phone layout: an iPhone Duo opened or
    /// folded, or an iPad window resized. What is in front in one carries over to the other.
    func layoutChanged(wide: Bool) {
        guard wide != self.wide else { return }
        self.wide = wide
        if wide {
            // The app open full screen on the phone, or the New tab, takes the stage.
            if let app = phoneApp { selection = .app(app.id) }
            else if phoneTab == .new { selection = newDestination }
        } else {
            exitFullScreen()
            overlay = nil
            switch selection {
            case .app(let id)?: phoneApp = summary(id)
            case let s? where s == newDestination: phoneApp = nil; phoneTab = .new
            default: break
            }
        }
    }

    /// Settings, on one of its screens.
    func openSettings(_ page: SettingsPage? = nil) {
        settingsPage = page
        showSettings = true
    }

    /// The library, on one of its views (`/my-apps`, `/discover`, `/purge-deleted-apps`).
    func showLibrary(_ view: Filter) {
        exitFullScreen()
        filter = view
        // iPad: over the stage.
        overlay = view == .discover ? .gallery : .apps
        overlayPath = view == .deleted ? [.deleted] : []
        // Phone: its tabs.
        phoneApp = nil
        phoneTab = view == .discover ? .discover : .library
        showDeleted = view == .deleted
    }

    /// Close the stage in front (`/close`): a new, empty one takes its place.
    func closeFront(_ session: StageSession) {
        session.stop()
        if let d = sessions.first(where: { $0.value === session })?.key { forget(d) }
        newApp()
    }

    /// Close every open stage, the parked ones too (`/clear-all`).
    func closeAll() {
        for s in sessions.values { s.stop() }
        sessions.removeAll()
        recent.removeAll()
        parked.removeAll()
        LiveWebs.shared.purge()
        exitFullScreen()
        newApp()
    }

    /// The apps the list shows for the current filter.
    func apps(matching search: String) -> [AppSummary] {
        let weekAgo = Date().addingTimeInterval(-7 * 24 * 3600)
        let q = search.trimmingCharacters(in: .whitespaces)
        return model.apps.filter { app in
            switch filter {
            case .all: break
            case .recent: if app.lastUsed < weekAgo { return false }
            case .category(let c): if app.category != c { return false }
            case .discover, .deleted: return false
            }
            return q.isEmpty || app.title.localizedCaseInsensitiveContains(q) || app.prompt.localizedCaseInsensitiveContains(q)
        }
    }

    var categories: [String] {
        Array(Set(model.apps.compactMap { $0.category?.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty })).sorted()
    }

    func enterFullScreen() {
        guard !fullScreen else { return }
        columnsBeforeFullScreen = columns
        columns = .detailOnly
        fullScreen = true
    }

    func exitFullScreen() {
        guard fullScreen else { return }
        fullScreen = false
        columns = columnsBeforeFullScreen
    }

    func toggleFullScreen() {
        fullScreen ? exitFullScreen() : enterFullScreen()
    }

    /// Drop a stage, so the next look at it starts afresh.
    func forget(_ d: Destination) {
        sessions[d] = nil
        recent.removeAll { $0 == d }
        parked.removeAll { $0 == d }
        LiveWebs.shared.purge()
    }

    // MARK: multitasking

    /// A stage that is open (it may have been let go to save memory).
    func existingSession(_ d: Destination) -> StageSession? { sessions[d] }

    /// The stage in front, if any.
    var front: StageSession? { selection.flatMap { sessions[$0] } }

    /// Close a parked stage: stop what it is doing and let it go.
    func close(_ d: Destination) {
        sessions[d]?.stop()
        forget(d)
    }

    /// Bring the most recently parked stage to the front (⌃Tab), or the oldest (⌃⇧Tab).
    func cycle(back: Bool = false) {
        let open = parked.filter { sessions[$0] != nil }
        guard let next = back ? open.last : open.first else { return }
        selection = next
    }

    private func park(_ d: Destination?) {
        parked.removeAll { $0 == selection || sessions[$0] == nil }
        guard let d, let s = sessions[d], !s.isIdle else { return }
        parked.removeAll { $0 == d }
        parked.insert(d, at: 0)
        if parked.count > Self.kept { parked.removeLast(parked.count - Self.kept) }
        Task { await s.takeSnapshot() }
    }

    /// Share an app as an `.html` file.
    func export(_ app: AppSummary) {
        Task {
            do { exported = try await model.exportFile(app) }
            catch { model.show(String(localized: "Could not export it: \(describe(error))")) }
        }
    }

    /// Add an `.html` app file to the library and open it (or a layout file to the layouts).
    func importFile(_ url: URL) {
        if url.pathExtension.lowercased() == layoutFileExtension() { return importLayout(url) }
        Task {
            do {
                let app = try await model.importFile(url)
                filter = .all
                open(app)
                model.show(String(localized: "\(app.title) is in your library now."))
            } catch {
                model.show(String(localized: "Could not open the file: \(describe(error))"))
            }
        }
    }

    /// Open a public app: a copy of someone else's, or your own original.
    func open(_ p: PublicApp) {
        Task {
            do {
                let app = try await model.copyPublic(p)
                filter = .all
                publicApp = nil
                phoneTab = .library
                open(app)
                if !p.mine { model.show(String(localized: "Copied from \(p.ownerName). It is in your library now.")) }
            } catch {
                model.show(String(localized: "Could not open it: \(describe(error))"))
            }
        }
    }

    private func touch(_ d: Destination) {
        recent.removeAll { $0 == d }
        recent.append(d)
        while recent.count > Self.kept + 1, let old = recent.first(where: { sessions[$0]?.busy != true }) {
            recent.removeAll { $0 == old }
            sessions[old] = nil
        }
    }
}

// MARK: keyboard commands

private struct WorkbenchKey: FocusedValueKey { typealias Value = Workbench }
private struct StageSessionKey: FocusedValueKey { typealias Value = StageSession }

extension FocusedValues {
    var workbench: Workbench? {
        get { self[WorkbenchKey.self] }
        set { self[WorkbenchKey.self] = newValue }
    }
    var stageSession: StageSession? {
        get { self[StageSessionKey.self] }
        set { self[StageSessionKey.self] = newValue }
    }
}
