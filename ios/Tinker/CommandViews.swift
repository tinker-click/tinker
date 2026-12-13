import SwiftUI
import UniformTypeIdentifiers

// What the slash commands show (SlashCommands.swift): the screens of Settings
// they open, and their own sheets.

/// A screen of Settings a command opens on.
enum SettingsPage: Hashable {
    case theme, prompts, folders, soundfonts, speech, debug, classification, allowedDomains
}

/// A slash command's sheet.
enum CommandSheet: Identifiable {
    case help, status, synonyms, modelTools, prompts, designSystems, databases, connectors, promptTest, security, privacyLog, myAccount
    case citations(AppSummary)

    var id: String {
        switch self {
        case .help: "help"
        case .status: "status"
        case .synonyms: "synonyms"
        case .modelTools: "modelTools"
        case .prompts: "prompts"
        case .designSystems: "designSystems"
        case .databases: "databases"
        case .connectors: "connectors"
        case .promptTest: "promptTest"
        case .security: "security"
        case .privacyLog: "privacyLog"
        case .myAccount: "myAccount"
        case .citations(let app): "citations-\(app.id)"
        }
    }
}

extension AppModel {
    /// The tools turned off in `/model-tools`, kept in the library like the
    /// desktop's (so a library on a server brings them to every device).
    func toolsOff() async -> [String] {
        let key = toolsOffKey()
        guard let stored = try? await call({ try await $0.rpcJSON("meta_get", [key]) }) as? String,
              let names = try? JSONSerialization.jsonObject(with: Data(stored.utf8)) as? [String] else { return [] }
        return names
    }

    func setToolsOff(_ names: [String]) async {
        let json = String(decoding: (try? JSONSerialization.data(withJSONObject: names.sorted())) ?? Data("[]".utf8), as: UTF8.self)
        _ = try? await call { try await $0.rpcJSON("meta_set", [toolsOffKey(), json]) }
    }

    /// Whether the system prompt is sent automatically, only the parts a request
    /// needs (the desktop's prompt mode, experimental), rather than whole. Kept
    /// in the library like the tool switches, so it follows the person.
    func autoPrompt() async -> Bool {
        let stored = try? await call({ try await $0.rpcJSON("meta_get", [promptModeKey()]) }) as? String
        return promptModeIsAuto(stored: stored)
    }

    /// The `/model-tools` review: every request first shows the tools the prompt clarifier
    /// picked, and the others, to turn on or off. Kept in the library like the desktop's.
    func reviewTools() async -> Bool {
        let stored = try? await call({ try await $0.rpcJSON("meta_get", [toolsReviewKey()]) }) as? String
        return stored == "1"
    }

    /// The `/prompt-select-system` review, with the automatic prompt only: every request first
    /// shows the parts of the prompt the prompt clarifier picked, and the others, to turn on or off.
    func reviewParts() async -> Bool {
        let stored = try? await call({ try await $0.rpcJSON("meta_get", [partsReviewKey()]) }) as? String
        return stored == "1"
    }

    func setReviewParts(_ on: Bool) async {
        _ = try? await call { try await $0.rpcJSON("meta_set", [partsReviewKey(), on ? "1" : "0"]) }
    }

    func setReviewTools(_ on: Bool) async {
        _ = try? await call { try await $0.rpcJSON("meta_set", [toolsReviewKey(), on ? "1" : "0"]) }
    }

    func setAutoPrompt(_ auto: Bool) async {
        _ = try? await call { try await $0.rpcJSON("meta_set", [promptModeKey(), promptModeStored(automatic: auto)]) }
    }

    /// The whole library as one file, for the share sheet (`/export-all`).
    func exportLibrary() async {
        do {
            let data = try await call { try await $0.exportLibrary() }
            let day = Date().formatted(.iso8601.year().month().day())
            let url = FileManager.default.temporaryDirectory.appending(path: "tinker-library-\(day).sqlite")
            try data.write(to: url)
            share(url)
        } catch {
            show(String(localized: "Could not export: \(describe(error))"))
        }
    }

    /// Everything from a library file joins this library (`/import-local-db`).
    func importLibrary(_ url: URL) async {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        do {
            let data = try Data(contentsOf: url)
            let added = try await call { try await $0.mergeLibrary(data) }
            await refresh()
            let apps = added["apps"] as? Int ?? 0
            show(apps == 1 ? String(localized: "Added 1 app from the file.") : String(localized: "Added \(apps) apps from the file."))
        } catch {
            show(String(localized: "Could not add it: \(describe(error))"))
        }
    }
}

extension AppModel {
    /// `/import-all`: the library on the device becomes the one in the file (a server's is never replaced).
    func replaceLibrary(_ url: URL) async {
        guard onDevice, let local = client?.local else { return show(String(localized: "Only a library on this device can be replaced.")) }
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        do {
            let data = try Data(contentsOf: url)
            try await Task.detached { try local.replace(data: data) }.value
            allowedHosts = nil
            await refresh()
            show(String(localized: "The library is now the one from the file."))
        } catch {
            show(String(localized: "Could not import: \(describe(error))"))
        }
    }
}

/// The commands' sheets, attached with the library's (`LibraryChrome`).
struct CommandChrome: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench

    func body(content: Content) -> some View {
        @Bindable var workbench = workbench
        content
            .sheet(item: $workbench.commandSheet) { sheet in
                NavigationStack {
                    Group {
                        switch sheet {
                        case .help: CommandHelp()
                        case .status: StatusView()
                        case .synonyms: SynonymsView()
                        case .modelTools: ModelToolsView()
                        case .prompts: EarlierRequests()
                        case .designSystems: DesignSystemsView()
                        case .databases: DatabasesView()
                        case .connectors: ConnectorsView()
                        case .promptTest: PromptTestView()
                        case .security: SecurityView()
                        case .privacyLog: PrivacyLogView()
                        case .myAccount: MyAccountView()
                        case .citations(let app): CitationsView(app: app)
                        }
                    }
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) { Button("Done") { workbench.commandSheet = nil } }
                    }
                }
                .themedApp()
                .environment(model)
                .environment(workbench)
            }
            .sheet(isPresented: $workbench.showFeedback) {
                FeedbackView().themedApp().environment(model)
            }
            .fileImporter(isPresented: $workbench.importingLibrary,
                          allowedContentTypes: [UTType(filenameExtension: "sqlite") ?? .data, .data]) { result in
                if case .success(let url) = result { Task { await model.importLibrary(url) } }
            }
            .confirmationDialog("Replace the whole library?", isPresented: $workbench.confirmingReplace, titleVisibility: .visible) {
                Button("Choose a library file…", role: .destructive) { workbench.replacingLibrary = true }
            } message: {
                Text("Everything in the library on this device (apps, versions, files, statistics) is replaced by what is in the file. Export the library first to keep a copy.")
            }
            .fileImporter(isPresented: $workbench.replacingLibrary,
                          allowedContentTypes: [UTType(filenameExtension: "sqlite") ?? .data, .data]) { result in
                if case .success(let url) = result { Task { await model.replaceLibrary(url) } }
            }
    }
}

// MARK: /help

private struct CommandHelp: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench

    var body: some View {
        let ctx = workbench.front.map { CommandContext(model: model, workbench: workbench, session: $0) }
        List {
            Group {
                ForEach(SlashCommand.Section.allCases, id: \.self) { section in
                    let commands = section.names.compactMap { n in SlashCommands.all.first { $0.name == n } }
                        .filter { c in ctx.map(c.available) ?? true }
                    if !commands.isEmpty {
                        Section(section.title) {
                            ForEach(commands) { c in CommandRow(command: c) }
                        }
                    }
                }
                Section("Inside a request") {
                    Text("Add \(SlashCommands.slash)r to skip the library and build afresh, \(SlashCommands.slash)w to open the matching saved app in a window beside the app (\(SlashCommands.slash)w below 1 says where), \(SlashCommands.slash)ws to do so without keeping it, and \(SlashCommands.slash)scholar for an answer that cites its sources.")
                        .font(.callout)
                }
            }
            .themedRows()
        }
        .themedScreen()
        .navigationTitle("Commands")
        .navigationBarTitleDisplayMode(.inline)
    }
}

struct CommandRow: View {
    let command: SlashCommand

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 6) {
                Text(SlashCommands.shownName(command)).font(.body.monospaced().weight(.medium))
                if let a = command.argument { Text(a).font(.callout.monospaced()).foregroundStyle(.secondary) }
            }
            Text(SlashCommands.about(command)).font(.caption).foregroundStyle(.secondary).lineLimit(3)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("command-\(command.name)")
    }
}

// MARK: /status

private struct StatusView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        let config = model.config
        let settings = try? config.resolve().get()
        List {
            Group {
                Section("Model") {
                    LabeledContent("Provider", value: settings.map { config.info($0.provider)?.label ?? $0.provider } ?? "—")
                    LabeledContent("Model", value: settings?.model ?? "—")
                    LabeledContent("Effort", value: config.effort.capitalized)
                    LabeledContent("System prompt", value: config.defaultPromptName)
                    // This device's (/classification-login) or the server's, as the desktop's status card.
                    LabeledContent("Classification model", value: model.clarifier?.model() ?? String(localized: "None"))
                    if case .failure(let p) = config.resolve() { Text(p.text).foregroundStyle(.red) }
                }
                Section("Settings") {
                    LabeledContent("Reuse saved apps", value: config.reuseApps ? String(localized: "On") : String(localized: "Off"))
                    LabeledContent("Fix app errors automatically", value: config.autoFix ? String(localized: "On") : String(localized: "Off"))
                    LabeledContent("Theme", value: model.themes.current?.name ?? "")
                    LabeledContent("Shared folders", value: "\(model.folders.entries.count)")
                }
                Section("Library") {
                    LabeledContent("Library", value: model.onDevice ? String(localized: "On this device") : model.serverURL)
                    if let user = model.user, !model.onDevice {
                        LabeledContent("Account", value: user.email)
                        LabeledContent("Role", value: user.accountRole.rawValue.replacingOccurrences(of: "-", with: " ").capitalized)
                    }
                    LabeledContent("Apps", value: "\(model.apps.count)")
                }
                Section("About") {
                    LabeledContent("Version", value: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "")
                    LabeledContent("Engine", value: coreVersion())
                }
            }
            .themedRows()
        }
        .themedScreen()
        .navigationTitle("Status")
        .navigationBarTitleDisplayMode(.inline)
    }
}

// MARK: /synonyms

private struct SynonymsView: View {
    @Environment(AppModel.self) private var model
    @State private var editing: SlashCommand?
    @State private var name = ""
    @State private var revision = 0

    var body: some View {
        List {
            Group {
                Section {
                    ForEach(SlashCommands.all.filter { !$0.alias && $0.name != "/synonyms" }) { c in
                        Button {
                            name = SlashCommands.aliases[c.name] ?? ""
                            editing = c
                        } label: {
                            HStack {
                                CommandRow(command: c)
                                Spacer()
                                if SlashCommands.aliases[c.name] != nil {
                                    Text(c.name).font(.caption.monospaced()).foregroundStyle(.tertiary)
                                }
                            }
                        }
                        .foregroundStyle(.primary)
                    }
                } footer: {
                    Text("A synonym replaces the command's name in the list; the name still works.")
                }
            }
            .themedRows()
            .id(revision)
        }
        .themedScreen()
        .navigationTitle("Synonyms")
        .navigationBarTitleDisplayMode(.inline)
        .alert(Text(editing.map { SlashCommands.localName($0) ?? $0.name } ?? ""),
               isPresented: Binding(get: { editing != nil }, set: { if !$0 { editing = nil } }), presenting: editing) { c in
            TextField("/synonym", text: $name)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            Button("Save") {
                if let why = SlashCommands.setAlias(name, for: c) { model.show(why) }
                revision += 1
            }
            if SlashCommands.aliases[c.name] != nil {
                Button("Remove", role: .destructive) {
                    _ = SlashCommands.setAlias("", for: c)
                    revision += 1
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text("Another name for this command, such as /prefs.")
        }
    }
}

// MARK: /model-tools

private struct ModelToolsView: View {
    @Environment(AppModel.self) private var model
    @State private var off: Set<String> = []
    @State private var review = false
    @State private var loaded = false

    private var tools: [ModelToolInfo] {
        modelToolInfos(names: StageSession.modelTools.filter { !StageSession.showApp.contains($0) } + ["set_citations"])
    }
    /// The two tools that show an app, together at the top: every request gets one of them.
    private var showApp: [ModelToolInfo] { modelToolInfos(names: StageSession.showApp) }

    var body: some View {
        List {
            Group {
                Section {
                    Toggle(isOn: Binding(get: { review }, set: { on in
                        review = on
                        Task { await model.setReviewTools(on) }
                    })) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Review the tools before each request")
                            Text("Off by default. When on, every request you send first shows the tools the prompt clarifier picked for it, then the ones it left out, and you can turn any of them on or off for that request.")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    .disabled(!loaded)
                    .accessibilityIdentifier("model-tools-review")
                }
                Section {
                    ForEach(showApp, id: \.name) { t in toggle(t.name, t.description, locked: t.name == "render_ui") }
                } header: {
                    Text("Showing the app")
                } footer: {
                    Text("Every request gets one of these two, never both: the prompt clarifier picks it in the automatic prompt mode, otherwise render_openui goes with the OpenUI prompt. render_ui is always on; with render_openui off, every request gets render_ui.")
                }
                Section {
                    ForEach(tools, id: \.name) { t in toggle(t.name, t.description) }
                } footer: {
                    Text("A tool turned off is not offered to the model. The switches are kept in your library, so they are the same in Tinker on your computer.")
                }
                // The MCP servers in /connectors: each connected one's tools, under its name.
                ForEach(model.mcp.servers.filter(\.enabled)) { server in
                    let list = model.mcp.tools(of: server)
                    Section {
                        if list.isEmpty {
                            Text(model.mcp.status[server.id] == .connecting ? "Connecting…" : "Not connected")
                                .foregroundStyle(.secondary)
                        }
                        ForEach(list, id: \.name) { t in
                            toggle(t.name, t.description.isEmpty ? t.title : t.description)
                        }
                    } header: {
                        Text(server.name)
                    } footer: {
                        Text("An MCP server from \(SlashCommands.slash)connectors. Its tools are offered while it is connected and turned on.")
                    }
                }
            }
            .themedRows()
        }
        .themedScreen()
        .navigationTitle("Model tools")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            off = Set(await model.toolsOff())
            review = await model.reviewTools()
            loaded = true
            await model.mcp.prepare()
        }
    }

    private func toggle(_ name: String, _ about: String, locked: Bool = false) -> some View {
        Toggle(isOn: Binding(get: { locked || !off.contains(name) }, set: { on in
            if on { off.remove(name) } else { off.insert(name) }
            let names = Array(off)
            Task { await model.setToolsOff(names) }
        })) {
            VStack(alignment: .leading, spacing: 2) {
                Text(name).font(.body.monospaced())
                Text(about).font(.caption).foregroundStyle(.secondary).lineLimit(3)
            }
        }
        .disabled(!loaded || locked)
    }
}

// MARK: /prompt-test

/// The desktop's Model > Test…: a request and the system prompt to test it under; the report
/// takes a new stage (`StageSession.showPromptTest`).
private struct PromptTestView: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @AppStorage("ptest.parallel") private var parallel = true
    @State private var promptID = ""
    @State private var text = ""
    @FocusState private var focused: Bool

    var body: some View {
        let entries = model.config.prompts.list()
        Form {
            Section {
                Picker("System prompt", selection: $promptID) {
                    ForEach(entries, id: \.id) { Text($0.name).tag($0.id) }
                }
                TextField("A request, e.g. a pomodoro timer", text: $text, axis: .vertical)
                    .lineLimit(3...6)
                    .focused($focused)
                    .accessibilityIdentifier("prompt-test-request")
                Toggle("At the same time", isOn: $parallel)
            } header: {
                Text("One request under the prompt sent whole and composed by the prompt clarifier, side by side.")
            } footer: {
                Text("At the same time: both go to the model together. Off: one after the other, so neither slows the other down.")
            }
            Section {
                Button("Run the test") { run() }
                    .disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || promptID.isEmpty)
            }
        }
        .themedRows()
        .themedScreen()
        .navigationTitle("Prompt test")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear {
            promptID = entries.first(where: \.isDefault)?.id ?? entries.first?.id ?? ""
            focused = true
        }
    }

    private func run() {
        let request = text.trimmingCharacters(in: .whitespacesAndNewlines)
        workbench.commandSheet = nil
        workbench.newApp()
        workbench.session(for: workbench.newDestination).showPromptTest(request, promptID: promptID, parallel: parallel)
    }
}

// MARK: /prompts-show

private struct EarlierRequests: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @State private var threads: [RequestThread]?
    /// First requests whose follow-ups are shown.
    @State private var open: Set<String> = []
    @State private var search = ""

    var body: some View {
        let q = search.trimmingCharacters(in: .whitespaces)
        let hit = { (s: String) in q.isEmpty || s.localizedCaseInsensitiveContains(q) }
        // Searching opens the conversations whose follow-ups match.
        let shown: [(thread: RequestThread, follows: [String], expanded: Bool)] = (threads ?? []).compactMap { t in
            let rootHit = hit(t.text)
            let follows = rootHit ? t.followUps : t.followUps.filter(hit)
            guard rootHit || !follows.isEmpty else { return nil }
            return (t, follows, !follows.isEmpty && (open.contains(t.text) || !rootHit))
        }
        List {
            Group {
                ForEach(shown, id: \.thread.id) { item in
                    row(item.thread.text, cost: item.thread.costs[item.thread.text], thread: item.thread,
                        count: item.follows.count, expanded: item.expanded)
                    if item.expanded {
                        ForEach(item.follows, id: \.self) { f in
                            row(f, cost: item.thread.costs[f], thread: nil, count: 0, expanded: false)
                                .padding(.leading, 24)
                        }
                    }
                }
            }
            .themedRows()
        }
        .themedScreen()
        .overlay {
            if threads == nil { ProgressView() }
            else if shown.isEmpty { ContentUnavailableView("No requests", systemImage: "text.bubble") }
        }
        .searchable(text: $search)
        .navigationTitle("Earlier requests")
        .navigationBarTitleDisplayMode(.inline)
        .task { threads = await model.requestThreads() }
    }

    /// One request: what its latest turn took and the model that answered, then
    /// the text. A first request shows how many follow-ups it has; tap the
    /// chevron for them, the text to put it in the message box.
    private func row(_ p: String, cost: RequestCost?, thread: RequestThread?, count: Int, expanded: Bool) -> some View {
        HStack(spacing: 8) {
            Button {
                workbench.front?.draft = p
                workbench.commandSheet = nil
            } label: {
                VStack(alignment: .leading, spacing: 2) {
                    if let cost {
                        Text(cost.summary).font(.caption).foregroundStyle(.secondary)
                    }
                    Text(p).lineLimit(3).frame(maxWidth: .infinity, alignment: .leading)
                }
                .contentShape(Rectangle())
            }
            .foregroundStyle(.primary)
            if count > 0 {
                Button {
                    if open.contains(p) { open.remove(p) } else { open.insert(p) }
                } label: {
                    Label("\(count)", systemImage: expanded ? "chevron.down" : "chevron.right")
                        .font(.caption).foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel(expanded ? "Hide follow-ups" : "Show follow-ups")
            }
        }
        .contextMenu {
            Button { UIPasteboard.general.string = p } label: { Label("Copy", systemImage: "doc.on.doc") }
            Button(role: .destructive) {
                Task { await forget(p, thread: thread) }
            } label: {
                Label(thread.map { $0.followUps.isEmpty } ?? true ? "Delete" : "Delete with its follow-ups", systemImage: "trash")
            }
        }
        .swipeActions(edge: .trailing) {
            Button("Delete", role: .destructive) { Task { await forget(p, thread: thread) } }
        }
    }

    /// Forget a request here and in the library (a first request with its follow-ups).
    private func forget(_ p: String, thread: RequestThread?) async {
        guard (try? await model.call({ try await $0.rpcJSON("delete_prompt", [p, thread != nil]) })) != nil else { return }
        let gone = thread.map { [p] + $0.followUps } ?? [p]
        threads = (threads ?? []).filter { !gone.contains($0.text) }
            .map { RequestThread(text: $0.text, followUps: $0.followUps.filter { !gone.contains($0) }, costs: $0.costs) }
    }
}

/// What the latest turn of a request took, and the model that answered (none
/// for one served from the library).
struct RequestCost {
    let ms: Int
    let tokens: Int
    let model: String?

    /// `(1.2 s / 3.4 ttk / model)`, as the desktop's /prompts-show shows it.
    var summary: String {
        let s = Double(max(0, ms)) / 1000
        let time = s < 10 ? String(format: "%.1f s", s)
            : s < 60 ? "\(Int(s.rounded())) s"
            : String(format: "%d min %02d s", Int(s.rounded()) / 60, Int(s.rounded()) % 60)
        let ttk = tokens < 50 ? "0 tk" : String(format: "%.1f ttk", Double(tokens) / 1000)
        return "(\(time) / \(ttk)\(model.map { " / \($0)" } ?? ""))"
    }
}

/// A first request, its follow-ups in the order they were asked, and what each cost.
struct RequestThread: Identifiable {
    let text: String
    let followUps: [String]
    let costs: [String: RequestCost]
    var id: String { text }
}

extension AppModel {
    /// Every earlier request, newest conversation first (`prompt_threads`).
    func requestThreads() async -> [RequestThread] {
        let list = (try? await call { try await $0.rpcJSON("prompt_threads", [500]) }) as? [[String: Any]] ?? []
        return list.compactMap { t in
            guard let text = t["text"] as? String else { return nil }
            let costs = (t["costs"] as? [String: [String: Any]] ?? [:]).reduce(into: [String: RequestCost]()) { out, kv in
                out[kv.key] = RequestCost(ms: kv.value["ms"] as? Int ?? 0, tokens: kv.value["tokens"] as? Int ?? 0,
                                          model: kv.value["model"] as? String)
            }
            return RequestThread(text: text, followUps: t["follow_ups"] as? [String] ?? [], costs: costs)
        }
    }
}

// MARK: /citations

private struct CitationsView: View {
    let app: AppSummary
    @Environment(AppModel.self) private var model
    @State private var citations: [[String: Any]]?

    var body: some View {
        List {
            Group {
                ForEach(Array((citations ?? []).enumerated()), id: \.offset) { _, c in
                    VStack(alignment: .leading, spacing: 4) {
                        Text(reference(c)).font(.callout).textSelection(.enabled)
                        if let claim = c["claim"] as? String {
                            Text(claim).font(.caption).foregroundStyle(.secondary)
                        }
                        if let url = (c["url"] as? String).flatMap(URL.init(string:)) {
                            Link(url.absoluteString, destination: url).font(.caption).lineLimit(1)
                        }
                    }
                }
            }
            .themedRows()
        }
        .themedScreen()
        .overlay {
            if citations == nil { ProgressView() }
            else if citations?.isEmpty == true {
                ContentUnavailableView("No sources", systemImage: "quote.opening",
                                       description: Text("This app cites none. Ask with \(SlashCommands.slash)scholar for an answer that cites its sources."))
            }
        }
        .navigationTitle(app.title)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button {
                    UIPasteboard.general.string = (citations ?? []).map(reference).joined(separator: "\n")
                    model.show(String(localized: "Copied the reference list."))
                } label: { Label("Copy all", systemImage: "doc.on.doc") }
                .disabled(citations?.isEmpty != false)
            }
        }
        .task {
            let stored = try? await model.call { try await $0.rpcJSON("app_citations", [app.id]) } as? String
            citations = stored.flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [[String: Any]] } ?? []
        }
    }

    /// `[1] Authors (date). Title. Publisher. Locator. URL`
    private func reference(_ c: [String: Any]) -> String {
        var parts: [String] = []
        let authors = (c["authors"] as? [String] ?? []).joined(separator: ", ")
        let date = c["published"] as? String ?? ""
        if !authors.isEmpty { parts.append(date.isEmpty ? authors + "." : "\(authors) (\(date)).") }
        else if !date.isEmpty { parts.append("(\(date)).") }
        parts.append("\(c["title"] as? String ?? "").")
        for key in ["publisher", "locator"] { if let v = c[key] as? String, !v.isEmpty { parts.append(v + ".") } }
        if let url = c["url"] as? String, !url.isEmpty { parts.append(url) }
        return "[\(c["id"] ?? "")] " + parts.joined(separator: " ")
    }
}
