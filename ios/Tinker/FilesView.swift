import SwiftUI
import UIKit
import UniformTypeIdentifiers

// Stored files (the desktop's /files): the files apps and the model keep in the
// library, in folders like on a disk. Browse the folders (a tree beside the list
// on a wide screen), search them all, add files or a whole folder from Files, make,
// rename, move and delete folders and files, open one in Quick Look, share it,
// attach it to the next message, turn a HEIC picture into a JPG, edit its name,
// description and tags.

/// A stored file as the server lists it (`vfile_list`, `vfile_folder`).
struct StoredFile: Identifiable, Equatable {
    let id: Int
    var name: String
    /// The folder it is in; nil is the root.
    let folderId: Int?
    let mime: String
    let kind: String
    let size: Int
    let created: Date
    let source: String
    var description: String
    var tags: [String]

    init?(_ any: Any) {
        guard let o = any as? [String: Any], let id = o["id"] as? Int else { return nil }
        self.id = id
        name = o["name"] as? String ?? "file"
        folderId = o["folder_id"] as? Int
        mime = o["mime"] as? String ?? ""
        kind = o["kind"] as? String ?? mime
        size = o["size"] as? Int ?? 0
        created = Date(timeIntervalSince1970: TimeInterval(o["created_at"] as? Int ?? 0))
        source = o["source"] as? String ?? ""
        description = o["description"] as? String ?? ""
        tags = o["tags"] as? [String] ?? []
    }

    var detail: String {
        var parts = [kind, ByteCountFormatter.string(fromByteCount: Int64(size), countStyle: .file),
                     created.formatted(date: .abbreviated, time: .omitted)]
        if !source.isEmpty { parts.append(source) }
        if !tags.isEmpty { parts.append(tags.map { "#\($0)" }.joined(separator: " ")) }
        return parts.joined(separator: " · ")
    }

    var isHEIC: Bool { ["heic", "heif"].contains((name as NSString).pathExtension.lowercased()) }
}

/// A folder of stored files (`vfolders`); folders nest.
struct StoredFolder: Identifiable, Hashable {
    let id: Int
    let parent: Int?
    var name: String

    init?(_ any: Any) {
        guard let o = any as? [String: Any], let id = o["id"] as? Int else { return nil }
        self.id = id
        parent = o["parent_id"] as? Int
        name = o["name"] as? String ?? "folder"
    }
}

extension Array where Element == StoredFolder {
    /// The folders directly inside `parent` (nil: the root), by name.
    func children(of parent: Int?) -> [StoredFolder] {
        filter { $0.parent == parent }.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }

    /// From the root down to the folder `id`.
    func trail(to id: Int?) -> [StoredFolder] {
        var out: [StoredFolder] = []
        var next = id
        while let n = next, let f = first(where: { $0.id == n }), out.count < 64 {
            out.insert(f, at: 0)
            next = f.parent
        }
        return out
    }

    /// `id` and everything below it.
    func subtree(of id: Int) -> Set<Int> {
        var out: Set<Int> = [id]
        var todo = [id]
        while let n = todo.popLast() {
            for c in self where c.parent == n && !out.contains(c.id) {
                out.insert(c.id)
                todo.append(c.id)
            }
        }
        return out
    }
}

extension APIClient {
    func updateFile(_ id: Int, name: String, description: String, tags: [String]) async throws {
        _ = try await rpcJSON("vfile_update", [id, name, description, tags])
    }

    private func at(_ folder: Int?) -> Any { folder.map { $0 as Any } ?? NSNull() }

    func folders() async throws -> [StoredFolder] {
        ((try await rpcJSON("vfolders", [])) as? [Any] ?? []).compactMap(StoredFolder.init)
    }

    /// The files directly in a folder (nil: the root).
    func files(in folder: Int?) async throws -> [Any] {
        (try await rpcJSON("vfile_folder", [at(folder)]) as? [Any]) ?? []
    }

    /// One page of the files in a folder, or of the ones that fit `query`, by name. A server
    /// from before pages has only the whole list.
    func filePage(folder: Int?, query: String, offset: Int = 0) async throws -> (files: [Any], next: Int?) {
        let asked: [String: Any] = ["folder": at(folder), "q": query, "limit": 200, "offset": offset]
        if let page = try? await rpcJSON("vfile_page", [asked]) as? [String: Any], let files = page["files"] as? [Any] {
            return (files, page["next"] as? Int)
        }
        if query.isEmpty { return (try await files(in: folder), nil) }
        return (try await fileList(query: query, mime: "", tag: "", limit: 500), nil)
    }

    /// The folder `name` in `parent`, and whether it is new.
    func createFolder(in parent: Int?, name: String) async throws -> (StoredFolder, Bool) {
        guard let pair = try await rpcJSON("vfolder_create", [at(parent), name]) as? [Any], pair.count == 2,
              let folder = StoredFolder(pair[0]) else { throw APIError.server(String(localized: "Unexpected answer from the server.")) }
        return (folder, pair[1] as? Bool ?? true)
    }

    /// The folder at `path` (names from `parent`, or the root), the folders on the way made when missing.
    func placeFolder(_ path: [String], under parent: Int? = nil) async throws -> Int? {
        var folder = parent
        for name in path where !name.isEmpty { folder = try await createFolder(in: folder, name: name).0.id }
        return folder
    }

    func renameFolder(_ id: Int, to name: String) async throws { _ = try await rpcJSON("vfolder_rename", [id, name]) }
    func moveFolder(_ id: Int, to parent: Int?) async throws { _ = try await rpcJSON("vfolder_move", [id, at(parent)]) }
    func deleteFolder(_ id: Int) async throws { _ = try await rpcJSON("vfolder_delete", [id]) }
    func moveFile(_ id: Int, to folder: Int?) async throws { _ = try await rpcJSON("vfile_move", [id, at(folder)]) }

    /// Stored files (one, or a list) as the tools show them: `folder`, the path of the folder
    /// each is in, in place of `folder_id`.
    func withFolders(_ files: Any) async throws -> Any? {
        let all = (try await rpcJSON("vfolders", [])) ?? []
        let list = try JSONSerialization.data(withJSONObject: files, options: [.fragmentsAllowed])
        let tree = try JSONSerialization.data(withJSONObject: all, options: [.fragmentsAllowed])
        let out = try filesWithFolders(filesJson: String(decoding: list, as: UTF8.self),
                                       foldersJson: String(decoding: tree, as: UTF8.self))
        return try JSONSerialization.jsonObject(with: Data(out.utf8))
    }

    /// `GET /v1/export`: the whole library as a SQLite file.
    func exportLibrary() async throws -> Data {
        try await request("v1/export", auth: true)
    }

    /// `POST /v1/merge`: add everything from a library file; answers what was added.
    func mergeLibrary(_ data: Data) async throws -> [String: Any] {
        var req = URLRequest(url: base.appendingPathComponent("v1/merge"))
        req.httpMethod = "POST"
        req.httpBody = data
        req.timeoutInterval = 600
        req.setValue("application/octet-stream", forHTTPHeaderField: "Content-Type")
        APIClient.identify(&req)
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        let (body, resp) = try await URLSession.shared.data(for: req)
        let status = (resp as? HTTPURLResponse)?.statusCode ?? 0
        if status == 401 || status == 403 { throw APIError.signedOut }
        guard let obj = try? JSONSerialization.jsonObject(with: body) as? [String: Any] else {
            throw APIError.server(String(decoding: body.prefix(300), as: UTF8.self))
        }
        if let err = obj["error"] as? [String: Any] { throw APIError.server(err["message"] as? String ?? "Failed.") }
        return obj["ok"] as? [String: Any] ?? [:]
    }
}

/// What the name alert is asking for.
private enum NameTask: Identifiable {
    case newFolder
    case rename(StoredFolder)

    var id: String {
        switch self {
        case .newFolder: "new"
        case .rename(let f): "rename-\(f.id)"
        }
    }
}

/// A file or folder being moved: where to is picked in the tree.
private enum Moving: Identifiable {
    case file(StoredFile)
    case folder(StoredFolder)

    var id: String {
        switch self {
        case .file(let f): "file-\(f.id)"
        case .folder(let f): "folder-\(f.id)"
        }
    }

    var name: String {
        switch self {
        case .file(let f): f.name
        case .folder(let f): f.name
        }
    }
}

struct FilesView: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.dismiss) private var dismiss
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var folders: [StoredFolder] = []
    @State private var files: [StoredFile] = []
    @State private var nextFiles: Int?
    @State private var loadingMore = false
    /// The folder shown; nil is the root.
    @State private var current: Int?
    @State private var query = ""
    @State private var loading = false
    @State private var adding = false
    @State private var importing = false
    @State private var jumping = false
    @State private var editing: StoredFile?
    @State private var deleting: StoredFile?
    @State private var deletingFolder: StoredFolder?
    @State private var naming: NameTask?
    @State private var nameText = ""
    @State private var moving: Moving?

    private var searching: Bool { !query.trimmingCharacters(in: .whitespaces).isEmpty }
    private var subfolders: [StoredFolder] { searching ? [] : folders.children(of: current) }
    private var title: String { folders.first { $0.id == current }?.name ?? String(localized: "Stored Files") }
    private var tree: Bool { sizeClass == .regular }

    var body: some View {
        NavigationStack {
            HStack(spacing: 0) {
                if tree {
                    FolderTreeList(folders: folders, selection: $current)
                        .frame(width: 220)
                        .accessibilityIdentifier("folder-tree")
                    Divider()
                }
                list
            }
            // While pictures added here are made fit to store (a large photo takes a while to make
            // smaller): the fire over the list, as on the desktop.
            .overlay { if let note = model.processingPictures { FireVeil(label: note) } }
            .animation(.default, value: model.processingPictures)
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
                ToolbarItemGroup(placement: .topBarLeading) {
                    Menu {
                        Button { adding = true } label: { Label("Add files", systemImage: "doc.badge.plus") }
                        Button { importing = true } label: { Label("Import Folder…", systemImage: "folder.badge.plus") }
                        Button { nameText = ""; naming = .newFolder } label: { Label("New Folder…", systemImage: "folder.badge.plus") }
                    } label: { Image(systemName: "plus") }
                        .accessibilityLabel("Add")
                        .accessibilityIdentifier("files-add")
                    if let up = folders.first(where: { $0.id == current }) {
                        Button { current = up.parent } label: { Image(systemName: "chevron.backward") }
                            .accessibilityLabel("Up")
                            .accessibilityIdentifier("files-up")
                    }
                    if !tree && !folders.isEmpty {
                        Button { jumping = true } label: { Image(systemName: "folder") }
                            .accessibilityLabel("Folders")
                            .accessibilityIdentifier("files-folders")
                    }
                }
            }
            .fileImporter(isPresented: $adding, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
                if case .success(let urls) = result { Task { await add(urls) } }
            }
            .fileImporter(isPresented: $importing, allowedContentTypes: [.folder]) { result in
                if case .success(let url) = result { Task { await importFolder(url) } }
            }
            .sheet(item: $editing) { f in
                FileEditor(file: f) { name, description, tags in
                    Task {
                        do {
                            try await model.call { try await $0.updateFile(f.id, name: name, description: description, tags: tags) }
                            await load()
                        } catch {
                            model.show(describe(error))
                        }
                    }
                }
            }
            .sheet(item: $moving) { item in
                MoveSheet(folders: folders, item: item, current: current) { dest in move(item, to: dest) }
            }
            .sheet(isPresented: $jumping) {
                NavigationStack {
                    FolderTreeList(folders: folders, selection: Binding(get: { current }, set: { current = $0; jumping = false }))
                        .navigationTitle("Folders")
                        .navigationBarTitleDisplayMode(.inline)
                        .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { jumping = false } } }
                }
                .presentationDetents([.medium, .large])
            }
            .alert(naming.map(nameTitle) ?? "", isPresented: Binding(get: { naming != nil }, set: { if !$0 { naming = nil } }),
                   presenting: naming) { task in
                TextField("Name", text: $nameText)
                Button("Cancel", role: .cancel) {}
                Button(nameButton(task)) { commitName(task) }
            }
            .confirmationDialog("Delete “\(deleting?.name ?? "")”?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                                titleVisibility: .visible, presenting: deleting) { f in
                Button("Delete", role: .destructive) {
                    Task {
                        _ = try? await model.call { try await $0.deleteFile(f.id) }
                        await load()
                    }
                }
            } message: { _ in
                Text("Apps that use it will not find it any more.")
            }
            .confirmationDialog("Delete “\(deletingFolder?.name ?? "")” and everything in it?",
                                isPresented: Binding(get: { deletingFolder != nil }, set: { if !$0 { deletingFolder = nil } }),
                                titleVisibility: .visible, presenting: deletingFolder) { f in
                Button("Delete", role: .destructive) {
                    Task {
                        do {
                            try await model.call { try await $0.deleteFolder(f.id) }
                            if folders.subtree(of: f.id).contains(current ?? -1) { current = f.parent }
                        } catch {
                            model.show(describe(error))
                        }
                        await load()
                    }
                }
            } message: { _ in
                Text("The folders and files in it are deleted too. Apps that use them will not find them any more.")
            }
        }
    }

    private var list: some View {
        List {
            ForEach(subfolders) { f in
                Button { current = f.id } label: { folderRow(f) }
                    .buttonStyle(.plain)
                    .contextMenu {
                        Button { current = f.id } label: { Label("Open", systemImage: "folder") }
                        Button { nameText = f.name; naming = .rename(f) } label: { Label("Rename…", systemImage: "pencil") }
                        Button { moving = .folder(f) } label: { Label("Move to…", systemImage: "folder.badge.gearshape") }
                        Button(role: .destructive) { deletingFolder = f } label: { Label("Delete", systemImage: "trash") }
                    }
                    .swipeActions {
                        Button(role: .destructive) { deletingFolder = f } label: { Label("Delete", systemImage: "trash") }
                    }
            }
            ForEach(files) { f in
                Button { open(f) } label: { row(f) }
                    .buttonStyle(.plain)
                    .task { await moreFiles(after: f) }
                    .contextMenu {
                        Button { open(f) } label: { Label("Open", systemImage: "eye") }
                        if let stage = workbench.front {
                            Button { attach(f, to: stage) } label: { Label("Attach to Message", systemImage: "paperclip") }
                        }
                        if f.isHEIC {
                            Button { convert(f) } label: { Label("Convert to JPG", systemImage: "photo") }
                        }
                        Button { share(f) } label: { Label("Share…", systemImage: "square.and.arrow.up") }
                        Button { editing = f } label: { Label("Edit…", systemImage: "pencil") }
                        Button { moving = .file(f) } label: { Label("Move to…", systemImage: "folder.badge.gearshape") }
                        Button(role: .destructive) { deleting = f } label: { Label("Delete", systemImage: "trash") }
                    }
                    .swipeActions {
                        Button(role: .destructive) { deleting = f } label: { Label("Delete", systemImage: "trash") }
                        Button { share(f) } label: { Label("Share", systemImage: "square.and.arrow.up") }.tint(.blue)
                    }
            }
        }
        .themedRows()
        .themedScreen()
        .overlay {
            if files.isEmpty && subfolders.isEmpty && !loading {
                if !searching {
                    ContentUnavailableView(current == nil ? "No stored files" : "This folder is empty", systemImage: "doc",
                                           description: Text("Files apps and the assistant save show up here. Add some with +."))
                } else {
                    ContentUnavailableView.search(text: query)
                }
            }
        }
        .searchable(text: $query, prompt: "Search files")
        .task(id: query) {
            try? await Task.sleep(for: .milliseconds(250))
            await load()
        }
        .onChange(of: current) { _, _ in Task { await load() } }
        .refreshable { await load() }
    }

    private func folderRow(_ f: StoredFolder) -> some View {
        HStack(spacing: 12) {
            Image(systemName: "folder.fill").font(.title2).foregroundStyle(.tint).frame(width: 32)
            Text(f.name).font(.headline).lineLimit(1)
            Spacer(minLength: 0)
            Image(systemName: "chevron.right").font(.caption).foregroundStyle(.tertiary)
        }
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("folder-\(f.name)")
    }

    private func row(_ f: StoredFile) -> some View {
        HStack(spacing: 12) {
            Image(systemName: icon(f.mime)).font(.title2).foregroundStyle(.tint).frame(width: 32)
            VStack(alignment: .leading, spacing: 2) {
                Text(f.name).font(.headline).lineLimit(1)
                Text(f.detail).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                if searching, let place = path(of: f.folderId) {
                    Label(place, systemImage: "folder").font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                if !f.description.isEmpty {
                    Text(f.description).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                }
            }
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("file-\(f.name)")
    }

    /// Where a file is, for search results: its folders from the root (nil in the root).
    private func path(of folder: Int?) -> String? {
        let names = folders.trail(to: folder).map(\.name)
        return names.isEmpty ? nil : names.joined(separator: " / ")
    }

    private func icon(_ mime: String) -> String {
        if mime.hasPrefix("image/") { return "photo" }
        if mime.hasPrefix("audio/") { return "waveform" }
        if mime.hasPrefix("video/") { return "film" }
        if mime == "application/pdf" { return "doc.richtext" }
        if mime.hasPrefix("text/") || mime.contains("json") { return "doc.text" }
        return "doc"
    }

    private func load() async {
        loading = true
        defer { loading = false }
        if let all = try? await model.call({ try await $0.folders() }) {
            folders = all
            if let c = current, !all.contains(where: { $0.id == c }) { current = nil }
        }
        let q = query.trimmingCharacters(in: .whitespaces)
        let here = current
        if let page = try? await model.call({ try await $0.filePage(folder: here, query: q) }) {
            files = page.files.compactMap(StoredFile.init)
            nextFiles = page.next
        }
    }

    /// The last file came into view: the next page of them.
    private func moreFiles(after f: StoredFile) async {
        guard f.id == files.last?.id, let offset = nextFiles, !loadingMore else { return }
        loadingMore = true
        defer { loadingMore = false }
        let q = query.trimmingCharacters(in: .whitespaces)
        let here = current
        guard let page = try? await model.call({ try await $0.filePage(folder: here, query: q, offset: offset) }),
              here == current, q == query.trimmingCharacters(in: .whitespaces) else { return }
        let had = Set(files.map(\.id)) // files move while you scroll: never one twice
        files += page.files.compactMap(StoredFile.init).filter { !had.contains($0.id) }
        nextFiles = page.next
    }

    // MARK: folders

    private func nameTitle(_ task: NameTask) -> String {
        switch task {
        case .newFolder: String(localized: "New Folder")
        case .rename: String(localized: "Rename")
        }
    }

    private func nameButton(_ task: NameTask) -> String {
        switch task {
        case .newFolder: String(localized: "Create")
        case .rename: String(localized: "Rename")
        }
    }

    private func commitName(_ task: NameTask) {
        let name = nameText.trimmingCharacters(in: .whitespaces)
        if let why = checkFileName(name: name) { return model.show(why) }
        Task {
            do {
                switch task {
                case .newFolder:
                    let here = current
                    let (_, made) = try await model.call { try await $0.createFolder(in: here, name: name) }
                    if !made { model.show(String(localized: "There is already a folder called \(name) there.")) }
                case .rename(let f):
                    try await model.call { try await $0.renameFolder(f.id, to: name) }
                }
                await load()
            } catch {
                model.show(describe(error))
            }
        }
    }

    private func move(_ item: Moving, to dest: Int?) {
        Task {
            do {
                switch item {
                case .file(let f): try await model.call { try await $0.moveFile(f.id, to: dest) }
                case .folder(let f): try await model.call { try await $0.moveFolder(f.id, to: dest) }
                }
            } catch {
                model.show(describe(error))
            }
            await load()
        }
    }

    // MARK: files

    private func open(_ f: StoredFile) {
        Task {
            do { model.preview(try await model.tempCopy(ofFile: f.id)) } catch { model.show(describe(error)) }
        }
    }

    private func share(_ f: StoredFile) {
        Task {
            do { model.share(try await model.tempCopy(ofFile: f.id)) } catch { model.show(describe(error)) }
        }
    }

    /// The file goes with the next message, as a chip above the message box.
    private func attach(_ f: StoredFile, to stage: StageSession) {
        Task {
            await stage.attachStored(f)
            dismiss()
            // My apps (an iPad's overlay) covers the message box the chip is above.
            workbench.overlay = nil
            stage.focusComposer()
        }
    }

    /// A HEIC picture becomes a JPG beside it (the desktop's *Convert to JPG*); the HEIC is replaced.
    private func convert(_ f: StoredFile) {
        Task {
            do {
                let data = try await model.call { try await $0.fileData(f.id) }
                guard let jpeg = UIImage(data: data)?.jpegData(compressionQuality: 0.9) else {
                    throw APIError.server(String(localized: "Could not read the HEIC file."))
                }
                let stem = (f.name as NSString).deletingPathExtension
                let saved = try await model.saveFile(name: stem + ".jpg", data: jpeg, mime: "image/jpeg", description: f.description,
                                                     tags: f.tags, source: f.source, folderId: f.folderId)
                _ = try await model.call { try await $0.deleteFile(f.id) }
                let made = (saved["file"] as? [String: Any])?["name"] as? String ?? stem + ".jpg"
                model.show(String(localized: "Converted to \(made)"))
            } catch {
                model.show(describe(error))
            }
            await load()
        }
    }

    private func add(_ urls: [URL]) async {
        var added = 0
        let here = current
        // "Processing image…" shows while they are stored: a large photo takes a while to make smaller.
        await model.whileProcessing(urls.map(\.lastPathComponent)) {
            for url in urls {
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                do {
                    let data = try Data(contentsOf: url)
                    _ = try await model.saveFile(name: url.lastPathComponent, data: data, mime: nil, description: "",
                                                 tags: [], source: "added by you", folderId: here)
                    added += 1
                } catch {
                    model.show(String(localized: "Could not add \(url.lastPathComponent): \(describe(error))"))
                }
            }
        }
        if added > 0 { model.show(added == 1 ? String(localized: "Added 1 file.") : String(localized: "Added \(added) files.")) }
        await load()
    }

    /// Most files one folder import stores, so a whole drive is not copied by mistake.
    private static let maxImport = 5000

    /// A folder from Files, with its subfolders, stored as a folder of the same name here.
    private func importFolder(_ dir: URL) async {
        let scoped = dir.startAccessingSecurityScopedResource()
        defer { if scoped { dir.stopAccessingSecurityScopedResource() } }
        var count = 0, failed = 0
        do {
            let here = current
            let top = try await model.call { try await $0.createFolder(in: here, name: dir.lastPathComponent) }.0
            await model.whileProcessing(Self.pictureNames(in: dir)) {
                await importDir(dir, into: top.id, count: &count, failed: &failed)
            }
        } catch {
            model.show(describe(error))
        }
        if count > 0 { model.show(count == 1 ? String(localized: "Added 1 file.") : String(localized: "Added \(count) files.")) }
        if failed > 0 { model.show(String(localized: "\(failed) files could not be added.")) }
        await load()
    }

    /// The names of the first two pictures in a folder and its subfolders, enough to say "Processing
    /// image…" or "Processing images…" while it is imported.
    private static func pictureNames(in dir: URL) -> [String] {
        var names: [String] = []
        let all = FileManager.default.enumerator(at: dir, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])
        while names.count < 2, let url = all?.nextObject() as? URL {
            if AppModel.isAddedPicture(url.lastPathComponent) { names.append(url.lastPathComponent) }
        }
        return names
    }

    /// Hidden files and links are left out.
    private func importDir(_ dir: URL, into folder: Int, count: inout Int, failed: inout Int) async {
        let keys: [URLResourceKey] = [.isDirectoryKey, .isSymbolicLinkKey]
        let entries = (try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: keys,
                                                                     options: [.skipsHiddenFiles])) ?? []
        for url in entries.sorted(by: { $0.lastPathComponent < $1.lastPathComponent }) {
            let values = try? url.resourceValues(forKeys: Set(keys))
            if values?.isSymbolicLink == true { continue }
            if values?.isDirectory == true {
                guard let sub = try? await model.call({ try await $0.createFolder(in: folder, name: url.lastPathComponent) }).0 else {
                    failed += 1
                    continue
                }
                await importDir(url, into: sub.id, count: &count, failed: &failed)
            } else if count < Self.maxImport {
                do {
                    let data = try Data(contentsOf: url)
                    _ = try await model.saveFile(name: url.lastPathComponent, data: data, mime: nil, description: "",
                                                 tags: [], source: "added by you", folderId: folder)
                    count += 1
                } catch {
                    failed += 1
                }
            }
        }
    }
}

// MARK: the folder tree

/// The folders as a tree, with the root first: pick one (a sidebar on a wide screen, the
/// jump and move sheets elsewhere). Folders in `excluded` cannot be picked.
private struct FolderTreeList: View {
    let folders: [StoredFolder]
    var excluded: Set<Int> = []
    @Binding var selection: Int?
    @State private var expanded: Set<Int> = []

    var body: some View {
        List {
            row(title: "Stored Files", icon: "externaldrive", id: nil)
            ForEach(folders.children(of: nil)) { f in
                FolderNode(folder: f, folders: folders, excluded: excluded, selection: $selection, expanded: $expanded)
            }
        }
        .listStyle(.sidebar)
        // The folders on the way to the one shown are open.
        .onChange(of: selection, initial: true) { _, id in
            for f in folders.trail(to: id).dropLast() { expanded.insert(f.id) }
        }
    }

    private func row(title: LocalizedStringKey, icon: String, id: Int?) -> some View {
        Button { selection = id } label: { Label(title, systemImage: icon) }
            .buttonStyle(.plain)
            .listRowBackground(selection == id ? Color.accentColor.opacity(0.15) : nil)
            .accessibilityIdentifier("tree-root")
    }
}

private struct FolderNode: View {
    let folder: StoredFolder
    let folders: [StoredFolder]
    let excluded: Set<Int>
    @Binding var selection: Int?
    @Binding var expanded: Set<Int>

    var body: some View {
        let kids = folders.children(of: folder.id)
        let enabled = !excluded.contains(folder.id)
        let label = Button { if enabled { selection = folder.id } } label: {
            Label(folder.name, systemImage: "folder")
                .foregroundStyle(enabled ? Color.primary : Color.secondary)
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("tree-\(folder.name)")
        if kids.isEmpty {
            label.listRowBackground(selection == folder.id ? Color.accentColor.opacity(0.15) : nil)
        } else {
            DisclosureGroup(isExpanded: Binding(get: { expanded.contains(folder.id) },
                                                set: { if $0 { expanded.insert(folder.id) } else { expanded.remove(folder.id) } })) {
                ForEach(kids) { k in
                    FolderNode(folder: k, folders: folders, excluded: excluded, selection: $selection, expanded: $expanded)
                }
            } label: { label }
            .listRowBackground(selection == folder.id ? Color.accentColor.opacity(0.15) : nil)
        }
    }
}

/// Where to move a file or folder: the tree, then *Move Here*.
private struct MoveSheet: View {
    @Environment(\.dismiss) private var dismiss
    let folders: [StoredFolder]
    let item: Moving
    let current: Int?
    let move: (Int?) -> Void
    @State private var dest: Int?

    /// A folder cannot go into itself or what is inside it.
    private var excluded: Set<Int> {
        if case .folder(let f) = item { return folders.subtree(of: f.id) }
        return []
    }

    var body: some View {
        NavigationStack {
            FolderTreeList(folders: folders, excluded: excluded, selection: $dest)
                .navigationTitle("Move “\(item.name)”")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Move Here") {
                            move(dest)
                            dismiss()
                        }
                        .accessibilityIdentifier("move-here")
                    }
                }
                .onAppear { dest = current }
        }
        .presentationDetents([.medium, .large])
    }
}

/// A file's name, description and tags.
private struct FileEditor: View {
    @Environment(\.dismiss) private var dismiss
    let file: StoredFile
    let save: (String, String, [String]) -> Void
    @State private var name = ""
    @State private var description = ""
    @State private var tags = ""

    var body: some View {
        NavigationStack {
            Form {
 Group {
                Section {
                    TextField("Name", text: $name)
                    TextField("Description", text: $description, axis: .vertical)
                        .accessibilityIdentifier("file-description")
                    TextField("Tags, separated by commas", text: $tags)
                } footer: {
                    Text("\(file.mime) · \(ByteCountFormatter.string(fromByteCount: Int64(file.size), countStyle: .file)). The file itself does not change.")
                }
            }
 .themedRows()
}
.themedScreen()
            .navigationTitle("Edit File")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        let list = tags.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
                        save(name.trimmingCharacters(in: .whitespaces), description, list)
                        dismiss()
                    }
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty
                              || (name != file.name && checkFileName(name: name.trimmingCharacters(in: .whitespaces)) != nil))
                }
            }
            .onAppear {
                name = file.name
                description = file.description
                tags = file.tags.joined(separator: ", ")
            }
        }
        // Full height: on a phone the keyboard would cover a half sheet's fields.
        .presentationDetents([.large])
    }
}
