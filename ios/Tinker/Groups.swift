import SwiftUI
import UIKit

// Groups (docs/GROUPS-DESIGN.md; the desktop's Groups menu, ui/js/commands/groups.js; Android's
// Groups.kt): the groups you are in, each with its chat and its gallery of shared apps; making one
// and inviting people by address; asking to join one; invitations and requests to join (also in
// the Inbox); and the people you blocked. All of it on the library's server (GroupsAPI.swift).

// MARK: words

/// A catalog string with numbered placeholders (`%1$@`), which Swift's interpolation does not
/// make: the same key Android's `tr` looks up, filled in order.
func groupText(_ key: String, _ args: CVarArg...) -> String {
    String(format: Bundle.main.localizedString(forKey: key, value: key, table: nil), arguments: args)
}

/// What the server answers for something gone, in the person's words.
private var goneText: String {
    String(localized: "That is no longer there: the group, the invitation or the app may be gone, or you are no longer in the group.")
}

/// A refusal of the server, in the person's language when the catalog has it (Android's `said`).
func groupSaid(_ error: Error) -> String {
    let m = describe(error)
    if m == "Not found." || m.isEmpty { return goneText }
    let called = "You already have a group called "
    if m.hasPrefix(called), m.hasSuffix("."), m.count > called.count + 1 {
        let name = String(m.dropFirst(called.count).dropLast())
        return String(localized: "You already have a group called \(name).")
    }
    return Bundle.main.localizedString(forKey: m, value: m, table: nil)
}

private func relative(_ seconds: Int) -> String {
    Date(timeIntervalSince1970: TimeInterval(seconds)).formatted(.relative(presentation: .named))
}

private func membersText(_ n: Int) -> String {
    n == 1 ? String(localized: "\(n) member") : String(localized: "\(n) members")
}

private func madeBy(_ g: GroupSummary) -> String {
    g.owned ? String(localized: "Made by you") : String(localized: "Made by \(g.maker)")
}

/// The addresses typed, split on spaces, new lines, commas and semicolons.
private func groupAddresses(_ text: String) -> [String] {
    text.components(separatedBy: CharacterSet.whitespacesAndNewlines.union(CharacterSet(charactersIn: ",;")))
        .filter { !$0.isEmpty }
}

private func looksLikeEmail(_ s: String) -> Bool {
    s.trimmingCharacters(in: .whitespacesAndNewlines).range(of: #"^[^\s@]+@[^\s@]+\.[^\s@]+$"#, options: .regularExpression) != nil
}

// MARK: what is open

/// The forms and lists of Groups that open over everything (`GroupsChrome`).
enum GroupSheet: Identifiable {
    case new
    case invite(GroupSummary)
    case rename(GroupSummary)
    case join
    /// Share this app with a group: pick one.
    case shareApp(AppSummary)
    /// Share one of your apps with this group: pick one.
    case pickApp(GroupSummary)
    case invitations
    case blocked
    case outcomes(group: String, outcomes: [InviteOutcome])

    var id: String {
        switch self {
        case .new: "new"
        case .invite(let g): "invite-\(g.id)"
        case .rename(let g): "rename-\(g.id)"
        case .join: "join"
        case .shareApp(let app): "share-\(app.id)"
        case .pickApp(let g): "pick-\(g.id)"
        case .invitations: "invitations"
        case .blocked: "blocked"
        case .outcomes(let group, _): "outcomes-\(group)"
        }
    }
}

extension Workbench {
    /// Where Groups go: the phone's Groups tab, or the iPad's Groups card over the stage.
    func showGroups(_ group: String? = nil) {
        openGroup = group
        if wide {
            exitFullScreen()
            overlay = .groups
        } else {
            phoneApp = nil
            phoneTab = .groups
        }
    }
}

extension AppModel {
    /// Open an app of a group's gallery: your own as it is, anyone else's as a copy in your library
    /// (one already there, the same to the letter, is the one opened). Returns it in the library.
    func openGroupApp(_ group: String, _ app: GroupApp) async throws -> AppSummary {
        var id = app.appId
        if !app.mine {
            id = try await call { client -> Int in
                guard let got = try await client.groupApp(group, owner: app.ownerId, app: app.appId),
                      let html = got["html"] as? String else { throw APIError.server(goneText) }
                if let have = try await client.findByHTML(html) { return have }
                let made = try await client.insertApp(prompt: app.title, title: app.title, html: html,
                                                      provider: "shared", model: "", language: "")
                if let windows = got["windows"], !(windows is NSNull) { try? await client.setWindows(made, windows) }
                if let thumb = try? await client.groupAppThumb(group, owner: app.ownerId, app: app.appId),
                   thumb.hasPrefix("data:image/") { try? await client.setAppThumb(made, thumb) }
                return made
            }
            await refresh()
        }
        guard let found = apps.first(where: { $0.id == id }) else {
            throw APIError.server(String(localized: "That app is no longer in the library."))
        }
        return found
    }
}

// MARK: the list

/// The groups you are in, with making one, asking to join one, what waits for an answer and who you blocked.
struct GroupsList: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @State private var groups: [GroupSummary]?
    @State private var waiting = GroupInbox.empty
    @State private var error: String?

    var body: some View {
        List {
            Group {
                Section {
                    Button { workbench.groupSheet = .new } label: { Label("New group…", systemImage: "plus") }
                        .accessibilityIdentifier("groups-new")
                    Button { workbench.groupSheet = .join } label: { Label("Join a group…", systemImage: "person.badge.plus") }
                    if waiting.count > 0 {
                        Button { workbench.groupSheet = .invitations } label: {
                            Label {
                                Text(verbatim: "\(String(localized: "Invitations and requests")) (\(waiting.count))")
                            } icon: {
                                Image(systemName: "tray")
                            }
                        }
                    }
                    Button { workbench.groupSheet = .blocked } label: { Label("Blocked people…", systemImage: "hand.raised") }
                }
                if let error {
                    Section("Could not load your groups") { Text(error).foregroundStyle(.red) }
                } else if let groups {
                    Section {
                        ForEach(groups) { g in
                            NavigationLink(value: g.id) { GroupRow(group: g) }
                        }
                    } footer: {
                        if groups.isEmpty { Text("You are not in any group yet. Make one, or ask to join one.") }
                    }
                } else {
                    HStack { Spacer(); ProgressView(); Spacer() }
                }
            }
            .themedRows()
        }
        .themedScreen()
        .refreshable { await load() }
        .task(id: workbench.groupsChanged) { await load() }
    }

    private func load() async {
        do {
            groups = try await model.call { try await $0.groups() }
            waiting = (try? await model.call { try await $0.groupInbox() }) ?? .empty
            error = nil
        } catch {
            self.error = groupSaid(error)
        }
    }
}

private struct GroupRow: View {
    let group: GroupSummary

    var body: some View {
        HStack(spacing: 12) {
            AppPicture(title: group.name, image: nil, cornerRadius: 10).frame(width: 56)
            VStack(alignment: .leading, spacing: 3) {
                Text(group.name).font(.headline).lineLimit(1)
                Text(verbatim: "\(madeBy(group)) · \(membersText(group.members))")
                    .font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer(minLength: 8)
            if group.requests > 0 {
                Text(group.requests == 1 ? String(localized: "\(group.requests) request to join")
                                         : String(localized: "\(group.requests) requests to join"))
                    .font(.caption).foregroundStyle(Color.accentColor)
            }
        }
        .padding(.vertical, 2)
    }
}

/// The phone's Groups tab: the list, and the group open in it (Back goes to the list).
struct GroupsTab: View {
    @Environment(Workbench.self) private var workbench

    var body: some View {
        NavigationStack(path: Binding(get: { workbench.openGroup.map { [$0] } ?? [] },
                                      set: { workbench.openGroup = $0.last })) {
            GroupsList()
                .navigationTitle("My groups")
                .navigationDestination(for: String.self) { id in GroupPage(id: id) }
        }
    }
}

/// The iPad's Groups card over the stage: the list, or the group open in it.
struct GroupsOverlay: View {
    @Environment(Workbench.self) private var workbench

    var body: some View {
        NavigationStack(path: Binding(get: { workbench.openGroup.map { [$0] } ?? [] },
                                      set: { workbench.openGroup = $0.last })) {
            GroupsList()
                .navigationTitle("My groups")
                .toolbar { ToolbarItem(placement: .confirmationAction) { closeButton } }
                .navigationDestination(for: String.self) { id in
                    GroupPage(id: id).toolbar { ToolbarItem(placement: .confirmationAction) { closeButton } }
                }
        }
        .accessibilityIdentifier("groups")
    }

    private var closeButton: some View {
        Button("Close") { withAnimation(.snappy(duration: 0.25)) { workbench.overlay = nil } }
            .keyboardShortcut(.cancelAction)
            .accessibilityIdentifier("overlay-close")
    }
}

// MARK: one group

/// A group: who made it, its members and the owner's tools, its chat, and its gallery.
struct GroupPage: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    let id: String
    @State private var detail: GroupDetail?
    @State private var apps: [GroupApp] = []
    @State private var error: String?
    @State private var showMembers = false
    @State private var confirm: Confirm?

    enum Confirm { case delete, leave }

    var body: some View {
        Group {
            if let error {
                ContentUnavailableView("My groups", systemImage: "exclamationmark.triangle", description: Text(error))
            } else if let detail {
                page(detail)
            } else {
                ProgressView()
            }
        }
        .navigationTitle(detail?.group.name ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .task(id: "\(id)#\(workbench.groupsChanged)") { await load() }
    }

    private func load() async {
        do {
            detail = try await model.call { try await $0.group(id) }
            apps = (try? await model.call { try await $0.groupApps(id) }) ?? []
            error = nil
        } catch {
            self.error = groupSaid(error)
        }
    }

    @ViewBuilder private func page(_ d: GroupDetail) -> some View {
        let g = d.group
        List {
            Group {
                Section {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(g.name).font(.title2.weight(.semibold))
                        Text(verbatim: "\(madeBy(g)) · \(membersText(d.members.count))").foregroundStyle(.secondary)
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 8) {
                                Button("Members") { showMembers.toggle() }
                                if g.owned {
                                    Button("Invite…") { workbench.groupSheet = .invite(g) }
                                    Button("Rename…") { workbench.groupSheet = .rename(g) }
                                    Button("Delete group", role: .destructive) { confirm = .delete }
                                } else {
                                    Button("Leave", role: .destructive) { confirm = .leave }
                                }
                            }
                            .buttonStyle(.bordered).controlSize(.small)
                        }
                        .padding(.top, 4)
                    }
                    .padding(.vertical, 4)
                }
                if showMembers {
                    Section("Members") {
                        ForEach(d.members) { m in memberRow(g, m) }
                        ForEach(d.invites) { inv in inviteRow(g, inv) }
                    }
                }
                Section("Chat") {
                    Group {
                        if let chat = d.chat {
                            GroupChat(link: chat, ownerName: g.maker)
                        } else {
                            Text("This server keeps no shared data, so its groups have no chat.")
                                .foregroundStyle(.secondary).multilineTextAlignment(.center).padding(16)
                                .frame(maxWidth: .infinity, maxHeight: .infinity)
                        }
                    }
                    .frame(height: 380)
                    .listRowInsets(EdgeInsets())
                }
                Section {
                    if apps.isEmpty {
                        Text("No apps here yet. Share one of yours with Share an app…").foregroundStyle(.secondary)
                    }
                    ForEach(apps) { a in appRow(g, a) }
                } header: {
                    HStack {
                        Text("Gallery")
                        Spacer()
                        Button("Share an app…") { workbench.groupSheet = .pickApp(g) }
                            .textCase(nil).font(.subheadline)
                    }
                }
            }
            .themedRows()
        }
        .themedScreen()
        .confirmationDialog(confirm == .delete
                            ? String(localized: "Delete “\(g.name)”? Its members, invitations and gallery go. The apps stay in their owners’ libraries.")
                            : String(localized: "Leave “\(g.name)”? The apps you shared leave its gallery with you."),
                            isPresented: Binding(get: { confirm != nil }, set: { if !$0 { confirm = nil } }),
                            titleVisibility: .visible, presenting: confirm) { what in
            Button(what == .delete ? "Delete group" : "Leave", role: .destructive) { finish(what, g) }
            Button("Cancel", role: .cancel) {}
        }
    }

    @ViewBuilder private func memberRow(_ g: GroupSummary, _ m: GroupMember) -> some View {
        let name = m.name.isEmpty ? m.email : m.name
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(name)
                Text(verbatim: "\(m.email) · \(m.role == "owner" ? String(localized: "Owner") : String(localized: "Joined \(relative(m.joinedAt))"))")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            if g.owned && m.role != "owner" {
                Button("Remove", role: .destructive) {
                    act {
                        try await model.call { try await $0.removeFromGroup(g.id, user: m.id) }
                        model.show(String(localized: "\(name) is out of the group."))
                        workbench.groupsChanged += 1
                    }
                }
                .buttonStyle(.borderless)
            }
        }
    }

    @ViewBuilder private func inviteRow(_ g: GroupSummary, _ inv: GroupPendingInvite) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(inv.email).foregroundStyle(.secondary)
                Text(inv.external ? String(localized: "Invited by email \(relative(inv.sentAt))")
                                  : String(localized: "Invited \(relative(inv.sentAt))"))
                    .font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            if g.owned {
                Button("Take back") {
                    act {
                        try await model.call { try await $0.cancelGroupInvite(g.id, invite: inv.id) }
                        model.show(String(localized: "The invitation to \(inv.email) is taken back."))
                        workbench.groupsChanged += 1
                    }
                }
                .buttonStyle(.borderless)
            }
        }
    }

    @ViewBuilder private func appRow(_ g: GroupSummary, _ a: GroupApp) -> some View {
        HStack(spacing: 12) {
            GroupAppPicture(group: g.id, app: a).frame(width: 72)
            VStack(alignment: .leading, spacing: 2) {
                Text(a.title).font(.headline).lineLimit(1)
                Text(verbatim: "\(a.mine ? String(localized: "Shared by you") : String(localized: "By \(a.ownerName)")) · \(relative(a.sharedAt))")
                    .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                if !a.description.isEmpty {
                    Text(a.description).font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
                }
            }
            Spacer(minLength: 8)
            if a.mine || g.owned {
                Button("Take out") {
                    act {
                        try await model.call { try await $0.unshareFromGroup(g.id, owner: a.ownerId, app: a.appId) }
                        apps.removeAll { $0.id == a.id }
                        model.show(String(localized: "“\(a.title)” is out of the gallery."))
                    }
                }
                .buttonStyle(.borderless)
            }
        }
        .padding(.vertical, 2)
        .contentShape(Rectangle())
        .onTapGesture {
            act {
                let opened = try await model.openGroupApp(g.id, a)
                workbench.overlay = nil
                workbench.open(opened)
            }
        }
        .accessibilityAddTraits(.isButton)
    }

    private func finish(_ what: Confirm, _ g: GroupSummary) {
        act {
            if what == .delete {
                try await model.call { try await $0.deleteGroup(g.id) }
                model.show(String(localized: "“\(g.name)” is deleted."))
            } else {
                try await model.call { try await $0.removeFromGroup(g.id, user: "me") }
                model.show(String(localized: "You left “\(g.name)”."))
            }
            workbench.openGroup = nil
            workbench.groupsChanged += 1
        }
    }

    private func act(_ work: @escaping @MainActor () async throws -> Void) {
        Task {
            do { try await work() } catch { model.show(groupSaid(error)) }
        }
    }
}

/// The picture of an app of a group's gallery, asked for when its row comes into view.
private struct GroupAppPicture: View {
    @Environment(AppModel.self) private var model
    let group: String
    let app: GroupApp
    @State private var image: UIImage?

    var body: some View {
        AppPicture(title: app.title, image: image, cornerRadius: 8)
            .task(id: app.id) {
                let url = try? await model.call { try await $0.groupAppThumb(group, owner: app.ownerId, app: app.appId) }
                image = url.flatMap(Thumbnail.image(fromDataURL:))
            }
    }
}

// MARK: the chat

private struct GroupChatMessage: Identifiable {
    let key: String
    let text: String
    /// When it was written, in milliseconds.
    let at: Double
    let author: String
    let mine: Bool
    var id: String { key }
}

/// A group's chat (ui/js/data/group-chat.js on the desktop): the `messages` of the group's space,
/// through this account's data host (DataHost.swift). Who wrote what is the record's signer, named
/// from the space's members, which the server writes; a message carries only its text.
private struct GroupChat: View {
    @Environment(AppModel.self) private var model
    /// The group's space, `<owner pub>/<uid>`.
    let link: String
    let ownerName: String
    @State private var messages: [GroupChatMessage] = []
    @State private var names: [String: String] = [:]
    @State private var member = false
    @State private var state: String? = String(localized: "The chat is being set up…")
    @State private var draft = ""
    @State private var sending = false
    @State private var seq: Int?

    private var owner: String { link.firstIndex(of: "/").map { String(link[..<$0]) } ?? link }
    private var uid: String { link.firstIndex(of: "/").map { String(link[link.index(after: $0)...]) } ?? "" }

    private enum Row: Identifiable {
        case day(String)
        case message(GroupChatMessage, showName: Bool)

        var id: String {
            switch self {
            case .day(let d): "d" + d
            case .message(let m, _): m.key
            }
        }
    }

    /// The messages with a line for each day, and the writer's name where it changes.
    private var rows: [Row] {
        var out: [Row] = []
        var lastDay = ""
        var last: GroupChatMessage?
        for m in messages {
            let day = Self.dayLabel(m.at)
            if day != lastDay {
                lastDay = day
                last = nil
                out.append(.day(day))
            }
            let sameWriter = last.map { $0.author == m.author && m.at - $0.at < 5 * 60_000 } ?? false
            out.append(.message(m, showName: !sameWriter))
            last = m
        }
        return out
    }

    var body: some View {
        VStack(spacing: 0) {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(spacing: 4) {
                        ForEach(rows) { row in
                            switch row {
                            case .day(let day):
                                Text(day).font(.caption).foregroundStyle(.secondary).padding(.top, 8)
                            case .message(let m, let showName):
                                bubble(m, showName: showName)
                            }
                        }
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 8)
                }
                .onChange(of: messages.count) { _, _ in
                    guard let last = messages.last else { return }
                    withAnimation { proxy.scrollTo(last.key, anchor: .bottom) }
                }
            }
            if let state {
                Text(state).font(.footnote).foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 12).padding(.vertical, 4)
            }
            HStack(alignment: .bottom, spacing: 8) {
                TextField("Write a message…", text: $draft, axis: .vertical)
                    .lineLimit(1...5)
                    .textInputAutocapitalization(.sentences)
                    .textFieldStyle(.roundedBorder)
                    .disabled(!member)
                    .accessibilityIdentifier("group-chat-message")
                Button("Send") { send() }
                    .buttonStyle(.borderless)
                    .disabled(!member || sending || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityIdentifier("group-chat-send")
            }
            .padding(8)
        }
        .background(Color.secondary.opacity(0.08))
        .clipShape(RoundedRectangle(cornerRadius: 14))
        .task(id: link) {
            var namesAt = Date.distantPast
            while !Task.isCancelled {
                do {
                    if Date().timeIntervalSince(namesAt) > 30 {
                        namesAt = Date()
                        if let people = try? await DataHost.shared.people(model, owner: owner, uid: uid) {
                            names = Dictionary(people.members.map { ($0.pub, $0.name) }, uniquingKeysWith: { first, _ in first })
                        }
                    }
                    try await look()
                } catch {
                    let m = error.localizedDescription
                    state = m.contains("shares nothing yet") || m.contains("cannot be reached")
                        ? String(localized: "The chat is being set up…") : groupSaid(error)
                }
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }

    @ViewBuilder private func bubble(_ m: GroupChatMessage, showName: Bool) -> some View {
        HStack {
            if m.mine { Spacer(minLength: 40) }
            VStack(alignment: .trailing, spacing: 2) {
                VStack(alignment: .leading, spacing: 2) {
                    if showName {
                        Text(nameOf(m)).font(.caption.weight(.semibold)).foregroundStyle(Color.accentColor)
                    }
                    Text(m.text)
                }
                Text(verbatim: Date(timeIntervalSince1970: m.at / 1000).formatted(date: .omitted, time: .shortened))
                    .font(.caption2).foregroundStyle(.secondary)
            }
            .padding(.horizontal, 10).padding(.vertical, 6)
            .background(m.mine ? Color.accentColor.opacity(0.18) : Color(.systemBackground), in: RoundedRectangle(cornerRadius: 12))
            .frame(maxWidth: 300, alignment: m.mine ? .trailing : .leading)
            if !m.mine { Spacer(minLength: 40) }
        }
    }

    private func nameOf(_ m: GroupChatMessage) -> String {
        if m.mine { return String(localized: "You") }
        if m.author == owner || m.author == "owner" { return ownerName }
        return names[m.author] ?? String(localized: "Someone who left")
    }

    private func look() async throws {
        var args: [String: Any] = [:]
        if let seq { args["since"] = seq }
        guard let page = try await DataHost.shared.shared(model, owner: owner, uid: uid, method: "shared_list", args: args) as? [String: Any] else { return }
        if (page["unchanged"] as? NSNumber)?.boolValue == true { return }
        seq = (page["seq"] as? NSNumber)?.intValue ?? 0
        let role = page["role"] as? String ?? ""
        member = role == "member" || role == "owner"
        let records = ((page["collections"] as? [String: Any])?["messages"] as? [String: Any])?["records"] as? [[String: Any]] ?? []
        messages = records.compactMap { r -> GroupChatMessage? in
            guard let t = (r["value"] as? [String: Any])?["t"] as? String, !t.isEmpty else { return nil }
            return GroupChatMessage(key: r["key"] as? String ?? "", text: t, at: (r["at"] as? NSNumber)?.doubleValue ?? 0,
                                    author: r["author"] as? String ?? "", mine: (r["mine"] as? NSNumber)?.boolValue ?? false)
        }
        .sorted { ($0.at, $0.key) < ($1.at, $1.key) }
        state = !member ? String(localized: "You are being let into the chat; it opens in a moment.")
            : messages.isEmpty ? String(localized: "No messages yet. Say hello.") : nil
    }

    private func send() {
        let t = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty, member, !sending else { return }
        if let data = try? JSONSerialization.data(withJSONObject: ["t": t]), data.count > 3500 {
            state = String(localized: "That message is too long.")
            return
        }
        sending = true
        Task {
            defer { sending = false }
            do {
                _ = try await DataHost.shared.shared(model, owner: owner, uid: uid, method: "shared_op",
                                                     args: ["op": "add", "collection": "messages", "value": ["t": t]])
                draft = ""
                seq = nil
                try await look()
            } catch {
                state = groupSaid(error)
            }
        }
    }

    private static func dayLabel(_ ms: Double) -> String {
        let date = Date(timeIntervalSince1970: ms / 1000)
        if Calendar.current.isDateInToday(date) { return String(localized: "Today") }
        if Calendar.current.isDateInYesterday(date) { return String(localized: "Yesterday") }
        return date.formatted(date: .complete, time: .omitted)
    }
}

// MARK: invitations and requests (their own sheet, and the Inbox's)

/// The invitations waiting for you and the requests to join your groups, with their answers:
/// rows for a List.
struct GroupInboxRows: View {
    @Environment(AppModel.self) private var model
    let inbox: GroupInbox
    var onAnswered: () -> Void = {}

    var body: some View {
        ForEach(inbox.invitations) { i in
            GroupInboxRow(title: i.groupName,
                          line: groupText("%1$@ invited you · %2$@", i.sender, relative(i.sentAt)),
                          note: i.message, yes: String(localized: "Accept"), onAnswered: onAnswered) { answer in
                switch answer {
                case .yes:
                    _ = try await model.call { try await $0.answerInvitation(i.id, answer: "accept") }
                    return String(localized: "You are in “\(i.groupName)” now.")
                case .refuse:
                    _ = try await model.call { try await $0.answerInvitation(i.id, answer: "refuse") }
                    return String(localized: "Refused.")
                case .block:
                    _ = try await model.call { try await $0.answerInvitation(i.id, answer: "block") }
                    return String(localized: "\(i.sender) is blocked.")
                }
            }
        }
        ForEach(inbox.requests) { r in
            GroupInboxRow(title: r.sender,
                          line: groupText("%1$@ asks to join “%2$@” · %3$@", r.sender, r.groupName, relative(r.sentAt)),
                          note: r.note, yes: String(localized: "Let in"), onAnswered: onAnswered) { answer in
                switch answer {
                case .yes:
                    try await model.call { try await $0.answerJoinRequest(r.id, answer: "approve") }
                    return groupText("%1$@ is in “%2$@” now.", r.sender, r.groupName)
                case .refuse:
                    try await model.call { try await $0.answerJoinRequest(r.id, answer: "refuse") }
                    return String(localized: "Refused.")
                case .block:
                    try await model.call { try await $0.answerJoinRequest(r.id, answer: "block") }
                    return String(localized: "\(r.sender) is blocked.")
                }
            }
        }
    }
}

private enum GroupAnswer { case yes, refuse, block }

/// One invitation or request: who and what, and Block, Refuse and the yes; once answered, what came of it.
private struct GroupInboxRow: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    let title: String
    let line: String
    let note: String
    let yes: String
    let onAnswered: () -> Void
    /// Answers what came of it, to show in place of the buttons.
    let answer: @MainActor (GroupAnswer) async throws -> String
    @State private var done: String?
    @State private var busy = false
    @State private var blocking = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title).font(.headline)
            Text(line).font(.caption).foregroundStyle(.secondary)
            if !note.isEmpty { Text(note).font(.callout).foregroundStyle(.secondary) }
            if let done {
                Text(done).font(.footnote).foregroundStyle(.secondary)
            } else {
                HStack(spacing: 12) {
                    Button("Block", role: .destructive) { blocking = true }
                    Button("Refuse") { go(.refuse) }
                    Spacer()
                    Button(yes) { go(.yes) }
                }
                .buttonStyle(.bordered).controlSize(.small)
                .disabled(busy)
            }
        }
        .padding(.vertical, 2)
        .confirmationDialog("Block", isPresented: $blocking, titleVisibility: .visible) {
            Button("Block", role: .destructive) { go(.block) }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Refuse, and nothing from this person reaches you again: invitations, requests, apps. They are not told.")
        }
    }

    private func go(_ what: GroupAnswer) {
        busy = true
        Task {
            defer { busy = false }
            do {
                done = try await answer(what)
                workbench.groupsChanged += 1
                onAnswered()
            } catch {
                model.show(groupSaid(error))
            }
        }
    }
}

// MARK: the sheets

/// The Groups forms and lists, attached with the library's (`LibraryChrome`).
struct GroupsChrome: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench

    func body(content: Content) -> some View {
        @Bindable var workbench = workbench
        content
            .sheet(item: $workbench.groupSheet) { sheet in
                Group {
                    switch sheet {
                    case .new: GroupInviteSheet(group: nil)
                    case .invite(let g): GroupInviteSheet(group: g)
                    case .rename(let g): RenameGroupSheet(group: g)
                    case .join: JoinGroupSheet()
                    case .shareApp(let app): ShareToGroupSheet(app: app)
                    case .pickApp(let g): PickAppSheet(group: g)
                    case .invitations: GroupInvitationsSheet()
                    case .blocked: BlockedPeopleSheet()
                    case .outcomes(let group, let outcomes): InviteOutcomesSheet(group: group, outcomes: outcomes)
                    }
                }
                .themedApp()
                .environment(model)
                .environment(workbench)
            }
    }
}

/// New group (`group` nil) or Invite people to it.
private struct GroupInviteSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.dismiss) private var dismiss
    let group: GroupSummary?
    @State private var name = ""
    @State private var emails = ""
    @State private var message = ""
    @State private var error: String?
    @State private var busy = false

    private var list: [String] { groupAddresses(emails) }
    private var ready: Bool {
        !busy && list.count <= 20 && (group == nil ? !name.trimmingCharacters(in: .whitespaces).isEmpty : !list.isEmpty)
    }

    var body: some View {
        NavigationStack {
            List {
                Group {
                    Section {
                        Text("Invite people by their email address. Those who use this server find the invitation in their Inbox; the others get an email on how to join.")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                    if group == nil {
                        Section("Name") {
                            TextField("Book club", text: $name)
                                .onChange(of: name) { _, new in if new.count > 60 { name = String(new.prefix(60)) } }
                                .accessibilityIdentifier("group-name")
                        }
                    }
                    Section {
                        TextField("ann@example.com, bob@example.com", text: $emails, axis: .vertical)
                            .lineLimit(2...6)
                            .keyboardType(.emailAddress)
                            .textInputAutocapitalization(.never).autocorrectionDisabled()
                            .accessibilityIdentifier("group-emails")
                    } header: {
                        Text("Email addresses")
                    } footer: {
                        Text("Separate them with commas, spaces or new lines. At most 20 at a time.")
                    }
                    Section("Message to people without an account (optional)") {
                        TextField("Why they might like to join", text: $message, axis: .vertical)
                            .lineLimit(3...8)
                            .onChange(of: message) { _, new in if new.count > 1000 { message = String(new.prefix(1000)) } }
                    }
                    if let error {
                        Section { Text(error).foregroundStyle(.red).accessibilityIdentifier("group-error") }
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .navigationTitle(group.map { String(localized: "Invite people to “\($0.name)”") } ?? String(localized: "New group"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button(group == nil ? "Make the group" : "Invite") { go() }
                        .disabled(!ready)
                        .accessibilityIdentifier("group-go")
                }
            }
        }
        .presentationDetents([.large])
    }

    private func go() {
        busy = true
        error = nil
        let list = list, name = name, message = message
        Task {
            do {
                let made: GroupSummary
                let outcomes: [InviteOutcome]
                if let group {
                    outcomes = try await model.call { try await $0.inviteToGroup(group.id, emails: list, message: message) }
                    made = group
                } else {
                    let answer = try await model.call { try await $0.createGroup(name: name, emails: list, message: message) }
                    made = answer.0
                    outcomes = answer.1
                    model.show(String(localized: "“\(made.name)” is made."))
                }
                workbench.groupsChanged += 1
                workbench.groupSheet = outcomes.isEmpty ? nil : .outcomes(group: made.name, outcomes: outcomes)
                workbench.showGroups(made.id)
            } catch {
                self.error = groupSaid(error)
                busy = false
            }
        }
    }
}

/// What came of each address invited.
private struct InviteOutcomesSheet: View {
    @Environment(\.dismiss) private var dismiss
    let group: String
    let outcomes: [InviteOutcome]

    var body: some View {
        NavigationStack {
            List {
                Group {
                    ForEach(Array(outcomes.enumerated()), id: \.offset) { _, o in
                        let bad = ["invalid", "full", "not_emailed", "no_mail"].contains(o.outcome)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(o.email)
                            Text(Self.text(o.outcome)).font(.caption).foregroundStyle(bad ? Color.red : Color.secondary)
                        }
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .navigationTitle(String(localized: "Invitations to “\(group)”"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
    }

    private static func text(_ outcome: String) -> String {
        switch outcome {
        case "invited": String(localized: "The invitation is in their Inbox")
        case "emailed": String(localized: "Sent an email on how to join")
        case "waiting": String(localized: "The invitation waits for an account with this address")
        case "no_mail": String(localized: "This server sends no email: tell them yourself to sign up with this address")
        case "not_emailed": String(localized: "The email could not be sent (your daily limit?): tell them yourself to sign up with this address")
        case "member": String(localized: "Already in the group")
        case "already": String(localized: "Already invited")
        case "full": String(localized: "Not invited: too many invitations are waiting")
        case "yourself": String(localized: "That is you")
        default: String(localized: "Not an email address")
        }
    }
}

private struct RenameGroupSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.dismiss) private var dismiss
    let group: GroupSummary
    @State private var name: String
    @State private var error: String?
    @State private var busy = false

    init(group: GroupSummary) {
        self.group = group
        _name = State(initialValue: group.name)
    }

    var body: some View {
        NavigationStack {
            List {
                Group {
                    Section("Name") {
                        TextField("Name", text: $name)
                            .onChange(of: name) { _, new in if new.count > 60 { name = String(new.prefix(60)) } }
                    }
                    if let error {
                        Section { Text(error).foregroundStyle(.red) }
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .navigationTitle("Rename the group")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") { save() }
                        .disabled(busy || name.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }
        .presentationDetents([.medium])
    }

    private func save() {
        busy = true
        let name = name
        Task {
            do {
                let g = try await model.call { try await $0.renameGroup(group.id, name: name) }
                model.show(String(localized: "The group is called “\(g.name)” now."))
                workbench.groupsChanged += 1
                dismiss()
            } catch {
                self.error = groupSaid(error)
                busy = false
            }
        }
    }
}

private struct JoinGroupSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var owner = ""
    @State private var note = ""
    @State private var error: String?
    @State private var busy = false

    var body: some View {
        NavigationStack {
            List {
                Group {
                    Section {
                        Text("Ask whoever made it to let you in. If there is such a group, they see your request.")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                    Section("Name of the group") {
                        TextField("Name of the group", text: $name)
                            .onChange(of: name) { _, new in if new.count > 60 { name = String(new.prefix(60)) } }
                    }
                    Section("Email address of whoever made it") {
                        TextField("name@example.com", text: $owner)
                            .keyboardType(.emailAddress).textContentType(.emailAddress)
                            .textInputAutocapitalization(.never).autocorrectionDisabled()
                    }
                    Section("Note (optional)") {
                        TextField("Who you are", text: $note, axis: .vertical)
                            .lineLimit(2...5)
                            .onChange(of: note) { _, new in if new.count > 500 { note = String(new.prefix(500)) } }
                    }
                    if let error {
                        Section { Text(error).foregroundStyle(.red) }
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .navigationTitle("Join a group")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Ask to join") { ask() }
                        .disabled(busy || name.trimmingCharacters(in: .whitespaces).isEmpty || !looksLikeEmail(owner))
                }
            }
        }
        .presentationDetents([.large])
    }

    private func ask() {
        busy = true
        error = nil
        let name = name, owner = owner.trimmingCharacters(in: .whitespacesAndNewlines), note = note
        Task {
            do {
                try await model.call { try await $0.askToJoin(name: name, ownerEmail: owner, note: note) }
                model.show(String(localized: "Request sent. Once you are let in, the group is under Groups > My groups."))
                dismiss()
            } catch {
                self.error = groupSaid(error)
                busy = false
            }
        }
    }
}

/// Share this app with a group: one of yours.
private struct ShareToGroupSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.dismiss) private var dismiss
    let app: AppSummary
    @State private var groups: [GroupSummary]?
    @State private var picked: String?
    @State private var error: String?
    @State private var busy = false

    var body: some View {
        NavigationStack {
            List {
                Group {
                    ForEach(groups ?? []) { g in
                        Button { picked = g.id } label: {
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(g.name).foregroundStyle(.primary)
                                    Text(membersText(g.members)).font(.caption).foregroundStyle(.secondary)
                                }
                                Spacer()
                                if picked == g.id { Image(systemName: "checkmark").foregroundStyle(Color.accentColor) }
                            }
                        }
                        .accessibilityAddTraits(picked == g.id ? .isSelected : [])
                    }
                    if let error {
                        Section { Text(error).foregroundStyle(.red) }
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .overlay {
                if groups == nil && error == nil {
                    ProgressView()
                } else if groups?.isEmpty == true {
                    ContentUnavailableView("My groups", systemImage: "person.3",
                                           description: Text("You are not in any group yet: make one with Groups > New group…"))
                }
            }
            .navigationTitle(String(localized: "Share “\(app.title)” with a group"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Share") { share() }.disabled(picked == nil || busy)
                }
            }
        }
        .presentationDetents([.medium, .large])
        .task {
            do { groups = try await model.call { try await $0.groups() } }
            catch { self.error = groupSaid(error) }
        }
    }

    private func share() {
        guard let g = groups?.first(where: { $0.id == picked }) else { return }
        busy = true
        Task {
            do {
                try await model.call { try await $0.shareToGroup(g.id, app: app.id) }
                model.show(groupText("“%1$@” is in “%2$@” now.", app.title, g.name))
                workbench.groupsChanged += 1
                dismiss()
            } catch {
                self.error = groupSaid(error)
                busy = false
            }
        }
    }
}

/// Share one of your apps with this group, from its page.
private struct PickAppSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.dismiss) private var dismiss
    let group: GroupSummary
    @State private var busy = false

    private var mine: [AppSummary] {
        let own = model.apps.filter { $0.downloaded != true }
        return own.isEmpty ? model.apps : own
    }

    var body: some View {
        NavigationStack {
            List {
                Group {
                    ForEach(mine) { a in
                        Button { share(a) } label: {
                            HStack(spacing: 12) {
                                AppPicture(title: a.title, image: model.thumbs[a.id], cornerRadius: 6).frame(width: 56)
                                Text(a.title).foregroundStyle(.primary).lineLimit(2)
                            }
                        }
                        .disabled(busy)
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .overlay {
                if mine.isEmpty {
                    ContentUnavailableView("Share an app…", systemImage: "square.grid.2x2",
                                           description: Text("Your library has no apps to share yet."))
                }
            }
            .navigationTitle(String(localized: "Share which app with “\(group.name)”?"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
        }
        .presentationDetents([.large])
    }

    private func share(_ a: AppSummary) {
        busy = true
        Task {
            do {
                try await model.call { try await $0.shareToGroup(group.id, app: a.id) }
                model.show(groupText("“%1$@” is in “%2$@” now.", a.title, group.name))
                workbench.groupsChanged += 1
                dismiss()
            } catch {
                model.show(groupSaid(error))
                busy = false
            }
        }
    }
}

private struct GroupInvitationsSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var inbox: GroupInbox?
    @State private var error: String?

    var body: some View {
        NavigationStack {
            List {
                Group {
                    if let inbox { GroupInboxRows(inbox: inbox) }
                }
                .themedRows()
            }
            .themedScreen()
            .overlay {
                if let error {
                    ContentUnavailableView("Invitations and requests", systemImage: "exclamationmark.triangle", description: Text(error))
                } else if inbox == nil {
                    ProgressView()
                } else if inbox?.count == 0 {
                    ContentUnavailableView("Invitations and requests", systemImage: "tray", description: Text("Nothing waiting."))
                }
            }
            .navigationTitle("Invitations and requests")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        // Count again what is left for the message box (InboxWatch.swift).
        .onDisappear { InboxWatcher.shared.recount(model) }
        .task {
            do { inbox = try await model.call { try await $0.groupInbox() } }
            catch { self.error = groupSaid(error) }
        }
    }
}

private struct BlockedPeopleSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var people: [BlockedPerson]?
    @State private var error: String?

    var body: some View {
        NavigationStack {
            List {
                Group {
                    Section {
                        ForEach(people ?? []) { p in
                            let name = p.name.isEmpty ? p.email : p.name
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(name)
                                    Text(verbatim: "\(p.email) · \(String(localized: "Blocked \(relative(p.at))"))")
                                        .font(.caption).foregroundStyle(.secondary)
                                }
                                Spacer()
                                Button("Unblock") { unblock(p, name) }.buttonStyle(.borderless)
                            }
                        }
                    } footer: {
                        Text("Nothing from them reaches you: invitations, requests to join, apps. They are not told.")
                    }
                    if let error {
                        Section { Text(error).foregroundStyle(.red) }
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .overlay {
                if people == nil && error == nil {
                    ProgressView()
                } else if people?.isEmpty == true {
                    ContentUnavailableView("Blocked people", systemImage: "hand.raised", description: Text("You have not blocked anyone."))
                }
            }
            .navigationTitle("Blocked people")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .task {
            do { people = try await model.call { try await $0.blockedPeople() } }
            catch { self.error = groupSaid(error) }
        }
    }

    private func unblock(_ p: BlockedPerson, _ name: String) {
        Task {
            do {
                try await model.call { try await $0.unblock(p.id) }
                people?.removeAll { $0.id == p.id }
                model.show(String(localized: "\(name) is unblocked."))
            } catch {
                model.show(groupSaid(error))
            }
        }
    }
}
