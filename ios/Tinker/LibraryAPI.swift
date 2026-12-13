import Foundation

// Managing the library on `tenkts-server`, as the desktop does (store/src/store.rs,
// store/src/api.rs): pictures, categories, names, versions, deleting and restoring,
// and the gallery of public apps with its ratings.

/// One saved state of an app, without its HTML (`VersionSummary`).
struct VersionSummary: Decodable, Identifiable, Hashable {
    let id: Int
    let version: Int
    /// `created`, `refined`, `edited`, `restored`, ...
    let kind: String
    let request: String
    let title: String
    let htmlBytes: Int
    let linesAdded: Int
    let linesRemoved: Int
    let provider: String
    let model: String
    let restoredFrom: Int?
    let createdAt: Int
    /// The newest version: the app as it stands.
    let current: Bool

    var created: Date { Date(timeIntervalSince1970: TimeInterval(createdAt)) }
}

/// `app_source`: [title, prompt, html, version].
struct AppSource: Decodable {
    let title: String
    let prompt: String
    let html: String
    let version: Int

    init(from decoder: Decoder) throws {
        var c = try decoder.unkeyedContainer()
        title = try c.decode(String.self)
        prompt = try c.decode(String.self)
        html = try c.decode(String.self)
        version = try c.decode(Int.self)
    }
}

struct VersionList: Decodable {
    let appId: Int
    let title: String
    let prompt: String
    let versions: [VersionSummary]
}

/// A version compared with the one before it.
struct VersionDiff: Decodable {
    struct Line: Decodable, Hashable {
        /// " " unchanged, "-" removed, "+" added, "~" a gap of unchanged lines.
        let tag: String
        let text: String
        let old: Int?
        let new: Int?
    }

    let version: Int
    let against: Int?
    let lines: [Line]
}

/// What deleting the current state of an app did.
struct DeleteOutcome: Decodable {
    let appId: Int
    let versionId: Int?
    let title: String
    /// The version that became current, or nil when the whole app went.
    let promoted: Int?
}

/// A deleted app (`versionId` nil) or a deleted version of a live app.
struct DeletedItem: Decodable, Identifiable, Hashable {
    let appId: Int
    let versionId: Int?
    let version: Int?
    let title: String
    let prompt: String
    let deletedAt: Int
    /// For a deleted app: how many versions go with it.
    let versions: Int

    var id: String { "\(appId)-\(versionId ?? 0)" }
    var deleted: Date { Date(timeIntervalSince1970: TimeInterval(deletedAt)) }
}

/// An app someone on the server shares (`PublicApp`).
struct PublicApp: Decodable, Identifiable, Hashable {
    let owner: String
    let ownerName: String
    /// It is yours: opening it opens the original.
    let mine: Bool
    let appId: Int
    let title: String
    let prompt: String
    let updated: Int
    let rating: Double
    let ratings: Int
    /// Changes when the picture does.
    let thumbRev: String?
    /// The picture itself, from an older server.
    let thumb: String?
    let category: String?
    /// The built-in or public design system selected on its last turn.
    let designSystem: String?
    /// What its owner wrote about it as they made it public (`description` on the server).
    let about: String?

    var id: String { "\(owner)/\(appId)" }
    /// What the gallery says about it: the owner's description, else its first request
    /// (empty when the owner keeps the requests to themselves).
    var blurb: String { about ?? prompt.components(separatedBy: " → ").first ?? "" }

    enum CodingKeys: String, CodingKey {
        case owner, ownerName, mine, title, prompt, updated, rating, ratings, thumbRev, thumb, category, designSystem
        case appId = "id"
        case about = "description"
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        owner = try c.decode(String.self, forKey: .owner)
        ownerName = try c.decodeIfPresent(String.self, forKey: .ownerName) ?? ""
        mine = try c.decodeIfPresent(Bool.self, forKey: .mine) ?? false
        appId = try c.decode(Int.self, forKey: .appId)
        title = try c.decode(String.self, forKey: .title)
        prompt = try c.decodeIfPresent(String.self, forKey: .prompt) ?? ""
        updated = try c.decodeIfPresent(Int.self, forKey: .updated) ?? 0
        rating = try c.decodeIfPresent(Double.self, forKey: .rating) ?? 0
        ratings = try c.decodeIfPresent(Int.self, forKey: .ratings) ?? 0
        thumbRev = try c.decodeIfPresent(String.self, forKey: .thumbRev)
        thumb = try c.decodeIfPresent(String.self, forKey: .thumb)
        category = try c.decodeIfPresent(String.self, forKey: .category)
        designSystem = try c.decodeIfPresent(String.self, forKey: .designSystem)
        about = try c.decodeIfPresent(String.self, forKey: .about).flatMap { $0.isEmpty ? nil : $0 }
    }
}

/// Which public apps to show (`PublicQuery` on the server). Empty fields ask for all.
struct PublicQuery: Equatable {
    var q = ""
    var category = ""
    /// "" is all of them, "none" the apps without one, otherwise "ds:" and its name.
    var design = ""
    var sort = GallerySort.recent
    var hideMine = false

    /// The page of a whole list: what is done here with a server from before pages.
    func page(of list: [PublicApp]) -> PublicPage {
        let words = q.split(whereSeparator: \.isWhitespace).map(String.init)
        let shown = sort.sorted(list).filter { a in
            !(hideMine && a.mine)
                && (category.isEmpty || (a.category ?? "other") == category)
                && (design.isEmpty || design == (a.designSystem.map { "ds:\($0)" } ?? "none"))
                && words.allSatisfy { "\(a.title) \(a.prompt) \(a.ownerName) \(a.about ?? "")".localizedCaseInsensitiveContains($0) }
        }
        let designs = Set(list.compactMap(\.designSystem)).sorted { $0.localizedCaseInsensitiveCompare($1) == .orderedAscending }
        return PublicPage(apps: shown, next: nil, total: shown.count, designs: designs)
    }
}

/// One page of the public apps.
struct PublicPage: Decodable {
    let apps: [PublicApp]
    /// Where the next page starts; nil on the last one.
    let next: String?
    /// How many apps the query matches.
    let total: Int
    /// The design systems the apps use, by name.
    let designs: [String]
}

/// One person's rating of a public app.
struct AppRating: Decodable, Hashable {
    let userName: String
    let stars: Int
    let comment: String
    let updated: Int
    let mine: Bool

    enum CodingKeys: String, CodingKey { case userName, stars, comment, updated, mine }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        userName = try c.decodeIfPresent(String.self, forKey: .userName) ?? ""
        stars = try c.decode(Int.self, forKey: .stars)
        comment = try c.decodeIfPresent(String.self, forKey: .comment) ?? ""
        updated = try c.decodeIfPresent(Int.self, forKey: .updated) ?? 0
        mine = try c.decodeIfPresent(Bool.self, forKey: .mine) ?? false
    }
}

/// A public app's content: its HTML and its windows as the server sends them.
struct SharedApp {
    let title: String
    let html: String
    /// Passed on unchanged when the app is copied (`set_windows`).
    let windows: Any?
}

extension APIClient {
    // MARK: pictures, names, categories

    /// Every app's picture, as image data URLs.
    func appThumbs() async throws -> [Int: String] {
        try await thumbPairs("app_thumbs")
    }

    /// The fingerprint of every app's picture, to fetch only the ones not kept here.
    func appThumbRevs() async throws -> [Int: String] {
        try await thumbPairs("app_thumb_revs")
    }

    /// The fingerprint of every app, to fetch only the ones that changed. An older server has none: an error.
    func appRevs() async throws -> [Int: String] {
        try await thumbPairs("app_revs")
    }

    /// These apps, whole, as `listApps` gives them; at most 500 at a time.
    func apps(ids: [Int]) async throws -> [AppSummary] {
        try await rpc("apps_by_ids", [ids], as: [AppSummary].self) ?? []
    }

    /// One app's picture.
    func appThumb(_ id: Int) async throws -> String? {
        try await rpc("app_thumb", [id], as: String.self)
    }

    private func thumbPairs(_ method: String) async throws -> [Int: String] {
        let data = try await request("v1/rpc/\(method)", method: "POST", auth: true)
        guard let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any] else { return [:] }
        if let err = obj["error"] as? [String: Any] { throw APIError.server(err["message"] as? String ?? "Failed.") }
        var out: [Int: String] = [:]
        for pair in obj["ok"] as? [[Any]] ?? [] where pair.count == 2 {
            if let id = pair[0] as? Int, let thumb = pair[1] as? String { out[id] = thumb }
        }
        return out
    }

    /// Save (or with nil, remove) an app's picture.
    func setAppThumb(_ id: Int, _ dataURL: String?) async throws {
        _ = try await rpc("set_app_thumb", [id, dataURL as Any? ?? NSNull()], as: Bool.self)
    }

    /// Records the design system selected on the app's last turn (nil: none to show).
    func setAppDesignSystem(_ id: Int, _ name: String?) async throws {
        _ = try await rpc("set_app_design_system", [id, name as Any? ?? NSNull()], as: Bool.self)
    }

    /// The categories an app can be put in (ids such as `games`, `tools`, `other`).
    func categories() async throws -> [String] {
        try await rpc("categories", nil, as: [String].self) ?? []
    }

    func setAppCategory(_ id: Int, _ category: String) async throws {
        _ = try await rpc("set_app_category", [id, category], as: Bool.self)
    }

    /// Rename an app (its request chain stays as it is).
    func rename(_ id: Int, title: String, prompt: String) async throws {
        try await call("set_prompt", [id, prompt, title])
    }

    /// Lock an app (it stays as it is, errors and all) or let it be changed again. False: it is gone.
    func setAppCompleted(_ id: Int, _ completed: Bool) async throws -> Bool {
        try await rpc("set_app_completed", [id, completed], as: Bool.self) ?? false
    }

    /// Share an app with the other people on the server, or stop.
    func setAppPublic(_ id: Int, _ isPublic: Bool) async throws -> Bool {
        try await rpc("set_app_public", [id, isPublic], as: Bool.self) ?? false
    }

    /// Whether the requests that made a public app show in the gallery (the owner's to share).
    func setAppPromptsPublic(_ id: Int, _ isPublic: Bool) async throws {
        _ = try await rpc("set_app_prompts_public", [id, isPublic], as: Bool.self)
    }

    /// What the gallery says about an app (empty: nothing, it shows the first request).
    func setAppDescription(_ id: Int, _ description: String) async throws {
        _ = try await rpc("set_app_description", [id, description], as: Bool.self)
    }

    /// The description an app was given as it was made public; nil when none.
    func appDescription(_ id: Int) async throws -> String? {
        try await rpc("app_description", [id], as: String.self)
    }

    /// The library app with exactly this HTML, if any.
    func findByHTML(_ html: String) async throws -> Int? {
        try await rpc("find_by_html", [html], as: Int.self)
    }

    func setMeta(_ key: String, _ value: String) async throws {
        _ = try await rpc("meta_set", [key, value], as: Bool.self)
    }

    /// Passes a public app's windows on to its copy.
    func setWindows(_ id: Int, _ windows: Any) async throws {
        try await call("set_windows", [id, windows])
    }

    // MARK: versions

    func versions(_ id: Int) async throws -> VersionList? {
        try await rpc("versions", [id], as: VersionList.self)
    }

    func versionDiff(_ id: Int, version: Int) async throws -> VersionDiff? {
        try await rpc("version_diff", [id, version], as: VersionDiff.self)
    }

    /// The HTML of version `number` (its number, not its row), for the history's Try.
    func versionHTML(_ id: Int, number: Int) async throws -> String? {
        try await rpc("app_source", [id, number], as: AppSource.self)?.html
    }

    /// Make an older version current again (as a new version). Returns its number.
    func restoreVersion(_ id: Int, version: Int) async throws -> Int? {
        try await rpc("restore_version", [id, version], as: Int.self)
    }

    /// View source's Save: `html` as a new version of the app, made current (the desktop's
    /// `save_current_app_source`). The new version's number; nil when the code is the same as the app now.
    func saveSource(_ id: Int, html: String) async throws -> Int? {
        guard let changed = try await rpc("edit_app", [id, "Edited the code", html, NSNull()], as: Bool.self) else {
            throw APIError.server(String(localized: "That app is no longer in the library."))
        }
        guard changed else { return nil }
        return try await rpc("app_source", [id, NSNull()], as: AppSource.self)?.version
    }

    /// The version before (`delta` -1) or after (1) the current one, made current. Its number; nil when there is none.
    func stepVersion(_ id: Int, delta: Int) async throws -> Int? {
        try await rpc("step_version", [id, delta], as: Int.self)
    }

    // MARK: deleting and restoring

    /// Delete the app as it stands: its current version, or the whole app when it has
    /// no older one (then the previous version becomes current).
    func deleteCurrent(_ id: Int) async throws -> DeleteOutcome? {
        try await rpc("delete_current", [id], as: DeleteOutcome.self)
    }

    /// Bring back a deleted app (`version` nil) or version. Returns its title.
    func restoreDeleted(_ id: Int, version: Int?) async throws -> String? {
        try await rpc("restore_deleted", [id, version as Any? ?? NSNull()], as: String.self)
    }

    func deletedItems() async throws -> [DeletedItem] {
        try await rpc("deleted_items", nil, as: [DeletedItem].self) ?? []
    }

    /// Delete a deleted app or version for good.
    func purge(_ id: Int, version: Int?) async throws {
        _ = try await rpc("purge", [id, version as Any? ?? NSNull()], as: Bool.self)
    }

    /// Delete everything that is marked deleted for good. Returns how many.
    func purgeAll() async throws -> Int {
        try await rpc("purge_all", nil, as: Int.self) ?? 0
    }

    // MARK: the gallery of public apps

    /// One page of the public apps, from where `cursor` says. A server from before pages
    /// sends them all, and the page is made from those here.
    func publicPage(_ query: PublicQuery, limit: Int = 40, cursor: String? = nil) async throws -> PublicPage {
        var parts = URLComponents()
        parts.queryItems = [
            ("limit", String(limit)), ("cursor", cursor ?? ""), ("q", query.q), ("category", query.category),
            ("design", query.design), ("sort", query.sort.rawValue), ("hide_mine", query.hideMine ? "true" : ""),
        ].filter { !$0.1.isEmpty }.map { URLQueryItem(name: $0.0, value: $0.1) }
        let encoded = (parts.percentEncodedQuery ?? "").replacingOccurrences(of: "+", with: "%2B")
        let data = try await request("v1/public/apps?\(encoded)", auth: true)
        if let whole = try? decode([PublicApp].self, from: data) { return query.page(of: whole) }
        return try decode(PublicPage.self, from: data)
    }

    /// A public app's content; nil when it is private again or gone.
    func publicApp(owner: String, id: Int) async throws -> SharedApp? {
        let (data, status) = try await response("v1/public/apps/\(owner)/\(id)", auth: true, allowMissing: true)
        guard status != 404,
              let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let html = obj["html"] as? String else { return nil }
        return SharedApp(title: obj["title"] as? String ?? "", html: html, windows: obj["windows"])
    }

    /// A public app's picture (an image data URL); nil when it has none.
    func publicThumb(owner: String, id: Int) async throws -> String? {
        let (data, status) = try await response("v1/public/apps/\(owner)/\(id)/thumb", auth: true, allowMissing: true)
        guard status != 404 else { return nil }
        return String(data: data, encoding: .utf8)
    }

    /// The ratings of a public app, newest first.
    func ratings(owner: String, id: Int) async throws -> [AppRating] {
        try decode([AppRating].self, from: try await request("v1/public/apps/\(owner)/\(id)/ratings", auth: true))
    }

    /// Rate someone else's public app 1 to 5 stars (again to change it); 0 withdraws the rating.
    func rate(owner: String, id: Int, stars: Int, comment: String) async throws {
        let path = "v1/public/apps/\(owner)/\(id)/ratings"
        if stars == 0 {
            _ = try await response(path, method: "DELETE", auth: true, allowMissing: true)
        } else {
            _ = try await request(path, method: "PUT", body: try json(["stars": stars, "comment": comment]), auth: true)
        }
    }
}
