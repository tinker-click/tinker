import SwiftUI

// Settings > Stored files: how many files and folders are kept, and "Delete all my files"
// (the desktop's `count_files` and `clear_files`, src-tauri/src/commands/settings.rs).

extension APIClient {
    /// Every stored file's id, and every folder.
    private func everyFile() async throws -> (files: [Int], folders: [StoredFolder]) {
        let folders = try await self.folders()
        var ids = try await files(in: nil).compactMap { StoredFile($0)?.id }
        for f in folders { ids += try await files(in: f.id).compactMap { StoredFile($0)?.id } }
        return (ids, folders)
    }

    func fileCount() async throws -> (files: Int, folders: Int) {
        let all = try await everyFile()
        return (all.files.count, all.folders.count)
    }

    /// Delete every stored file and folder, for good. Says what is left.
    func deleteEveryFile() async throws -> (files: Int, folders: Int) {
        let all = try await everyFile()
        // A top folder takes its subfolders and their files with it.
        for f in all.folders where f.parent == nil { try await deleteFolder(f.id) }
        for id in try await files(in: nil).compactMap({ StoredFile($0)?.id }) { _ = try await deleteFile(id) }
        return try await fileCount()
    }
}

struct DeleteAllFilesSection: View {
    @Environment(AppModel.self) private var model
    @State private var count: (files: Int, folders: Int)?
    @State private var asking = false
    @State private var understood = false
    @State private var working = false

    var body: some View {
        Section {
            LabeledContent("Stored files") {
                if let count {
                    Text("\(count.files) files, \(count.folders) folders").foregroundStyle(.secondary)
                } else {
                    ProgressView()
                }
            }
            Button("Delete all my files…", role: .destructive) { asking = true }
                .disabled(working || (count?.files ?? 0) + (count?.folders ?? 0) == 0)
                .accessibilityIdentifier("delete-all-files")
        } footer: {
            Text("Deletes every file and folder you have stored, for good. Your apps stay.")
        }
        .task { count = try? await model.call { try await $0.fileCount() } }
        .sheet(isPresented: $asking, onDismiss: { understood = false }) {
            NavigationStack {
                Form {
                    Section {
                        Text("This deletes all \(count?.files ?? 0) files and \(count?.folders ?? 0) folders you have stored, including the pictures and documents your apps use. It cannot be undone.")
                        Toggle("I understand", isOn: $understood)
                    }
                    Section {
                        Button("Delete forever", role: .destructive) { Task { await deleteAll() } }
                            .disabled(!understood || working)
                    }
                }
                .navigationTitle("Delete all my files?")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { asking = false } } }
            }
            .presentationDetents([.medium])
        }
    }

    private func deleteAll() async {
        working = true
        defer { working = false }
        do {
            count = try await model.call { try await $0.deleteEveryFile() }
            asking = false
            model.show(String(localized: "Your files are deleted."))
        } catch {
            asking = false
            model.show(describe(error))
        }
    }
}
