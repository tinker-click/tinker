import SwiftUI

// Two screens of Settings the desktop has as cards: the classification model set up on this device
// (/classification-login, ui/js/commands/account.js) and the hosts allowed for good
// (View > Allowed domains, ui/js/commands/allowed-domains.js). Android has the same (Classification.kt).

/// The classification model: it must answer a small question first, and nothing is saved if it
/// does not. A key left empty keeps the stored one, for the address it was entered for.
struct ClassificationView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss

    @State private var name = ""
    @State private var key = ""
    @State private var endpoint = ""
    @State private var modelID = ""
    @State private var checking = false
    @State private var error: String?

    /// Time the login being set up has to answer.
    private static let checkWaitMs: UInt64 = 10_000

    private var stored: OwnClarifierLogin? { app.config.ownClarifierLogin }

    var body: some View {
        Form {
            Section {
                TextField("Name", text: $name)
                SecureField("API key", text: $key, prompt: stored != nil ? Text("Leave empty to keep the stored key") : nil)
                    .textContentType(.password)
                    .accessibilityIdentifier("classification-key")
                TextField("Address", text: $endpoint, prompt: Text(OwnClarifierLogin.jev.endpoint))
                    .keyboardType(.URL)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                TextField("Model id", text: $modelID, prompt: Text(OwnClarifierLogin.jev.model))
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
            } header: {
                Text("The model that reads each request first, to pick the questions, the prompt and the tools.")
            } footer: {
                Text("Keys stay in this device's keychain. Each request's text is sent to this address, which must answer TypeSafe's /v1/systemone API.")
            }
            if let error {
                Section { Text(error).foregroundStyle(.red).font(.footnote) }
            }
            Section {
                Button {
                    Task { await connect() }
                } label: {
                    if checking {
                        HStack { ProgressView(); Text("Checking the connection…") }
                    } else {
                        Text("Connect")
                    }
                }
                .disabled(checking || [name, endpoint, modelID].contains { $0.trimmingCharacters(in: .whitespaces).isEmpty })
                if let stored, !checking {
                    Button("Log out", role: .destructive) {
                        app.setOwnClarifier(nil, key: nil)
                        app.show(String(localized: "Logged out of \(stored.name)."))
                        dismiss()
                    }
                }
            }
        }
        .themedRows()
        .themedScreen()
        .navigationTitle("Classification login")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear {
            let start = stored ?? .jev
            name = start.name
            endpoint = start.endpoint
            modelID = start.model
        }
    }

    private func connect() async {
        var address = endpoint.trimmingCharacters(in: .whitespaces)
        while address.hasSuffix("/") { address.removeLast() }
        if address.hasSuffix("/v1") { address.removeLast(3) }
        while address.hasSuffix("/") { address.removeLast() }
        guard ["https://", "http://"].contains(where: { address.hasPrefix($0) && address.count > $0.count }) else {
            error = String(localized: "Enter the address as a web address, e.g. https://api.typesafe.ai")
            return
        }
        let typed = key.trimmingCharacters(in: .whitespacesAndNewlines)
        // A stored key goes only to the address it was entered for.
        let saved = stored?.endpoint == address ? app.config.clarifierKey() : nil
        guard let use = typed.isEmpty ? saved : typed else {
            error = stored != nil ? String(localized: "The address changed: enter the API key again.") : String(localized: "Enter the API key.")
            return
        }
        checking = true
        error = nil
        defer { checking = false }
        let login = OwnClarifierLogin(name: name.trimmingCharacters(in: .whitespaces), endpoint: address,
                                      model: modelID.trimmingCharacters(in: .whitespaces))
        do {
            try await clarifierCheck(endpoint: address, apiKey: use, model: login.model, waitMs: Self.checkWaitMs)
        } catch {
            self.error = String(localized: "Could not connect: \(describe(error))")
            return
        }
        guard app.setOwnClarifier(login, key: typed.isEmpty ? nil : typed) else {
            error = String(localized: "Could not save it")
            return
        }
        app.show(String(localized: "Connected to \(login.name)."))
        dismiss()
    }
}

/// The hosts whose web requests and pages open without asking (`/allowed-domains`).
struct AllowedDomainsView: View {
    @Environment(AppModel.self) private var app
    @State private var hosts: [String]?

    var body: some View {
        List {
            Section {
                if let hosts, hosts.isEmpty {
                    Text("None").foregroundStyle(.secondary)
                }
                ForEach(hosts ?? [], id: \.self) { host in
                    Text(host)
                        .swipeActions {
                            Button("Delete", role: .destructive) { Task { await remove(host) } }
                        }
                        .contextMenu {
                            Button("Delete", systemImage: "trash", role: .destructive) { Task { await remove(host) } }
                        }
                }
            } footer: {
                Text("Web requests and pages on these hosts open without asking.")
            }
        }
        .themedRows()
        .themedScreen()
        .overlay { if hosts == nil { ProgressView() } }
        .navigationTitle("Allowed domains")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            hosts = ((try? await app.call { try await $0.allowedHosts() }) ?? []).sorted()
        }
    }

    private func remove(_ host: String) async {
        await app.perform(String(localized: "Could not delete it")) {
            try await app.call { try await $0.removeHost(host) }
            app.allowedHosts?.remove(host)
            hosts?.removeAll { $0 == host }
        }
    }
}
