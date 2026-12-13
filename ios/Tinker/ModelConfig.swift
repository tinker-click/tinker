import Foundation
import Observation

/// Which model the app asks, as on the desktop (`AppState::client`): a model the
/// server gives the account wins, unless the person picked a provider of their own
/// on this device (anyone but a guest may). API keys live in the keychain, the rest in UserDefaults.
@MainActor
@Observable
final class ModelConfig {
    /// The provider chosen on this device (`anthropic`, `openai`, `opencode-go`, `mistral`, `openrouter`, `local`, `custom`).
    var provider: String { didSet { defaults.set(provider, forKey: "model.provider") } }
    var effort: String { didSet { defaults.set(effort, forKey: "model.effort") } }
    /// A provider of one's own was picked here: it wins over the server's model login
    /// (the desktop's `own_login`, with `own_login_any_role`: picked by this build, which
    /// lets anyone but a guest).
    var ownLogin: Bool { didSet { defaults.set(ownLogin, forKey: "model.ownLogin") } }
    /// Look for a saved app before building a new one.
    var reuseApps: Bool { didSet { defaults.set(reuseApps, forKey: "reuseApps") } }
    /// Send an app's errors back to the model on their own (up to 3 tries in a row).
    var autoFix: Bool { didSet { defaults.set(autoFix, forKey: "autoFix") } }
    /// The prompt coach offers questions for a short first request (the desktop's /coach).
    var coach: Bool { didSet { defaults.set(coach, forKey: "coach") } }
    /// The coach asks its questions as buttons before sending, instead of suggesting while typing.
    var coachAsks: Bool { didSet { defaults.set(coachAsks, forKey: "coachAsks") } }
    /// The largest a picture the model fetches from the web may be in its context, in KB
    /// (10 to 150; the desktop's `web_image_kb`): a larger one is scaled down to fit.
    var webImageKB: Int { didSet { defaults.set(webImageKB, forKey: "webImageKB") } }
    /// Long pictures in an app's code go to the model as short placeholders (the desktop's
    /// `stub_app_images`); off by default.
    var stubAppImages: Bool { didSet { defaults.set(stubAppImages, forKey: "stubAppImages") } }
    /// The sizes `webImageKB` may take (`tinker_core::image_fit`, which holds it there too), and its usual one.
    static let webImageKBRange: (min: Int, usual: Int, max: Int) = (10, Int(webImageKbDefault()), 150)
    /// The system prompt library (the desktop's /prompt-select-system): the
    /// built-in guides and the person's own prompts, kept in Application Support.
    let promptsFolder = URL.applicationSupportDirectory.appending(path: "Prompts", directoryHint: .isDirectory)
        .path(percentEncoded: false)
    let prompts: PromptLibrary
    /// Bumped when the prompt library changes, so views that read it refresh.
    private(set) var promptRevision = 0

    /// Set by the app after sign-in.
    var role: Role = .administrator
    var serverLogin: ModelLogin?
    /// The server gives a model only once the person confirms their email address (`APIClient.modelLogin`).
    var awaitsConfirmation = false
    /// The server answered the last ask for its model login (`AppModel.refreshModelLogin`); false: it could
    /// not be asked, so `serverLogin` may be missing one it would give.
    var modelLoginKnown = false

    /// Bumped when a key, model or base URL changes, so views that read them refresh.
    private(set) var revision = 0

    let providers: [ProviderInfo] = Tinker.providers()
    let efforts: [String] = Tinker.efforts()

    private let defaults = UserDefaults.standard

    init() {
        prompts = PromptLibrary(folder: promptsFolder)
        provider = defaults.string(forKey: "model.provider") ?? "anthropic"
        effort = defaults.string(forKey: "model.effort") ?? "high"
        ownLogin = defaults.bool(forKey: "model.ownLogin")
        reuseApps = defaults.object(forKey: "reuseApps") == nil || defaults.bool(forKey: "reuseApps")
        autoFix = defaults.object(forKey: "autoFix") == nil || defaults.bool(forKey: "autoFix")
        coach = defaults.object(forKey: "coach") == nil || defaults.bool(forKey: "coach")
        coachAsks = defaults.bool(forKey: "coachAsks")
        let kb = defaults.integer(forKey: "webImageKB")
        webImageKB = kb == 0 ? Self.webImageKBRange.usual : min(max(kb, Self.webImageKBRange.min), Self.webImageKBRange.max)
        stubAppImages = defaults.bool(forKey: "stubAppImages")
        // The single prompt kept before the library becomes "My prompt".
        if let old = defaults.string(forKey: "systemPrompt") {
            try? prompts.adopt(text: old)
            defaults.removeObject(forKey: "systemPrompt")
        }
    }

    // MARK: the system prompt

    /// The guide every request starts with: the library's default prompt.
    var basePrompt: String { _ = promptRevision; return prompts.defaultText() }

    var defaultPromptName: String { _ = promptRevision; return prompts.name(id: prompts.defaultId()) ?? "" }

    /// Change the library, and refresh what shows it.
    func changePrompts<T>(_ change: (PromptLibrary) throws -> T) rethrows -> T {
        defer { promptRevision += 1 }
        return try change(prompts)
    }

    func info(_ key: String) -> ProviderInfo? { providers.first { $0.key == key } }

    // MARK: per-provider values on this device

    func model(for p: String) -> String {
        defaults.string(forKey: "model.\(p).model") ?? info(p)?.defaultModel ?? ""
    }

    func setModel(_ m: String, for p: String) {
        defaults.set(m.trimmingCharacters(in: .whitespaces), forKey: "model.\(p).model")
        revision += 1
    }


    /// The context window set for `model` of `p`, in tokens; 0: the usual one for it.
    func contextWindow(for p: String, model: String) -> Int {
        defaults.integer(forKey: windowKey(p, model))
    }

    /// Set (0: clear) the context window of `model` of `p`.
    func setContextWindow(_ tokens: Int, for p: String, model: String) {
        let key = windowKey(p, model)
        if tokens == 0 {
            defaults.removeObject(forKey: key)
        } else {
            defaults.set(min(max(tokens, 8_192), 10_000_000), forKey: key)
        }
        revision += 1
    }

    private func windowKey(_ p: String, _ model: String) -> String {
        "model.\(p).contextWindow.\(model.trimmingCharacters(in: .whitespaces))"
    }

    /// Empty for the provider's default.
    func baseURL(for p: String) -> String { defaults.string(forKey: "model.\(p).baseURL") ?? "" }

    func setBaseURL(_ u: String, for p: String) {
        defaults.set(u.trimmingCharacters(in: .whitespaces), forKey: "model.\(p).baseURL")
        revision += 1
    }

    func apiKey(for p: String) -> String? { Keychain.get("provider.\(p)").flatMap { $0.isEmpty ? nil : $0 } }

    func setAPIKey(_ k: String?, for p: String) {
        let k = k?.trimmingCharacters(in: .whitespacesAndNewlines)
        Keychain.set(k?.isEmpty == false ? k : nil, for: "provider.\(p)")
        revision += 1
    }

    // MARK: the classification model set up here (/classification-login)

    /// The prompt clarifier set up on this device: name, address and model; its key is in the keychain.
    var ownClarifierLogin: OwnClarifierLogin? {
        _ = revision
        guard let endpoint = defaults.string(forKey: "clarifier.endpoint") else { return nil }
        return OwnClarifierLogin(name: defaults.string(forKey: "clarifier.name") ?? "", endpoint: endpoint,
                                 model: defaults.string(forKey: "clarifier.model") ?? "")
    }

    func clarifierKey() -> String? { Keychain.get("clarifier").flatMap { $0.isEmpty ? nil : $0 } }

    /// Answers whether it was kept: an address is saved only with the key it was entered for
    /// (`key` nil keeps the stored one).
    func setOwnClarifier(_ login: OwnClarifierLogin?, key: String?) -> Bool {
        defer { revision += 1 }
        guard let login else {
            for k in ["clarifier.name", "clarifier.endpoint", "clarifier.model"] { defaults.removeObject(forKey: k) }
            Keychain.set(nil, for: "clarifier")
            return true
        }
        if let key {
            Keychain.set(key, for: "clarifier")
            guard Keychain.get("clarifier") == key else { return false }
        }
        defaults.set(login.name, forKey: "clarifier.name")
        defaults.set(login.endpoint, forKey: "clarifier.endpoint")
        defaults.set(login.model, forKey: "clarifier.model")
        return true
    }

    // MARK: what a request uses

    /// The settings for this device's own choice of `p`, whether or not it is complete.
    func ownSettings(_ p: String) -> ModelSettings {
        let m = model(for: p)
        return ModelSettings(provider: p, baseUrl: baseURL(for: p), apiKey: apiKey(for: p), model: m, effort: effort,
                             contextWindow: UInt32(contextWindow(for: p, model: m)))
    }

    /// The model a request goes to, or why there is none (in words for the user).
    func resolve() -> Result<ModelSettings, ModelProblem> {
        _ = revision
        guard role.usesModel else { return .failure(.message("Your account has no access to the model.")) }
        // On the server's login only an administrator picks a model it leaves open.
        let own = role.changesModel
        if let login = requestServerLogin {
            let model = !login.model.isEmpty ? login.model : (own ? model(for: login.provider) : "")
            if model.isEmpty {
                return .failure(own ? .setUp("No model selected. Choose one in Model settings.") : .message(Self.noServerModel))
            }
            // The server's window goes with the server's model; a model picked here has its own.
            let window = login.contextWindow > 0 && !login.model.isEmpty
                ? login.contextWindow : contextWindow(for: login.provider, model: model)
            return .success(ModelSettings(
                provider: login.provider,
                baseUrl: !login.baseUrl.isEmpty ? login.baseUrl : baseURL(for: login.provider),
                apiKey: login.apiKey.isEmpty ? nil : login.apiKey,
                model: model,
                effort: effort,
                contextWindow: UInt32(window)))
        }
        if waitsForConfirmation { return .failure(.message(Self.unconfirmed)) }
        guard role.picksProvider else { return .failure(.message(Self.noServerModel)) }
        let s = ownSettings(provider)
        let info = info(provider)
        if info?.needsKey == true, s.apiKey == nil {
            return .failure(.setUp("Add an API key for \(info?.label ?? provider) in Model settings."))
        }
        if s.model.isEmpty { return .failure(.setUp("No model selected. Choose one in Model settings.")) }
        if provider.hasPrefix("custom"), s.baseUrl.isEmpty {
            return .failure(.setUp("Enter the address of your custom provider in Model settings."))
        }
        return .success(s)
    }


    /// The server would give a model once the person confirms their address, and there is no provider of their
    /// own set up here to use meanwhile (the desktop's `awaits_confirmation`): say so, not "add an API key".
    var waitsForConfirmation: Bool {
        _ = revision
        guard awaitsConfirmation, serverLogin == nil else { return false }
        let ownUsable = info(provider)?.needsKey != true || apiKey(for: provider) != nil
        return !(role.changesModel && ownUsable)
    }

    var isReady: Bool { if case .success = resolve() { true } else { false } }

    /// The server's model login when it is the one in use: there is one, and the person has
    /// not picked a provider of their own (the desktop's `AppState::server_login`).
    var activeServerLogin: ModelLogin? {
        _ = revision
        return ownLogin && role.picksProvider ? nil : serverLogin
    }

    /// The server's model login a request goes to: the one in use, or the server's when a provider of
    /// one's own needs a key this device has not got (picked for another server, say), so the server's
    /// default model answers instead of asking for a login (the desktop's `server_login`). Settings
    /// still show the provider of one's own, to add its key.
    private var requestServerLogin: ModelLogin? {
        if let login = activeServerLogin { return login }
        guard let login = serverLogin, info(provider)?.needsKey == true, apiKey(for: provider) == nil else { return nil }
        return login
    }

    /// Use the provider set up on this device instead of the server's model login, or go
    /// back to the server's (`/model-login`, the desktop's `use_official_login`).
    func useOwnProvider(_ on: Bool) {
        ownLogin = on
        revision += 1
    }

    /// The server's model login in use, in words.
    var serverModelSummary: String? {
        guard let login = activeServerLogin else { return nil }
        let label = info(login.provider)?.label ?? login.provider
        return login.model.isEmpty ? "\(login.name) (\(label))" : "\(login.name) · \(login.model)"
    }

    static let noServerModel = "The server sets no model for your account. Ask an administrator."
    static let unconfirmed = "Confirm your email address first: open the link we mailed you when you created your account."
}

enum ModelProblem: Error {
    /// Something the person can fix in Model settings.
    case setUp(String)
    /// Something only an administrator can fix.
    case message(String)

    var text: String {
        switch self {
        case .setUp(let t), .message(let t): t
        }
    }
}

extension CoreError {
    /// The message itself (the generated description is the Swift reflection).
    var message: String {
        switch self {
        case .Failed(let reason): reason
        }
    }
}

/// Words for any error, using the engine's own message when it is one.
func describe(_ error: Error) -> String {
    ErrorReports.shared.noteIfUnexpected(error)
    return inOwnWords((error as? CoreError)?.message ?? error.localizedDescription)
}

/// A message from the server or the engine in the app's language, where the app knows it
/// (the desktop's `i18n.js` table of server messages); anything else as it came.
func inOwnWords(_ message: String) -> String {
    // A metered model login with no credit left (the server's `OUT_OF_CREDIT`). Every refused model call is put in
    // words here, so this is also where the out-of-credit card hears of it (CreditStore.offer); the error line stays.
    if message.contains("You are out of Tinker credit.") {
        NotificationCenter.default.post(name: .outOfCredit, object: nil)
        return String(localized: "Sorry, your Tinker credit has run out. Please add some more in My account.")
    }
    // A locked app (the store's `APP_COMPLETED`).
    if message.contains("This app is marked completed.") {
        return String(localized: "This app is locked. Choose Edit in its menu to change it.")
    }
    // The invite code on the create-account card (the server's `auth/invites.rs`).
    if message.contains("That invite code does not exist.") {
        return String(localized: "That invite code does not exist. Check it for typos.")
    }
    if message.contains("That invite code has already been used.") {
        return String(localized: "That invite code has already been used.")
    }
    if message.contains("That invite code has expired.") {
        return String(localized: "That invite code has expired.")
    }
    if message.contains("That invite code has been withdrawn.") {
        return String(localized: "That invite code has been withdrawn.")
    }
    return message
}

/// The classification model set up on this device (the desktop's `own_clarifier`).
struct OwnClarifierLogin: Equatable {
    var name: String
    var endpoint: String
    var model: String

    /// What the card starts with: TypeSafe's Jev. Every field can be changed, for any provider with the same API.
    static let jev = OwnClarifierLogin(name: "TypeSafe's Jev", endpoint: "https://api.typesafe.ai", model: "jev-latest")
}
