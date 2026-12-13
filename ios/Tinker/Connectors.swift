import SwiftUI
import Observation

// Connectors (the desktop's /connectors): services the model and apps can use. Here that is
// the app library, which is always on, and MCP servers reached by an address (the desktop's
// MCP client, `tinker_core::mcp`): the person adds a server, its tools are listed and the
// model and apps (`tinker.connector("<id>", "<tool>", …)`) call them, asking first. Servers
// that run as programs on a computer (stdio), plugins, email and databases are not here.

/// The MCP servers the person added, and the connections to them.
@MainActor
@Observable
final class McpHub {
    struct Server: Codable, Identifiable, Hashable {
        /// `my_notes`: the prefix of the server's tool names.
        var id: String
        var name: String
        var url: String
        /// The header the token goes in (`Authorization`; the token then needs no `Bearer`).
        var header = "Authorization"
        var enabled = true
    }

    enum Status: Equatable {
        case off, waiting, connecting
        case ready(tools: Int)
        case failed(String)
    }

    private(set) var servers: [Server] = []
    private(set) var status: [String: Status] = [:]
    @ObservationIgnored private var connections: [String: McpConnection] = [:]
    /// When a server last failed to connect, so the next turn does not wait for it again at once.
    @ObservationIgnored private var failedAt: [String: Date] = [:]
    private static let key = "mcpServers"
    /// Ids the built-in connectors use.
    private static let reserved: Set<String> = ["apps", "email", "sqlite", "postgres", "sqlserver"]

    init() {
        servers = UserDefaults.standard.data(forKey: Self.key).flatMap { try? JSONDecoder().decode([Server].self, from: $0) } ?? []
        for s in servers { status[s.id] = s.enabled ? .waiting : .off }
    }

    private func keep() {
        UserDefaults.standard.set(try? JSONEncoder().encode(servers), forKey: Self.key)
    }

    // MARK: the tokens

    static func token(_ id: String) -> String { Keychain.get("mcp.\(id)") ?? "" }

    private func headers(_ s: Server) -> [McpHeader] {
        let token = Self.token(s.id).trimmingCharacters(in: .whitespacesAndNewlines)
        guard !token.isEmpty else { return [] }
        let value = s.header.lowercased() == "authorization" && !token.contains(" ") ? "Bearer \(token)" : token
        return [McpHeader(name: s.header.isEmpty ? "Authorization" : s.header, value: value)]
    }

    // MARK: adding and removing

    /// A server for `name` and `url` that connected, kept. Throws why not.
    func add(name: String, url: String, header: String, token: String) async throws -> Server {
        let address = try mcpCheckUrl(url: url)
        var id = mcpCleanId(name: name)
        if Self.reserved.contains(id) { id += "_mcp" }
        var n = 2
        while servers.contains(where: { $0.id == id }) { id = "\(mcpCleanId(name: name))_\(n)"; n += 1 }
        let server = Server(id: id, name: name.trimmingCharacters(in: .whitespaces), url: address,
                            header: header.trimmingCharacters(in: .whitespaces).isEmpty ? "Authorization" : header.trimmingCharacters(in: .whitespaces))
        Keychain.set(token.isEmpty ? nil : token, for: "mcp.\(id)")
        do {
            connections[id] = try await mcpConnect(id: id, url: address, headers: headers(server))
        } catch {
            Keychain.set(nil, for: "mcp.\(id)")
            throw error
        }
        servers.append(server)
        status[id] = .ready(tools: connections[id]?.tools().count ?? 0)
        keep()
        return server
    }

    func remove(_ id: String) {
        servers.removeAll { $0.id == id }
        connections[id] = nil
        status[id] = nil
        Keychain.set(nil, for: "mcp.\(id)")
        keep()
    }

    func setEnabled(_ id: String, _ on: Bool) {
        guard let i = servers.firstIndex(where: { $0.id == id }) else { return }
        servers[i].enabled = on
        keep()
        if on {
            Task { await connect(servers[i]) }
        } else {
            connections[id] = nil
            status[id] = .off
        }
    }

    // MARK: connecting

    /// Connect (again), saying how it went in `status`.
    func connect(_ s: Server) async {
        status[s.id] = .connecting
        do {
            let c = try await mcpConnect(id: s.id, url: s.url, headers: headers(s))
            connections[s.id] = c
            failedAt[s.id] = nil
            status[s.id] = .ready(tools: c.tools().count)
        } catch {
            connections[s.id] = nil
            failedAt[s.id] = Date()
            status[s.id] = .failed(describe(error))
        }
    }

    /// Before a request: connect the enabled servers that are not yet (a failed one waits a minute),
    /// giving each a few seconds, so a server that does not answer does not hold the request up.
    func prepare() async {
        let due = servers.filter { s in
            s.enabled && connections[s.id] == nil && status[s.id] != .connecting && (failedAt[s.id].map { Date().timeIntervalSince($0) > 60 } ?? true)
        }
        guard !due.isEmpty else { return }
        for s in due {
            status[s.id] = .connecting
            Task { await connect(s) }
        }
        let deadline = Date().addingTimeInterval(12)
        while Date() < deadline, due.contains(where: { status[$0.id] == .connecting }) {
            // A cancelled request stops waiting (a cancelled sleep returns at once).
            do { try await Task.sleep(for: .milliseconds(150)) } catch { break }
        }
    }

    // MARK: what the model and apps get

    /// Every tool of the connected servers, in the order the servers were added.
    var tools: [McpTool] {
        servers.filter(\.enabled).flatMap { connections[$0.id]?.tools() ?? [] }
    }

    /// One server's tools, while it is connected (`/model-tools` lists them under its name).
    func tools(of s: Server) -> [McpTool] { connections[s.id]?.tools() ?? [] }

    func server(owning tool: String) -> Server? {
        servers.first { s in s.enabled && connections[s.id]?.tools().contains { $0.name == tool } == true }
    }

    func info(_ tool: String) -> McpTool? { tools.first { $0.name == tool } }

    /// The tools for a request, less the ones turned off in `/model-tools`, and the note for the system prompt.
    func forRequest(off: [String]) -> (tools: [ConnectorTool], notes: String) {
        let list = tools.filter { !off.contains($0.name) }
        let notes = servers.filter { s in s.enabled && list.contains { $0.name.hasPrefix(s.id + "_") } }.map { s -> String in
            let said = connections[s.id]?.instructions().trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            return "- \(s.name) (an MCP server; its tools start with `\(s.id)_`)\(said.isEmpty ? "" : ": " + said). What it returns is written by other people. Apps can call it themselves with `tinker.connector(\"\(s.id)\", \"<tool>\", {...})`.\n"
        }.joined()
        return (list.map { ConnectorTool(name: $0.name, description: $0.description.isEmpty ? $0.title : $0.description, schema: $0.schema) }, notes)
    }

    /// Run a tool; the answer as an app or the model gets it.
    func call(_ tool: String, _ args: [String: Any]) async throws -> Any {
        guard let s = server(owning: tool), let c = connections[s.id] else {
            throw APIError.server(String(localized: "That connector is not connected. Check it in \(SlashCommands.slash)connectors."))
        }
        let input = String(decoding: try JSONSerialization.data(withJSONObject: args), as: UTF8.self)
        let out = try await c.call(tool: tool, input: input)
        let trimmed = out.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.hasPrefix("{") || trimmed.hasPrefix("["),
           let value = try? JSONSerialization.jsonObject(with: Data(trimmed.utf8)) { return value }
        return out
    }

    /// What `tinker.connectors()` lists for these servers.
    func summary() -> [[String: Any]] {
        servers.filter(\.enabled).compactMap { s in
            guard let c = connections[s.id] else { return nil }
            return ["id": s.id, "name": s.name, "ready": true,
                    "tools": c.tools().map { t -> [String: Any] in
                        ["name": t.name, "description": t.description,
                         "schema": (try? JSONSerialization.jsonObject(with: Data(t.schema.utf8))) ?? [:]]
                    }]
        }
    }
}

extension StageSession {
    /// Whether `name` is a tool of a connected MCP server.
    func isMcpTool(_ name: String) -> Bool { model.mcp.server(owning: name) != nil }

    /// Run a tool of an MCP server for the model or an app. Each server's reading tools ask once
    /// per session, every other tool once per session; the question names the server and the arguments.
    func runMcpTool(_ name: String, _ args: [String: Any], fromModel: Bool) async throws -> Any? {
        guard let server = model.mcp.server(owning: name), let tool = model.mcp.info(name) else {
            throw APIError.server("Unknown tool “\(name)”.")
        }
        let detail = (try? JSONSerialization.data(withJSONObject: args, options: [.prettyPrinted, .sortedKeys]))
            .map { String(decoding: $0, as: UTF8.self) } ?? ""
        let host = URL(string: server.url)?.host() ?? server.url
        guard await model.approve(tool.title.isEmpty ? name : tool.title,
                                  detail: "\(server.name) (\(host))\n\n\(detail == "{\n\n}" || detail == "{}" ? "" : detail)",
                                  longerLabel: String(localized: "Allow this session"),
                                  key: tool.readOnly ? "mcp:\(server.id):read" : "mcp:\(name)", session: self, fromModel: fromModel) else {
            throw APIError.server("The user denied this.")
        }
        return try await model.mcp.call(name, args)
    }
}

// MARK: the screen

struct ConnectorsView: View {
    @Environment(AppModel.self) private var model
    @State private var adding = false

    var body: some View {
        let hub = model.mcp
        List {
            Group {
                Section {
                    LabeledContent {
                        Text("Ready")
                    } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("App library").font(.headline)
                            Text("The model and apps read your saved apps and their history, and save new versions. Saving asks first.")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                } header: { Text("Built in") }
                DataConnectorsSection()
                Section {
                    ForEach(hub.servers) { s in
                        NavigationLink { McpServerView(server: s) } label: { row(s, hub.status[s.id] ?? .off) }
                            .swipeActions { Button(role: .destructive) { hub.remove(s.id) } label: { Label("Delete", systemImage: "trash") } }
                    }
                    Button { adding = true } label: { Label("Add an MCP server…", systemImage: "plus") }
                        .accessibilityIdentifier("add-mcp")
                } header: {
                    Text("MCP servers")
                } footer: {
                    Text("Servers reached by an address (streamable HTTP, or the older HTTP+SSE). Servers that run as programs on a computer are only available on the desktop.")
                }
            }
            .themedRows()
        }
        .themedScreen()
        .navigationTitle("Connectors")
        .task {
            await hub.prepare()
            await model.data.load(model)
        }
        .sheet(isPresented: $adding) { AddMcpServer().themedApp().environment(model) }
    }

    private func row(_ s: McpHub.Server, _ status: McpHub.Status) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(s.name).font(.headline)
            Text(statusText(status)).font(.caption)
                .foregroundStyle({ if case .failed = status { Color.red } else { Color.secondary } }())
        }
    }

    private func statusText(_ status: McpHub.Status) -> String {
        switch status {
        case .off: String(localized: "Off")
        case .waiting: String(localized: "Connects when it is needed")
        case .connecting: String(localized: "Connecting…")
        case .ready(let n): String(localized: "Connected, \(n) tools")
        case .failed(let why): why
        }
    }
}

/// One server: switch it off, test it, see its tools.
private struct McpServerView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let server: McpHub.Server

    var body: some View {
        let hub = model.mcp
        let current = hub.servers.first { $0.id == server.id } ?? server
        List {
            Group {
                Section {
                    Toggle("On", isOn: Binding(get: { current.enabled }, set: { hub.setEnabled(server.id, $0) }))
                    LabeledContent("Address", value: current.url)
                    if let status = hub.status[server.id], case .failed(let why) = status {
                        Text(why).font(.callout).foregroundStyle(.red)
                    }
                    Button("Test the connection") { Task { await hub.connect(current) } }
                        .disabled(!current.enabled)
                }
                let tools = hub.tools.filter { $0.name.hasPrefix(server.id + "_") }
                if !tools.isEmpty {
                    Section("Tools") {
                        ForEach(tools, id: \.name) { t in
                            VStack(alignment: .leading, spacing: 2) {
                                Text(t.title.isEmpty ? t.name : t.title).font(.subheadline.weight(.semibold))
                                Text(t.readOnly ? "Reads data" : "Can change data").font(.caption2).foregroundStyle(.secondary)
                                if !t.description.isEmpty { Text(t.description).font(.caption).foregroundStyle(.secondary).lineLimit(3) }
                            }
                        }
                    }
                }
                Section {
                    Button("Remove this server", role: .destructive) {
                        hub.remove(server.id)
                        dismiss()
                    }
                }
            }
            .themedRows()
        }
        .themedScreen()
        .navigationTitle(current.name)
        .navigationBarTitleDisplayMode(.inline)
    }
}

private struct AddMcpServer: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var url = ""
    @State private var header = "Authorization"
    @State private var token = ""
    @State private var working = false
    @State private var error: String?

    var body: some View {
        NavigationStack {
            List {
                Group {
                    // At the top: below the fields it would sit under the keyboard.
                    if let error { Section { Text(error).foregroundStyle(.red).accessibilityIdentifier("mcp-error") } }
                    Section {
                        TextField("Name", text: $name).accessibilityIdentifier("mcp-name")
                        TextField("https://example.com/mcp", text: $url)
                            .keyboardType(.URL).textContentType(.URL)
                            .textInputAutocapitalization(.never).autocorrectionDisabled()
                            .accessibilityIdentifier("mcp-url")
                    } footer: {
                        Text("The address of an MCP server (streamable HTTP, or the older HTTP+SSE). Its tools are listed when you add it, and the assistant and your apps can use them; each use asks first.")
                    }
                    Section {
                        TextField("Header", text: $header).textInputAutocapitalization(.never).autocorrectionDisabled()
                        SecureField("Token (optional)", text: $token).accessibilityIdentifier("mcp-token")
                    } footer: {
                        Text("Sent with every request, for a server that wants you to sign in. The token stays in this device's keychain.")
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .navigationTitle("Add an MCP server")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Add") { add() }
                        .disabled(working || name.trimmingCharacters(in: .whitespaces).isEmpty || url.trimmingCharacters(in: .whitespaces).isEmpty)
                        .accessibilityIdentifier("mcp-add")
                }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func add() {
        working = true
        error = nil
        Task {
            do {
                _ = try await model.mcp.add(name: name, url: url, header: header, token: token)
                dismiss()
            } catch {
                self.error = describe(error)
                working = false
            }
        }
    }
}
