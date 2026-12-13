import SwiftUI
import UIKit

// The desktop's thinking animation (ui/fire.js): a swirl of thin, glowing light trails, like a
// long-exposure photo of a spun sparkler, in the theme's two fire colours. Shown while pictures a
// person added are made fit to store.

/// The fire's two colours: the theme's `--fire` and `--fire-2` (themes.json's `fire`), as RGB.
struct FireColors: Equatable {
    var base: (r: Double, g: Double, b: Double)
    var hot: (r: Double, g: Double, b: Double)

    static func == (a: FireColors, b: FireColors) -> Bool {
        a.base == b.base && a.hot == b.hot
    }

    /// The desktop's own (ui/css/base.css), for a theme without them.
    static func standard(dark: Bool) -> FireColors {
        dark ? FireColors(css: "#ff7a3d", "#ffc07a")! : FireColors(css: "#d9532b", "#f5a65b")!
    }

    /// From two `#rrggbb` (or `#rgb`) colours; nil for anything else.
    init?(css base: String, _ hot: String) {
        guard let b = Self.rgb(base), let h = Self.rgb(hot) else { return nil }
        self.base = b
        self.hot = h
    }

    private static func rgb(_ css: String) -> (r: Double, g: Double, b: Double)? {
        var hex = css.trimmingCharacters(in: .whitespaces)
        guard hex.hasPrefix("#") else { return nil }
        hex.removeFirst()
        if hex.count == 3 { hex = hex.map { "\($0)\($0)" }.joined() }
        guard hex.count == 6, let n = UInt32(hex, radix: 16) else { return nil }
        return (Double((n >> 16) & 0xff) / 255, Double((n >> 8) & 0xff) / 255, Double(n & 0xff) / 255)
    }

    /// Between the two (`m` 0 is the base, 1 the hot one), at `alpha`.
    func mix(_ m: Double, alpha: Double) -> Color {
        Color(.sRGB, red: base.r + (hot.r - base.r) * m, green: base.g + (hot.g - base.g) * m,
              blue: base.b + (hot.b - base.b) * m, opacity: min(max(alpha, 0), 1))
    }
}

extension Theme {
    /// The fire's two colours in this theme, when it has them.
    func fireColors(dark: Bool) -> FireColors? {
        guard let pair = fire?[dark ? "dark" : "light"], pair.count == 2 else { return nil }
        return FireColors(css: pair[0], pair[1])
    }
}

/// One light trail; the same 56 every time, as fire.js makes them.
private struct Strand {
    let r, squash, tilt, speed, start, span, amp: Double
    let k: Int
    let phase, drift, width, mix, alpha: Double

    static let all: [Strand] = {
        var seed: Int64 = 7
        func rnd() -> Double {
            seed = (seed * 16807) % 2147483647
            return Double(seed) / 2147483647
        }
        func between(_ a: Double, _ b: Double) -> Double { a + (b - a) * rnd() }
        return (0..<56).map { _ in
            let r = between(0.38, 0.92)
            let squash = between(0.8, 1)
            let tilt = between(0, .pi)
            let speed = between(0.12, 0.55) * (rnd() < 0.8 ? 1 : -1)
            let start = between(0, .pi * 2)
            let span = between(1.4, 2.2) * .pi
            let amp = between(0.02, 0.13)
            let k = 2 + Int(rnd() * 3)
            let phase = between(0, .pi * 2)
            let drift = between(0.2, 0.8)
            let width = between(0.5, 1.5)
            let mix = rnd()
            let alpha = between(0.3, 0.95)
            return Strand(r: r, squash: squash, tilt: tilt, speed: speed, start: start, span: span, amp: amp, k: k,
                          phase: phase, drift: drift, width: width, mix: mix, alpha: alpha)
        }
    }()
}

/// The swirl, `size` across. Still (drawn once) with Reduce Motion on.
struct FireView: View {
    var size: CGFloat = 200
    @Environment(\.palette) private var palette
    @Environment(\.colorScheme) private var scheme
    @Environment(\.reduceMotion) private var reduceMotion // Settings > Reduce motion (Motion.swift)
    @State private var start = Date()

    var body: some View {
        let colors = palette?.fire ?? .standard(dark: scheme == .dark)
        Group {
            if reduceMotion {
                swirl(at: 0.6, colors)
            } else {
                TimelineView(.animation) { timeline in
                    swirl(at: timeline.date.timeIntervalSince(start), colors)
                }
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    private func swirl(at t: Double, _ colors: FireColors) -> some View {
        Canvas { context, canvas in
            Self.draw(&context, size: canvas, t: t, colors: colors)
        }
        // Its own layer, so the strands add up with each other (fire.js's "lighter") and not with the screen beneath.
        .drawingGroup()
    }

    private static func draw(_ context: inout GraphicsContext, size: CGSize, t: Double, colors: FireColors) {
        // fire.js draws on 440 × 440; here the same, scaled to the canvas.
        let scale = min(size.width, size.height) / 440
        let half = 220 * scale
        let center = CGPoint(x: size.width / 2, y: size.height / 2)
        // A slow heartbeat, 0..1: the swirl breathes in size, brightness and glow.
        let pulse = 0.5 + 0.5 * sin(t * 2.6)
        // The haze under the strands swells with the pulse.
        let outer = half * (0.9 + 0.08 * pulse)
        let haze = Gradient(stops: [
            .init(color: colors.mix(0, alpha: 0), location: 0.3 / (0.9 + 0.08 * pulse)),
            .init(color: colors.mix(0, alpha: 0.08 + 0.14 * pulse), location: 0.3 / (0.9 + 0.08 * pulse) + (1 - 0.3 / (0.9 + 0.08 * pulse)) * 0.6),
            .init(color: colors.mix(0, alpha: 0), location: 1),
        ])
        context.fill(Path(ellipseIn: CGRect(x: center.x - outer, y: center.y - outer, width: outer * 2, height: outer * 2)),
                     with: .radialGradient(haze, center: center, startRadius: 0, endRadius: outer))
        context.blendMode = .plusLighter
        let glow = 1 + 0.6 * pulse
        let chunks = 4, per = 18
        let radius = half * 0.9
        for s in Strand.all {
            let cosT = cos(s.tilt), sinT = sin(s.tilt)
            let head = s.start + s.speed * t
            for c in 0..<chunks {
                var path = Path()
                for j in 0...per {
                    let f = Double(c * per + j) / Double(chunks * per)
                    let a = head - s.span * f // the trail fades behind its head
                    let r = s.r * (1 + 0.04 * pulse) * (1 + s.amp * sin(Double(s.k) * a + s.phase + t * s.drift))
                    let x = cos(a) * r * radius
                    let y = sin(a) * r * s.squash * radius
                    let p = CGPoint(x: center.x + x * cosT - y * sinT, y: center.y + x * sinT + y * cosT)
                    if j == 0 { path.move(to: p) } else { path.addLine(to: p) }
                }
                let fade = 1 - Double(c) / Double(chunks)
                let alpha = s.alpha * fade * fade * (0.8 + 0.2 * pulse)
                let width = s.width * (0.6 + 0.4 * fade) * (1 + 0.25 * pulse) * scale
                // The glow fire.js gets from a canvas shadow: a wide faint stroke under the thin bright one.
                context.stroke(path, with: .color(colors.mix(s.mix, alpha: alpha * 0.22)),
                               style: StrokeStyle(lineWidth: width * 4 * glow, lineCap: .round))
                context.stroke(path, with: .color(colors.mix(s.mix, alpha: alpha)),
                               style: StrokeStyle(lineWidth: max(width, 0.6), lineCap: .round))
            }
        }
    }
}

/// The fire over what is beneath, faded behind it, with `label` under it ("Processing image…"); what
/// is beneath takes no taps meanwhile, so nothing moves under the work. A tap goes to `onTap` instead,
/// when there is one (lifting the veil over an app while the model works).
struct FireVeil: View {
    var label: String?
    var onTap: (() -> Void)?
    @Environment(\.palette) private var palette

    var body: some View {
        ZStack {
            (palette?.bg ?? Color(uiColor: .systemBackground)).opacity(0.62)
            VStack(spacing: 12) {
                FireView(size: 180)
                if let label { Text(label).font(.callout).foregroundStyle(.secondary) }
            }
        }
        .contentShape(Rectangle())
        .onTapGesture { onTap?() }
        .transition(.opacity)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("processing-pictures")
    }
}
