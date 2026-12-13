import Foundation
import WebKit

// Shared data on GUN on iOS (docs/GUN-SHARED-DATA-DESIGN.md), as Android's DataHost.kt: the
// desktop's data host (ui/js/data/gun-host.js, bundled as one script) runs in a web view that
// is never shown, loaded from the app bundle (Runtime/datahost.html and the files beside it,
// copied by scripts/build-ios-core.sh) under its own scheme, tinker-data://host/, so the page
// has an origin of its own and IndexedDB keeps its copy between starts (a page loaded from a
// file has none, as on Android's https asset page). It answers tinker.shared for apps on GUN, writes a
// page's rules when it is published, and starts with the account's key pair, which the server
// keeps sealed for all of the account's devices (GET v1/gun/pair); the first device makes it
// here and keeps it there first. Apps never see the pair or the network.

extension APIClient {
    /// The account's GUN key pair as another device kept it on the server; nil before any did.
    func gunPair() async throws -> [String: Any]? {
        let (data, status) = try await response("v1/gun/pair", auth: true, allowMissing: true)
        guard status != 404 else { return nil }
        return try JSONSerialization.jsonObject(with: data) as? [String: Any]
    }

    /// Keep the account's pair on the server (sealed there), registering its public halves.
    func gunSavePair(_ pair: [String: Any]) async throws {
        let body = try json(["pub": pair["pub"] ?? NSNull(), "epub": pair["epub"] ?? NSNull(), "pair": pair])
        _ = try await request("v1/gun/key", method: "PUT", body: body, auth: true)
    }

    /// The public halves of the key of the person at `email` (`pub`, `epub`, `name`); nil when they have none yet.
    func gunLookup(_ email: String) async throws -> [String: Any]? {
        let q = email.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? email
        let (data, status) = try await response("v1/gun/keys?email=\(q)", auth: true, allowMissing: true)
        guard status != 404 else { return nil }
        return try JSONSerialization.jsonObject(with: data) as? [String: Any]
    }

    /// Have the super node keep app `uid`'s data although it is not published (shared with members).
    func gunKeep(_ uid: String) async throws {
        _ = try await request("v1/gun/spaces", method: "POST", body: try json(["uid": uid]), auth: true)
    }
}

/// Someone an app's data is shared with. `role`: "member" (may change it) or "viewer" (only looks).
struct DataMember: Identifiable, Equatable {
    let pub: String
    let epub: String?
    var role: String
    let name: String
    var id: String { pub }

    init?(_ o: [String: Any]) {
        guard let pub = o["pub"] as? String else { return nil }
        self.pub = pub
        epub = o["epub"] as? String
        role = o["role"] as? String ?? "member"
        name = o["name"] as? String ?? ""
    }

    var json: [String: Any] { ["pub": pub, "epub": epub ?? NSNull(), "role": role, "name": name] }
}

/// Who has an app's data: its space (`owner`/`uid`), whether it is this account's, and the people.
struct DataPeople {
    let owner: String
    let uid: String
    let mine: Bool
    var members: [DataMember]
}

/// Serves the data host's own files from the app bundle as tinker-data://host/<name>, and nothing else.
final class DataHostFiles: NSObject, WKURLSchemeHandler {
    static let scheme = "tinker-data"
    static let page = URL(string: "\(scheme)://host/datahost.html")!
    private static let types = ["html": "text/html", "js": "text/javascript"]

    /// The folder in the bundle that holds datahost.html; nil when this copy of Tinker has none.
    static let folder: URL? = Bundle.main.url(forResource: "datahost", withExtension: "html")?.deletingLastPathComponent()

    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        guard let url = task.request.url, url.host == "host", let folder = Self.folder else {
            return task.didFailWithError(URLError(.fileDoesNotExist))
        }
        // One file name beside the page; no folders, so nothing else in the bundle is reachable.
        let name = url.lastPathComponent
        let ext = (name as NSString).pathExtension
        guard url.pathComponents.count == 2, !name.hasPrefix("."), let type = Self.types[ext],
              let data = try? Data(contentsOf: folder.appendingPathComponent(name)) else {
            return task.didFailWithError(URLError(.fileDoesNotExist))
        }
        let headers = ["Content-Type": "\(type); charset=utf-8", "Content-Length": "\(data.count)", "Cache-Control": "no-store"]
        guard let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: headers) else {
            return task.didFailWithError(URLError(.badServerResponse))
        }
        task.didReceive(response)
        task.didReceive(data)
        task.didFinish()
    }

    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}
}

@MainActor
final class DataHost: NSObject, WKNavigationDelegate {
    static let shared = DataHost()

    private var web: WKWebView?
    private var loaded: [CheckedContinuation<Void, Error>] = []
    private var isLoaded = false
    /// `account/pub` the data host was started with.
    private var started: String?
    private var pub: String?
    private var starting: Task<String, Error>?

    private func page() async throws -> WKWebView {
        if let web, isLoaded { return web }
        if web == nil {
            guard DataHostFiles.folder != nil else {
                throw APIError.server("Shared data is not part of this copy of Tinker.")
            }
            let config = WKWebViewConfiguration()
            config.websiteDataStore = .default()
            config.setURLSchemeHandler(DataHostFiles(), forURLScheme: DataHostFiles.scheme)
            let view = WKWebView(frame: .zero, configuration: config)
            view.navigationDelegate = self
            view.load(URLRequest(url: DataHostFiles.page))
            web = view
        }
        try await withCheckedThrowingContinuation { loaded.append($0) }
        return web!
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        isLoaded = true
        let waiting = loaded
        loaded = []
        for c in waiting { c.resume() }
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { failLoad(error) }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { failLoad(error) }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) { reset() }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
        // Only its own page, never a link away from it.
        action.request.url?.scheme == DataHostFiles.scheme ? .allow : .cancel
    }

    private func failLoad(_ error: Error) {
        let waiting = loaded
        reset()
        for c in waiting { c.resume(throwing: error) }
    }

    private func reset() {
        web = nil
        isLoaded = false
        loaded = []
        started = nil
        pub = nil
        starting = nil
    }

    /// One call to the page (datahost.js): its value, or its error as an APIError.
    private func call(_ request: [String: Any]) async throws -> Any? {
        let view = try await page()
        let text = String(data: try JSONSerialization.data(withJSONObject: request), encoding: .utf8) ?? "{}"
        do {
            // The page answers a JSON string, so what comes back has one shape on every OS version.
            let answer = try await view.callAsyncJavaScript(
                "return JSON.stringify(await window.tinkerData.call(req));",
                arguments: ["req": text], contentWorld: .page)
            guard let s = answer as? String, let data = s.data(using: .utf8) else { return nil }
            return try JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed])
        } catch let e as APIError {
            throw e
        } catch {
            // A JavaScript error comes back as WKError.javaScriptExceptionOccurred, its message inside.
            let message = (error as NSError).userInfo["WKJavaScriptExceptionMessage"] as? String ?? error.localizedDescription
            throw APIError.server(message.replacingOccurrences(of: "Error: ", with: ""))
        }
    }

    /// Start the data host with the account's pair (made and kept on the server the first time).
    private func start(_ model: AppModel) async throws -> String {
        guard let relay = model.gunRelay else { throw APIError.server(String(localized: "Your Tinker server does not keep shared data yet.")) }
        guard let account = model.user?.id else { throw APIError.signedOut }
        if let pub, started?.hasPrefix("\(account)/") == true { return pub }
        if let starting { return try await starting.value }
        let task = Task { () throws -> String in
            var pair = try await model.call { try await $0.gunPair() }
            if pair == nil {
                guard let made = try await self.call(["op": "makePair"]) as? [String: Any] else {
                    throw APIError.server("Shared data could not make a key.")
                }
                // The server first: a pair it refuses is not used.
                try await model.call { try await $0.gunSavePair(made) }
                pair = made
            }
            let answer = try await self.call([
                "op": "start", "account": account, "pair": pair!, "relay": relay,
                "arbiter": model.gunArbiter ?? NSNull(),
            ]) as? [String: Any]
            guard let mine = answer?["pub"] as? String else { throw APIError.server("Shared data did not start.") }
            self.started = "\(account)/\(mine)"
            self.pub = mine
            return mine
        }
        starting = task
        defer { starting = nil }
        return try await task.value
    }

    /// This account's GUN pub, starting the data host first (Publish sends it).
    func ownerPub(_ model: AppModel) async throws -> String { try await start(model) }

    /// `shared_list` or `shared_op` for an app whose data is in space `owner`/`uid`.
    func shared(_ model: AppModel, owner: String, uid: String, method: String, args: [String: Any]) async throws -> Any? {
        _ = try await start(model)
        return try await call(["op": "shared", "owner": owner, "uid": uid, "method": method, "args": args])
    }

    /// After the server published the page and pinned its space: write its rules, certificates and code there.
    func publish(_ model: AppModel, uid: String, collections: [String: Any], open: Bool, code: String) async throws {
        _ = try await start(model)
        _ = try await call(["op": "publish", "uid": uid, "collections": collections, "open": open, "code": code])
    }

    /// Share this account's app `uid` with the person at `email`, who must have signed in to Tinker on
    /// this server once. `collections` (the app's tinker-shared block) are the space's rules when the app
    /// was never published. Answers the space, `<owner>/<uid>`, for the copy sent to them.
    func shareWith(_ model: AppModel, uid: String, email: String, collections: [String: Any]?) async throws -> String {
        let owner = try await start(model)
        guard let person = try await model.call({ try await $0.gunLookup(email) }),
              let pub = person["pub"] as? String, let epub = person["epub"] as? String else {
            throw APIError.server(String(localized: "Nobody with that address can receive shared data yet: they need to sign in to Tinker on this server once."))
        }
        try await model.call { try await $0.gunKeep(uid) }
        _ = try await call([
            "op": "share", "uid": uid, "pub": pub, "epub": epub, "name": person["name"] as? String ?? "",
            "role": "member", "collections": collections ?? NSNull(),
        ])
        return "\(owner)/\(uid)"
    }

    /// Who has the data of space `owner`/`uid` (nil `owner`: this account's app `uid`).
    func people(_ model: AppModel, owner: String?, uid: String) async throws -> DataPeople {
        let me = try await start(model)
        let space = owner ?? me
        let v = try await call(["op": "members", "owner": space, "uid": uid]) as? [String: Any] ?? [:]
        let members = (v["members"] as? [[String: Any]] ?? []).compactMap(DataMember.init)
        return DataPeople(owner: space, uid: uid, mine: v["mine"] as? Bool ?? false, members: members)
    }

    func setRole(_ model: AppModel, uid: String, member: DataMember, role: String) async throws {
        _ = try await start(model)
        _ = try await call(["op": "setRole", "uid": uid, "member": member.json, "role": role])
    }

    func unshare(_ model: AppModel, uid: String, pub: String) async throws {
        _ = try await start(model)
        _ = try await call(["op": "unshare", "uid": uid, "pub": pub])
    }

    /// The owner's settings of this account's app `uid` (`open`, `code`) for the Publish card; nil when it has none.
    func settings(_ model: AppModel, uid: String) async throws -> [String: Any]? {
        _ = try await start(model)
        return try await call(["op": "settings", "uid": uid]) as? [String: Any]
    }

    /// Signed out: forget the account's data host.
    func stop() {
        web?.stopLoading()
        reset()
    }
}
