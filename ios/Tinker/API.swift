import Foundation

// The HTTP API of `tenkts-server` (see docs/SERVER.md and store/src/api.rs):
// health, sign-in, the account, and the app library.

/// What a person with an account may do (`Role` in store/src/api.rs).
enum Role: String, Codable {
    case administrator
    case powerUser = "power-user"
    /// A user whose account is a week old; for now the same rights as a user.
    case verifiedUser = "verified-user"
    case user
    case guest

    /// A role this build does not know gets the least: a guest.
    init(from decoder: Decoder) throws {
        self = Role(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .guest
    }

    /// May ask the model for anything, and change apps.
    var usesModel: Bool { self != .guest }
    /// May add apps other than copies from the gallery, share them, and make themes and design systems.
    var createsApps: Bool { self != .guest }
    /// May use the desktop's Tools menu (files, folders, connectors, SoundFonts, security, statistics,
    /// the whole library, recently deleted apps; but themes and design systems) and the debug log.
    var usesTools: Bool { self == .administrator || self == .powerUser }
    /// May use the rest of the desktop's Model menu: the system prompts, the model's tools, prompt tests,
    /// the classification login, and a model the server's login leaves open.
    var changesModel: Bool { self == .administrator }
    /// May use a model provider of their own, with their own key, instead of the server's
    /// (`Role::picks_provider`): everyone but a guest.
    var picksProvider: Bool { usesModel }
}

struct AuthUser: Codable, Equatable {
    let id: String
    let email: String
    let name: String
    /// Older servers do not say; everyone on them is an administrator.
    var role: Role?

    var accountRole: Role { role ?? .administrator }
}

/// The model the server gives the person who signed in (`GET /v1/model-login`).
/// Kept in memory only: it carries an API key.
struct ModelLogin: Decodable, Equatable {
    let name: String
    let provider: String
    var apiKey: String = ""
    var baseUrl: String = ""
    var model: String = ""
    /// The model's context window in tokens; 0: the usual one for the model.
    var contextWindow: Int = 0

    enum CodingKeys: String, CodingKey { case name, provider, apiKey, baseUrl, model, contextWindow }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decode(String.self, forKey: .name)
        provider = try c.decode(String.self, forKey: .provider)
        apiKey = try c.decodeIfPresent(String.self, forKey: .apiKey) ?? ""
        baseUrl = try c.decodeIfPresent(String.self, forKey: .baseUrl) ?? ""
        model = try c.decodeIfPresent(String.self, forKey: .model) ?? ""
        contextWindow = try c.decodeIfPresent(Int.self, forKey: .contextWindow) ?? 0
    }
}

/// The prompt clarifier the server gives the person who signed in (`GET
/// /v1/clarifier-login`): TypeSafe's Jev, asked before the prompt coach.
/// Kept in memory only: it carries an API key.
struct ClarifierLogin: Decodable {
    let endpoint: String
    let apiKey: String
    let model: String
}

struct Health: Decodable {
    let name: String
    let version: String
    let protocolVersion: Int
    let auth: [String]
    /// The server takes ratings of public apps.
    let ratings: Bool
    /// The server sends email for people (`POST /v1/mail/send`).
    let mail: Bool
    /// The iOS app's newest release (`releases.ios`), to nudge older copies to
    /// update (Update.swift). Servers that do not set one do not say. `release`
    /// alone is the desktop app's, whose version numbers are not this app's, so
    /// an older server that only has that nudges no one here.
    let release: Release?
    /// The super node for shared data on GUN (`wss://…/gun`), when the server has one (DataHost.swift).
    let gunRelay: String?
    /// The pub of the super node's arbiter, whose claim decisions are trusted.
    let gunArbiter: String?
    /// The most bytes a file a person adds may have (`max_upload`); a server that does not say
    /// has the engine's default (`uploadLimit(onDevice: false)`).
    let maxUpload: UInt64?

    enum CodingKeys: String, CodingKey {
        case name, version, auth, ratings, mail, releases, gunRelay, gunArbiter, maxUpload
        case protocolVersion = "protocol"
    }

    private struct Releases: Decodable {
        let ios: Release?
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decode(String.self, forKey: .name)
        version = try c.decode(String.self, forKey: .version)
        protocolVersion = try c.decode(Int.self, forKey: .protocolVersion)
        auth = try c.decodeIfPresent([String].self, forKey: .auth) ?? []
        ratings = try c.decodeIfPresent(Bool.self, forKey: .ratings) ?? false
        mail = try c.decodeIfPresent(Bool.self, forKey: .mail) ?? false
        // A release the app cannot read is no reason to doubt the server.
        release = (try? c.decodeIfPresent(Releases.self, forKey: .releases))?.ios
        gunRelay = (try? c.decodeIfPresent(String.self, forKey: .gunRelay)).flatMap { $0 }.flatMap { $0.isEmpty ? nil : $0 }
        gunArbiter = (try? c.decodeIfPresent(String.self, forKey: .gunArbiter)).flatMap { $0 }.flatMap { $0.isEmpty ? nil : $0 }
        // A limit the app cannot read is no reason to doubt the server either.
        maxUpload = (try? c.decodeIfPresent(UInt64.self, forKey: .maxUpload)).flatMap { $0 }.flatMap { $0 > 0 ? $0 : nil }
    }
}

struct SessionInfo: Decodable {
    let token: String
    let user: AuthUser
}

struct SignInStart: Decodable {
    let loginId: String
    let pollKey: String
    let url: String
    let code: String?
}

enum SignInPoll {
    case pending
    case ok(SessionInfo)
    case failed(String)
}

struct AppSummary: Codable, Identifiable, Hashable {
    let id: Int
    let title: String
    let prompt: String
    let useCount: Int
    let createdAt: Int
    let lastUsedAt: Int
    let language: String?
    /// The owner's grouping (`set_app_category`); nil when it has none.
    var category: String?
    /// Shared with the other people on the server.
    var `public`: Bool?
    /// Copied from someone else's public app.
    var downloaded: Bool?
    /// Locked by its owner (App > Lock, the library's `completed`): it stays as it is until Edit.
    var completed: Bool?

    var isPublic: Bool { `public` ?? false }
    var isLocked: Bool { completed ?? false }

    var lastUsed: Date { Date(timeIntervalSince1970: TimeInterval(lastUsedAt)) }
}

/// A saved app the server ranked for a request (`Ranked`: the summary plus a score).
struct RankedApp: Decodable, Identifiable, Hashable {
    let app: AppSummary
    let score: Float

    var id: Int { app.id }

    enum CodingKeys: String, CodingKey { case score }

    init(app: AppSummary, score: Float) {
        self.app = app
        self.score = score
    }

    init(from decoder: Decoder) throws {
        app = try AppSummary(from: decoder)
        score = try decoder.container(keyedBy: CodingKeys.self).decode(Float.self, forKey: .score)
    }
}

struct CachedApp: Decodable {
    let id: Int
    let title: String
    let html: String
    /// The extra windows saved with it, as the server sends them (`Screen.fromSaved`).
    var windows: String?

    init(id: Int, title: String, html: String, windows: String? = nil) {
        self.id = id
        self.title = title
        self.html = html
        self.windows = windows
    }

    enum CodingKeys: String, CodingKey { case id, title, html, windows }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(Int.self, forKey: .id)
        title = try c.decode(String.self, forKey: .title)
        html = try c.decode(String.self, forKey: .html)
        windows = (try? c.decodeIfPresent(JSONText.self, forKey: .windows))?.text
    }
}

/// Any JSON value, kept as its text.
struct JSONText: Decodable {
    let text: String

    init(from decoder: Decoder) throws {
        text = String(decoding: try JSONSerialization.data(withJSONObject: try Self.value(decoder), options: [.fragmentsAllowed]), as: UTF8.self)
    }

    private static func value(_ decoder: Decoder) throws -> Any {
        if var list = try? decoder.unkeyedContainer() {
            var out: [Any] = []
            while !list.isAtEnd { out.append(try value(list.superDecoder())) }
            return out
        }
        if let object = try? decoder.container(keyedBy: AnyKey.self) {
            var out: [String: Any] = [:]
            for key in object.allKeys { out[key.stringValue] = try value(object.superDecoder(forKey: key)) }
            return out
        }
        let one = try decoder.singleValueContainer()
        if one.decodeNil() { return NSNull() }
        if let b = try? one.decode(Bool.self) { return b }
        if let i = try? one.decode(Int.self) { return i }
        if let d = try? one.decode(Double.self) { return d }
        return try one.decode(String.self)
    }

    private struct AnyKey: CodingKey {
        var stringValue: String
        var intValue: Int? { nil }
        init(stringValue: String) { self.stringValue = stringValue }
        init?(intValue: Int) { nil }
    }
}

enum APIError: LocalizedError {
    case badURL
    case notTinker(String)
    case protocolMismatch(server: Int)
    case signedOut
    case server(String)
    case network(String)

    static let supportedProtocol = 2

    var errorDescription: String? {
        switch self {
        case .badURL: String(localized: "The address must start with https:// (or http:// for a test server).")
        case .notTinker(let u): String(localized: "\(u) is not a Tinker server.")
        case .protocolMismatch(let s): String(localized: "The server speaks protocol \(s) but this app speaks \(Self.supportedProtocol). Update whichever is older.")
        case .signedOut: String(localized: "You are signed out. Please sign in again.")
        case .server(let m): m
        case .network(let m): String(localized: "Could not reach the server: \(m)")
        }
    }
}

struct APIClient {
    let base: URL
    var token: String = ""
    /// The library on this device, which answers in place of a server (Local.swift).
    var local: LocalLibrary?

    /// As the error reports and feedback say it: the server notes both per session (`tinker-cli users list`).
    private static let clientOS: String = {
        let v = ProcessInfo.processInfo.operatingSystemVersion
        return "iOS \(v.majorVersion).\(v.minorVersion)" + (v.patchVersion > 0 ? ".\(v.patchVersion)" : "")
    }()

    /// Say which app and system this is, on every request to the server.
    static func identify(_ req: inout URLRequest) {
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
        req.setValue(version, forHTTPHeaderField: "X-Tinker-Version")
        req.setValue(clientOS, forHTTPHeaderField: "X-Tinker-OS")
    }

    private static let session: URLSession = {
        let c = URLSessionConfiguration.default
        c.timeoutIntervalForRequest = 30
        return URLSession(configuration: c)
    }()

    static func normalize(_ text: String) throws -> URL {
        var s = text.trimmingCharacters(in: .whitespacesAndNewlines)
        while s.hasSuffix("/") { s.removeLast() }
        if !s.contains("://") { s = "https://" + s }
        guard s.hasPrefix("https://") || s.hasPrefix("http://"),
              let url = URL(string: s), url.host != nil else { throw APIError.badURL }
        return url
    }

    // MARK: plumbing

    func request(_ path: String, method: String = "GET", body: Data? = nil, auth: Bool = false) async throws -> Data {
        try await response(path, method: method, body: body, auth: auth).0
    }

    /// `allowMissing`: a 404 is an answer (an empty body with status 404), not an error.
    /// `contentType`: what `body` is (JSON unless said otherwise, e.g. the bytes of a picture).
    func response(_ path: String, method: String = "GET", body: Data? = nil, auth: Bool = false, allowMissing: Bool = false,
                  contentType: String = "application/json") async throws -> (Data, Int) {
        let (data, status, _) = try await fullResponse(path, method: method, body: body, auth: auth, allowMissing: allowMissing,
                                                       contentType: contentType)
        return (data, status)
    }

    /// `response`, with the answer's headers too (none for the library on the device).
    func fullResponse(_ path: String, method: String = "GET", body: Data? = nil, auth: Bool = false, allowMissing: Bool = false,
                      contentType: String = "application/json") async throws -> (Data, Int, [AnyHashable: Any]) {
        if let local {
            let (data, status) = try localResponse(local, path, method: method, body: body, allowMissing: allowMissing)
            return (data, status, [:])
        }
        // A query string in `path` stays a query (appendingPathComponent would escape the "?").
        var url = base.appendingPathComponent(path)
        if let q = path.firstIndex(of: "?"),
           var parts = URLComponents(url: base.appendingPathComponent(String(path[..<q])), resolvingAgainstBaseURL: false) {
            parts.percentEncodedQuery = String(path[path.index(after: q)...])
            url = parts.url ?? url
        }
        var req = URLRequest(url: url)
        req.httpMethod = method
        if let body {
            req.httpBody = body
            req.setValue(contentType, forHTTPHeaderField: "Content-Type")
        }
        Self.identify(&req)
        if auth { req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        let data: Data, resp: URLResponse
        do { (data, resp) = try await Self.session.data(for: req) }
        catch { throw APIError.network(error.localizedDescription) }
        guard let http = resp as? HTTPURLResponse else { throw APIError.network(String(localized: "no response")) }
        switch http.statusCode {
        case 200..<300: return (data, http.statusCode, http.allHeaderFields)
        case 404 where allowMissing: return (Data(), 404, http.allHeaderFields)
        case 401 where auth, 403 where auth: throw APIError.signedOut
        // Password checks are limited per address of the sender (the server says "try again in a minute").
        case 429: throw APIError.server(String(localized: "Too many attempts. Wait a minute, then try again."))
        default:
            let text = String(data: data, encoding: .utf8) ?? ""
            throw APIError.server(text.isEmpty ? String(localized: "The server answered \(http.statusCode).") : String(text.prefix(300)))
        }
    }

    func decode<T: Decodable>(_ type: T.Type, from data: Data) throws -> T {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        do { return try d.decode(type, from: data) }
        catch { throw APIError.server(String(localized: "Unexpected answer from the server.")) }
    }

    func json(_ object: Any) throws -> Data {
        try JSONSerialization.data(withJSONObject: object)
    }

    // MARK: open endpoints

    func health() async throws -> Health {
        let data = try await request("v1/health")
        guard let h = try? decode(Health.self, from: data), h.name == "tenkts-server" else {
            throw APIError.notTinker(base.absoluteString)
        }
        guard h.protocolVersion == APIError.supportedProtocol else {
            throw APIError.protocolMismatch(server: h.protocolVersion)
        }
        return h
    }

    func signIn(email: String, password: String) async throws -> SessionInfo {
        let body = try json(["email": email, "password": password])
        return try decode(SessionInfo.self, from: try await request("v1/auth/password", method: "POST", body: body))
    }

    /// Create an account with an email and password (`POST /v1/auth/register`), signed in.
    /// `invite`: the code typed on the card (empty for none); it makes the account a power user with model credit.
    func register(email: String, password: String, name: String, invite: String = "") async throws -> SessionInfo {
        var fields = ["email": email, "password": password, "name": name]
        let code = invite.trimmingCharacters(in: .whitespacesAndNewlines)
        if !code.isEmpty { fields["invite"] = code }
        let body = try json(fields)
        return try decode(SessionInfo.self, from: try await request("v1/auth/register", method: "POST", body: body))
    }

    /// `invite`: the code typed on the create-account card (empty for none); it counts only if the
    /// sign-in makes an account.
    func startSignIn(provider: String, invite: String = "") async throws -> SignInStart {
        var fields = ["provider": provider]
        let code = invite.trimmingCharacters(in: .whitespacesAndNewlines)
        if !code.isEmpty { fields["invite"] = code }
        let body = try json(fields)
        return try decode(SignInStart.self, from: try await request("v1/auth/start", method: "POST", body: body))
    }

    func poll(_ start: SignInStart) async throws -> SignInPoll {
        let body = try json(["login_id": start.loginId, "poll_key": start.pollKey])
        let data = try await request("v1/auth/poll", method: "POST", body: body)
        guard let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let status = obj["status"] as? String else { throw APIError.server(String(localized: "Unexpected answer from the server.")) }
        switch status {
        case "pending": return .pending
        case "ok": return .ok(try decode(SessionInfo.self, from: data))
        default: return .failed(obj["message"] as? String ?? "Sign-in failed.")
        }
    }

    // MARK: signed-in endpoints

    func signOut() async {
        _ = try? await request("v1/auth/logout", method: "POST", auth: true)
    }

    /// Who is signed in, with their role.
    func me() async throws -> AuthUser {
        try decode(AuthUser.self, from: try await request("v1/auth/me", auth: true))
    }

    /// The model the server gives this person, if any, and whether it holds one back until they confirm
    /// their email address (the server's `x-tinker-unconfirmed`, the desktop's `awaits_confirmation`).
    func modelLogin() async throws -> (login: ModelLogin?, unconfirmed: Bool) {
        let (data, status, headers) = try await fullResponse("v1/model-login", auth: true)
        if status == 204 || data.isEmpty {
            let flag = headers.first { ($0.key as? String)?.lowercased() == "x-tinker-unconfirmed" }?.value as? String
            return (nil, flag == "1")
        }
        return (try decode(ModelLogin.self, from: data), false)
    }

    /// The prompt clarifier the server gives this person, if any (off, or an older server: none).
    func clarifierLogin() async throws -> ClarifierLogin? {
        let (data, status) = try await response("v1/clarifier-login", auth: true, allowMissing: true)
        if status != 200 || data.isEmpty { return nil }
        return try decode(ClarifierLogin.self, from: data)
    }

    private struct Envelope<T: Decodable>: Decodable {
        let ok: T?
        let error: WireError?
    }
    private struct WireError: Decodable { let kind: String; let message: String }

    /// `POST /v1/rpc/<method>` with the arguments as a JSON array.
    func rpc<T: Decodable>(_ method: String, _ args: [Any]?, as type: T.Type) async throws -> T? {
        let body = try args.map { try json($0) }
        let data = try await request("v1/rpc/\(method)", method: "POST", body: body, auth: true)
        let env = try decode(Envelope<T>.self, from: data)
        if let e = env.error { throw APIError.server(e.message) }
        return env.ok
    }

    func listApps() async throws -> [AppSummary] {
        try await rpc("list_apps", nil, as: [AppSummary].self) ?? []
    }

    func app(id: Int) async throws -> CachedApp? {
        try await rpc("get", [id], as: CachedApp.self)
    }

    /// Records that the app was opened (feeds "last used" order, as on the desktop).
    func touch(id: Int) async {
        _ = try? await rpc("touch", [id], as: Int.self)
    }

    /// For a method whose answer means nothing (`()` in Rust).
    func call(_ method: String, _ args: [Any]) async throws {
        _ = try await rpc(method, args, as: Bool.self)
    }

    /// Saved apps that may fit a request, best first.
    func rank(_ prompt: String, minScore: Float, limit: Int) async throws -> [RankedApp] {
        try await rpc("rank", [prompt, minScore, limit], as: [RankedApp].self) ?? []
    }

    /// The person's latest requests, newest first.
    func recentPrompts(limit: Int) async throws -> [String] {
        try await rpc("recent_prompts", [limit], as: [String].self) ?? []
    }

    /// Records a request; returns its id.
    func logPrompt(_ text: String) async throws -> Int {
        guard let id = try await rpc("log_prompt", [text], as: Int.self) else {
            throw APIError.server(String(localized: "Unexpected answer from the server."))
        }
        return id
    }

    /// Makes a request a follow-up of `root`, the first request of its conversation (`nil`: a first request itself).
    func setPromptRoot(_ promptID: Int, root: Int?) async throws {
        try await call("set_prompt_root", [promptID, root as Any? ?? NSNull()])
    }

    /// Records which app a request produced (`fromCache`: opened from the library).
    func linkPrompt(_ promptID: Int, app: Int, fromCache: Bool) async throws {
        try await call("link_prompt", [promptID, app, fromCache])
    }

    /// Saves a new app; returns its id.
    func insertApp(prompt: String, title: String, html: String, provider: String, model: String, language: String) async throws -> Int {
        guard let id = try await rpc("insert_app", [prompt, title, html, provider, model, language], as: Int.self) else {
            throw APIError.server(String(localized: "Unexpected answer from the server."))
        }
        return id
    }

    /// An app's request chain ("tic tac toe → bigger board"); nil when it is gone.
    func appPrompt(_ id: Int) async throws -> String? {
        let meta = try await rpc("meta", [id], as: [String].self)
        return meta.flatMap { $0.count == 2 ? $0[1] : nil }
    }

    /// Saves a new version of an app; `refinement` is the request that changed it.
    func updateApp(id: Int, refinement: String, html: String, provider: String, model: String) async throws {
        try await call("update_app", [id, refinement, html, provider, model])
    }

    /// Records what a request cost (`TurnRecord` in store/src/model.rs).
    func insertTurn(_ record: [String: Any]) async throws {
        try await call("insert_turn", [record])
    }
}
