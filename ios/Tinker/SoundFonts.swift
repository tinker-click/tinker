import Combine
import SwiftUI
import UniformTypeIdentifiers
import WebKit

// SoundFonts (the desktop's /soundfonts): the instruments music apps play through `tk.synth`.
// The built-in font is in the app; larger ones are downloaded from their authors (checked
// against a pinned size and checksum by the engine, `tinker_core::soundfonts`) or added from a
// link or a file, and stay on the device. The page loads the synthesizer and the chosen font
// from the `tinker-sf` scheme (`SoundFontScheme`), only when an app first makes a sound.

extension Notification.Name {
    /// The person chose another font: open apps switch to it at once.
    static let soundFontChanged = Notification.Name("tinker.soundFontChanged")
}

@MainActor
@Observable
final class SoundFontStore {
    static let shared = SoundFontStore()

    /// The fonts' folder, in Application Support (fonts can be large and are not backed up).
    nonisolated static let shelf: SoundFontShelf = {
        var folder = URL.applicationSupportDirectory.appending(path: "SoundFonts", directoryHint: .isDirectory)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
        return SoundFontShelf.open(dir: folder.path)
    }()

    private(set) var fonts: [SoundFontInfo] = []
    /// Fonts being downloaded, with how far along (nil: not known yet).
    private(set) var downloading: [String: Double?] = [:]
    @ObservationIgnored private var transfers: [String: FontDownload] = [:]
    private let key = "soundfont"

    init() { refresh() }

    /// The font chosen in the screen; the built-in one when none (or when it is gone).
    private var chosen: String? {
        get { UserDefaults.standard.string(forKey: key) }
        set { UserDefaults.standard.set(newValue, forKey: key) }
    }

    var current: SoundFontInfo { Self.shelf.current(chosen: chosen) }

    func refresh() { fonts = Self.shelf.list(chosen: chosen) }

    func use(_ id: String) {
        chosen = id == builtinSoundfontId() ? nil : id
        refresh()
        NotificationCenter.default.post(name: .soundFontChanged, object: nil)
    }

    /// Download a font from the catalog, or one added from a link.
    func download(_ font: SoundFontInfo) async throws {
        guard let text = font.url, let url = URL(string: text), downloading[font.id] == nil else { return }
        let transfer = FontDownload { [weak self] done, total in
            Task { @MainActor in
                guard let self, self.downloading[font.id] != nil else { return }
                let fraction: Double? = total > 0 ? Double(done) / Double(total) : nil
                self.downloading[font.id] = .some(fraction)
            }
        }
        transfers[font.id] = transfer
        downloading[font.id] = .some(nil)
        defer {
            transfers[font.id] = nil
            downloading[font.id] = nil
        }
        let file = try await transfer.run(url)
        defer { try? FileManager.default.removeItem(at: file) }
        try Self.shelf.installDownload(id: font.id, path: file.path)
        refresh()
    }

    func cancel(_ id: String) { transfers[id]?.cancel() }

    func delete(_ id: String) throws {
        try Self.shelf.delete(id: id)
        refresh()
        // The current one gives way to the built-in font.
        if chosen == id {
            chosen = nil
            refresh()
            NotificationCenter.default.post(name: .soundFontChanged, object: nil)
        }
    }

    /// Add a font to download from a link; answers it.
    func add(link: String) throws -> SoundFontInfo {
        let id = try Self.shelf.addUrl(url: link, name: nil)
        refresh()
        guard let font = fonts.first(where: { $0.id == id }) else { throw APIError.server("Could not add the SoundFont.") }
        return font
    }

    /// Add a font from a file in Files (`.sf2`, `.sf3`, `.dls` or a zip).
    func add(file url: URL) throws {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        // The engine reads a plain path: a copy in the app's own folder, since Files may be a cloud placeholder.
        let copy = FileManager.default.temporaryDirectory.appending(path: "font-\(UUID().uuidString)")
        try FileManager.default.copyItem(at: url, to: copy)
        defer { try? FileManager.default.removeItem(at: copy) }
        _ = try Self.shelf.addFile(path: copy.path)
        refresh()
    }

    // MARK: what a page's tk.synth asks for

    static let scheme = "tinker-sf"
    private static let build = (Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String) ?? "1"

    /// Where to load the synthesizer and the current font from, and the font's credits (`tinker.soundfont()`).
    func pageInfo() -> [String: Any] {
        let font = current
        let base = "\(Self.scheme)://widget"
        return ["id": font.id,
                "url": "\(base)/_soundfont/\(font.id)?v=\(Self.shelf.version(id: font.id))",
                "synth": "\(base)/_synth.js?v=\(Self.build)",
                "worklet": "\(base)/_synth_worklet.js?v=\(Self.build)",
                "name": font.name, "author": font.author, "license": font.license,
                "license_url": font.licenseUrl ?? NSNull(), "homepage": font.homepage ?? NSNull()]
    }

    /// A saved page that plays instruments carries the built-in font inline, so it works without Tinker
    /// (the synthesizer comes from a CDN there). Empty for other pages.
    nonisolated static func standaloneScript(for html: String) -> String {
        guard html.contains("tk.synth"), let font = Self.shelf.list(chosen: nil).first(where: { $0.kind == "builtin" }) else { return "" }
        let info: [String: Any] = [
            "url": "data:application/octet-stream;base64," + builtinSoundfont().base64EncodedString(),
            "name": font.name, "author": font.author, "license": font.license,
            "license_url": font.licenseUrl ?? NSNull(), "homepage": font.homepage ?? NSNull()]
        guard let data = try? JSONSerialization.data(withJSONObject: info),
              let json = String(data: data, encoding: .utf8) else { return "" }
        return "<script>window.__tkSoundfont=\(json.replacingOccurrences(of: "</", with: "<\\/"))</script>"
    }
}

/// One download with its progress and a way to stop it.
private final class FontDownload: NSObject, URLSessionDownloadDelegate, @unchecked Sendable {
    private let progress: (Int64, Int64) -> Void
    private var continuation: CheckedContinuation<URL, Error>?
    private var task: URLSessionDownloadTask?
    private var session: URLSession?
    private let lock = NSLock()

    init(progress: @escaping (Int64, Int64) -> Void) { self.progress = progress }

    /// The downloaded bytes, in a temporary file the caller removes.
    func run(_ url: URL) async throws -> URL {
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (c: CheckedContinuation<URL, Error>) in
                lock.lock()
                continuation = c
                let session = URLSession(configuration: .default, delegate: self, delegateQueue: nil)
                let task = session.downloadTask(with: url)
                self.session = session
                self.task = task
                lock.unlock()
                task.resume()
            }
        } onCancel: { cancel() }
    }

    func cancel() { task?.cancel() }

    private func finish(_ result: Result<URL, Error>) {
        lock.lock()
        let c = continuation
        continuation = nil
        lock.unlock()
        session?.finishTasksAndInvalidate()
        c?.resume(with: result)
    }

    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didWriteData written: Int64,
                    totalBytesWritten: Int64, totalBytesExpectedToWrite: Int64) {
        progress(totalBytesWritten, totalBytesExpectedToWrite)
    }

    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didFinishDownloadingTo location: URL) {
        if let http = downloadTask.response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
            return finish(.failure(APIError.server(String(localized: "Could not download the SoundFont: the server answered \(http.statusCode)."))))
        }
        // The system removes `location` when this returns.
        let kept = FileManager.default.temporaryDirectory.appending(path: "font-\(UUID().uuidString)")
        do {
            try FileManager.default.moveItem(at: location, to: kept)
            finish(.success(kept))
        } catch {
            finish(.failure(error))
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        guard let error else { return }
        if (error as? URLError)?.code == .cancelled {
            finish(.failure(APIError.server(String(localized: "Download cancelled."))))
        } else {
            finish(.failure(APIError.server(String(localized: "Could not download the SoundFont: \(error.localizedDescription)"))))
        }
    }
}

// MARK: serving the page

/// The `tinker-sf` scheme a page loads the synthesizer, its audio worklet and the font from, the only
/// thing besides the app's own code an app may fetch (the page's CSP allows nothing else). The font is
/// read off the disk in pieces, on a queue of its own: it can be hundreds of megabytes.
final class SoundFontScheme: NSObject, WKURLSchemeHandler, @unchecked Sendable {
    static let shared = SoundFontScheme()
    private let queue = DispatchQueue(label: "tinker.soundfont", qos: .userInitiated)
    private let lock = NSLock()
    private var stopped: Set<ObjectIdentifier> = []

    private static let fontPrefix = "/_soundfont/"

    func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) {
        let path = task.request.url?.path ?? ""
        queue.async { [self] in serve(path, task) }
    }

    func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) {
        lock.lock()
        stopped.insert(ObjectIdentifier(task))
        lock.unlock()
    }

    private func isStopped(_ task: any WKURLSchemeTask) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return stopped.contains(ObjectIdentifier(task))
    }

    private func forget(_ task: any WKURLSchemeTask) {
        lock.lock()
        stopped.remove(ObjectIdentifier(task))
        lock.unlock()
    }

    private func respond(_ task: any WKURLSchemeTask, status: Int = 200, type: String, length: Int?) {
        var headers = ["Content-Type": type, "Access-Control-Allow-Origin": "*", "Cache-Control": "no-store",
                       "X-Content-Type-Options": "nosniff"]
        if let length { headers["Content-Length"] = String(length) }
        guard let url = task.request.url,
              let response = HTTPURLResponse(url: url, statusCode: status, httpVersion: "HTTP/1.1", headerFields: headers) else { return }
        task.didReceive(response)
    }

    private func serve(_ path: String, _ task: any WKURLSchemeTask) {
        defer { forget(task) }
        // The synthesizer's two scripts are in the app.
        let scripts = ["/_synth.js": "spessasynth", "/_synth_worklet.js": "spessasynth_worklet"]
        if let name = scripts[path] {
            guard let url = Bundle.main.url(forResource: name, withExtension: "js"), let data = try? Data(contentsOf: url) else {
                return fail(task, 404)
            }
            guard !isStopped(task) else { return }
            respond(task, type: "text/javascript; charset=utf-8", length: data.count)
            task.didReceive(data)
            return task.didFinish()
        }
        guard path.hasPrefix(Self.fontPrefix) else { return fail(task, 404) }
        let id = String(path.dropFirst(Self.fontPrefix.count)).removingPercentEncoding ?? ""
        if id == builtinSoundfontId() {
            let data = builtinSoundfont()
            guard !isStopped(task) else { return }
            respond(task, type: "application/octet-stream", length: data.count)
            task.didReceive(data)
            return task.didFinish()
        }
        guard let file = SoundFontStore.shelf.filePath(id: id), let handle = FileHandle(forReadingAtPath: file),
              let size = (try? FileManager.default.attributesOfItem(atPath: file))?[.size] as? Int else { return fail(task, 404) }
        defer { try? handle.close() }
        respond(task, type: "application/octet-stream", length: size)
        while !isStopped(task) {
            guard let chunk = try? handle.read(upToCount: 1 << 20), !chunk.isEmpty else { break }
            task.didReceive(chunk)
        }
        if !isStopped(task) { task.didFinish() }
    }

    private func fail(_ task: any WKURLSchemeTask, _ status: Int) {
        guard !isStopped(task) else { return }
        respond(task, status: status, type: "text/plain", length: 0)
        task.didFinish()
    }
}

// MARK: the screen

/// The fonts, to download, use, add and delete (the desktop's Soundfonts card).
struct SoundFontsView: View {
    @Environment(AppModel.self) private var app
    private let store = SoundFontStore.shared
    @State private var addingLink = false
    @State private var link = ""
    @State private var addingFile = false
    @State private var deleting: SoundFontInfo?

    var body: some View {
        List {
            Section {
                ForEach(store.fonts, id: \.id) { font in row(font) }
            } footer: {
                Text("Music apps play through the font in use. Fonts stay on this device; a larger font sounds better and takes longer to load.")
            }
        }
        .themedRows()
        .themedScreen()
        .navigationTitle("SoundFonts")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu {
                    Button { link = ""; addingLink = true } label: { Label("Add from a link…", systemImage: "link") }
                    Button { addingFile = true } label: { Label("Add from a file…", systemImage: "doc.badge.plus") }
                } label: { Image(systemName: "plus") }
                    .accessibilityLabel("Add a SoundFont")
                    .accessibilityIdentifier("soundfonts-add")
            }
        }
        .onAppear { store.refresh() }
        .alert("Add from a link…", isPresented: $addingLink) {
            TextField("https://…", text: $link)
                .textInputAutocapitalization(.never)
                .keyboardType(.URL)
                .autocorrectionDisabled()
            Button("Cancel", role: .cancel) {}
            Button("Add") { addLink() }
        } message: {
            Text("The address of an .sf2, .sf3 or .dls file, or a zip that holds one.")
        }
        .fileImporter(isPresented: $addingFile, allowedContentTypes: [.item]) { result in
            if case .success(let url) = result {
                do { try store.add(file: url) } catch { app.show(describe(error)) }
            }
        }
        .confirmationDialog("Delete “\(deleting?.name ?? "")”?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                            titleVisibility: .visible, presenting: deleting) { font in
            Button("Delete", role: .destructive) {
                do { try store.delete(font.id) } catch { app.show(describe(error)) }
            }
        } message: { font in
            Text(font.kind == "added" ? "It leaves your list; add it again to get it back." : "The file is removed from this device; you can download it again.")
        }
    }

    private func row(_ font: SoundFontInfo) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline) {
                Text(font.name).font(.headline)
                if font.current {
                    Text("In use").font(.caption.weight(.semibold)).foregroundStyle(.tint)
                }
                Spacer(minLength: 8)
                control(font)
            }
            Text(detail(font)).font(.caption).foregroundStyle(.secondary)
            if !font.about.isEmpty { Text(font.about).font(.caption).foregroundStyle(.secondary) }
            if let fraction = store.downloading[font.id] {
                if let fraction { ProgressView(value: fraction) } else { ProgressView() }
            }
            if let home = font.homepage.flatMap(URL.init(string:)) {
                Link(font.license.isEmpty ? home.host() ?? "" : font.license, destination: font.licenseUrl.flatMap(URL.init(string:)) ?? home)
                    .font(.caption)
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("soundfont-\(font.id)")
        .contextMenu {
            if font.downloaded && !font.current { Button { store.use(font.id) } label: { Label("Use", systemImage: "checkmark.circle") } }
            if font.kind != "builtin" && (font.downloaded || font.kind == "added") {
                Button(role: .destructive) { deleting = font } label: { Label("Delete", systemImage: "trash") }
            }
        }
        .swipeActions {
            if font.kind != "builtin" && (font.downloaded || font.kind == "added") {
                Button(role: .destructive) { deleting = font } label: { Label("Delete", systemImage: "trash") }
            }
        }
    }

    @ViewBuilder private func control(_ font: SoundFontInfo) -> some View {
        if store.downloading[font.id] != nil {
            Button("Stop") { store.cancel(font.id) }.buttonStyle(.bordered)
        } else if font.current {
            EmptyView()
        } else if font.downloaded {
            Button("Use") { store.use(font.id) }.buttonStyle(.borderedProminent)
        } else {
            Button("Download") {
                Task {
                    do { try await store.download(font) } catch { app.show(describe(error)) }
                }
            }
            .buttonStyle(.bordered)
        }
    }

    private func detail(_ font: SoundFontInfo) -> String {
        var parts: [String] = []
        if !font.author.isEmpty { parts.append(font.author) }
        if font.size > 0 { parts.append(ByteCountFormatter.string(fromByteCount: Int64(font.size), countStyle: .file)) }
        if font.kind == "added" { parts.append(String(localized: "Added by you")) }
        if font.kind == "builtin" { parts.append(String(localized: "Built in")) }
        return parts.joined(separator: " · ")
    }

    private func addLink() {
        do {
            let font = try store.add(link: link)
            Task {
                do { try await store.download(font) } catch { app.show(describe(error)) }
            }
        } catch {
            app.show(describe(error))
        }
    }
}
