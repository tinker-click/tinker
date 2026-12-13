import SwiftUI
import SQLite3
import UniformTypeIdentifiers

// /databases (View > Databases on the desktop, src-tauri/src/databases.rs): the databases
// made from CSV and Excel files, kept as `.sqlite` files in one folder next to a
// `sources.json` that says which stored file each came from. The list, with the tables of
// each and their row counts, Create database (from a CSV or Excel file in Files, as the
// desktop's: `tinker_core::tabular`) and Delete. The SQLite connector reaches them.

struct DatabaseInfo: Identifiable, Hashable {
    struct Table: Hashable { let name: String; let rows: Int }

    /// The file name, `Sales.sqlite`.
    let name: String
    let size: Int
    let modified: Date
    let tables: [Table]
    /// The stored file it was made from, when known.
    let source: String?

    var id: String { name }
    var title: String { name.replacingOccurrences(of: ".sqlite", with: "", options: [.caseInsensitive, .anchored, .backwards]) }
}

enum Databases {
    /// Where they are kept (the desktop's `created_databases_dir`).
    static var folder: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("Databases", isDirectory: true)
    }

    /// Where the databases made for a turn's attached spreadsheets go (the desktop's `attached_dir`).
    static var attachedFolder: URL { folder.appendingPathComponent("attached", isDirectory: true) }

    /// Every database in the folder, by name.
    static func list() -> [DatabaseInfo] {
        let sources = (try? JSONSerialization.jsonObject(with: Data(contentsOf: folder.appendingPathComponent("sources.json"))) as? [String: [String: Any]]) ?? [:]
        let files = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: [.fileSizeKey, .contentModificationDateKey])) ?? []
        return files.filter { $0.pathExtension.lowercased() == "sqlite" }.map { url in
            let values = try? url.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey])
            return DatabaseInfo(name: url.lastPathComponent, size: values?.fileSize ?? 0, modified: values?.contentModificationDate ?? .distantPast,
                                tables: tables(of: url), source: sources[url.lastPathComponent]?["file_name"] as? String)
        }
        .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
    }

    /// The tables of a database with their row counts, read without changing the file.
    private static func tables(of url: URL) -> [DatabaseInfo.Table] {
        var db: OpaquePointer?
        guard sqlite3_open_v2(url.path, &db, SQLITE_OPEN_READONLY, nil) == SQLITE_OK else { sqlite3_close(db); return [] }
        defer { sqlite3_close(db) }
        func rows(_ sql: String, _ each: (OpaquePointer) -> Void) {
            var stmt: OpaquePointer?
            guard sqlite3_prepare_v2(db, sql, -1, &stmt, nil) == SQLITE_OK, let stmt else { return }
            defer { sqlite3_finalize(stmt) }
            while sqlite3_step(stmt) == SQLITE_ROW { each(stmt) }
        }
        var names: [String] = []
        rows("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name") {
            if let c = sqlite3_column_text($0, 0) { names.append(String(cString: c)) }
        }
        return names.map { name in
            var count = 0
            rows("SELECT count(*) FROM \"\(name.replacingOccurrences(of: "\"", with: "\"\""))\"") { count = Int(sqlite3_column_int64($0, 0)) }
            return DatabaseInfo.Table(name: name, rows: count)
        }
    }

    /// "Create database": the data of a CSV or Excel file in a new database named after it
    /// (`Sales (2).sqlite` when that name is taken). Answers its file name.
    static func create(from url: URL) throws -> String {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let data = try Data(contentsOf: url)
        var stem = url.deletingPathExtension().lastPathComponent.replacingOccurrences(of: "/", with: "-")
        if stem.isEmpty { stem = "data" }
        let taken = { (n: String) in FileManager.default.fileExists(atPath: folder.appendingPathComponent("\(n).sqlite").path) }
        let name = taken(stem) ? ((2...1000).map { "\(stem) (\($0))" }.first { !taken($0) } ?? stem) : stem
        let file = "\(name).sqlite"
        _ = try createDatabase(name: url.lastPathComponent, data: data, path: folder.appendingPathComponent(file).path(percentEncoded: false))
        remember(file, source: ["file_name": url.lastPathComponent])
        return file
    }

    /// `convert_datafile_to_db` (the desktop's `tabular::create_database`): the stored CSV or
    /// Excel file `fileName` (`data`, its bytes; `fileID`, its id) in `<name>.sqlite`, `name`
    /// being the database's name (default: the file's). When that database exists and `replace`
    /// is false nothing changes and the answer is `{exists: true, name, suggestion}` with a free name.
    static func convert(fileID: Int, fileName: String, data: Data, name: String?, replace: Bool) throws -> [String: Any] {
        let typed = name.map { $0.trimmingCharacters(in: .whitespaces) }.flatMap { $0.isEmpty ? nil : $0 }
        let stem = stem(typed ?? fileName, fromFile: typed == nil)
        let file = "\(stem).sqlite"
        let target = folder.appendingPathComponent(file)
        let taken = { (n: String) in FileManager.default.fileExists(atPath: folder.appendingPathComponent("\(n).sqlite").path) }
        if taken(stem) && !replace {
            return ["exists": true, "name": file, "suggestion": (2...1000).map { "\(stem) (\($0))" }.first { !taken($0) } ?? ""]
        }
        // Made beside it first, so a file that cannot be read leaves the old database as it was.
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let fresh = folder.appendingPathComponent(".\(UUID().uuidString).sqlite.part")
        defer { try? FileManager.default.removeItem(at: fresh) }
        let tables = try createDatabase(name: fileName, data: data, path: fresh.path(percentEncoded: false))
        if FileManager.default.fileExists(atPath: target.path) {
            _ = try FileManager.default.replaceItemAt(target, withItemAt: fresh)
        } else {
            try FileManager.default.moveItem(at: fresh, to: target)
        }
        remember(file, source: ["file_id": fileID, "file_name": fileName])
        return ["name": file, "path": target.path(percentEncoded: false),
                "tables": tables.map { ["name": $0.name, "columns": $0.columns, "rows": $0.rows] }]
    }

    /// A database's file name without `.sqlite`, safe on disk (the desktop's `database_stem`): from
    /// a stored file's name (dropping its extension) or from a name typed for it (dropping a `.sqlite`).
    static func stem(_ name: String, fromFile: Bool) -> String {
        let base = name.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) ?? name
        let safe = String(base.trimmingCharacters(in: .whitespaces).map { c -> Character in
            c.isLetter || c.isNumber || ".-_ ()".contains(c) ? c : "_"
        }).trimmingCharacters(in: CharacterSet(charactersIn: ". "))
        let disk = safe.isEmpty ? "file" : safe
        let stem: String
        if fromFile {
            stem = (disk as NSString).deletingPathExtension
        } else if disk.lowercased().hasSuffix(".sqlite") {
            stem = String(disk.dropLast(".sqlite".count)).trimmingCharacters(in: .whitespaces)
        } else {
            stem = disk
        }
        return stem.isEmpty ? "data" : stem
    }

    /// Note in `sources.json` which file a database was made from.
    private static func remember(_ file: String, source: [String: Any]) {
        let manifest = folder.appendingPathComponent("sources.json")
        var sources = (try? JSONSerialization.jsonObject(with: Data(contentsOf: manifest))) as? [String: Any] ?? [:]
        sources[file] = source
        try? JSONSerialization.data(withJSONObject: sources, options: [.prettyPrinted]).write(to: manifest)
    }

    /// Delete one, and its place in `sources.json`.
    static func delete(_ name: String) throws {
        guard !name.isEmpty, !name.contains("/"), name.lowercased().hasSuffix(".sqlite") else { throw APIError.server(String(localized: "That database no longer exists.")) }
        try FileManager.default.removeItem(at: folder.appendingPathComponent(name))
        let manifest = folder.appendingPathComponent("sources.json")
        if var sources = (try? JSONSerialization.jsonObject(with: Data(contentsOf: manifest))) as? [String: Any], sources.removeValue(forKey: name) != nil {
            try? JSONSerialization.data(withJSONObject: sources, options: [.prettyPrinted]).write(to: manifest)
        }
    }
}

struct DatabasesView: View {
    @Environment(AppModel.self) private var model
    @State private var items: [DatabaseInfo]?
    @State private var deleting: DatabaseInfo?
    @State private var creating = false

    var body: some View {
        List {
            Group {
                ForEach(items ?? []) { d in
                    VStack(alignment: .leading, spacing: 4) {
                        Text(d.title).font(.headline)
                        Text([d.source.map { String(localized: "From \($0)") } ?? String(localized: "Made from an unknown file"),
                              ByteCountFormatter.string(fromByteCount: Int64(d.size), countStyle: .file),
                              d.modified.formatted(.relative(presentation: .named))].joined(separator: " · "))
                            .font(.caption).foregroundStyle(.secondary)
                        if !d.tables.isEmpty {
                            Text(d.tables.map { String(localized: "\($0.name): \($0.rows) rows") }.joined(separator: ", "))
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    .padding(.vertical, 2)
                    .swipeActions {
                        Button(role: .destructive) { deleting = d } label: { Label("Delete", systemImage: "trash") }
                    }
                    .contextMenu {
                        Button(role: .destructive) { deleting = d } label: { Label("Delete", systemImage: "trash") }
                    }
                }
            }
            .themedRows()
        }
        .themedScreen()
        .overlay {
            if items?.isEmpty == true {
                ContentUnavailableView("No databases yet", systemImage: "cylinder.split.1x2",
                                       description: Text("Make one from a CSV or Excel file with Create database. The assistant and your apps read it through the SQLite connector."))
            } else if items == nil {
                ProgressView()
            }
        }
        .navigationTitle("Databases")
        .navigationBarTitleDisplayMode(.inline)
        .confirmationDialog(deleting.map { String(localized: "Delete the database “\($0.title)”?") } ?? "",
                            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                            titleVisibility: .visible, presenting: deleting) { d in
            Button("Delete", role: .destructive) {
                do {
                    try Databases.delete(d.name)
                    items = Databases.list()
                } catch {
                    model.show(describe(error))
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: { _ in Text("The file it was made from is not touched.") }
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button { creating = true } label: { Label("Create database…", systemImage: "plus") }
                    .accessibilityIdentifier("create-database")
            }
        }
        .fileImporter(isPresented: $creating, allowedContentTypes: [.commaSeparatedText, UTType(filenameExtension: "xlsx") ?? .data,
                                                                   UTType(filenameExtension: "xls") ?? .data, .data]) { result in
            guard case .success(let url) = result else { return }
            Task {
                do {
                    let made = try await Task.detached { try Databases.create(from: url) }.value
                    items = Databases.list()
                    model.show(String(localized: "Made the database \(made)."))
                } catch {
                    model.show(describe(error))
                }
            }
        }
        .task { items = await Task.detached { Databases.list() }.value }
    }
}
