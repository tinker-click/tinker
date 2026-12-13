import Foundation
import Observation
import UIKit

@MainActor
@Observable
final class AppModel {
    enum Phase { case signedOut, loading, ready }

    var phase: Phase = .loading
    var serverURL: String
    var user: AuthUser?
    /// The person's picture (`GET /v1/account/avatar`), in memory only; nil: their initials are shown (Avatar.swift).
    var avatar: UIImage?
    var apps: [AppSummary] = []
    var listError: String?
    /// The server cannot be reached: the library shown is the one kept on this device.
    var offline = false
    var isRefreshing = false
    /// What waits in the inbox (apps, invitations to groups, requests to join yours), for the count
    /// on the message box (InboxWatch.swift); 0 without a signed-in server library.
    var inboxWaiting = 0
    /// The model this device asks, and the person's settings for it.
    let config = ModelConfig()
    /// The look: the desktop's themes.
    let themes = ThemeStore()
    /// Folders the person shared with the assistant and apps.
    let folders = SharedFolders()
    /// Design systems, and the one new apps use.
    let designs = DesignSystems()
    /// MCP servers the person added (the connectors).
    let mcp = McpHub()
    /// The desktop's connectors: databases, email, plugins (DataConnectors.swift).
    let data = ConnectorStore()
    /// The plan and credit, and buying credit in the App Store (Store.swift).
    let credit = CreditStore()
    /// Said on the sign-in screen after the account itself went (/my-account > Delete my account).
    var signedOutNote: String?
    /// The key the connectors' secrets are sealed with (Security.swift).
    let vault = VaultStore()
    /// What the model sees of databases with privacy on, and the privacy log.
    let privacy: Privacy = {
        var url = URL.applicationSupportDirectory.appending(path: "privacy.sqlite")
        try? FileManager.default.createDirectory(at: URL.applicationSupportDirectory, withIntermediateDirectories: true)
        var noBackup = URLResourceValues()
        noBackup.isExcludedFromBackup = true
        try? url.setResourceValues(noBackup)
        return Privacy(path: url.path(percentEncoded: false))
    }()
    /// The apps' pictures, by app id.
    var thumbs: [Int: UIImage] = [:]
    /// The server takes ratings of public apps.
    var ratingsOn = false
    /// The server sends email for people (Share > Send by email…); without it the email app opens.
    var mailOn = false
    /// The super node and its arbiter, when the server keeps shared data on GUN (DataHost.swift).
    var gunRelay: String?
    var gunArbiter: String?
    /// The most bytes a file a person adds may have, as the server says (`maxUpload` in Bridge.swift).
    var serverMaxUpload: UInt64?
    /// "Processing image…" while pictures a person adds are made fit to store (a large photo takes a
    /// while to make smaller), shown with a spinner on the stage and in Stored Files; nil otherwise.
    var processingPictures: String?
    /// The server announces a newer version than this one (Update.swift); asked once a launch.
    var update: UpdateNudge?
    @ObservationIgnored private var askedUpdate = false
    /// A short message at the bottom of the screen, perhaps with Undo.
    var toast: Toast?
    /// Web hosts allowed for good (kept on the server); loaded when first needed.
    var allowedHosts: Set<String>?
    /// The file Quick Look is showing (it does not keep its data source).
    @ObservationIgnored var quickLook: QuickLookSource?
    /// The prompt clarifier the server gives (Coach.swift); in memory only, gone at sign-out.
    @ObservationIgnored private var serverClarifier: Clarifier?
    /// The one set up on this device with /classification-login (the desktop's `own_clarifier`).
    @ObservationIgnored private var ownClarifier: Clarifier?
    /// The prompt clarifier in use: an administrator's own wins over the server's
    /// (the desktop's `AppState::clarifier_in_use`).
    var clarifier: Clarifier? { (config.role.changesModel ? ownClarifier : nil) ?? serverClarifier }

    private(set) var client: APIClient?
    private let defaults = UserDefaults.standard

    init() {
        debugInstall()
        // App pages show the real values where the model wrote privacy placeholders (WidgetWebView).
        Runtime.reveal = { [privacy] in privacy.revealScript(html: $0) }
        serverURL = defaults.string(forKey: "serverURL") ?? ""
        if let data = defaults.data(forKey: "user"), let u = try? JSONDecoder().decode(AuthUser.self, from: data) {
            user = u
        }
        if Self.choseDevice, let local = try? APIClient.onDevice() {
            client = local
            user = .onDevice
        } else if let token = Keychain.get("token"), !token.isEmpty,
           let base = try? APIClient.normalize(serverURL) {
            client = APIClient(base: base, token: token)
        } else {
            phase = .signedOut
        }
        // From launch, so a purchase that ends while the app is closed or signed out is not missed.
        credit.listen(self)
    }

    @ObservationIgnored private var started = false

    /// Called at launch (by every window; only the first call counts): show the
    /// library if the saved session still works.
    func start() async {
        guard client != nil, !started else { return }
        started = true
        config.role = user?.accountRole ?? .administrator
        await refresh()
        if phase == .loading { phase = .ready }
        await loadAccount()
        if let client { await themes.sync(with: client) }
        try? await call { try await designs.load($0) }
    }

    /// Ask the server again for the model it gives this person. Only an answer changes what is kept:
    /// a request that fails (no network, the server restarting) leaves the login as it was and marks
    /// it not known, so the next chance asks again (`resolveModel`, coming back to the app, Settings).
    /// Before this, one failure at launch left the app asking for an API key until it was reopened.
    func refreshModelLogin() async {
        guard let client, !onDevice, phase == .ready || phase == .loading else { return }
        guard config.role.usesModel else {
            config.serverLogin = nil
            config.awaitsConfirmation = false
            config.modelLoginKnown = true
            return
        }
        guard let given = try? await client.modelLogin() else {
            config.modelLoginKnown = false
            return
        }
        config.serverLogin = given.login
        config.awaitsConfirmation = given.unconfirmed
        config.modelLoginKnown = true
    }

    /// The model a request goes to (`ModelConfig.resolve`); when there is none and the server's model login
    /// was never had, asks the server once more first.
    func resolveModel() async -> Result<ModelSettings, ModelProblem> {
        let first = config.resolve()
        guard case .failure = first, !onDevice, !config.modelLoginKnown else { return first }
        await refreshModelLogin()
        return config.resolve()
    }

    /// The person's role and the model the server gives them, which can change
    /// on the server between launches.
    func loadAccount() async {
        guard let client else { return }
        if let me = try? await client.me() {
            user = me
            if !onDevice { defaults.set(try? JSONEncoder().encode(me), forKey: "user") }
        }
        config.role = user?.accountRole ?? .administrator
        await loadAvatar()
        await refreshModelLogin()
        let jev = config.role.usesModel ? (try? await client.clarifierLogin()) ?? nil : nil
        serverClarifier = jev.map { Clarifier(endpoint: $0.endpoint, apiKey: $0.apiKey, model: $0.model) }
        loadOwnClarifier()
        let health = try? await client.health()
        ratingsOn = health?.ratings ?? false
        mailOn = health?.mail ?? false
        gunRelay = health?.gunRelay
        gunArbiter = health?.gunArbiter
        serverMaxUpload = health?.maxUpload
        if !askedUpdate, let health {
            askedUpdate = true
            if let n = health.release?.nudge(UpdateNudge.appVersion), n.required || !n.snoozed { update = n }
        }
        await vault.load(self)
        await data.load(self)
        // Purchases not finished yet (no network, a crash, Ask to Buy) go to the server again now.
        if !onDevice {
            Task {
                await credit.refresh(self)
                await credit.sendUnfinished(self)
            }
        }
    }

    func signedIn(_ session: SessionInfo, server: URL) async {
        // Another server: a provider of one's own picked for the last one is forgotten (its key is
        // kept), so this one's default model is used, as on the desktop.
        if !serverURL.isEmpty, serverURL != server.absoluteString { config.useOwnProvider(false) }
        serverURL = server.absoluteString
        defaults.set(serverURL, forKey: "serverURL")
        defaults.set(try? JSONEncoder().encode(session.user), forKey: "user")
        Keychain.set(session.token, for: "token")
        await opened(APIClient(base: server, token: session.token), user: session.user)
    }

    /// Show the library `client` reaches.
    func opened(_ client: APIClient, user: AuthUser) async {
        self.user = user
        self.client = client
        signedOutNote = nil
        started = true
        apps = []
        thumbs = [:]
        avatar = nil
        phase = .ready
        await refresh()
        await loadAccount()
        await themes.sync(with: client)
    }

    func signOut() async {
        if onDevice {
            // Nothing to sign out of: back to the choice, the library kept.
            leaveDevice()
        } else {
            await client?.signOut()
            Keychain.set(nil, for: "token")
            defaults.removeObject(forKey: "user")
        }
        client = nil
        user = nil
        avatar = nil
        DataHost.shared.stop() // the account's shared data and key go with it
        config.serverLogin = nil
        config.awaitsConfirmation = false
        config.modelLoginKnown = false
        serverClarifier = nil
        vault.forget(self)
        data.clear()
        credit.forget()
        apps = []
        thumbs = [:]
        OfflineLibrary.clear()
        offline = false
        allowedHosts = nil
        listError = nil
        phase = .signedOut
    }

    func refresh() async {
        guard let client else { return }
        isRefreshing = true
        defer { isRefreshing = false }
        do {
            if onDevice {
                apps = try await client.listApps().sorted { $0.lastUsedAt > $1.lastUsedAt }
            } else {
                apps = try await syncedApps(client)
            }
            listError = nil
            offline = false
            if phase == .loading { phase = .ready }
            await loadThumbs()
        } catch APIError.signedOut {
            await signOut()
        } catch APIError.network(let reason) {
            // Unreachable: show the library kept on this device, if there is one.
            if let kept = OfflineLibrary.list(), !kept.isEmpty {
                if apps.isEmpty { apps = kept }
                if thumbs.isEmpty { thumbs = OfflineLibrary.thumbs().compactMapValues(Thumbnail.image(fromDataURL:)) }
                offline = true
                listError = nil
            } else {
                listError = reason
            }
            if phase == .loading { phase = .ready }
        } catch {
            listError = error.localizedDescription
            if phase == .loading { phase = .ready }
        }
    }

    /// The list of apps, kept whole on this device for offline use and brought up to date by
    /// asking only for the ones that changed, so that opening an app costs one row. It is saved
    /// only once all of it came: a failure part-way leaves what was kept, to try again next time.
    private func syncedApps(_ client: APIClient) async throws -> [AppSummary] {
        var revs: [Int: String] = [:]
        do {
            revs = try await client.appRevs()
        } catch APIError.network(let reason) {
            throw APIError.network(reason)
        } catch APIError.signedOut {
            throw APIError.signedOut
        } catch {
            // An older server has none: the whole list, below.
        }
        let kept = OfflineLibrary.list() ?? []
        let keptRevs = OfflineLibrary.appRevs()
        let have = Dictionary(kept.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let wanted = revs.keys.filter { have[$0] == nil || keptRevs[$0] != revs[$0] }
        if !revs.isEmpty, wanted.isEmpty, kept.count == revs.count {
            return kept.sorted { $0.lastUsedAt > $1.lastUsedAt }
        }
        let list: [AppSummary]
        // Nothing to go by, or so much changed that asking for it all is no worse.
        if revs.isEmpty || kept.isEmpty || wanted.count > 200 {
            list = try await client.listApps()
        } else {
            var changed: [Int: AppSummary] = [:]
            for start in stride(from: 0, to: wanted.count, by: 100) {
                let chunk = Array(wanted[start..<min(start + 100, wanted.count)])
                for app in try await client.apps(ids: chunk) { changed[app.id] = app }
            }
            // One asked for and not answered was deleted just now.
            let asked = Set(wanted)
            list = revs.keys.compactMap { id in asked.contains(id) ? changed[id] : have[id] }
        }
        let sorted = list.sorted { $0.lastUsedAt > $1.lastUsedAt }
        OfflineLibrary.saveList(sorted, server: serverURL)
        let listed = Set(sorted.map(\.id))
        OfflineLibrary.saveAppRevs(revs.filter { listed.contains($0.key) })
        return sorted
    }

    /// The HTML of one app. Throws `signedOut` handling to the caller as text.
    func load(_ app: AppSummary) async throws -> CachedApp {
        try await load(id: app.id)
    }

    func load(id: Int) async throws -> CachedApp {
        do {
            let found = try await call { client in
                guard let found = try await client.app(id: id) else {
                    throw APIError.server("This app no longer exists.")
                }
                Task { await client.touch(id: id) }
                return found
            }
            if !onDevice { OfflineLibrary.saveApp(found) }
            return found
        } catch APIError.network(let reason) {
            // Offline: the copy kept when it was last opened.
            if let kept = OfflineLibrary.app(id) {
                offline = true
                return kept
            }
            throw APIError.network(reason)
        }
    }

    /// Runs a server call; a lapsed session signs out.
    func call<T>(_ work: (APIClient) async throws -> T) async throws -> T {
        guard let client else { throw APIError.signedOut }
        do {
            return try await work(client)
        } catch APIError.signedOut {
            await signOut()
            throw APIError.signedOut
        }
    }
}

// MARK: the classification model set up here (/classification-login)

extension AppModel {
    /// Keep (or, with nil, forget) the classification model of this device. Answers whether it was kept.
    @discardableResult
    func setOwnClarifier(_ login: OwnClarifierLogin?, key: String?) -> Bool {
        let kept = config.setOwnClarifier(login, key: key)
        if kept { loadOwnClarifier() }
        return kept
    }

    func loadOwnClarifier() {
        guard let own = config.ownClarifierLogin, let key = config.clarifierKey() else { return ownClarifier = nil }
        ownClarifier = Clarifier(endpoint: own.endpoint, apiKey: key, model: own.model)
    }
}
