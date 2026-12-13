import Foundation

// Invite codes on `tenkts-server` (docs/INVITE-CODES-DESIGN.md, server/src/admin_invites.rs), as the
// desktop's `tools/exec/invites.rs` and Android's Invites.kt: the model's `invites_*` tools and apps'
// `tinker.invites`, for an administrator signed in to a server only. Reading runs freely; making and
// withdrawing ask every time. The codes of a new batch are in the answer once.

extension APIClient {
    /// One call under /v1/admin/invites…: the JSON answer. A 403 is a refusal with its reason, not a
    /// lapsed session (only 401 signs out); a 404 with no reason is a server too old to have the routes.
    func invitesCall(_ path: String, method: String = "GET", body: [String: Any]? = nil) async throws -> Any {
        guard local == nil else { throw APIError.server("Invite codes need a Tinker server: this library is only on this device.") }
        var url = base.appendingPathComponent("v1/admin/invites" + path)
        if let q = path.firstIndex(of: "?"),
           var parts = URLComponents(url: base.appendingPathComponent("v1/admin/invites" + String(path[..<q])), resolvingAgainstBaseURL: false) {
            parts.percentEncodedQuery = String(path[path.index(after: q)...])
            url = parts.url ?? url
        }
        var req = URLRequest(url: url)
        req.httpMethod = method
        req.timeoutInterval = 60
        if let body {
            req.httpBody = try json(body)
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        APIClient.identify(&req)
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        let data: Data, resp: URLResponse
        do { (data, resp) = try await URLSession.shared.data(for: req) }
        catch { throw APIError.network(error.localizedDescription) }
        let status = (resp as? HTTPURLResponse)?.statusCode ?? 0
        let text = String(decoding: data.prefix(300), as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
        switch status {
        case 200..<300:
            guard let value = try? JSONSerialization.jsonObject(with: data) else { throw GroupJSON.unexpected }
            return value
        case 401: throw APIError.signedOut
        case 403: throw APIError.server(text.isEmpty ? "Only an administrator can manage invite codes." : text)
        case 404 where text.isEmpty: throw APIError.server("This server cannot manage invite codes from the app; it needs updating.")
        default: throw APIError.server(text.isEmpty ? "The server answered \(status)." : text)
        }
    }
}

extension AppModel {
    /// Whether the invite tools are for this person: an administrator on a server. The library on
    /// this device has no accounts to invite to (and counts its owner as an administrator).
    var managesInvites: Bool { client != nil && !onDevice && config.role == .administrator }
}

extension StageSession {
    static let inviteTools: Set<String> = ["invites_list", "invites_show", "invites_create", "invites_revoke", "invites_revoke_code"]

    /// The model's tools for this person: the invite tools only for an administrator on a server.
    var offeredTools: [String] {
        Self.modelTools + (model.managesInvites ? Self.inviteTools.sorted() : [])
    }

    /// One call to the server's invite routes (`model.call` with `Any`, so it fits `Any?`).
    private func invites(_ path: String, method: String = "GET", body: [String: Any]? = nil) async throws -> Any {
        try await model.call { try await $0.invitesCall(path, method: method, body: body) }
    }

    func runInviteTool(_ method: String, _ args: [String: Any], fromModel: Bool) async throws -> Any? {
        guard model.managesInvites else {
            throw APIError.server(model.onDevice
                ? "Invite codes need a Tinker server: this library is only on this device."
                : "Only an administrator can manage invite codes.")
        }
        switch method {
        case "invites_list":
            let user = ((args["user"] as? String) ?? "").trimmingCharacters(in: .whitespaces)
            let query = user.isEmpty ? "" : "?user=" + (user.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed.subtracting(CharacterSet(charactersIn: "+&="))) ?? user)
            return try await invites(query)
        case "invites_show":
            let id = try number(args, "id")
            return try await invites("/\(id)")
        case "invites_create":
            let name = ((args["name"] as? String) ?? "").trimmingCharacters(in: .whitespaces)
            let user = ((args["user"] as? String) ?? "").trimmingCharacters(in: .whitespaces)
            guard !name.isEmpty || !user.isEmpty else { throw APIError.server("Give the batch a `name`, or the `user` (an address) it is for.") }
            let count = (args["count"] as? NSNumber)?.intValue ?? 10
            guard (1...1000).contains(count) else { throw APIError.server("`count` is 1 to 1000 codes.") }
            let days = (args["days"] as? NSNumber)?.intValue ?? 30
            guard (1...3650).contains(days) else { throw APIError.server("`days` is 1 to 3650.") }
            let credit: String
            switch args["credit_usd"] {
            case nil, is NSNull: credit = "100"
            case let n as NSNumber where n.doubleValue >= 0 && CFGetTypeID(n) != CFBooleanGetTypeID(): credit = n.stringValue
            case let t as String where !t.trimmingCharacters(in: .whitespaces).isEmpty: credit = t.trimmingCharacters(in: .whitespaces)
            default: throw APIError.server("`credit_usd` is dollars, 0 or more, like 100 or 12.50.")
            }
            let shownCredit = credit.hasPrefix("$") ? String(credit.dropFirst()) : credit
            let codes = count == 1
                ? String(localized: "One invite code. It makes a power-user account with $\(shownCredit) of model credit, once, within \(days) days.")
                : String(localized: "\(count) invite codes. Each one makes a power-user account with $\(shownCredit) of model credit, once, within \(days) days.")
            let named = user.isEmpty ? String(localized: "Batch “\(name)”.")
                : name.isEmpty ? String(localized: "For \(user), to pass on to friends.")
                : String(localized: "Batch “\(name)”, for \(user), to pass on to friends.")
            // Confirmed every time, as on the desktop: the codes hand out model credit.
            guard await model.approve(String(localized: "Make invite codes"), detail: codes + "\n\n" + named, longerLabel: "",
                                      key: "invites:create", session: self, fromModel: fromModel) else {
                throw APIError.server("The user denied making the invite codes.")
            }
            let body: [String: Any] = ["name": name, "user": user, "count": count, "days": days, "credit_usd": credit]
            return try await invites("", method: "POST", body: body)
        case "invites_revoke":
            let id = try number(args, "id")
            guard await model.approve(String(localized: "Withdraw an invite batch"),
                                      detail: String(localized: "Batch #\(id): its unused codes stop working. Accounts made with it keep what they got."),
                                      longerLabel: "", key: "invites:revoke:\(id)", session: self, fromModel: fromModel) else {
                throw APIError.server("The user denied withdrawing the batch.")
            }
            return try await invites("/\(id)/revoke", method: "POST")
        default:
            let code = try text(args, "code").trimmingCharacters(in: .whitespaces)
            let plain = code.filter { $0.isASCII && ($0.isLetter || $0.isNumber) }
            let ends = String(plain.suffix(4))
            guard await model.approve(String(localized: "Withdraw an invite code"),
                                      detail: String(localized: "The code ending \(ends) stops working."),
                                      longerLabel: "", key: "invites:revoke-code:\(code)", session: self, fromModel: fromModel) else {
                throw APIError.server("The user denied withdrawing the code.")
            }
            return try await invites("/revoke-code", method: "POST", body: ["code": code])
        }
    }
}
