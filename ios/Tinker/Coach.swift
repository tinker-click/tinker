import SwiftUI

// The prompt coach (the desktop's ui/js/composer/coach.js): a few questions that turn a
// short first request ("a timer") into a good one. Each picked choice adds a sentence
// to the request in the box, which stays the person's to edit. The rules are the
// engine's (`tinker_core::coach`). Two ways to offer the questions (Settings, `/coach`):
// - suggested: a ✎ row among the suggestions opens a strip of questions under the
//   message box; sending is up to the person.
// - asked: sending a short first request opens the questions as buttons above the
//   message box instead, and the request goes only once every single-choice question is
//   answered (Send), or with "Do it anyway". "Anything else?" questions are never required.

/// The questions open for one request.
struct CoachFlow {
    let suggestion: CoachSuggestion
    /// The request as typed.
    let base: String
    var picks: [CoachPick]
    /// What the box holds: if it changes by typing, the questions go.
    var text: String
    /// Above the box, with Send and Do it anyway.
    let ask: Bool
    var tried = false

    /// The questions for what is in the box, when it would be the task's first request: what the
    /// server's prompt clarifier said about it, when it has answered (`ask`), else the coach's rules.
    /// `privately`: the request as the clarifier may see it (scrubbed with a database's privacy
    /// on and the clarifier elsewhere, as the turn will send it), nil when it can't be.
    @MainActor static func match(_ request: String, clarifier: Clarifier?, privately: (String) -> String? = { $0 }) -> CoachSuggestion? {
        guard let q = asked(request) else { return nil }
        if let clarifier, let sent = privately(q), let known = clarifier.known(request: sent, lang: StageSession.language) { return known.questions }
        return coachSuggest(request: q, lang: StageSession.language)
    }

    /// Ask the prompt clarifier (TypeSafe's Jev) about what is in the box, so that `match` has its
    /// answer. Called after a pause in typing; at most `waitMs`, then the coach's rules stand.
    @MainActor static func ask(_ request: String, clarifier: Clarifier, waitMs: UInt64 = 600, privately: (String) -> String? = { $0 }) async {
        guard let q = asked(request), let sent = privately(q) else { return }
        _ = await clarifier.suggest(request: sent, lang: StageSession.language, waitMs: waitMs)
    }

    /// The request as the coach reads it; nil for a command or several lines.
    private static func asked(_ request: String) -> String? {
        let q = request.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty, !q.hasPrefix("/"), !q.hasPrefix("\\"), !q.contains("\n") else { return nil }
        return q
    }

    /// The questions with what the request already says picked.
    init(_ suggestion: CoachSuggestion, request: String, text: String, ask: Bool) {
        self.suggestion = suggestion
        self.base = request.trimmingCharacters(in: .whitespacesAndNewlines)
        self.text = text
        self.ask = ask
        var picks: [CoachPick] = []
        for q in suggestion.questions {
            for o in q.options where o.chosen && (q.multi || !picks.contains { $0.question == q.id }) {
                picks.append(CoachPick(question: q.id, option: o.id))
            }
        }
        self.picks = picks
    }

    func picked(_ q: CoachQuestion, _ o: CoachChoice) -> Bool {
        picks.contains { $0.question == q.id && $0.option == o.id }
    }

    /// A question is asked when it has no `after`, or one of its `after` choices is picked.
    func asked(_ q: CoachQuestion) -> Bool {
        q.after.isEmpty || q.after.contains { a in picks.contains { "\($0.question).\($0.option)" == a } }
    }

    /// Asked mode: a single-choice question that is asked needs an answer.
    func missing(_ q: CoachQuestion) -> Bool {
        !q.multi && asked(q) && !picks.contains { $0.question == q.id }
    }

    var complete: Bool { !suggestion.questions.contains(where: missing) }

    mutating func toggle(_ q: CoachQuestion, _ o: CoachChoice) {
        let was = picked(q, o)
        picks.removeAll { q.multi ? ($0.question == q.id && $0.option == o.id) : $0.question == q.id }
        if !was { picks.append(CoachPick(question: q.id, option: o.id)) }
        // Picks of a question that is no longer asked go too.
        picks = picks.filter { p in suggestion.questions.first { $0.id == p.question }.map(asked) ?? false }
    }

    /// The request with the picked choices' sentences.
    var composed: String { coachCompose(request: base, suggestion: suggestion, picked: picks) }
}

struct CoachStrip: View {
    let flow: CoachFlow
    let pick: (CoachQuestion, CoachChoice) -> Void
    /// Send (once every question is answered) and Do it anyway.
    let send: () -> Void
    let sendAnyway: () -> Void
    let close: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(flow.suggestion.questions.filter(flow.asked), id: \.id) { q in
                VStack(alignment: .leading, spacing: 6) {
                    Text(q.text).font(.footnote)
                        .foregroundStyle(flow.ask && flow.tried && flow.missing(q) ? Color.red : .secondary)
                        .fontWeight(flow.ask && flow.tried && flow.missing(q) ? .semibold : .regular)
                    Wrap(spacing: 6) {
                        ForEach(q.options, id: \.id) { o in chip(q, o) }
                    }
                }
            }
            if flow.ask {
                HStack(spacing: 8) {
                    Button("Send", action: send)
                        .buttonStyle(.borderedProminent)
                        .opacity(flow.complete ? 1 : 0.45)
                        .accessibilityIdentifier("coach-send")
                    Button("Do it anyway", action: sendAnyway)
                        .buttonStyle(.bordered)
                        .accessibilityIdentifier("coach-anyway")
                }
                .controlSize(.small)
            }
        }
        .padding(12)
        .padding(.trailing, 28)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .topTrailing) {
            Button(action: close) { Image(systemName: "xmark").font(.caption).foregroundStyle(.secondary).padding(10) }
                .accessibilityLabel("Close the questions")
        }
        .themedSurface(RoundedRectangle(cornerRadius: 14))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Questions that make the request clearer")
        .accessibilityIdentifier("coach")
    }

    private func chip(_ q: CoachQuestion, _ o: CoachChoice) -> some View {
        let on = flow.picked(q, o)
        return Button { pick(q, o) } label: {
            Text(o.label).font(.callout)
                .padding(.horizontal, 12).padding(.vertical, 6)
                .foregroundStyle(on ? Color.white : .primary)
                .background(on ? AnyShapeStyle(.tint) : AnyShapeStyle(.quaternary), in: Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityIdentifier("coach-\(q.id)-\(o.id)")
    }
}

/// Children side by side, wrapping to the next line when the row is full.
private struct Wrap: Layout {
    var spacing: CGFloat = 6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        arrange(subviews, width: proposal.width ?? .infinity).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let laid = arrange(subviews, width: bounds.width)
        for (view, point) in zip(subviews, laid.points) {
            view.place(at: CGPoint(x: bounds.minX + point.x, y: bounds.minY + point.y), proposal: .unspecified)
        }
    }

    private func arrange(_ subviews: Subviews, width: CGFloat) -> (points: [CGPoint], size: CGSize) {
        var points: [CGPoint] = []
        var x: CGFloat = 0, y: CGFloat = 0, row: CGFloat = 0, widest: CGFloat = 0
        for v in subviews {
            let s = v.sizeThatFits(.unspecified)
            if x > 0, x + s.width > width { x = 0; y += row + spacing; row = 0 }
            points.append(CGPoint(x: x, y: y))
            x += s.width + spacing
            row = max(row, s.height)
            widest = max(widest, x - spacing)
        }
        return (points, CGSize(width: widest, height: y + row))
    }
}
