import SwiftUI

/// The model's answers as readable text: headings, paragraphs, lists, quotes
/// and code blocks, with inline styles and links, in Dynamic Type sizes.
/// (`AttributedString` alone keeps block markup as plain text.)
struct MarkdownView: View {
    let text: String

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ForEach(Array(Self.blocks(text).enumerated()), id: \.offset) { _, block in
                view(block)
            }
        }
        .textSelection(.enabled)
    }

    enum Block: Equatable {
        case heading(Int, String)
        case paragraph(String)
        case bullets([String])
        case numbered([String])
        case quote(String)
        case code(String)
    }

    @ViewBuilder private func view(_ block: Block) -> some View {
        switch block {
        case .heading(let level, let t):
            Markdown(text: t).font(level == 1 ? .title2.bold() : level == 2 ? .title3.bold() : .headline)
                .padding(.top, 4)
        case .paragraph(let t):
            Markdown(text: t)
        case .bullets(let items):
            list(items) { _ in "•" }
        case .numbered(let items):
            list(items) { "\($0 + 1)." }
        case .quote(let t):
            Markdown(text: t)
                .foregroundStyle(.secondary)
                .padding(.leading, 12)
                .overlay(alignment: .leading) { Rectangle().fill(.quaternary).frame(width: 3) }
        case .code(let t):
            ScrollView(.horizontal, showsIndicators: false) {
                Text(t).font(.callout.monospaced()).padding(12)
            }
            .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 10))
        }
    }

    private func list(_ items: [String], marker: @escaping (Int) -> String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(Array(items.enumerated()), id: \.offset) { n, item in
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(marker(n)).foregroundStyle(.secondary).monospacedDigit()
                    Markdown(text: item)
                }
            }
        }
    }

    /// Split the text into blocks, line by line.
    static func blocks(_ text: String) -> [Block] {
        var out: [Block] = []
        var paragraph: [String] = []
        var items: [String] = []
        var numbered = false
        var code: [String]?

        func flushParagraph() {
            if !paragraph.isEmpty { out.append(.paragraph(paragraph.joined(separator: "\n"))) }
            paragraph = []
        }
        func flushList() {
            if !items.isEmpty { out.append(numbered ? .numbered(items) : .bullets(items)) }
            items = []
        }

        for raw in text.components(separatedBy: "\n") {
            let line = raw.trimmingCharacters(in: .whitespaces)
            if line.hasPrefix("```") {
                if let c = code {
                    out.append(.code(c.joined(separator: "\n")))
                    code = nil
                } else {
                    flushParagraph(); flushList()
                    code = []
                }
                continue
            }
            if code != nil { code?.append(raw); continue }
            if line.isEmpty { flushParagraph(); flushList(); continue }
            if let h = line.firstIndex(where: { $0 != "#" }), line.hasPrefix("#"),
               line[h] == " ", line.distance(from: line.startIndex, to: h) <= 6 {
                flushParagraph(); flushList()
                out.append(.heading(line.distance(from: line.startIndex, to: h), String(line[h...]).trimmingCharacters(in: .whitespaces)))
                continue
            }
            if line.hasPrefix("> ") {
                flushParagraph(); flushList()
                out.append(.quote(String(line.dropFirst(2))))
                continue
            }
            if line.hasPrefix("- ") || line.hasPrefix("* ") || line.hasPrefix("+ ") {
                flushParagraph()
                if numbered { flushList() }
                numbered = false
                items.append(String(line.dropFirst(2)))
                continue
            }
            if let dot = line.firstIndex(of: "."), line[..<dot].allSatisfy(\.isNumber), !line[..<dot].isEmpty,
               line[line.index(after: dot)...].hasPrefix(" ") {
                flushParagraph()
                if !numbered { flushList() }
                numbered = true
                items.append(String(line[line.index(dot, offsetBy: 2)...]))
                continue
            }
            if !items.isEmpty {
                // A wrapped list item.
                items[items.count - 1] += " " + line
                continue
            }
            paragraph.append(line)
        }
        if let c = code { out.append(.code(c.joined(separator: "\n"))) }
        flushParagraph(); flushList()
        return out
    }
}

/// One block of Markdown: inline styles and links, line breaks kept.
struct Markdown: View {
    let text: String

    var body: some View {
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        let attributed = (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
        Text(attributed)
    }
}
