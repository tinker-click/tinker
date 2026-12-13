import Foundation

// The app library as tools, as the desktop's "App library" connector
// (src-tauri/src/connectors/apps.rs; the definitions are the engine's,
// `tinker_core::library_tools`): the model and apps (an editor, an IDE,
// through `tinker.connector("apps", …)`) read the apps, their history, save
// new versions and show one on screen. Here they run against the library on
// the server. Saving asks the user first.

extension StageSession {
    /// `apps_list`, `apps_get`, … (every one the engine defines).
    static let libraryTools: [LibraryToolInfo] = libraryToolInfos()
    static var libraryToolNames: [String] { libraryTools.map(\.name) }

    /// Run an app-library tool for the model (`fromModel`) or an app.
    func runLibraryTool(_ name: String, _ args: [String: Any], fromModel: Bool) async throws -> Any? {
        guard let tool = Self.libraryTools.first(where: { $0.name == name }) else {
            throw APIError.server("Unknown app library tool “\(name)”.")
        }
        // Writes always ask; an app reading the library asks once per session.
        if tool.writes || !fromModel {
            let input = String(decoding: (try? JSONSerialization.data(withJSONObject: args)) ?? Data("{}".utf8), as: UTF8.self)
            guard await model.approve(tool.title, detail: libraryToolDescribe(tool: name, args: input),
                                      longerLabel: String(localized: "Allow this session"),
                                      key: tool.writes ? "apps:\(name)" : "apps:read", session: self, fromModel: fromModel) else {
                throw APIError.server("The user denied this.")
            }
        }
        switch name {
        case "apps_list":
            let limit = min(max((args["limit"] as? Int) ?? 100, 1), 1000)
            let apps = try await rpc("app_infos", [trimmed(args["query"]) ?? "", limit]) as? [Any] ?? []
            return ["count": apps.count, "apps": apps]
        case "apps_get":
            let id = try appID(args)
            let version = args["version"] as? Int
            guard let source = try await rpc("app_source", [id, version as Any? ?? NSNull()]) as? [Any], source.count == 4 else {
                throw APIError.server(version.map { "App #\(id) has no version \($0)." } ?? Self.missing(id))
            }
            return ["id": id, "version": source[3], "title": source[0], "prompt": source[1], "html": source[2]]
        case "apps_versions":
            let id = try appID(args)
            guard let list = try await rpc("versions", [id]) else { throw APIError.server(Self.missing(id)) }
            return list
        case "apps_diff":
            let id = try appID(args), version = try number(args, "version")
            let row = try await versionRow(id, version)
            guard let diff = try await rpc("version_diff", [id, row]) else { throw APIError.server(Self.missing(id)) }
            return diff
        case "apps_open":
            return try await openFromLibrary(args, fromModel: fromModel)
        case "apps_save":
            let id = try appID(args)
            let html = try htmlArg(args)
            let request = String((trimmed(args["request"]) ?? "Edited in an app").prefix(300))
            let title = trimmed(args["title"]).map { String($0.prefix(200)) }
            guard let changed = try await rpc("edit_app", [id, request, html, title as Any? ?? NSNull()]) else {
                throw APIError.server(Self.missing(id))
            }
            let newest = try await rpc("app_source", [id, NSNull()]) as? [Any]
            await model.refresh()
            return ["id": id, "version": newest?[3] ?? NSNull(), "changed": changed]
        case "apps_create":
            guard let title = trimmed(args["title"]).map({ String($0.prefix(200)) }) else {
                throw APIError.server("Missing string argument `title`.")
            }
            let html = try htmlArg(args)
            if let id = try await model.call({ try await $0.findByHTML(html) }) { return ["id": id, "created": false] }
            guard model.config.role.createsApps else { throw APIError.server("Your account cannot create new apps.") }
            let request = trimmed(args["request"]) ?? title
            let id = try await model.call {
                try await $0.insertApp(prompt: request, title: title, html: html, provider: "editor", model: "", language: "")
            }
            await model.refresh()
            return ["id": id, "created": true]
        case "apps_restore":
            let id = try appID(args), version = try number(args, "version")
            let row = try await versionRow(id, version)
            guard try await rpc("restore_version", [id, row]) != nil else { throw APIError.server(Self.missing(id)) }
            let newest = try await rpc("app_source", [id, NSNull()]) as? [Any]
            await model.refresh()
            return ["id": id, "restored": version, "version": newest?[3] ?? NSNull()]
        default:
            throw APIError.server("Unknown app library tool “\(name)”.")
        }
    }

    /// `apps_open`: a saved app in window 0 or in an extra window. From an app
    /// without a window it replaces the app on screen (keep anything to keep in
    /// tinker.storage), as on the desktop without multitasking.
    private func openFromLibrary(_ args: [String: Any], fromModel: Bool) async throws -> Any? {
        let id = try appID(args)
        let window = (args["window"] as? Int) ?? 0
        guard window >= 0 else { throw APIError.server("`window` must be 0 or more.") }
        let app = try await model.load(id: id)
        if window >= 1 {
            let input: [String: Any] = ["title": app.title, "html": app.html, "window": window]
            let out = splitUI(String(decoding: try JSONSerialization.data(withJSONObject: input), as: UTF8.self))
            if out.isError { throw APIError.server(out.content) }
            return fromModel ? "“\(app.title)” is now in window \(window). \(out.content)" : ["id": id, "title": app.title, "window": window]
        }
        if fromModel {
            // Like a render, but the app already is in the library: nothing is saved.
            showFromLibrary(app)
            return "“\(app.title)” is now in window 0."
        }
        if let summary = model.apps.first(where: { $0.id == id }) {
            open(summary)
        } else {
            showFromLibrary(app)
        }
        return ["id": id, "title": app.title]
    }

    private func rpc(_ method: String, _ args: [Any]) async throws -> Any? {
        try await model.call { try await $0.rpcJSON(method, args) }
    }

    private func versionRow(_ id: Int, _ version: Int) async throws -> Any {
        guard let row = try await rpc("version_row", [id, version]) else {
            throw APIError.server("App #\(id) has no version \(version).")
        }
        return row
    }

    private func appID(_ args: [String: Any]) throws -> Int {
        if let n = args["id"] as? Int { return n }
        throw APIError.server("Missing integer argument `id`.")
    }

    private func htmlArg(_ args: [String: Any]) throws -> String {
        guard let html = args["html"] as? String else { throw APIError.server("Missing string argument `html`.") }
        if html.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { throw APIError.server("`html` is empty.") }
        if html.utf8.count > 8_000_000 { throw APIError.server("`html` is too big (limit 8 MB).") }
        return html
    }

    private func trimmed(_ v: Any?) -> String? {
        (v as? String).map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.flatMap { $0.isEmpty ? nil : $0 }
    }

    private static func missing(_ id: Int) -> String { "There is no app #\(id) in the library." }
}
