import SwiftUI

// Ask a question (the desktop's File > Ask a question): a small chat with the model about the
// app on screen, Tinker, or anything else. Answers come in text under the Chat system prompt
// (`chatAsk` in the ffi); the app on screen goes with each question. The chat is kept in the
// library (the `chat` meta entry, as on the desktop), so it follows the person to every device
// on the same server; New chat empties it.

@MainActor
@Observable
final class ChatModel {
    struct Turn: Identifiable {
        let id = UUID()
        let question: String
        var answer = ""
        var error: String?
        var busy = true

        init(question: String, answer: String = "", busy: Bool = true) {
            self.question = question
            self.answer = answer
            self.busy = busy
        }
    }

    var turns: [Turn] = []
    var picked: UUID?
    var busy: Bool { turns.contains { $0.busy } }

    /// How many turns are kept; older ones are dropped.
    private static let maxTurns = 100
    private var loaded = false

    func reset(model: AppModel) {
        guard !busy else { return }
        turns = []
        picked = nil
        save(model)
    }

    /// Drop one question and its answer; not while a turn is busy.
    func delete(_ id: Turn.ID, model: AppModel) {
        guard !busy, let i = turns.firstIndex(where: { $0.id == id }) else { return }
        turns.remove(at: i)
        if picked == id { picked = nil }
        save(model)
    }

    /// The saved chat, once per run of the app.
    func load(model: AppModel) async {
        guard !loaded else { return }
        loaded = true
        guard let text = try? await model.call({ try await $0.metaGet("chat") }), let data = text.data(using: .utf8),
              let saved = try? JSONSerialization.jsonObject(with: data) as? [[String: String]] else { return }
        var found = saved.map { Turn(question: $0["question"] ?? "", answer: $0["answer"] ?? "", busy: false) }
        found.removeAll { $0.question.isEmpty }
        turns = found + turns
    }

    private func save(_ model: AppModel) {
        let kept = turns.filter { !$0.busy && $0.error == nil && !$0.answer.isEmpty }.suffix(Self.maxTurns)
            .map { ["question": $0.question, "answer": $0.answer] }
        guard let data = try? JSONSerialization.data(withJSONObject: kept), let text = String(data: data, encoding: .utf8) else { return }
        Task { try? await model.call { try await $0.setMeta("chat", text) } }
    }

    func ask(_ question: String, model: AppModel, session: StageSession?) {
        let question = question.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !question.isEmpty, !busy else { return }
        let history = turns.filter { !$0.answer.isEmpty }.map { ChatTurn(question: $0.question, answer: $0.answer) }
        let turn = Turn(question: question)
        turns.append(turn)
        picked = turn.id
        let app = session?.shown.map { ChatApp(title: $0.title, prompt: session?.prompts.last ?? "", html: $0.html) }
        Task {
            var done = turn
            do {
                guard case .success(let settings) = await model.resolveModel() else {
                    throw APIError.server("The model is not set up. Open Model settings.")
                }
                let id = chatPromptId()
                let system = model.config.prompts.text(id: id) ?? model.config.prompts.builtinText(id: id) ?? ""
                // With a database's privacy on and the model elsewhere, the chat goes scrubbed (the
                // same text the same way each time) and the question is logged; it is kept, and
                // shown, with the real values.
                let guarded = model.guards(settings)
                let sent: (String) throws -> String = { guarded ? try model.privacy.scrub(text: $0) : $0 }
                let past = try history.map { ChatTurn(question: try sent($0.question), answer: try sent($0.answer)) }
                let shown = try app.map { ChatApp(title: try sent($0.title), prompt: try sent($0.prompt), html: try sent($0.html)) }
                let asked = try sent(question)
                if guarded {
                    model.privacy.record(task: 0, kind: "chat", source: "", model: "\(settings.provider)/\(settings.model)", text: asked)
                }
                let answer = try await chatAsk(settings: settings, system: system, history: past,
                                               question: asked, app: shown, language: StageSession.language)
                done.answer = model.revealed(answer)
            } catch {
                done.error = describe(error)
            }
            done.busy = false
            if let i = turns.firstIndex(where: { $0.id == turn.id }) { turns[i] = done }
            save(model)
        }
    }
}

struct ChatSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.dismiss) private var dismiss
    @State private var draft = ""
    @FocusState private var focused: Bool
    @State private var deleting: ChatModel.Turn.ID?

    private var chat: ChatModel { workbench.chat }
    private var session: StageSession? { workbench.selection.map { workbench.session(for: $0) } }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                ScrollViewReader { proxy in
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 14) {
                            if chat.turns.isEmpty {
                                ContentUnavailableView("Ask anything", systemImage: "bubble.left.and.text.bubble.right",
                                                       description: Text(session?.shown.map { String(localized: "About “\($0.title)”, about Tinker, or about anything else.") }
                                                                         ?? String(localized: "About Tinker, or about anything else.")))
                                    .padding(.top, 40)
                            }
                            ForEach(chat.turns) { turn in
                                VStack(alignment: .leading, spacing: 8) {
                                    Text(turn.question).font(.headline)
                                    if turn.busy {
                                        HStack { ProgressView(); Text("Thinking…").foregroundStyle(.secondary) }
                                    } else if let error = turn.error {
                                        Text(error).foregroundStyle(.red)
                                    } else {
                                        MarkdownView(text: turn.answer)
                                    }
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .id(turn.id)
                                .contextMenu {
                                    Button(role: .destructive) { deleting = turn.id } label: {
                                        Label("Delete this question and its answer", systemImage: "trash")
                                    }
                                    .disabled(chat.busy)
                                }
                            }
                        }
                        .padding()
                    }
                    .onChange(of: chat.turns.count) { _, _ in
                        if let last = chat.turns.last { withAnimation { proxy.scrollTo(last.id, anchor: .top) } }
                    }
                }
                Divider()
                HStack(alignment: .bottom, spacing: 8) {
                    TextField("Ask a question", text: $draft, axis: .vertical)
                        .lineLimit(1...5)
                        .textFieldStyle(.roundedBorder)
                        .focused($focused)
                        .submitLabel(.send)
                        .onSubmit(send)
                        .accessibilityIdentifier("chat-field")
                    Button("Ask", action: send)
                        .buttonStyle(.borderedProminent)
                        .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || chat.busy)
                        .accessibilityIdentifier("chat-ask")
                }
                .padding()
            }
            .themedScreen()
            .navigationTitle("Ask a question")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("New chat") { chat.reset(model: model) }.disabled(chat.turns.isEmpty || chat.busy)
                }
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
            .confirmationDialog("Delete this question and its answer? This can't be undone.",
                                isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                                titleVisibility: .visible) {
                Button("Delete", role: .destructive) {
                    if let id = deleting { chat.delete(id, model: model) }
                    deleting = nil
                }
                Button("Cancel", role: .cancel) { deleting = nil }
            }
            .onAppear { focused = true }
            .task { await chat.load(model: model) }
        }
    }

    private func send() {
        let text = draft
        draft = ""
        chat.ask(text, model: model, session: session)
    }
}
