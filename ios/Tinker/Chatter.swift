import SwiftUI

// The chatter box (the desktop's ui/js/stage/chatter.js): tapping the busy badge opens a small
// live view of what the model is streaming (thinking, text, tool calls), "Waiting for the
// model…" until something comes, and it closes when the turn ends. The engine keeps only the
// tail of the few rows that fit (`chatterRows`, ffi/src/debug.rs), and this polls it only while
// open, so a long answer costs the screen nothing.

struct ChatterBox: View {
    @State private var rows: [ChatterRow] = []
    @State private var version: UInt64 = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if rows.isEmpty {
                Text("Waiting for the model…").italic().foregroundStyle(.secondary)
            }
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Rectangle().fill(Self.color(row.kind)).frame(width: 2)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(Self.label(row)).font(.caption2).textCase(.uppercase).foregroundStyle(.secondary)
                        Text(row.text.suffix(400)).font(.caption.monospaced()).lineLimit(5)
                    }
                }
            }
        }
        .font(.caption)
        .frame(maxWidth: 520, alignment: .leading)
        .padding(10)
        .themedSurface(RoundedRectangle(cornerRadius: 12))
        .accessibilityIdentifier("chatter")
        .task {
            chatterOpen(on: true)
            while !Task.isCancelled {
                let snap = chatterRows(version: version)
                if snap.version != version {
                    version = snap.version
                    rows = snap.rows
                }
                try? await Task.sleep(for: .milliseconds(150))
            }
        }
        .onDisappear { chatterOpen(on: false) }
    }

    private static func label(_ row: ChatterRow) -> String {
        switch row.kind {
        case "tool": row.name.isEmpty ? String(localized: "tool call") : String(localized: "tool call · \(row.name)")
        case "thinking": String(localized: "thinking")
        default: String(localized: "text")
        }
    }

    private static func color(_ kind: String) -> Color {
        switch kind {
        case "thinking": .purple
        case "tool": .orange
        default: .secondary
        }
    }
}
