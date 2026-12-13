import SwiftUI

/// What Tinker does with personal data (the tinker.click site's /privacy/ page).
let privacyNoticeURL = URL(string: "https://tinker.click/privacy/")!

struct LoginView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openURL) private var openURL

    @State private var server = ""
    @State private var email = ""
    @State private var password = ""
    /// Creating an account instead of signing in.
    @State private var registering = false
    /// The create-account card's invite code: it makes the new account a power user with model credit.
    /// Kept across a browser sign-in and a retry.
    @State private var invite = ""
    @State private var name = ""
    @State private var again = ""
    /// The picture chosen on the create-account card; sent once the account exists.
    @State private var picture: UIImage?
    /// The same setting as Settings → Problems (`ErrorReports.enabled`), chosen before the account exists.
    @AppStorage("errorReports") private var errorReports = true
    @State private var providers: [String] = []
    @State private var busy = false
    @State private var error: String?
    @State private var pending: SignInStart?
    @State private var oauthTask: Task<Void, Never>?
    @FocusState private var focus: Field?

    private enum Field { case server, invite, name, email, password, again }

    private var base: URL? { try? APIClient.normalize(server) }

    /// The server offered until another one is used.
    private static let defaultServer = "https://app.tinker.click"

    private static let uiTest = ProcessInfo.processInfo.environment["TINKER_UI_TEST"] != nil

    /// A new password: iOS offers to make a strong one (not under UI tests).
    private static var newPassword: UITextContentType { uiTest ? .password : .newPassword }

    /// A password field. Under UI tests a new one is plain text: iOS's AutoFill
    /// takes over a sign-up form's secure fields and the typed keys go astray.
    @ViewBuilder
    private func secret(_ title: LocalizedStringKey, text: Binding<String>, new: Bool) -> some View {
        if new && Self.uiTest {
            TextField(title, text: text).textInputAutocapitalization(.never).autocorrectionDisabled()
        } else {
            SecureField(title, text: text)
        }
    }
    private var showPassword: Bool { providers.isEmpty || providers.contains("password") }
    private var oauth: [String] { providers.filter { ["google", "github", "apple"].contains($0) } }

    var body: some View {
        ScrollView {
            VStack(spacing: 28) {
                VStack(spacing: 8) {
                    BrandWordmark().frame(maxWidth: 240)
                    Text("Ask for a tool, get a tool.").foregroundStyle(.secondary)
                    // Why the person is here again (their account was deleted).
                    if let note = model.signedOutNote {
                        Text(note).font(.callout).multilineTextAlignment(.center).padding(.top, 8)
                    }
                }
                .padding(.top, 48)

                VStack(spacing: 14) {
                    field("Server address", systemImage: "server.rack") {
                        TextField("", text: $server, prompt: Text("https://your.domain").foregroundStyle(.secondary))
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .keyboardType(.URL)
                            .textContentType(.URL)
                            .focused($focus, equals: .server)
                            .submitLabel(.next)
                            .onSubmit { Task { await loadProviders(); focus = .email } }
                    }

                    if let pending {
                        waiting(pending)
                    } else {
                        if showPassword {
                            if registering {
                                field("Invite code", systemImage: "ticket") {
                                    TextField("", text: $invite, prompt: Text("Invite code").foregroundStyle(.secondary))
                                        .textInputAutocapitalization(.never)
                                        .autocorrectionDisabled()
                                        .focused($focus, equals: .invite)
                                        .submitLabel(.next)
                                        .onSubmit { focus = .name }
                                        .accessibilityIdentifier("invite-code")
                                }
                                field("Name", systemImage: "person") {
                                    TextField("", text: $name, prompt: Text("Your name").foregroundStyle(.secondary))
                                        .textContentType(.name)
                                        .focused($focus, equals: .name)
                                        .submitLabel(.next)
                                        .onSubmit { focus = .email }
                                }
                                // Optional: without one, the initials of the name typed so far.
                                AvatarPicker(name: name, email: email, image: picture) { picture = $0 }
                                    .padding(.horizontal, 4)
                            }
                            field("Email", systemImage: "envelope") {
                                TextField("", text: $email, prompt: Text("you@example.com").foregroundStyle(.secondary))
                                    .textInputAutocapitalization(.never)
                                    .autocorrectionDisabled()
                                    .keyboardType(.emailAddress)
                                    .textContentType(.username)
                                    .focused($focus, equals: .email)
                                    .submitLabel(.next)
                                    .onSubmit { focus = .password }
                            }
                            field("Password", systemImage: "lock") {
                                secret("Password", text: $password, new: registering)
                                    .textContentType(registering ? Self.newPassword : .password)
                                    .focused($focus, equals: .password)
                                    .submitLabel(registering ? .next : .go)
                                    .onSubmit { if registering { focus = .again } else { Task { await signInWithPassword() } } }
                            }
                            if registering {
                                field("Repeat the password", systemImage: "lock.rotation") {
                                    secret("Repeat the password", text: $again, new: true)
                                        .textContentType(Self.newPassword)
                                        .focused($focus, equals: .again)
                                        .submitLabel(.go)
                                        .onSubmit { Task { await signInWithPassword() } }
                                }
                                VStack(alignment: .leading, spacing: 4) {
                                    Toggle("Send error reports", isOn: $errorReports)
                                    // Settings keeps the full explanation.
                                    Text("Help us squash the bugs in Tinker.click.")
                                        .font(.footnote)
                                        .foregroundStyle(.secondary)
                                }
                                VStack(alignment: .leading, spacing: 4) {
                                    Text("You must be at least 16 to create an account.")
                                    Link("Privacy notice", destination: privacyNoticeURL)
                                }
                                .font(.footnote)
                                .frame(maxWidth: .infinity, alignment: .leading)
                            }
                            Button { Task { await signInWithPassword() } } label: {
                                HStack {
                                    if busy { ProgressView().tint(.white) }
                                    Text(registering ? "Create account" : "Sign in").fontWeight(.semibold)
                                }
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 6)
                            }
                            .buttonStyle(.borderedProminent)
                            .disabled(busy || server.isEmpty || email.isEmpty || password.isEmpty
                                      || (registering && (again.isEmpty || name.trimmingCharacters(in: .whitespaces).isEmpty)))
                            Button(registering ? "I already have an account" : "Create an account") {
                                registering.toggle()
                                error = nil
                            }
                            .font(.callout)
                        }

                        if !oauth.isEmpty {
                            if showPassword { Text("or").foregroundStyle(.secondary) }
                            ForEach(oauth, id: \.self) { p in
                                Button { Task { await startOAuth(p) } } label: {
                                    Text("Continue with \(p == "github" ? "GitHub" : p == "apple" ? "Apple" : "Google")")
                                        .frame(maxWidth: .infinity)
                                        .padding(.vertical, 6)
                                }
                                .buttonStyle(.bordered)
                                .disabled(busy)
                            }
                        }
                    }

                    if let error {
                        Text(error)
                            .font(.callout)
                            .foregroundStyle(.red)
                            .multilineTextAlignment(.center)
                    }

                    if pending == nil {
                        // The desktop's /app-mode local: no server, no account.
                        VStack(spacing: 6) {
                            Divider().padding(.vertical, 10)
                            Button("Use Tinker without a server") {
                                Task {
                                    do { try await model.useOnDevice() } catch { self.error = describe(error) }
                                }
                            }
                            .disabled(busy)
                            Text(UIDevice.current.userInterfaceIdiom == .pad
                                 ? "Your apps stay on this iPad, with the model you set up here. Discover and sharing need a server."
                                 : "Your apps stay on this iPhone, with the model you set up here. Discover and sharing need a server.")
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                                .multilineTextAlignment(.center)
                        }
                    }
                }
                .frame(maxWidth: 420)
            }
            .padding(24)
            .frame(maxWidth: .infinity)
        }
        .scrollDismissesKeyboard(.interactively)
        .onAppear { if server.isEmpty { server = model.serverURL.isEmpty ? Self.defaultServer : model.serverURL } }
        .task(id: server) {
            try? await Task.sleep(for: .milliseconds(700))
            if !Task.isCancelled { await loadProviders() }
        }
        .onDisappear { oauthTask?.cancel() }
    }

    private func field<C: View>(_ title: LocalizedStringKey, systemImage: String, @ViewBuilder content: () -> C) -> some View {
        HStack(spacing: 10) {
            Image(systemName: systemImage).foregroundStyle(.secondary).frame(width: 22)
            content()
        }
        .padding(14)
        .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 12))
        .accessibilityLabel(title)
    }

    private func waiting(_ start: SignInStart) -> some View {
        VStack(spacing: 12) {
            if let code = start.code, !code.isEmpty {
                Text("Check that the page in your browser shows this code, then confirm there:")
                    .multilineTextAlignment(.center)
                    .foregroundStyle(.secondary)
                Text(code).font(.system(size: 34, weight: .bold, design: .monospaced))
            }
            ProgressView("Waiting for you to finish in the browser…")
            Button("Open the browser again") { if let u = URL(string: start.url) { openURL(u) } }
            Button("Cancel", role: .cancel) {
                oauthTask?.cancel()
                pending = nil
            }
        }
        .padding(.vertical, 8)
    }

    // MARK: actions

    private func loadProviders() async {
        guard let base else { providers = []; return }
        do {
            providers = try await APIClient(base: base).health().auth
            if error != nil, pending == nil { error = nil }
        } catch {
            providers = []
            // Only complain when the person pressed a button; typing is quiet.
        }
    }

    private func signInWithPassword() async {
        // A new account needs a name (the server refuses one without): back to that field.
        if registering, name.trimmingCharacters(in: .whitespaces).isEmpty {
            focus = .name
            return
        }
        error = nil
        busy = true
        defer { busy = false }
        do {
            let base = try APIClient.normalize(server)
            let client = APIClient(base: base)
            _ = try await client.health()
            let address = email.trimmingCharacters(in: .whitespaces)
            let session: SessionInfo
            if registering {
                guard password == again else { error = "The two passwords are not the same."; return }
                session = try await client.register(email: address, password: password,
                                                    name: name.trimmingCharacters(in: .whitespaces), invite: invite)
            } else {
                session = try await client.signIn(email: address, password: password)
            }
            password = ""
            again = ""
            let chosen = registering ? picture : nil
            await signedIn(session, base, invited: registering)
            // The picture goes once the account exists; if it does not go, the account is made all the same.
            if let chosen {
                picture = nil
                try? await model.setAvatar(chosen)
            }
            // The server gives a password account no model until its address is confirmed, and
            // says so only by sending none (204 on /v1/model-login).
            if model.config.role.usesModel, model.config.serverLogin == nil {
                model.show(String(localized: "No model yet. If the server mailed you a link, open it to confirm your address, then sign in again."))
            }
        } catch {
            failed(error.localizedDescription)
        }
    }

    /// Signed in; after an account made with an invite code, say what it gave. The server ignores
    /// the code when the sign-in found an account that already existed, so this goes by the role.
    private func signedIn(_ session: SessionInfo, _ base: URL, invited: Bool) async {
        let code = invited ? invite.trimmingCharacters(in: .whitespacesAndNewlines) : ""
        await model.signedIn(session, server: base)
        if !code.isEmpty, session.user.accountRole == .powerUser {
            invite = ""
            model.show(String(localized: "Welcome! Your invite makes you a power user, with model credit to start."))
        }
    }

    /// Show what went wrong, in the app's language; a refused invite code puts the cursor in its box.
    private func failed(_ message: String) {
        let refused = registering && message.range(of: "invite code", options: .caseInsensitive) != nil
        error = inOwnWords(message)
        if refused { focus = .invite }
    }

    private func startOAuth(_ provider: String) async {
        error = nil
        busy = true
        defer { busy = false }
        do {
            let base = try APIClient.normalize(server)
            let client = APIClient(base: base)
            _ = try await client.health()
            let start = try await client.startSignIn(provider: provider, invite: registering ? invite : "")
            pending = start
            if let url = URL(string: start.url) { openURL(url) }
            oauthTask?.cancel()
            oauthTask = Task { await poll(client, start, base) }
        } catch {
            failed(error.localizedDescription)
        }
    }

    private func poll(_ client: APIClient, _ start: SignInStart, _ base: URL) async {
        let deadline = Date().addingTimeInterval(10 * 60)
        while !Task.isCancelled, Date() < deadline {
            try? await Task.sleep(for: .seconds(2))
            if Task.isCancelled { return }
            guard let result = try? await client.poll(start) else { continue }
            switch result {
            case .pending: continue
            case .ok(let session):
                pending = nil
                await signedIn(session, base, invited: registering)
                return
            case .failed(let message):
                pending = nil
                failed(message)
                return
            }
        }
        if !Task.isCancelled { pending = nil; error = "The sign-in took too long. Please try again." }
    }
}
