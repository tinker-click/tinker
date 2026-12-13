import PhotosUI
import SwiftUI

/// The stage, as on the desktop: describe a tool and it appears; follow-ups
/// refine it. An app opened from the library starts here too, ready to refine.
///
/// - `docked`: the message box sits under the app (the iPad, the phone's New
///   tab). An empty stage centres it under the wordmark, and it glides
///   to the bottom once a request is sent.
/// - `immersive`: the phone's reading mode. The app fills the screen with two
///   small floating buttons; the message box is a sheet opened with Refine.
struct StageView: View {
    enum Style { case docked, immersive }

    let session: StageSession
    /// A saved app to open first.
    var app: AppSummary?
    var style: Style = .docked

    @State private var showSettings = false

    var body: some View {
        Group {
            switch style {
            case .docked: DockedStage(session: session, app: app, showSettings: $showSettings)
            case .immersive: ImmersiveStage(session: session, app: app, showSettings: $showSettings)
            }
        }
        .sheet(isPresented: $showSettings) { ModelSettingsView() }
        .themedScreen()
        .focusedSceneValue(\.stageSession, session)
        .task { session.start(with: app) }
    }
}

// MARK: docked

/// The stage is in the iPad workspace. (A column there can report a compact
/// width, so the size class alone cannot tell.)
private struct WideStageKey: EnvironmentKey { static let defaultValue = false }

extension EnvironmentValues {
    var wideStage: Bool {
        get { self[WideStageKey.self] }
        set { self[WideStageKey.self] = newValue }
    }
}

private struct DockedStage: View {
    @Environment(Workbench.self) private var workbench
    @Environment(\.wideStage) private var wide
    let session: StageSession
    let app: AppSummary?
    @Binding var showSettings: Bool

    @State private var text = ""
    @State private var captionOpen = true
    /// The stage's width: beside two columns it is too narrow for every tool in the bar.
    @State private var width: CGFloat = 1000
    /// Its height: an opened iPhone Duo in landscape lays the bar out down the side, where a short
    /// stage leaves room for fewer tools than an iPad's bar across the top.
    @State private var height: CGFloat = 1000
    @Namespace private var glide

    /// An empty stage: the message box waits in the middle, under the wordmark.
    private var centred: Bool { session.isIdle && app == nil }
    /// The app has the whole screen (iPad): no bar, no message box.
    private var full: Bool { wide && workbench.fullScreen && session.shown != nil }

    var body: some View {
        ZStack {
            if centred {
                VStack(spacing: 24) {
                    Greeting(large: true, session: session)
                    Composer(session: session, text: $text, autofocus: wide)
                        .matchedGeometryEffect(id: "composer", in: glide)
                        .frame(maxWidth: 640)
                }
                .padding(32)
                .frame(maxHeight: .infinity)
            } else {
                StageArea(session: session, app: app, toBottomEdge: full)
                    // Files added from the message box being stored: the fire over the stage, as on the desktop.
                    .overlay { if let note = session.model.processingPictures { FireVeil(label: note) } }
                    .animation(.default, value: session.model.processingPictures)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background { if session.shown == nil { CornerArt() } }
        .background {
            GeometryReader { g in
                Color.clear
                    .onAppear { width = g.size.width; height = g.size.height }
                    .onChange(of: g.size) { _, s in width = s.width; height = s.height }
            }
        }
        .overlay(alignment: .top) { ActivityBadge(session: session) }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if !centred && !full { dock }
        }
        // Full screen takes the bar's and the message box's room, but not the status
        // bar's: iPadOS keeps it on screen here, so the app starts below it.
        .ignoresSafeArea(.container, edges: full ? [.bottom, .horizontal] : [])
        // After `ignoresSafeArea`, so the button stays clear of the status bar.
        .overlay(alignment: .topTrailing) {
            if full {
                FloatingButton(systemImage: "arrow.down.right.and.arrow.up.left", label: "Exit full screen") {
                    withAnimation { workbench.exitFullScreen() }
                }
                .keyboardShortcut(.cancelAction)
                .padding(.horizontal, 16)
                .padding(.top, 8)
                .transition(.opacity)
            }
        }
        .toolbar(full ? .hidden : .automatic, for: .navigationBar)
        .statusBarHidden(full)
        .persistentSystemOverlays(full ? .hidden : .automatic)
        .animation(.spring(duration: 0.45), value: centred)
        .animation(.easeInOut(duration: 0.25), value: full)
        // Nothing left to show full screen: come back.
        .onChange(of: session.shown == nil) { _, gone in if gone { workbench.exitFullScreen() } }
        .onChange(of: session.shown?.version) { _, _ in captionOpen = true }
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { StageToolbar(session: session, narrow: width < 540 || (!DeviceKind.isPad && height < 760)) }
    }

    private var title: String {
        if let t = session.shown?.title, !t.isEmpty { return t }
        if let app { return app.title.isEmpty ? String(localized: "Untitled") : app.title }
        return String(localized: "New app")
    }

    private var dock: some View {
        VStack(spacing: 8) {
            if let problem = session.problem {
                ProblemBanner(text: problem, setUp: session.needsSetup) { showSettings = true }
            }
            // The model's words beside an app on screen, folded away on request.
            if session.shown != nil, !session.answer.isEmpty, captionOpen {
                Caption(text: session.answer) { captionOpen = false }
            }
            Composer(session: session, text: $text)
                .matchedGeometryEffect(id: "composer", in: glide)
        }
        .frame(maxWidth: 760)
        .padding(.horizontal, wide ? 24 : 12)
        .padding(.bottom, 8)
        .frame(maxWidth: .infinity)
        // On an iPad the person's avatar sits in the bottom-left corner (MainView): keep clear of it.
        .padding(.leading, wide ? 65 : 0)
    }
}

/// Restart, Rebuild and (on an iPad) Focus. On a narrow stage, Restart and
/// Rebuild share one menu so nothing falls into the bar's overflow.
private struct StageToolbar: ToolbarContent {
    @Environment(Workbench.self) private var workbench
    @Environment(AppModel.self) private var model
    @Environment(\.wideStage) private var wide
    let session: StageSession
    let narrow: Bool

    /// The saved app on screen, for the library's actions.
    private var savedApp: AppSummary? { session.shown?.appID.flatMap { workbench.summary($0) } }

    var body: some ToolbarContent {
        if wide {
            // The library, over the stage (as the desktop's My apps and Gallery), and the account.
            ToolbarItemGroup(placement: .topBarLeading) {
                Button { workbench.showLibrary(.all) } label: { Image(systemName: "square.grid.2x2") }
                    .accessibilityLabel("My apps")
                if !model.onDevice {
                    Button { workbench.showLibrary(.discover) } label: { Image(systemName: "globe") }
                        .accessibilityLabel("Gallery")
                    if model.config.role.createsApps {
                        Button { workbench.showGroups() } label: { Image(systemName: "person.3") }
                            .accessibilityLabel("Groups")
                    }
                }
                AccountMenu()
            }
        }
        ToolbarItemGroup(placement: .topBarTrailing) {
            if narrow && wide {
                if session.shown != nil || session.canRebuild {
                    Menu {
                        Button { session.restart() } label: { Label("Restart app", systemImage: "arrow.clockwise") }
                            .disabled(session.shown == nil)
                        Button { session.rebuild() } label: { Label("Rebuild from scratch", systemImage: "hammer") }
                            .disabled(!session.canRebuild)
                        if let app = savedApp {
                            Divider()
                            AppMenuItems(app: app, session: session)
                        }
                    } label: { Image(systemName: "ellipsis") }
                    .accessibilityLabel("Stage actions")
                }
            } else {
                if session.shown != nil {
                    Button { session.restart() } label: { Image(systemName: "arrow.clockwise") }
                        .accessibilityLabel("Restart app")
                }
                if session.canRebuild {
                    Button { session.rebuild() } label: { Image(systemName: "hammer") }
                        .accessibilityLabel("Rebuild from scratch")
                }
                if let app = savedApp {
                    // The Share menu on the bar (the desktop's): as a file, public, on the web, to a person.
                    if wide {
                        Menu { ShareMenuItems(app: app) } label: { Image(systemName: "square.and.arrow.up") }
                            .accessibilityLabel("Share this app")
                    }
                    Menu { AppMenuItems(app: app, session: session) } label: { Image(systemName: "ellipsis") }
                        .accessibilityLabel("App actions")
                }
            }
            if wide {
                Menu {
                    SaveLayoutButton(session: session)
                    Button { workbench.showLayouts = true } label: { Label("Layouts…", systemImage: "square.grid.3x1.below.line.grid.1x2") }
                    if model.config.role.usesModel { Button { workbench.showChat = true } label: { Label("Ask a question…", systemImage: "bubble.left.and.text.bubble.right") } }
                    Divider()
                    ExportItems(session: session)
                } label: {
                    Image(systemName: "rectangle.3.group")
                }
                .accessibilityLabel("Layouts")
                // The app alone on the whole screen.
                if session.shown != nil {
                    Button {
                        withAnimation { workbench.enterFullScreen() }
                    } label: {
                        Image(systemName: "arrow.up.left.and.arrow.down.right")
                    }
                    .accessibilityLabel("Full screen")
                }
            }
            if wide {
                Button { workbench.newApp() } label: { Image(systemName: "square.and.pencil") }
                    .accessibilityLabel("New app")
            }
            if wide && session.shown != nil {
                // Close it: the stage it was on goes, and a new, empty one takes its place.
                Button { workbench.closeFront(session) } label: { Image(systemName: "xmark") }
                    .accessibilityLabel("Close app")
            }
        }
    }
}

/// What fills the stage: the app, the answer, or the greeting.
private struct StageArea: View {
    let session: StageSession
    let app: AppSummary?
    /// Reach the bottom edge of the screen (the phone's full-screen app). Docked,
    /// the app ends above the message box and the keyboard.
    var toBottomEdge = false
    /// The veil over the app was tapped away for the rest of this turn.
    @State private var peeking = false

    var body: some View {
        ZStack {
            content
                .opacity(session.browser == nil ? 1 : 0)
                .allowsHitTesting(session.browser == nil)
                .accessibilityHidden(session.browser != nil)
            // While the model works on an app: the fire over it, which fades and stops taking taps, as on
            // the desktop; a tap lifts it for the rest of the turn (the desktop's "let me see the application").
            if session.shown != nil, session.browser == nil, session.busy, !peeking, session.model.processingPictures == nil {
                FireVeil(onTap: { withAnimation { peeking = true } })
            }
            if let page = session.browser {
                BrowserPane(page: page) { withAnimation { session.closeBrowser() } }
                    .transition(.opacity)
            }
        }
        .animation(.easeInOut(duration: 0.2), value: session.browser == nil)
        .animation(.default, value: session.busy)
        // Each turn starts behind the veil again.
        .onChange(of: session.busy) { _, busy in if busy { peeking = false } }
    }

    @ViewBuilder
    private var content: some View {
        if let shown = session.shown {
            // The app, and any windows beside it (Windows.swift).
            WindowsStage(session: session, shown: shown)
                .ignoresSafeArea(.container, edges: toBottomEdge ? .bottom : [])
        } else if !session.answer.isEmpty {
            ScrollView {
                MarkdownView(text: session.answer)
                    .frame(maxWidth: 680, alignment: .leading)
                    .padding(24)
                    .frame(maxWidth: .infinity)
            }
            .defaultScrollAnchor(.bottom)
        } else if app != nil || session.busy {
            // A saved app on its way, or the model at work before its answer comes: the fire (the
            // desktop's thinking orb).
            FireView(size: 220)
        } else {
            Greeting(large: false, session: session)
        }
    }
}

/// The running app (window 0). One locked to the screen's height but taller than
/// the stage (see `Fit`) gets the height it needs, and the stage scrolls it, so
/// nothing ends up out of reach behind the message box.
struct AppFrame: View {
    @Environment(\.colorScheme) private var scheme
    let session: StageSession
    let shown: StageSession.Shown
    /// On screen (see `WidgetWebView.visible`).
    var visible = true
    /// The height the app asked for; 0 while it fits.
    @State private var need: CGFloat = 0

    var body: some View {
        let dark = scheme == .dark
        let tokens = session.model.themes.current?.tokens(dark: dark) ?? [:]
        GeometryReader { g in
            let tall = need > g.size.height + 1
            ScrollView(.vertical) {
                WidgetWebView(appID: shown.appID, html: shown.html,
                              onError: { session.widgetError($0) },
                              onLoaded: { session.attach($0) },
                              bridge: session,
                              theme: tokens,
                              dark: dark,
                              onNeedsHeight: { h in
                                  // Only ever grow: the app's layout follows its height, so
                                  // measuring again at the new height asks for no more.
                                  if h > max(need, g.size.height) + 1 { need = h }
                              },
                              peerID: session.mainPeer,
                              visible: visible,
                              generation: "\(shown.version)-\(session.reloads)")
                    .frame(height: tall ? need : g.size.height)
            }
            .scrollDisabled(!tall)
            .scrollBounceBehavior(.basedOnSize)
            // A new stage size (rotation, Split View, Focus): measure afresh.
            .onChange(of: g.size) { _, _ in need = 0 }
        }
        // The page is transparent where the app sets no background: the theme's shows,
        // with its corner picture.
        .background {
            ZStack {
                tokens["--tk-bg"].flatMap(Color.init(css:)) ?? .clear
                CornerArt()
            }
        }
    }
}

private struct Greeting: View {
    let large: Bool
    /// The stage, for the welcome tour's samples.
    var session: StageSession?
    @AppStorage("welcomed") private var welcomed = false
    var body: some View {
        VStack(spacing: 10) {
            if let note = session?.model.processingPictures {
                // Files added from here being stored (a camera raw photo or a large picture made fit):
                // the fire, in the wordmark's place, with what is going on under it.
                FireView(size: large ? 180 : 120)
                Text(note).font(.callout).foregroundStyle(.secondary)
            } else {
                // The tinker.click wordmark (BrandWordmark.swift).
                BrandWordmark()
                    .frame(maxWidth: large ? 300 : 200)
            }
            if !welcomed, let session, !session.busy {
                SampleChips(session: session) { welcomed = true }
                    .padding(.top, 18)
            }
        }
        .multilineTextAlignment(.center)
        .padding(.horizontal, 32)
        // Above the message box (iPad), only the space between them.
        .padding(.vertical, large ? 0 : 32)
    }
}

private struct ActivityBadge: View {
    let session: StageSession
    /// The chatter box under the badge (Chatter.swift).
    @State private var chatter = false

    var body: some View {
        content.onChange(of: session.busy) { _, busy in if !busy { chatter = false } }
    }

    @ViewBuilder
    private var content: some View {
        if session.busy, let activity = session.activity {
            VStack(spacing: 6) {
                Button { chatter.toggle() } label: {
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text(activity).font(.callout)
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .themedSurface(Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("activity")
                .accessibilityHint("Shows what the model is saying")
                if chatter { ChatterBox().padding(.horizontal, 16) }
            }
            .padding(.top, 8)
            .transition(.opacity.combined(with: .move(edge: .top)))
            .animation(.default, value: activity)
        }
    }
}

// MARK: immersive (phone)

private struct ImmersiveStage: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(Workbench.self) private var workbench
    let session: StageSession
    let app: AppSummary?
    @Binding var showSettings: Bool

    @State private var refining = false

    var body: some View {
        ZStack(alignment: .top) {
            StageArea(session: session, app: app, toBottomEdge: true)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                // Files added from the message box being stored: the fire over the app.
                .overlay { if let note = session.model.processingPictures { FireVeil(label: note) } }
                .animation(.default, value: session.model.processingPictures)
            HStack {
                FloatingButton(systemImage: "chevron.down", label: "Close") { dismiss() }
                Spacer()
                Menu {
                    Button { refining = true } label: { Label("Refine…", systemImage: "text.bubble") }
                    Button { session.restart() } label: { Label("Restart app", systemImage: "arrow.clockwise") }
                        .disabled(session.shown == nil)
                    Button { session.rebuild() } label: { Label("Rebuild from scratch", systemImage: "hammer") }
                        .disabled(!session.canRebuild)
                    ExportItems(session: session)
                    if let id = session.shown?.appID, let saved = workbench.summary(id) {
                        Divider()
                        AppMenuItems(app: saved, session: session)
                    }
                } label: {
                    FloatingIcon(systemImage: "ellipsis")
                }
                .accessibilityLabel("App actions")
            }
            .padding(.horizontal, 12)
            .padding(.top, 4)
        }
        .overlay(alignment: .top) {
            // While the sheet is down, work in progress still shows.
            if !refining { ActivityBadge(session: session).padding(.top, 44) }
        }
        .sheet(isPresented: $refining) {
            RefineSheet(session: session, showSettings: $showSettings)
        }
    }
}

/// Export as a Web Page… and Export to PowerPoint (the desktop's /export-answer
/// and /export-to-powerpoint).
private struct ExportItems: View {
    @Environment(AppModel.self) private var model
    let session: StageSession

    var body: some View {
        Button { session.exportAnswer() } label: { Label("Export as a Web Page…", systemImage: "safari") }
            .disabled(session.shown == nil && session.answer.isEmpty)
        if model.config.role.usesModel {
            Button { session.exportToPowerPoint() } label: { Label("Export to PowerPoint", systemImage: "rectangle.on.rectangle.angled") }
                .disabled(session.shown == nil || session.busy)
        }
    }
}

private struct FloatingButton: View {
    let systemImage: String
    /// Looked up in Localizable.xcstrings, as a Text's would be.
    let label: LocalizedStringKey
    let action: () -> Void

    var body: some View {
        Button(action: action) { FloatingIcon(systemImage: systemImage) }
            .accessibilityLabel(label)
    }
}

private struct FloatingIcon: View {
    let systemImage: String

    var body: some View {
        Image(systemName: systemImage)
            .font(.system(size: 15, weight: .semibold))
            .frame(width: 36, height: 36)
            .themedSurface(Circle())
            .contentShape(Circle())
    }
}

/// The phone's message box over a running app: small enough to keep using the
/// app, taller to read the model's answer.
private struct RefineSheet: View {
    let session: StageSession
    @Binding var showSettings: Bool
    @State private var text = ""
    @State private var detent: PresentationDetent = .medium
    /// The app's version when the current request started.
    @State private var versionAtStart: Int?
    /// The quiet offer to see the app while the work goes on is showing (the desktop's `syncPeek`).
    @State private var offeringPeek = false

    private static let small = PresentationDetent.height(140)

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if session.busy, let activity = session.activity {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text(activity).font(.callout).foregroundStyle(.secondary)
                }
            } else if let note = session.model.processingPictures {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text(note).font(.callout).foregroundStyle(.secondary)
                }
            }
            if let problem = session.problem {
                ProblemBanner(text: problem, setUp: session.needsSetup) { showSettings = true }
            }
            if !session.answer.isEmpty {
                ScrollView {
                    MarkdownView(text: session.answer)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .defaultScrollAnchor(.bottom)
            }
            Spacer(minLength: 0)
            if offeringPeek, session.busy {
                Button {
                    // The sheet steps aside for the rest of the turn; the work goes on.
                    offeringPeek = false
                    withAnimation { detent = Self.small }
                } label: {
                    Label("Continue processing but let me see the application", systemImage: "eye")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 8)
                        .themedSurface(Capsule())
                }
                .buttonStyle(.plain)
                .frame(maxWidth: .infinity)
                .transition(.opacity)
                .accessibilityIdentifier("peek")
            }
            Composer(session: session, text: $text, autofocus: true)
        }
        .padding(16)
        .animation(.easeInOut(duration: 0.6), value: offeringPeek)
        // Every 15 s of a turn over an app, the offer shows for 4 s; not once the sheet is already out of the way.
        .task(id: session.busy) {
            offeringPeek = false
            guard session.busy, session.shown != nil else { return }
            try? await Task.sleep(for: .seconds(15))
            while !Task.isCancelled {
                if detent != Self.small { offeringPeek = true }
                try? await Task.sleep(for: .seconds(4))
                offeringPeek = false
                try? await Task.sleep(for: .seconds(11))
            }
        }
        .presentationDetents([Self.small, .medium, .large], selection: $detent)
        .presentationBackgroundInteraction(.enabled(upThrough: .medium))
        .presentationDragIndicator(.visible)
        // Once a request has put something new on screen, step aside so it can be seen.
        .onChange(of: session.busy) { _, busy in
            if busy {
                versionAtStart = session.shown?.version
            } else if session.shown?.version != versionAtStart {
                withAnimation { detent = Self.small }
            }
        }
    }
}

// MARK: message box

/// The message box: send (or stop while working), with suggestions while typing
/// (Suggestions.swift: saved and public apps, earlier requests, `/like-app` names),
/// and ↑/↓ through earlier requests on a hardware keyboard.
struct Composer: View {
    @Environment(AppModel.self) private var app
    @Environment(Workbench.self) private var workbench
    @Environment(\.wideStage) private var wide
    let session: StageSession
    @Binding var text: String
    var autofocus = false

    @FocusState private var focused: Bool
    @State private var recent: [String] = []
    /// While stepping through earlier requests: which one, and what was typed before.
    @State private var historyIndex: Int?
    @State private var draft = ""
    /// The command menu opened with the ☰ button (what is in the box stays there).
    @State private var menuOpen = false
    /// The highlighted command in the typed list (↑/↓, Return, Tab).
    @State private var commandSel = 0
    /// The file picker for documents to attach.
    @State private var attaching = false
    /// The Photos picker for pictures to attach, and what was picked there.
    @State private var pickingPhotos = false
    @State private var photos: [PhotosPickerItem] = []

    /// The prompt coach's questions for what is in the box (Coach.swift).
    @State private var coach: CoachFlow?
    /// The coach has questions for it: the ✎ suggestion.
    @State private var coachHint: CoachSuggestion?
    /// Asking the prompt clarifier about what is in the box, after a pause in typing.
    @State private var clarifying: Task<Void, Never>?

    /// Public apps other people made that fit what is typed, asked of the server once typing pauses.
    @State private var publicApps: [PublicApp] = []
    @State private var publicAsked = ""
    @State private var askingPublic: Task<Void, Never>?
    /// The highlighted suggestion (↑/↓ on a keyboard); nil: none.
    @State private var suggestionSel: Int?

    private var context: CommandContext { CommandContext(model: app, workbench: workbench, session: session) }

    /// A "/" (or "\\") alone: it opens the grouped menu, as the ☰ button does.
    private var bareSlash: Bool {
        let q = text.trimmingCharacters(in: .whitespaces)
        return q == "/" || q == "\\"
    }

    /// The grouped menu shows (the desktop's command menu).
    private var showMenu: Bool { menuOpen || (bareSlash && historyIndex == nil) }

    /// The typed list: the commands whose name starts with what follows "/",
    /// until a space (then what is typed is a command with its words).
    private var commands: [SlashCommand] {
        let q = text.trimmingCharacters(in: .whitespaces)
        guard !showMenu, historyIndex == nil, q.hasPrefix("/") || q.hasPrefix("\\"), !q.contains(where: \.isWhitespace) else { return [] }
        return SlashCommands.matching(q, context)
    }

    private var suggestions: [ComposerSuggestion] {
        guard focused, historyIndex == nil, !session.busy, !showMenu, commands.isEmpty else { return [] }
        // Fewer on a phone, where the keyboard takes half the screen.
        let list = Suggestions.compute(text, apps: app.apps, publicApps: publicApps, prompts: recent, limit: wide ? 8 : 5)
        // The coach's ✎ row first, so a long history never pushes it out of sight.
        let hint = coachHint != nil && coach == nil && !app.config.coachAsks
            ? [ComposerSuggestion(kind: .coach, text: "", fill: "", score: .infinity)] : []
        return hint + list
    }

    /// The public apps that fit come from the server shortly after typing stops (your own are in `app.apps`).
    private func askPublicApps(_ value: String) {
        let q = value.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let wanted = app.onDevice || q.count < 2 || Suggestions.isCommand(q) || value.contains("\n") ? "" : q
        guard wanted != publicAsked else { return }
        askingPublic?.cancel()
        publicAsked = wanted
        guard !wanted.isEmpty else { return publicApps = [] }
        askingPublic = Task {
            try? await Task.sleep(for: .milliseconds(300))
            guard !Task.isCancelled else { return }
            var query = PublicQuery()
            query.q = wanted
            query.hideMine = true
            do {
                let page = try await app.call { try await $0.publicPage(query, limit: 20) }
                if publicAsked == wanted { publicApps = page.apps }
            } catch {
                if publicAsked == wanted { publicAsked = "" } // offline: ask again at the next key
            }
        }
    }

    /// The coach has something to ask about the first request in the box.
    private func updateHint(_ text: String) {
        let on = app.config.coach && app.config.role.usesModel && coach == nil && session.shown == nil && session.prompts.isEmpty
        coachHint = on ? CoachFlow.match(text, clarifier: app.clarifier, privately: app.forClarifier) : nil
        // The server's prompt clarifier may see it differently: ask it once typing pauses, and
        // show its view if the box still holds the same. The send gate then uses its answer too.
        clarifying?.cancel()
        guard on, let clarifier = app.clarifier else { return }
        clarifying = Task {
            try? await Task.sleep(for: .milliseconds(300))
            guard !Task.isCancelled else { return }
            await CoachFlow.ask(text, clarifier: clarifier, privately: app.forClarifier)
            guard !Task.isCancelled, self.text == text, coach == nil else { return }
            coachHint = CoachFlow.match(text, clarifier: clarifier, privately: app.forClarifier)
        }
    }

    /// A choice was picked: the box holds the request with its sentences.
    private func coachPick(_ q: CoachQuestion, _ o: CoachChoice) {
        guard var flow = coach else { return }
        flow.toggle(q, o)
        let composed = flow.composed
        flow.text = composed
        coach = flow
        text = composed
    }

    /// Send what the box holds, past the coach (Send, Do it anyway).
    private func coachSend(anyway: Bool) {
        guard let flow = coach else { return }
        if !anyway, !flow.complete {
            coach?.tried = true
            app.show(String(localized: "Answer the questions above, or press Do it anyway."))
            return
        }
        coach = nil
        submit(pastCoach: true)
    }

    var body: some View {
        VStack(spacing: 6) {
            if showMenu {
                // The grouped menu: Most useful and Working first (SlashCommands.menu). From the ☰ button
                // on a wide stage, the panel of files and apps comes beside it, as on the desktop.
                HStack(alignment: .top, spacing: 8) {
                if wide && menuOpen {
                    PanelMenu(session: session) { command in
                        menuOpen = false
                        if let command { _ = SlashCommands.handle("/" + command, context) }
                    }
                }
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(SlashCommands.menu(context), id: \.id) { section in
                            Text(section.title)
                                .font(.caption.weight(.semibold))
                                .textCase(.uppercase)
                                .foregroundStyle(.secondary)
                                .padding(.horizontal, 14)
                                .padding(.top, 10)
                                .padding(.bottom, 2)
                            ForEach(section.commands) { c in commandButton(c, selected: false) }
                        }
                    }
                    .padding(.vertical, 4)
                }
                .frame(maxHeight: wide ? 420 : 300)
                .themedSurface(RoundedRectangle(cornerRadius: 14))
                .accessibilityIdentifier("command-menu")
                }
            } else if !commands.isEmpty {
                // Six at a time, as on the desktop; the rest scroll.
                ScrollViewReader { scroll in
                    ScrollView {
                        LazyVStack(spacing: 0) {
                            ForEach(Array(commands.enumerated()), id: \.element.id) { i, c in
                                commandButton(c, selected: i == commandSel).id(c.name)
                            }
                        }
                        .padding(.vertical, 4)
                    }
                    .onChange(of: commandSel) { _, i in
                        if i < commands.count { scroll.scrollTo(commands[i].name) }
                    }
                }
                .frame(maxHeight: CGFloat(min(commands.count, 6)) * 52 + 8)
                .themedSurface(RoundedRectangle(cornerRadius: 14))
                .accessibilityIdentifier("command-list")
            } else if !suggestions.isEmpty {
                VStack(spacing: 0) {
                    ForEach(Array(suggestions.enumerated()), id: \.element.id) { i, s in
                        Button { pick(s) } label: { row(s, selected: i == suggestionSel) }
                            .buttonStyle(.plain)
                            .hoverEffect()
                            .accessibilityIdentifier("suggestion-\(s.id)")
                    }
                }
                .padding(.vertical, 4)
                .themedSurface(RoundedRectangle(cornerRadius: 14))
            }
            DesignAsk(session: session)
            if let flow = coach, flow.ask {
                CoachStrip(flow: flow, pick: coachPick, send: { coachSend(anyway: false) }, sendAnyway: { coachSend(anyway: true) },
                           close: { coach = nil })
            }
            AttachmentChips(session: session)
            HStack(alignment: .bottom, spacing: 8) {
                // The commands, as on the desktop: the same list as typing "/".
                Button { openCommands() } label: {
                    Image(systemName: "line.3.horizontal")
                        .font(.system(size: 17, weight: .medium))
                        .foregroundStyle(.secondary)
                        .frame(width: 32, height: 40)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(.leading, 8)
                .accessibilityLabel("Commands")
                // Pictures, and Word, text and code files, go to the model with the next request.
                Menu {
                    Button { pickingPhotos = true } label: { Label("Photos", systemImage: "photo.on.rectangle") }
                    Button { attaching = true } label: { Label("Files", systemImage: "folder") }
                    if UIPasteboard.general.hasImages {
                        Button { Task { await session.pastePictures() } } label: { Label("Paste Picture", systemImage: "doc.on.clipboard") }
                    }
                } label: {
                    Image(systemName: "paperclip")
                        .font(.system(size: 17, weight: .medium))
                        .foregroundStyle(.secondary)
                        .frame(width: 28, height: 40)
                        .contentShape(Rectangle())
                }
                .menuStyle(.button)
                .buttonStyle(.plain)
                .accessibilityLabel("Attach files")
                .accessibilityIdentifier("attach")
                TextField(session.shown == nil ? "Make something new today…" : session.locked ? "This app is locked. Choose Edit in its menu to change it." : "Ask for a change…", text: $text, axis: .vertical)
                    .lineLimit(1...6)
                    .focused($focused)
                    .accessibilityIdentifier("composer")
                    .padding(.vertical, 10)
                    .onKeyPress(.return, phases: .down) { press in
                        // A hardware keyboard sends with Return; Shift+Return adds a line.
                        if press.modifiers.contains(.shift) { return .ignored }
                        // The typed list: Return runs the highlighted command; a bare "/" runs nothing.
                        if !commands.isEmpty {
                            run(commands[min(commandSel, commands.count - 1)])
                            return .handled
                        }
                        // A highlighted suggestion is taken; otherwise what is typed goes.
                        let list = suggestions
                        if let i = suggestionSel, i < list.count {
                            pick(list[i])
                            return .handled
                        }
                        if bareSlash { return .handled }
                        submit()
                        return .handled
                    }
                    .onKeyPress(.upArrow) { !commands.isEmpty ? moveSel(-1) : !suggestions.isEmpty ? moveSuggestion(-1) : step(1) }
                    .onKeyPress(.downArrow) { !commands.isEmpty ? moveSel(1) : !suggestions.isEmpty ? moveSuggestion(1) : step(-1) }
                    .onKeyPress(.tab) {
                        // Tab completes the highlighted command's name, or puts the highlighted
                        // (else the first) suggestion in the box to edit.
                        if !commands.isEmpty {
                            text = SlashCommands.shownName(commands[min(commandSel, commands.count - 1)])
                            return .handled
                        }
                        let list = suggestions
                        guard !list.isEmpty else { return .ignored }
                        fill(list[min(suggestionSel ?? 0, list.count - 1)])
                        return .handled
                    }
                    .onKeyPress(.escape) {
                        if menuOpen {
                            menuOpen = false
                            return .handled
                        }
                        guard bareSlash || !commands.isEmpty else { return .ignored }
                        text = ""
                        return .handled
                    }
                    .onChange(of: text) { old, new in
                        if let i = historyIndex, i < recent.count, new != recent[i] { historyIndex = nil }
                        if old != new {
                            commandSel = 0
                            suggestionSel = nil
                        }
                        askPublicApps(historyIndex == nil ? new : "")
                        // Typing takes over from the coach's questions.
                        if let c = coach, new != c.text { coach = nil }
                        updateHint(new)
                    }
                Button {
                    session.busy ? session.stop() : submit()
                } label: {
                    Image(systemName: session.busy ? "stop.circle.fill" : "arrow.up.circle.fill")
                        .font(.system(size: 30))
                        .symbolRenderingMode(.hierarchical)
                }
                .disabled(!session.busy && text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                .accessibilityLabel(session.busy ? "Stop" : "Send")
                .padding(.trailing, 6)
                .padding(.bottom, 4)
            }
            .themedSurface(RoundedRectangle(cornerRadius: 22))
            if let flow = coach, !flow.ask {
                CoachStrip(flow: flow, pick: coachPick, send: {}, sendAnyway: {}, close: { coach = nil })
            }
        }
        .sheet(isPresented: Binding(get: { session.choices != nil }, set: { _ in })) {
            ChoiceSheet(session: session)
        }
        .sheet(isPresented: Binding(get: { session.toolReview != nil }, set: { _ in })) {
            if let review = session.toolReview { ToolReviewSheet(session: session, review: review) }
        }
        .sheet(isPresented: Binding(get: { session.partReview != nil }, set: { _ in })) {
            if let parts = session.partReview { PartReviewSheet(session: session, parts: parts) }
        }
        .fileImporter(isPresented: $attaching, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            if case .success(let urls) = result { Task { await session.attachFiles(urls) } }
        }
        .photosPicker(isPresented: $pickingPhotos, selection: $photos, maxSelectionCount: Pictures.max, matching: .images)
        .onChange(of: photos) { _, picked in
            guard !picked.isEmpty else { return }
            photos = []
            Task {
                var loaded: [(data: Data, name: String)] = []
                for item in picked {
                    guard let data = try? await item.loadTransferable(type: Data.self) else { continue }
                    // Named by its type; a second one becomes "photo (2).jpg" (attachPicture).
                    loaded.append((data, "photo." + (item.supportedContentTypes.first?.preferredFilenameExtension ?? "jpg")))
                }
                if loaded.count < picked.count { app.show(String(localized: "Some photos could not be read.")) }
                await session.attachPhotos(loaded)
            }
        }
        .dropDestination(for: URL.self) { urls, _ in
            guard !urls.isEmpty else { return false }
            Task { await session.attachFiles(urls) }
            return true
        }
        .onChange(of: session.focusRequests) { _, _ in focused = true }
        // An earlier request picked in /prompts-show.
        .onChange(of: session.draft) { _, new in
            guard let new else { return }
            text = new
            session.draft = nil
            focused = true
        }
        .task {
            // Text put there before the box was on screen (Share > Make this app interactive).
            if let new = session.draft {
                text = new
                session.draft = nil
                focused = true
            }
            if autofocus { focused = true }
            recent = (try? await app.call { try await $0.recentPrompts(limit: 50) }) ?? []
        }
    }

    private func row(_ s: ComposerSuggestion, selected: Bool) -> some View {
        HStack(spacing: 10) {
            switch s.kind {
            case .coach:
                Image(systemName: "pencil").foregroundStyle(.tint)
                Text("Make this request better…").foregroundStyle(.tint).lineLimit(1)
                Text("a few questions").font(.caption).foregroundStyle(.secondary)
            default:
                Image(systemName: icon(s)).foregroundStyle(.secondary).frame(width: 20)
                Text(Suggestions.highlighted(s.text, s.words)).lineLimit(1)
                if let tag = tag(s) {
                    Text(tag).font(.caption).foregroundStyle(.secondary).lineLimit(1).layoutPriority(1)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .background(selected ? Color.accentColor.opacity(0.12) : .clear)
        .contentShape(Rectangle())
    }

    private func icon(_ s: ComposerSuggestion) -> String {
        switch s.kind {
        case .publicApp: "globe"
        case .apps: "square.stack"
        case .app, .like: "square.grid.2x2"
        case .prompt: "arrow.counterclockwise"
        case .coach: "pencil"
        }
    }

    /// What kind of app a row is (an earlier request has none).
    private func tag(_ s: ComposerSuggestion) -> String? {
        switch s.kind {
        case .app: String(localized: "App")
        case .apps(let n): String(localized: "\(n) apps")
        case .publicApp(let p): p.ownerName.isEmpty ? String(localized: "Public") : String(localized: "Public, by \(p.ownerName)")
        default: nil
        }
    }

    /// A tap or Return: apps open (a public one as a copy in your library), an earlier request
    /// is sent again, several apps of one name ask which, ✎ opens the coach.
    private func pick(_ s: ComposerSuggestion) {
        suggestionSel = nil
        switch s.kind {
        case .like:
            text = Suggestions.fillLike(text, name: s.text)
        case .app(let a):
            text = ""
            focused = false
            workbench.open(a)
        case .publicApp(let p):
            guard !session.busy else { return app.show(String(localized: "Still working on the last request.")) }
            text = ""
            focused = false
            workbench.open(p)
        case .apps, .prompt:
            text = s.fill
            submit()
        case .coach:
            guard let s = coachHint else { return }
            var flow = CoachFlow(s, request: text, text: text, ask: false)
            let composed = flow.composed
            flow.text = composed
            coach = flow
            coachHint = nil
            text = composed
        }
    }

    /// Tab: the suggestion goes in the box to edit (the request that made an app, for an app).
    private func fill(_ s: ComposerSuggestion) {
        switch s.kind {
        case .coach, .like: pick(s)
        default:
            suggestionSel = nil
            text = s.fill
        }
    }

    /// ↓ (1) and ↑ (-1) through the suggestions; past either end, none is highlighted.
    private func moveSuggestion(_ by: Int) -> KeyPress.Result {
        let n = suggestions.count
        guard n > 0 else { return .ignored }
        let pos = (suggestionSel ?? -1) + by
        suggestionSel = pos < -1 ? n - 1 : pos >= n || pos == -1 ? nil : pos
        return .handled
    }

    /// ↑ (1) goes back through earlier requests, ↓ (-1) forward; past the newest
    /// is what was being typed.
    private func step(_ by: Int) -> KeyPress.Result {
        guard !recent.isEmpty, historyIndex != nil || text.isEmpty || by == 1 && !text.contains("\n") else { return .ignored }
        if historyIndex == nil {
            guard by == 1 else { return .ignored }
            draft = text
        }
        let next = (historyIndex ?? -1) + by
        if next < 0 {
            historyIndex = nil
            text = draft
        } else if next < recent.count {
            historyIndex = next
            text = recent[next]
        }
        return .handled
    }

    private func commandButton(_ c: SlashCommand, selected: Bool) -> some View {
        Button { run(c) } label: {
            CommandRow(command: c)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 14)
                .padding(.vertical, 7)
                .background(selected ? Color.accentColor.opacity(0.12) : .clear)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .hoverEffect()
        .accessibilityIdentifier("command-\(c.name)")
    }

    private func moveSel(_ by: Int) -> KeyPress.Result {
        let n = commands.count
        guard n > 0 else { return .ignored }
        commandSel = (commandSel + by + n) % n
        return .handled
    }

    /// The ☰ button: the grouped menu, over what is being written (which stays);
    /// pressed again, it goes.
    private func openCommands() {
        historyIndex = nil
        if showMenu {
            menuOpen = false
            if bareSlash { text = "" }
        } else {
            menuOpen = true
        }
    }

    /// A command picked from a list runs at once, as on the desktop (one that takes
    /// words runs without them). From the ☰ menu, what was being written stays.
    private func run(_ c: SlashCommand) {
        let keep = menuOpen && !bareSlash ? text : ""
        menuOpen = false
        text = keep
        if !wide { focused = false }
        _ = SlashCommands.handle(c.name, context)
    }

    private func submit(pastCoach: Bool = false) {
        let t = text
        guard !t.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        // With the coach asking first, a short first request opens its questions instead of going
        // (flags such as /r and /w are left alone, as the sentences would follow them).
        if !pastCoach, !session.busy, app.config.coach, app.config.coachAsks, app.config.role.usesModel,
           session.shown == nil, session.prompts.isEmpty,
           t.range(of: #"(^|\s)[/\\][\w-]"#, options: .regularExpression) == nil {
            if let flow = coach, flow.ask {
                coachSend(anyway: false)
                return
            }
            if let s = CoachFlow.match(t, clarifier: app.clarifier, privately: app.forClarifier) {
                var flow = CoachFlow(s, request: t, text: t, ask: true)
                let composed = flow.composed
                flow.text = composed
                coach = flow
                text = composed
                return
            }
        }
        // A slash command (they run while a request is in progress, too).
        if SlashCommands.handle(t, context) {
            text = ""
            historyIndex = nil
            if !wide { focused = false }
            return
        }
        guard !session.busy else { return }
        text = ""
        historyIndex = nil
        recent.removeAll { $0 == t }
        recent.insert(t, at: 0)
        // On a phone the keyboard covers half the screen: put it away to show the result.
        if !wide { focused = false }
        session.send(t)
    }
}

/// Saved apps that may be what was asked for.
private struct ChoiceSheet: View {
    let session: StageSession

    var body: some View {
        NavigationStack {
            List {
 Group {
                Section {
                    ForEach(Array((session.choices ?? []).enumerated()), id: \.element.id) { n, choice in
                        Button { session.choose(choice) } label: {
                            HStack(alignment: .firstTextBaseline, spacing: 12) {
                                Text("\(n + 1)").font(.headline.monospacedDigit()).foregroundStyle(.secondary)
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(choice.app.title.isEmpty ? "Untitled" : choice.app.title)
                                        .font(.headline).foregroundStyle(.primary)
                                    Text(choice.app.prompt).font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
                                }
                            }
                        }
                        .keyboardShortcut(KeyEquivalent(Character("\(min(n + 1, 9))")), modifiers: [])
                    }
                } footer: {
                    Text(session.choosingLike ? "Several saved apps fit that name." : "These saved apps may already do what you asked.")
                }
                Section {
                    Button { session.choose(nil) } label: {
                        if session.choosingLike { Label("Cancel", systemImage: "xmark") } else { Label("Create a new one", systemImage: "plus") }
                    }
                    .keyboardShortcut("n", modifiers: [])
                }
            }
 .themedRows()
}
.themedScreen()
            .navigationTitle(session.choosingLike ? "Which app?" : "Open a saved app?")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { session.stop() } }
            }
        }
        .presentationDetents([.medium, .large])
        .interactiveDismissDisabled()
    }
}

/// What the prompt clarifier said of a tool or a part, for the reviews: its chance that the
/// request needs it, when it was asked, and what was decided ("Clarifier: 82% · Needed").
private func saidText(_ said: ClarifierSaid?) -> String? {
    guard let said else { return nil }
    let note: String? = switch said.note {
    case "needed": String(localized: "Needed")
    case "not_needed": String(localized: "Not needed")
    case "silent": String(localized: "The clarifier did not say")
    case "unanswered": String(localized: "No answer from the clarifier")
    case "used": String(localized: "Already used in this conversation")
    case "kept": String(localized: "Asked for, or needed by the app on screen")
    case "always": String(localized: "Always included")
    case "shows": String(localized: "Shows the app")
    case "other_shows": String(localized: "The other tool shows the app")
    case "inside": String(localized: "Inside a part that is left out")
    case "windows": String(localized: "Only with more than one window")
    case "no_tools": String(localized: "None of its tools is offered")
    case "guide": String(localized: "The guide to the tool that shows the app")
    default: nil
    }
    guard let p = said.p else { return note }
    let chance = "\(String(localized: "Clarifier")): \(Int((p * 100).rounded()))%"
    return note.map { "\(chance) · \($0)" } ?? chance
}

/// The `/model-tools` review: the tools the prompt clarifier picked for this request, on, above
/// those it left out, off, each with what the clarifier said of it. Continue asks the model with the
/// tools that are on; Stop ends the request.
private struct ToolReviewSheet: View {
    let session: StageSession
    let review: StageSession.ToolReview
    @State private var on: Set<String>
    private let about: [String: String]
    /// The tools that show an app, together at the top: exactly one of them stays on.
    private let shows: [String]
    private let selected: [String]
    private let unselected: [String]

    init(session: StageSession, review: StageSession.ToolReview) {
        self.session = session
        self.review = review
        _on = State(initialValue: Set(review.selected))
        let all = review.selected + review.unselected
        shows = StageSession.showApp.filter { all.contains($0) }
        selected = review.selected.filter { !StageSession.showApp.contains($0) }
        unselected = review.unselected.filter { !StageSession.showApp.contains($0) }
        about = Dictionary(modelToolInfos(names: review.selected + review.unselected).map { ($0.name, $0.description) },
                           uniquingKeysWith: { a, _ in a })
    }

    var body: some View {
        NavigationStack {
            List {
                Group {
                    if !shows.isEmpty {
                        Section {
                            ForEach(shows, id: \.self) { name in
                                row(name, Binding(get: { on.contains(name) }, set: { v in
                                    // Never both and never neither: the other one takes the opposite state.
                                    guard let other = shows.first(where: { $0 != name }) else { return }
                                    if v { on.insert(name); on.remove(other) } else { on.remove(name); on.insert(other) }
                                }))
                            }
                        } header: {
                            Text("Shows the app (one of the two)")
                        }
                    }
                    Section {
                        rows(selected)
                    } header: {
                        Text("Selected by the clarifier")
                    } footer: {
                        Text("The prompt clarifier picked the tools at the top for this request. Turn any tool on or off, then continue. This only changes this request.")
                    }
                    Section {
                        if unselected.isEmpty { Text("None.").foregroundStyle(.secondary) }
                        rows(unselected)
                    } header: {
                        Text("Not selected")
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .navigationTitle("Tools for this request")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Stop") { session.stop() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Continue") { session.answerToolReview(Array(on)) }
                        .keyboardShortcut(.defaultAction)
                        .accessibilityIdentifier("tool-review-continue")
                }
            }
        }
        .presentationDetents([.medium, .large])
        .interactiveDismissDisabled()
    }

    private func rows(_ names: [String]) -> some View {
        ForEach(names, id: \.self) { name in
            row(name, Binding(get: { on.contains(name) }, set: { v in
                if v { on.insert(name) } else { on.remove(name) }
            }))
        }
    }

    private func row(_ name: String, _ isOn: Binding<Bool>) -> some View {
        Toggle(isOn: isOn) {
            VStack(alignment: .leading, spacing: 2) {
                Text(name).font(.body.monospaced())
                if let text = about[name], !text.isEmpty {
                    Text(text).font(.caption).foregroundStyle(.secondary).lineLimit(3)
                }
                if let said = saidText(review.said[name]) {
                    Text(said).font(.caption2).foregroundStyle(.secondary).monospacedDigit()
                }
            }
        }
    }
}

/// The `/prompt-select-system` review: the parts of the prompt the prompt clarifier picked for
/// this request, on, above those it left out, off, each with what the clarifier said of it; a part
/// inside another is named after it.
/// Continue sends the parts that are on; Stop ends the request.
private struct PartReviewSheet: View {
    let session: StageSession
    /// A part with its name ("Games › Scores").
    private struct Named: Identifiable {
        let part: PromptPartChoice
        let name: String
        var id: UInt32 { part.index }
    }
    private let named: [Named]
    @State private var on: Set<UInt32>

    init(session: StageSession, parts: [PromptPartChoice]) {
        self.session = session
        var path: [PromptPartChoice] = []
        var named: [Named] = []
        for p in parts {
            while let last = path.last, last.level >= p.level { path.removeLast() }
            named.append(Named(part: p, name: (path.map { $0.title } + [p.title]).joined(separator: " › ")))
            path.append(p)
        }
        self.named = named
        _on = State(initialValue: Set(parts.filter { $0.selected }.map { $0.index }))
    }

    var body: some View {
        NavigationStack {
            List {
                Group {
                    Section {
                        rows(named.filter { $0.part.selected })
                    } header: {
                        Text("Selected by the clarifier")
                    } footer: {
                        Text("The prompt clarifier picked the parts at the top for this request. Turn any part on or off, then continue. A part inside one that is off is left out with it. This only changes this request.")
                    }
                    Section {
                        let left = named.filter { !$0.part.selected }
                        if left.isEmpty { Text("None.").foregroundStyle(.secondary) }
                        rows(left)
                    } header: {
                        Text("Not selected")
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .navigationTitle("Prompt parts for this request")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Stop") { session.stop() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Continue") { session.answerPartReview(named.map { $0.id }.filter { on.contains($0) }) }
                        .keyboardShortcut(.defaultAction)
                        .accessibilityIdentifier("part-review-continue")
                }
            }
        }
        .presentationDetents([.medium, .large])
        .interactiveDismissDisabled()
    }

    private func rows(_ items: [Named]) -> some View {
        ForEach(items) { item in
            Toggle(isOn: Binding(get: { on.contains(item.part.index) }, set: { v in
                if v { on.insert(item.part.index) } else { on.remove(item.part.index) }
            })) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(item.name)
                    if let said = saidText(item.part.said) {
                        Text(said).font(.caption2).foregroundStyle(.secondary).monospacedDigit()
                    }
                }
            }
        }
    }
}

/// The model's words beside the app on screen.
private struct Caption: View {
    let text: String
    let close: () -> Void
    @State private var expanded = false

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Group {
                if expanded {
                    ScrollView { MarkdownView(text: text).frame(maxWidth: .infinity, alignment: .leading) }
                        .frame(maxHeight: 280)
                } else {
                    Markdown(text: text).lineLimit(3)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
            .onTapGesture { withAnimation { expanded.toggle() } }
            Button(action: close) { Image(systemName: "xmark").font(.footnote.weight(.semibold)) }
                .buttonStyle(.borderless)
                .foregroundStyle(.secondary)
                .accessibilityLabel("Hide")
        }
        .font(.callout)
        .padding(12)
        .themedSurface(RoundedRectangle(cornerRadius: 14))
    }
}

private struct ProblemBanner: View {
    let text: String
    let setUp: Bool
    let openSettings: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
            Text(text).font(.callout).frame(maxWidth: .infinity, alignment: .leading)
            if setUp {
                Button("Model settings", action: openSettings).buttonStyle(.bordered).controlSize(.small)
            }
        }
        .padding(12)
        .themedSurface(RoundedRectangle(cornerRadius: 14))
    }
}

/// What waits in the inbox, counted on the top-right of the person's picture (Avatar.swift
/// `AvatarCorner`), as on the desktop (the `#inbox-dot` of `ui/js/inbox-watch.js`); a tap opens
/// the inbox. Nothing when nothing waits.
struct InboxBadge: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.palette) private var palette

    var body: some View {
        let n = model.inboxWaiting
        if n > 0 {
            Button { workbench.sharing = .inbox } label: {
                Text(n > 99 ? "99+" : "\(n)")
                    .font(.caption2.weight(.bold).monospacedDigit())
                    .foregroundStyle(palette?.accentFg ?? .white)
                    .padding(.horizontal, 5)
                    .frame(minWidth: 20, minHeight: 20)
                    .background(Capsule().fill(palette?.accent ?? .accentColor))
                    .overlay(Capsule().stroke(palette?.surface ?? Color(.systemBackground), lineWidth: 2))
            }
            .buttonStyle(.plain)
            // Over the circle's edge.
            .offset(x: 9, y: -7)
            .transition(.scale.combined(with: .opacity))
            .accessibilityLabel(String(localized: "Inbox: \(n) waiting"))
            .accessibilityIdentifier("inbox-badge")
        }
    }
}
