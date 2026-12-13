import SwiftUI
import UIKit
import UniformTypeIdentifiers
import WebKit

/// A short message at the bottom of the screen, perhaps with an action (Undo).
struct Toast: Identifiable {
    let id = UUID()
    let message: String
    var actionLabel: String?
    var action: (() async -> Void)?
}

/// The categories the server knows, in its order, with their names.
enum Category {
    static let ids = ["games", "stories", "tools", "work", "office", "music", "education", "development", "science", "exploration", "art", "other"]
    /// For a filter menu or the make-public card: by name, with "other" last.
    static let byName = ids.filter { $0 != "other" }.sorted { name($0) < name($1) } + ["other"]

    static func name(_ id: String) -> String {
        switch id {
        case "development": "Development"
        default: id.prefix(1).uppercased() + id.dropFirst()
        }
    }
}

// MARK: pictures

/// Pictures of apps: a 16:10 JPEG of the middle of the app, cropped from the
/// centre as the desktop's runtime does (360×225, a data URL of at most 300 KB).
enum Thumbnail {
    static let width: CGFloat = 360
    static let maxBytes = 300_000

    static func image(fromDataURL s: String) -> UIImage? {
        guard s.hasPrefix("data:image/"), let comma = s.firstIndex(of: ",") else { return nil }
        guard let data = Data(base64Encoded: String(s[s.index(after: comma)...])) else { return nil }
        return UIImage(data: data)
    }

    static func dataURL(_ image: UIImage) -> String? {
        for quality in [0.7, 0.5, 0.3] {
            if let jpeg = image.jpegData(compressionQuality: quality) {
                let url = "data:image/jpeg;base64," + jpeg.base64EncodedString()
                if url.utf8.count <= maxBytes { return url }
            }
        }
        return nil
    }

    /// A picture of what the web view shows: the largest 16:10 part of it, from the centre.
    @MainActor
    static func capture(_ web: WKWebView) async -> UIImage? {
        let b = web.bounds
        guard b.width > 10, b.height > 10 else { return nil }
        let height = min(b.height, b.width * 10 / 16)
        let width = min(b.width, height * 16 / 10)
        let config = WKSnapshotConfiguration()
        config.rect = CGRect(x: (b.width - width) / 2, y: (b.height - height) / 2, width: width, height: height)
        config.snapshotWidth = NSNumber(value: Double(Self.width))
        guard let shot = try? await web.takeSnapshot(configuration: config) else { return nil }
        // The web view is transparent where the app sets no background; a JPEG
        // has no transparency, so lay it on the background the app is seen on.
        let format = UIGraphicsImageRendererFormat()
        format.scale = shot.scale
        format.opaque = true
        let background = UIColor.systemBackground.resolvedColor(with: web.traitCollection)
        return UIGraphicsImageRenderer(size: shot.size, format: format).image { ctx in
            background.setFill()
            ctx.fill(CGRect(origin: .zero, size: shot.size))
            shot.draw(at: .zero)
        }
    }
}

extension AppModel {
    /// The pictures kept here, with the ones that changed fetched. Many changed (or a server
    /// from before fingerprints): all of them at once.
    func loadThumbs() async {
        var all = OfflineLibrary.thumbs()
        let revs = try? await call { try await $0.appThumbRevs() }
        let known = OfflineLibrary.thumbRevs()
        let changed = revs?.filter { known[$0.key] != $0.value || all[$0.key] == nil }.map(\.key)
        if let revs, let changed, changed.count <= 20 {
            all = all.filter { revs[$0.key] != nil }
            for id in changed {
                if let url = try? await call({ try await $0.appThumb(id) }) { all[id] = url }
            }
        } else {
            guard let whole = try? await call({ try await $0.appThumbs() }) else { return }
            all = whole
        }
        OfflineLibrary.saveThumbs(all)
        OfflineLibrary.saveThumbRevs(revs ?? [:])
        var images: [Int: UIImage] = [:]
        for (id, url) in all {
            if let image = Thumbnail.image(fromDataURL: url) { images[id] = image }
        }
        thumbs = images
    }

    /// Save a picture as the app's own.
    func saveThumb(_ image: UIImage, for id: Int) async {
        guard let url = Thumbnail.dataURL(image) else { return }
        do {
            try await call { try await $0.setAppThumb(id, url) }
            thumbs[id] = image
        } catch {
            show(String(localized: "Could not save the picture: \(describe(error))"))
        }
    }

    // MARK: messages

    func show(_ message: String, action: String? = nil, perform: (() async -> Void)? = nil) {
        let toast = Toast(message: message, actionLabel: action, action: perform)
        self.toast = toast
        Task {
            try? await Task.sleep(for: .seconds(perform == nil ? 3 : 6))
            if self.toast?.id == toast.id { self.toast = nil }
        }
    }

    /// Run a library change; say what went wrong, if anything.
    func perform(_ what: String, _ work: () async throws -> Void) async {
        do {
            try await work()
        } catch {
            show("\(what): \(describe(error))")
        }
    }

    // MARK: names, categories, sharing

    func rename(_ app: AppSummary, to title: String) async {
        let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty, title != app.title else { return }
        await perform(String(localized: "Could not rename")) {
            try await call { try await $0.rename(app.id, title: title, prompt: app.prompt) }
            await refresh()
        }
    }

    /// App > Lock and Edit (the desktop's `/app-lock`, `/app-edit`): a locked app stays as it is,
    /// errors and all. No request, auto-fix, undo or other version changes it (the library refuses)
    /// until it is edited again.
    func setLocked(_ app: AppSummary, _ locked: Bool) async {
        guard app.isLocked != locked else {
            return show(locked ? String(localized: "This app is already locked.") : String(localized: "This app is not locked."))
        }
        await perform(locked ? String(localized: "Could not lock it") : String(localized: "Could not unlock it")) {
            guard try await call({ try await $0.setAppCompleted(app.id, locked) }) else {
                throw APIError.server(String(localized: "That app is no longer in the library."))
            }
            await refresh()
            show(locked ? String(localized: "“\(app.title)” is locked. It stays as it is until you choose Edit.")
                        : String(localized: "“\(app.title)” can be edited again."))
        }
    }

    func setCategory(_ app: AppSummary, _ category: String) async {
        await perform(String(localized: "Could not change the category")) {
            try await call { try await $0.setAppCategory(app.id, category) }
            await refresh()
        }
    }

    /// Share an app with everyone on the server, or stop. A picture taken now
    /// (from the app on screen) goes with it when it has none yet.
    /// `description` (left out: kept as it is) is what the gallery says about it.
    func setPublic(_ app: AppSummary, _ isPublic: Bool, prompts: Bool = false, description: String? = nil) async {
        await perform(isPublic ? String(localized: "Could not share it") : String(localized: "Could not make it private")) {
            if isPublic { try await call { try await $0.setAppPromptsPublic(app.id, prompts) } }
            if isPublic, let description { try await call { try await $0.setAppDescription(app.id, description) } }
            _ = try await call { try await $0.setAppPublic(app.id, isPublic) }
            await refresh()
            show(isPublic ? String(localized: "\(app.title) is public. Everyone on this server can open a copy.") : String(localized: "\(app.title) is private again."))
        }
    }

    // MARK: files

    /// The app as an `.html` file in a temporary folder, to share or save.
    func exportFile(_ app: AppSummary) async throws -> URL {
        let found = try await load(id: app.id)
        let text = encodeAppFile(title: found.title, prompt: app.prompt, html: found.html)
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("export-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent(appFileName(title: found.title))
        try text.write(to: url, atomically: true, encoding: .utf8)
        return url
    }

    /// Add an `.html` app file (from `/save-app`, or any self-contained page) to
    /// the library, as the desktop's `/open-app` does. Returns it, ready to open.
    func importFile(_ url: URL) async throws -> AppSummary {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let values = try url.resourceValues(forKeys: [.fileSizeKey])
        if (values.fileSize ?? 0) > 20 * 1024 * 1024 { throw APIError.server("That file is too large.") }
        let data = try Data(contentsOf: url)
        let file = try decodeAppFile(text: String(decoding: data, as: UTF8.self),
                                     fileStem: url.deletingPathExtension().lastPathComponent)
        let id = try await call { client -> Int in
            if let id = try await client.findByHTML(file.html) { return id }
            guard config.role.createsApps else { throw APIError.server(Self.noNewApps) }
            return try await client.insertApp(prompt: file.prompt, title: file.title, html: file.html,
                                               provider: "file", model: "", language: "")
        }
        await refresh()
        return try summary(id)
    }

    // MARK: the gallery

    /// Copy someone's public app into the library (the copy is yours and starts
    /// private), or find your own original. Returns it, ready to open.
    func copyPublic(_ p: PublicApp) async throws -> AppSummary {
        if p.mine, apps.contains(where: { $0.id == p.appId }) { return try summary(p.appId) }
        let id = try await call { client -> Int in
            guard let found = try await client.publicApp(owner: p.owner, id: p.appId) else {
                throw APIError.server("That app is no longer public.")
            }
            if let mine = try await client.findByHTML(found.html) { return mine }
            let first = p.prompt.components(separatedBy: " → ").first?.trimmingCharacters(in: .whitespaces) ?? ""
            let mine = try await client.insertApp(prompt: first.isEmpty ? found.title : first, title: found.title,
                                                  html: found.html, provider: "shared", model: "", language: "")
            if let windows = found.windows, !(windows is NSNull) { try? await client.setWindows(mine, windows) }
            // Keep the owner's picture, and remember whose app this copy is.
            if let thumb = try? await client.publicThumb(owner: p.owner, id: p.appId), thumb.hasPrefix("data:image/") {
                try? await client.setAppThumb(mine, thumb)
            }
            try? await client.setMeta("origin.\(mine)", "\(p.owner)/\(p.appId)")
            // The owner's public prompts go with the copy, credited to them (shown in the desktop's prompts card).
            let shared = p.prompt.components(separatedBy: " → ").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
            if !shared.isEmpty,
               let data = try? JSONSerialization.data(withJSONObject: ["by": p.ownerName, "prompts": shared] as [String: Any]),
               let credit = String(data: data, encoding: .utf8) {
                try? await client.setMeta("shared_prompts.\(mine)", credit)
            }
            return mine
        }
        await refresh()
        return try summary(id)
    }

    private func summary(_ id: Int) throws -> AppSummary {
        guard let app = apps.first(where: { $0.id == id }) else { throw APIError.server("That app is no longer in the library.") }
        return app
    }

    static let noNewApps = "Your account cannot create new apps. Open one from Discover to use or change it."
}

// MARK: deleting, restoring, versions (they change what is open)

extension Workbench {
    /// Delete the app as it stands, with Undo: its newest version, or the whole
    /// app when it has no older one.
    func delete(_ app: AppSummary) async {
        await model.perform(String(localized: "Could not delete it")) {
            guard let out = try await model.call({ try await $0.deleteCurrent(app.id) }) else {
                throw APIError.server("That app is no longer in the library.")
            }
            await model.refresh()
            if let number = out.promoted {
                reload(app.id)
                model.show(String(localized: "Deleted. Version \(number) is now the current app."), action: String(localized: "Undo")) { [weak self] in
                    await self?.undoDelete(out)
                }
            } else {
                close(app.id)
                model.show(String(localized: "Deleted \(out.title)."), action: String(localized: "Undo")) { [weak self] in
                    await self?.undoDelete(out)
                }
            }
        }
    }

    private func undoDelete(_ out: DeleteOutcome) async {
        await model.perform(String(localized: "Could not undo")) {
            _ = try await model.call { try await $0.restoreDeleted(out.appId, version: out.versionId) }
            await model.refresh()
            reload(out.appId)
            model.show(String(localized: "Restored \(out.title)."))
        }
    }

    /// Bring back something from Recently Deleted.
    func restore(_ item: DeletedItem) async {
        await model.perform(String(localized: "Could not restore it")) {
            _ = try await model.call { try await $0.restoreDeleted(item.appId, version: item.versionId) }
            await model.refresh()
            reload(item.appId)
            model.show(String(localized: "Restored \(item.title)."))
        }
    }

    /// Make an older version current again.
    func restore(version: VersionSummary, of appID: Int) async {
        await model.perform(String(localized: "Could not restore that version")) {
            guard let number = try await model.call({ try await $0.restoreVersion(appID, version: version.id) }) else {
                throw APIError.server("That version no longer exists.")
            }
            await model.refresh()
            reload(appID)
            model.show(String(localized: "Version \(version.version) is now the current app (as version \(number))."))
        }
    }

    /// View source's Save: the edited code as a new version, made current; open stages show it.
    /// True when it was saved (the code differed from the app's).
    func saveSource(_ html: String, of appID: Int) async -> Bool {
        var saved = false
        await model.perform(String(localized: "Could not save the code")) {
            guard let number = try await model.call({ try await $0.saveSource(appID, html: html) }) else { return }
            saved = true
            await model.refresh()
            reload(appID)
            model.show(String(localized: "Saved as version \(number), now the current app."))
        }
        return saved
    }

    /// The app changed in the library: open stages show it afresh.
    func reload(_ appID: Int) {
        forget(.app(appID))
        reloads += 1
    }

    /// The app is gone: close it wherever it is open.
    func close(_ appID: Int) {
        forget(.app(appID))
        if selection == .app(appID) { selection = nil }
        if phoneApp?.id == appID { phoneApp = nil }
    }
}

// MARK: undo, redo and copies

extension Workbench {
    /// `/app-undo` (-1) and `/app-redo` (1): the version before or after the current one, made current.
    func step(_ app: AppSummary, by delta: Int) async {
        await model.perform(String(localized: "Could not change the version")) {
            guard let number = try await model.call({ try await $0.stepVersion(app.id, delta: delta) }) else {
                model.show(delta < 0 ? String(localized: "There is no earlier version.") : String(localized: "There is no later version."))
                return
            }
            await model.refresh()
            reload(app.id)
            model.show(String(localized: "Version \(number) is now the current app."))
        }
    }

    /// Copy an app into the library under a new name and open the copy. Its layout,
    /// citations and picture come along; its older versions do not.
    func duplicate(_ app: AppSummary, as name: String) async {
        let title = name.trimmingCharacters(in: .whitespacesAndNewlines)
        await model.perform(String(localized: "Could not duplicate it")) {
            if title.isEmpty { throw APIError.server("The name cannot be empty.") }
            if title.lowercased() == app.title.trimmingCharacters(in: .whitespaces).lowercased() {
                throw APIError.server("Give the copy a different name.")
            }
            let copy = try await model.call { c -> Int in
                guard let hit = try await c.app(id: app.id) else { throw APIError.server("That app is no longer in the library.") }
                let id = try await c.insertApp(prompt: app.prompt.isEmpty ? title : app.prompt, title: title, html: hit.html,
                                               provider: "", model: "", language: app.language ?? "")
                // The extras are a nicety: the copy stands without them.
                if let w = hit.windows, let obj = try? JSONSerialization.jsonObject(with: Data(w.utf8)) { try? await c.setWindows(id, obj) }
                if let list = try? await c.rpcJSON("app_citations", [app.id]) as? String { _ = try? await c.rpcJSON("set_app_citations", [id, list]) }
                if let thumb = try? await c.rpcJSON("app_thumb", [app.id]) as? String { try? await c.setAppThumb(id, thumb) }
                return id
            }
            await model.refresh()
            if let made = summary(copy) { open(made) }
            model.show(String(localized: "Duplicated as “\(title)”."))
        }
    }

    /// `/rename` with no name: the model suggests one.
    func suggestName(_ app: AppSummary) async -> String? {
        guard case .success(let settings) = model.config.resolve() else {
            model.show(String(localized: "Set up a model first."))
            return nil
        }
        do {
            guard let hit = try await model.call({ try await $0.app(id: app.id) }) else { return nil }
            // The app's request and code may hold personal data: scrubbed and logged when a
            // database's privacy is on and the model is elsewhere.
            let guarded = model.guards(settings)
            let privacy = model.privacy
            let sent: (String) throws -> String = { guarded ? try privacy.scrub(text: $0) : $0 }
            let title = try sent(app.title), prompt = try sent(app.prompt), html = try sent(String(hit.html.prefix(6_000)))
            if guarded {
                model.privacy.record(task: 0, kind: "name", source: "", model: "\(settings.provider)/\(settings.model)",
                                     text: "\(title)\n\(prompt)\n\(html)")
            }
            return model.revealed(try await suggestAppName(settings: settings, title: title, prompt: prompt, html: html))
        } catch {
            model.show(String(localized: "Could not suggest a name: \(describe(error))"))
            return nil
        }
    }
}

// MARK: sharing a file

/// The system share sheet for a file.
struct ShareSheet: UIViewControllerRepresentable {
    let url: URL

    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: [url], applicationActivities: nil)
    }

    func updateUIViewController(_ vc: UIActivityViewController, context: Context) {}
}

extension URL: @retroactive Identifiable {
    public var id: String { absoluteString }
}
