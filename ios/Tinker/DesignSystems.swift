import SwiftUI
import Observation

// Design systems (the desktop's /design-systems): the ones the model writes
// (`create_design_system`, from a website or a picture) and the built-in ones. The
// account keeps its own in the library's meta entries, as the desktop does (so they
// follow it between devices), together with which one new apps use; the rules are
// the engine's (`tinker_core::design`, ffi/src/design.rs). The selected one goes in
// the system prompt of every request, and the composer asks which one to use from
// the person's second app on. On a server the account's own can be made public, and
// using one other people made public gives the account its own copy.

@MainActor
@Observable
final class DesignSystems {
    /// The account's own design systems, then the built-in ones.
    private(set) var systems: [DesignSystem] = []
    /// The ones other people on the server made public.
    private(set) var shared: [DesignSystem] = []
    /// Which one new apps use, and whether the composer's question was skipped.
    private(set) var choice = DesignChoice(selected: nil, skipped: false)
    /// The question is answered (or cannot be asked): not asked again this launch.
    private(set) var answered = false

    private var own: String?
    private var choiceRaw: String?

    /// Read the account's entries (fresh, so another device's changes show).
    func load(_ client: APIClient) async throws {
        let keys = designKeys()
        own = try await client.metaGet(keys[0])
        choiceRaw = try await client.metaGet(keys[1])
        refresh()
    }

    private func refresh() {
        systems = designList(ownRaw: own)
        choice = designChoice(ownRaw: own, choiceRaw: choiceRaw)
        if choice.selected != nil || choice.skipped { answered = true }
    }

    /// Keep a design system edited in the card; returns its id.
    @discardableResult
    func save(_ spec: DesignSystem, old: String?, _ client: APIClient) async throws -> String {
        try await load(client)
        let saved = try designSave(ownRaw: own, choiceRaw: choiceRaw, old: old, spec: spec)
        let keys = designKeys()
        try await client.metaSet(keys[0], saved.store.own)
        if saved.store.choice != (choiceRaw ?? "") { try await client.metaSet(keys[1], saved.store.choice) }
        own = saved.store.own
        if !saved.store.choice.isEmpty { choiceRaw = saved.store.choice }
        refresh()
        return saved.id
    }

    func delete(_ id: String, _ client: APIClient) async throws {
        try await load(client)
        own = designDelete(ownRaw: own, id: id)
        try await client.metaSet(designKeys()[0], own ?? "[]")
        refresh()
    }

    /// Select the one new apps use (`selected`; nil: stop using one), or skip the question.
    func choose(selected: String?, skipped: Bool? = nil, _ client: APIClient) async throws {
        try await load(client)
        let raw = try designSetChoice(ownRaw: own, choiceRaw: choiceRaw, selected: selected, skipped: skipped)
        try await client.metaSet(designKeys()[1], raw)
        choiceRaw = raw
        refresh()
    }

    /// Copy a built-in one to the account's own under a new name; returns its id. Nothing is written if the name is taken.
    @discardableResult
    func copyBuiltin(_ id: String, name: String, _ client: APIClient) async throws -> String {
        try await load(client)
        let copy = try designCopyBuiltin(ownRaw: own, choiceRaw: choiceRaw, id: id, name: name)
        try await client.metaSet(designKeys()[0], copy.store.own)
        own = copy.store.own
        refresh()
        return copy.id
    }

    /// Make one of the account's own public, or private again.
    func setPublic(_ id: String, _ isPublic: Bool, _ client: APIClient) async throws {
        try await load(client)
        let raw = try designSetPublic(ownRaw: own, id: id, isPublic: isPublic)
        try await client.metaSet(designKeys()[0], raw)
        own = raw
        refresh()
    }

    /// Fetch the ones other people made public, without their guides, which are long.
    func loadPublic(_ client: APIClient) async throws {
        let data = try await client.request("v1/public/design-systems?brief=true", auth: true)
        shared = designPublicList(raw: String(decoding: data, as: UTF8.self))
    }

    /// One of those with its guide; nil when it no longer is public. A server from before
    /// this has only the whole list (and its guides came with it).
    @discardableResult
    func loadPublicOne(_ id: String, _ client: APIClient) async throws -> DesignSystem? {
        let (data, status) = try await client.response("v1/public/design-systems/\(id)", auth: true, allowMissing: true)
        if status == 404 {
            let whole = try await client.request("v1/public/design-systems", auth: true)
            shared = designPublicList(raw: String(decoding: whole, as: UTF8.self))
            return shared.first { $0.id == id }
        }
        let one = designPublicList(raw: "[\(String(decoding: data, as: UTF8.self))]").first
        if let one, let i = shared.firstIndex(where: { $0.id == id }) { shared[i] = one }
        return one
    }

    /// Use one other people made public: the account gets its own copy, and new apps use it. Returns its id.
    @discardableResult
    func usePublic(_ id: String, _ client: APIClient) async throws -> String {
        guard let spec = try await loadPublicOne(id, client) else {
            throw APIError.server(String(localized: "That design system is no longer public."))
        }
        try await load(client)
        let copy = try designCopyPublic(ownRaw: own, choiceRaw: choiceRaw, shared: spec)
        let keys = designKeys()
        try await client.metaSet(keys[0], copy.store.own)
        try await client.metaSet(keys[1], copy.store.choice)
        own = copy.store.own
        choiceRaw = copy.store.choice
        refresh()
        return copy.id
    }

    /// The selected design system for the system prompt, or nothing. The list is
    /// only read when one is selected.
    func promptSection(_ client: APIClient) async -> String {
        guard let keys = Optional(designKeys()), let raw = try? await client.metaGet(keys[1]),
              let saved = try? JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [String: Any],
              saved["selected"] is String else { return "" }
        let list = try? await client.metaGet(keys[0])
        return designPromptSection(ownRaw: list, choiceRaw: raw)
    }

    /// Keep on the app the design system selected for this turn, replacing the last
    /// turn's: only a built-in or public one's name, as the gallery shows it to everyone
    /// (`tinker_core::design::gallery_name`). If the choice cannot be read the app keeps the one it had.
    func record(on app: Int, _ client: APIClient) async {
        do {
            let keys = designKeys()
            let own = try await client.metaGet(keys[0])
            let selected = designChoice(ownRaw: own, choiceRaw: try await client.metaGet(keys[1])).selected
            let ds = designList(ownRaw: own).first { $0.id == selected }
            try await client.setAppDesignSystem(app, ds.flatMap { $0.builtin || $0.isPublic ? $0.name : nil })
        } catch {}
    }

    /// The model's `create_design_system` and `get_design_system`.
    func runTool(_ name: String, input: String, _ client: APIClient) async throws -> String {
        let keys = designKeys()
        let result = designTool(ownRaw: try await client.metaGet(keys[0]), name: name, input: input)
        if result.isError { throw APIError.server(result.content) }
        if let list = result.own {
            try await client.metaSet(keys[0], list)
            try? await load(client)
        }
        return result.content
    }
}

extension StageSession {
    /// `create_design_system` and `get_design_system`, for the model.
    func designSystemTool(_ name: String, _ args: [String: Any]) async throws -> Any? {
        let input = String(decoding: try JSONSerialization.data(withJSONObject: args), as: UTF8.self)
        let made = name == "create_design_system"
        let text = try await model.call { try await self.model.designs.runTool(name, input: input, $0) }
        if made { model.show(String(localized: "Saved a design system. See /design-systems.")) }
        return text
    }
}

// MARK: /design-systems

struct DesignSystemsView: View {
    @Environment(AppModel.self) private var model
    @State private var loaded = false
    /// What the list shows: the built-in ones, the account's own, or other people's public ones.
    private enum Filter: String { case standard, mine, shared }
    @State private var filter: Filter = .standard
    @State private var sharedLoaded = false
    @State private var sharedFailed = false

    private var designs: DesignSystems { model.designs }
    private var showShared: Bool { filter == .shared }
    private var list: [DesignSystem] {
        switch filter {
        case .shared: designs.shared
        case .standard: designs.systems.filter { $0.builtin }
        case .mine: designs.systems.filter { !$0.builtin }
        }
    }

    var body: some View {
        List {
            Group {
                Picker("Which design systems to show", selection: $filter) {
                    Text("Default").tag(Filter.standard)
                    Text("My own").tag(Filter.mine)
                    if !model.onDevice { Text("Public").tag(Filter.shared) }
                }
                .pickerStyle(.menu)
                .labelsHidden()
                .accessibilityIdentifier("design-list-picker")
                ForEach(list, id: \.id) { ds in
                    NavigationLink(value: ds.id) { row(ds) }
                        .swipeActions {
                            if !ds.builtin, !showShared {
                                Button(role: .destructive) { delete(ds) } label: { Label("Delete", systemImage: "trash") }
                            }
                        }
                        .accessibilityIdentifier("design-\(ds.id)")
                }
            }
            .themedRows()
        }
        .themedScreen()
        .navigationTitle("Design systems")
        .navigationBarTitleDisplayMode(.inline)
        .navigationDestination(for: String.self) { id in
            if id.hasPrefix("public-") {
                SharedDesignSystemView(id: id) { filter = .mine }
            } else if designs.systems.first(where: { $0.id == id })?.builtin == true {
                BuiltinDesignSystemView(id: id) { filter = .mine }
            } else {
                DesignSystemEditor(id: id)
            }
        }
        .overlay {
            if !loaded || (showShared && !sharedLoaded) { ProgressView() }
            else if list.isEmpty {
                if !showShared { ContentUnavailableView("No design systems", systemImage: "paintpalette") }
                else if sharedFailed { ContentUnavailableView("The design systems other people shared could not be loaded.", systemImage: "wifi.slash") }
                else { ContentUnavailableView("Nobody has made a design system public yet.", systemImage: "globe") }
            }
        }
        .safeAreaInset(edge: .bottom) {
            Text("Ask the assistant to write one from a website or a picture. The one you select is used for the apps you make.")
                .font(.footnote).foregroundStyle(.secondary).multilineTextAlignment(.center)
                .padding(.horizontal, 24).padding(.vertical, 8)
        }
        .task {
            try? await model.call { try await designs.load($0) }
            // Opens where the selected one is.
            if designs.systems.first(where: { $0.id == designs.choice.selected })?.builtin == false { filter = .mine }
            loaded = true
        }
        // Fetched afresh each time.
        .task(id: filter) {
            guard showShared else { return }
            sharedLoaded = false
            do {
                try await model.call { try await designs.loadPublic($0) }
                sharedFailed = false
            } catch {
                sharedFailed = true
            }
            sharedLoaded = true
        }
    }

    private func row(_ ds: DesignSystem) -> some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text(ds.name).font(.headline)
                    if ds.id == designs.choice.selected {
                        Text("In use").font(.caption2.weight(.semibold))
                            .padding(.horizontal, 6).padding(.vertical, 1)
                            .background(.tint.opacity(0.18), in: Capsule())
                    }
                    if ds.isPublic {
                        Text("Public").font(.caption2.weight(.semibold))
                            .padding(.horizontal, 6).padding(.vertical, 1)
                            .overlay(Capsule().strokeBorder(.tint))
                    }
                }
                // The owner first: the text is cut short when it does not fit.
                Text([ds.owner.map { String(localized: "By \($0)") }, ds.about.isEmpty ? ds.source : ds.about]
                    .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(.caption).foregroundStyle(.secondary).lineLimit(2)
            }
            Spacer(minLength: 8)
            Swatches(colors: ds.colors, count: 5)
        }
    }

    private func delete(_ ds: DesignSystem) {
        Task {
            do {
                try await model.call { try await designs.delete(ds.id, $0) }
                model.show(String(localized: "Deleted “\(ds.name)”."))
            } catch {
                model.show(describe(error))
            }
        }
    }
}

/// Little dots of a design system's first colours.
struct Swatches: View {
    let colors: [DesignColor]
    var count = 8

    var body: some View {
        HStack(spacing: 3) {
            ForEach(Array(colors.prefix(count).enumerated()), id: \.offset) { _, c in
                Circle().fill(Color(css: c.value) ?? .clear).frame(width: 12, height: 12)
                    .overlay(Circle().strokeBorder(.primary.opacity(0.18), lineWidth: 0.5))
            }
        }
        .accessibilityHidden(true)
    }
}

/// One design system someone else made public: to read, and to use as a copy of your own.
private struct SharedDesignSystemView: View {
    let id: String
    let copied: () -> Void
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var error: String?

    private var designs: DesignSystems { model.designs }

    var body: some View {
        let ds = designs.shared.first { $0.id == id }
        Form {
            Group {
                if let ds {
                    Section { Text("Shared by \(ds.owner ?? ""). Using it gives you your own copy, which you can change and share.").font(.callout) }
                    Section {
                        Button("Use it for new apps") { use() }
                            .accessibilityIdentifier("design-use-public")
                    }
                    if let error {
                        Section { Text(error).foregroundStyle(.red) }
                    }
                    DesignDetails(ds: ds)
                }
            }
            .themedRows()
        }
        .themedScreen()
        .navigationTitle(ds?.name ?? "")
        .navigationBarTitleDisplayMode(.inline)
        // The list has no guides: only the one being read is fetched.
        .task(id: id) { _ = try? await model.call { try await designs.loadPublicOne(id, $0) } }
    }

    private func use() {
        error = nil
        Task {
            do {
                let copy = try await model.call { try await designs.usePublic(id, $0) }
                let name = designs.systems.first { $0.id == copy }?.name ?? ""
                model.show(String(localized: "“\(name)” is now yours, and new apps use it."))
                copied()
                dismiss()
            } catch {
                self.error = describe(error)
            }
        }
    }
}

/// One built-in design system: to read, to use, and to copy under a new name.
private struct BuiltinDesignSystemView: View {
    let id: String
    var copied: () -> Void = {}
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var error: String?
    @State private var asking = false
    @State private var copyName = ""

    private var designs: DesignSystems { model.designs }

    var body: some View {
        let ds = designs.systems.first { $0.id == id }
        Form {
            Group {
                if let ds {
                    Section { Text("This design system comes with Tinker and cannot be changed or shared. Copy it to make your own.").font(.callout) }
                    Section {
                        Button(designs.choice.selected == id ? "Stop using it for new apps" : "Use it for new apps") { select(ds) }
                        if model.config.role.createsApps {
                            Button("Copy…") {
                                copyName = String(localized: "\(ds.name) copy")
                                asking = true
                            }
                            .accessibilityIdentifier("design-copy")
                        }
                    }
                    if let error {
                        Section { Text(error).foregroundStyle(.red) }
                    }
                    DesignDetails(ds: ds)
                }
            }
            .themedRows()
        }
        .themedScreen()
        .navigationTitle(ds?.name ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .alert("Name for your copy", isPresented: $asking) {
            TextField("Name", text: $copyName)
            Button("Make a copy") { copy() }
            Button("Cancel", role: .cancel) {}
        }
    }

    private func select(_ ds: DesignSystem) {
        let on = designs.choice.selected != id
        Task {
            do {
                try await model.call { try await designs.choose(selected: on ? id : nil, $0) }
                model.show(on ? String(localized: "New apps will use “\(ds.name)”.") : String(localized: "New apps will not use a design system."))
            } catch {
                self.error = describe(error)
            }
        }
    }

    private func copy() {
        let name = copyName
        error = nil
        Task {
            do {
                let made = try await model.call { try await designs.copyBuiltin(id, name: name, $0) }
                let shown = designs.systems.first { $0.id == made }?.name ?? name
                model.show(String(localized: "“\(shown)” is now in your list. You can change and share it."))
                copied()
                dismiss()
            } catch {
                // A taken name: said on the card, and the alert can be opened again.
                self.error = describe(error)
            }
        }
    }
}

/// What a design system holds, to read.
private struct DesignDetails: View {
    let ds: DesignSystem

    var body: some View {
        if !ds.about.isEmpty || !ds.source.isEmpty {
            Section {
                if !ds.about.isEmpty { Text(ds.about) }
                if !ds.source.isEmpty { Text(ds.source).font(.caption).foregroundStyle(.secondary) }
            }
        }
        Section("Colors") {
            ForEach(Array(ds.colors.enumerated()), id: \.offset) { _, c in
                HStack(spacing: 8) {
                    Circle().fill(Color(css: c.value) ?? .clear).frame(width: 22, height: 22)
                        .overlay(Circle().strokeBorder(.primary.opacity(0.18), lineWidth: 0.5))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: "\(c.name)  \(c.value)")
                        if !c.usage.isEmpty { Text(c.usage).font(.caption).foregroundStyle(.secondary) }
                    }
                }
            }
        }
        if !ds.fonts.isEmpty {
            Section("Fonts") {
                ForEach(Array(ds.fonts.enumerated()), id: \.offset) { _, f in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(f.role)
                        Text(f.family).font(.callout.monospaced())
                        if !f.usage.isEmpty { Text(f.usage).font(.caption).foregroundStyle(.secondary) }
                    }
                }
            }
        }
        if !ds.guide.isEmpty {
            Section("Guide") { Text(ds.guide).font(.callout.monospaced()) }
        }
    }
}

private struct DesignSystemEditor: View {
    let id: String
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var draft: DesignSystem?
    @State private var original: DesignSystem?
    @State private var error: String?

    private var designs: DesignSystems { model.designs }
    private var dirty: Bool { draft.map { Self.differs($0, original) } ?? false }
    private var isPublic: Bool { designs.systems.first { $0.id == id }?.isPublic == true }

    var body: some View {
        Form {
            Group {
                if let ds = draft {
                    // First, not after the long guide: it is the main thing to do here.
                    Section {
                        Button(designs.choice.selected == id ? "Stop using it for new apps" : "Use it for new apps") { select() }
                        if !ds.builtin, !model.onDevice, model.config.role.createsApps {
                            // What goes out is what was saved.
                            Button(isPublic ? "Make private" : "Make public") { setPublic(!isPublic) }
                                .disabled(dirty)
                                .accessibilityIdentifier("design-public")
                        }
                        if !ds.builtin {
                            Button("Delete", role: .destructive) { delete() }
                        }
                    }
                    Section {
                        TextField("Name", text: bind(\.name))
                        TextField("Description", text: bind(\.about), axis: .vertical)
                        TextField("Based on", text: bind(\.source))
                            .textInputAutocapitalization(.never).autocorrectionDisabled()
                    }
                    Section {
                        ForEach(Array(ds.colors.enumerated()), id: \.offset) { i, c in colorRow(i, c) }
                            .onDelete { draft?.colors.remove(atOffsets: $0) }
                        Button { draft?.colors.append(DesignColor(name: "", value: "#", usage: "")) } label: { Label("Add a color", systemImage: "plus") }
                    } header: {
                        HStack { Text("Colors"); Spacer(); Swatches(colors: ds.colors, count: 12) }
                    } footer: {
                        Text("Hex values like #e61a27.")
                    }
                    Section("Fonts") {
                        ForEach(Array(ds.fonts.enumerated()), id: \.offset) { i, f in fontRow(i, f) }
                            .onDelete { draft?.fonts.remove(atOffsets: $0) }
                        Button { draft?.fonts.append(DesignFont(role: "", family: "", usage: "")) } label: { Label("Add a font", systemImage: "plus") }
                    }
                    Section("Guide") {
                        TextEditor(text: bind(\.guide)).font(.callout.monospaced()).frame(minHeight: 260)
                    }
                    if let error {
                        Section { Text(error).foregroundStyle(.red) }
                    }
                }
            }
            .themedRows()
        }
        .themedScreen()
        .navigationTitle(draft?.name ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) { Button("Save") { save() }.disabled(!dirty) }
        }
        .onAppear {
            if draft == nil, let ds = designs.systems.first(where: { $0.id == id }) { draft = ds; original = ds }
        }
    }

    private func bind(_ key: WritableKeyPath<DesignSystem, String>) -> Binding<String> {
        Binding(get: { draft?[keyPath: key] ?? "" }, set: { draft?[keyPath: key] = $0 })
    }

    private func colorRow(_ i: Int, _ c: DesignColor) -> some View {
        HStack(spacing: 8) {
            Circle().fill(Color(css: c.value) ?? .clear).frame(width: 22, height: 22)
                .overlay(Circle().strokeBorder(.primary.opacity(0.18), lineWidth: 0.5))
            VStack(alignment: .leading, spacing: 2) {
                HStack {
                    TextField("Name", text: Binding(get: { draft?.colors[safe: i]?.name ?? "" }, set: { draft?.colors[i].name = $0 }))
                    TextField("#rrggbb", text: Binding(get: { draft?.colors[safe: i]?.value ?? "" }, set: { draft?.colors[i].value = $0 }))
                        .font(.body.monospaced()).textInputAutocapitalization(.never).autocorrectionDisabled()
                        .frame(maxWidth: 110)
                }
                TextField("Where it is used", text: Binding(get: { draft?.colors[safe: i]?.usage ?? "" }, set: { draft?.colors[i].usage = $0 }))
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private func fontRow(_ i: Int, _ f: DesignFont) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            TextField("Role (Headings, Body…)", text: Binding(get: { draft?.fonts[safe: i]?.role ?? "" }, set: { draft?.fonts[i].role = $0 }))
            TextField("Font family", text: Binding(get: { draft?.fonts[safe: i]?.family ?? "" }, set: { draft?.fonts[i].family = $0 }))
                .font(.callout.monospaced()).textInputAutocapitalization(.never).autocorrectionDisabled()
            TextField("Where it is used", text: Binding(get: { draft?.fonts[safe: i]?.usage ?? "" }, set: { draft?.fonts[i].usage = $0 }))
                .font(.caption).foregroundStyle(.secondary)
        }
    }

    private func save() {
        guard let spec = draft else { return }
        error = nil
        Task {
            do {
                let saved = try await model.call { try await designs.save(spec, old: id, $0) }
                model.show(String(localized: "Saved “\(spec.name)”."))
                if saved != id { dismiss() } else { original = designs.systems.first { $0.id == id } ?? spec; draft = original }
            } catch {
                self.error = describe(error)
            }
        }
    }

    private func select() {
        let on = designs.choice.selected != id
        Task {
            do {
                try await model.call { try await designs.choose(selected: on ? id : nil, $0) }
                let name = draft?.name ?? ""
                model.show(on ? String(localized: "New apps will use “\(name)”.") : String(localized: "New apps will not use a design system."))
            } catch {
                self.error = describe(error)
            }
        }
    }

    private func setPublic(_ on: Bool) {
        Task {
            do {
                try await model.call { try await designs.setPublic(id, on, $0) }
                let name = original?.name ?? ""
                model.show(on ? String(localized: "\(name) is public. Other people on this server can use it.") : String(localized: "\(name) is private again."))
            } catch {
                self.error = describe(error)
            }
        }
    }

    private func delete() {
        Task {
            do {
                try await model.call { try await designs.delete(id, $0) }
                dismiss()
            } catch {
                self.error = describe(error)
            }
        }
    }

    private static func differs(_ a: DesignSystem, _ b: DesignSystem?) -> Bool {
        guard let b else { return true }
        return a.name != b.name || a.about != b.about || a.source != b.source || a.guide != b.guide
            || a.colors.map { [$0.name, $0.value, $0.usage] } != b.colors.map { [$0.name, $0.value, $0.usage] }
            || a.fonts.map { [$0.role, $0.family, $0.usage] } != b.fonts.map { [$0.role, $0.family, $0.usage] }
    }
}

private extension Array {
    subscript(safe i: Int) -> Element? { indices.contains(i) ? self[i] : nil }
}

// MARK: the composer's question

/// "Pick a design system for your apps": above the message box, from the person's
/// second app on, while the stage is empty and nothing was picked or skipped. It
/// never holds a request back; the answer is kept with the account.
struct DesignAsk: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    let session: StageSession

    private var designs: DesignSystems { model.designs }
    private var show: Bool {
        !designs.answered && session.shown == nil && session.answer.isEmpty && !session.busy
            && !model.apps.isEmpty && model.config.role.createsApps && !designs.systems.isEmpty
    }

    var body: some View {
        if show {
            VStack(alignment: .leading, spacing: 8) {
                Text("Pick a design system for your apps").font(.footnote).foregroundStyle(.secondary)
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(designs.systems.prefix(8), id: \.id) { ds in
                            Button { pick(ds) } label: {
                                HStack(spacing: 6) {
                                    Circle().fill(Color(css: ds.colors.first?.value ?? "") ?? .clear).frame(width: 10, height: 10)
                                    Text(ds.name).font(.callout)
                                }
                                .padding(.horizontal, 12).padding(.vertical, 6)
                                .background(.quaternary, in: Capsule())
                            }
                            .buttonStyle(.plain)
                            .accessibilityIdentifier("design-ask-\(ds.id)")
                        }
                    }
                }
                HStack(spacing: 8) {
                    Button("More…") { workbench.commandSheet = .designSystems }
                    Button("Skip it") { skip() }
                }
                .buttonStyle(.bordered).controlSize(.small)
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .themedSurface(RoundedRectangle(cornerRadius: 14))
            .accessibilityIdentifier("design-ask")
        }
    }

    private func pick(_ ds: DesignSystem) {
        Task {
            do {
                try await model.call { try await designs.choose(selected: ds.id, $0) }
                model.show(String(localized: "New apps will use “\(ds.name)”."))
            } catch { model.show(describe(error)) }
        }
    }

    private func skip() {
        Task {
            do {
                try await model.call { try await designs.choose(selected: designs.choice.selected, skipped: true, $0) }
                model.show(String(localized: "OK. You can pick one any time with /design-systems."))
            } catch { model.show(describe(error)) }
        }
    }
}
