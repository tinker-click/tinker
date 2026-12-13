import SwiftUI

// What helps find problems, as on the desktop: error reports sent to the server
// (src-tauri/src/report.rs, `POST /v1/errors`) and the debug log (/debug) of
// what the engine did. Reports carry only the error, where it happened, the
// app's version and the system; Settings can turn them off, and so does
// TENKTS_NO_ERROR_REPORTS in the environment (the UI tests).

/// Errors waiting to be sent. Anything may add one (from any thread); the app
/// sends them when a request ends.
final class ErrorReports: @unchecked Sendable {
    static let shared = ErrorReports()

    /// A run sends at most this many, each distinct one once.
    private static let maxPerRun = 20
    private let lock = NSLock()
    private var queue: [(kind: String, message: String, context: String)] = []
    private var seen: Set<String> = []

    static var enabled: Bool {
        ProcessInfo.processInfo.environment["TENKTS_NO_ERROR_REPORTS"] == nil
            && (UserDefaults.standard.object(forKey: "errorReports") as? Bool ?? true)
    }

    func add(_ kind: String, _ message: String, context: String = "") {
        guard Self.enabled, !message.isEmpty else { return }
        lock.lock()
        defer { lock.unlock() }
        let key = kind + "|" + message
        guard !seen.contains(key), seen.count < Self.maxPerRun else { return }
        seen.insert(key)
        queue.append((kind, message, context))
    }

    private func takeQueue() -> [(kind: String, message: String, context: String)] {
        lock.lock()
        defer { lock.unlock() }
        let batch = queue
        queue = []
        return batch
    }

    /// An error shown to the person that is a bug rather than a circumstance:
    /// the engine panicked, or an answer could not be read.
    func noteIfUnexpected(_ error: Error) {
        let type = String(describing: Swift.type(of: error))
        if type == "UniffiInternalError" || error is DecodingError {
            add("ios", String(describing: error), context: type)
        }
    }

    /// Send what is waiting, with what the engine reported.
    @MainActor
    func flush(_ model: AppModel) async {
        for r in takeEngineReports() { add(r.kind, r.message, context: r.context) }
        let batch = takeQueue()
        guard Self.enabled, !model.onDevice, !batch.isEmpty, let base = try? APIClient.normalize(model.serverURL) else { return }
        let client = model.client ?? APIClient(base: base)
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
        let os = "\(UIDevice.current.systemName) \(UIDevice.current.systemVersion) (\(UIDevice.current.model))"
        for r in batch {
            debugNote(kind: "error", summary: "\(r.kind): \(r.message)", detail: r.context)
            try? await client.sendErrorReport(["kind": r.kind, "message": String(r.message.prefix(4000)),
                                               "context": String(r.context.prefix(4000)), "stack": "",
                                               "app_version": version, "os": os],
                                              signedIn: model.client != nil)
        }
    }
}

extension APIClient {
    /// `POST /v1/errors` (answers 204).
    func sendErrorReport(_ report: [String: Any], signedIn: Bool) async throws {
        _ = try await request("v1/errors", method: "POST", body: try json(report), auth: signedIn)
    }
}

// MARK: the debug log

struct DebugLogView: View {
    @State private var entries: [DebugEntry] = []
    @State private var recording = debugIsRecording()
    @State private var shared: URL?

    var body: some View {
        List {
 Group {
            Section {
                Toggle("Record model requests", isOn: $recording)
                    .onChange(of: recording) { _, on in debugSetRecording(on: on) }
            } footer: {
                Text("While on, every request to the model and everything it streams back is kept here (in memory, the last 2000 entries) until the app quits. Errors are always kept.")
            }
            Section {
                ForEach(entries.reversed(), id: \.id) { e in
                    NavigationLink {
                        ScrollView {
                            Text(e.detail.isEmpty ? e.summary : e.detail)
                                .font(.caption.monospaced())
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding()
                        }
                        .navigationTitle(e.kind)
                    } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            HStack {
                                Text(e.kind).font(.caption.bold()).foregroundStyle(e.kind == "error" || e.kind == "report" ? .red : .secondary)
                                Spacer()
                                Text(Date(timeIntervalSince1970: e.time), format: .dateTime.hour().minute().second())
                                    .font(.caption2).foregroundStyle(.tertiary)
                            }
                            Text(e.summary).font(.caption.monospaced()).lineLimit(2)
                        }
                    }
                }
            }
        }
 .themedRows()
}
.themedScreen()
        .overlay {
            if entries.isEmpty {
                ContentUnavailableView("Nothing recorded", systemImage: "ladybug",
                                       description: Text("Turn on Record model requests, then send a request."))
            }
        }
        .navigationTitle("Debug log")
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Button { share() } label: { Image(systemName: "square.and.arrow.up") }
                    .accessibilityLabel("Share the log")
                    .disabled(entries.isEmpty)
                Button(role: .destructive) { debugClear(); entries = [] } label: { Image(systemName: "trash") }
                    .accessibilityLabel("Clear the log")
            }
        }
        .refreshable { entries = debugEntries(after: 0) }
        .task {
            // Keep up while it is open.
            while !Task.isCancelled {
                let more = debugEntries(after: entries.last?.id ?? 0)
                if !more.isEmpty { entries.append(contentsOf: more) }
                try? await Task.sleep(for: .seconds(1))
            }
        }
        .sheet(item: $shared) { url in ShareSheet(url: url).presentationDetents([.medium, .large]) }
    }

    private func share() {
        let text = entries.map { e in
            "[\(Date(timeIntervalSince1970: e.time).formatted(.iso8601))] \(e.kind): \(e.summary)\n\(e.detail)\n"
        }.joined(separator: "\n")
        let url = FileManager.default.temporaryDirectory.appending(path: "tinker-debug-log.txt")
        if (try? Data(text.utf8).write(to: url)) != nil { shared = url }
    }
}
