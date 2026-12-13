import QuickLook
import SwiftUI
import UniformTypeIdentifiers

// What a running app reaches through `window.tinker`, and what the model's
// tools do on iOS, as on the desktop (src-tauri/src/agent/widget.rs,
// ui/js/widgets/bridge.js): storage, the model, the web after the user allows
// it, pages in a browser, stored files, and the camera and microphone.

// MARK: approvals

/// A question to the user before an app or the model does something
/// (`approval.rs`): allow it once, for longer, or not at all.
struct ApprovalRequest: Identifiable {
    enum Decision { case once, longer, deny }

    let id = UUID()
    let title: String
    let detail: String
    /// "Always allow example.com", "Allow this session"; empty: only once.
    let longerLabel: String
    /// Who asks: an app, or the assistant.
    let fromModel: Bool
    let decide: (Decision) -> Void
}

extension AppModel {
    /// Ask the user, unless already allowed: a web host allowed for good (kept on the
    /// server, as on the desktop) or something allowed for this stage's session.
    func approve(_ title: String, detail: String, longerLabel: String, host: String? = nil,
                 key: String, session: StageSession, fromModel: Bool) async -> Bool {
        if let host {
            if allowedHosts == nil {
                allowedHosts = Set((try? await call { try await $0.allowedHosts() }) ?? [])
            }
            if allowedHosts?.contains(host) == true { return true }
        } else if session.grants.contains(key) {
            return true
        }
        let decision = await withCheckedContinuation { (c: CheckedContinuation<ApprovalRequest.Decision, Never>) in
            var answered = false
            var sheet: UIViewController?
            let request = ApprovalRequest(title: title, detail: detail, longerLabel: longerLabel, fromModel: fromModel) { d in
                guard !answered else { return }
                answered = true
                // Go on once the sheet is gone: what comes next (Safari, Quick Look) may
                // present over the same screen, and presenting during a dismissal can
                // take that screen down with it.
                if let sheet {
                    sheet.dismiss(animated: true) { c.resume(returning: d) }
                } else {
                    c.resume(returning: d)
                }
            }
            let host = UIHostingController(rootView: ApprovalSheet(request: request).themedApp().environment(self))
            host.modalPresentationStyle = .formSheet
            host.isModalInPresentation = true // answered with its buttons only
            host.sheetPresentationController?.detents = [.medium(), .large()]
            sheet = host
            Presenter.present(host)
        }
        switch decision {
        case .deny:
            return false
        case .once:
            return true
        case .longer:
            if let host {
                allowedHosts?.insert(host)
                _ = try? await call { try await $0.allowHost(host) }
            } else {
                session.grants.insert(key)
            }
            return true
        }
    }

    // MARK: storage

    /// `tinker.storage`: one set of keys for every app, as on the desktop, kept on
    /// the server so it follows the person between devices; a copy on the device
    /// answers when the server cannot be reached.
    func storageGet(_ key: String) async -> Any? {
        let cacheKey = "storage.cache.\(key)"
        do {
            let raw = try await call { try await $0.metaGet("storage.\(key)") }
            if let raw { UserDefaults.standard.set(raw, forKey: cacheKey) } else { UserDefaults.standard.removeObject(forKey: cacheKey) }
            return raw.flatMap(Self.jsonValue)
        } catch {
            return UserDefaults.standard.string(forKey: cacheKey).flatMap(Self.jsonValue)
        }
    }

    func storageSet(_ key: String, _ value: Any?) async throws {
        let cacheKey = "storage.cache.\(key)"
        guard let value, !(value is NSNull) else {
            UserDefaults.standard.removeObject(forKey: cacheKey)
            try await call { try await $0.metaDelete("storage.\(key)") }
            return
        }
        let data = try JSONSerialization.data(withJSONObject: value, options: [.fragmentsAllowed])
        let raw = String(decoding: data, as: UTF8.self)
        UserDefaults.standard.set(raw, forKey: cacheKey)
        try await call { try await $0.metaSet("storage.\(key)", raw) }
    }

    private static func jsonValue(_ raw: String) -> Any? {
        try? JSONSerialization.jsonObject(with: Data(raw.utf8), options: [.fragmentsAllowed])
    }

    // MARK: stored files

    /// The most bytes a file a person adds may have: the server's limit, or the engine's default
    /// for a server that does not say; the library on this device has its own.
    var maxUpload: UInt64 {
        onDevice ? uploadLimit(onDevice: true) : (serverMaxUpload ?? uploadLimit(onDevice: false))
    }

    /// Is a file the person adds a picture that may be converted before it is stored (a camera raw
    /// photo among them, whatever type iOS gives it)?
    nonisolated static func isAddedPicture(_ name: String) -> Bool { isRawPhoto(name: name) || Pictures.isPicture(name) }

    /// The name and bytes to store for a file the person adds, as on the desktop (`web_ready` and
    /// `upload_picture`): a HEIC photo becomes a JPEG, a camera raw photo the full-size JPEG in it,
    /// and a JPEG, PNG or WebP over the upload limit a smaller JPEG that fits; anything else is kept
    /// as it is. Off the main thread, with "Processing image…" showing while a picture is converted.
    func storable(name: String, data: Data) async throws -> (name: String, data: Data) {
        let limit = maxUpload
        let ext = (name as NSString).pathExtension.lowercased()
        let converts = isRawPhoto(name: name) || WebPictures.jpegExtensions.contains(ext) || WebPictures.isHEIF(data)
            || (Self.isAddedPicture(name) && UInt64(data.count) > limit)
        guard converts else { return (name, data) }
        let said = processingPictures == nil
        if said { processingPictures = String(localized: "Processing image…") }
        defer { if said { processingPictures = nil } }
        return try await Task.detached { try Self.converted(name: name, data: data, limit: limit) }.value
    }

    /// The conversion itself, which can take seconds for a large photo. The engine reads only JPEG,
    /// PNG, WebP and raw photos, so a HEIC one is made a JPEG here first and then made smaller there.
    private nonisolated static func converted(name: String, data: Data, limit: UInt64) throws -> (name: String, data: Data) {
        let ready = try WebPictures.webReady(name: name, data: data)
        guard isRawPhoto(name: ready.name) || UInt64(ready.data.count) > limit else { return ready }
        do {
            guard let made = try pictureForUpload(name: ready.name, data: ready.data, limit: limit) else { return ready }
            return (made.name, made.data)
        } catch let error as CoreError {
            throw APIError.server(error.message)
        }
    }

    /// Run `work`, which stores the files named `names` that the person added, with "Processing
    /// image…" ("Processing images…" for several) showing throughout when there are pictures among
    /// them, as the desktop does; the "Added 3 files." that follows says the rest.
    func whileProcessing<T>(_ names: [String], _ work: () async throws -> T) async rethrows -> T {
        let pictures = names.filter(Self.isAddedPicture).count
        guard pictures > 0, processingPictures == nil else { return try await work() }
        processingPictures = pictures > 1 ? String(localized: "Processing images…") : String(localized: "Processing image…")
        defer { processingPictures = nil }
        return try await work()
    }

    /// Save bytes as a stored file, in `folder` (a path, made when missing; a slash in `name`
    /// works too) or in the folder with id `folderId`. Answers `{file, duplicate}` like the
    /// desktop, the file showing its folder's path.
    func saveFile(name: String, data: Data, mime: String?, description: String, tags: [String], source: String,
                  folder: String = "", folderId: Int? = nil) async throws -> [String: Any] {
        var name = name, data = data, mime = mime
        // A picture the person adds is made fit to store (`storable`), as on the desktop; what apps
        // save is kept as they made it.
        if source == "added by you" {
            let ready = try await storable(name: name, data: data)
            if ready.name != name { mime = nil }
            (name, data) = ready
        }
        let spot = try fileSpot(folder: folder, name: name)
        let mimeType = mime?.isEmpty == false ? mime! :(UTType(filenameExtension: (spot.name as NSString).pathExtension)?.preferredMIMEType ?? "application/octet-stream")
        var target = folderId
        if folderId == nil || !spot.folders.isEmpty {
            target = try await call { try await $0.placeFolder(spot.folders, under: folderId) }
        }
        let meta: [String: Any] = ["name": spot.name, "folder_id": target as Any? ?? NSNull(), "mime": mimeType,
                                   "description": description, "tags": tags,
                                   "source": source, "source_path": NSNull(), "original_modified_at": NSNull()]
        let (file, created) = try await call { try await $0.saveFile(meta: meta, data: data) }
        return ["file": try await call { try await $0.withFolders(file) } ?? file, "duplicate": !created]
    }

    /// A stored file's bytes in a temporary file named like it, to preview or share.
    func tempCopy(ofFile id: Int) async throws -> URL {
        guard let info = try await call({ try await $0.fileInfo(id) }) else { throw APIError.server("There is no stored file #\(id).") }
        let data = try await call { try await $0.fileData(id) }
        let name = ((info["name"] as? String) ?? "file").split(separator: "/").last.map(String.init) ?? "file"
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("file-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent(name)
        try data.write(to: url)
        return url
    }
}

extension APIClient {
    /// A method whose answer is any JSON (kept as Foundation objects, to hand to an app as is).
    func rpcJSON(_ method: String, _ args: [Any]) async throws -> Any? {
        let data = try await request("v1/rpc/\(method)", method: "POST", body: try json(args), auth: true)
        guard let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any] else { return nil }
        if let err = obj["error"] as? [String: Any] { throw APIError.server(err["message"] as? String ?? "Failed.") }
        return obj["ok"].flatMap { $0 is NSNull ? nil : $0 }
    }

    func allowedHosts() async throws -> [String] { try await rpc("allowed_hosts", nil, as: [String].self) ?? [] }
    func allowHost(_ host: String) async throws { _ = try await rpcJSON("allow_host", [host]) }
    func removeHost(_ host: String) async throws { _ = try await rpcJSON("remove_host", [host]) }
    func metaGet(_ key: String) async throws -> String? { try await rpc("meta_get", [key], as: String.self) }
    func metaSet(_ key: String, _ value: String) async throws { _ = try await rpcJSON("meta_set", [key, value]) }
    func metaDelete(_ key: String) async throws { _ = try await rpcJSON("meta_delete", [key]) }

    func fileList(query: String, mime: String, tag: String, limit: Int) async throws -> [Any] {
        (try await rpcJSON("vfile_list", [query, mime, tag, limit]) as? [Any]) ?? []
    }

    func fileInfo(_ id: Int) async throws -> [String: Any]? { try await rpcJSON("vfile_get", [id]) as? [String: Any] }

    func deleteFile(_ id: Int) async throws -> Bool { (try await rpcJSON("vfile_delete", [id]) as? Bool) ?? false }

    func fileData(_ id: Int) async throws -> Data {
        let (data, status) = try await response("v1/files/\(id)/data", auth: true, allowMissing: true)
        if status == 404 { throw APIError.server("The file's data is missing.") }
        return data
    }

    /// `POST /v1/files`: the bytes, with their metadata in the `X-TenKts-File` header.
    func saveFile(meta: [String: Any], data: Data) async throws -> ([String: Any], Bool) {
        if let local {
            let body: Data
            do { body = Data(try local.filePut(meta: String(decoding: try json(meta), as: UTF8.self), data: data).utf8) }
            catch let error as CoreError { throw APIError.server(error.message) }
            return try fileSaved(body)
        }
        var req = URLRequest(url: base.appendingPathComponent("v1/files"))
        req.httpMethod = "POST"
        req.httpBody = data
        req.setValue("application/octet-stream", forHTTPHeaderField: "Content-Type")
        APIClient.identify(&req)
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        req.setValue(try json(meta).base64EncodedString(), forHTTPHeaderField: "X-TenKts-File")
        let (body, resp) = try await URLSession.shared.data(for: req)
        let status = (resp as? HTTPURLResponse)?.statusCode ?? 0
        if status == 401 || status == 403 { throw APIError.signedOut }
        guard (200..<300).contains(status) else {
            throw APIError.server(String(decoding: body.prefix(300), as: UTF8.self))
        }
        return try fileSaved(body)
    }

    /// The reply to `POST /v1/files`: the file, and whether it is new.
    private func fileSaved(_ body: Data) throws -> ([String: Any], Bool) {
        guard let obj = try JSONSerialization.jsonObject(with: body) as? [String: Any] else {
            throw APIError.server(String(decoding: body.prefix(300), as: UTF8.self))
        }
        if let err = obj["error"] as? [String: Any] { throw APIError.server(err["message"] as? String ?? "Failed.") }
        guard let pair = obj["ok"] as? [Any], pair.count == 2, let file = pair[0] as? [String: Any] else {
            throw APIError.server("Unexpected answer from the server.")
        }
        return (file, pair[1] as? Bool ?? true)
    }
}

// MARK: showing things over whatever is on screen

/// Presents over the view controller on top (a sheet, a full-screen app), so
/// what an app or the model asks for always shows, whatever is open.
@MainActor
enum Presenter {
    static func present(_ vc: UIViewController) {
        // With several windows open (iPad), the one in use.
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let active = scenes.filter { $0.activationState == .foregroundActive } + scenes
        guard let root = active.compactMap(\.keyWindow).first?.rootViewController else { return }
        var top = root
        while let next = top.presentedViewController, !next.isBeingDismissed { top = next }
        // A sheet on its way out: present once it has gone.
        if let leaving = top.presentedViewController, leaving.isBeingDismissed, let coordinator = leaving.transitionCoordinator {
            coordinator.animate(alongsideTransition: nil) { _ in present(vc) }
            return
        }
        if let pop = vc.popoverPresentationController {
            pop.sourceView = top.view
            pop.sourceRect = CGRect(x: top.view.bounds.midX, y: top.view.bounds.midY, width: 0, height: 0)
            pop.permittedArrowDirections = []
        }
        top.present(vc, animated: true)
    }
}

extension AppModel {
    /// A file, in Quick Look.
    func preview(_ url: URL) {
        let source = QuickLookSource(url: url)
        quickLook = source // the controller does not keep its data source
        let ql = QLPreviewController()
        ql.dataSource = source
        Presenter.present(ql)
    }

    /// A file, in the share sheet (Save to Files, AirDrop, …).
    func share(_ url: URL) {
        Presenter.present(UIActivityViewController(activityItems: [url], applicationActivities: nil))
    }
}

final class QuickLookSource: NSObject, QLPreviewControllerDataSource {
    let url: URL
    init(url: URL) { self.url = url }
    func numberOfPreviewItems(in controller: QLPreviewController) -> Int { 1 }
    func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> QLPreviewItem { url as NSURL }
}

// MARK: calls from apps, and the model's tools

extension StageSession {
    /// Not on iPhone and iPad (no shell, no file system beyond shared folders).
    private static let unavailable: Set<String> = ["read_file", "write_file", "list_dir", "run_command"]

    /// The two tools that show an app: every request gets exactly one of them (`tinker_core::tools::SHOW_APP`).
    static let showApp = ["render_ui", "render_openui"]

    /// The model's tools besides `render_ui` that run here (`tinker_core::tools::specs`);
    /// `render_openui` is offered only while it is listed (not turned off).
    static var modelTools: [String] {
        ["render_openui", "split_ui", "read_window", "create_theme", "create_presentation", "list_folders", "folder_list", "folder_search",
         "folder_read", "folder_write", "folder_delete", "http_request", "open_url", "vfile_save", "vfile_list", "vfile_info",
         "vfile_read", "vfile_open", "vfile_export", "vfile_delete", "create_design_system", "get_design_system",
         "database_exists", "convert_datafile_to_db"] + libraryToolNames
    }

    /// One call from the app on screen (`appID`: its library row, for older storage).
    func handle(_ method: String, _ args: [String: Any], appID: Int?, midi: MidiOwner? = nil) async throws -> Any? {
        switch method {
        case "storage_get":
            let key = try text(args, "key")
            if let value = await model.storageGet(key) { return value }
            // Kept on this device by an earlier version of the app: move it to the server.
            if let appID, let data = UserDefaults.standard.data(forKey: "storage.\(appID).\(key)"),
               let old = try? JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed]) {
                try? await model.storageSet(key, old)
                UserDefaults.standard.removeObject(forKey: "storage.\(appID).\(key)")
                return old
            }
            return nil
        case "storage_set":
            try await model.storageSet(try text(args, "key"), args["value"])
            return nil
        case "shared_list", "shared_op":
            return try await sharedCall(method, args, appID: appID)
        case "ask":
            guard case .success(let settings) = await model.resolveModel() else {
                throw APIError.server("The model is not set up. Open Model settings.")
            }
            let question = try model.guarded((args["prompt"] as? String) ?? "", kind: "app", source: "tinker.ask", settings: settings)
            let reply = try await ask(settings: settings, prompt: question, system: args["system"] as? String, language: Self.language)
            return model.revealed(reply)
        case "soundfont_current":
            // For tk.synth: where the synthesizer and the chosen SoundFont load from, and the font's credits.
            return SoundFontStore.shared.pageInfo()
        case "speech_status":
            // For SpeechRecognition: whether a speech model is installed, and the catalog (Speech.swift).
            return SpeechStore.shared.status()
        case "speech_offer":
            return await speechOffer()
        case "speech_transcribe":
            return try await SpeechStore.transcribe(pcm: try text(args, "pcm"), lang: args["lang"] as? String, prompt: args["prompt"] as? String)
        case "answer":
            let reply = ((args["text"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if reply.isEmpty { throw APIError.server("Empty answer.") }
            if busy { throw APIError.server("Busy; try again in a moment.") }
            send(reply)
            return nil
        case "media_access":
            let audio = args["audio"] as? Bool ?? false, video = args["video"] as? Bool ?? false
            let what = audio && video ? String(localized: "Use the camera and microphone") : video ? String(localized: "Use the camera") : String(localized: "Use the microphone")
            guard await model.approve(what, detail: String(localized: "This app wants to record from your device."),
                                      longerLabel: String(localized: "Allow this app to use it this session"),
                                      key: "media:\(audio):\(video)", session: self, fromModel: false) else {
                throw APIError.server("The user denied access.")
            }
            return nil
        case "midi_access", "midi_open", "midi_close", "midi_send":
            guard let midi else { throw APIError.server("MIDI is only available to an app on screen.") }
            return try await midiCall(method, args, owner: midi)
        case "connector":
            // tinker.connector(id, tool, args): the app library, the databases, email and plugins, and the MCP servers.
            let tool = (args["tool"] as? String) ?? ""
            if isDataTool(tool) { return try await runDataTool(tool, args["args"] as? [String: Any] ?? [:], fromModel: false) }
            if isMcpTool(tool) { return try await runMcpTool(tool, args["args"] as? [String: Any] ?? [:], fromModel: false) }
            guard Self.libraryToolNames.contains(tool) else {
                throw APIError.server("There is no connector tool “\(tool)”, or its connector is not set up in /connectors.")
            }
            return try await runLibraryTool(tool, args["args"] as? [String: Any] ?? [:], fromModel: false)
        case "list_connectors":
            await model.mcp.prepare()
            var summary = (try JSONSerialization.jsonObject(with: Data(connectorsSummary().utf8))) as? [String: Any] ?? [:]
            summary["connectors"] = (summary["connectors"] as? [[String: Any]] ?? []) + model.data.summary(key: model.vault.key) + model.mcp.summary()
            return summary
        default:
            let value = try await run(method, args, fromModel: false)
            if let appID, Self.showingMethods.contains(method) { noteShown(appID: appID, method, args, value) }
            return value
        }
    }

    /// The app's calls whose answer may be a picture it showed (`tinker_core::shown`).
    private static let showingMethods: Set<String> = ["vfile_read", "folder_read", "http_request"]

    /// Note a picture the app showed, so Publish offers it (`note_shown` in the desktop's agent/widget.rs).
    /// It runs after the answer has gone back, and a failure only loses the note.
    private func noteShown(appID: Int, _ method: String, _ args: [String: Any], _ value: Any?) {
        guard var result = value as? [String: Any] else { return }
        // What the picture is, not the picture: its bytes stay out of the JSON.
        result["content"] = nil
        result["body"] = nil
        guard JSONSerialization.isValidJSONObject(args), JSONSerialization.isValidJSONObject(result),
              let a = try? JSONSerialization.data(withJSONObject: args),
              let r = try? JSONSerialization.data(withJSONObject: result) else { return }
        let argsJson = String(decoding: a, as: UTF8.self), resultJson = String(decoding: r, as: UTF8.self)
        // Not a picture (a text file, a web page): nothing to note, and nothing to read.
        guard shownNote(record: nil, html: "", method: method, argsJson: argsJson, resultJson: resultJson) != nil else { return }
        Task { await ShownRecords.shared.note(model, appID: appID, method: method, argsJson: argsJson, resultJson: resultJson) }
    }

    /// `speech_offer`: an app started listening and no speech model is ready, so ask to download one
    /// (`offer` in commands/speech.rs). Answers `speech_status`, whatever comes of it. A cellular
    /// connection is told in the same question, and someone who has no Speech card is not asked.
    private func speechOffer() async -> Any {
        let store = SpeechStore.shared
        // The card or another recognizer may be at it already: wait for that, not a second question.
        while store.offering || !store.downloading.isEmpty {
            guard (try? await Task.sleep(for: .milliseconds(300))) != nil else { return store.status() }
        }
        store.offering = true
        defer { store.offering = false }
        store.refresh()
        guard !store.ready, model.config.role.usesTools,
              let offered = store.models.first(where: { $0.id == SpeechStore.offered }) else { return store.status() }
        for _ in 0..<10 where !store.connectionKnown { try? await Task.sleep(for: .milliseconds(100)) }
        let size = ByteCountFormatter.string(fromByteCount: Int64(offered.size), countStyle: .file)
        var detail = String(localized: "This app wants to listen to you, and that takes a speech model. Download \(offered.name) (\(size))? It runs on this device: nothing you say leaves it. You can choose another in /speech.")
        if store.expensive {
            detail += "\n\n" + String(localized: "You are on a cellular connection. Download \(offered.name) (\(size)) anyway?")
        }
        guard await model.approve(String(localized: "Download a speech model"), detail: detail, longerLabel: "",
                                  key: "speech-model:\(offered.id)", session: self, fromModel: false) else {
            return store.status()
        }
        // No card is open, so a message says how it goes for as long as it does.
        let progress = Task {
            while !Task.isCancelled {
                let percent = Int(((store.downloading[offered.id] ?? nil) ?? 0) * 100)
                model.show(String(localized: "Downloading \(offered.name): \(percent)%"))
                try? await Task.sleep(for: .seconds(1))
            }
        }
        do {
            try await store.download(offered)
            progress.cancel()
            model.show(String(localized: "\(offered.name) downloaded."))
        } catch {
            progress.cancel()
            // What was downloaded stays: the card offers to resume, and so does the next offer.
            let message = describe(error)
            if message != String(localized: "Download cancelled.") { model.show(Bundle.main.localizedString(forKey: message, value: message, table: nil)) }
        }
        return store.status()
    }

    /// `navigator.requestMIDIAccess` and the ports it opens (Midi.swift): asks first, and system
    /// exclusive messages ask with a stronger prompt of their own.
    private func midiCall(_ method: String, _ args: [String: Any], owner: MidiOwner) async throws -> Any? {
        switch method {
        case "midi_access":
            let sysex = args["sysex"] as? Bool ?? false
            guard await model.approve(sysex ? String(localized: "Use MIDI devices, including system exclusive") : String(localized: "Use MIDI devices"),
                                      detail: sysex ? String(localized: "This app wants to play and listen to your MIDI devices, and to send and receive system exclusive messages, which can change a device's settings or memory.")
                                                    : String(localized: "This app wants to play and listen to your MIDI devices."),
                                      longerLabel: String(localized: "Allow this app to use them this session"),
                                      key: "midi:\(sysex)", session: self, fromModel: false) else {
                throw APIError.server("The user denied access.")
            }
            return try owner.access(sysex: sysex)
        case "midi_open":
            try owner.open(try text(args, "id"))
        case "midi_close":
            try owner.close(try text(args, "id"))
        default:
            try owner.send(try text(args, "id"), data: args["data"] as? [Any], delay: (args["delay"] as? NSNumber)?.doubleValue ?? 0)
        }
        return nil
    }

    /// What the app's calls and the model's tools share: the web, pages, stored files.
    func run(_ method: String, _ args: [String: Any], fromModel: Bool) async throws -> Any? {
        if Self.inviteTools.contains(method) {
            return try await runInviteTool(method, args, fromModel: fromModel)
        }
        if Self.libraryToolNames.contains(method) {
            return try await runLibraryTool(method, args, fromModel: fromModel)
        }
        if SharedFolders.tools.contains(method) {
            return try await runFolderTool(method, args, fromModel: fromModel)
        }
        if isDataTool(method) {
            return try await runDataTool(method, args, fromModel: fromModel)
        }
        if isMcpTool(method) {
            return try await runMcpTool(method, args, fromModel: fromModel)
        }
        if Self.unavailable.contains(method) {
            throw APIError.server("“\(method)” is not available on iPhone and iPad: there is no shell or file system here beyond the shared folders (tinker.folder). Keep files with tinker.files instead.")
        }
        switch method {
        case "create_theme":
            return try await createTheme(args, fromModel: fromModel)
        case "create_presentation":
            return try await createPresentation(args)
        case "create_design_system", "get_design_system":
            guard fromModel else { throw APIError.server("Only the assistant writes design systems.") }
            return try await designSystemTool(method, args)
        case "http_request":
            let input = String(decoding: try JSONSerialization.data(withJSONObject: args), as: UTF8.self)
            let info = try webRequestInfo(input: input)
            guard await model.approve(String(localized: "Make a web request"), detail: info.detail, longerLabel: String(localized: "Always allow \(info.host)"),
                                      host: info.host, key: "http:\(info.host)", session: self, fromModel: fromModel) else {
                throw APIError.server("The user denied this request.")
            }
            // The model's: a picture in the answer is shrunk to fit its context (Settings > Pictures).
            let out = fromModel
                ? try await webRequestForModel(input: input, maxKb: UInt32(model.config.webImageKB))
                : try await webRequest(input: input)
            return try JSONSerialization.jsonObject(with: Data(out.utf8))
        case "open_url", "browse":
            let address = try normalizeUrl(input: try text(args, "url"))
            guard let url = URL(string: address) else { throw APIError.server("Not a valid address.") }
            let host = url.host()?.lowercased() ?? ""
            guard await model.approve(String(localized: "Open a web page"), detail: address, longerLabel: String(localized: "Always allow \(host)"),
                                      host: host, key: "browse", session: self, fromModel: fromModel) else {
                throw APIError.server("The user denied opening the page.")
            }
            openBrowser(url)
            return ["url": address]
        case "database_exists":
            // Looked for freely, as on the desktop: among the SQLite connector's files and in the shared folders.
            let name = (args["name"] as? String) ?? ""
            let configured = model.data.sqlitePaths(key: model.vault.key)
            let out = try await model.folders.withAccess { folders in
                try databaseExists(name: name, configured: configured, folders: folders)
            }
            return try JSONSerialization.jsonObject(with: Data(out.utf8))
        case "convert_datafile_to_db":
            // Asks every time, as on the desktop.
            let info = try await file(args)
            let id = try number(args, "id")
            let fileName = (info["name"] as? String) ?? ""
            guard isSpreadsheet(name: fileName) else { throw APIError.server("Only CSV and Excel files can become a database.") }
            let name = args["name"] as? String, replace = args["replace"] as? Bool ?? false
            var detail = Self.label(info)
            if let name, !name.isEmpty { detail += "\n\n" + String(localized: "as the database “\(name)”") }
            if replace { detail += "\n\n" + String(localized: "replacing a database of that name") }
            guard await model.approve(String(localized: "Create a database"), detail: detail, longerLabel: "",
                                      key: "vfile:database:\(id)", session: self, fromModel: fromModel) else {
                throw APIError.server("The user denied creating the database.")
            }
            let data = try await model.call { try await $0.fileData(id) }
            return try await Task.detached {
                try Databases.convert(fileID: id, fileName: fileName, data: data, name: name, replace: replace)
            }.value
        case "vfile_save":
            let name = try text(args, "name")
            if args["from_path"] != nil { throw APIError.server("There are no files on the device to import; pass `content`.") }
            let content = (args["content"] as? String) ?? ""
            let data: Data
            if (args["encoding"] as? String) == "base64" {
                guard let d = Data(base64Encoded: content.trimmingCharacters(in: .whitespacesAndNewlines)) else {
                    throw APIError.server("Content is not valid base64.")
                }
                data = d
            } else {
                data = Data(content.utf8)
            }
            let source = (args["source"] as? String).flatMap { $0.isEmpty ? nil : $0 }
                ?? (fromModel ? "generated by the assistant" : "saved by an app")
            return try await model.saveFile(name: name, data: data, mime: args["mime"] as? String,
                                            description: (args["description"] as? String) ?? "",
                                            tags: (args["tags"] as? [String]) ?? [], source: source,
                                            folder: (args["folder"] as? String) ?? "")
        case "vfile_list":
            let files = try await model.call {
                try await $0.fileList(query: (args["query"] as? String) ?? "", mime: (args["mime"] as? String) ?? "",
                                      tag: (args["tag"] as? String) ?? "", limit: min((args["limit"] as? Int) ?? 50, 500))
            }
            let shown = try await model.call { try await $0.withFolders(files) } as? [Any] ?? files
            return ["count": files.count, "files": shown]
        case "vfile_info":
            return ["file": try await file(args)]
        case "vfile_read":
            let info = try await file(args)
            let id = try number(args, "id")
            if ((info["size"] as? Int) ?? 0) > 20 * 1024 * 1024 { throw APIError.server("The file is too large to read.") }
            let data = try await model.call { try await $0.fileData(id) }
            let content = (args["encoding"] as? String) == "base64" ? data.base64EncodedString() : String(decoding: data, as: UTF8.self)
            return ["file": info, "content": content]
        case "vfile_open":
            let info = try await file(args)
            let id = try number(args, "id")
            guard await model.approve(String(localized: "Open a stored file"), detail: Self.label(info), longerLabel: String(localized: "Allow opening this file this session"),
                                      key: "vfile:open:\(id)", session: self, fromModel: fromModel) else {
                throw APIError.server("The user denied opening the file.")
            }
            model.preview(try await model.tempCopy(ofFile: id))
            return ["opened": info["name"] ?? "", "note": "A read-only copy was opened; changes made there are not saved back."]
        case "vfile_export":
            let info = try await file(args)
            let id = try number(args, "id")
            // Confirmed every time, as on the desktop. On iOS the share sheet picks the place.
            guard await model.approve(String(localized: "Export a stored file"), detail: Self.label(info) + "\n\n" + String(localized: "with the share sheet (Save to Files, AirDrop…)"),
                                      longerLabel: "", key: "vfile:export:\(id)", session: self, fromModel: fromModel) else {
                throw APIError.server("The user denied exporting the file.")
            }
            model.share(try await model.tempCopy(ofFile: id))
            return ["exported": info["name"] ?? "", "note": "The share sheet is open; the user picks where it goes."]
        case "vfile_delete":
            let info = try await file(args)
            let id = try number(args, "id")
            guard await model.approve(String(localized: "Delete a stored file"), detail: Self.label(info), longerLabel: "",
                                      key: "vfile:delete:\(id)", session: self, fromModel: fromModel) else {
                throw APIError.server("The user denied deleting the file.")
            }
            let deleted = try await model.call { try await $0.deleteFile(id) }
            return ["deleted": deleted]
        default:
            throw APIError.server("Unknown method: \(method)")
        }
    }

    /// Run one of the model's tools; the answer goes back to the model as text.
    func runTool(_ name: String, _ input: String) async -> ToolOutcome {
        if name == "split_ui" { return splitUI(input) }
        if name == "read_window" { return readWindow(input) }
        if name == "set_citations" { return await recordCitations(input) }
        if name == "read_reference_app" { return await readReference(input) }
        // Reads of the databases need no approval (the desktop's SQLite connector); once the
        // SQLite connector is set up, it answers them (with its privacy and its other files).
        if isSqliteTool(name: name) && !model.data.sqliteReady(key: model.vault.key) {
            let (attached, folder) = (Databases.attachedFolder.path, Databases.folder.path)
            return await Task.detached { runSqliteTool(attached: attached, folder: folder, name: name, input: input) }.value
        }
        do {
            let args = (try? JSONSerialization.jsonObject(with: Data(input.utf8))) as? [String: Any] ?? [:]
            let value = try await run(name, args, fromModel: true)
            var text: String
            if let plain = value as? String {
                text = plain
            } else {
                let data = try JSONSerialization.data(withJSONObject: value ?? NSNull(), options: [.fragmentsAllowed])
                text = String(decoding: data, as: UTF8.self)
            }
            // A web picture was fitted to its own limit: cutting it short would break it.
            let picture = name == "http_request" ? ((value as? [String: Any])?["encoding"] != nil ? ((value as? [String: Any])?["body"] as? String)?.utf8.count ?? 0 : 0) : 0
            if text.utf8.count > 100_000 + picture { text = String(text.prefix(100_000 + picture)) + "\n…[truncated]" }
            if case .success(let settings) = model.config.resolve() {
                text = try model.guarded(text, kind: "tool", source: name, settings: settings)
            }
            if name == "open_url" {
                text = "Opened \(args["url"] as? String ?? "the page") in the browser on the stage, over the app. The user can browse from there and close it to return; keep any reply to one short sentence."
            }
            return ToolOutcome(content: text, isError: false)
        } catch {
            return ToolOutcome(content: describe(error), isError: true)
        }
    }

    func text(_ args: [String: Any], _ key: String) throws -> String {
        guard let s = args[key] as? String, !s.isEmpty else { throw APIError.server("Missing `\(key)`.") }
        return s
    }

    func number(_ args: [String: Any], _ key: String) throws -> Int {
        if let n = args[key] as? Int { return n }
        if let s = args[key] as? String, let n = Int(s) { return n }
        throw APIError.server("Missing `\(key)`.")
    }

    private func file(_ args: [String: Any]) async throws -> [String: Any] {
        let id = try number(args, "id")
        guard let info = try await model.call({ try await $0.fileInfo(id) }) else {
            throw APIError.server("There is no stored file #\(id).")
        }
        return try await model.call { try await $0.withFolders(info) } as? [String: Any] ?? info
    }

    private static func label(_ info: [String: Any]) -> String {
        "\(info["name"] ?? "file") (\(info["mime"] ?? "?"), \(info["size"] ?? 0) bytes)"
    }
}

// MARK: views

/// The approval prompt.
struct ApprovalSheet: View {
    let request: ApprovalRequest

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label(request.fromModel ? "The assistant wants to" : "This app wants to", systemImage: "hand.raised")
                .font(.subheadline).foregroundStyle(.secondary)
            Text(request.title).font(.title2.bold())
            ScrollView {
                Text(request.detail)
                    .font(.callout.monospaced())
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 200)
            .padding(12)
            .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 12))
            VStack(spacing: 10) {
                Button { request.decide(.once) } label: { Text("Allow once").frame(maxWidth: .infinity) }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
                if !request.longerLabel.isEmpty {
                    Button { request.decide(.longer) } label: { Text(request.longerLabel).frame(maxWidth: .infinity) }
                        .buttonStyle(.bordered)
                }
                Button(role: .cancel) { request.decide(.deny) } label: { Text("Deny").frame(maxWidth: .infinity) }
                    .buttonStyle(.bordered)
                    .keyboardShortcut(.cancelAction)
            }
            .controlSize(.large)
        }
        .padding(24)
        .presentationDetents([.medium, .large])
        .interactiveDismissDisabled()
    }
}

/// The pictures each app showed, as the library keeps them (`shownRecordKey`), for Publish to offer.
/// The record belongs to one version of the app, named by its HTML as the library keeps it, which is
/// read again after a few seconds; the record itself stays here while the app runs, and each change
/// is saved in turn.
@MainActor
final class ShownRecords {
    static let shared = ShownRecords()

    private struct Kept {
        var at: Date
        var html: String
        var record: String?
    }
    private var kept: [Int: Kept] = [:]
    private var saving: Set<Int> = []
    /// How long the app's HTML is taken as its version.
    private static let htmlFor: TimeInterval = 5

    func note(_ model: AppModel, appID: Int, method: String, argsJson: String, resultJson: String) async {
        let now = Date()
        if kept[appID].map({ now.timeIntervalSince($0.at) >= Self.htmlFor }) ?? true {
            // Apps not seen for a while are forgotten here (their records are saved).
            kept = kept.filter { now.timeIntervalSince($0.value.at) < 600 || saving.contains($0.key) }
            guard let found = try? await model.call({ try await $0.app(id: appID) }) else { return }
            var record = kept[appID]?.record
            if kept[appID] == nil {
                let key = shownRecordKey(appId: Int64(appID))
                record = try? await model.call { try await $0.metaGet(key) }
            }
            // Another note may have read it meanwhile: its record is the newer one.
            kept[appID] = Kept(at: Date(), html: found.html, record: kept[appID]?.record ?? record)
        }
        guard var entry = kept[appID],
              let next = shownNote(record: entry.record, html: entry.html, method: method, argsJson: argsJson, resultJson: resultJson) else { return }
        entry.record = next
        kept[appID] = entry
        await save(model, appID)
    }

    /// Save the app's record; while a save runs, the newest record is saved after it.
    private func save(_ model: AppModel, _ appID: Int) async {
        guard !saving.contains(appID) else { return }
        saving.insert(appID)
        defer { saving.remove(appID) }
        let key = shownRecordKey(appId: Int64(appID))
        var sent: String?
        while let record = kept[appID]?.record, record != sent {
            try? await model.call { try await $0.metaSet(key, record) }
            sent = record
        }
    }
}
