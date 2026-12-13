import SwiftUI

// Asking people to update when the server announces a newer version of the iOS
// app (`releases.ios` in /v1/health, `tinker-cli release set --platform ios`), as
// the desktop does for its own (ui/js/update.js). "Later" waits a week, "Skip
// this version" waits for the next one; an update the server requires (older than
// its minimum) is asked about on every start.

/// The newest release, as the server announces it (`Release` in store/src/api.rs).
struct Release: Decodable, Equatable {
    /// The newest version, e.g. `0.3.0`.
    let latest: String
    /// Copies older than this must update (empty: none must).
    var minimum = ""
    /// The https page to download it from.
    var url = ""
    /// A line on what is new, shown as it is.
    var notes = ""

    enum CodingKeys: String, CodingKey { case latest, minimum, url, notes }

    init(latest: String, minimum: String = "", url: String = "", notes: String = "") {
        self.latest = latest
        self.minimum = minimum
        self.url = url
        self.notes = notes
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        latest = try c.decode(String.self, forKey: .latest)
        minimum = try c.decodeIfPresent(String.self, forKey: .minimum) ?? ""
        url = try c.decodeIfPresent(String.self, forKey: .url) ?? ""
        notes = try c.decodeIfPresent(String.self, forKey: .notes) ?? ""
    }

    /// The nudge for a copy at version `current`, or nil when it is up to date (or
    /// either version cannot be read: better no nudge than a wrong one). `Release::nudge`.
    func nudge(_ current: String) -> UpdateNudge? {
        guard let now = Self.parse(current), let newest = Self.parse(latest), now.lexicographicallyPrecedes(newest) else {
            return nil
        }
        let required = Self.parse(minimum).map { now.lexicographicallyPrecedes($0) } ?? false
        return UpdateNudge(current: current.trimmed,
                           latest: String(latest.trimmed.drop(while: { $0 == "v" || $0 == "V" })),
                           url: url.trimmed, notes: notes.trimmed, required: required)
    }

    /// `1.2.3`, `v1.2`, `1.2.3-beta` → `[1, 2, 3]`, missing parts being 0. A
    /// pre-release or build suffix is ignored.
    static func parse(_ v: String) -> [UInt64]? {
        let core = v.trimmed.drop(while: { $0 == "v" || $0 == "V" }).prefix(while: { $0 != "-" && $0 != "+" })
        guard !core.isEmpty else { return nil }
        let parts = core.split(separator: ".", omittingEmptySubsequences: false)
        guard parts.count <= 3 else { return nil }
        var out: [UInt64] = [0, 0, 0]
        for (i, part) in parts.enumerated() {
            guard let n = UInt64(part) else { return nil }
            out[i] = n
        }
        return out
    }
}

/// What to tell a copy of the app that is older than the newest release.
struct UpdateNudge: Equatable {
    let current: String
    let latest: String
    let url: String
    let notes: String
    /// Older than the minimum: the update is not optional.
    let required: Bool

    /// This app's own version (`CFBundleShortVersionString`).
    static var appVersion: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
    }

    private static let key = "update.later" // { version, until }: until 0 = skipped for good
    private static let laterDays = 7.0

    /// The person put this version off ("Later" a week ago at most, or "Skip this version").
    var snoozed: Bool {
        guard let v = UserDefaults.standard.dictionary(forKey: Self.key),
              v["version"] as? String == latest, let until = v["until"] as? Double else { return false }
        return until == 0 || Date().timeIntervalSince1970 < until
    }

    /// Put this version off for `days`, or for good when nil.
    func snooze(days: Double?) {
        let until = days.map { Date().timeIntervalSince1970 + $0 * 86400 } ?? 0
        UserDefaults.standard.set(["version": latest, "until": until], forKey: Self.key)
    }

    func later() { if !required { snooze(days: Self.laterDays) } }
}

private extension StringProtocol {
    var trimmed: String { trimmingCharacters(in: .whitespacesAndNewlines) }
}

/// The update prompt, over whatever is on screen once the library is shown.
struct UpdatePrompt: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(\.openURL) private var openURL

    func body(content: Content) -> some View {
        let n = model.update
        content
            .alert(n?.required == true ? Text("Please update the app") : Text("A new version is available"),
                   isPresented: Binding(get: { model.update != nil }, set: { if !$0 { model.update = nil } }),
                   presenting: n) { n in
                Button("Download") {
                    if let url = URL(string: n.url), let scheme = url.scheme?.lowercased(), scheme == "https" || scheme == "http" {
                        openURL(url)
                    }
                }
                if n.required {
                    Button("Not now", role: .cancel) {}
                } else {
                    Button("Skip this version") { n.snooze(days: nil) }
                    Button("Later", role: .cancel) { n.later() }
                }
            } message: { n in
                let body = n.required
                    ? Text("Version \(n.current) is no longer supported. Download version \(n.latest) to keep using the app.")
                    : Text("You have version \(n.current). Version \(n.latest) is ready to download.")
                n.notes.isEmpty ? body : body + Text(verbatim: "\n\n" + n.notes)
            }
    }
}
