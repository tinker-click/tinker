import SwiftUI

// /my-account (the desktop's View > My account…, ui/js/commands/my-account.js and account-rows.js): who is signed
// in, their credit and Add credit, what they used of the model, and their data: a copy of all of it, what was
// sent to the model, the privacy notice, error reports, and deleting their apps, their files or the whole account
// (the GDPR's rights of access, portability and erasure; App Review asks for account deletion in the app too).
// With the library on this device there is no account, and the copy is the library itself.

/// `GET /v1/account/usage` (server/src/account.rs): this month by model, the last seven days, and the months before.
struct Usage: Decodable {
    struct ModelUse: Decodable, Identifiable {
        let model: String
        let calls: Int
        let input: Int
        let output: Int
        let cost: String

        var id: String { model }
    }

    struct Period: Decodable {
        let calls: Int
        let cost: String
        let models: [ModelUse]
    }

    struct Month: Decodable {
        /// "2026-11".
        let month: String
        let cost: String
    }

    let calls: Int
    let cost: String
    let models: [ModelUse]
    /// A server older than the out-of-credit card does not say.
    var week: Period?
    var months: [Month]?

    var thisMonth: Period { Period(calls: calls, cost: cost, models: models) }
}

extension APIClient {
    /// What the person used of the model through the server; nil when it does not count it.
    func usage() async throws -> Usage? {
        let (data, status) = try await response("v1/account/usage", auth: true, allowMissing: true)
        if status != 200 || data.isEmpty { return nil }
        return try? decode(Usage.self, from: data)
    }

    /// All the server keeps about the person besides the library (JSON).
    func accountData() async throws -> Data {
        try await request("v1/account/data", auth: true)
    }

    /// The person's whole library, as a SQLite file.
    func accountLibrary() async throws -> Data {
        try await request("v1/account/library", auth: true)
    }

    /// Delete the account and all that is the person's on the server. `email` must be theirs, typed again.
    func deleteAccount(email: String) async throws {
        _ = try await request("v1/account", method: "DELETE", body: try json(["email": email]), auth: true)
    }
}

extension Role {
    /// The role's name, as the desktop's `role.*`.
    var label: String {
        switch self {
        case .administrator: String(localized: "Administrator")
        case .powerUser: String(localized: "Power user")
        case .verifiedUser: String(localized: "Verified user")
        case .user: String(localized: "User")
        case .guest: String(localized: "Guest")
        }
    }
}

/// The usage while it is asked for, when nothing is counted, and as it came.
enum UsageLoad {
    case loading, nothing
    case loaded(Usage)
}

/// A row of the account: a title and a line under it.
struct AccountRow: View {
    let title: String
    let detail: String

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
            if !detail.isEmpty { Text(detail).font(.caption).foregroundStyle(.secondary) }
        }
        .accessibilityElement(children: .combine)
    }
}

// MARK: the rows My account and the out-of-credit card share

/// The plan, and the credit with Add credit (the desktop's `creditRows`). Only when the App Store sells credit here.
struct CreditSection: View {
    @Environment(AppModel.self) private var model
    @State private var adding = false

    var body: some View {
        if let b = model.credit.billing, b.appleSells {
            Section("Credit") {
                LabeledContent("Plan", value: b.planLine)
                VStack(alignment: .leading, spacing: 2) {
                    LabeledContent("Credit", value: b.balance ?? "—")
                    if let parts = b.creditParts { Text(parts).font(.caption).foregroundStyle(.secondary) }
                }
                Button { adding = true } label: { Label("Add credit", systemImage: "plus.circle.fill") }
                    .accessibilityIdentifier("add-credit")
                    .sheet(isPresented: $adding) { AddCreditView().environment(model) }
            }
        }
    }
}

/// What the person used (the desktop's `usageRows`): this month by model and the months before, or the last
/// seven days by model (the out-of-credit card; this month's from a server too old to say).
struct UsageSection: View {
    enum Span { case month, week }

    let state: UsageLoad
    var span: Span = .month
    /// With the library on this device nothing is counted.
    var onServer = true

    private var label: String { span == .week ? String(localized: "Last 7 days") : String(localized: "This month") }

    var body: some View {
        Section {
            switch state {
            case .loading:
                AccountRow(title: label, detail: String(localized: "Counting…"))
            case .nothing:
                AccountRow(title: label, detail: onServer
                           ? String(localized: "This server does not count usage.")
                           : String(localized: "Nothing is counted with the library on this device. A model provider you set up yourself bills you directly."))
            case .loaded(let usage):
                let part = span == .week ? (usage.week ?? usage.thisMonth) : usage.thisMonth
                let title = span == .week && usage.week != nil ? label : String(localized: "This month")
                AccountRow(title: "\(title): \(part.cost)", detail: Self.calls(part.calls))
                ForEach(part.models) { m in
                    AccountRow(title: m.model, detail: Self.line(m))
                }
                if span == .month, let earlier = Self.earlier(usage) {
                    AccountRow(title: String(localized: "Earlier months"), detail: earlier)
                }
            }
        } header: {
            Text("Usage")
        } footer: {
            if case .loaded = state {
                Text("What went through the Tinker server. A model provider you set up yourself bills you directly.")
            }
        }
    }

    private static func calls(_ n: Int) -> String {
        n == 1 ? String(localized: "\(n) request") : String(localized: "\(n) requests")
    }

    /// "3 requests · 1,200 tokens in, 300 out · $0.02".
    private static func line(_ m: Usage.ModelUse) -> String {
        let tokens = String(localized: "\(m.input.formatted()) tokens in, \(m.output.formatted()) out")
        return [calls(m.calls), tokens, m.cost].joined(separator: " · ")
    }

    /// "October 2026: $1.20 · September 2026: $0.80", up to five months before this one.
    private static func earlier(_ usage: Usage) -> String? {
        let ym = DateFormatter()
        ym.locale = Locale(identifier: "en_US_POSIX")
        ym.timeZone = TimeZone(identifier: "UTC")
        ym.dateFormat = "yyyy-MM"
        let now = ym.string(from: Date())
        var months = usage.months ?? []
        if months.first?.month == now { months.removeFirst() }
        let shown = months.prefix(5).map { "\(monthName($0.month)): \($0.cost)" }
        return shown.isEmpty ? nil : shown.joined(separator: " · ")
    }

    /// "2026-11" as the month's name in the app's language.
    private static func monthName(_ ym: String) -> String {
        let parts = ym.split(separator: "-").compactMap { Int($0) }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC") ?? .current
        guard parts.count == 2, let date = calendar.date(from: DateComponents(year: parts[0], month: parts[1], day: 15)) else { return ym }
        let f = DateFormatter()
        f.locale = Locale(identifier: Bundle.main.preferredLocalizations.first ?? "en")
        f.timeZone = calendar.timeZone
        f.setLocalizedDateFormatFromTemplate("MMMMyyyy")
        return f.string(from: date)
    }
}

// MARK: /my-account

struct MyAccountView: View {
    @Environment(AppModel.self) private var model
    /// The same setting as Settings → Problems (`ErrorReports.enabled`).
    @AppStorage("errorReports") private var errorReports = true
    @State private var usage: UsageLoad = .loading
    @State private var files: (files: Int, folders: Int)?
    @State private var downloading = false
    @State private var warning: Warning?
    @State private var note: String?
    @State private var savingPicture = false

    /// The deletes, each asked first on a card of its own.
    private enum Warning: String, Identifiable {
        case apps, files, account
        var id: String { rawValue }
    }

    private var onServer: Bool { !model.onDevice }

    var body: some View {
        List {
            Group {
                Section("Account") {
                    if onServer, let user = model.user {
                        AccountRow(title: Self.who(user), detail: "\(user.accountRole.label) · \(model.serverURL)")
                        // The picture in the corner of the main screen; without one, the initials.
                        AvatarPicker(name: user.name, email: user.email, image: model.avatar, size: 48) { chosen in
                            Task { await changePicture(chosen) }
                        }
                        .disabled(savingPicture)
                    } else {
                        AccountRow(title: String(localized: "No account"),
                                   detail: String(localized: "The library is on this device. Nothing about you is kept on a server."))
                    }
                }
                if onServer { CreditSection() }
                UsageSection(state: usage, onServer: onServer)
                dataSection
                deleteSection
                if let note {
                    Section { Text(note).foregroundStyle(.red) }
                }
            }
            .themedRows()
        }
        .themedScreen()
        .navigationTitle("My account")
        .navigationBarTitleDisplayMode(.inline)
        .task { await model.credit.refresh(model) }
        .task { await loadUsage() }
        .task { files = try? await model.call { try await $0.fileCount() } }
        .sheet(item: $warning) { w in warningCard(w) }
    }

    /// "Ada · ada@example.com", once each.
    private static func who(_ user: AuthUser) -> String {
        var parts: [String] = []
        for p in [user.name, user.email] where !p.isEmpty && !parts.contains(p) { parts.append(p) }
        return parts.joined(separator: " · ")
    }

    /// Send the picture chosen, or with nil go back to the initials.
    private func changePicture(_ image: UIImage?) async {
        savingPicture = true
        note = nil
        defer { savingPicture = false }
        do {
            if let image { try await model.setAvatar(image) } else { try await model.removeAvatar() }
        } catch {
            note = String(localized: "Could not change the picture: \(describe(error))")
        }
    }

    private func loadUsage() async {
        guard onServer else { return usage = .nothing }
        if let found = try? await model.call({ try await $0.usage() }) {
            usage = .loaded(found)
        } else {
            usage = .nothing
        }
    }

    // MARK: your data

    private var dataSection: some View {
        Section {
            Button { Task { await download() } } label: {
                AccountRow(title: String(localized: "Download my data"),
                           detail: downloading ? String(localized: "Gathering your data…")
                           : onServer ? String(localized: "A ZIP with your whole library and everything the server keeps about you.")
                           : String(localized: "A ZIP with your whole library."))
            }
            .disabled(downloading)
            .accessibilityIdentifier("download-my-data")
            if model.config.role.usesTools {
                NavigationLink { PrivacyLogView() } label: {
                    AccountRow(title: String(localized: "Privacy log"),
                               detail: SlashCommands.find("/privacy-log").map { SlashCommands.about($0) } ?? "")
                }
            }
            Link(destination: privacyNoticeURL) {
                AccountRow(title: String(localized: "Privacy notice"), detail: String(localized: "What Tinker does with your data, and your rights."))
            }
            // A library on this device never reports: the switch shows off and cannot be changed.
            Toggle(isOn: onServer ? $errorReports : .constant(false)) {
                AccountRow(title: String(localized: "Send error reports"), detail: onServer
                           ? String(localized: "Error reports go to your server so its administrator can fix what went wrong: only the error, where it happened, the app's version and the system, never your apps or data.")
                           : String(localized: "A library on this device sends no error reports."))
            }
            .disabled(!onServer)
        } header: {
            Text("Your data")
        } footer: {
            Text("Under the GDPR you may see, take away and erase your data.")
        }
    }

    /// A ZIP of `account.json` and `library.sqlite`, as the desktop makes it, for the share sheet.
    private func download() async {
        downloading = true
        note = nil
        defer { downloading = false }
        do {
            let account: Data
            let library: Data
            if onServer {
                account = try await model.call { try await $0.accountData() }
                library = try await model.call { try await $0.accountLibrary() }
            } else {
                library = try await model.call { try await $0.exportLibrary() }
                account = try JSONSerialization.data(withJSONObject: ["note": "The library is on this device; nothing about you is kept on a server."],
                                                     options: [.prettyPrinted])
            }
            let zip = try StoredZip.make([("account.json", account), ("library.sqlite", library)])
            let day = Date().formatted(.iso8601.year().month().day())
            let url = FileManager.default.temporaryDirectory.appending(path: "tinker-my-data-\(day).zip")
            try zip.write(to: url)
            model.share(url)
        } catch {
            note = describe(error)
        }
    }

    // MARK: delete

    private var appsLine: String {
        let n = model.apps.count
        return n == 1 ? String(localized: "1 saved app") : String(localized: "\(n) saved apps")
    }

    private static func filesWord(_ n: Int) -> String { n == 1 ? String(localized: "\(n) file") : String(localized: "\(n) files") }
    private static func foldersWord(_ n: Int) -> String { n == 1 ? String(localized: "\(n) folder") : String(localized: "\(n) folders") }

    private var filesLine: String {
        guard let files else { return String(localized: "Counting…") }
        return "\(Self.filesWord(files.files)) · \(Self.foldersWord(files.folders))"
    }

    private var deleteSection: some View {
        Section("Delete") {
            Button(role: .destructive) { warning = .apps } label: {
                AccountRow(title: String(localized: "Delete all my apps"), detail: appsLine)
            }
            .disabled(model.apps.isEmpty)
            .accessibilityIdentifier("delete-all-apps")
            Button(role: .destructive) { warning = .files } label: {
                AccountRow(title: String(localized: "Delete all my files"), detail: filesLine)
            }
            .disabled(files.map { $0.files + $0.folders == 0 } ?? true)
            .accessibilityIdentifier("delete-all-my-files")
            if onServer {
                Button(role: .destructive) { warning = .account } label: {
                    AccountRow(title: String(localized: "Delete my account"),
                               detail: String(localized: "Your account and everything that is yours on the server, for good."))
                }
                .accessibilityIdentifier("delete-account")
            }
        }
    }

    @ViewBuilder
    private func warningCard(_ w: Warning) -> some View {
        switch w {
        case .apps:
            DeleteWarning(title: String(localized: "Delete everything?"),
                          message: String(localized: "This will permanently delete all \(model.apps.count) saved apps. They cannot be recovered. They are gone forever, with no undo and no trash. Your prompt history is kept."),
                          yes: String(localized: "Delete forever")) { _ in
                try await model.call { try await $0.call("clear_apps", []) }
                await model.refresh()
            }
        case .files:
            let n = files ?? (files: 0, folders: 0)
            DeleteWarning(title: String(localized: "Delete all your files?"),
                          message: String(localized: "This will permanently delete \(Self.filesWord(n.files)) and \(Self.foldersWord(n.folders)), including every file you added in /files or dropped on the message box. They cannot be recovered. They are gone forever, with no undo and no trash. Apps that use these files will no longer find them."),
                          ack: String(localized: "I understand my files will be deleted forever"),
                          yes: String(localized: "Delete forever")) { _ in
                files = try await model.call { try await $0.deleteEveryFile() }
            }
        case .account:
            let email = model.user?.email ?? ""
            DeleteWarning(title: String(localized: "Delete your account?"),
                          message: String(localized: "This permanently deletes the account \(email) and everything that is yours on the server: apps, files, published pages, groups and sign-ins. Unspent credit is lost. It cannot be undone. Records of what you paid and used are kept for accounting."),
                          email: email,
                          yes: String(localized: "Delete account")) { typed in
                try await model.call { try await $0.deleteAccount(email: typed) }
                // Signed out as /tinker-logout does; the sign-in screen says why.
                await model.signOut()
                model.signedOutNote = String(localized: "Your account was deleted.")
            }
        }
    }
}

/// A delete, asked on a card of its own: Cancel is the way back, and the button stays off until the box is
/// ticked (`ack`) or the email typed again (`email`). Refusals (the only administrator, a plan that still
/// renews) are said on the card.
private struct DeleteWarning: View {
    let title: String
    let message: String
    var ack: String?
    var email: String?
    let yes: String
    let run: (String) async throws -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var understood = false
    @State private var typed = ""
    @State private var working = false
    @State private var error: String?

    init(title: String, message: String, ack: String? = nil, email: String? = nil, yes: String,
         run: @escaping (String) async throws -> Void) {
        self.title = title
        self.message = message
        self.ack = ack
        self.email = email
        self.yes = yes
        self.run = run
    }

    private var ready: Bool {
        guard !working, ack == nil || understood else { return false }
        guard let email else { return true }
        return !email.isEmpty && typed.trimmingCharacters(in: .whitespaces).lowercased() == email.lowercased()
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Label {
                        Text(message)
                    } icon: {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                    }
                    if let ack { Toggle(ack, isOn: $understood) }
                    if email != nil {
                        TextField("Type your email address to confirm", text: $typed)
                            .keyboardType(.emailAddress)
                            .textContentType(.emailAddress)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                    }
                }
                if let error {
                    Section { Text(error).foregroundStyle(.red) }
                }
                Section {
                    Button(yes, role: .destructive) { Task { await go() } }
                        .disabled(!ready)
                        .accessibilityIdentifier("confirm-delete")
                }
            }
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
            }
        }
        .interactiveDismissDisabled(working)
    }

    private func go() async {
        working = true
        error = nil
        do {
            try await run(typed.trimmingCharacters(in: .whitespaces))
            working = false
            dismiss()
        } catch {
            self.error = describe(error)
            working = false
        }
    }
}

// MARK: out of credit

/// The card that opens when a model call is refused for want of credit (the desktop's `outOfCreditCard`): the
/// credit with Add credit, and what was used over the last week.
struct OutOfCreditView: View {
    @Environment(AppModel.self) private var model
    let close: () -> Void
    @State private var usage: UsageLoad = .loading

    var body: some View {
        List {
            Group {
                Section {
                    Text("Sorry for the interruption. Please add some credit and you can carry on right where you left off. Here is what you used over the last week.")
                }
                CreditSection()
                UsageSection(state: usage, span: .week)
            }
            .themedRows()
        }
        .themedScreen()
        .navigationTitle("Your credit has run out")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) { Button("Close") { close() } }
        }
        .task {
            if let found = try? await model.call({ try await $0.usage() }) {
                usage = .loaded(found)
            } else {
                usage = .nothing
            }
        }
    }
}

// MARK: the ZIP

/// A ZIP whose files are stored as they are (no compression): enough for a copy of someone's data, and no
/// library needed. A SQLite library does not shrink much anyway.
enum StoredZip {
    struct TooLarge: LocalizedError {
        var errorDescription: String? { String(localized: "The data is too large for one file.") }
    }

    static func make(_ files: [(name: String, data: Data)]) throws -> Data {
        var out = Data()
        var central = Data()
        let (time, date) = dosTime(Date())
        for f in files {
            let name = Data(f.name.utf8)
            guard f.data.count < Int(UInt32.max), out.count < Int(UInt32.max) - f.data.count - 1024 else { throw TooLarge() }
            let crc = crc32(f.data)
            let size = UInt32(f.data.count)
            let offset = UInt32(out.count)
            // The local header: version 2.0, UTF-8 names, stored.
            put32(&out, 0x0403_4b50)
            put16(&out, 20); put16(&out, 0x0800); put16(&out, 0)
            put16(&out, time); put16(&out, date)
            put32(&out, crc); put32(&out, size); put32(&out, size)
            put16(&out, UInt16(name.count)); put16(&out, 0)
            out.append(name)
            out.append(f.data)
            // Its entry in the central directory.
            put32(&central, 0x0201_4b50)
            put16(&central, 20); put16(&central, 20); put16(&central, 0x0800); put16(&central, 0)
            put16(&central, time); put16(&central, date)
            put32(&central, crc); put32(&central, size); put32(&central, size)
            put16(&central, UInt16(name.count)); put16(&central, 0); put16(&central, 0)
            put16(&central, 0); put16(&central, 0); put32(&central, 0)
            put32(&central, offset)
            central.append(name)
        }
        let start = UInt32(out.count)
        out.append(central)
        // The end of the central directory.
        put32(&out, 0x0605_4b50)
        put16(&out, 0); put16(&out, 0)
        put16(&out, UInt16(files.count)); put16(&out, UInt16(files.count))
        put32(&out, UInt32(central.count)); put32(&out, start)
        put16(&out, 0)
        return out
    }

    private static func put16(_ d: inout Data, _ v: UInt16) {
        d.append(UInt8(v & 0xff))
        d.append(UInt8(v >> 8))
    }

    private static func put32(_ d: inout Data, _ v: UInt32) {
        put16(&d, UInt16(v & 0xffff))
        put16(&d, UInt16(v >> 16))
    }

    /// The local time as MS-DOS has it (two seconds apart, from 1980).
    private static func dosTime(_ now: Date) -> (UInt16, UInt16) {
        let c = Calendar.current.dateComponents([.year, .month, .day, .hour, .minute, .second], from: now)
        let year = max((c.year ?? 1980) - 1980, 0)
        let time = UInt16((c.hour ?? 0) << 11 | (c.minute ?? 0) << 5 | (c.second ?? 0) / 2)
        let date = UInt16(year << 9 | (c.month ?? 1) << 5 | (c.day ?? 1))
        return (time, date)
    }

    private static let table: [UInt32] = (0..<256).map { i -> UInt32 in
        var c = UInt32(i)
        for _ in 0..<8 { c = c & 1 != 0 ? 0xEDB8_8320 ^ (c >> 1) : c >> 1 }
        return c
    }

    static func crc32(_ data: Data) -> UInt32 {
        var c: UInt32 = 0xFFFF_FFFF
        data.withUnsafeBytes { (buf: UnsafeRawBufferPointer) in
            for b in buf { c = table[Int((c ^ UInt32(b)) & 0xff)] ^ (c >> 8) }
        }
        return c ^ 0xFFFF_FFFF
    }
}
