import SwiftUI
import UniformTypeIdentifiers

// Saved layouts (the desktop's /layout): a whole screen of windows kept as a
// file, to open again later or share. The format is the desktop's, so a
// layout made on one opens on the other (`tinker_core::layouts`).

extension AppModel {
    /// The layouts folder in the app's documents (visible in Files).
    var layoutShelf: LayoutShelf {
        let folder = URL.documentsDirectory.appending(path: "Layouts", directoryHint: .isDirectory)
        return LayoutShelf(folder: folder.path(percentEncoded: false))
    }

    /// A layout's file, to share.
    func exportLayout(_ name: String) throws -> URL {
        let text = try layoutShelf.export(name: name)
        let url = FileManager.default.temporaryDirectory.appending(path: "\(name).\(layoutFileExtension())")
        try Data(text.utf8).write(to: url)
        return url
    }
}

extension UTType {
    /// `.tinker-layout` files.
    static var tinkerLayout: UTType { UTType(filenameExtension: layoutFileExtension()) ?? .json }
    /// `.tenkts-layout` files, from before the app was called Tinker; still opened.
    static var oldTinkerLayout: UTType { UTType(filenameExtension: "tenkts-layout") ?? .json }
}

extension Workbench {
    /// Open a saved layout on a new stage.
    func openLayout(_ name: String) {
        do {
            let layout = try model.layoutShelf.load(name: name)
            newApp()
            session(for: newDestination).openLayout(layout)
        } catch {
            model.show(describe(error))
        }
    }

    /// Add a layout file and open it.
    func importLayout(_ url: URL) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        do {
            let text = String(decoding: try Data(contentsOf: url), as: UTF8.self)
            let added = try model.layoutShelf.add(text: text)
            openLayout(added.name)
            model.show(added.renamed ? String(localized: "Added as “\(added.name)” (the name was taken).") : String(localized: "Added the layout “\(added.name)”."))
        } catch {
            model.show(String(localized: "Could not open the layout: \(describe(error))"))
        }
    }
}

/// The saved layouts: open, share or delete one.
struct LayoutsSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.dismiss) private var dismiss
    @State private var layouts: [LayoutSummary] = []
    @State private var shared: URL?

    var body: some View {
        NavigationStack {
            List {
 Group {
                ForEach(layouts, id: \.name) { l in
                    Button {
                        dismiss()
                        workbench.openLayout(l.name)
                    } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(l.name).font(.headline)
                            Text("\(l.windows) windows · saved \(l.saved)").font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    .swipeActions {
                        Button(role: .destructive) { delete(l.name) } label: { Label("Delete", systemImage: "trash") }
                        Button { share(l.name) } label: { Label("Share", systemImage: "square.and.arrow.up") }.tint(.blue)
                    }
                    .contextMenu {
                        Button { share(l.name) } label: { Label("Share…", systemImage: "square.and.arrow.up") }
                        Button(role: .destructive) { delete(l.name) } label: { Label("Delete", systemImage: "trash") }
                    }
                }
            }
 .themedRows()
}
.themedScreen()
            .overlay {
                if layouts.isEmpty {
                    ContentUnavailableView("No layouts yet", systemImage: "rectangle.3.group",
                                           description: Text("Open apps beside each other, then choose Save Layout… to keep the whole screen. Open a file… in the library adds a layout someone shared."))
                }
            }
            .navigationTitle("Layouts")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Menu {
                        Button { saveCurrent() } label: { Label("Save current layout…", systemImage: "rectangle.3.group") }
                            .disabled(currentSession == nil)
                        Button { importFile() } label: { Label("Import…", systemImage: "square.and.arrow.down") }
                    } label: { Label("More", systemImage: "ellipsis") }
                }
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
            .onAppear(perform: reload)
            .sheet(item: $shared) { url in ShareSheet(url: url).presentationDetents([.medium, .large]) }
        }
    }

    private func reload() { layouts = model.layoutShelf.list() }

    /// The stage on show, when it has something to save.
    private var currentSession: StageSession? {
        guard let d = workbench.selection else { return nil }
        let s = workbench.session(for: d)
        return s.panes.isEmpty ? nil : s
    }

    /// The name is asked at the window's root, so the sheet goes first.
    private func saveCurrent() {
        guard let s = currentSession else { return }
        dismiss()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { workbench.savingLayout = s }
    }

    private func importFile() {
        dismiss()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { workbench.importing = true }
    }

    private func share(_ name: String) {
        do { shared = try model.exportLayout(name) } catch { model.show(describe(error)) }
    }

    private func delete(_ name: String) {
        do {
            let file = try model.layoutShelf.delete(name: name)
            reload()
            model.show(String(localized: "Deleted “\(name)”."), action: String(localized: "Undo")) {
                _ = try? model.layoutShelf.add(text: file)
                reload()
            }
        } catch {
            model.show(describe(error))
        }
    }
}

/// Save Layout… in a menu: the name is asked by `SaveLayoutAlerts`, at the
/// window's root (an alert on a menu item goes away with the menu).
struct SaveLayoutButton: View {
    @Environment(Workbench.self) private var workbench
    let session: StageSession

    var body: some View {
        Button { workbench.savingLayout = session } label: { Label("Save Layout…", systemImage: "rectangle.3.group") }
            .disabled(session.panes.isEmpty)
    }
}

/// Asks for a name, then saves the screen as a layout (replacing one only when asked).
struct SaveLayoutAlerts: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @State private var name = ""
    @State private var taken: (StageSession, String)?

    func body(content: Content) -> some View {
        content
            .alert("Save Layout", isPresented: Binding(get: { workbench.savingLayout != nil },
                                                       set: { if !$0 { workbench.savingLayout = nil } }),
                   presenting: workbench.savingLayout) { session in
                TextField("Name", text: $name)
                Button("Save") { save(session, replace: false) }
                Button("Cancel", role: .cancel) {}
            } message: { _ in
                Text("Keeps this app and the windows beside it, to open again with Layouts.")
            }
            .onChange(of: workbench.savingLayout == nil) { _, closed in
                if !closed { name = workbench.savingLayout?.title ?? "" }
            }
            .alert("Replace “\(taken?.1 ?? "")”?", isPresented: Binding(get: { taken != nil }, set: { if !$0 { taken = nil } }),
                   presenting: taken) { pair in
                Button("Replace", role: .destructive) { name = pair.1; save(pair.0, replace: true) }
                Button("Cancel", role: .cancel) {}
            } message: { _ in
                Text("A layout with this name exists.")
            }
    }

    private func save(_ session: StageSession, replace: Bool) {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let wanted = trimmed.isEmpty ? "Layout" : trimmed
        do {
            if let saved = try session.saveLayout(named: wanted, replace: replace) {
                taken = nil
                model.show(String(localized: "Saved the layout “\(saved)”."))
            } else {
                // Asked once the first alert has gone.
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { taken = (session, wanted) }
            }
        } catch {
            model.show(describe(error))
        }
    }
}
