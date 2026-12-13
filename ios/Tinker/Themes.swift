import SwiftUI
import Observation
import WebKit

/// The desktop's themes (ui/themes, exported to Runtime/themes.json by
/// scripts/export-themes.py): the `--tk-*` tokens running apps get, in light and
/// in dark, as the desktop's theme-sync.js sends them.
struct Theme: Decodable, Identifiable, Hashable {
    let id: String
    let name: String
    let about: String
    let light: [String: String]
    let dark: [String: String]
    /// A custom theme's picture for the corner of the stage (`data:` URI), and how strong.
    var logo: String?
    var logoOpacity: Double?
    /// A built-in theme's own scaling of its picture (the Tinker orb is small and tucked into the corner).
    var logoScale: Double?
    /// A custom theme of yours that other people on the server can use (`set_custom_theme_public`).
    var isPublic: Bool?
    /// Made by someone else and shared (`GET /v1/public/themes`): their name.
    var owner: String?
    /// The two colours of the fire shown while work goes on (Fire.swift), light and dark; a built-in theme's.
    var fire: [String: [String]]?
    /// Designed by the model (`create_theme`); kept on this device and can be deleted.
    var custom: Bool { id.hasPrefix("custom-") }
    /// Another person's public theme.
    var shared: Bool { owner != nil }

    func tokens(dark isDark: Bool) -> [String: String] { isDark ? dark : light }

    func color(_ token: String, dark isDark: Bool) -> Color? {
        tokens(dark: isDark)[token].flatMap(Color.init(css:))
    }
}

@MainActor
@Observable
final class ThemeStore {
    /// The built-in themes, your own, then the ones other people made public.
    var themes: [Theme] { builtIn + customs + sharedThemes }
    private let builtIn: [Theme]
    /// Themes the model designed (`create_theme`), newest last.
    private(set) var customs: [Theme] = []
    /// Themes other people on the server made public, as the server last sent them (kept on
    /// this device, so one in use still works offline).
    private(set) var sharedThemes: [Theme] = []
    /// The last list of public themes could not be fetched.
    private(set) var sharedFailed = false
    /// The list of public themes has been asked for.
    private(set) var sharedLoaded = false
    /// Each custom theme's spec as `check_theme` returned it.
    private var specs: [String: String] = UserDefaults.standard.dictionary(forKey: "customThemes") as? [String: String] ?? [:]
    private let defaultID: String

    /// The chosen theme (kept on this device, like the desktop's).
    var selectedID: String { didSet { UserDefaults.standard.set(selectedID, forKey: "theme") } }

    init() {
        struct File: Decodable { let `default`: String; let themes: [Theme] }
        let file = Bundle.main.url(forResource: "themes", withExtension: "json")
            .flatMap { try? Data(contentsOf: $0) }
            .flatMap { try? JSONDecoder().decode(File.self, from: $0) }
        builtIn = file?.themes ?? []
        defaultID = file?.default ?? "minimal"
        selectedID = UserDefaults.standard.string(forKey: "theme") ?? defaultID
        customs = specs.keys.sorted().compactMap { Self.theme(id: $0, spec: specs[$0] ?? "") }
        sharedThemes = (UserDefaults.standard.array(forKey: "publicThemes") as? [String] ?? []).compactMap { Self.shared($0) }
    }

    /// Keep a theme the model designed and switch to it. Returns its id.
    @discardableResult
    func addCustom(spec: String) -> String? {
        guard let obj = try? JSONSerialization.jsonObject(with: Data(spec.utf8)) as? [String: Any],
              let name = obj["name"] as? String else { return nil }
        // ASCII only, as the desktop makes ids (`theme_id`), so both name a theme alike.
        let slug = name.lowercased().map { $0.isASCII && ($0.isLetter || $0.isNumber) ? String($0) : "-" }.joined()
            .split(separator: "-").joined(separator: "-")
        let id = "custom-" + (slug.isEmpty ? "theme" : slug)
        // A public theme made again stays public.
        let wasPublic = specs[id].flatMap(Self.parseOne)?["public"] as? Bool == true
        let spec = wasPublic ? Self.entryText(id, spec, public: true) : spec
        specs[id] = spec
        keepSpecs()
        selectedID = id
        Task { await editAccount { list in list.removeAll { $0["id"] as? String == id }; list.append(Self.entry(id, spec)) } }
        return id
    }

    /// Make one of your themes public, or private again (a server only). Answers whether it worked.
    @discardableResult
    func setPublic(_ id: String, _ isPublic: Bool) async -> Bool {
        guard client != nil, !onDevice, let spec = specs[id] else { return false }
        specs[id] = Self.entryText(id, spec, public: isPublic)
        keepSpecs()
        await editAccount { list in
            guard let i = list.firstIndex(where: { $0["id"] as? String == id }) else { return }
            if isPublic { list[i]["public"] = true } else { list[i]["public"] = nil }
        }
        return true
    }

    /// The library is on this device: nobody else is there to share themes with.
    private var onDevice: Bool { client?.local != nil }

    /// Fetch the themes other people made public. One in use that is gone, or made private, gives way to the default.
    func loadPublic() async {
        guard let client, client.local == nil else { return }
        do {
            // Without their logos, which are large and which this app does not draw.
            let data = try await client.request("v1/public/themes?brief=true", auth: true)
            let list = (try JSONSerialization.jsonObject(with: data) as? [[String: Any]]) ?? []
            let texts = list.compactMap { try? JSONSerialization.data(withJSONObject: $0) }.map { String(decoding: $0, as: UTF8.self) }
            UserDefaults.standard.set(texts, forKey: "publicThemes")
            sharedThemes = texts.compactMap { Self.shared($0) }
            sharedFailed = false
            if selectedID.hasPrefix("public-"), !sharedThemes.contains(where: { $0.id == selectedID }) { selectedID = defaultID }
        } catch {
            sharedFailed = true
        }
        sharedLoaded = true
    }

    /// Delete a custom theme; the default comes back if it was in use.
    func removeCustom(_ id: String) {
        specs[id] = nil
        keepSpecs()
        Task { await editAccount { list in list.removeAll { $0["id"] as? String == id } } }
    }

    // MARK: Kept with the account

    /// The meta entry the account keeps custom themes in, shared with the desktop
    /// (src-tauri/src/commands/themes.rs): a JSON array of specs, each with its `id`.
    private static let accountKey = "custom_themes"
    /// The library the themes are kept in, once the person has signed in (or chose this device).
    @ObservationIgnored private var client: APIClient?

    /// Take the account's themes in place of this device's copy. The first time,
    /// when the account has none yet, the ones on this device are saved there.
    func sync(with client: APIClient) async {
        self.client = client
        // `nil` is "never saved"; a failure (offline) keeps this device's copy.
        let raw: String?
        do { raw = try await client.rpc("meta_get", [Self.accountKey], as: String.self) } catch { return }
        guard let raw else {
            if !specs.isEmpty { try? await store(specs.keys.sorted().map { Self.entry($0, specs[$0] ?? "") }) }
            return
        }
        var next: [String: String] = [:]
        for obj in Self.parse(raw) {
            guard let id = obj["id"] as? String, id.hasPrefix("custom-"),
                  let data = try? JSONSerialization.data(withJSONObject: obj) else { continue }
            next[id] = String(decoding: data, as: UTF8.self)
        }
        specs = next
        keepSpecs()
    }

    /// Change the account's list (read just before, so other devices' changes stay).
    /// Offline, the change stays on this device until the next sync replaces it.
    private func editAccount(_ change: (inout [[String: Any]]) -> Void) async {
        guard let client else { return }
        let raw: String?
        do { raw = try await client.rpc("meta_get", [Self.accountKey], as: String.self) } catch { return }
        var list = raw.map(Self.parse) ?? []
        change(&list)
        try? await store(list)
    }

    private func store(_ list: [[String: Any]]) async throws {
        guard let client else { return }
        let data = try JSONSerialization.data(withJSONObject: list)
        try await client.call("meta_set", [Self.accountKey, String(decoding: data, as: UTF8.self)])
    }

    private static func parse(_ raw: String) -> [[String: Any]] {
        (try? JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [[String: Any]]) ?? []
    }

    private static func parseOne(_ spec: String) -> [String: Any]? {
        try? JSONSerialization.jsonObject(with: Data(spec.utf8)) as? [String: Any]
    }

    /// The spec with its id, and `"public": true` or without it.
    private static func entryText(_ id: String, _ spec: String, public isPublic: Bool) -> String {
        var obj = entry(id, spec)
        obj["public"] = isPublic ? true : nil
        return String(decoding: (try? JSONSerialization.data(withJSONObject: obj)) ?? Data(spec.utf8), as: UTF8.self)
    }

    /// Another person's theme as the server sends it: the spec with its `id` and `owner_name`.
    private static func shared(_ text: String) -> Theme? {
        guard let obj = parseOne(text), let id = obj["id"] as? String, id.hasPrefix("public-"),
              var theme = theme(id: id, spec: text) else { return nil }
        theme.owner = obj["owner_name"] as? String ?? ""
        return theme
    }

    private static func entry(_ id: String, _ spec: String) -> [String: Any] {
        var obj = (try? JSONSerialization.jsonObject(with: Data(spec.utf8)) as? [String: Any]) ?? [:]
        obj["id"] = id
        return obj
    }

    /// Save the specs on this device and rebuild the list; the default comes back
    /// if the chosen theme is gone.
    private func keepSpecs() {
        UserDefaults.standard.set(specs, forKey: "customThemes")
        customs = specs.keys.sorted().compactMap { Self.theme(id: $0, spec: specs[$0] ?? "") }
        if selectedID.hasPrefix("custom-") && specs[selectedID] == nil { selectedID = defaultID }
    }

    private static func theme(id: String, spec: String) -> Theme? {
        guard let obj = try? JSONSerialization.jsonObject(with: Data(spec.utf8)) as? [String: Any],
              let name = obj["name"] as? String else { return nil }
        return Theme(id: id, name: name, about: obj["about"] as? String ?? "",
                     light: customThemeTokens(spec: spec, dark: false), dark: customThemeTokens(spec: spec, dark: true),
                     logo: obj["logo"] as? String, logoOpacity: obj["logo_opacity"] as? Double,
                     isPublic: obj["public"] as? Bool == true ? true : nil)
    }

    var current: Theme? { themes.first { $0.id == selectedID } ?? themes.first { $0.id == defaultID } }

    /// The theme described for the model's system prompt (`themeBrief` in
    /// ui/js/theme-sync.js), so the apps it makes match it.
    func brief(dark isDark: Bool) -> String {
        guard let t = current else { return "" }
        let keys = ["--tk-bg", "--tk-surface", "--tk-surface-2", "--tk-fg", "--tk-muted", "--tk-border",
                    "--tk-accent", "--tk-accent-fg", "--tk-danger"]
        let list = { (v: [String: String]) in keys.map { "\($0): \(v[$0] ?? "");" }.joined(separator: " ") }
        let v = t.light
        let shadow = (v["--tk-shadow"] ?? "none") == "none" ? "none (flat)" : v["--tk-shadow"]!
        return [
            "Theme: \(t.name)\(t.about.isEmpty ? "" : " (\(t.about))"). The user's appearance is currently \(isDark ? "dark" : "light").",
            "Light: \(list(t.light))",
            "Dark: \(list(t.dark))",
            "Text font (--tk-font): \(v["--tk-font"] ?? "")",
            "Display font for titles and headings (--tk-font-display): \(v["--tk-font-display"] ?? "")",
            "Mono font (--tk-mono): \(v["--tk-mono"] ?? "")",
            "Shape: corner radius \(v["--tk-radius"] ?? "12px") on inputs, cards and buttons (--tk-radius), border width \(v["--tk-border-width"] ?? "1px") in --tk-border, shadow \(shadow).",
        ].joined(separator: "\n")
    }
}

extension Color {
    /// `#rgb`, `#rrggbb` or `#rrggbbaa`; nil for anything else (`color-mix(…)`, names).
    init?(css: String) {
        var hex = css.trimmingCharacters(in: .whitespaces)
        guard hex.hasPrefix("#") else { return nil }
        hex.removeFirst()
        if hex.count == 3 { hex = hex.map { "\($0)\($0)" }.joined() }
        guard hex.count == 6 || hex.count == 8, let n = UInt64(hex, radix: 16) else { return nil }
        let a = hex.count == 8 ? Double(n & 0xff) / 255 : 1
        let rgb = hex.count == 8 ? n >> 8 : n
        self.init(.sRGB, red: Double((rgb >> 16) & 0xff) / 255, green: Double((rgb >> 8) & 0xff) / 255,
                  blue: Double(rgb & 0xff) / 255, opacity: a)
    }
}

/// Choosing the theme: each one as a small swatch of its colours, light and dark.
struct ThemePicker: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        List {
 Group {
            if model.themes.current?.logo != nil {
                Section {
                    CornerArtSettings()
                } header: {
                    Text("Corner picture")
                }
            }
            Section {
                ForEach(model.themes.themes.filter { !$0.shared }) { theme in row(theme) }
            } footer: {
                Text(model.onDevice
                     ? "Ask the assistant for a theme (“a theme like Coca-Cola”) to design one of your own. Swipe a theme you made to delete it."
                     : "Ask the assistant for a theme (“a theme like Coca-Cola”) to design one of your own. Swipe a theme you made to delete it or to make it public, so other people on this server can use it.")
            }
            // What other people on the server made public (a server only).
            if !model.onDevice {
                Section {
                    ForEach(model.themes.sharedThemes) { theme in row(theme) }
                } header: {
                    Text("Shared by other people")
                } footer: {
                    if model.themes.sharedThemes.isEmpty {
                        Text(model.themes.sharedFailed ? "The themes other people shared could not be loaded."
                             : model.themes.sharedLoaded ? "Nobody has made a theme public yet." : "Loading the themes other people shared…")
                    } else if model.themes.sharedFailed {
                        Text("The themes other people shared could not be loaded.")
                    }
                }
            }
        }
 .themedRows()
}
.themedScreen()
        .navigationTitle("Theme")
        .task { await model.themes.loadPublic() }
    }

    private func row(_ theme: Theme) -> some View {
            Button { model.themes.selectedID = theme.id } label: {
                HStack(spacing: 14) {
                    Swatch(theme: theme, dark: false)
                    Swatch(theme: theme, dark: true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(theme.name).font(.headline).foregroundStyle(.primary)
                        let detail = [theme.about, theme.isPublic == true ? String(localized: "Public") : nil]
                            .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
                        if !detail.isEmpty {
                            Text(detail).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                        }
                        if let owner = theme.owner, !owner.isEmpty {
                            Text("By \(owner)").font(.caption).foregroundStyle(.secondary).lineLimit(2)
                        }
                    }
                    Spacer(minLength: 0)
                    if theme.id == model.themes.current?.id {
                        Image(systemName: "checkmark").font(.headline).foregroundStyle(.tint)
                    }
                }
            }
            .accessibilityLabel(theme.name)
            .accessibilityAddTraits(theme.id == model.themes.current?.id ? .isSelected : [])
            .swipeActions {
                if theme.custom {
                    Button(role: .destructive) { model.themes.removeCustom(theme.id) } label: { Label("Delete", systemImage: "trash") }
                    if !model.onDevice { publishButton(theme) }
                }
            }
            .contextMenu {
                if theme.custom, !model.onDevice { publishButton(theme) }
            }
    }

    /// Make one of your themes public, or private again.
    private func publishButton(_ theme: Theme) -> some View {
        let isPublic = theme.isPublic == true
        return Button {
            Task {
                if await model.themes.setPublic(theme.id, !isPublic) {
                    model.show(isPublic ? String(localized: "\(theme.name) is private again.") : String(localized: "\(theme.name) is public. Other people on this server can use it."))
                }
            }
        } label: {
            Label(isPublic ? "Make private" : "Make public", systemImage: isPublic ? "lock" : "globe")
        }
        .tint(.blue)
    }

    private struct Swatch: View {
        let theme: Theme
        let dark: Bool

        var body: some View {
            let bg = theme.color("--tk-bg", dark: dark) ?? .gray
            RoundedRectangle(cornerRadius: 8)
                .fill(bg)
                .frame(width: 44, height: 44)
                .overlay(alignment: .bottomTrailing) {
                    Circle().fill(theme.color("--tk-accent", dark: dark) ?? .accentColor).frame(width: 16, height: 16).padding(5)
                }
                .overlay(alignment: .topLeading) {
                    Capsule().fill(theme.color("--tk-fg", dark: dark) ?? .primary).frame(width: 20, height: 4).padding(7)
                }
                .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(.quaternary))
        }
    }
}

// MARK: corner art

/// Where and how a theme's picture shows (the desktop's /art), kept per theme on this device.
struct CornerArtStyle: Codable, Equatable {
    var hidden = false
    var corner = Corner.bottomRight
    var scale = 1.0
    var opacity: Double?
    /// How far from the corner's two edges, in points (nil: the theme's own).
    var insetX: Double?
    var insetY: Double?
    /// Extra CSS declarations for the picture (the desktop's "Extra CSS for body::after"),
    /// such as `filter: grayscale(1);`.
    var css: String?

    /// The desktop's `safeArtCss`: declarations only, nothing that could leave the rule.
    static func validCSS(_ css: String) -> Bool { css.range(of: #"^[^{}<>@\\]*$"#, options: .regularExpression) != nil }

    enum Corner: String, Codable, CaseIterable {
        case bottomRight, bottomLeft, topRight, topLeft

        var alignment: Alignment {
            switch self {
            case .bottomRight: .bottomTrailing
            case .bottomLeft: .bottomLeading
            case .topRight: .topTrailing
            case .topLeft: .topLeading
            }
        }

        var label: String {
            switch self {
            case .bottomRight: "Bottom right"
            case .bottomLeft: "Bottom left"
            case .topRight: "Top right"
            case .topLeft: "Top left"
            }
        }
    }

    static func load(_ themeID: String) -> CornerArtStyle {
        let all = UserDefaults.standard.dictionary(forKey: "art") as? [String: Data] ?? [:]
        return all[themeID].flatMap { try? JSONDecoder().decode(CornerArtStyle.self, from: $0) } ?? CornerArtStyle()
    }

    func save(_ themeID: String) {
        var all = UserDefaults.standard.dictionary(forKey: "art") as? [String: Data] ?? [:]
        all[themeID] = self == CornerArtStyle() ? nil : try? JSONEncoder().encode(self)
        UserDefaults.standard.set(all, forKey: "art")
    }
}

/// The theme's picture in a corner of the stage, behind the app (apps without a
/// background of their own let it show, as on the desktop).
struct CornerArt: View {
    @Environment(AppModel.self) private var model
    /// Bumped by the settings, so the picture follows them at once.
    @AppStorage("artVersion") private var version = 0

    var body: some View {
        if let theme = model.themes.current, let logo = theme.logo {
            let style = CornerArtStyle.load(theme.id)
            if !style.hidden {
                GeometryReader { g in
                    let tuck = theme.logoScale ?? 1
                    let w = min(300, g.size.width * 0.46) * style.scale * tuck
                    let h = min(180, g.size.height * 0.3) * style.scale * tuck
                    let inset = tuck < 1 ? 0.0 : 24.0
                    LogoImage(dataURI: logo, css: style.css.flatMap { CornerArtStyle.validCSS($0) ? $0 : nil })
                        .frame(width: w, height: h)
                        .padding(.horizontal, style.insetX ?? inset)
                        .padding(.vertical, style.insetY ?? inset)
                        .opacity(style.opacity ?? theme.logoOpacity ?? 0.9)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: style.corner.alignment)
                }
                .allowsHitTesting(false)
                .accessibilityHidden(true)
                .id(version)
            }
        }
    }
}

/// A `data:` image: raster ones directly, SVG through a small web view.
private struct LogoImage: View {
    let dataURI: String
    /// Extra CSS for the picture: it is then drawn in the web view, where CSS applies.
    var css: String?

    var body: some View {
        if dataURI.hasPrefix("data:image/svg+xml") || css?.isEmpty == false, let html = Self.page(dataURI, css: css) {
            SVGView(html: html)
        } else if let comma = dataURI.firstIndex(of: ","), let data = Data(base64Encoded: String(dataURI[dataURI.index(after: comma)...])),
                  let image = UIImage(data: data) {
            Image(uiImage: image).resizable().scaledToFit()
        }
    }

    static func page(_ uri: String, css: String? = nil) -> String? {
        guard uri.range(of: "^data:image/(svg\\+xml|png|jpeg|gif|webp);base64,[A-Za-z0-9+/=]+$", options: .regularExpression) != nil else { return nil }
        let extra = css.flatMap { CornerArtStyle.validCSS($0) ? $0.trimmingCharacters(in: .whitespacesAndNewlines) : nil } ?? ""
        return "<!doctype html><meta name=viewport content='width=device-width'><style>html,body{margin:0;height:100%;background:transparent}img{width:100%;height:100%;object-fit:contain;\(extra)}</style><img src=\"\(uri)\">"
    }

    private struct SVGView: UIViewRepresentable {
        let html: String

        func makeUIView(context: Context) -> WKWebView {
            let web = WKWebView()
            web.isOpaque = false
            web.backgroundColor = .clear
            web.scrollView.isScrollEnabled = false
            web.isUserInteractionEnabled = false
            web.loadHTMLString(html, baseURL: nil)
            return web
        }

        func updateUIView(_ web: WKWebView, context: Context) {
            // A changed CSS gives another page.
            if context.coordinator.html != html { web.loadHTMLString(html, baseURL: nil) }
            context.coordinator.html = html
        }

        func makeCoordinator() -> Coordinator { Coordinator(html: html) }

        final class Coordinator {
            var html: String
            init(html: String) { self.html = html }
        }
    }
}

/// /art for the current theme: show or hide its picture, the corner, the size and how strong.
struct CornerArtSettings: View {
    @Environment(AppModel.self) private var model
    @AppStorage("artVersion") private var version = 0
    @State private var style = CornerArtStyle()
    @State private var css = ""

    var body: some View {
        Group {
            Toggle("Show", isOn: Binding(get: { !style.hidden }, set: { style.hidden = !$0 }))
            Picker("Corner", selection: $style.corner) {
                ForEach(CornerArtStyle.Corner.allCases, id: \.self) { Text($0.label).tag($0) }
            }
            LabeledContent("Size") {
                Slider(value: $style.scale, in: 0.3...2)
            }
            LabeledContent("Strength") {
                Slider(value: Binding(get: { style.opacity ?? model.themes.current?.logoOpacity ?? 0.9 },
                                      set: { style.opacity = $0 }), in: 0.1...1)
            }
            LabeledContent("Horizontal distance") {
                Slider(value: Binding(get: { style.insetX ?? 24 }, set: { style.insetX = $0 }), in: 0...160)
            }
            LabeledContent("Vertical distance") {
                Slider(value: Binding(get: { style.insetY ?? 24 }, set: { style.insetY = $0 }), in: 0...160)
            }
            VStack(alignment: .leading, spacing: 4) {
                Text("Extra CSS for the picture (declarations only)").font(.footnote).foregroundStyle(.secondary)
                TextField("filter: grayscale(1);", text: $css, axis: .vertical)
                    .font(.system(.body, design: .monospaced))
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .accessibilityIdentifier("art-css")
                if !CornerArtStyle.validCSS(css) {
                    Text("Only declarations such as filter: grayscale(1); — no braces, @ rules, < > or \\.")
                        .font(.footnote).foregroundStyle(.red)
                }
            }
            Button("Theme default") { style = CornerArtStyle(); css = "" }
        }
        .onAppear {
            if let id = model.themes.current?.id { style = CornerArtStyle.load(id) }
            css = style.css ?? ""
        }
        .onChange(of: css) { _, typed in
            // Kept only once it is valid, as the desktop's Save refuses it.
            let t = typed.trimmingCharacters(in: .whitespacesAndNewlines)
            if CornerArtStyle.validCSS(t) { style.css = t.isEmpty ? nil : t }
        }
        .onChange(of: style) { _, s in
            if let id = model.themes.current?.id { s.save(id); version += 1 }
        }
    }
}

// MARK: the whole app in the theme's colours

/// The theme's colours for the app itself (the desktop's window takes them the
/// same way): the background, cards and bars, text, borders and the accent.
struct Palette: Equatable {
    var bg: Color
    var surface: Color
    var surface2: Color
    var fg: Color
    var muted: Color
    var border: Color
    var accent: Color
    var accentFg: Color
    /// The fire's two colours (Fire.swift).
    var fire: FireColors

    init?(_ theme: Theme?, dark: Bool) {
        guard let theme else { return nil }
        let c = { (token: String) in theme.color(token, dark: dark) }
        guard let bg = c("--tk-bg"), let surface = c("--tk-surface"), let fg = c("--tk-fg") else { return nil }
        self.bg = bg
        self.surface = surface
        surface2 = c("--tk-surface-2") ?? surface
        self.fg = fg
        muted = c("--tk-muted") ?? fg.opacity(0.6)
        border = c("--tk-border") ?? fg.opacity(0.15)
        accent = c("--tk-accent") ?? .accentColor
        accentFg = c("--tk-accent-fg") ?? .white
        fire = theme.fireColors(dark: dark) ?? .standard(dark: dark)
    }
}

private struct PaletteKey: EnvironmentKey { static let defaultValue: Palette? = nil }

extension EnvironmentValues {
    /// The current theme's colours (nil before the themes load).
    var palette: Palette? {
        get { self[PaletteKey.self] }
        set { self[PaletteKey.self] = newValue }
    }
}

/// At the root of a window (sheets inherit it): the theme's colours for
/// everything inside (accent, background, and `palette` for screens and surfaces).
struct ThemedApp: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        let p = Palette(model.themes.current, dark: scheme == .dark)
        content
            .environment(\.palette, p)
            // Buttons, links and controls in the accent. Text keeps the system's colours,
            // which follow light and dark: setting the theme's here would also take the
            // accent away from buttons.
            .tint(p?.accent)
            .background { (p?.bg ?? Color(.systemBackground)).ignoresSafeArea() }
    }
}

/// A screen (a list, a form, the stage): its background, its bar and, in a sheet,
/// the sheet itself in the theme's colours.
struct ThemedScreen: ViewModifier {
    @Environment(\.palette) private var palette

    func body(content: Content) -> some View {
        if let p = palette {
            content
                .scrollContentBackground(.hidden)
                .background(p.bg.ignoresSafeArea())
                .toolbarBackground(p.surface, for: .navigationBar, .tabBar)
                .toolbarBackground(.visible, for: .navigationBar, .tabBar)
                .presentationBackground(p.bg)
        } else {
            content
        }
    }
}

/// The rows of a list or form on the theme's card colour.
struct ThemedRows: ViewModifier {
    @Environment(\.palette) private var palette

    func body(content: Content) -> some View {
        if let p = palette { content.listRowBackground(p.surface) } else { content }
    }
}

extension View {
    func themedScreen() -> some View { modifier(ThemedScreen()) }
    func themedRows() -> some View { modifier(ThemedRows()) }
    func themedApp() -> some View { modifier(ThemedApp()) }
}

/// A card or a floating control: the theme's surface (or the system material
/// without a theme), with its border.
struct ThemedSurface<S: InsettableShape>: ViewModifier {
    @Environment(\.palette) private var palette
    let shape: S

    func body(content: Content) -> some View {
        if let p = palette {
            content
                .background(p.surface, in: shape)
                .overlay(shape.strokeBorder(p.border))
        } else {
            content.background(.regularMaterial, in: shape)
        }
    }
}

extension View {
    func themedSurface<S: InsettableShape>(_ shape: S) -> some View { modifier(ThemedSurface(shape: shape)) }
}
