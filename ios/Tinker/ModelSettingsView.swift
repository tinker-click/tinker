import SwiftUI
import UniformTypeIdentifiers

/// Settings: the model (the desktop's `/model-login`, `/model`, `/effort`), the theme
/// (`/theme`), the library and auto-fix switches (`/settings`, `/auto-fix`), the
/// system prompt (`/prompt-select-system`), the statistics (`/stats`), the
/// welcome tour (`/welcome`), and what is running (`/status`).
struct ModelSettingsView: View {
    @AppStorage("errorReports") private var errorReports = true
    @State private var exporting = false
    @State private var inboxMinutes = InboxWatch.minutes
    @State private var importing = false
    @State private var sendingFeedback = false
    @AppStorage("rail") private var rail = true
    @AppStorage(Tone.key) private var tone = Tone.current
    @AppStorage(Motion.key) private var motion = Motion.system
    @Environment(AppModel.self) private var app
    @Environment(Workbench.self) private var workbench
    @Environment(\.dismiss) private var dismiss

    @State private var key = ""
    @State private var baseURL = ""
    @State private var modelID = ""
    @State private var models: [ModelInfo] = []
    @State private var loadingModels = false
    @State private var modelsError: String?
    /// The context window of the model in `modelID`, as typed; empty: the usual one.
    @State private var windowText = ""
    @State private var windowError = false
    /// The screens open on top of the form (a slash command can open one).
    @State private var path: [SettingsPage] = []
    /// The fields were filled from the settings (`loadFields`), on first showing.
    @State private var loaded = false

    private var config: ModelConfig { app.config }

    var body: some View {
        @Bindable var config = config
        NavigationStack(path: $path) {
            Form {
                Group {
                if config.waitsForConfirmation {
                    Section {
                        Label(String(localized: String.LocalizationValue(ModelConfig.unconfirmed)), systemImage: "envelope.badge")
                    }
                }
                if config.role.picksProvider {
                    providerSection(config)
                    if config.role.changesModel {
                        Section {
                            NavigationLink(value: SettingsPage.classification) {
                                LabeledContent("Classification login", value: config.ownClarifierLogin?.name ?? String(localized: "None"))
                            }
                        } footer: {
                            Text("The model that reads each request first (/classification-login). Without one, the server's is used.")
                        }
                    }
                } else {
                    Section {
                        LabeledContent("Model", value: config.serverModelSummary ?? "None")
                    } footer: {
                        Text("Your account has no access to the model.")
                    }
                }

                // Not on the server's login: it sets the effort (the desktop's `canPickEffort`).
                if config.role.picksProvider && config.activeServerLogin == nil {
                    Section {
                        Picker("Effort", selection: $config.effort) {
                            ForEach(config.efforts, id: \.self) { Text($0.capitalized).tag($0) }
                        }
                    } footer: {
                        Text("How hard Claude models think before answering. Higher is slower and costs more.")
                    }
                }

                Section {
                    NavigationLink {
                        ThemePicker()
                    } label: {
                        LabeledContent("Theme", value: app.themes.current?.name ?? "")
                    }
                    // The interface language is iOS's per-app setting (the desktop's /language).
                    Button {
                        if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                    } label: {
                        LabeledContent("Language", value: Locale.current.localizedString(
                            forIdentifier: Bundle.main.preferredLocalizations.first ?? "en") ?? "")
                    }
                    // Sie / du, usted / tú, u / je, você / tu: the desktop's variants of de, es, nl and pt (Tone.swift).
                    if Tone.available {
                        Picker("Form of address", selection: $tone) {
                            Text("Informal").tag(Tone.informal)
                            Text("Formal").tag(Tone.formal)
                        }
                    }
                    Picker("Reduce motion", selection: $motion) {
                        ForEach(Motion.allCases, id: \.self) { Text($0.label).tag($0) }
                    }
                } header: {
                    Text("Appearance")
                } footer: {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Turn off animations, which helps on slower devices. System follows your system's setting.")
                        if Tone.available {
                            Text("Formal or informal wording, also in the model’s answers. It applies to new screens; reopen the app for the rest.")
                        }
                    }
                }

                Section {
                    Toggle("Reuse saved apps", isOn: $config.reuseApps)
                    Toggle("Fix app errors automatically", isOn: $config.autoFix)
                    if DeviceKind.largeScreen {
                        // The desktop's multitasking (/mode): the other open apps in a rail.
                        Toggle("Show other open apps beside the stage", isOn: $rail)
                    }
                } footer: {
                    Text("Reuse: a request first looks for an app you already have. Auto-fix: when an app reports an error, the model repairs it (up to \(StageSession.maxAutoFixes) times in a row).")
                }

                // Only a server has other people to send you apps (InboxWatch.swift).
                if !app.onDevice {
                    Section {
                        Stepper(value: $inboxMinutes, in: InboxWatch.minMinutes...InboxWatch.maxMinutes) {
                            LabeledContent("Check the inbox every (minutes)", value: "\(inboxMinutes)")
                        }
                        .onChange(of: inboxMinutes) { _, n in
                            InboxWatch.minutes = n
                            InboxWatcher.shared.sync(app, restart: true)
                        }
                    } footer: {
                        Text("How often to look for apps people sent you, with a notification when one arrives. At least 3 minutes.")
                    }
                }

                if config.role.usesModel {
                    Section {
                        Toggle("Questions for short requests", isOn: $config.coach)
                        Toggle("Ask before sending", isOn: $config.coachAsks)
                            .disabled(!config.coach)
                    } footer: {
                        Text("The prompt coach (/coach): for a short first request, a few questions that make it better. With Ask before sending, they show as buttons above the message box and the request goes once they are answered; otherwise they are a suggestion while you type.")
                    }
                }

                if config.role.usesModel {
                    Section {
                        Stepper(value: $config.webImageKB, in: ModelConfig.webImageKBRange.min...ModelConfig.webImageKBRange.max, step: 5) {
                            LabeledContent("Largest web picture for the assistant (KB)", value: "\(config.webImageKB)")
                        }
                        .accessibilityIdentifier("web-image-kb")
                        Toggle("Leave app pictures out of the context", isOn: $config.stubAppImages)
                            .accessibilityIdentifier("stub-app-images")
                    } header: {
                        Text("Pictures")
                    } footer: {
                        // The desktop's two descriptions (settings.web_image_kb.desc, settings.stub_images.desc).
                        Text("Pictures the assistant fetches from the web are scaled down to fit this size before they go into its context. Smaller uses less of it; at most 150 KB.")
                            + Text(verbatim: "\n\n")
                            + Text("Pictures written into an app's code go to the assistant as short placeholders and are put back when the app is shown, so large apps use far less of its context. The assistant cannot see these pictures either way.")
                    }
                }

                if config.role.usesModel {
                    Section {
                        // Scholar as the default prompt, or Compact when off (see the system prompts).
                        Toggle("Always add citations", isOn: Binding(
                            get: { _ = config.defaultPromptName; return config.prompts.defaultId() == "scholar" },
                            set: { on in
                                do { try config.changePrompts { try $0.setDefault(id: on ? "scholar" : "compact") } }
                                catch { app.show(describe(error)) }
                            }))
                            .accessibilityIdentifier("always-citations")
                    } footer: {
                        Text("Answer every request with the Scholar prompt, which cites its sources. When off, the Compact prompt is used.")
                    }
                }

                if config.role.changesModel {
                    Section {
                        NavigationLink {
                            SystemPromptsView()
                        } label: {
                            LabeledContent("System prompt", value: config.defaultPromptName)
                        }
                    } footer: {
                        Text("The guide the model follows when it builds apps. Keep several and pick the one to use.")
                    }
                }

                Section {
                    if config.role.usesModel {
                        Button { start { $0.showStats() } } label: {
                            Label("Usage statistics", systemImage: "chart.bar.xaxis")
                        }
                    }
                    Button {
                        Welcome.done = false
                        start { _ in }
                    } label: {
                        Label("Welcome tour", systemImage: "sparkles")
                    }
                } footer: {
                    Text("Statistics: the model draws a dashboard of how Tinker has been doing, with its own analysis. Welcome tour: sample apps you can open, even before a model is set up.")
                }

                // The desktop's Tools menu: an administrator and a power user only.
                if config.role.usesTools {
                Section {
                    NavigationLink { SharedFoldersView() } label: {
                        LabeledContent("Shared folders", value: app.folders.entries.isEmpty ? "None" : "\(app.folders.entries.count)")
                    }
                    NavigationLink { SoundFontsView() } label: {
                        LabeledContent("SoundFonts", value: SoundFontStore.shared.current.name)
                    }
                    NavigationLink { SpeechView() } label: {
                        LabeledContent("Speech recognition", value: SpeechStore.shared.current?.name ?? String(localized: "None"))
                    }
                    Button { exportLibrary() } label: {
                        Label(exporting ? "Exporting…" : "Export the whole library…", systemImage: "externaldrive.badge.checkmark")
                    }
                    .disabled(exporting)
                    Button { importing = true } label: {
                        Label("Add a library file…", systemImage: "externaldrive.badge.plus")
                    }
                } header: {
                    Text("Library")
                } footer: {
                    Text("Export: everything (apps, versions, files, statistics) as one file, to keep or move (the desktop's /export-all). Add: everything from such a file joins your library; nothing is replaced (/import-local-db).")
                }
                .fileImporter(isPresented: $importing, allowedContentTypes: [UTType(filenameExtension: "sqlite") ?? .data, .data]) { result in
                    if case .success(let url) = result { importLibrary(url) }
                }
                }

                if config.role.usesTools { DeleteAllFilesSection() }

                Section {
                    Toggle("Send error reports", isOn: app.onDevice ? .constant(false) : $errorReports)
                        .disabled(app.onDevice)
                    if config.role.usesTools {
                        NavigationLink { DebugLogView() } label: { Label("Debug log", systemImage: "ladybug") }
                    }
                } header: {
                    Text("Problems")
                } footer: {
                    Text(app.onDevice
                         ? "A library on this device sends no error reports."
                         : "Error reports go to your server so its administrator can fix what went wrong: only the error, where it happened, the app's version and the system, never your apps or data.")
                }

                Section("About") {
                    NavigationLink { MyAccountView() } label: { Label("My account", systemImage: "person.crop.circle") }
                    if !app.onDevice {
                        Button { sendingFeedback = true } label: { Label("Send feedback…", systemImage: "bubble.left.and.text.bubble.right") }
                    }
                    NavigationLink(value: SettingsPage.allowedDomains) { Label("Allowed domains", systemImage: "checkmark.shield") }
                    Link(destination: privacyNoticeURL) { Label("Privacy notice", systemImage: "hand.raised") }
                    LabeledContent("Version", value: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "")
                    LabeledContent("Engine", value: coreVersion())
                    LabeledContent("Library", value: app.onDevice ? String(localized: "On this device") : app.serverURL)
                    if let user = app.user, !app.onDevice {
                        LabeledContent("Account", value: user.email)
                        LabeledContent("Role", value: user.accountRole.rawValue.replacingOccurrences(of: "-", with: " ").capitalized)
                    }
                }
                }
                .themedRows()
            }
            .themedScreen()
            .navigationDestination(for: SettingsPage.self) { page in
                switch page {
                case .theme: ThemePicker()
                case .prompts: SystemPromptsView()
                case .folders: SharedFoldersView()
                case .soundfonts: SoundFontsView()
                case .speech: SpeechView()
                case .debug: DebugLogView()
                case .classification: ClassificationView()
                case .allowedDomains: AllowedDomainsView()
                }
            }
            .sheet(isPresented: $sendingFeedback) { FeedbackView() }
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { save(); dismiss() } }
            }
            .onAppear {
                // Once: it runs again on coming back from a page pushed on top (the Available models
                // list among them), and reloading then would drop what was picked there before Done saves it.
                if !loaded {
                    loaded = true
                    loadFields()
                }
                if let page = workbench.settingsPage {
                    path = [page]
                    workbench.settingsPage = nil
                }
            }
            .onChange(of: config.provider) { _, _ in loadFields() }
            .onChange(of: config.ownLogin) { _, _ in loadFields() }
            // The server's model login, asked again on opening (`refreshModelLogin`): when it arrives
            // only now, the fields show its provider instead of this device's.
            .onChange(of: config.serverLogin) { _, _ in loadFields() }
            .task { await app.refreshModelLogin() }
        }
    }

    private func exportLibrary() {
        exporting = true
        Task {
            await app.exportLibrary()
            exporting = false
        }
    }

    private func importLibrary(_ url: URL) {
        Task { await app.importLibrary(url) }
    }

    @ViewBuilder
    private func providerSection(_ config: ModelConfig) -> some View {
        @Bindable var config = config
        let info = config.info(config.provider)
        Section {
            // Anyone but a guest may use a provider of their own instead of the server's login.
            if config.serverLogin != nil {
                Toggle("Use my own provider", isOn: Binding(get: { config.ownLogin }, set: { on in
                    save()
                    config.useOwnProvider(on)
                }))
                .accessibilityIdentifier("own-provider")
            }
            if let summary = config.serverModelSummary {
                LabeledContent("From the server", value: summary)
            } else {
                Picker("Provider", selection: $config.provider) {
                    ForEach(config.providers, id: \.key) { Text($0.label).tag($0.key) }
                }
                if info?.needsKey == true {
                    SecureField("API key", text: $key)
                        .textContentType(.password)
                        .onSubmit(save)
                }
                TextField(info?.defaultBaseUrl.isEmpty == false ? info!.defaultBaseUrl : "https://…/v1", text: $baseURL)
                    .keyboardType(.URL)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .onSubmit(save)
            }
        } header: {
            Text("Provider")
        } footer: {
            if config.serverModelSummary != nil {
                Text("The server chooses the model for your account. Turn on Use my own provider to use a key of your own.")
            } else {
                Text(info?.defaultBaseUrl.isEmpty == false
                     ? "Leave the address empty for the provider's own. Keys stay in this device's keychain."
                     : "The address of an OpenAI-compatible endpoint, ending in /v1.")
            }
        }

        // On the server's login only an administrator picks a model it leaves open.
        if config.activeServerLogin == nil || (config.activeServerLogin?.model.isEmpty == true && config.role.changesModel) {
            Section {
                TextField("Model id", text: $modelID)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .onSubmit(save)
                if !models.isEmpty {
                    Picker("Available models", selection: $modelID) {
                        ForEach(models, id: \.id) { Text($0.name.isEmpty ? $0.id : $0.name).tag($0.id) }
                        if !modelID.isEmpty && !models.contains(where: { $0.id == modelID }) { Text(modelID).tag(modelID) }
                    }
                    .pickerStyle(.navigationLink)
                }
                Button {
                    Task { await loadModels() }
                } label: {
                    HStack {
                        Text(models.isEmpty ? "Load the model list" : "Reload the model list")
                        if loadingModels { Spacer(); ProgressView() }
                    }
                }
                .disabled(loadingModels)
                if let modelsError {
                    Text(modelsError).font(.footnote).foregroundStyle(.red)
                }
                TextField("Context window (tokens)", text: $windowText)
                    .keyboardType(.asciiCapable)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .onSubmit(save)
                if windowError {
                    Text("Type a number of tokens from 8,192 to 10,000,000 (such as 200k or 1m), or leave it empty.")
                        .font(.footnote).foregroundStyle(.red)
                }
            } header: {
                Text("Model")
            } footer: {
                Text("How much the model reads at once; longer conversations are shortened to fit. Empty: the usual figure for this model, \(usualWindow) tokens.")
            }
            .onChange(of: modelID) { _, id in
                let w = config.contextWindow(for: editing, model: id)
                windowText = w == 0 ? "" : String(w)
                windowError = false
            }
        }
    }

    /// Close Settings and do something on a new, empty stage.
    private func start(_ then: @escaping (StageSession) -> Void) {
        save()
        dismiss()
        workbench.newApp()
        then(workbench.session(for: workbench.newDestination))
    }

    /// The usual context window of the model in `modelID`, for people.
    private var usualWindow: String {
        Int(usualContextWindow(provider: editing, model: modelID)).formatted()
    }

    /// The provider the fields edit: the server's when it gives one, else the device's choice.
    private var editing: String { config.activeServerLogin?.provider ?? config.provider }

    private func loadFields() {
        key = config.apiKey(for: editing) ?? ""
        baseURL = config.baseURL(for: editing)
        modelID = config.model(for: editing)
        let w = config.contextWindow(for: editing, model: modelID)
        windowText = w == 0 ? "" : String(w)
        windowError = false
        models = []
        modelsError = nil
    }

    private func save() {
        if config.activeServerLogin == nil {
            config.setAPIKey(key, for: editing)
            config.setBaseURL(baseURL, for: editing)
        }
        config.setModel(modelID, for: editing)
        if let tokens = parseContextWindow(typed: windowText) {
            windowError = false
            if !modelID.trimmingCharacters(in: .whitespaces).isEmpty {
                config.setContextWindow(Int(tokens), for: editing, model: modelID)
            }
        } else {
            windowError = true
        }
    }

    private func loadModels() async {
        save()
        loadingModels = true
        defer { loadingModels = false }
        var settings = config.ownSettings(editing)
        if let login = config.activeServerLogin {
            settings.apiKey = login.apiKey.isEmpty ? nil : login.apiKey
            settings.baseUrl = login.baseUrl
        }
        do {
            models = try await listModels(settings: settings).sorted { $0.id < $1.id }
            modelsError = models.isEmpty ? "The provider lists no models; type an id instead." : nil
        } catch {
            modelsError = describe(error)
        }
    }
}
