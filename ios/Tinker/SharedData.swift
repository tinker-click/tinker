import Foundation

// `tinker.shared`: the data a published page takes from its visitors (bookings, sign-ups,
// answers), seen by the owner from the original app. The page's rules are the app's
// `tinker-shared` block (`tinker_core::shared`, read here with `sharedManifest`); the records live on
// the server under the page the app was published as. An app that is not published (yet) keeps
// a draft on this device, so its owner can try it first (ui/js/widgets/shared-draft.js).
// The page of an app and its lasting id are kept in the library's meta, as the desktop does
// (src-tauri/src/commands/publish.rs).

extension AppModel {
    /// An app's lasting id: answers belong to the app they were sent to, and library ids are
    /// reused across libraries. Made the first time it is needed when `make` is set.
    func appTag(_ id: Int, make: Bool) async -> String? {
        let key = "app-uid:\(id)"
        if let tag = try? await call({ try await $0.metaGet(key) }), !tag.isEmpty { return tag }
        guard make else { return nil }
        let tag = UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
        try? await call { try await $0.setMeta(key, tag) }
        return tag
    }

    static func publishedAppKey(_ id: Int) -> String { "published-app:\(id)" }

    /// Where the library remembers that a page's shared data is on GUN, and that an app uses
    /// someone else's data there (shared with you): `<owner>/<uid>`, as on the desktop.
    static func gunPageKey(_ slug: String) -> String { "published-gun:\(slug.trimmingCharacters(in: .whitespaces).lowercased())" }
    static func gunAppKey(_ id: Int) -> String { "gun-space:\(id)" }

    /// The GUN space app `id` uses, `(owner, uid)`, or nil when its data is not on GUN.
    func gunSpace(_ id: Int) async -> (owner: String, uid: String)? {
        guard !onDevice else { return nil }
        var link: String?
        if let slug = await pageOf(id) { link = try? await call { try await $0.metaGet(Self.gunPageKey(slug)) } }
        if link?.isEmpty ?? true { link = try? await call { try await $0.metaGet(Self.gunAppKey(id)) } }
        guard let link, let at = link.firstIndex(of: "/"), at != link.startIndex else { return nil }
        return (String(link[..<at]), String(link[link.index(after: at)...]))
    }

    /// The page app `id` was last published as, while it is still published from it.
    func pageOf(_ id: Int) async -> String? {
        guard let slug = try? await call({ try await $0.metaGet(Self.publishedAppKey(id)) }), !slug.isEmpty else { return nil }
        let from = try? await call { try await $0.metaGet(publishPageKey(slug: slug)) }
        return from == "\(id)" ? slug : nil
    }
}

extension AppModel {
    /// A page is down: the library forgets it and, when the app's last page was this one, that too.
    func forgetPage(_ slug: String, app: Int?) async {
        try? await call { try await $0.metaDelete(publishPageKey(slug: slug)) }
        try? await call { try await $0.metaDelete(Self.gunPageKey(slug)) }
        guard let app, let last = try? await call({ try await $0.metaGet(Self.publishedAppKey(app)) }),
              last.caseInsensitiveCompare(slug) == .orderedSame else { return }
        try? await call { try await $0.metaDelete(Self.publishedAppKey(app)) }
    }
}

extension StageSession {
    /// `shared_list` or `shared_op` from the app on screen.
    func sharedCall(_ method: String, _ args: [String: Any], appID: Int?) async throws -> Any? {
        guard let id = appID else { throw APIError.server("Open or build an app first.") }
        // On GUN: answered by this device's data host, live and offline (DataHost.swift).
        if let space = await model.gunSpace(id) {
            return try await DataHost.shared.shared(model, owner: space.owner, uid: space.uid, method: method, args: args)
        }
        // Published, but this library does not know its space yet (a page the server moved there
        // from the old engine, or published from another device): the server says.
        if model.gunRelay != nil, !model.onDevice, let slug = await model.pageOf(id) {
            let pages = try await model.call { try await $0.siteInfo() }.pages
            if let space = pages.first(where: { $0.slug.caseInsensitiveCompare(slug) == .orderedSame })?.gun {
                try? await model.call { try await $0.setMeta(AppModel.gunPageKey(slug), "\(space.owner)/\(space.uid)") }
                return try await DataHost.shared.shared(model, owner: space.owner, uid: space.uid, method: method, args: args)
            }
        }
        return try await sharedDraft(method, args, id: id)
    }

    /// The draft of an app that is not published: records kept on this device, per app.
    private func sharedDraft(_ method: String, _ args: [String: Any], id: Int) async throws -> Any? {
        let html: String
        if let shown, shown.appID == id { html = shown.html } else { html = try await model.load(id: id).html }
        var declared: [String: [String: Any]] = [:]
        if let json = sharedManifest(html: html), let obj = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] {
            if let error = obj["error"] as? String { throw APIError.server(error) }
            declared = obj["collections"] as? [String: [String: Any]] ?? [:]
        }
        guard let tag = await model.appTag(id, make: true) else { throw APIError.server("The app has no id.") }
        let key = "shared-draft.\(tag)"
        var draft = Self.loadDraft(key)
        let seq = draft["seq"] as? Int ?? 1
        var records = draft["records"] as? [String: [String: [String: Any]]] ?? [:]
        let now = Int(Date().timeIntervalSince1970)

        if method == "shared_list" {
            if let since = args["since"] as? Int, since == seq { return ["seq": seq, "unchanged": true] }
            var collections: [String: Any] = [:]
            for (name, c) in declared {
                let recs = (records[name] ?? [:]).map { k, r in
                    ["key": k, "value": r["value"] ?? NSNull(), "mine": true, "at": r["at"] ?? 0, "updated": r["updated"] ?? 0, "author": "owner"] as [String: Any]
                }.sorted { a, b in
                    let (x, y) = (a["at"] as? Int ?? 0, b["at"] as? Int ?? 0)
                    return x != y ? x < y : (a["key"] as? String ?? "") < (b["key"] as? String ?? "")
                }
                var entry = c
                entry["records"] = recs
                collections[name] = entry
            }
            return ["seq": seq, "open": true, "role": "unpublished", "collections": collections]
        }

        let name = (args["collection"] as? String) ?? ""
        guard let c = declared[name] else { throw APIError.server("This page has no shared collection “\(name)”.") }
        var recs = records[name] ?? [:]
        func room() throws {
            if recs.count >= (c["max"] as? Int ?? 500) { throw APIError.server("“\(name)” is full.") }
        }
        let value: Any = args["value"] ?? NSNull()
        var k: String? = (args["key"] as? String) ?? (args["key"] as? NSNumber).map { "\($0)" }
        switch (args["op"] as? String) ?? "" {
        case "claim", "put":
            guard let key = k, (1...100).contains(key.count), !key.contains("\n") else {
                throw APIError.server("A key is 1 to 100 characters, without line breaks.")
            }
            if var old = recs[key] { old["value"] = value; old["updated"] = now; recs[key] = old }
            else { try room(); recs[key] = ["value": value, "at": now, "updated": now] }
        case "add":
            try room()
            k = String(UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased().prefix(12))
            recs[k!] = ["value": value, "at": now, "updated": now]
        case "remove":
            guard let key = k, recs[key] != nil else { return ["ok": true, "key": k as Any, "removed": false] }
            recs[key] = nil
        case "clear":
            recs = [:]
            k = nil
        case let other:
            throw APIError.server("Unknown change: \(other)")
        }
        records[name] = recs
        draft = ["seq": seq + 1, "records": records]
        UserDefaults.standard.set(try? JSONSerialization.data(withJSONObject: draft), forKey: key)
        return ["ok": true, "key": k as Any, "seq": seq + 1]
    }

    private static func loadDraft(_ key: String) -> [String: Any] {
        if let data = UserDefaults.standard.data(forKey: key),
           let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any], obj["seq"] is Int, obj["records"] is [String: Any] {
            return obj
        }
        return ["seq": 1, "records": [String: Any]()]
    }
}
