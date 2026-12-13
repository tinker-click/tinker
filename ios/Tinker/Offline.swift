import Foundation

// The library kept on this device, so it opens without the server (a plane,
// a basement, a server being restarted): the list of apps, their pictures and
// every app opened while online. Saving anything still needs the server; the
// model is reached directly and keeps working when it can be.

enum OfflineLibrary {
    private static var folder: URL {
        let url = URL.cachesDirectory.appending(path: "Library", directoryHint: .isDirectory)
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    private static let encoder: JSONEncoder = {
        let e = JSONEncoder()
        e.keyEncodingStrategy = .convertToSnakeCase
        return e
    }()

    private static let decoder: JSONDecoder = {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        return d
    }()

    static func saveList(_ apps: [AppSummary], server: String) {
        guard let data = try? encoder.encode(Kept(server: server, apps: apps)) else { return }
        try? data.write(to: folder.appending(path: "apps.json"), options: .atomic)
    }

    /// The list kept on this device, if any. (Signing out clears it, so it is
    /// always the signed-in account's.)
    static func list() -> [AppSummary]? {
        guard let data = try? Data(contentsOf: folder.appending(path: "apps.json")),
              let kept = try? decoder.decode(Kept.self, from: data) else { return nil }
        return kept.apps
    }

    static func saveThumbs(_ thumbs: [Int: String]) {
        saveById(thumbs, "thumbs.json")
    }

    static func thumbs() -> [Int: String] {
        loadById("thumbs.json")
    }

    /// Which state of each app the list kept here has (`app_revs`).
    static func saveAppRevs(_ revs: [Int: String]) {
        saveById(revs, "app-revs.json")
    }

    static func appRevs() -> [Int: String] {
        loadById("app-revs.json")
    }

    /// Which picture each one kept is (`app_thumb_revs`).
    static func saveThumbRevs(_ revs: [Int: String]) {
        saveById(revs, "thumb-revs.json")
    }

    static func thumbRevs() -> [Int: String] {
        loadById("thumb-revs.json")
    }

    private static func saveById(_ values: [Int: String], _ name: String) {
        let byKey = Dictionary(uniqueKeysWithValues: values.map { (String($0.key), $0.value) })
        guard let data = try? JSONSerialization.data(withJSONObject: byKey) else { return }
        try? data.write(to: folder.appending(path: name), options: .atomic)
    }

    private static func loadById(_ name: String) -> [Int: String] {
        guard let data = try? Data(contentsOf: folder.appending(path: name)),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: String] else { return [:] }
        return Dictionary(uniqueKeysWithValues: obj.compactMap { k, v in Int(k).map { ($0, v) } })
    }

    static func saveApp(_ app: CachedApp) {
        var obj: [String: Any] = ["id": app.id, "title": app.title, "html": app.html]
        if let windows = app.windows { obj["windows"] = windows }
        guard let data = try? JSONSerialization.data(withJSONObject: obj) else { return }
        try? data.write(to: folder.appending(path: "app-\(app.id).json"), options: .atomic)
    }

    static func app(_ id: Int) -> CachedApp? {
        guard let data = try? Data(contentsOf: folder.appending(path: "app-\(id).json")),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let title = obj["title"] as? String, let html = obj["html"] as? String else { return nil }
        return CachedApp(id: id, title: title, html: html, windows: obj["windows"] as? String)
    }

    /// Forget everything (signing out).
    static func clear() {
        try? FileManager.default.removeItem(at: folder)
    }

    private struct Kept: Codable {
        let server: String
        let apps: [AppSummary]
    }
}
