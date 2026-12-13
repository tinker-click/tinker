import SwiftUI

// The menu bar and keyboard shortcuts (hold ⌘ on an iPad keyboard to see them, or
// swipe down from the top on iPadOS 26), laid out as the desktop's (ui/js/menu.js,
// docs/menus): File, Edit, App, Share, Groups, View, Tools, Model and Help. Most items
// run the slash command of the same name, so each follows that command's availability
// for the person's role and where the library is (`SlashCommands.usable`), and is left
// out when the command is not available.

struct TinkerCommands: Commands {
    @FocusedValue(\.workbench) private var workbench
    @FocusedValue(\.stageSession) private var stage
    @Environment(\.openWindow) private var openWindow

    private var isPad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    /// What a menu's command acts on: the stage in front, or an empty one when there is none.
    private var context: CommandContext? {
        guard let workbench else { return nil }
        return CommandContext(model: workbench.model, workbench: workbench,
                              session: stage ?? workbench.front ?? StageSession(model: workbench.model))
    }

    /// A saved app is on the stage.
    private var hasApp: Bool { context?.savedApp != nil }
    /// Something is on the stage: an app, or the model's answer.
    private var hasScreen: Bool { stage.map { $0.shown != nil || !$0.answer.isEmpty } ?? false }

    private func usable(_ name: String) -> Bool {
        guard let context, let c = SlashCommands.find(name) else { return false }
        return SlashCommands.usable(c, context)
    }

    private func run(_ name: String) {
        guard let context else { return }
        _ = SlashCommands.handle(name, context)
    }

    /// A menu item that runs a slash command; left out when the command is not available,
    /// and greyed out unless `enabled`.
    @ViewBuilder
    private func command(_ title: LocalizedStringKey, _ name: String, enabled: Bool = true,
                         key: KeyEquivalent? = nil, modifiers: EventModifiers = .command) -> some View {
        if usable(name) {
            let button = Button(title) { run(name) }.disabled(!enabled)
            if let key { button.keyboardShortcut(key, modifiers: modifiers) } else { button }
        }
    }

    private func zoom(_ dir: Int) {
        let percent = Int((StageZoom.step(dir) * 100).rounded())
        workbench?.model.show(String(localized: "Zoom \(percent)%"))
    }

    var body: some Commands {
        // File, as on the desktop: the library, the gallery, recent apps, signing in. All in
        // the group replacing New, since iPadOS leaves out a group placed `after: .newItem`.
        // (iPadOS draws no separators inside a replacing group; the sections show them
        // where the system does.)
        CommandGroup(replacing: .newItem) {
            Section {
                Button("New App") { workbench?.newApp() }
                    .keyboardShortcut("n")
                    .disabled(workbench == nil)
                if isPad {
                    Button("New Window") { openWindow(id: TinkerApp.windowID) }
                        .keyboardShortcut("n", modifiers: [.command, .option])
                }
                Button("My Apps") { workbench?.showLibrary(.all) }
                    .keyboardShortcut("o")
                    .disabled(workbench == nil)
                Button("Gallery") { workbench?.showLibrary(.discover) }
                    .keyboardShortcut("g")
                    .disabled(workbench == nil || workbench?.model.onDevice == true)
            }
            Section {
                command("Ask a question…", "/ask-question")
            }
            Section {
                Menu("Recent apps") {
                    if let workbench {
                        // `apps` is most recently used first.
                        ForEach(workbench.model.apps.prefix(10)) { app in
                            Button(app.title.isEmpty ? String(localized: "Untitled") : app.title) { workbench.open(app) }
                        }
                    }
                }
                .disabled(workbench?.model.apps.isEmpty != false)
            }
            Section {
                command("Tinker login…", "/tinker-login")
                command("Tinker logout", "/tinker-logout")
            }
        }
        CommandGroup(replacing: .appSettings) {
            Button("Settings") { workbench?.openSettings() }
                .keyboardShortcut(",")
                .disabled(workbench == nil)
        }
        // Edit: the app's versions (the text box keeps ⌘Z for its own text).
        CommandGroup(after: .undoRedo) {
            Divider()
            command("Undo App Change", "/app-undo", enabled: hasApp)
            command("Redo App Change", "/app-redo", enabled: hasApp)
        }
        CommandMenu("App") {
            Button("Message Box") { stage?.focusComposer() }
                .keyboardShortcut("l")
                .disabled(stage == nil)
            Button("Stop") { stage?.stop() }
                .keyboardShortcut(".")
                .disabled(stage?.busy != true)
            Divider()
            command("Duplicate…", "/app-duplicate", enabled: hasApp)
            command("Clear conversation", "/clear")
            Divider()
            command("Rename…", "/rename", enabled: hasApp)
            command("Versions…", "/app-versions", enabled: hasApp)
            if usable("/app-lock"), let app = context?.savedApp {
                // Checked while it is locked (the desktop's Lock and Edit).
                Toggle("Lock", isOn: Binding(get: { app.isLocked }, set: { on in run(on ? "/app-lock" : "/app-edit") }))
            }
            Divider()
            Button("Rebuild from Scratch") { stage?.rebuild() }
                .keyboardShortcut("r")
                .disabled(stage?.canRebuild != true)
            Button("Restart App") { stage?.restart() }
                .keyboardShortcut("r", modifiers: [.command, .option])
                .disabled(stage?.shown == nil)
            Divider()
            command("Close", "/close", enabled: stage?.isIdle == false)
            command("Close Window", "/close-window", enabled: hasApp)
            Divider()
            command("Import app", "/import-app", key: "i")
            Divider()
            command("Export app…", "/export-answer", enabled: hasScreen, key: "a", modifiers: [.command, .shift])
            command("Export to PDF", "/export-to-pdf", enabled: hasScreen, key: "p", modifiers: [.command, .shift])
            command("Export to PowerPoint", "/export-to-powerpoint", enabled: hasScreen, key: "e", modifiers: [.command, .shift])
            command("Export apps…", "/app-export-to-html", enabled: hasApp, key: "e")
            Divider()
            if let stage, let app = context?.savedApp {
                Button("New gallery screenshot") { Task { await stage.useAsPicture() } }
                Button(workbench?.model.config.role.createsApps == false ? LocalizedStringKey("View source…") : "Edit source…") { workbench?.sourceOf = app }
            }
            Divider()
            command("Delete", "/app-delete", enabled: hasApp && context?.savedApp?.isLocked != true)
            Divider()
            Button("Next Open App") { workbench?.cycle() }
                .keyboardShortcut(.tab, modifiers: .control)
                .disabled(workbench?.parked.isEmpty != false)
            Button("Previous Open App") { workbench?.cycle(back: true) }
                .keyboardShortcut(.tab, modifiers: [.control, .shift])
                .disabled(workbench?.parked.isEmpty != false)
        }
        if usable("/published") || usable("/app-publish-to-web") || usable("/send-email") {
            CommandMenu("Share") {
                command("Make public…", "/app-make-public", enabled: hasApp)
                command("Publish to the web", "/app-publish-to-web", enabled: hasApp)
                command("Make this app interactive…", "/app-make-interactive", enabled: hasApp)
                Divider()
                command("Unpublish", "/app-unpublish", enabled: hasApp)
                Divider()
                command("My published apps…", "/published")
                Divider()
                command("Send to…", "/send-app", enabled: hasApp)
                command("Who has its data…", "/app-people", enabled: hasApp)
                command("View Inbox", "/inbox")
                Divider()
                command("Send by email…", "/send-email", enabled: hasApp)
            }
        }
        if usable("/groups") {
            CommandMenu("Groups") {
                command("My groups…", "/groups")
                Divider()
                command("New group…", "/new-group")
                command("Join a group…", "/join-group")
                Divider()
                command("Share this app with a group…", "/share-to-group", enabled: hasApp)
                Divider()
                command("Invitations and requests…", "/group-invitations")
                command("Blocked people…", "/blocked")
            }
        }
        // View. Replacing the toolbar group: one placed `before:` it comes out in reverse
        // order on iPadOS.
        CommandGroup(replacing: .toolbar) {
            Section {
                Button(workbench?.fullScreen == true ? LocalizedStringKey("Exit app full screen") : LocalizedStringKey("Show the app full screen")) { workbench?.toggleFullScreen() }
                    .keyboardShortcut("f", modifiers: [.command, .control])
                    .disabled(stage?.shown == nil && workbench?.fullScreen != true)
                Button("Zoom In") { zoom(1) }
                    .keyboardShortcut("=")
                    .disabled(stage?.shown == nil)
                Button("Zoom Out") { zoom(-1) }
                    .keyboardShortcut("-")
                    .disabled(stage?.shown == nil)
                Button("Actual Size") { zoom(0) }
                    .keyboardShortcut("0")
                    .disabled(stage?.shown == nil)
            }
            Section {
                command("Themes…", "/theme")
                command("Background art…", "/art")
            }
            Section {
                Button("Layouts…") { workbench?.showLayouts = true }
                    .disabled(workbench == nil)
            }
            Section {
                command("Prompts…", "/prompts-show")
                command("Databases…", "/databases")
                command("Privacy log…", "/privacy-log")
                command("Allowed domains…", "/allowed-domains")
            }
            Section {
                command("Debug window", "/debug")
            }
            Section {
                command("My account…", "/my-account")
            }
        }
        if usable("/design-systems") || usable("/files") || usable("/stats") {
            CommandMenu("Tools") {
                command("Design systems…", "/design-systems")
                command("SoundFonts…", "/soundfonts")
                command("Speech…", "/speech")
                Divider()
                command("Files…", "/files")
                command("Folders…", "/folders")
                command("Connectors…", "/connectors")
                command("Synonyms…", "/synonyms")
                Divider()
                command("Statistics", "/stats")
                command("Security…", "/security")
                Divider()
                command("Export all apps…", "/export-all")
                command("Import all apps…", "/import-all")
                command("Import local database…", "/import-local-db")
                command("Purge deleted apps…", "/purge-deleted-apps")
                Divider()
                command("Task mode…", "/mode")
            }
        }
        // An administrator's: the model, its prompts and tools.
        if usable("/model") || usable("/model-tools") || usable("/prompt-select-system") {
            CommandMenu("Model") {
                command("Change…", "/model")
                command("Effort…", "/effort")
                Divider()
                command("Select system prompt…", "/prompt-select-system")
                command("Tools…", "/model-tools")
                Divider()
                command("Test…", "/prompt-test")
                Divider()
                command("Login…", "/model-login")
                command("Logout", "/model-logout")
                Divider()
                command("Classification Login…", "/classification-login")
                command("Classification Logout", "/classification-logout")
            }
        }
        CommandGroup(replacing: .help) {
            command("Show help", "/help", key: "?")
            command("Show onboarding", "/welcome")
            Button("Send feedback…") { workbench?.showFeedback = true }
                .disabled(workbench == nil)
            Divider()
            command("Status", "/status")
        }
    }
}
