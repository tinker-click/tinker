import AVFoundation
import SwiftUI

@main
struct TinkerApp: App {
    /// The windows (iPad): each has its own workspace; the library and the account are shared.
    static let windowID = "workspace"

    @State private var model = AppModel()

    init() {
        Tone.install()
        // Sound from an app's web view (tk.synth, audio elements) plays through the speaker even with the
        // ringer switch on silent, as it does in a music app; the default category would mute it.
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .default, options: [.mixWithOthers])
        // Apps people send arrive in the inbox of a server library (InboxWatch.swift).
        InboxWatch.register()
    }

    var body: some Scene {
        // A window can be opened on a saved app (Open in New Window).
        WindowGroup(id: Self.windowID, for: Int.self) { $appID in
            RootView(opening: appID)
                .themedApp()
                .environment(model)
                .task { await model.start() }
        }
        .commands { TinkerCommands() }

        // A window an app opened (`window.open`), moved out of its sheet (Browser.swift).
        WindowGroup(id: Popups.windowID, for: String.self) { $id in
            PopupScene(id: id ?? "")
                .themedApp()
                .environment(model)
        }
    }
}

struct RootView: View {
    @Environment(AppModel.self) private var model
    /// The saved app this window was opened on.
    var opening: Int?
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        content
            .motionSetting()
            // Checks of the inbox while Tinker is open; in the background iOS decides (InboxWatch.swift).
            .task(id: model.phase) { InboxWatcher.shared.sync(model) }
            .onChange(of: scenePhase) { _, phase in
                if phase == .background, model.phase == .ready { InboxWatch.scheduleRefresh() }
                // Back in Tinker: the server's model login again, which may have failed at launch or changed since.
                if phase == .active, model.phase == .ready { Task { await model.refreshModelLogin() } }
            }
    }

    @ViewBuilder private var content: some View {
        switch model.phase {
        case .loading:
            ProgressView().controlSize(.large)
        case .signedOut:
            LoginView()
        case .ready:
            MainView(model: model, opening: opening)
        }
    }
}
