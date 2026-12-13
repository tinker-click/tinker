import Foundation

// Groups on `tenkts-server` (docs/GROUPS-DESIGN.md, server/src/groups.rs), as Android's Groups.kt:
// the groups you are in, their members and pending invitations, their galleries of shared apps,
// invitations to you and requests to join yours, and the people you blocked. Every route is under
// /v1/groups… and /v1/blocks…, signed in; a 404 is something gone, a 422 a refusal in plain text.

/// Reading the server's JSON as Android's `optString`/`optInt` do: a missing field is empty.
enum GroupJSON {
    static func text(_ o: [String: Any], _ key: String) -> String { o[key] as? String ?? "" }
    static func number(_ o: [String: Any], _ key: String) -> Int { (o[key] as? NSNumber)?.intValue ?? 0 }
    static func flag(_ o: [String: Any], _ key: String) -> Bool { (o[key] as? NSNumber)?.boolValue ?? false }
    static func objects(_ value: Any?) -> [[String: Any]] { value as? [[String: Any]] ?? [] }

    static func object(_ data: Data) throws -> [String: Any] {
        guard let o = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { throw unexpected }
        return o
    }

    static func list(_ data: Data) throws -> [[String: Any]] {
        guard let l = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]] else { throw unexpected }
        return l
    }

    static var unexpected: APIError { APIError.server(String(localized: "Unexpected answer from the server.")) }
}

struct GroupSummary: Identifiable, Hashable {
    let id: String
    let name: String
    let ownerName: String
    let ownerEmail: String
    /// Yours in it: `owner` or `member`.
    let role: String
    let members: Int
    let requests: Int
    let createdAt: Int

    var owned: Bool { role == "owner" }
    var maker: String { ownerName.isEmpty ? ownerEmail : ownerName }

    init?(_ o: [String: Any]) {
        guard let id = o["id"] as? String else { return nil }
        self.id = id
        name = GroupJSON.text(o, "name")
        ownerName = GroupJSON.text(o, "owner_name")
        ownerEmail = GroupJSON.text(o, "owner_email")
        role = GroupJSON.text(o, "role")
        members = GroupJSON.number(o, "members")
        requests = GroupJSON.number(o, "requests")
        createdAt = GroupJSON.number(o, "created_at")
    }
}

struct GroupMember: Identifiable, Hashable {
    let id: String
    let name: String
    let email: String
    let role: String
    let joinedAt: Int

    init?(_ o: [String: Any]) {
        guard let id = o["id"] as? String else { return nil }
        self.id = id
        name = GroupJSON.text(o, "name")
        email = GroupJSON.text(o, "email")
        role = GroupJSON.text(o, "role")
        joinedAt = GroupJSON.number(o, "joined_at")
    }
}

struct GroupPendingInvite: Identifiable, Hashable {
    let id: Int
    let email: String
    let sentAt: Int
    /// Sent by email, to someone without an account here.
    let external: Bool

    init?(_ o: [String: Any]) {
        guard let id = (o["id"] as? NSNumber)?.intValue else { return nil }
        self.id = id
        email = GroupJSON.text(o, "email")
        sentAt = GroupJSON.number(o, "sent_at")
        external = GroupJSON.flag(o, "external")
    }
}

/// One group with who is in it; `chat` is its space on GUN (`<owner pub>/<uid>`), when it has one.
struct GroupDetail {
    let group: GroupSummary
    let members: [GroupMember]
    let invites: [GroupPendingInvite]
    let chat: String?

    init?(_ o: [String: Any]) {
        guard let group = GroupSummary(o) else { return nil }
        self.group = group
        members = GroupJSON.objects(o["members"]).compactMap(GroupMember.init)
        invites = GroupJSON.objects(o["invites"]).compactMap(GroupPendingInvite.init)
        chat = (o["chat"] as? String).flatMap { $0.isEmpty ? nil : $0 }
    }
}

struct InviteOutcome: Hashable {
    let email: String
    let outcome: String

    init(_ o: [String: Any]) {
        email = GroupJSON.text(o, "email")
        outcome = GroupJSON.text(o, "outcome")
    }
}

/// An app of a group's gallery.
struct GroupApp: Identifiable, Hashable {
    let ownerId: String
    let ownerName: String
    let appId: Int
    let title: String
    let description: String
    let sharedAt: Int
    let mine: Bool

    var id: String { "\(ownerId)/\(appId)" }

    init?(_ o: [String: Any]) {
        guard let owner = o["owner_id"] as? String, let app = (o["app_id"] as? NSNumber)?.intValue else { return nil }
        ownerId = owner
        appId = app
        ownerName = GroupJSON.text(o, "owner_name")
        title = GroupJSON.text(o, "title")
        description = GroupJSON.text(o, "description")
        sharedAt = GroupJSON.number(o, "shared_at")
        mine = GroupJSON.flag(o, "mine")
    }
}

struct GroupInvitation: Identifiable, Hashable {
    let id: Int
    let groupId: String
    let groupName: String
    let fromName: String
    let fromEmail: String
    let message: String
    let sentAt: Int

    var sender: String { fromName.isEmpty ? fromEmail : fromName }

    init?(_ o: [String: Any]) {
        guard let id = (o["id"] as? NSNumber)?.intValue else { return nil }
        self.id = id
        groupId = GroupJSON.text(o, "group_id")
        groupName = GroupJSON.text(o, "group_name")
        fromName = GroupJSON.text(o, "from_name")
        fromEmail = GroupJSON.text(o, "from_email")
        message = GroupJSON.text(o, "message")
        sentAt = GroupJSON.number(o, "sent_at")
    }
}

struct JoinRequest: Identifiable, Hashable {
    let id: Int
    let groupId: String
    let groupName: String
    let fromName: String
    let fromEmail: String
    let note: String
    let sentAt: Int

    var sender: String { fromName.isEmpty ? fromEmail : fromName }

    init?(_ o: [String: Any]) {
        guard let id = (o["id"] as? NSNumber)?.intValue else { return nil }
        self.id = id
        groupId = GroupJSON.text(o, "group_id")
        groupName = GroupJSON.text(o, "group_name")
        fromName = GroupJSON.text(o, "from_name")
        fromEmail = GroupJSON.text(o, "from_email")
        note = GroupJSON.text(o, "note")
        sentAt = GroupJSON.number(o, "sent_at")
    }
}

/// The invitations waiting for you and the requests to join your groups.
struct GroupInbox: Hashable {
    let invitations: [GroupInvitation]
    let requests: [JoinRequest]

    var count: Int { invitations.count + requests.count }

    static let empty = GroupInbox(invitations: [], requests: [])

    init(invitations: [GroupInvitation], requests: [JoinRequest]) {
        self.invitations = invitations
        self.requests = requests
    }

    init(_ o: [String: Any]) {
        invitations = GroupJSON.objects(o["invitations"]).compactMap(GroupInvitation.init)
        requests = GroupJSON.objects(o["requests"]).compactMap(JoinRequest.init)
    }
}

struct BlockedPerson: Identifiable, Hashable {
    let id: String
    let name: String
    let email: String
    let at: Int

    init?(_ o: [String: Any]) {
        guard let id = o["id"] as? String else { return nil }
        self.id = id
        name = GroupJSON.text(o, "name")
        email = GroupJSON.text(o, "email")
        at = GroupJSON.number(o, "at")
    }
}

extension APIClient {
    /// The language the server writes invitation emails in, as the desktop names it.
    static var mailLanguage: String {
        let l = Bundle.main.preferredLocalizations.first ?? "en"
        return l == "pt-PT" ? "pt" : l.lowercased()
    }

    // The ids (a group's, a person's) go into the path as they are: `response` escapes the path.

    func groups() async throws -> [GroupSummary] {
        try GroupJSON.list(try await request("v1/groups", auth: true)).compactMap(GroupSummary.init)
    }

    func group(_ id: String) async throws -> GroupDetail {
        guard let d = GroupDetail(try GroupJSON.object(try await request("v1/groups/\(id)", auth: true))) else { throw GroupJSON.unexpected }
        return d
    }

    func createGroup(name: String, emails: [String], message: String) async throws -> (GroupSummary, [InviteOutcome]) {
        let body = try json(["name": name, "emails": emails, "message": message, "lang": Self.mailLanguage])
        let o = try GroupJSON.object(try await request("v1/groups", method: "POST", body: body, auth: true))
        guard let g = (o["group"] as? [String: Any]).flatMap(GroupSummary.init) else { throw GroupJSON.unexpected }
        return (g, GroupJSON.objects(o["invites"]).map(InviteOutcome.init))
    }

    func inviteToGroup(_ id: String, emails: [String], message: String) async throws -> [InviteOutcome] {
        let body = try json(["emails": emails, "message": message, "lang": Self.mailLanguage])
        return try GroupJSON.list(try await request("v1/groups/\(id)/invites", method: "POST", body: body, auth: true)).map(InviteOutcome.init)
    }

    func renameGroup(_ id: String, name: String) async throws -> GroupSummary {
        let data = try await request("v1/groups/\(id)", method: "POST", body: try json(["name": name]), auth: true)
        guard let g = GroupSummary(try GroupJSON.object(data)) else { throw GroupJSON.unexpected }
        return g
    }

    func deleteGroup(_ id: String) async throws {
        _ = try await request("v1/groups/\(id)", method: "DELETE", auth: true)
    }

    /// Take someone out (the owner), or leave (`user` = `me`).
    func removeFromGroup(_ id: String, user: String) async throws {
        _ = try await request("v1/groups/\(id)/members/\(user)", method: "DELETE", auth: true)
    }

    func cancelGroupInvite(_ id: String, invite: Int) async throws {
        _ = try await request("v1/groups/\(id)/invites/\(invite)", method: "DELETE", auth: true)
    }

    func groupInbox() async throws -> GroupInbox {
        GroupInbox(try GroupJSON.object(try await request("v1/groups/invitations", auth: true)))
    }

    /// `answer`: accept, refuse or block. Accepting answers the group you are in now.
    @discardableResult
    func answerInvitation(_ id: Int, answer: String) async throws -> GroupSummary? {
        let data = try await request("v1/groups/invitations/\(id)", method: "POST", body: try json(["answer": answer]), auth: true)
        guard !data.isEmpty, let o = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return nil }
        return GroupSummary(o)
    }

    /// The answer is the same whether such a group exists or not.
    func askToJoin(name: String, ownerEmail: String, note: String) async throws {
        let body = try json(["name": name, "owner_email": ownerEmail, "note": note])
        _ = try await request("v1/groups/join", method: "POST", body: body, auth: true)
    }

    /// `answer`: approve, refuse or block.
    func answerJoinRequest(_ id: Int, answer: String) async throws {
        _ = try await request("v1/groups/requests/\(id)", method: "POST", body: try json(["answer": answer]), auth: true)
    }

    func groupApps(_ id: String) async throws -> [GroupApp] {
        try GroupJSON.list(try await request("v1/groups/\(id)/apps", auth: true)).compactMap(GroupApp.init)
    }

    func shareToGroup(_ id: String, app: Int) async throws {
        _ = try await request("v1/groups/\(id)/apps", method: "POST", body: try json(["app": app]), auth: true)
    }

    func unshareFromGroup(_ id: String, owner: String, app: Int) async throws {
        _ = try await request("v1/groups/\(id)/apps/\(owner)/\(app)", method: "DELETE", auth: true)
    }

    /// One app of a group's gallery with its HTML (`html`, `windows`); nil when it is gone.
    func groupApp(_ id: String, owner: String, app: Int) async throws -> [String: Any]? {
        let (data, status) = try await response("v1/groups/\(id)/apps/\(owner)/\(app)", auth: true, allowMissing: true)
        guard status != 404 else { return nil }
        return try? JSONSerialization.jsonObject(with: data) as? [String: Any]
    }

    /// The picture of an app of a group's gallery (an image data URL); nil when it has none.
    func groupAppThumb(_ id: String, owner: String, app: Int) async throws -> String? {
        let (data, status) = try await response("v1/groups/\(id)/apps/\(owner)/\(app)/thumb", auth: true, allowMissing: true)
        guard status != 404 else { return nil }
        return String(data: data, encoding: .utf8)
    }

    func blockedPeople() async throws -> [BlockedPerson] {
        try GroupJSON.list(try await request("v1/blocks", auth: true)).compactMap(BlockedPerson.init)
    }

    func unblock(_ user: String) async throws {
        _ = try await request("v1/blocks/\(user)", method: "DELETE", auth: true)
    }
}
