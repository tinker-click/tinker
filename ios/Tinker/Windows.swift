import SwiftUI
import UniformTypeIdentifiers

// The windows of an app on the stage, as on the desktop (ui/js/widgets/split.js):
// window 0 is the app, and the model (`split_ui`) or the person (Open Beside,
// dragging an app from the library) opens more beside it. On an iPad they are
// tiled like a split view, with dividers to drag and a bar on each window to
// move, swap and close it; a phone shows one at a time with tabs to switch.
// The tiling rules are the engine's (`Screen`, tinker_core::screen).

// MARK: tiling

/// How the windows are tiled (`tinker_core::screen::Node`): one window, or a
/// split that lays its children side by side or one above the other, each
/// with a share in percent.
indirect enum Tile: Equatable {
    case pane(Int)
    case split(down: Bool, sizes: [Double], children: [Tile])

    /// From `Screen.layoutJson()`.
    init(layoutJSON: String) {
        let layout = (try? JSONSerialization.jsonObject(with: Data(layoutJSON.utf8))) as? [String: Any]
        self = Tile(any: layout?["tree"]) ?? .pane(0)
    }

    private init?(any: Any?) {
        if let n = any as? NSNumber { self = .pane(n.intValue); return }
        guard let o = any as? [String: Any],
              let children = (o["children"] as? [Any])?.compactMap({ Tile(any: $0) }),
              let sizes = (o["sizes"] as? [NSNumber])?.map(\.doubleValue),
              sizes.count == children.count, children.count > 1 else { return nil }
        self = .split(down: (o["split"] as? String) == "down", sizes: sizes, children: children)
    }

    /// The same tiling with new sizes for the split at `path`.
    func resized(at path: [Int], sizes new: [Double]) -> Tile {
        guard case .split(let down, let sizes, let children) = self else { return self }
        guard let first = path.first else {
            return new.count == sizes.count ? .split(down: down, sizes: new, children: children) : self
        }
        guard first < children.count else { return self }
        var kids = children
        kids[first] = kids[first].resized(at: Array(path.dropFirst()), sizes: new)
        return .split(down: down, sizes: sizes, children: kids)
    }
}

/// Where each window and divider goes in a rectangle.
struct TileLayout {
    static let gap: CGFloat = 6

    /// A divider between children `after` and `after + 1` of the split at `path`.
    struct Divider: Identifiable {
        let path: [Int]
        let after: Int
        let down: Bool
        /// The gap it sits in.
        let rect: CGRect
        /// The split's length along its axis, gaps left out.
        let length: CGFloat
        let sizes: [Double]
        var id: String { path.map(String.init).joined(separator: ".") + "/\(after)" }
    }

    private(set) var frames: [Int: CGRect] = [:]
    private(set) var dividers: [Divider] = []

    init(_ tile: Tile, in rect: CGRect) {
        place(tile, rect, [])
    }

    private mutating func place(_ tile: Tile, _ r: CGRect, _ path: [Int]) {
        switch tile {
        case .pane(let n):
            frames[n] = r
        case .split(let down, let sizes, let children):
            let gap = Self.gap
            let total = max(0, (down ? r.height : r.width) - gap * CGFloat(children.count - 1))
            var at = down ? r.minY : r.minX
            for (i, child) in children.enumerated() {
                let length = total * sizes[i] / 100
                let cr = down
                    ? CGRect(x: r.minX, y: at, width: r.width, height: length)
                    : CGRect(x: at, y: r.minY, width: length, height: r.height)
                place(child, cr, path + [i])
                at += length
                if i < children.count - 1 {
                    let line = down
                        ? CGRect(x: r.minX, y: at, width: r.width, height: gap)
                        : CGRect(x: at, y: r.minY, width: gap, height: r.height)
                    dividers.append(Divider(path: path, after: i, down: down, rect: line, length: total, sizes: sizes))
                    at += gap
                }
            }
        }
    }
}

// MARK: the stage's windows

/// Window 0 and the extra windows. Every window keeps its place in one list,
/// so a web view is never rebuilt when the tiling changes (that would restart the app).
struct WindowsStage: View {
    @Environment(\.colorScheme) private var scheme
    @Environment(\.wideStage) private var wide
    let session: StageSession
    let shown: StageSession.Shown

    private struct Item: Identifiable {
        let id: String
        let index: Int
    }

    private var items: [Item] {
        [Item(id: "main-\(shown.version)-\(session.reloads)", index: 0)]
            + session.panes.enumerated().map { Item(id: $1.id.uuidString, index: $0 + 1) }
    }

    /// Tiled (iPad) or one at a time (phone).
    private var tiled: Bool { wide }

    var body: some View {
        let split = !session.panes.isEmpty
        VStack(spacing: 0) {
            GeometryReader { g in
                let rect = CGRect(origin: .zero, size: g.size)
                let layout = TileLayout(tiled && split ? session.tile : .pane(0), in: rect)
                ZStack(alignment: .topLeading) {
                    ForEach(items) { item in
                        let visible = tiled || item.index == session.page
                        let f = tiled ? layout.frames[item.index] ?? .zero : rect
                        StageWindow(session: session, shown: shown, index: item.index, chrome: tiled && split, size: f.size,
                                    visible: visible)
                            .frame(width: f.width, height: f.height)
                            .offset(x: f.minX, y: f.minY)
                            .opacity(visible ? 1 : 0)
                            .allowsHitTesting(visible)
                            .accessibilityHidden(!visible)
                    }
                    if tiled && split {
                        ForEach(layout.dividers) { d in DividerHandle(session: session, divider: d) }
                    }
                }
                .animation(.snappy(duration: 0.25), value: session.tile)
            }
            if !tiled && split { WindowTabs(session: session) }
        }
    }
}

/// One window: the app (0) or an extra one, with a bar while the screen is
/// split, and drop zones for windows and library apps on an iPad.
private struct StageWindow: View {
    @Environment(\.colorScheme) private var scheme
    @Environment(\.wideStage) private var wide
    @Environment(Workbench.self) private var workbench
    let session: StageSession
    let shown: StageSession.Shown
    let index: Int
    /// The bar with its title and actions (iPad, more than one window).
    let chrome: Bool
    let size: CGSize
    /// On screen (a phone shows one window at a time).
    let visible: Bool
    @State private var zone: DropZone?

    var body: some View {
        VStack(spacing: 0) {
            if chrome { WindowBar(session: session, index: index) }
            content
        }
        .clipShape(RoundedRectangle(cornerRadius: chrome ? 10 : 0))
        .overlay {
            if chrome { RoundedRectangle(cornerRadius: 10).strokeBorder(.quaternary) }
        }
        .overlay { if let zone { DropPreview(zone: zone) } }
        .onDrop(of: [.plainText], delegate: StageDrop(session: session, workbench: workbench, index: index,
                                                      size: size, enabled: wide, zone: $zone))
    }

    @ViewBuilder private var content: some View {
        if index == 0 {
            AppFrame(session: session, shown: shown, visible: visible)
        } else if index - 1 < session.panes.count {
            let pane = session.panes[index - 1]
            let dark = scheme == .dark
            let tokens = session.model.themes.current?.tokens(dark: dark) ?? [:]
            WidgetWebView(appID: shown.appID, html: pane.html,
                          onError: { session.widgetError("Window \(index): \($0)") },
                          bridge: session, theme: tokens, dark: dark, peerID: pane.id, visible: visible,
                          generation: pane.id.uuidString)
                .background(tokens["--tk-bg"].flatMap(Color.init(css:)) ?? .clear)
                .accessibilityIdentifier("window-\(index)")
        }
    }
}

/// A window's title, a handle to drag it onto another window, and its actions.
private struct WindowBar: View {
    @Environment(\.palette) private var palette
    let session: StageSession
    let index: Int

    private func name(_ n: Int) -> String {
        let t = n == 0 ? session.shown?.title ?? "" : (n - 1 < session.panes.count ? session.panes[n - 1].title : "")
        return t.isEmpty ? "Window \(n)" : t
    }

    private var others: [Int] { (0...session.panes.count).filter { $0 != index } }

    var body: some View {
        HStack(spacing: 6) {
            Label(name(index), systemImage: "line.3.horizontal")
                .font(.caption.weight(.semibold))
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
                .draggable(StageDrag.window(index)) {
                    Label(name(index), systemImage: "macwindow").padding(8).themedSurface(Capsule())
                }
            Menu {
                Menu("Move next to…") {
                    ForEach(others, id: \.self) { n in
                        Menu(name(n)) {
                            ForEach(WindowSide.allCases, id: \.self) { side in
                                Button(side.label) { session.moveWindow(index, beside: n, side: side) }
                            }
                        }
                    }
                }
                Menu("Swap with…") {
                    ForEach(others, id: \.self) { n in
                        Button(name(n)) { session.swapWindows(index, n) }
                    }
                }
                if index > 0 {
                    Divider()
                    Button("Close Window", systemImage: "xmark", role: .destructive) { session.closeWindow(index) }
                }
            } label: {
                Image(systemName: "ellipsis").frame(width: 28, height: 24).contentShape(Rectangle())
            }
            .accessibilityLabel("Window actions")
            .accessibilityIdentifier("window-actions-\(index)")
            if index > 0 {
                Button { session.closeWindow(index) } label: {
                    Image(systemName: "xmark").font(.caption.weight(.bold)).frame(width: 24, height: 24)
                }
                .accessibilityLabel("Close \(name(index))")
                .accessibilityIdentifier("window-close-\(index)")
            }
        }
        .padding(.leading, 10)
        .padding(.trailing, 4)
        .frame(height: 30)
        .background(palette?.surface ?? Color(.secondarySystemBackground))
    }
}

/// Drag to share the space between two windows (or adjust it with VoiceOver).
private struct DividerHandle: View {
    let session: StageSession
    let divider: TileLayout.Divider
    @State private var start: [Double]?

    var body: some View {
        let d = divider
        let reach: CGFloat = 22
        ZStack {
            Capsule()
                .fill(start == nil ? Color.secondary.opacity(0.35) : Color.accentColor)
                .frame(width: d.down ? 44 : 4, height: d.down ? 4 : 44)
        }
        .frame(width: d.down ? d.rect.width : reach, height: d.down ? reach : d.rect.height)
        .contentShape(Rectangle())
        .offset(x: d.down ? d.rect.minX : d.rect.midX - reach / 2, y: d.down ? d.rect.midY - reach / 2 : d.rect.minY)
        .hoverEffect(.highlight)
        .gesture(
            DragGesture(minimumDistance: 2, coordinateSpace: .global)
                .onChanged { g in
                    let base = start ?? d.sizes
                    if start == nil { start = d.sizes }
                    let moved = d.down ? g.translation.height : g.translation.width
                    session.previewResize(path: d.path, sizes: shifted(base, by: Double(moved / max(d.length, 1) * 100)))
                }
                .onEnded { g in
                    let base = start ?? d.sizes
                    start = nil
                    let moved = d.down ? g.translation.height : g.translation.width
                    session.resize(path: d.path, sizes: shifted(base, by: Double(moved / max(d.length, 1) * 100)))
                }
        )
        .accessibilityElement()
        .accessibilityLabel("Divider")
        .accessibilityIdentifier("divider-\(d.id)")
        .accessibilityValue("\(Int(d.sizes[d.after].rounded())) percent")
        .accessibilityAdjustableAction { direction in
            let step: Double = direction == .increment ? 10 : -10
            session.resize(path: d.path, sizes: shifted(d.sizes, by: step))
        }
    }

    /// Move `percent` from the child after the divider to the one before it.
    private func shifted(_ sizes: [Double], by percent: Double) -> [Double] {
        var s = sizes
        let a = divider.after, b = divider.after + 1
        guard b < s.count else { return s }
        let pair = s[a] + s[b], least = min(5, pair / 2)
        s[a] = min(max(s[a] + percent, least), pair - least)
        s[b] = pair - s[a]
        return s
    }
}

/// The phone shows one window at a time: tabs to switch.
private struct WindowTabs: View {
    @Environment(\.palette) private var palette
    let session: StageSession

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                tab(0, session.shown?.title ?? "")
                ForEach(Array(session.panes.enumerated()), id: \.element.id) { i, pane in tab(i + 1, pane.title) }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
        }
        .background(palette?.surface ?? Color(.secondarySystemBackground))
    }

    private func tab(_ n: Int, _ title: String) -> some View {
        let on = session.page == n
        return Button {
            session.page = n
        } label: {
            Text(title.isEmpty ? "Window \(n)" : title)
                .font(.subheadline.weight(on ? .semibold : .regular))
                .lineLimit(1)
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .background(on ? Color.accentColor.opacity(0.18) : Color.secondary.opacity(0.1), in: Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("window-tab-\(n)")
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

// MARK: dragging and dropping

/// What can be dropped on a window: another window, or an app from the library.
enum StageDrag {
    static func window(_ n: Int) -> String { "tinker-window:\(n)" }
    static func app(_ id: Int) -> String { "tinker-app:\(id)" }
}

/// Where on a window something is dropped: an edge puts it on that side, the middle swaps.
enum DropZone: Equatable {
    case side(WindowSide)
    case middle

    static func at(_ p: CGPoint, in size: CGSize) -> DropZone {
        guard size.width > 0, size.height > 0 else { return .middle }
        let x = p.x / size.width, y = p.y / size.height
        let edges: [(Double, WindowSide)] = [(x, .left), (1 - x, .right), (y, .above), (1 - y, .below)]
        let nearest = edges.min { $0.0 < $1.0 }!
        return nearest.0 < 0.25 ? .side(nearest.1) : .middle
    }
}

private struct DropPreview: View {
    let zone: DropZone

    var body: some View {
        GeometryReader { g in
            let w = g.size.width, h = g.size.height
            let r: CGRect = switch zone {
            case .middle: CGRect(x: 0, y: 0, width: w, height: h)
            case .side(.left): CGRect(x: 0, y: 0, width: w / 2, height: h)
            case .side(.right): CGRect(x: w / 2, y: 0, width: w / 2, height: h)
            case .side(.above): CGRect(x: 0, y: 0, width: w, height: h / 2)
            case .side(.below): CGRect(x: 0, y: h / 2, width: w, height: h / 2)
            }
            RoundedRectangle(cornerRadius: 10)
                .fill(Color.accentColor.opacity(0.18))
                .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Color.accentColor, lineWidth: 2))
                .frame(width: r.width, height: r.height)
                .offset(x: r.minX, y: r.minY)
        }
        .allowsHitTesting(false)
        .animation(.easeOut(duration: 0.15), value: zone)
    }
}

private struct StageDrop: DropDelegate {
    let session: StageSession
    let workbench: Workbench
    let index: Int
    let size: CGSize
    let enabled: Bool
    @Binding var zone: DropZone?

    func validateDrop(info: DropInfo) -> Bool { enabled && info.hasItemsConforming(to: [.plainText]) }

    func dropUpdated(info: DropInfo) -> DropProposal? {
        zone = DropZone.at(info.location, in: size)
        return DropProposal(operation: .move)
    }

    func dropExited(info: DropInfo) { zone = nil }

    func performDrop(info: DropInfo) -> Bool {
        let where_ = DropZone.at(info.location, in: size)
        zone = nil
        guard let provider = info.itemProviders(for: [.plainText]).first else { return false }
        let session = session, workbench = workbench, index = index
        _ = provider.loadObject(ofClass: NSString.self) { object, _ in
            guard let text = object as? String else { return }
            Task { @MainActor in session.drop(text, on: index, at: where_, workbench: workbench) }
        }
        return true
    }
}

extension StageSession {
    /// Something dropped on window `index`: a window is moved there (an edge) or
    /// swapped with it (the middle); a library app opens beside it.
    func drop(_ text: String, on index: Int, at zone: DropZone, workbench: Workbench) {
        if let n = Int(text.replacingOccurrences(of: "tinker-window:", with: "")), text.hasPrefix("tinker-window:") {
            guard n != index else { return }
            switch zone {
            case .middle: swapWindows(n, index)
            case .side(let side): moveWindow(n, beside: index, side: side)
            }
        } else if text.hasPrefix("tinker-app:"), let id = Int(text.dropFirst("tinker-app:".count)),
                  let app = workbench.summary(id) {
            if case .side(let side) = zone {
                openBeside(app, beside: index, side: side)
            } else {
                openBeside(app, beside: index, side: .right)
            }
        }
    }
}

extension WindowSide: CaseIterable {
    public static var allCases: [WindowSide] { [.right, .left, .below, .above] }

    var label: String {
        switch self {
        case .right: "To the right"
        case .left: "To the left"
        case .below: "Below"
        case .above: "Above"
        }
    }
}

// MARK: multitasking

/// The other open stages, beside the one in front (iPad, as the desktop's rail):
/// they keep working while parked, and a tap brings one back.
struct TaskRail: View {
    @Environment(\.palette) private var palette
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench

    var body: some View {
        ScrollView {
            VStack(spacing: 12) {
                ForEach(workbench.parked, id: \.self) { d in
                    if let s = workbench.existingSession(d) { item(d, s) }
                }
            }
            .padding(.vertical, 12)
        }
        .frame(width: 96)
        .background(palette?.surface ?? Color(.secondarySystemBackground))
        .overlay(alignment: .trailing) { Rectangle().fill(.quaternary).frame(width: 0.5) }
        .accessibilityIdentifier("task-rail")
    }

    private func item(_ d: Workbench.Destination, _ s: StageSession) -> some View {
        let title = s.title.isEmpty ? (s.prompts.first ?? "New app") : s.title
        let image = s.snapshot ?? s.shown?.appID.flatMap { model.thumbs[$0] }
        return Button {
            withAnimation(.snappy) { workbench.selection = d }
        } label: {
            VStack(spacing: 4) {
                AppPicture(title: title, image: image, cornerRadius: 8)
                    .frame(width: 72)
                    .overlay {
                        if s.busy {
                            ZStack {
                                RoundedRectangle(cornerRadius: 8).fill(.black.opacity(0.25))
                                ProgressView().tint(.white)
                            }
                        }
                    }
                Text(title).font(.caption2).lineLimit(2).multilineTextAlignment(.center)
            }
            .frame(width: 84)
        }
        .buttonStyle(.plain)
        .contextMenu {
            Button("Close", systemImage: "xmark", role: .destructive) { workbench.close(d) }
        }
        .accessibilityLabel(title)
        .accessibilityIdentifier("rail-item")
        .accessibilityValue(s.busy ? "working" : "")
    }
}
