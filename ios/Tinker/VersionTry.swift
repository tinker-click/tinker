import SwiftUI

// MARK: what a version holds

/// Which changes a version holds, and so what making it current would leave out
/// or bring back (the desktop's version-lineage.js). A version builds on the one
/// before it; a restored version holds what the version it copies holds.
enum VersionLineage {
    /// The version numbers of the changes `number` holds, itself included.
    static func changes(in versions: [VersionSummary], _ number: Int) -> Set<Int> {
        let byNumber = Dictionary(versions.map { ($0.version, $0) }, uniquingKeysWith: { a, _ in a })
        let numbers = versions.map(\.version).sorted()
        // The newest version under `n`: deleted versions are not in the list.
        func before(_ n: Int) -> Int? { numbers.last { $0 < n } }
        var held = Set<Int>()
        var seen = Set<Int>()
        var n: Int? = number
        while let at = n, !seen.contains(at) {
            seen.insert(at)
            guard let v = byNumber[at] else { n = before(at); continue }
            if v.kind == "restored", let from = v.restoredFrom { n = from; continue }
            held.insert(at)
            n = before(at)
        }
        return held
    }

    /// Requests made more than once come together, with how many versions they made.
    struct Change: Identifiable {
        let request: String
        let version: Int
        let created: Date
        var count: Int
        var id: Int { version }
    }

    /// What making `target` current in place of `current` leaves out and brings back, newest first.
    static func plan(_ versions: [VersionSummary], current: Int, target: Int) -> (loses: [Change], regains: [Change]) {
        let now = changes(in: versions, current)
        let then = changes(in: versions, target)
        func group(_ numbers: Set<Int>) -> [Change] {
            var out: [Change] = []
            var index: [String: Int] = [:]
            for v in versions.filter({ numbers.contains($0.version) }).sorted(by: { $0.version > $1.version }) {
                let key = v.request.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
                if let i = index[key] { out[i].count += 1 }
                else {
                    index[key] = out.count
                    out.append(Change(request: v.request, version: v.version, created: v.created, count: 1))
                }
            }
            return out
        }
        return (group(now.subtracting(then)), group(then.subtracting(now)))
    }
}

// MARK: Try

/// An older version, running, beside what going back to it would leave out and
/// bring back. Nothing changes until Make current.
struct TryVersionView: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.colorScheme) private var scheme
    let app: AppSummary
    let version: VersionSummary
    let versions: [VersionSummary]
    @State private var html: String?
    @State private var error: String?
    @State private var errors: [String] = []
    @State private var started = false

    private var current: VersionSummary? { versions.first(where: \.current) ?? versions.first }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                Text("Trying version \(version.version), from \(version.created.formatted(date: .abbreviated, time: .shortened)). Your app has not changed.")
                    .font(.subheadline).foregroundStyle(.secondary)
                Group {
                    if let html {
                        let dark = scheme == .dark
                        WidgetWebView(appID: nil, html: html,
                                      onError: { errors.append(String($0.prefix(200))) },
                                      onLoaded: { _ in Task { @MainActor in try? await Task.sleep(for: .seconds(1.5)); started = true } },
                                      theme: model.themes.current?.tokens(dark: dark) ?? [:],
                                      dark: dark,
                                      trial: true)
                            .accessibilityLabel(Text("Version \(version.version), on trial"))
                    } else if let error {
                        ContentUnavailableView("Could not open this version", systemImage: "exclamationmark.triangle", description: Text(error))
                    } else {
                        ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                }
                .frame(height: 420)
                .clipShape(RoundedRectangle(cornerRadius: 12))
                .overlay(RoundedRectangle(cornerRadius: 12).stroke(.separator))
                health
                plan
            }
            .padding()
        }
        .navigationTitle("Version \(version.version)")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("Make version \(version.version) current") {
                    Task {
                        await workbench.restore(version: version, of: app.id)
                        workbench.versionsOf = nil
                    }
                }
            }
        }
        .task {
            do {
                guard let page = try await model.call({ try await $0.versionHTML(app.id, number: version.version) }) else {
                    throw APIError.server("That version no longer exists.")
                }
                html = page
            } catch { self.error = describe(error) }
        }
    }

    @ViewBuilder private var health: some View {
        if let first = errors.first {
            Group {
                if errors.count == 1 { Text("This version reported an error: \(first)") }
                else { Text("This version reported \(errors.count) errors. The first: \(first)") }
            }
            .font(.subheadline).foregroundStyle(.red)
        } else {
            (started ? Text("This version started without errors.") : Text("Starting this version…"))
                .font(.subheadline).foregroundStyle(.secondary)
        }
    }

    @ViewBuilder private var plan: some View {
        let now = current?.version ?? version.version
        let p = VersionLineage.plan(versions, current: now, target: version.version)
        if !p.loses.isEmpty {
            section(Text("Going back leaves out these changes from version \(now)"), p.loses, color: .red)
        }
        if !p.regains.isEmpty {
            section(Text("It brings back"), p.regains, color: .accentColor)
        }
        if p.loses.isEmpty && p.regains.isEmpty {
            Text("This version holds the same changes as the app on screen.").font(.subheadline)
        }
        Text("Every version stays in the list, so you can come back to version \(now) at any time.")
            .font(.footnote).foregroundStyle(.secondary)
    }

    private func section(_ heading: Text, _ changes: [VersionLineage.Change], color: Color) -> some View {
        let shown = changes.prefix(6)
        return VStack(alignment: .leading, spacing: 8) {
            heading.font(.subheadline.weight(.semibold))
            ForEach(Array(shown)) { c in
                HStack(alignment: .top, spacing: 8) {
                    RoundedRectangle(cornerRadius: 1).fill(color).frame(width: 3)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: "“\(c.request)”").font(.subheadline).lineLimit(2)
                        HStack(spacing: 6) {
                            Text("Version \(c.version)")
                            Text(c.created, format: .relative(presentation: .named))
                            if c.count > 1 { Text("\(c.count) tries") }
                        }
                        .font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
            if changes.count > shown.count {
                let more = changes.count - shown.count
                Group { if more == 1 { Text("And 1 more change") } else { Text("And \(more) more changes") } }
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }
}
