import SwiftUI

// The system prompt library (the desktop's `/prompt-select-system`): the
// built-in guides, Compact (the default) and Original, and the person's own
// prompts. The default one starts every request; the section about the device
// is always added after it. A prompt is never edited as a whole: it is put
// together on every request from its parts (`tinker_core::blocks`), each a
// block as it is, a block with the person's own text, or text of their own.

extension PromptEntry: Identifiable {}

struct SystemPromptsView: View {
    @Environment(AppModel.self) private var app
    @State private var entries: [PromptEntry] = []
    /// The prompt open in the editor.
    @State private var editing: PromptEntry?
    /// Naming a new prompt, which starts with the usual parts.
    @State private var creating = false
    /// Naming a new prompt: a copy of this one.
    @State private var copying: PromptEntry?
    @State private var renaming: PromptEntry?
    @State private var name = ""
    /// The prompt mode: only the parts a request needs (experimental), or all of them.
    @State private var auto = false
    /// With the automatic prompt: review the parts it picked before each request.
    @State private var reviewParts = false

    private var config: ModelConfig { app.config }

    var body: some View {
        List {
            Group {
                modeSection
                Section {
                    ForEach(entries) { e in
                        Button { editing = e } label: { row(e) }
                            .foregroundStyle(.primary)
                            .accessibilityIdentifier("prompt-\(e.name)")
                            .accessibilityValue(e.isDefault ? Text("In use") : Text(""))
                            .contextMenu { actions(e) }
                            .swipeActions(edge: .leading) {
                                if !e.isDefault {
                                    Button("Use") { change { try $0.setDefault(id: e.id) } }.tint(.accentColor)
                                }
                            }
                            .swipeActions(edge: .trailing) {
                                if !e.builtin {
                                    Button("Delete", role: .destructive) { change { try $0.delete(id: e.id) } }
                                }
                            }
                    }
                } footer: {
                    Text("The checked prompt is sent with every request. Tap one to read or edit it; touch and hold for more.")
                }
                Section("Added after it") {
                    Text(environmentSection(device: DeviceKind.promptName))
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                }
            }
            .themedRows()
        }
        .themedScreen()
        .navigationTitle("System prompts")
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button {
                    name = ""
                    creating = true
                } label: { Image(systemName: "plus") }
                    .accessibilityLabel("New prompt")
            }
        }
        .navigationDestination(item: $editing) { e in SystemPromptEditor(id: e.id) }
        .alert("New prompt", isPresented: $creating) {
            TextField("Name", text: $name)
            Button("Create") {
                if let id = change({ try $0.createNew(name: name) }) {
                    reload()
                    editing = entries.first { $0.id == id }
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("It starts with the usual parts: who the assistant is, how it responds and builds, its tools, themes and design systems. Add, change or take out parts as you like.")
        }
        .alert("Copy", isPresented: present($copying)) {
            TextField("Name", text: $name)
            Button("Create") {
                guard let from = copying else { return }
                if let id = change({ try $0.copy(id: from.id, name: name) }) {
                    reload()
                    editing = entries.first { $0.id == id }
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("It starts as a copy of \(copying?.name ?? "").")
        }
        .alert("Rename", isPresented: present($renaming)) {
            TextField("Name", text: $name)
            Button("Rename") { if let e = renaming { change { try $0.rename(id: e.id, name: name) } } }
            Button("Cancel", role: .cancel) {}
        }
        .onAppear(perform: reload)
        .task {
            auto = await app.autoPrompt()
            reviewParts = await app.reviewParts()
        }
    }

    /// Manual: the whole prompt goes with every request. Automatic: the prompt
    /// clarifier composes it from only the parts and tools a request needs.
    private var modeSection: some View {
        let mode = Binding(get: { auto }, set: { (on: Bool) in
            auto = on
            Task { await app.setAutoPrompt(on) }
        })
        return Section {
            Toggle("Automatic prompt", isOn: mode)
                .accessibilityIdentifier("auto-prompt")
            if auto {
                Toggle(isOn: Binding(get: { reviewParts }, set: { on in
                    reviewParts = on
                    Task { await app.setReviewParts(on) }
                })) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Review the prompt parts before each request")
                        Text("Off by default, and only with the automatic prompt. When on, every request you send first shows the parts of the prompt the prompt clarifier picked for it, then the ones it left out, and you can turn any of them on or off for that request.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                }
                .accessibilityIdentifier("review-parts")
            }
        } footer: {
            Text("The prompt clarifier composes each request's prompt from only the parts and tools it needs. Off: the whole prompt is sent with every request.")
        }
    }

    private func row(_ e: PromptEntry) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(e.name)
                Text(e.builtin ? (e.edited ? "Built in, edited · \(e.chars) characters" : "Built in · \(e.chars) characters")
                               : "\(e.chars) characters")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            if e.isDefault {
                Image(systemName: "checkmark").foregroundStyle(.tint).accessibilityHidden(true)
            }
        }
        .contentShape(Rectangle())
    }

    @ViewBuilder
    private func actions(_ e: PromptEntry) -> some View {
        if !e.isDefault {
            Button { change { try $0.setDefault(id: e.id) } } label: { Label("Use this prompt", systemImage: "checkmark.circle") }
        }
        Button { name = ""; copying = e } label: { Label("Duplicate…", systemImage: "plus.square.on.square") }
        if !e.builtin {
            Button { name = e.name; renaming = e } label: { Label("Rename…", systemImage: "pencil") }
            Button(role: .destructive) { change { try $0.delete(id: e.id) } } label: { Label("Delete", systemImage: "trash") }
        }
    }

    private func reload() { entries = config.prompts.list() }

    /// Change the library; a refusal (an empty name, say) is shown.
    @discardableResult
    private func change<T>(_ f: (PromptLibrary) throws -> T) -> T? {
        defer { reload() }
        do {
            return try config.changePrompts(f)
        } catch {
            app.show(describe(error))
            return nil
        }
    }

    private func present(_ item: Binding<PromptEntry?>) -> Binding<Bool> {
        Binding(get: { item.wrappedValue != nil }, set: { if !$0 { item.wrappedValue = nil } })
    }
}

/// A part of the prompt being edited, with an identity of its own for the list.
private struct PartRow: Identifiable {
    let id = UUID()
    var part: PromptPart
}

/// The heading a text starts with, for a part whose text was just changed.
private func heading(of text: String) -> (title: String?, level: UInt32) {
    let first = text.prefix { $0 != "\n" }
    let hashes = first.prefix { $0 == "#" }
    guard (1...6).contains(hashes.count), first.dropFirst(hashes.count).first == " " else { return (nil, 0) }
    return (first.dropFirst(hashes.count).trimmingCharacters(in: .whitespaces), UInt32(hashes.count))
}

/// One prompt as its parts: move, edit, add and take out parts, or bring an
/// edited block back to the built-in one. Saved when you leave. A built-in
/// prompt left as it came follows updates to it.
struct SystemPromptEditor: View {
    let id: String
    @Environment(AppModel.self) private var app
    @State private var rows: [PartRow] = []
    @State private var blocks: [PromptBlock] = []
    @State private var isDefault = false
    @State private var dirty = false
    /// The part open in its own editor.
    @State private var editing: UUID?

    private var config: ModelConfig { app.config }
    private var builtin: String? { config.prompts.builtinText(id: id) }
    private var text: String { rows.map(\.part.text).joined() }

    var body: some View {
        List {
            Group {
                Section {
                    ForEach(rows) { r in
                        Button { editing = r.id } label: { label(r.part) }
                            .foregroundStyle(.primary)
                            .accessibilityIdentifier("part-\(r.part.block ?? "own")")
                            .contextMenu { actions(r) }
                            .swipeActions(edge: .trailing) {
                                Button("Remove", role: .destructive) { remove(r.id) }
                            }
                    }
                    .onMove { rows.move(fromOffsets: $0, toOffset: $1); dirty = true }
                    .onDelete { rows.remove(atOffsets: $0); dirty = true }
                } footer: {
                    Text("The prompt is put together from these parts, in order, for every request. Blocks you use as they are get the improvements of new versions; edited ones keep your text.")
                }
                Section {
                    NavigationLink {
                        BlockPicker(blocks: blocks, used: Set(rows.compactMap(\.part.block))) { add($0) }
                    } label: { Label("Add block", systemImage: "plus.square") }
                        .accessibilityIdentifier("add-block")
                    Button {
                        let new = PromptPart(block: nil, text: "# \(String(localized: "New part"))\n\n", edited: false,
                                             title: String(localized: "New part"), level: 1)
                        let row = PartRow(part: new)
                        rows.append(row)
                        dirty = true
                        editing = row.id
                    } label: { Label("New part", systemImage: "text.badge.plus") }
                        .accessibilityIdentifier("new-part")
                }
                Section {
                    NavigationLink {
                        SentPromptView(text: sent)
                    } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("The prompt as sent")
                            Text("\(sent.count) characters · ~\(sent.count / 4) tokens")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    if isDefault {
                        Label("Sent with every request", systemImage: "checkmark.circle.fill")
                            .foregroundStyle(.secondary)
                    }
                    if let builtin, text != builtin {
                        Button("Reset to built-in", role: .destructive) {
                            do {
                                try config.changePrompts { try $0.save(id: id, text: "") }
                                dirty = false
                                load()
                            } catch { app.show(describe(error)) }
                        }
                    }
                } footer: {
                    Text("Tokens are estimated at about 4 characters each; the model's own count differs a little. In the automatic mode a request gets only the parts it needs.")
                }
            }
            .themedRows()
        }
        .themedScreen()
        .navigationTitle(config.prompts.name(id: id) ?? "")
        .toolbar {
            ToolbarItem(placement: .primaryAction) { EditButton() }
            if !isDefault {
                ToolbarItem(placement: .primaryAction) {
                    Button("Use this prompt") {
                        save()
                        try? config.changePrompts { try $0.setDefault(id: id) }
                        isDefault = true
                    }
                }
            }
        }
        .navigationDestination(item: $editing) { rowID in
            let part = rows.first { $0.id == rowID }?.part
            PartEditor(initial: part?.text ?? "", block: part?.block.flatMap(blockText), blockID: part?.block,
                       markers: part?.block == nil ? markers : []) {
                set($0, of: rowID)
            }
        }
        .onAppear { if rows.isEmpty { load() } }
        .onDisappear(perform: save)
    }

    /// The markers a part of the person's own may hold, with their values now.
    private var markers: [PromptMarker] {
        let model = if case .success(let s) = config.resolve() { s.model } else { "" }
        return promptMarkers(device: DeviceKind.promptName,
                             model: model, folders: app.folders.names)
    }

    /// What the model gets: the parts, then the section about the device.
    private var sent: String {
        text.trimmingCharacters(in: .whitespacesAndNewlines) + "\n\n"
            + environmentSection(device: DeviceKind.promptName)
    }

    private func label(_ p: PromptPart) -> some View {
        let (title, level) = (p.title, p.level)
        let details = [
            p.block ?? String(localized: "your own text"),
            p.edited ? String(localized: "edited") : nil,
            String(localized: "\(p.text.count) characters"),
        ].compactMap { $0 }.joined(separator: " · ")
        return VStack(alignment: .leading, spacing: 2) {
            Text(title ?? String(localized: "Text before the first heading"))
            Text(details).font(.caption).foregroundStyle(.secondary)
        }
        .padding(.leading, CGFloat(max(0, Int(level) - 1)) * 14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }

    @ViewBuilder
    private func actions(_ r: PartRow) -> some View {
        Button { editing = r.id } label: { Label("Edit", systemImage: "pencil") }
        if r.part.edited, let b = r.part.block, let original = blockText(b) {
            Button { set(original, of: r.id) } label: { Label("Use built-in", systemImage: "arrow.uturn.backward") }
        }
        if let i = rows.firstIndex(where: { $0.id == r.id }) {
            if i > 0 {
                Button { rows.swapAt(i, i - 1); dirty = true } label: { Label("Move up", systemImage: "arrow.up") }
            }
            if i < rows.count - 1 {
                Button { rows.swapAt(i, i + 1); dirty = true } label: { Label("Move down", systemImage: "arrow.down") }
            }
        }
        Button(role: .destructive) { remove(r.id) } label: { Label("Remove", systemImage: "trash") }
    }

    private func blockText(_ id: String) -> String? { blocks.first { $0.id == id }?.text }

    /// A part's text changed: whether it still is its block's, and its heading, follow.
    private func set(_ new: String, of rowID: UUID) {
        guard let i = rows.firstIndex(where: { $0.id == rowID }), rows[i].part.text != new else { return }
        var p = rows[i].part
        p.text = new
        p.edited = p.block.flatMap(blockText).map { $0 != new } ?? false
        (p.title, p.level) = heading(of: new)
        rows[i].part = p
        dirty = true
    }

    private func remove(_ rowID: UUID) {
        rows.removeAll { $0.id == rowID }
        dirty = true
    }

    private func add(_ b: PromptBlock) {
        rows.append(PartRow(part: PromptPart(block: b.id, text: b.text, edited: false, title: b.title, level: b.level)))
        dirty = true
    }

    private func load() {
        blocks = config.prompts.blocks()
        rows = config.prompts.parts(id: id).map(PartRow.init)
        isDefault = config.prompts.defaultId() == id
    }

    private func save() {
        guard dirty else { return }
        do {
            try config.changePrompts { try $0.saveParts(id: id, parts: rows.map(\.part)) }
            dirty = false
        } catch {
            app.show(describe(error))
        }
    }
}

/// One part's text. Use built-in puts a block's own text back. A part of the
/// person's own lists the markers it may hold (`<now/>`…); tapping one adds it.
private struct PartEditor: View {
    @State private var text: String
    let block: String?
    let blockID: String?
    let markers: [PromptMarker]
    let changed: (String) -> Void

    init(initial: String, block: String?, blockID: String?, markers: [PromptMarker], changed: @escaping (String) -> Void) {
        _text = State(initialValue: initial)
        self.block = block
        self.blockID = blockID
        self.markers = markers
        self.changed = changed
    }

    var body: some View {
        Form {
            Group {
                Section {
                    TextEditor(text: $text)
                        .font(.callout.monospaced())
                        .frame(minHeight: 320)
                        .accessibilityIdentifier("system-prompt")
                } footer: {
                    Text([blockID ?? String(localized: "your own text"),
                          block.map { $0 != text } == true ? String(localized: "edited") : nil,
                          String(localized: "\(text.count) characters")]
                        .compactMap { $0 }.joined(separator: " · "))
                }
                if let block {
                    Section {
                        Button("Use built-in", role: .destructive) { text = block }
                            .disabled(text == block)
                    }
                }
                if !markers.isEmpty {
                    Section {
                        ForEach(markers, id: \.name) { m in
                            Button { text += "<\(m.name)/>" } label: {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(verbatim: "<\(m.name)/>").font(.callout.monospaced())
                                    Text(markerDescription(m.name)).font(.footnote)
                                    Text(m.value.map { String(localized: "now: \($0)") } ?? String(localized: "set by each request"))
                                        .font(.footnote).foregroundStyle(.secondary)
                                }
                            }
                        }
                    } header: {
                        Text("Markers")
                    } footer: {
                        Text("Each request replaces these with what they stand for. Tap one to add it at the end.")
                    }
                }
            }
            .themedRows()
        }
        .themedScreen()
        .onChange(of: text) { _, new in changed(new) }
        .navigationTitle(String(localized: "Part · \(heading(of: text).title ?? String(localized: "Text before the first heading"))"))
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// What a marker stands for, in the interface's language.
private func markerDescription(_ name: String) -> String {
    switch name {
    case "now": String(localized: "the date and time, to the minute")
    case "date": String(localized: "today's date")
    case "time": String(localized: "the time, in hours and minutes")
    case "weekday": String(localized: "the day of the week")
    case "timezone": String(localized: "the time zone, as an offset from UTC")
    case "window_count": String(localized: "how many windows are on screen (0 when nothing is)")
    case "language": String(localized: "the interface language")
    case "theme": String(localized: "the theme the user picked")
    case "model": String(localized: "the model answering")
    case "os": String(localized: "the operating system")
    case "shell": String(localized: "the shell run_command uses")
    case "home": String(localized: "the home directory")
    case "folders": String(localized: "the shared folders' names")
    case "tools": String(localized: "the tools offered to the model")
    default: name
    }
}

/// The blocks a part can be made from: those the prompt does not have yet first.
private struct BlockPicker: View {
    let blocks: [PromptBlock]
    let used: Set<String>
    let pick: (PromptBlock) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var search = ""

    var body: some View {
        let shown = blocks.filter { search.isEmpty || $0.id.localizedCaseInsensitiveContains(search)
            || ($0.title ?? "").localizedCaseInsensitiveContains(search) }
        List {
            Group {
                ForEach([false, true], id: \.self) { alreadyUsed in
                    let list = shown.filter { used.contains($0.id) == alreadyUsed }
                    if !list.isEmpty {
                        Section(alreadyUsed ? "In this prompt" : "Not in this prompt yet") {
                            ForEach(list, id: \.id) { b in
                                Button { pick(b); dismiss() } label: {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(b.title ?? String(localized: "Text before the first heading"))
                                        Text(([b.id] + (b.usedBy.isEmpty ? [] : ["(" + b.usedBy.joined(separator: ", ") + ")"]))
                                            .joined(separator: " "))
                                            .font(.caption).foregroundStyle(.secondary)
                                    }
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .contentShape(Rectangle())
                                }
                                .foregroundStyle(.primary)
                                .accessibilityIdentifier("block-\(b.id)")
                            }
                        }
                    }
                }
            }
            .themedRows()
        }
        .themedScreen()
        .searchable(text: $search)
        .navigationTitle("Add block")
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// The prompt as the model gets it, to read and copy.
private struct SentPromptView: View {
    let text: String

    var body: some View {
        ScrollView {
            Text(text)
                .font(.caption.monospaced())
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding()
        }
        .themedScreen()
        .navigationTitle("The prompt as sent")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button { UIPasteboard.general.string = text } label: { Label("Copy", systemImage: "doc.on.doc") }
            }
        }
    }
}
