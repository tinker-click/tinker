import Foundation
import SwiftUI

// The message box's suggestions while typing, as the desktop ranks them
// (ui/js/composer/suggest.js): your saved apps (by title or by the request that
// made them, one row per name), public apps other people made that fit, and
// earlier requests. A title that starts with what is typed ranks above one whose
// words each start with a typed word, which ranks above one that only contains it.
// After "/like-app " they complete the name of a saved app instead.

struct ComposerSuggestion: Hashable, Identifiable {
    enum Kind: Hashable {
        /// A saved app: opens it.
        case app(AppSummary)
        /// Several saved apps of one name: the name goes as a request, which shows the choice.
        case apps(count: Int)
        /// Someone else's public app: opens it (a copy in your library).
        case publicApp(PublicApp)
        /// An earlier request: sent again (Tab puts it in the box to edit).
        case prompt
        /// A saved app's name after "/like-app": completes it in the box.
        case like
        /// The prompt coach has questions for the request in the box.
        case coach
    }

    let kind: Kind
    /// What the row shows.
    let text: String
    /// What goes in the box to send or edit it.
    let fill: String
    let score: Double
    /// The typed words, bold in the row.
    var words: [String] = []

    var id: String {
        switch kind {
        case .app(let a): "app-\(a.id)"
        case .apps: "apps-\(text.lowercased())"
        case .publicApp(let p): "public-\(p.id)"
        case .prompt: "prompt-\(text)"
        case .like: "like-\(text)"
        case .coach: "coach"
        }
    }

    var isApp: Bool {
        switch kind {
        case .app, .apps, .publicApp: true
        default: false
        }
    }
}

enum Suggestions {
    /// At most this many apps in the list (the rest of it is earlier requests).
    static let maxApps = 3

    /// Lowercased words: runs of letters and digits.
    static func words(_ s: String) -> [String] {
        s.lowercased().split { !($0.isLetter || $0.isNumber) }.map(String.init)
    }

    /// 3: starts with the query; 2: every query word starts a word; 1: contains it; 0: no match.
    static func matchScore(_ text: String, _ q: String, _ qWords: [String]) -> Double {
        let t = text.lowercased()
        if t.hasPrefix(q) { return 3 }
        let tw = words(text)
        if !qWords.isEmpty, qWords.allSatisfy({ w in tw.contains { $0.hasPrefix(w) } }) { return 2 }
        return t.contains(q) ? 1 : 0
    }

    /// A slash command, typed with "/" or "\".
    static func isCommand(_ text: String) -> Bool {
        let t = text.drop { $0.isWhitespace }
        return t.hasPrefix("/") || t.hasPrefix("\\")
    }

    /// The request that first made an app (its prompt holds every request, joined by " → ").
    static func original(_ prompt: String) -> String {
        prompt.components(separatedBy: " → ").first ?? prompt
    }

    /// The suggestions for what is in the box, best first; `limit` rows at most.
    static func compute(_ value: String, apps: [AppSummary], publicApps: [PublicApp], prompts: [String], limit: Int) -> [ComposerSuggestion] {
        if let like = like(value, apps: apps) { return Array(like.prefix(limit)) }
        let q = value.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard q.count >= 2, !isCommand(q), !value.contains("\n") else { return [] }
        let qWords = words(q)
        var out: [ComposerSuggestion] = []
        var seen = Set<String>()

        // Apps sharing a name collapse into one row (`apps` is most recently used first).
        var groups: [(key: String, app: AppSummary, fill: String, score: Double, count: Int)] = []
        for a in apps {
            let first = original(a.prompt)
            let score = max(matchScore(a.title, q, qWords), matchScore(first, q, qWords))
            guard score > 0 else { continue }
            seen.insert(first.lowercased())
            let key = a.title.lowercased()
            if let i = groups.firstIndex(where: { $0.key == key }) {
                groups[i].count += 1
                groups[i].score = max(groups[i].score, score + 0.5)
            } else {
                groups.append((key, a, first, score + 0.5, 1))
            }
        }
        for g in groups {
            seen.insert(g.key)
            out.append(g.count > 1
                ? ComposerSuggestion(kind: .apps(count: g.count), text: g.app.title, fill: g.app.title, score: g.score)
                : ComposerSuggestion(kind: .app(g.app), text: g.app.title, fill: g.fill, score: g.score))
        }

        // Public apps rank below your own, and never repeat a name already suggested.
        for a in publicApps {
            let key = a.title.lowercased()
            guard !seen.contains(key) else { continue }
            let first = original(a.prompt)
            let score = max(matchScore(a.title, q, qWords), matchScore(first, q, qWords))
            guard score > 0 else { continue }
            seen.insert(key)
            seen.insert(first.lowercased())
            out.append(ComposerSuggestion(kind: .publicApp(a), text: a.title, fill: first,
                                          score: score + 0.25 + min(a.rating, 5) / 100))
        }

        for (i, p) in prompts.enumerated() {
            let key = p.lowercased()
            guard key != q, !seen.contains(key), !isCommand(p) else { continue }
            let score = matchScore(p, q, qWords)
            guard score > 0 else { continue }
            out.append(ComposerSuggestion(kind: .prompt, text: p, fill: p, score: score - Double(i) / 10000))
            seen.insert(key)
        }

        // Short and varied: a few apps, then earlier requests, best first.
        let ranked = sorted(out)
        let shownApps = ranked.filter(\.isApp).prefix(min(maxApps, limit))
        let shownPrompts = ranked.filter { !$0.isApp }.prefix(limit - shownApps.count)
        return sorted(Array(shownApps) + Array(shownPrompts)).map { s in
            var s = s
            s.words = qWords
            return s
        }
    }

    /// Best first; equal scores keep their order.
    private static func sorted(_ list: [ComposerSuggestion]) -> [ComposerSuggestion] {
        list.enumerated()
            .sorted { $0.element.score != $1.element.score ? $0.element.score > $1.element.score : $0.offset < $1.offset }
            .map(\.element)
    }

    // MARK: /like-app

    private static let likeTail = try? NSRegularExpression(pattern: #"(^|\s)/like-app\s+(["“]?)([^"”/\n]*)$"#, options: .caseInsensitive)

    /// After "/like-app " at the end of the box: your saved apps whose title fits, to complete
    /// the name being typed; nil when the box does not end in one.
    static func like(_ value: String, apps: [AppSummary]) -> [ComposerSuggestion]? {
        let ns = value as NSString
        guard let m = likeTail?.firstMatch(in: value, range: NSRange(location: 0, length: ns.length)) else { return nil }
        let typed = ns.substring(with: m.range(at: 3))
        let q = String(typed.drop { $0.isWhitespace }).lowercased()
        let trimmed = q.trimmingCharacters(in: .whitespaces)
        let qWords = words(q)
        var seen = Set<String>()
        var out: [ComposerSuggestion] = []
        for a in apps {
            let key = a.title.lowercased()
            guard !seen.contains(key) else { continue }
            // A whole title, then a space: the name is done.
            if !q.isEmpty, q.last?.isWhitespace == true, key == trimmed { return [] }
            let score = q.isEmpty ? 1 : matchScore(a.title, trimmed, qWords)
            guard score > 0 else { continue }
            seen.insert(key)
            out.append(ComposerSuggestion(kind: .like, text: a.title, fill: a.title, score: score, words: qWords))
        }
        return Array(sorted(out).prefix(8))
    }

    /// The box with a completed `/like-app` name, quoted when it is more than one word, and a space after it.
    static func fillLike(_ value: String, name: String) -> String {
        let ns = value as NSString
        guard let m = likeTail?.firstMatch(in: value, range: NSRange(location: 0, length: ns.length)) else { return value }
        let start = m.range(at: 2).location
        let plain = name.range(of: #"^[\p{L}\p{N}-]+$"#, options: .regularExpression) != nil
        return ns.substring(to: start) + (plain ? name : "“\(name)”") + " "
    }

    // MARK: showing

    /// `text` with the typed words in bold.
    static func highlighted(_ text: String, _ qWords: [String]) -> AttributedString {
        var ranges: [Range<String.Index>] = []
        for w in qWords where !w.isEmpty {
            var from = text.startIndex
            while from < text.endIndex, let r = text.range(of: w, options: [.caseInsensitive, .diacriticInsensitive], range: from..<text.endIndex) {
                ranges.append(r)
                from = r.upperBound
            }
        }
        guard !ranges.isEmpty else { return AttributedString(text) }
        ranges.sort { $0.lowerBound < $1.lowerBound }
        var merged: [Range<String.Index>] = []
        for r in ranges {
            if let last = merged.last, r.lowerBound <= last.upperBound {
                merged[merged.count - 1] = last.lowerBound..<max(last.upperBound, r.upperBound)
            } else {
                merged.append(r)
            }
        }
        var out = AttributedString()
        var at = text.startIndex
        for r in merged {
            out += AttributedString(String(text[at..<r.lowerBound]))
            var bold = AttributedString(String(text[r]))
            bold.inlinePresentationIntent = .stronglyEmphasized
            out += bold
            at = r.upperBound
        }
        out += AttributedString(String(text[at...]))
        return out
    }
}
