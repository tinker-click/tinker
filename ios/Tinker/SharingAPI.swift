import Foundation

// Sharing an app beyond the library, on `tenkts-server` (server/src/lib.rs, "published
// apps" and the inbox): a web page at tinker.click/<handle>/<name>, and a copy sent to
// someone on the same server. The desktop's Share menu does the same
// (ui/js/share.js, publish.js, commands/published.js, commands/inbox.js).

/// The person's name on the web and what they have published (`GET /v1/site/me`).
struct SiteInfo: Decodable {
    let handle: String?
    /// Where pages are served, `https://tinker.click`.
    let site: String
    let pages: [SitePage]
    /// A handle to offer while there is none, made from the person's name or email.
    let handleSuggestion: String?

    enum CodingKeys: String, CodingKey { case handle, site, pages, handleSuggestion }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        handle = try c.decodeIfPresent(String.self, forKey: .handle)
        site = try c.decode(String.self, forKey: .site)
        pages = try c.decodeIfPresent([SitePage].self, forKey: .pages) ?? []
        handleSuggestion = try c.decodeIfPresent(String.self, forKey: .handleSuggestion)
    }
}

/// Where a page's shared data is: space `owner`/`uid` on GUN.
struct SiteSpace: Decodable, Hashable {
    let owner: String
    let uid: String
}

/// One published page.
struct SitePage: Decodable, Identifiable, Hashable {
    let slug: String
    let title: String
    let publishedAt: Int
    let url: String?
    /// The page's shared data on GUN, for a page that shares some.
    let gun: SiteSpace?

    var id: String { slug }
    var address: URL? { url.flatMap(URL.init(string:)) }
    /// The address without `https://`, as shown.
    var shownAddress: String { (url ?? slug).replacingOccurrences(of: "https://", with: "").replacingOccurrences(of: "http://", with: "") }
}

/// An app someone sent (`InboxItem`).
struct InboxItem: Decodable, Identifiable, Hashable {
    let id: Int
    let fromName: String
    let fromEmail: String
    let title: String
    let prompt: String
    let note: String
    let sentAt: Int
    /// The app's picture (an image data URL).
    let thumb: String?
    /// The sender's data space on GUN (`<owner>/<uid>`), when they shared the app's data with you.
    let gun: String?

    var sender: String { fromName.isEmpty ? fromEmail : fromName }
    var sent: Date { Date(timeIntervalSince1970: TimeInterval(sentAt)) }
}

/// An inbox item with the app itself, to copy into the library on accepting.
struct InboxApp {
    let title: String
    let prompt: String
    let html: String
    let windows: Any?
    let thumb: String?
    let gun: String?
}

extension APIClient {
    /// Your handle and what you have published.
    func siteInfo() async throws -> SiteInfo {
        try decode(SiteInfo.self, from: try await request("v1/site/me", auth: true))
    }

    /// Claim a handle (it can change only while nothing is published). Returns it as the server keeps it.
    func setHandle(_ handle: String) async throws -> String {
        let data = try await request("v1/site/handle", method: "PUT", body: try json(["handle": handle]), auth: true)
        guard let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any], let h = obj["handle"] as? String else {
            throw APIError.server(String(localized: "Unexpected answer from the server."))
        }
        return h
    }

    /// Publish a snapshot of an app as `slug`, replacing the page already there. For an app that
    /// shares data, `app` (its lasting id) and `gunOwner` name its space on GUN.
    /// `files`: the pictures the page lists (their SHA-256), for a server that keeps them apart from the pages.
    func publish(slug: String, title: String, html: String, app: String? = nil, gunOwner: String? = nil,
                 files: [String]? = nil) async throws -> SitePage {
        var shared: [String: Any] = [:]
        // Shared data on GUN: the server has the super node keep the owner's space for this app.
        if let gunOwner, let app { shared["gun"] = ["owner": gunOwner, "uid": app] }
        var fields: [String: Any] = ["title": title, "html": html, "shared": shared]
        if let files { fields["files"] = files }
        let data = try await request("v1/site/apps/\(slug)", method: "PUT", body: try json(fields), auth: true)
        return try decode(SitePage.self, from: data)
    }

    /// The pictures among `files` (SHA-256) the server does not have yet (`POST /v1/site/files/missing`).
    /// nil from an older server, which keeps no pictures apart from the pages (it answers 404 or 405):
    /// asking with `[]` is how to tell.
    func siteFilesMissing(_ files: [String]) async throws -> [String]? {
        if local != nil { return nil }
        let (data, status) = try await site("v1/site/files/missing", method: "POST",
                                            body: try json(["files": files]), type: "application/json")
        if status == 404 || status == 405 { return nil }
        try Self.check(status, data)
        guard let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let missing = obj["missing"] as? [String] else {
            throw APIError.server(String(localized: "Unexpected answer from the server."))
        }
        return missing
    }

    /// Send one picture of a page (`PUT /v1/site/files/<sha256>`, the bytes as `publishPreparePage` made them).
    func putSiteFile(_ sha256: String, data: Data) async throws {
        let (body, status) = try await site("v1/site/files/\(sha256)", method: "PUT", body: data,
                                            type: "application/octet-stream", timeout: 300)
        try Self.check(status, body)
    }

    /// A call to the site's pictures that answers its status whatever it is (an older server's 404 or 405 is an answer).
    private func site(_ path: String, method: String, body: Data, type: String, timeout: TimeInterval = 30) async throws -> (Data, Int) {
        var req = URLRequest(url: base.appendingPathComponent(path))
        req.httpMethod = method
        req.httpBody = body
        req.timeoutInterval = timeout
        req.setValue(type, forHTTPHeaderField: "Content-Type")
        APIClient.identify(&req)
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        let data: Data, resp: URLResponse
        do { (data, resp) = try await URLSession.shared.data(for: req) }
        catch { throw APIError.network(error.localizedDescription) }
        return (data, (resp as? HTTPURLResponse)?.statusCode ?? 0)
    }

    /// A refusal as an error: a lapsed session signs out; otherwise the server's reason (a 422's text).
    private static func check(_ status: Int, _ body: Data) throws {
        if (200..<300).contains(status) { return }
        if status == 401 || status == 403 { throw APIError.signedOut }
        let text = String(decoding: body.prefix(300), as: UTF8.self)
        throw APIError.server(text.isEmpty ? String(localized: "The server answered \(status).") : text)
    }

    /// `deleteData` also deletes the page's shared data; otherwise the server keeps it for 30 days.
    func unpublish(slug: String, deleteData: Bool = false) async throws {
        _ = try await response("v1/site/apps/\(slug)\(deleteData ? "?data=delete" : "")", method: "DELETE", auth: true, allowMissing: true)
    }

    /// Send a copy of one of your apps to the person with this address; `gun` (`<owner>/<uid>`)
    /// when its data is shared with them too, so the copy they accept uses it.
    func sendApp(_ id: Int, to address: String, note: String, gun: String? = nil) async throws {
        var body: [String: Any] = ["to": address, "app": id, "note": note]
        if let gun { body["gun"] = gun }
        _ = try await request("v1/inbox/send", method: "POST", body: try json(body), auth: true)
    }

    /// Email through the server, from its address in your name; answers come to you.
    func sendMail(to: [String], subject: String, body: String) async throws {
        _ = try await request("v1/mail/send", method: "POST",
                              body: try JSONSerialization.data(withJSONObject: ["to": to, "subject": subject, "body": body]), auth: true)
    }

    /// `pictures`: with theirs; checking for new ones needs none.
    func inbox(pictures: Bool = true) async throws -> [InboxItem] {
        try decode([InboxItem].self, from: try await request(pictures ? "v1/inbox" : "v1/inbox?pictures=false", auth: true))
    }

    /// The picture of one app of the inbox (an image data URL); nil when it has none.
    func inboxThumb(_ id: Int) async throws -> String? {
        let (data, status) = try await response("v1/inbox/\(id)/thumb", auth: true, allowMissing: true)
        guard status != 404 else { return nil }
        return String(data: data, encoding: .utf8)
    }

    /// One app of the inbox with its HTML; nil when it is gone.
    func inboxApp(_ id: Int) async throws -> InboxApp? {
        let (data, status) = try await response("v1/inbox/\(id)", auth: true, allowMissing: true)
        guard status != 404, let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let html = obj["html"] as? String else { return nil }
        return InboxApp(title: obj["title"] as? String ?? "", prompt: obj["prompt"] as? String ?? "", html: html,
                        windows: obj["windows"], thumb: obj["thumb"] as? String, gun: obj["gun"] as? String)
    }

    /// Take an app out of the inbox: after copying it, or to decline it.
    func removeInbox(_ id: Int) async throws {
        _ = try await response("v1/inbox/\(id)", method: "DELETE", auth: true, allowMissing: true)
    }
}
