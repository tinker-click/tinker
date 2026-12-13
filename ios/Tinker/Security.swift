import SwiftUI

// The vault (the desktop's /security, src-tauri/src/vault.rs, in its format: ffi/src/vault.rs):
// the connectors' secrets are sealed in the library with a key kept in this device's keychain,
// or with one a password gives, whose salt and check value the library keeps. With a password
// the same library opens on every device and on the desktop; with the keychain each device has
// its own key, so a secret saved elsewhere has to be entered again here.

@MainActor
@Observable
final class VaultStore {
    enum Mode: String { case keychain, password }

    private(set) var mode: Mode = .keychain
    /// The key, base64: nil while a password has not been entered (or nothing is loaded).
    private(set) var key: String?
    private(set) var loaded = false

    var locked: Bool { loaded && key == nil }

    private let keys = vaultMetaKeys()
    /// The keychain entry of this library's device key.
    private var account = ""

    /// Read the library's mode; with the keychain the key is there at once (made the first time).
    func load(_ model: AppModel) async {
        account = model.onDevice ? "vault-key:device" : "vault-key:\(model.serverURL)|\(model.user?.email ?? "")"
        let stored = try? await model.call { try await $0.metaGet(self.keys.mode) }
        mode = stored == "password" ? .password : .keychain
        key = mode == .keychain ? deviceKey() : nil
        loaded = true
        model.privacy.setKey(key: key)
    }

    func forget(_ model: AppModel) {
        key = nil
        loaded = false
        model.privacy.setKey(key: nil)
    }

    private func deviceKey() -> String {
        if let k = Keychain.get(account), !k.isEmpty { return k }
        let made = vaultNewKey()
        Keychain.set(made, for: account)
        return made
    }

    private func passwordKey(_ model: AppModel, _ password: String) async throws -> String {
        let salt = try await model.call { try await $0.metaGet(self.keys.salt) }
        let check = try await model.call { try await $0.metaGet(self.keys.check) }
        return try vaultPasswordKey(salt: salt, check: check, password: password)
    }

    func unlock(_ model: AppModel, password: String) async throws {
        guard mode == .password else { return }
        key = try await passwordKey(model, password)
        model.privacy.setKey(key: key)
        await model.data.load(model)
    }

    /// Every connector secret sealed with `old` sealed again with `new`.
    private func reseal(_ model: AppModel, from old: String, to new: String) async throws {
        for state in try await model.data.states(model) {
            let rows = state.values.filter(\.secret)
            guard !rows.isEmpty else { continue }
            var resealed: [StoredValue] = []
            for row in rows {
                // A secret this key cannot open (saved on another device) is left as it is.
                guard let sealed = try? vaultReseal(old: old, new: new, aad: "\(state.id)/\(row.key)", sealed: row.value) else { continue }
                resealed.append(StoredValue(key: row.key, value: sealed, secret: true))
            }
            try await model.data.write(model, id: state.id, rows: resealed)
        }
    }

    /// Switch to a password, or change it (`current` is the one set, when there is one).
    func setPassword(_ model: AppModel, current: String, new: String) async throws {
        let made = try vaultNewPassword(password: new)
        let old = mode == .password ? try await passwordKey(model, current) : deviceKey()
        try await reseal(model, from: old, to: made.key)
        try await model.call { client in
            try await client.metaSet(self.keys.salt, made.salt)
            try await client.metaSet(self.keys.check, made.check)
            try await client.metaSet(self.keys.mode, "password")
        }
        mode = .password
        key = made.key
        model.privacy.setKey(key: key)
        await model.data.load(model)
    }

    /// Back to this device's keychain key; needs the password.
    func removePassword(_ model: AppModel, current: String) async throws {
        guard mode == .password else { return }
        let old = try await passwordKey(model, current)
        let new = deviceKey()
        try await reseal(model, from: old, to: new)
        try await model.call { client in
            try await client.metaSet(self.keys.mode, "keychain")
            try await client.metaDelete(self.keys.salt)
            try await client.metaDelete(self.keys.check)
        }
        mode = .keychain
        key = new
        model.privacy.setKey(key: key)
        await model.data.load(model)
    }

    /// For a forgotten password: every saved connector goes (their secrets can't be opened), and the password.
    func reset(_ model: AppModel) async throws {
        try await model.call { client in
            _ = try await client.rpcJSON("delete_all_connectors", [])
            for k in [self.keys.mode, self.keys.salt, self.keys.check] { try await client.metaDelete(k) }
        }
        await load(model)
        await model.data.load(model)
    }
}

/// `/security`: where the key comes from, and the password.
struct SecurityView: View {
    @Environment(AppModel.self) private var model
    @State private var current = ""
    @State private var new = ""
    @State private var again = ""
    @State private var unlocking = ""
    @State private var working = false
    @State private var error: String?
    @State private var confirmingReset = false

    var body: some View {
        let vault = model.vault
        Form {
            Group {
                Section {
                    LabeledContent("Secrets are sealed with", value: vault.mode == .password ? String(localized: "A password") : String(localized: "This device's keychain"))
                    if vault.locked {
                        Label("Locked", systemImage: "lock.fill").foregroundStyle(.orange)
                    }
                } footer: {
                    Text(vault.mode == .password
                         ? "Connector passwords and tokens are sealed with a key your password gives. The same library opens with it on your other devices and on the desktop."
                         : "Connector passwords and tokens are sealed with a key kept in this device's keychain. Set a password to open them on your other devices and on the desktop too.")
                }
                if let error {
                    Section { Text(error).foregroundStyle(.red).font(.footnote).accessibilityIdentifier("security-error") }
                }
                if vault.locked {
                    Section("Unlock") {
                        SecureField("Password", text: $unlocking).accessibilityIdentifier("vault-unlock-password")
                        Button("Unlock") { run { try await vault.unlock(model, password: unlocking); unlocking = "" } }
                            .disabled(working || unlocking.isEmpty)
                    }
                }
                Section {
                    if vault.mode == .password {
                        SecureField("Current password", text: $current)
                    }
                    SecureField("New password", text: $new).accessibilityIdentifier("vault-new-password")
                    SecureField("New password again", text: $again).accessibilityIdentifier("vault-new-password-again")
                    Button(vault.mode == .password ? "Change the password" : "Set a password") {
                        guard new == again else { return error = String(localized: "The two new passwords are not the same.") }
                        run {
                            try await vault.setPassword(model, current: current, new: new)
                            current = ""; new = ""; again = ""
                            model.show(String(localized: "The vault has a password now."))
                        }
                    }
                    .disabled(working || new.isEmpty)
                    .accessibilityIdentifier("vault-set-password")
                    if vault.mode == .password {
                        Button("Remove the password") {
                            run {
                                try await vault.removePassword(model, current: current)
                                current = ""
                                model.show(String(localized: "Secrets are sealed with this device's keychain again."))
                            }
                        }
                        .disabled(working || current.isEmpty)
                    }
                } header: {
                    Text("Password")
                } footer: {
                    Text("At least 8 characters. It is never stored: forget it and the saved connectors have to be set up again.")
                }
                Section {
                    Button("Forgot the password…", role: .destructive) { confirmingReset = true }
                }
            }
            .themedRows()
        }
        .themedScreen()
        .navigationTitle("Security")
        .navigationBarTitleDisplayMode(.inline)
        .confirmationDialog("Delete every saved connector?", isPresented: $confirmingReset, titleVisibility: .visible) {
            Button("Delete them and the password", role: .destructive) { run { try await vault.reset(model) } }
        } message: {
            Text("Their passwords and tokens cannot be opened without the password. Your apps and files stay.")
        }
    }

    private func run(_ work: @escaping () async throws -> Void) {
        working = true
        error = nil
        Task {
            do { try await work() } catch { self.error = describe(error) }
            working = false
        }
    }
}
