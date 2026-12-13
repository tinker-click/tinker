import SwiftUI
import UniformTypeIdentifiers

// The desktop's connectors on iPhone and iPad (`/connectors`; ffi/src/connectors.rs): SQLite,
// Postgres and SQL Server databases, email (IMAP and SMTP) and an organization's plugins
// (`connector.toml`). Their settings are kept in the library as the desktop keeps them (so they
// follow the account), secrets sealed by the vault (Security.swift). A database's privacy setting
// decides what the model sees of its data (ffi/src/privacy.rs); `/privacy-log` shows what was sent.

@MainActor
@Observable
final class ConnectorStore {
    struct State {
        let id: String
        var enabled: Bool?
        var values: [StoredValue]
        /// The manifest hash a plugin was approved for.
        var approval: String?
    }

    private(set) var infos: [ConnectorInfo] = []
    private(set) var states: [String: State] = [:]
    /// What was wrong with the files in the plugins folder that are not plugins.
    private(set) var pluginProblems: [String] = []

    /// Where plugins are kept: a folder each, holding its `connector.toml`.
    static var pluginsFolder: URL { URL.applicationSupportDirectory.appending(path: "Connectors", directoryHint: .isDirectory) }

    init() { setUp() }

    /// The folders the SQLite connector uses, and the plugins there are.
    func setUp() {
        // Paths in the settings start in Documents (Files > On My iPhone > Tinker);
        // "Create database" writes to the Databases folder.
        connectorsSetFolders(home: URL.documentsDirectory.path(percentEncoded: false), created: Databases.folder.path(percentEncoded: false))
        try? FileManager.default.createDirectory(at: Self.pluginsFolder, withIntermediateDirectories: true)
        pluginProblems = pluginsScan(folder: Self.pluginsFolder.path(percentEncoded: false))
        infos = connectorList()
    }

    // MARK: the library's rows

    func states(_ model: AppModel) async throws -> [State] {
        let list = try await model.call { try await $0.rpcJSON("connector_states", []) } as? [[String: Any]] ?? []
        return list.compactMap { s in
            guard let id = s["id"] as? String else { return nil }
            let rows = (s["values"] as? [[Any]] ?? []).compactMap { r -> StoredValue? in
                guard r.count == 3, let k = r[0] as? String, let v = r[1] as? String else { return nil }
                return StoredValue(key: k, value: v, secret: (r[2] as? Bool) ?? ((r[2] as? Int) == 1))
            }
            return State(id: id, enabled: s["enabled"] as? Bool, values: rows, approval: s["approval"] as? String)
        }
    }

    func load(_ model: AppModel) async {
        setUp()
        guard let list = try? await states(model) else { return }
        states = Dictionary(list.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
    }

    func clear() { states = [:] }

    func write(_ model: AppModel, id: String, rows: [StoredValue]) async throws {
        let raw: [[Any]] = rows.map { [$0.key, $0.value, $0.secret] }
        _ = try await model.call { try await $0.rpcJSON("set_connector_values", [id, raw]) }
    }

    // MARK: what a connector is now

    func info(_ id: String) -> ConnectorInfo? { infos.first { $0.id == id } }

    /// The connector that has `tool`.
    func owner(of tool: String) -> ConnectorInfo? { infos.first { i in i.tools.contains { $0.name == tool } } }

    func approved(_ info: ConnectorInfo) -> Bool { info.plugin.map { states[info.id]?.approval == $0.hash } ?? true }

    func decoded(_ id: String, key: String?) -> Result<DecodedValues, Error> {
        Result { try connectorDecode(id: id, stored: states[id]?.values ?? [], key: key) }
    }

    /// The SQLite connector's database files (the desktop's `configured_paths`): those its settings
    /// name, and the ones made in the app (Create database, a turn's spreadsheets).
    func sqlitePaths(key: String?) -> [String] {
        var named: [String] = []
        if case .success(let d) = decoded("sqlite", key: key),
           let values = (try? JSONSerialization.jsonObject(with: Data(d.values.utf8))) as? [String: String] {
            named = (values["paths"] ?? "").split(separator: ";").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        }
        let made = [Databases.folder, Databases.attachedFolder].flatMap { dir in
            ((try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)) ?? [])
                .filter { $0.pathExtension.lowercased() == "sqlite" }.map { $0.path(percentEncoded: false) }
        }
        return named + made.filter { !named.contains($0) }
    }

    /// The settings a ready connector is used with (JSON); nil while it is off, not set up, or locked.
    func values(_ id: String, key: String?) -> String? {
        guard let info = info(id), states[id]?.enabled == true, approved(info),
              case .success(let d) = decoded(id, key: key), d.missing.isEmpty else { return nil }
        guard id == "sqlite" else { return d.values }
        // The databases made in the app (Create database, a turn's spreadsheets) are the SQLite connector's too.
        var values = (try? JSONSerialization.jsonObject(with: Data(d.values.utf8))) as? [String: String] ?? [:]
        let made = [Databases.folder, Databases.attachedFolder].flatMap { dir in
            ((try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)) ?? [])
                .filter { $0.pathExtension.lowercased() == "sqlite" }.map { $0.path(percentEncoded: false) }
        }
        values["paths"] = ([values["paths"] ?? ""] + made).filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }.joined(separator: "; ")
        return (try? JSONSerialization.data(withJSONObject: values)).map { String(decoding: $0, as: UTF8.self) } ?? d.values
    }

    /// Whether the full SQLite connector is set up (then it answers the `sqlite_*` tools).
    func sqliteReady(key: String?) -> Bool { values("sqlite", key: key) != nil }

    /// Privacy is on for a database the model can use.
    func privacyOn(key: String?) -> Bool {
        privacyConnectors().contains { id in values(id, key: key).map { privacyMode(values: $0) != "off" } ?? false }
    }

    /// The tools of the ready connectors for a request, less the ones turned off, and their lines
    /// for the system prompt (the others say how to set them up).
    func forRequest(off: [String], key: String?) -> (tools: [ConnectorTool], notes: String) {
        var tools: [ConnectorTool] = []
        var notes = ""
        for info in infos {
            guard let values = values(info.id, key: key) else {
                notes += connectorNotSetUpLine(id: info.id)
                continue
            }
            notes += connectorPromptLine(id: info.id, values: values)
            tools += info.tools.filter { !off.contains($0.name) }.map {
                ConnectorTool(name: $0.name, description: $0.description, schema: $0.schema)
            }
        }
        return (tools, notes)
    }

    /// What `tinker.connectors()` lists for them: never any values.
    func summary(key: String?) -> [[String: Any]] {
        infos.map { info in
            ["id": info.id, "name": info.name, "ready": values(info.id, key: key) != nil,
             "tools": info.tools.map { ["name": $0.name, "description": $0.description,
                                        "schema": (try? JSONSerialization.jsonObject(with: Data($0.schema.utf8))) ?? [:]] }]
        }
    }

    // MARK: changes

    /// Save what the form gave: a blank secret keeps the stored one.
    func save(_ model: AppModel, id: String, input: [String: String], enabled: Bool) async throws {
        let current = (try? decoded(id, key: model.vault.key).get())?.values ?? "{}"
        let json = String(decoding: try JSONSerialization.data(withJSONObject: input), as: UTF8.self)
        let rows = try connectorEncode(id: id, input: json, current: current, key: model.vault.key)
        try await write(model, id: id, rows: rows)
        _ = try await model.call { try await $0.rpcJSON("set_connector_enabled", [id, enabled]) }
        await load(model)
    }

    func setEnabled(_ model: AppModel, id: String, _ on: Bool) async {
        _ = try? await model.call { try await $0.rpcJSON("set_connector_enabled", [id, on]) }
        await load(model)
    }

    func remove(_ model: AppModel, id: String) async {
        _ = try? await model.call { try await $0.rpcJSON("delete_connector", [id]) }
        await load(model)
    }

    func approve(_ model: AppModel, id: String, hash: String) async {
        _ = try? await model.call { try await $0.rpcJSON("set_plugin_approval", [id, hash]) }
        await load(model)
    }

    /// Add a plugin from a `connector.toml` picked in Files: it goes in a folder of its own.
    func addPlugin(_ model: AppModel, from url: URL) async throws {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let data = try Data(contentsOf: url)
        guard data.count <= 128 * 1024 else { throw APIError.server(String(localized: "That file is too large to be a connector.")) }
        let name = url.deletingPathExtension().lastPathComponent == "connector"
            ? url.deletingLastPathComponent().lastPathComponent : url.deletingPathExtension().lastPathComponent
        let folder = Self.pluginsFolder.appending(path: name.isEmpty ? UUID().uuidString : name, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try data.write(to: folder.appending(path: "connector.toml"))
        await load(model)
        if let problem = pluginProblems.first(where: { $0.contains(folder.lastPathComponent) }) {
            try? FileManager.default.removeItem(at: folder)
            setUp()
            throw APIError.server(problem)
        }
    }

    /// Take a plugin away: its file and its saved settings.
    func removePlugin(_ model: AppModel, _ info: ConnectorInfo) async {
        if let path = info.plugin?.path {
            let file = URL(filePath: path)
            try? FileManager.default.removeItem(at: file.lastPathComponent == "connector.toml" ? file.deletingLastPathComponent() : file)
        }
        await remove(model, id: info.id)
    }
}

// MARK: running the tools

extension StageSession {
    func isDataTool(_ name: String) -> Bool {
        model.data.owner(of: name) != nil && (!isSqliteTool(name: name) || model.data.sqliteReady(key: model.vault.key))
    }

    /// Run a connector's tool for the model or an app. Reads ask once a session, changes once a
    /// session for each tool, and sending something asks every time with what is sent. With a
    /// database's privacy on, the model gets its answer masked (apps get the real data).
    func runDataTool(_ name: String, _ args: [String: Any], fromModel: Bool) async throws -> Any? {
        let data = model.data
        guard let info = data.owner(of: name), let tool = info.tools.first(where: { $0.name == name }) else {
            throw APIError.server("Unknown tool “\(name)”.")
        }
        if model.vault.locked { throw APIError.server(String(localized: "The vault is locked. Unlock it in \(SlashCommands.slash)security.")) }
        guard let values = data.values(info.id, key: model.vault.key) else {
            throw APIError.server("The \(info.name) connector is not set up. Ask the user to set it up in \(SlashCommands.slash)connectors.")
        }
        var input = String(decoding: try JSONSerialization.data(withJSONObject: args), as: UTF8.self)
        let database = privacyConnectors().contains(info.id)
        // A placeholder the model saw stands for a real value here.
        if database { input = try model.privacy.detokenize(args: input) }
        if !connectorNeedsNoApproval(id: info.id, tool: name, values: values, args: input) {
            let key = switch tool.access {
            case "read": "connector:\(info.id):read"
            case "change": "connector:\(name)"
            default: "connector:\(name):\(UUID().uuidString)"
            }
            guard await model.approve(tool.title.isEmpty ? name : tool.title,
                                      detail: connectorDescribe(id: info.id, tool: name, args: input),
                                      longerLabel: tool.access == "send" ? "" : String(localized: "Allow this session"),
                                      key: key, session: self, fromModel: fromModel) else {
                throw APIError.server("The user denied this.")
            }
        }
        var out = try await connectorCall(id: info.id, tool: name, values: values, args: input)
        if fromModel && database {
            out = try await model.privacy.modelResult(connector: info.id, tool: name, values: values, args: input, value: out)
        }
        return (try? JSONSerialization.jsonObject(with: Data(out.utf8), options: [.fragmentsAllowed])) ?? out
    }
}

extension AppModel {
    /// Text going to a model elsewhere while a database's privacy is on goes through the
    /// scrubber, and into the privacy log (`kind`: `request`, `tool`, `app`, `chat` or `name`).
    /// `clarifier`: the prompt clarifier sees it too, so a clarifier elsewhere has it scrubbed
    /// even when the model runs on this device (as the desktop's turn, `guards_endpoint`).
    func guarded(_ text: String, kind: String, source: String, settings: ModelSettings, clarifier: Bool = false) throws -> String {
        let model = guards(settings)
        // Worked out every time, so the clarifier's questions are logged as they should be (`clarifierGuarded`).
        let toClarifier = clarifierGuarded
        guard model || (clarifier && toClarifier) else { return text }
        let masked = try privacy.scrub(text: text)
        if model {
            privacy.record(task: 0, kind: kind, source: source, model: "\(settings.provider)/\(settings.model)", text: masked)
        }
        return masked
    }

    /// Does text for this model go through the scrubber (a database's privacy on, the model elsewhere)?
    func guards(_ settings: ModelSettings) -> Bool {
        data.privacyOn(key: vault.key)
            && privacyIsRemote(baseUrl: settings.baseUrl.isEmpty ? (config.info(settings.provider)?.defaultBaseUrl ?? "") : settings.baseUrl)
    }

    /// Does text for the prompt clarifier go through the scrubber (a database's privacy on, the clarifier elsewhere)?
    /// The engine is told each time, so its questions then go in the privacy log too (as on the desktop):
    /// work this out before every question to the clarifier.
    var clarifierGuarded: Bool {
        let on = clarifier.map { data.privacyOn(key: vault.key) && privacyIsRemote(baseUrl: $0.endpoint()) } ?? false
        privacy.setClarifierGuarded(on: on)
        return on
    }

    /// `text` as the prompt clarifier may see it: scrubbed when it is guarded, nil when it
    /// can't be (then the clarifier is not asked).
    func forClarifier(_ text: String) -> String? {
        clarifierGuarded ? try? privacy.scrub(text: text) : text
    }

    /// What the model wrote, its placeholders back to the real values (for the screen only).
    /// Text with no placeholder, or a device that never made one, comes back as it is.
    func revealed(_ text: String) -> String {
        privacy.reverse(text: text)
    }

    /// For an app page the model wrote placeholders into: the script that shows their real
    /// values on screen (`reveal.js`); the page as kept keeps the placeholders.
    func revealScript(_ html: String) -> String? {
        privacy.revealScript(html: html)
    }
}

// MARK: the screens

/// The connectors' rows in `/connectors`.
struct DataConnectorsSection: View {
    @Environment(AppModel.self) private var model
    @State private var addingPlugin = false
    @State private var error: String?

    var body: some View {
        let data = model.data
        Section {
            if model.vault.locked {
                NavigationLink { SecurityView() } label: {
                    Label("The vault is locked: unlock it to use the connectors", systemImage: "lock.fill").foregroundStyle(.orange)
                }
            }
            ForEach(data.infos, id: \.id) { info in
                NavigationLink { ConnectorForm(id: info.id) } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(info.name).font(.headline)
                        Text(status(info)).font(.caption).foregroundStyle(.secondary)
                    }
                }
                .accessibilityIdentifier("connector-\(info.id)")
            }
            Button { addingPlugin = true } label: { Label("Add a plugin…", systemImage: "puzzlepiece.extension") }
            if let error { Text(error).font(.caption).foregroundStyle(.red) }
            ForEach(data.pluginProblems, id: \.self) { Text($0).font(.caption).foregroundStyle(.red) }
            NavigationLink { PrivacyLogView() } label: { Label("Privacy log", systemImage: "eye.slash") }
        } header: {
            Text("Databases, email and plugins")
        } footer: {
            Text("Their settings are kept in your library, passwords sealed by the vault (\(SlashCommands.slash)security). A plugin is a connector.toml file your organization gives you.")
        }
        .fileImporter(isPresented: $addingPlugin, allowedContentTypes: [UTType(filenameExtension: "toml") ?? .plainText, .plainText, .data]) { result in
            guard case .success(let url) = result else { return }
            Task {
                do { try await data.addPlugin(model, from: url); error = nil } catch { self.error = describe(error) }
            }
        }
    }

    private func status(_ info: ConnectorInfo) -> String {
        let data = model.data
        if !data.approved(info) { return String(localized: "Needs your approval") }
        guard let state = data.states[info.id], let on = state.enabled else { return String(localized: "Not set up") }
        if !on { return String(localized: "Off") }
        if data.values(info.id, key: model.vault.key) == nil { return String(localized: "Needs attention") }
        let mode = privacyConnectors().contains(info.id) ? data.values(info.id, key: model.vault.key).map { privacyMode(values: $0) } : nil
        return mode.map { $0 == "off" ? String(localized: "On") : String(localized: "On, privacy: \($0)") } ?? String(localized: "On")
    }
}

/// One connector's settings, its approval (a plugin), Test and Remove.
private struct ConnectorForm: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let id: String
    @State private var input: [String: String] = [:]
    @State private var enabled = true
    @State private var working = false
    @State private var message: String?
    @State private var failed = false
    @State private var unreadable: [String] = []

    var body: some View {
        let data = model.data
        if let info = data.info(id) {
            Form {
                Group {
                    Section { Text(info.description).font(.callout) }
                    if let plugin = info.plugin, !data.approved(info) {
                        Section {
                            LabeledContent("Publisher", value: plugin.publisher)
                            LabeledContent("Version", value: plugin.version)
                            LabeledContent("May call", value: plugin.hosts.joined(separator: ", "))
                            ForEach(info.tools, id: \.name) { t in
                                Text("\(t.name) (\(t.access))").font(.caption.monospaced())
                            }
                            Button("Approve this plugin") { Task { await data.approve(model, id: id, hash: plugin.hash) } }
                        } header: {
                            Text("Approve it first")
                        } footer: {
                            Text("A plugin calls only the hosts it lists. A changed file has to be approved again.")
                        }
                    } else {
                        if model.vault.locked {
                            Section { Text("The vault is locked. Unlock it in \(SlashCommands.slash)security to see and change these settings.").foregroundStyle(.orange) }
                        }
                        if !unreadable.isEmpty {
                            Section {
                                Text("\(unreadable.joined(separator: ", ")) was saved on another device and can't be opened here. Enter it again, or set a password in \(SlashCommands.slash)security on both devices so they share their secrets.")
                                    .font(.callout).foregroundStyle(.orange)
                            }
                        }
                        Section {
                            Toggle("On", isOn: $enabled)
                            ForEach(info.fields, id: \.key) { f in field(f) }
                        }
                        if let message {
                            Section { Text(message).foregroundStyle(failed ? .red : .green).font(.callout).accessibilityIdentifier("connector-message") }
                        }
                        Section {
                            Button("Save") { save() }.disabled(working || model.vault.locked).accessibilityIdentifier("connector-save")
                            Button("Test the connection") { test() }.disabled(working || data.states[id] == nil)
                        }
                        if data.states[id] != nil || info.plugin != nil {
                            Section {
                                Button(info.plugin == nil ? "Forget these settings" : "Remove this plugin", role: .destructive) {
                                    Task {
                                        if info.plugin != nil { await data.removePlugin(model, info) } else { await data.remove(model, id: id) }
                                        dismiss()
                                    }
                                }
                            }
                        }
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .navigationTitle(info.name)
            .navigationBarTitleDisplayMode(.inline)
            .onAppear { fill(info) }
        }
    }

    private func fill(_ info: ConnectorInfo) {
        enabled = model.data.states[id]?.enabled ?? true
        let decoded = try? model.data.decoded(id, key: model.vault.key).get()
        unreadable = decoded?.unreadable ?? []
        let values = decoded.flatMap { try? JSONSerialization.jsonObject(with: Data($0.values.utf8)) as? [String: String] } ?? [:]
        for f in info.fields {
            // Secrets are never shown: an empty one keeps what is stored.
            input[f.key] = f.kind == "password" ? "" : (values[f.key] ?? f.defaultValue)
        }
    }

    @ViewBuilder
    private func field(_ f: ConnectorField) -> some View {
        let binding = Binding(get: { input[f.key] ?? "" }, set: { input[f.key] = $0 })
        VStack(alignment: .leading, spacing: 4) {
            // A text field's own label is hidden behind its placeholder in a form: say what it is above it.
            if f.kind != "bool" && f.kind != "select" {
                Text(f.label + (f.required ? " *" : "")).font(.subheadline.weight(.medium))
            }
            switch f.kind {
            case "password":
                SecureField(f.label, text: binding,
                            prompt: model.data.states[id]?.values.contains { $0.key == f.key } == true ? Text("Leave empty to keep the stored one") : nil)
            case "bool":
                Toggle(f.label, isOn: Binding(get: { binding.wrappedValue == "true" }, set: { binding.wrappedValue = $0 ? "true" : "false" }))
            case "select":
                Picker(f.label, selection: binding) {
                    ForEach(f.options, id: \.self) { Text($0).tag($0) }
                }
            default:
                TextField(f.label, text: binding, prompt: f.placeholder.isEmpty ? nil : Text(f.placeholder))
                    .keyboardType(f.kind == "number" ? .numberPad : .default)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .accessibilityIdentifier("connector-field-\(f.key)")
            }
            if !f.help.isEmpty { Text(f.help).font(.caption2).foregroundStyle(.secondary) }
        }
    }

    private func save() {
        working = true
        Task {
            do {
                try await model.data.save(model, id: id, input: input, enabled: enabled)
                message = String(localized: "Saved.")
                failed = false
                if let info = model.data.info(id) { fill(info) }
            } catch {
                message = describe(error)
                failed = true
            }
            working = false
        }
    }

    private func test() {
        working = true
        Task {
            do {
                guard case .success(let d) = model.data.decoded(id, key: model.vault.key) else { throw APIError.server(String(localized: "Save the settings first.")) }
                message = try await connectorTest(id: id, values: d.values)
                failed = false
            } catch {
                message = describe(error)
                failed = true
            }
            working = false
        }
    }
}

/// `/privacy-log`: what was sent to the model while a database had privacy on, with the
/// placeholders marked; the real values can be shown here, on screen only.
struct PrivacyLogView: View {
    @Environment(AppModel.self) private var model
    @State private var entries: [[String: Any]] = []
    @State private var keepDays = 30
    @State private var error: String?
    @State private var confirmingClear = false
    /// The search: what is typed, and the entries whose text has it in it (as sent, or a placeholder's real value).
    @State private var query = ""
    @State private var found: Set<Int64>?
    /// Only the entries that hid something (a placeholder, a value withheld, rows or groups left out), kept for next time.
    @AppStorage("privacyLog.onlyHid") private var onlyHid = false

    /// What an entry was (the desktop's `kindText`, ui/js/commands/privacy-log.js).
    static func kindText(_ e: [String: Any]) -> String {
        let source = e["source"] as? String ?? ""
        switch e["kind"] as? String {
        case "tool": return String(localized: "Result of \(source)")
        case "app": return String(localized: "A question from an app")
        case "chat": return String(localized: "A question in Ask a question")
        case "name": return String(localized: "Asking for an app's name")
        case "explain": return String(localized: "Explaining an app's code")
        case "clarifier": return String(localized: "Asking the classification model")
        default: return String(localized: "Your request")
        }
    }

    /// Did this entry hide anything (the desktop's `hidSomething`)?
    private static func hidSomething(_ e: [String: Any]) -> Bool {
        (e["counts"] as? [String: Any])?.values.contains { ($0 as? Int ?? 0) > 0 } == true
    }

    /// The entries shown: those that hid something when asked, and that the search finds (by their kind, model
    /// or tool, or by their text).
    private var shown: [[String: Any]] {
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        let kept = onlyHid ? entries.filter(Self.hidSomething) : entries
        guard !q.isEmpty else { return kept }
        return kept.filter { e in
            "\(Self.kindText(e)) \(e["model"] as? String ?? "") \(e["source"] as? String ?? "") \(e["prompt"] as? String ?? "")".lowercased().contains(q)
                || found?.contains(Int64((e["id"] as? Int) ?? 0)) == true
        }
    }

    var body: some View {
        List {
            Group {
                if let error { Text(error).foregroundStyle(.red) }
                if entries.isEmpty && error == nil {
                    Text("Nothing was sent with privacy on.").foregroundStyle(.secondary)
                } else {
                    Toggle("Only entries that hid something", isOn: $onlyHid)
                }
                if !entries.isEmpty && shown.isEmpty {
                    Text("Nothing in the log matches.").foregroundStyle(.secondary)
                }
                ForEach(Array(shown.enumerated()), id: \.offset) { _, e in
                    let id = (e["id"] as? Int) ?? 0
                    NavigationLink { PrivacyEntryView(id: Int64(id), query: query.trimmingCharacters(in: .whitespaces)) } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(Self.kindText(e)).font(.subheadline.weight(.semibold))
                            if let prompt = e["prompt"] as? String {
                                Text(prompt).font(.caption).lineLimit(2)
                            }
                            Text(e["model"] as? String ?? "").font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
            }
            .themedRows()
        }
        .themedScreen()
        .searchable(text: $query, prompt: Text("Search what was sent, or a real name"))
        .task(id: query) {
            let q = query.trimmingCharacters(in: .whitespaces).lowercased()
            guard !q.isEmpty else { found = nil; return }
            try? await Task.sleep(for: .milliseconds(200))
            guard !Task.isCancelled else { return }
            let privacy = model.privacy
            let ids = await Task.detached { (try? privacy.logSearch(query: q)) ?? [] }.value
            if !Task.isCancelled { found = Set(ids) }
        }
        .navigationTitle("Privacy log")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("Clear", role: .destructive) { confirmingClear = true }.disabled(entries.isEmpty)
            }
        }
        .confirmationDialog("Clear the privacy log?", isPresented: $confirmingClear, titleVisibility: .visible) {
            Button("Clear", role: .destructive) {
                try? model.privacy.logClear()
                load()
            }
        }
        .safeAreaInset(edge: .bottom) {
            Text("Kept on this device for \(keepDays) days.").font(.caption).foregroundStyle(.secondary).padding(8)
        }
        .onAppear { load() }
    }

    private func load() {
        do {
            let raw = try model.privacy.logList(on: model.data.privacyOn(key: model.vault.key))
            let obj = (try? JSONSerialization.jsonObject(with: Data(raw.utf8))) as? [String: Any] ?? [:]
            entries = obj["entries"] as? [[String: Any]] ?? []
            keepDays = obj["keep_days"] as? Int ?? 30
            error = nil
        } catch {
            self.error = describe(error)
        }
    }
}

private struct PrivacyEntryView: View {
    @Environment(AppModel.self) private var model
    let id: Int64
    /// What the search found is marked in the text.
    let query: String
    @State private var reveal = false
    @State private var view: LogEntryView?
    /// The placeholder picked in the list: its places are marked in the text.
    @State private var picked: String?

    /// The look of each run (`LogSpan.style`), as the desktop's code colors; the picked placeholder's places stand out.
    private static func styled(_ span: LogSpan, picked: String?) -> AttributedString {
        var run = AttributedString(span.text)
        switch span.style {
        case "key": run.foregroundColor = Color.purple
        case "string": run.foregroundColor = Color.green
        case "number", "literal": run.foregroundColor = Color.orange
        case "punct": run.foregroundColor = Color.secondary
        case "placeholder", "withheld": run.backgroundColor = Color.accentColor.opacity(0.18)
        case "real": run.backgroundColor = Color.red.opacity(0.18)
        default: break
        }
        if span.hit { run.backgroundColor = Color.yellow.opacity(0.45) }
        if let picked, span.mark == picked {
            run.backgroundColor = Color.orange.opacity(0.5)
            run.underlineStyle = .single
        }
        return run
    }

    private var text: AttributedString {
        (view?.spans ?? []).reduce(into: AttributedString()) { $0 += Self.styled($1, picked: picked) }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                if let view, !view.replacements.isEmpty || view.rowsWithheld > 0 || view.groupsWithheld > 0 {
                    replaced(view)
                }
                Text(text).font(.system(.footnote, design: .monospaced)).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding()
        }
        .themedScreen()
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Toggle(isOn: $reveal) { Label("Show the real values", systemImage: reveal ? "eye" : "eye.slash") }
            }
        }
        .onAppear { load() }
        .onChange(of: reveal) { _, _ in load() }
    }

    /// What was replaced (the desktop's list): each placeholder once, its real value once shown, how often it
    /// appears; tapping one marks its places in the text. Rows and groups left out altogether below.
    private func replaced(_ view: LogEntryView) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("What was replaced").font(.subheadline.weight(.semibold))
            ForEach(view.replacements, id: \.mark) { r in
                Button {
                    picked = picked == r.mark ? nil : r.mark
                } label: {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text(verbatim: r.mark).font(.system(.caption, design: .monospaced))
                            .frame(maxWidth: .infinity, alignment: .leading)
                        Group {
                            if r.withheld { Text("Left out: not sent") }
                            else if !reveal { Text(verbatim: "—") }
                            else if let real = r.real { Text(verbatim: real).foregroundStyle(.primary) }
                            else { Text("Not known on this device") }
                        }
                        .font(.caption).foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        Text(verbatim: "\(r.count)×").font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                    }
                    .padding(.vertical, 6).padding(.horizontal, 8)
                    .background(picked == r.mark ? Color.orange.opacity(0.2) : Color.clear, in: RoundedRectangle(cornerRadius: 6))
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(picked == r.mark ? .isSelected : [])
            }
            if view.rowsWithheld > 0 { Text("Rows not shown: \(Int(view.rowsWithheld))").font(.caption).foregroundStyle(.secondary) }
            if view.groupsWithheld > 0 { Text("Small groups left out: \(Int(view.groupsWithheld))").font(.caption).foregroundStyle(.secondary) }
            if !view.replacements.isEmpty {
                Text("Tap one to mark where it is in the text.").font(.caption2).foregroundStyle(.secondary)
            }
        }
        .padding(10)
        .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 10))
    }

    private func load() {
        guard let v = try? model.privacy.logEntryView(id: id, reveal: reveal, query: query) else { return }
        view = v
        if let p = picked, !v.replacements.contains(where: { $0.mark == p }) { picked = nil }
    }
}
