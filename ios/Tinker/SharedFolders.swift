import SwiftUI
import UniformTypeIdentifiers

// Shared folders (the desktop's /folders): folders the person picks in Files,
// which the model (folder_list, folder_search, folder_read, folder_write,
// folder_delete) and apps (tinker.folder) can use. Reading and adding files
// run freely, deleting asks every time; every path stays inside its folder
// (tinker_core::folders). The app keeps a bookmark of each folder and holds
// access to it only while a call runs.

@MainActor
@Observable
final class SharedFolders {
    struct Entry: Codable, Identifiable, Equatable {
        /// The name the model and apps use.
        var name: String
        /// Where it is, for the person.
        var place: String
        var bookmark: Data
        var id: String { name }
    }

    private(set) var entries: [Entry] = []
    private let key = "sharedFolders"

    /// The folder tools (the desktop's names).
    static let tools: Set<String> = ["list_folders", "folder_list", "folder_search", "folder_read", "folder_write", "folder_delete"]

    init() {
        if let data = UserDefaults.standard.data(forKey: key),
           let list = try? JSONDecoder().decode([Entry].self, from: data) {
            entries = list
        }
        // UI tests cannot use the Files picker: they share a folder of the app's own.
        if ProcessInfo.processInfo.environment["TINKER_TEST_SHARED_FOLDER"] != nil, !names.contains("testfolder") {
            let url = URL.documentsDirectory.appending(path: "Test folder", directoryHint: .isDirectory)
            try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
            try? add(url, name: "testfolder")
        } else {
            seedDefaults()
        }
    }

    /// The desktop starts with Pictures and Documents shared (`store::files::default_folders`), once:
    /// after that the list belongs to the person, even if they empty it. Here they are the app's own
    /// Documents folder, which Files shows under On My iPhone > Tinker, and a Pictures folder in it.
    private func seedDefaults() {
        let seeded = "sharedFoldersSeeded"
        guard !UserDefaults.standard.bool(forKey: seeded) else { return }
        UserDefaults.standard.set(true, forKey: seeded)
        let documents = URL.documentsDirectory
        let pictures = documents.appending(path: "Pictures", directoryHint: .isDirectory)
        try? FileManager.default.createDirectory(at: pictures, withIntermediateDirectories: true)
        for (name, url, place) in [("pictures", pictures, "Documents/Pictures"), ("documents", documents, "Documents")]
        where !names.contains(name) {
            guard let bookmark = try? url.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil) else { continue }
            entries.append(Entry(name: name, place: place, bookmark: bookmark))
        }
        entries.sort { $0.name < $1.name }
        save()
    }

    var names: [String] { entries.map(\.name) }

    /// Share a folder picked in Files under `name` (made safe; a number is added when taken).
    func add(_ url: URL, name raw: String) throws {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let bookmark = try url.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil)
        var name = folderName(raw: raw)
        if name.isEmpty { name = folderName(raw: url.lastPathComponent) }
        if name.isEmpty { name = "folder" }
        let base = name
        var n = 2
        while entries.contains(where: { $0.name == name }) {
            name = "\(base)-\(n)"
            n += 1
        }
        entries.append(Entry(name: name, place: url.lastPathComponent, bookmark: bookmark))
        save()
    }

    func remove(_ name: String) {
        entries.removeAll { $0.name == name }
        save()
    }

    private func save() {
        UserDefaults.standard.set(try? JSONEncoder().encode(entries), forKey: key)
    }

    /// Run a folder tool with access to every shared folder held while it runs.
    func run(_ tool: String, input: String) async throws -> String {
        try await withAccess { folders in try folderTool(tool: tool, input: input, folders: folders) }
    }

    /// Run `body` off the main thread with every shared folder, holding access to them while it runs.
    func withAccess<T: Sendable>(_ body: @escaping @Sendable ([SharedFolder]) throws -> T) async throws -> T {
        var urls: [URL] = []
        var folders: [SharedFolder] = []
        for (i, e) in entries.enumerated() {
            var stale = false
            guard let url = try? URL(resolvingBookmarkData: e.bookmark, options: [], relativeTo: nil, bookmarkDataIsStale: &stale) else {
                continue
            }
            if stale, let fresh = try? url.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil) {
                entries[i].bookmark = fresh
                save()
            }
            if url.startAccessingSecurityScopedResource() { urls.append(url) }
            folders.append(SharedFolder(name: e.name, path: url.path(percentEncoded: false)))
        }
        defer { for url in urls { url.stopAccessingSecurityScopedResource() } }
        return try await Task.detached { try body(folders) }.value
    }
}

extension StageSession {
    /// A folder tool from the model or an app. Deleting asks every time.
    func runFolderTool(_ name: String, _ args: [String: Any], fromModel: Bool) async throws -> Any? {
        if name == "folder_delete" {
            let what = "\(args["folder"] as? String ?? "")/\(args["path"] as? String ?? "")"
            guard await model.approve(String(localized: "Delete a file"), detail: what, longerLabel: "", key: "folder:delete:\(what)",
                                      session: self, fromModel: fromModel) else {
                throw APIError.server("The user denied deleting the file.")
            }
        }
        let input = String(decoding: try JSONSerialization.data(withJSONObject: args), as: UTF8.self)
        let out = try await model.folders.run(name, input: input)
        return try JSONSerialization.jsonObject(with: Data(out.utf8))
    }
}

/// Settings → Shared folders.
struct SharedFoldersView: View {
    @Environment(AppModel.self) private var model
    @State private var picking = false
    @State private var picked: URL?
    @State private var name = ""

    var body: some View {
        List {
 Group {
            Section {
                ForEach(model.folders.entries) { e in
                    LabeledContent(e.name, value: e.place)
                        .swipeActions {
                            Button(role: .destructive) { model.folders.remove(e.name) } label: { Label("Stop sharing", systemImage: "folder.badge.minus") }
                        }
                }
                Button { picking = true } label: { Label("Share a folder…", systemImage: "folder.badge.plus") }
            } footer: {
                Text("The assistant and your apps can list, search, read and add files in these folders, and nothing outside them. Deleting a file asks every time. Swipe a folder to stop sharing it.")
            }
        }
 .themedRows()
}
.themedScreen()
        .navigationTitle("Shared folders")
        .fileImporter(isPresented: $picking, allowedContentTypes: [.folder]) { result in
            if case .success(let url) = result {
                picked = url
                name = folderName(raw: url.lastPathComponent)
            }
        }
        .alert("Name for the folder", isPresented: Binding(get: { picked != nil }, set: { if !$0 { picked = nil } }), presenting: picked) { url in
            TextField("Name", text: $name)
            Button("Share") {
                do { try model.folders.add(url, name: name) } catch { model.show(String(localized: "Could not share it: \(describe(error))")) }
            }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text("The assistant and apps use this name.")
        }
    }
}
