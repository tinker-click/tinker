import Network
import SwiftUI
import UniformTypeIdentifiers

// Speech recognition (the desktop's /speech): the Whisper model apps listen with, through the
// page's `SpeechRecognition` and `tk.speech.listen`. No model ships with the app: the card
// downloads one from the catalog (`core/speech/catalog.toml`; checked against a pinned size and
// checksum by the engine, `tinker_core::speech`) into Application Support/speech, which stays out
// of backups. An interrupted download keeps its bytes and resumes with a Range request. The page
// records the microphone itself and sends utterances to `speech_transcribe` (Bridge.swift); the
// engine runs on a queue of its own, never the main thread. The person may add a Whisper model of
// their own, from a link (downloaded like the catalog's, its size learned when it has come) or a
// file in Files; the engine checks it is one, and removing it takes it off the list.

@MainActor
@Observable
final class SpeechStore {
    static let shared = SpeechStore()

    /// The models' folder, in Application Support (they are large and are not backed up).
    nonisolated static let shelf: SpeechShelf = {
        var folder = URL.applicationSupportDirectory.appending(path: "speech", directoryHint: .isDirectory)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
        return SpeechShelf.open(dir: folder.path)
    }()

    private(set) var models: [SpeechModelInfo] = []
    private(set) var diskUsed: UInt64 = 0
    /// Models being downloaded, with how far along (nil: not known yet).
    private(set) var downloading: [String: Double?] = [:]
    @ObservationIgnored private var transfers: [String: SpeechDownload] = [:]
    /// Whether the connection is cellular or a hotspot, where a download of tens of megabytes asks first.
    private(set) var expensive = false
    /// Whether `expensive` has its first answer, a moment after this store is made.
    @ObservationIgnored private(set) var connectionKnown = false
    /// A `speech_offer` is under way: another one waits for it, not a second question.
    @ObservationIgnored var offering = false
    /// What `speech_offer` downloads: the smallest that knows many languages (commands/speech.rs).
    static let offered = "whisper-tiny"
    @ObservationIgnored private let monitor = NWPathMonitor()
    private static let key = "speech_model"

    init() {
        refresh()
        monitor.pathUpdateHandler = { [weak self] path in
            let costly = path.isExpensive || path.isConstrained
            Task { @MainActor in
                self?.expensive = costly
                self?.connectionKnown = true
            }
        }
        monitor.start(queue: DispatchQueue(label: "tinker.speech.path"))
    }

    /// The model chosen in the screen; the first installed one when none (or when it is gone).
    nonisolated static var chosen: String? {
        get { UserDefaults.standard.string(forKey: key) }
        set { UserDefaults.standard.set(newValue, forKey: key) }
    }

    var current: SpeechModelInfo? { models.first(where: \.current) }

    func refresh() {
        models = Self.shelf.list(chosen: Self.chosen)
        diskUsed = Self.shelf.diskUsed()
    }

    func use(_ id: String) {
        Self.chosen = id
        refresh()
    }

    /// Download a model, resuming what an earlier try left; installs it when it checks out.
    func download(_ model: SpeechModelInfo) async throws {
        guard downloading[model.id] == nil, let url = URL(string: model.url) else { return }
        let offset = try Self.shelf.resumeOffset(id: model.id)
        let part = try Self.shelf.partPath(id: model.id)
        let transfer = SpeechDownload(path: part, offset: offset) { [weak self] done, total in
            Task { @MainActor in
                guard let self, self.downloading[model.id] != nil else { return }
                let fraction: Double? = total > 0 ? Double(done) / Double(total) : nil
                self.downloading[model.id] = .some(fraction)
            }
        }
        transfers[model.id] = transfer
        downloading[model.id] = .some(offset > 0 && model.size > 0 ? Double(offset) / Double(model.size) : nil)
        defer {
            transfers[model.id] = nil
            downloading[model.id] = nil
            refresh()
        }
        try await transfer.run(url)
        // Checking the checksum reads the whole file.
        let id = model.id
        try await Task.detached { try Self.shelf.finishPart(id: id) }.value
        Self.chosen = Self.shelf.chosenAfterInstall(chosen: Self.chosen, id: id)
    }

    func cancel(_ id: String) { transfers[id]?.cancel() }

    /// Add a model to download from a link; answers it.
    func add(link: String) throws -> SpeechModelInfo {
        let id = try Self.shelf.addLink(url: link)
        refresh()
        guard let model = models.first(where: { $0.id == id }) else { throw APIError.server("No speech model by that name.") }
        return model
    }

    /// Add the model in a file from Files (a whisper.cpp `.bin`): checked and put in place. Answers its name.
    func add(file url: URL) async throws -> String {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        // The engine reads a plain path and names the model after the file: a copy under the file's own
        // name (Files may hand over a cloud placeholder), off the main thread, as models are large.
        let id = try await Task.detached(priority: .userInitiated) {
            let folder = FileManager.default.temporaryDirectory.appending(path: "speech-\(UUID().uuidString)", directoryHint: .isDirectory)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: folder) }
            let copy = folder.appending(path: url.lastPathComponent)
            try FileManager.default.copyItem(at: url, to: copy)
            return try Self.shelf.importFile(path: copy.path)
        }.value
        Self.chosen = Self.shelf.chosenAfterInstall(chosen: Self.chosen, id: id)
        refresh()
        return models.first(where: { $0.id == id })?.name ?? ""
    }

    /// The engine's words that have words of their own here (as the desktop's `sp.err_*`); the rest as
    /// the string catalog has them.
    nonisolated static func friendly(_ message: String) -> String {
        switch message {
        case "This file is not a Whisper model (a whisper.cpp .bin file).":
            return String(localized: "This file is not a Whisper model: use a whisper.cpp .bin file.")
        case "This speech model is larger than 4 GB.":
            return String(localized: "This model is larger than 4 GB.")
        case _ where message.hasPrefix("Not a valid address: "):
            return String(localized: "That is not a web link (http or https).")
        default:
            return Bundle.main.localizedString(forKey: message, value: message, table: nil)
        }
    }

    func delete(_ id: String) throws {
        try Self.shelf.delete(id: id)
        if Self.chosen == id { Self.chosen = nil }
        refresh()
    }

    // MARK: what a page's SpeechRecognition asks for

    /// `speech_status`: `{ready, model, models}` (the protocol in docs/speech-protocol.md).
    func status() -> Any {
        let json = Self.shelf.statusJson(chosen: Self.chosen)
        return (try? JSONSerialization.jsonObject(with: Data(json.utf8))) ?? ["ready": false]
    }

    /// `status()`'s `ready`: the chosen model is installed.
    var ready: Bool { (status() as? [String: Any])?["ready"] as? Bool ?? false }

    /// `speech_transcribe`: up to 30 s of 16 kHz mono PCM in base64, as `{text, lang}`. The engine blocks
    /// while the model works (and queues other calls), so it runs off the main thread.
    nonisolated static func transcribe(pcm: String, lang: String?, prompt: String?) async throws -> [String: Any] {
        let chosen = Self.chosen
        let language = lang.flatMap { $0.isEmpty || $0 == "auto" ? nil : $0 }
        let prompt = prompt.flatMap { $0.isEmpty ? nil : $0 }
        let result = try await Task.detached(priority: .userInitiated) {
            try shelf.transcribe(chosen: chosen, pcmBase64: pcm, lang: language, prompt: prompt)
        }.value
        return ["text": result.text, "lang": result.lang]
    }
}

/// One download with its progress and a way to stop it. The bytes are appended to the engine's part file
/// (from `offset`, asking the server for the rest with a Range request); a stopped or failed download
/// leaves them there to resume from.
private final class SpeechDownload: NSObject, URLSessionDataDelegate, @unchecked Sendable {
    private let path: String
    private var offset: UInt64
    private let progress: (Int64, Int64) -> Void
    private var continuation: CheckedContinuation<Void, Error>?
    private var task: URLSessionDataTask?
    private var session: URLSession?
    private var handle: FileHandle?
    private var written: Int64 = 0
    private var total: Int64 = 0
    private var failure: Error?
    private let lock = NSLock()

    init(path: String, offset: UInt64, progress: @escaping (Int64, Int64) -> Void) {
        self.path = path
        self.offset = offset
        self.progress = progress
    }

    func run(_ url: URL) async throws {
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (c: CheckedContinuation<Void, Error>) in
                lock.lock()
                continuation = c
                // One callback at a time, so the file is written in order.
                let queue = OperationQueue()
                queue.maxConcurrentOperationCount = 1
                let session = URLSession(configuration: .default, delegate: self, delegateQueue: queue)
                var request = URLRequest(url: url)
                if offset > 0 { request.setValue("bytes=\(offset)-", forHTTPHeaderField: "Range") }
                let task = session.dataTask(with: request)
                self.session = session
                self.task = task
                lock.unlock()
                task.resume()
            }
        } onCancel: { cancel() }
    }

    func cancel() { task?.cancel() }

    private func finish(_ result: Result<Void, Error>) {
        lock.lock()
        let c = continuation
        continuation = nil
        lock.unlock()
        try? handle?.close()
        handle = nil
        session?.finishTasksAndInvalidate()
        c?.resume(with: result)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
                    completionHandler: @escaping (URLSession.ResponseDisposition) -> Void) {
        guard let http = response as? HTTPURLResponse, [200, 206].contains(http.statusCode) else {
            failure = APIError.server(String(localized: "Could not download the speech model: the server answered \((response as? HTTPURLResponse)?.statusCode ?? 0)."))
            return completionHandler(.cancel)
        }
        do {
            // A server that ignores the Range request sends the whole file: start over.
            if http.statusCode == 200 { offset = 0 }
            if !FileManager.default.fileExists(atPath: path) { FileManager.default.createFile(atPath: path, contents: nil) }
            let file = try FileHandle(forWritingTo: URL(fileURLWithPath: path))
            if offset == 0 { try file.truncate(atOffset: 0) } else { try file.seek(toOffset: offset) }
            handle = file
            total = Int64(offset) + max(response.expectedContentLength, 0)
            written = Int64(offset)
            progress(written, total)
            completionHandler(.allow)
        } catch {
            failure = error
            completionHandler(.cancel)
        }
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        do {
            try handle?.write(contentsOf: data)
            written += Int64(data.count)
            progress(written, total)
        } catch {
            failure = error
            dataTask.cancel()
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        if let failure { return finish(.failure(failure)) }
        guard let error else { return finish(.success(())) }
        if (error as? URLError)?.code == .cancelled {
            finish(.failure(APIError.server(String(localized: "Download cancelled."))))
        } else {
            finish(.failure(APIError.server(String(localized: "Could not download the speech model: \(error.localizedDescription)"))))
        }
    }
}

// MARK: the screen

/// The speech models, to download, use, add and delete (the desktop's Speech card).
struct SpeechView: View {
    @Environment(AppModel.self) private var app
    private let store = SpeechStore.shared
    @State private var asking: SpeechModelInfo?
    @State private var deleting: SpeechModelInfo?
    @State private var addingLink = false
    @State private var link = ""
    @State private var addingFile = false
    @State private var importing = false

    var body: some View {
        List {
            Section {
                ForEach(store.models, id: \.id) { model in row(model) }
            } header: {
                Text("The model that turns what you say into text for apps that listen through the microphone. Models are downloaded on demand and run on this device: nothing you say leaves it.")
                    .textCase(nil)
            } footer: {
                VStack(alignment: .leading, spacing: 6) {
                    Text(store.diskUsed > 0
                         ? String(localized: "\(ByteCountFormatter.string(fromByteCount: Int64(store.diskUsed), countStyle: .file)) used on this device")
                         : String(localized: "No models downloaded."))
                    Text("Spoken voices (apps that talk) come from your system, not from here. The models are OpenAI's Whisper, under the MIT license.")
                }
            }
        }
        .themedRows()
        .themedScreen()
        .navigationTitle("Speech recognition")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu {
                    Button { link = ""; addingLink = true } label: { Label("Add from a link…", systemImage: "link") }
                    Button { addingFile = true } label: { Label("Add from a file…", systemImage: "doc.badge.plus") }
                } label: {
                    if importing { ProgressView() } else { Image(systemName: "plus") }
                }
                .disabled(importing)
                .accessibilityLabel("Add a speech model")
                .accessibilityIdentifier("speech-add")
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
            Text("The address of a Whisper model: a whisper.cpp .bin file.")
        }
        .fileImporter(isPresented: $addingFile, allowedContentTypes: [.item]) { result in
            if case .success(let url) = result { addFile(url) }
        }
        .confirmationDialog("Cellular connection", isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }),
                            titleVisibility: .visible, presenting: asking) { model in
            Button("Download") { start(model) }
            Button("Cancel", role: .cancel) {}
        } message: { model in
            // An added model's size is not known before it has come.
            Text(model.size > 0
                 ? String(localized: "You are on a cellular connection. Download \(model.name) (\(size(model.size))) anyway?")
                 : String(localized: "You are on a cellular connection. Download \(model.name) anyway?"))
        }
        .confirmationDialog(deleteTitle, isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                            titleVisibility: .visible, presenting: deleting) { model in
            Button(role: .destructive) {
                do { try store.delete(model.id) } catch { app.show(describe(error)) }
            } label: {
                if model.added { Text("Remove") } else { Text("Delete") }
            }
        } message: { model in
            if !model.added { Text("Delete the downloaded \(model.name)? You can download it again later.") }
        }
    }

    private func size(_ bytes: UInt64) -> String { ByteCountFormatter.string(fromByteCount: Int64(bytes), countStyle: .file) }

    /// A model the person added leaves the list; one from the catalog only leaves the device.
    private var deleteTitle: String {
        guard let model = deleting else { return "" }
        return model.added
            ? String(localized: "Remove \(model.name) from the list and delete its files?")
            : String(localized: "Delete “\(model.name)”?")
    }

    /// The catalog's text is the key of its translations; a model the person added says where it came from.
    private func about(_ model: SpeechModelInfo) -> String {
        guard model.added else { return Bundle.main.localizedString(forKey: model.about, value: model.about, table: nil) }
        guard let host = URL(string: model.url)?.host() else { return String(localized: "Added from a file.") }
        return String(localized: "Added from \(host).")
    }

    private func row(_ model: SpeechModelInfo) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline) {
                Text(model.name).font(.headline)
                if model.current {
                    Text("In use").font(.caption.weight(.semibold)).foregroundStyle(.tint)
                }
                Spacer(minLength: 8)
                control(model)
            }
            Text(about(model)).font(.caption).foregroundStyle(.secondary)
            let info = detail(model)
            if !info.isEmpty { Text(info).font(.caption).foregroundStyle(.secondary) }
            if let fraction = store.downloading[model.id] {
                if let fraction { ProgressView(value: fraction) } else { ProgressView() }
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("speech-\(model.id)")
        .contextMenu {
            if model.installed && !model.current { Button { store.use(model.id) } label: { Label("Use", systemImage: "checkmark.circle") } }
            if removable(model) { deleteButton(model) }
        }
        .swipeActions {
            if removable(model) { deleteButton(model) }
        }
    }

    private func deleteButton(_ model: SpeechModelInfo) -> some View {
        Button(role: .destructive) { deleting = model } label: {
            if model.added { Label("Remove", systemImage: "trash") } else { Label("Delete", systemImage: "trash") }
        }
    }

    /// Installed, an interrupted download to throw away, or one the person added; not while it downloads.
    private func removable(_ model: SpeechModelInfo) -> Bool {
        store.downloading[model.id] == nil && (model.installed || model.partial > 0 || model.added)
    }

    @ViewBuilder private func control(_ model: SpeechModelInfo) -> some View {
        if store.downloading[model.id] != nil {
            Button("Cancel") { store.cancel(model.id) }.buttonStyle(.bordered)
        } else if model.current {
            EmptyView()
        } else if model.installed {
            Button("Use") { store.use(model.id) }.buttonStyle(.borderedProminent)
        } else if !model.url.isEmpty {
            Button(model.partial > 0 && model.size > 0
                   ? String(localized: "Resume (\(min(99, Int(model.partial * 100 / model.size)))%)")
                   : model.size > 0 ? String(localized: "Download (\(size(model.size)))") : String(localized: "Download")) {
                if store.expensive { asking = model } else { start(model) }
            }
            .buttonStyle(.bordered)
        }
    }

    /// Size, languages and license; an added model knows its size and languages once it has come.
    private func detail(_ model: SpeechModelInfo) -> String {
        let languages = switch model.languages {
        case "": ""
        case "en": String(localized: "English only")
        default: String(localized: "Multilingual")
        }
        return [model.size > 0 ? size(model.size) : "", languages, model.license]
            .filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// A link's model is downloaded at once.
    private func addLink() {
        do {
            let model = try store.add(link: link)
            if !model.installed && store.downloading[model.id] == nil {
                if store.expensive { asking = model } else { start(model) }
            }
        } catch {
            app.show(SpeechStore.friendly(describe(error)))
        }
    }

    private func addFile(_ url: URL) {
        importing = true
        Task {
            defer { importing = false }
            do {
                let name = try await store.add(file: url)
                app.show(String(localized: "\(name) added."))
            } catch {
                app.show(SpeechStore.friendly(describe(error)))
            }
        }
    }

    private func start(_ model: SpeechModelInfo) {
        Task {
            do {
                try await store.download(model)
                app.show(String(localized: "\(model.name) downloaded."))
            } catch {
                // What was downloaded stays: the button now offers to resume.
                let message = describe(error)
                if message != String(localized: "Download cancelled.") { app.show(SpeechStore.friendly(message)) }
            }
        }
    }
}
