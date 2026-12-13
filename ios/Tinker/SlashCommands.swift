import SwiftUI

// The desktop's slash commands (ui/js/commands/registry.js) in the message box.
// Typing "/" (or "\", easier on some keyboards) lists them; Return or a tap runs
// one. Each command answers to its English name, its name in the interface
// language and a synonym of the person's own (/synonyms). The names and most
// descriptions come from the desktop (Runtime/commands.json, exported by
// scripts/export-commands.py); `aboutHere` says what a few do differently on
// iPhone and iPad. `/r`, `/w`, `/ws`, `/scholar` and `/open-ui` also work inside a request
// (`RequestFlags`).

/// What a command acts on.
@MainActor
struct CommandContext {
    let model: AppModel
    let workbench: Workbench
    let session: StageSession

    var config: ModelConfig { model.config }
    /// The saved app on screen.
    var savedApp: AppSummary? { session.shown?.appID.flatMap { workbench.summary($0) } }
    var isPad: Bool { workbench.wide }
    func say(_ text: String) { model.show(text) }
}

struct SlashCommand: Identifiable {
    /// The desktop's sections (registry.js `commandSections`), in its order.
    enum Section: CaseIterable {
        case setup, working, library, groups, files, diagnostics, general, advanced

        var title: LocalizedStringKey {
            switch self {
            case .setup: "Setup"
            case .working: "Working"
            case .library: "Library"
            case .groups: "Groups"
            case .files: "Files & export"
            case .diagnostics: "Diagnostics"
            case .general: "General"
            case .advanced: "Advanced"
            }
        }

        /// Its commands, in the desktop's order (the ones iOS does not have are left out).
        var names: [String] {
            switch self {
            case .setup: ["/model-login", "/model-logout", "/classification-login", "/classification-logout", "/tinker-login", "/tinker-logout", "/my-account", "/theme", "/status",
                          "/settings", "/security", "/allowed-domains", "/connectors", "/privacy-log", "/folders", "/soundfonts", "/speech", "/go-offline"]
            case .working: ["/ask-question", "/new", "/close", "/prompts-show", "/present", "/rebuild", "/close-window", "/layout"]
            case .library: ["/my-apps", "/discover", "/app-make-public", "/app-publish-to-web", "/app-make-interactive", "/app-unpublish", "/published", "/send-app", "/app-people", "/send-email", "/inbox", "/design-systems", "/app-save", "/app-versions", "/rename", "/app-duplicate", "/app-lock", "/app-edit", "/app-undo", "/app-redo", "/citations", "/app-delete", "/purge-deleted-apps"]
            case .groups: ["/groups", "/new-group", "/join-group", "/share-to-group", "/group-invitations", "/blocked"]
            case .files: ["/files", "/databases", "/save-app", "/open-app", "/export-answer", "/export-to-powerpoint", "/export-to-pdf",
                          "/app-export-to-html", "/import-app", "/export-all", "/import-all", "/import-local-db"]
            case .diagnostics: ["/debug"]
            case .general: ["/go-online", "/help", "/model-tools", "/synonyms", "/welcome", "/check-update", "/quit"]
            case .advanced: ["/w", "/model", "/effort", "/art", "/stats", "/prompt-select-system", "/prompt-test", "/scholar", "/open-ui", "/like-app", "/r",
                             "/mode", "/ws", "/cw", "/clear", "/clear-all", "/auto-fix", "/coach"]
            }
        }
    }

    /// The English name, `/settings`.
    let name: String
    /// What may follow the name (`on|off`). A command with one waits for it when
    /// picked from the list; the others run at once.
    var argument: String?
    /// Another name of a command listed under its own (`/r`, `/cw`): found when typed, not listed.
    var alias = false
    var available: @MainActor (CommandContext) -> Bool = { _ in true }
    let run: @MainActor (CommandContext, String) async -> Void

    var id: String { name }
}

enum SlashCommands {
    // MARK: names and descriptions

    private struct Texts: Decodable {
        let names: [String: String]
        let about: [String: String]
    }

    /// This language's names and descriptions from the desktop, English where it has none.
    private static let texts: Texts? = {
        guard let url = Bundle.main.url(forResource: "commands", withExtension: "json"),
              let data = try? Data(contentsOf: url),
              let all = try? JSONDecoder().decode([String: Texts].self, from: data) else { return nil }
        let lang = Bundle.main.preferredLocalizations.first ?? "en"
        return all[lang] ?? all[String(lang.prefix(2))] ?? all["en"]
    }()

    /// Typed with a backslash in Portuguese, as on the desktop (its keyboards reach "\" more easily).
    static var slash: String { (Bundle.main.preferredLocalizations.first ?? "").hasPrefix("pt") ? "\\" : "/" }

    /// The name in the interface language, if it has its own.
    static func localName(_ c: SlashCommand) -> String? { texts?.names[c.name] }

    /// The name the list shows: the person's synonym, else the name in the interface language.
    static func shownName(_ c: SlashCommand) -> String {
        let name = aliases[c.name] ?? localName(c) ?? c.name
        return slash + name.dropFirst()
    }

    static func about(_ c: SlashCommand) -> String {
        aboutHere[c.name].map { String(localized: $0) } ?? texts?.about[c.name] ?? ""
    }

    /// Where a command does something else on iPhone and iPad than on the desktop.
    private static let aboutHere: [String: String.LocalizationValue] = [
        "/debug": "The debug log: what was asked of the model and what came back",
        "/folders": "Choose the folders in Files that the assistant and apps can read and add files to",
        "/soundfonts": "Choose the SoundFont that music apps play through, or download and add one",
        "/export-all": "Save the whole library (apps, versions, files, statistics) to one file",
        "/import-local-db": "Add everything from a Tinker library file to this library",
        "/go-offline": "Keep the library on this device instead, without a server",
        "/go-online": "Leave the library on this device, to sign in to a server",
        "/tinker-login": "Sign in to a Tinker server",
        "/tinker-logout": "Sign out of the Tinker server",
        "/art": "Move, size, fade or hide the theme's corner picture, or add CSS for it (Settings > Theme > Corner picture)",
        "/mode": "Show or hide the other open apps beside the stage",
        "/present": "Show the app on the whole screen",
        "/save-app": "Share the app on screen as an HTML file",
        "/app-export-to-html": "Share the app on screen as an HTML file, keeping its request inside",
        "/open-app": "Add an HTML app file from Files to the library and open it",
        "/import-app": "Add an HTML app file from Files to the library",
        "/layout": "Open the saved layouts, or save the windows on screen: /layout save [name]",
        "/model-tools": "The tools the model can use; turn some off",
        "/app-save": "Save what is on screen to the library (apps you make are saved already)",
        "/prompts-show": "Your earlier requests, to send again or change first",
        "/like-app": "Add /like-app and the name of a saved app to a request, to build the new app with what that one has",
    ]

    /// The desktop's commands with nothing to do on iPhone and iPad.
    private static let notHere: Set<String> = ["/check-update", "/quit", "/export-as-widget"]

    // MARK: synonyms

    private static let aliasesKey = "commandAliases"

    /// English name → the person's synonym (with its "/").
    static var aliases: [String: String] {
        get { UserDefaults.standard.dictionary(forKey: aliasesKey) as? [String: String] ?? [:] }
        set { UserDefaults.standard.set(newValue, forKey: aliasesKey) }
    }

    /// Give `c` a synonym (empty removes it). Returns why not, if it cannot have it.
    static func setAlias(_ alias: String, for c: SlashCommand) -> String? {
        var name = alias.trimmingCharacters(in: .whitespaces).lowercased()
        if name.hasPrefix("\\") { name = "/" + name.dropFirst() }
        if !name.isEmpty, !name.hasPrefix("/") { name = "/" + name }
        var all = aliases
        if name.isEmpty || name == "/" {
            all[c.name] = nil
            aliases = all
            return nil
        }
        guard name.count > 1, !name.contains(where: \.isWhitespace) else {
            return String(localized: "A synonym is one word, like /prefs.")
        }
        if let other = find(name), other.name != c.name {
            return String(localized: "\(name) is already \(shownName(other)).")
        }
        all[c.name] = name
        aliases = all
        return nil
    }

    // MARK: finding

    /// Lowercase, without accents (so "/definicoes" finds "/definições"; German umlauts spell out).
    static func plain(_ s: String) -> String {
        s.lowercased()
            .replacingOccurrences(of: "ä", with: "ae").replacingOccurrences(of: "ö", with: "oe")
            .replacingOccurrences(of: "ü", with: "ue").replacingOccurrences(of: "ß", with: "ss")
            .folding(options: .diacriticInsensitive, locale: nil)
    }

    private static func names(_ c: SlashCommand) -> [String] {
        [c.name, localName(c), aliases[c.name]].compactMap { $0 }.map(plain)
    }

    /// The command a typed name refers to: its English name, its name in the
    /// interface language, or its synonym.
    static func find(_ typed: String) -> SlashCommand? {
        var name = plain(typed)
        if name.hasPrefix("\\") { name = "/" + name.dropFirst() }
        return all.first { names($0).contains(name) }
    }

    /// The commands the list shows for what is typed so far (`/se`): the ones whose
    /// name (as shown, or in English) starts with it, in the desktop's order.
    @MainActor
    static func matching(_ typed: String, _ ctx: CommandContext) -> [SlashCommand] {
        var q = plain(typed)
        if q.hasPrefix("\\") { q = "/" + q.dropFirst() }
        return all.filter { c in
            !c.alias && usable(c, ctx) && [shownName(c), c.name].contains { name in
                var n = plain(name)
                if n.hasPrefix("\\") { n = "/" + n.dropFirst() }
                return n.hasPrefix(q)
            }
        }
    }

    /// The menu (the ☰ button, or a bare "/"), as the desktop's `menuSections`:
    /// "Most useful" and Working first once a model is set up; before that, only
    /// what works without one.
    @MainActor
    static func menu(_ ctx: CommandContext) -> [(id: Int, title: LocalizedStringKey, commands: [SlashCommand])] {
        let ready = ctx.config.isReady
        func listed(_ names: [String]) -> [SlashCommand] {
            names.compactMap { n in all.first { $0.name == n } }
                .filter { usable($0, ctx) && (ready || withoutModel.contains($0.name)) }
        }
        var sections = SlashCommand.Section.allCases.map { ($0, listed($0.names)) }
        if ready, let i = sections.firstIndex(where: { $0.0 == .working }) {
            sections.insert(sections.remove(at: i), at: 0)
        }
        var out = sections.map { (title: $0.0.title, commands: $0.1) }
        if ready { out.insert((title: "Most useful", commands: listed(mostUseful)), at: 0) }
        return out.filter { !$0.commands.isEmpty }.enumerated().map { (id: $0.offset, title: $0.element.title, commands: $0.element.commands) }
    }

    /// The menu's first section (the desktop's "Most useful").
    private static let mostUseful = ["/my-apps", "/discover", "/new", "/close", "/files", "/go-online", "/help"]

    /// What the menu offers before a model is set up (the desktop's `LOGGED_OUT`).
    private static let withoutModel: Set<String> = ["/model-login", "/classification-login", "/classification-logout", "/allowed-domains", "/tinker-login", "/theme", "/settings", "/go-offline",
        "/my-apps", "/discover", "/published", "/send-app", "/app-people", "/inbox", "/databases", "/open-app", "/import-app", "/import-all", "/import-local-db", "/go-online", "/help",
        "/welcome", "/quit"]

    // MARK: running

    /// Run what was typed if it is a command (not a request with a flag in it).
    /// Returns whether it was one.
    @MainActor
    static func handle(_ typed: String, _ ctx: CommandContext) -> Bool {
        let text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        guard text.hasPrefix("/") || text.hasPrefix("\\"), !RequestFlags(text).isRequest else { return false }
        let parts = text.split(maxSplits: 1, whereSeparator: \.isWhitespace)
        let name = String(parts[0])
        let args = parts.count > 1 ? String(parts[1]).trimmingCharacters(in: .whitespaces) : ""
        guard let c = find(name) else {
            ctx.say(notHere.contains(plain(name).replacingOccurrences(of: "\\", with: "/"))
                    ? String(localized: "\(name) is not available on iPhone and iPad.")
                    : String(localized: "There is no command \(name). Type \(slash)help for the list."))
            return true
        }
        guard usable(c, ctx) else {
            ctx.say(String(localized: "\(shownName(c)) is not available here."))
            return true
        }
        Task { await c.run(ctx, args) }
        return true
    }

    /// `on`, `off`, or nothing to switch (in English or the interface language's words).
    static func onOff(_ args: String, current: Bool) -> Bool? {
        let a = plain(args)
        if a.isEmpty { return !current }
        if ["on", "yes", "1", "true", plain(String(localized: "on"))].contains(a) { return true }
        if ["off", "no", "0", "false", plain(String(localized: "off"))].contains(a) { return false }
        return nil
    }

    // MARK: the list

    /// Every command, in the desktop's registry order (registry.js `COMMANDS`), which the typed list follows.
    static let all: [SlashCommand] = (setup + working + library + files + diagnostics + general).sorted {
        (order.firstIndex(of: $0.name) ?? order.count) < (order.firstIndex(of: $1.name) ?? order.count)
    }

    private static let order = ["/model-login", "/classification-login", "/classification-logout", "/model", "/theme", "/art", "/design-systems", "/debug", "/effort", "/auto-fix", "/coach", "/mode",
        "/go-offline", "/ask-question", "/new", "/close", "/clear", "/clear-all", "/present", "/rebuild", "/r", "/w", "/ws", "/scholar", "/open-ui",
        "/like-app", "/citations", "/prompts-show", "/layout", "/close-window", "/cw", "/stats", "/folders", "/soundfonts", "/speech", "/files", "/databases", "/privacy-log", "/app-make-public", "/app-publish-to-web", "/app-make-interactive", "/app-unpublish", "/published", "/send-app", "/app-people", "/send-email", "/inbox", "/groups", "/new-group", "/join-group", "/share-to-group", "/group-invitations", "/blocked", "/connectors",
        "/security", "/allowed-domains", "/settings", "/prompt-select-system", "/my-apps", "/rename", "/app-duplicate", "/app-lock", "/app-edit", "/app-delete", "/purge-deleted-apps", "/app-versions", "/app-undo", "/app-redo",
        "/save-app", "/open-app", "/app-save", "/discover", "/export-answer", "/export-to-powerpoint", "/export-to-pdf",
        "/app-export-to-html", "/export-app", "/import-app", "/export-all", "/import-all", "/import-local-db", "/status", "/my-account", "/model-logout",
        "/tinker-login", "/tinker-logout", "/go-online", "/help", "/model-tools", "/prompt-test", "/synonyms", "/welcome", "/check-update", "/quit"]

    /// The desktop's Model menu: only an administrator.
    /// The Model menu but a provider of one's own (/model-login, /model-logout, /model, /effort): only an administrator.
    private static let modelMenu: Set<String> = ["/prompt-select-system", "/model-tools",
        "/classification-login", "/classification-logout", "/prompt-test"]

    /// The desktop's Tools menu and the debug log: an administrator and a power user (a user keeps /theme, /design-systems and /stats, which shows their own requests).
    private static let tools: Set<String> = ["/mode", "/soundfonts", "/speech", "/files", "/folders", "/connectors", "/privacy-log", "/synonyms",
        "/security", "/export-all", "/import-all", "/import-local-db", "/purge-deleted-apps", "/debug"]

    /// All a guest may do: the gallery, their copies (run, rename, delete), and the app around them.
    private static let guest: Set<String> = ["/my-apps", "/discover", "/rename", "/app-delete", "/new", "/close", "/present", "/layout",
        "/close-window", "/cw", "/status", "/my-account", "/settings", "/allowed-domains", "/theme", "/tinker-login", "/signin", "/sign-in", "/tinker-logout",
        "/signout", "/sign-out", "/go-online", "/go-offline", "/help", "/welcome", "/check-update", "/quit"]

    /// Whether the person's role allows `c` (registry.js `isAvailable`) and it applies here.
    @MainActor
    static func usable(_ c: SlashCommand, _ ctx: CommandContext) -> Bool {
        let role = ctx.config.role
        let allowed = !role.usesModel ? guest.contains(c.name)
            : !role.changesModel && modelMenu.contains(c.name) ? false
            : role.usesTools || !tools.contains(c.name)
        return allowed && c.available(ctx)
    }

    private static let admin: @MainActor (CommandContext) -> Bool = { $0.config.role.changesModel }
    private static let usesModel: @MainActor (CommandContext) -> Bool = { $0.config.role.usesModel }
    private static let createsApps: @MainActor (CommandContext) -> Bool = { $0.config.role.createsApps }
    private static let onServer: @MainActor (CommandContext) -> Bool = { !$0.model.onDevice }

    private static let setup: [SlashCommand] = [
        // A provider of one's own wins over the server's model login (the desktop's `login`).
        SlashCommand(name: "/model-login", available: usesModel) { ctx, _ in
            if ctx.config.serverLogin != nil { ctx.config.useOwnProvider(true) }
            ctx.workbench.openSettings()
        },
        // Not on the server's login, unless an administrator picks a model it leaves open (`canPickModel`).
        SlashCommand(name: "/model", argument: "[id]", available: { ctx in
            ctx.config.role.usesModel && (ctx.config.activeServerLogin.map { $0.model.isEmpty && ctx.config.role.changesModel } ?? true)
        }) { ctx, args in
            guard !args.isEmpty else { return ctx.workbench.openSettings() }
            let provider = ctx.config.activeServerLogin?.provider ?? ctx.config.provider
            ctx.config.setModel(args, for: provider)
            ctx.say(String(localized: "The model is \(args) now."))
        },
        // The server's model login is not this device's to forget; a provider of one's own goes,
        // and the server's login is the one in use again.
        SlashCommand(name: "/model-logout", available: usesModel) { ctx, _ in
            guard ctx.config.activeServerLogin == nil else {
                return ctx.say(String(localized: "The model comes from the server; it ends when you sign out."))
            }
            let p = ctx.config.provider
            ctx.config.setAPIKey(nil, for: p)
            ctx.config.useOwnProvider(false)
            ctx.say(String(localized: "Removed the key for \(ctx.config.info(p)?.label ?? p) from this device."))
        },
        SlashCommand(name: "/classification-login", available: admin) { ctx, _ in ctx.workbench.openSettings(.classification) },
        SlashCommand(name: "/classification-logout", available: admin) { ctx, _ in
            guard let own = ctx.config.ownClarifierLogin else { return ctx.say(String(localized: "Not logged in.")) }
            ctx.model.setOwnClarifier(nil, key: nil)
            ctx.say(String(localized: "Logged out of \(own.name)."))
        },
        SlashCommand(name: "/allowed-domains") { ctx, _ in ctx.workbench.openSettings(.allowedDomains) },
        SlashCommand(name: "/tinker-login", available: onServer) { ctx, _ in
            if ctx.model.onDevice { await ctx.model.signOut() }
            else { ctx.say(String(localized: "Signed in as \(ctx.model.user?.email ?? "")."))
            }
        },
        SlashCommand(name: "/signin", alias: true) { ctx, _ in await find("/tinker-login")?.run(ctx, "") },
        SlashCommand(name: "/sign-in", alias: true) { ctx, _ in await find("/tinker-login")?.run(ctx, "") },
        SlashCommand(name: "/tinker-logout", available: onServer) { ctx, _ in await ctx.model.signOut() },
        SlashCommand(name: "/signout", alias: true, available: onServer) { ctx, _ in await ctx.model.signOut() },
        SlashCommand(name: "/sign-out", alias: true, available: onServer) { ctx, _ in await ctx.model.signOut() },
        SlashCommand(name: "/theme", argument: "[name]") { ctx, args in
            guard !args.isEmpty else { return ctx.workbench.openSettings(.theme) }
            let themes = ctx.model.themes
            guard let t = themes.themes.first(where: { plain($0.name) == plain(args) })
                    ?? themes.themes.first(where: { plain($0.name).hasPrefix(plain(args)) }) else {
                return ctx.say(String(localized: "There is no theme called \(args)."))
            }
            themes.selectedID = t.id
            ctx.say(String(localized: "The theme is \(t.name) now."))
        },
        SlashCommand(name: "/art") { ctx, _ in ctx.workbench.openSettings(.theme) },
        SlashCommand(name: "/status") { ctx, _ in ctx.workbench.commandSheet = .status },
        SlashCommand(name: "/my-account") { ctx, _ in ctx.workbench.commandSheet = .myAccount },
        SlashCommand(name: "/connectors") { ctx, _ in ctx.workbench.commandSheet = .connectors },
        SlashCommand(name: "/security") { ctx, _ in ctx.workbench.commandSheet = .security },
        SlashCommand(name: "/privacy-log") { ctx, _ in ctx.workbench.commandSheet = .privacyLog },
        SlashCommand(name: "/settings") { ctx, _ in ctx.workbench.openSettings() },
        SlashCommand(name: "/folders") { ctx, _ in ctx.workbench.openSettings(.folders) },
        SlashCommand(name: "/soundfonts") { ctx, _ in ctx.workbench.openSettings(.soundfonts) },
        SlashCommand(name: "/speech") { ctx, _ in ctx.workbench.openSettings(.speech) },
        SlashCommand(name: "/go-offline", available: onServer) { ctx, _ in
            do { try await ctx.model.useOnDevice() } catch { ctx.say(describe(error)) }
        },
        SlashCommand(name: "/go-online", available: { $0.model.onDevice }) { ctx, _ in
            await ctx.model.signOut()
        },
    ]

    private static let working: [SlashCommand] = [
        SlashCommand(name: "/new") { ctx, _ in ctx.workbench.newApp() },
        SlashCommand(name: "/close") { ctx, _ in ctx.workbench.closeFront(ctx.session) },
        SlashCommand(name: "/clear") { ctx, _ in await ctx.session.clear() },
        SlashCommand(name: "/clear-all") { ctx, _ in ctx.workbench.closeAll() },
        SlashCommand(name: "/present") { ctx, _ in
            guard ctx.session.shown != nil else { return ctx.say(String(localized: "There is no app on screen.")) }
            if ctx.isPad { withAnimation { ctx.workbench.enterFullScreen() } }
            else if let app = ctx.savedApp { ctx.workbench.open(app) }
        },
        SlashCommand(name: "/rebuild", available: usesModel) { ctx, _ in rebuild(ctx) },
        SlashCommand(name: "/r", available: usesModel) { ctx, _ in rebuild(ctx) },
        SlashCommand(name: "/w", available: usesModel) { ctx, _ in hint(ctx, "/w") },
        SlashCommand(name: "/ws", available: usesModel) { ctx, _ in hint(ctx, "/ws") },
        SlashCommand(name: "/scholar", available: usesModel) { ctx, _ in hint(ctx, "/scholar") },
        SlashCommand(name: "/open-ui", available: usesModel) { ctx, _ in hint(ctx, "/open-ui") },
        SlashCommand(name: "/like-app", argument: "[name]", available: { createsApps($0) && usesModel($0) }) { ctx, _ in hint(ctx, "/like-app") },
        SlashCommand(name: "/close-window", argument: "[n]") { ctx, args in closeWindow(ctx, args) },
        SlashCommand(name: "/cw", argument: "[n]") { ctx, args in closeWindow(ctx, args) },
        SlashCommand(name: "/layout", argument: "[save name]") { ctx, args in
            let words = args.split(separator: " ", maxSplits: 1).map(String.init)
            guard let first = words.first, plain(first) == "save" || plain(first) == plain(String(localized: "save")) else {
                ctx.workbench.showLayouts = true
                return
            }
            guard ctx.session.shown != nil else { return ctx.say(String(localized: "There is nothing on screen to save.")) }
            guard words.count > 1 else {
                ctx.workbench.savingLayout = ctx.session
                return
            }
            do {
                if let saved = try ctx.session.saveLayout(named: words[1], replace: false) {
                    ctx.say(String(localized: "Saved the layout “\(saved)”."))
                } else {
                    ctx.say(String(localized: "A layout called “\(words[1])” exists. Choose another name."))
                }
            } catch {
                ctx.say(describe(error))
            }
        },
        SlashCommand(name: "/prompts-show") { ctx, _ in ctx.workbench.commandSheet = .prompts },
        SlashCommand(name: "/ask-question", available: usesModel) { ctx, _ in ctx.workbench.showChat = true },
    ]

    private static let library: [SlashCommand] = [
        SlashCommand(name: "/my-apps") { ctx, _ in ctx.workbench.showLibrary(.all) },
        SlashCommand(name: "/discover", available: onServer) { ctx, _ in ctx.workbench.showLibrary(.discover) },
        SlashCommand(name: "/app-make-public", available: { createsApps($0) && onServer($0) }) { ctx, _ in
            guard let app = publishable(ctx) else { return }
            if app.isPublic { return ctx.say(String(localized: "It is public already.")) }
            ctx.workbench.sharing = .makePublic(app)
        },
        SlashCommand(name: "/app-publish-to-web", available: onServer) { ctx, _ in
            guard let app = publishable(ctx) else { return }
            ctx.workbench.sharing = .publish(app)
        },
        // Share > Make this app interactive, typed: a request for shared data in the message box.
        SlashCommand(name: "/app-make-interactive", available: { createsApps($0) && onServer($0) }) { ctx, _ in
            guard let app = publishable(ctx) else { return }
            ctx.workbench.askInteractive(app)
        },
        SlashCommand(name: "/app-unpublish", available: onServer) { ctx, _ in
            guard let app = publishable(ctx) else { return }
            // The page named after the app opens with Unpublish; any other, from the list of pages.
            let page = await ctx.model.pageOf(app.id)
            ctx.workbench.sharing = page?.caseInsensitiveCompare(publishSlug(title: app.title)) == .orderedSame ? .publish(app) : .published
        },
        SlashCommand(name: "/design-systems") { ctx, _ in ctx.workbench.commandSheet = .designSystems },
        SlashCommand(name: "/published", available: onServer) { ctx, _ in ctx.workbench.sharing = .published },
        SlashCommand(name: "/send-app", available: { createsApps($0) && onServer($0) }) { ctx, _ in
            guard let app = ctx.savedApp else { return ctx.say(String(localized: "There is no saved app on screen.")) }
            ctx.workbench.sharing = .send(app)
        },
        SlashCommand(name: "/app-people", available: { createsApps($0) && onServer($0) }) { ctx, _ in
            guard let app = ctx.savedApp else { return ctx.say(String(localized: "There is no saved app on screen.")) }
            ctx.workbench.sharing = .people(app)
        },
        SlashCommand(name: "/send-email") { ctx, _ in
            guard let app = ctx.savedApp else { return ctx.say(String(localized: "There is no saved app on screen.")) }
            ctx.workbench.sharing = .email(app)
        },
        SlashCommand(name: "/inbox", available: { createsApps($0) && onServer($0) }) { ctx, _ in ctx.workbench.sharing = .inbox },
        SlashCommand(name: "/groups", available: { createsApps($0) && onServer($0) }) { ctx, _ in ctx.workbench.showGroups() },
        SlashCommand(name: "/new-group", available: { createsApps($0) && onServer($0) }) { ctx, _ in ctx.workbench.groupSheet = .new },
        SlashCommand(name: "/join-group", available: { createsApps($0) && onServer($0) }) { ctx, _ in ctx.workbench.groupSheet = .join },
        SlashCommand(name: "/share-to-group", available: { createsApps($0) && onServer($0) }) { ctx, _ in
            guard let app = ctx.savedApp else { return ctx.say(String(localized: "There is no saved app on screen.")) }
            ctx.workbench.groupSheet = .shareApp(app)
        },
        SlashCommand(name: "/group-invitations", available: { createsApps($0) && onServer($0) }) { ctx, _ in ctx.workbench.groupSheet = .invitations },
        SlashCommand(name: "/blocked", available: { createsApps($0) && onServer($0) }) { ctx, _ in ctx.workbench.groupSheet = .blocked },
        SlashCommand(name: "/app-save", available: createsApps) { ctx, _ in
            guard ctx.session.shown != nil else { return ctx.say(String(localized: "There is nothing on screen to save.")) }
            if ctx.savedApp != nil { return ctx.say(String(localized: "It is in your library already.")) }
            await ctx.session.saveShown()
        },
        SlashCommand(name: "/app-versions") { ctx, _ in
            guard let app = ctx.savedApp else { return ctx.say(String(localized: "There is no saved app on screen.")) }
            ctx.workbench.versionsOf = app
        },
        SlashCommand(name: "/rename", argument: "[name]", available: createsApps) { ctx, args in
            guard let app = ctx.savedApp else { return ctx.say(String(localized: "There is no saved app on screen.")) }
            if !args.isEmpty { return await ctx.workbench.model.rename(app, to: args) }
            guard ctx.config.role.usesModel, let name = await ctx.workbench.suggestName(app) else { return ctx.workbench.renaming = app }
            ctx.workbench.renameHint = name
            ctx.workbench.renaming = app
        },
        SlashCommand(name: "/app-duplicate", argument: "[name]", available: createsApps) { ctx, args in
            guard let app = ctx.savedApp else { return ctx.say(String(localized: "There is no saved app on screen.")) }
            if args.isEmpty { ctx.workbench.duplicating = app } else { await ctx.workbench.duplicate(app, as: args) }
        },
        SlashCommand(name: "/app-lock", available: usesModel) { ctx, _ in
            guard let app = ctx.savedApp else { return ctx.say(String(localized: "There is no saved app on screen.")) }
            await ctx.model.setLocked(app, true)
        },
        SlashCommand(name: "/app-edit", available: usesModel) { ctx, _ in
            guard let app = ctx.savedApp else { return ctx.say(String(localized: "There is no saved app on screen.")) }
            await ctx.model.setLocked(app, false)
        },
        SlashCommand(name: "/app-undo", available: createsApps) { ctx, _ in
            guard let app = ctx.savedApp else { return ctx.say(String(localized: "There is no saved app on screen.")) }
            guard !ctx.session.busy else { return ctx.say(String(localized: "Still working on the last request.")) }
            await ctx.workbench.step(app, by: -1)
        },
        SlashCommand(name: "/app-redo", available: createsApps) { ctx, _ in
            guard let app = ctx.savedApp else { return ctx.say(String(localized: "There is no saved app on screen.")) }
            guard !ctx.session.busy else { return ctx.say(String(localized: "Still working on the last request.")) }
            await ctx.workbench.step(app, by: 1)
        },
        SlashCommand(name: "/app-delete") { ctx, _ in
            guard let app = ctx.savedApp else { return ctx.say(String(localized: "There is no saved app on screen.")) }
            await ctx.workbench.delete(app)
        },
        SlashCommand(name: "/purge-deleted-apps") { ctx, _ in ctx.workbench.showLibrary(.deleted) },
        SlashCommand(name: "/citations") { ctx, _ in
            guard let app = ctx.savedApp else { return ctx.say(String(localized: "There is no saved app on screen.")) }
            ctx.workbench.commandSheet = .citations(app)
        },
    ]

    private static let files: [SlashCommand] = [
        SlashCommand(name: "/files") { ctx, _ in ctx.workbench.showFiles = true },
        SlashCommand(name: "/databases") { ctx, _ in ctx.workbench.commandSheet = .databases },
        SlashCommand(name: "/save-app") { ctx, _ in
            // On a web page: it becomes a library app, as on the desktop.
            if let page = ctx.session.browser { await ctx.model.saveWebPage(page.url) } else { shareApp(ctx) }
        },
        SlashCommand(name: "/app-export-to-html") { ctx, _ in shareApp(ctx) },
        SlashCommand(name: "/export-app", alias: true) { ctx, _ in shareApp(ctx) },
        SlashCommand(name: "/open-app", available: createsApps) { ctx, _ in ctx.workbench.importing = true },
        SlashCommand(name: "/import-app", available: createsApps) { ctx, _ in ctx.workbench.importing = true },
        SlashCommand(name: "/export-answer") { ctx, _ in ctx.session.exportAnswer() },
        SlashCommand(name: "/export-to-powerpoint", available: usesModel) { ctx, _ in ctx.session.exportToPowerPoint() },
        SlashCommand(name: "/export-to-pdf") { ctx, _ in await ctx.session.exportPDF() },
        SlashCommand(name: "/export-all") { ctx, _ in await ctx.model.exportLibrary() },
        SlashCommand(name: "/import-all", available: { createsApps($0) && $0.model.onDevice }) { ctx, _ in
            ctx.workbench.confirmingReplace = true
        },
        SlashCommand(name: "/import-local-db", available: createsApps) { ctx, _ in ctx.workbench.importingLibrary = true },
    ]

    private static let diagnostics: [SlashCommand] = [
        SlashCommand(name: "/debug") { ctx, _ in ctx.workbench.openSettings(.debug) },
    ]

    private static let general: [SlashCommand] = [
        SlashCommand(name: "/help") { ctx, _ in ctx.workbench.commandSheet = .help },
        SlashCommand(name: "/model-tools") { ctx, _ in ctx.workbench.commandSheet = .modelTools },
        SlashCommand(name: "/synonyms") { ctx, _ in ctx.workbench.commandSheet = .synonyms },
        SlashCommand(name: "/welcome") { ctx, _ in
            Welcome.done = false
            ctx.workbench.newApp()
        },
        SlashCommand(name: "/stats", available: { $0.config.role.createsApps && $0.config.role.usesModel }) { ctx, _ in
            ctx.workbench.newApp()
            ctx.workbench.session(for: ctx.workbench.newDestination).showStats()
        },
        SlashCommand(name: "/effort", argument: "[level]", available: { $0.config.role.usesModel && $0.config.activeServerLogin == nil }) { ctx, args in
            guard !args.isEmpty else { return ctx.say(String(localized: "Effort is \(ctx.config.effort). Choose one of: \(ctx.config.efforts.joined(separator: ", ")).")) }
            guard let level = ctx.config.efforts.first(where: { plain($0) == plain(args) }) else {
                return ctx.say(String(localized: "Choose one of: \(ctx.config.efforts.joined(separator: ", "))."))
            }
            ctx.config.effort = level
            ctx.say(String(localized: "Effort is \(level) now."))
        },
        SlashCommand(name: "/auto-fix", argument: "[on|off]", available: usesModel) { ctx, args in
            guard let on = onOff(args, current: ctx.config.autoFix) else { return ctx.say(String(localized: "Type on or off.")) }
            ctx.config.autoFix = on
            ctx.say(on ? String(localized: "Errors in apps are fixed automatically.") : String(localized: "Errors in apps go with your next message."))
        },
        SlashCommand(name: "/coach", argument: "[on|off]", available: usesModel) { ctx, args in
            guard let on = onOff(args, current: ctx.config.coach) else { return ctx.say(String(localized: "Use /coach on or /coach off.")) }
            ctx.config.coach = on
            ctx.say(on ? String(localized: "Coach on: a short first request gets “Make this request better…” in the suggestions.")
                    : String(localized: "Coach off: no questions for short requests."))
        },
        SlashCommand(name: "/prompt-test", available: { admin($0) && $0.config.role.createsApps }) { ctx, _ in
            ctx.workbench.commandSheet = .promptTest
        },
        SlashCommand(name: "/prompt-select-system", available: usesModel) { ctx, _ in ctx.workbench.openSettings(.prompts) },
        SlashCommand(name: "/mode", argument: "[on|off]", available: { $0.isPad }) { ctx, args in
            let rail = UserDefaults.standard.object(forKey: "rail") as? Bool ?? true
            guard let on = onOff(args, current: rail) else { return ctx.say(String(localized: "Type on or off.")) }
            UserDefaults.standard.set(on, forKey: "rail")
            ctx.say(on ? String(localized: "Other open apps show beside the stage.") : String(localized: "Only the app in front shows."))
        },
    ]

    // MARK: helpers

    @MainActor private static func rebuild(_ ctx: CommandContext) {
        guard ctx.session.canRebuild else { return ctx.say(String(localized: "There is nothing to rebuild yet.")) }
        ctx.session.rebuild()
    }

    /// `/w`, `/ws`, `/scholar`, `/open-ui` on their own: say how they are used.
    @MainActor private static func hint(_ ctx: CommandContext, _ name: String) {
        if let c = find(name) { ctx.say(about(c)) }
    }

    @MainActor private static func closeWindow(_ ctx: CommandContext, _ args: String) {
        let count = ctx.session.panes.count
        guard count > 0 else { return ctx.say(String(localized: "There is no window beside the app.")) }
        let n = args.isEmpty ? count : Int(args) ?? -1
        guard (1...count).contains(n) else {
            return ctx.say(String(localized: "Windows are numbered 1 to \(count); 0 is the app."))
        }
        ctx.session.closeWindow(n)
    }

    /// The saved app on screen, when it can be shared (the desktop's `cantPublish`).
    @MainActor private static func publishable(_ ctx: CommandContext) -> AppSummary? {
        guard let app = ctx.savedApp else {
            ctx.say(String(localized: "There is no saved app on screen."))
            return nil
        }
        guard !ctx.session.busy else {
            ctx.say(String(localized: "Still working on the last request."))
            return nil
        }
        return app
    }

    @MainActor private static func shareApp(_ ctx: CommandContext) {
        if let app = ctx.savedApp { ctx.workbench.export(app) } else { ctx.session.exportAnswer() }
    }
}

/// The flags a request can carry (the desktop's agent.js `submit`): `/r` or
/// `/rebuild` skips the library, `/w` opens the matching saved app in a window
/// beside the app (`/w below 1` says where), `/ws` does so without keeping it,
/// `/like-app name` builds the new app after a saved one, `/scholar` answers with the Scholar guide, which cites its sources, and `/open-ui`
/// with the OpenUI guide (forms, trackers and dashboards from ready-made components). A
/// leading "\" counts as "/".
struct RequestFlags {
    var prompt: String
    var rebuild = false
    var inWindow = false
    var shell = false
    var scholar = false
    var office = false
    /// Where the window goes: beside window `beside`, on `side`.
    var place: (beside: Int, side: WindowSide)?
    /// The saved apps named with `/like-app` (as typed), the new app taking after them.
    var likeApps: [String] = []
    /// `/like-app pomodoro` with nothing else asked.
    var likeAlone = false

    /// A request with a flag, not a command.
    var isRequest: Bool { (rebuild || inWindow || scholar || office || !likeApps.isEmpty) && !prompt.isEmpty }

    /// `titles`: the saved apps' titles, to tell where a `/like-app` name ends.
    init(_ typed: String, titles: [String] = []) {
        var text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        text = Self.replace(#"(^|\s)\\(?=(r|rebuild|w|window|ws|scholar|open-ui|like-app)(\s|$))"#, in: text, with: "$1/")
        (text, likeApps, likeAlone) = Self.takeLikeApps(text, titles: titles)
        if text.hasPrefix("\\") { text = "/" + text.dropFirst() }
        let place = Self.match(#"(^|\s)/(w|window|ws)\s+(right|left|below|above)(\s+of)?\s+(\d+)(?=\s|$)"#, in: text)
        if let place, let n = Int(place[5]) {
            let side: WindowSide = switch place[3].lowercased() {
            case "left": .left
            case "below": .below
            case "above": .above
            default: .right
            }
            self.place = (n, side)
            text = Self.replace(#"(^|\s)/(w|window|ws)\s+(right|left|below|above)(\s+of)?\s+\d+(?=\s|$)"#, in: text, with: "$1/\(place[2])")
        }
        let flag = { (pattern: String) -> Bool in
            let found = Self.match(#"(^|\s)/("# + pattern + #")(?=\s|$)"#, in: text) != nil
            if found { text = Self.replace(#"(^|\s)/("# + pattern + #")(?=\s|$)"#, in: text, with: " ") }
            return found
        }
        rebuild = flag("r|rebuild")
        shell = flag("ws")
        inWindow = shell || flag("w|window")
        scholar = flag("scholar")
        office = flag("open-ui")
        prompt = text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        if prompt.isEmpty { self.place = nil }
    }

    private static func words(_ s: String) -> [String] {
        s.lowercased().split(whereSeparator: { !$0.isLetter && !$0.isNumber }).map(String.init)
    }

    /// Every word of `name` starts a word of `title`.
    private static func startsWords(_ name: String, _ title: String) -> Bool {
        let n = words(name), t = words(title)
        return !n.isEmpty && n.allSatisfy { w in t.contains { $0.hasPrefix(w) } }
    }

    /// The `/like-app` names in a request, as the desktop's `takeLikeApps`: a name is in quotes, or else the
    /// longest run of words that each start a word of one saved app's title (at least one word). The text
    /// has each as `like “name”`; `alone`: nothing is asked besides them.
    static func takeLikeApps(_ text: String, titles: [String]) -> (text: String, names: [String], alone: Bool) {
        guard let flag = try? NSRegularExpression(pattern: #"(^|\s)/like-app(?=\s|$)"#, options: .caseInsensitive) else { return (text, [], false) }
        let ns = text as NSString
        var names: [String] = [], out = "", rest = "", last = 0
        for m in flag.matches(in: text, range: NSRange(location: 0, length: ns.length)) {
            guard m.range.location >= last else { continue }
            let before = ns.substring(with: NSRange(location: last, length: m.range.location - last)) + ns.substring(with: m.range(at: 1))
            out += before
            rest += before
            var at = m.range.location + m.range.length
            while at < ns.length, let u = UnicodeScalar(ns.character(at: at)), CharacterSet.whitespacesAndNewlines.contains(u) { at += 1 }
            let after = ns.substring(from: at)
            var name = ""
            if let q = match(#"^["“]([^"”]*)["”]?"#, in: after) {
                name = q[1].trimmingCharacters(in: .whitespaces)
                at += (q[0] as NSString).length
            } else {
                let tokens = (try? NSRegularExpression(pattern: #"\S+"#))?.matches(in: after, range: NSRange(location: 0, length: (after as NSString).length)) ?? []
                let a = after as NSString
                var n = 0
                while n < tokens.count, !a.substring(with: tokens[n].range).hasPrefix("/") {
                    let run = tokens[0...n].map { a.substring(with: $0.range) }.joined(separator: " ")
                    if n > 0, !titles.contains(where: { startsWords(run, $0) }) { break }
                    n += 1
                }
                if n > 0 {
                    name = tokens[0..<n].map { a.substring(with: $0.range) }.joined(separator: " ")
                    at += tokens[n - 1].range.location + tokens[n - 1].range.length
                }
            }
            if !name.isEmpty {
                names.append(name)
                out += "like “\(name)”"
            }
            last = at
        }
        let tail = ns.substring(from: min(last, ns.length))
        out += tail
        rest += tail
        let request = !replace(#"(^|\s)/[\w-]+"#, in: rest, with: " ").trimmingCharacters(in: .whitespaces).isEmpty
        return (names.isEmpty ? text : out, names, !names.isEmpty && !request)
    }

    private static func match(_ pattern: String, in s: String) -> [String]? {
        guard let re = try? NSRegularExpression(pattern: pattern, options: .caseInsensitive),
              let m = re.firstMatch(in: s, range: NSRange(s.startIndex..., in: s)) else { return nil }
        return (0..<m.numberOfRanges).map { i in Range(m.range(at: i), in: s).map { String(s[$0]) } ?? "" }
    }

    private static func replace(_ pattern: String, in s: String, with template: String) -> String {
        guard let re = try? NSRegularExpression(pattern: pattern, options: .caseInsensitive) else { return s }
        return re.stringByReplacingMatches(in: s, range: NSRange(s.startIndex..., in: s), withTemplate: template)
    }
}
