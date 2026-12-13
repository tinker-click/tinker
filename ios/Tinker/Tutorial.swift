import SwiftUI

/// The "How it works" chip of the welcome tour (the desktop's ui/js/tutorial.js): a short animation on a
/// mock of the main screen. A fingertip shows where to tap, the request types itself, a real app made
/// earlier appears (Solar System, src-tauri/samples), gets changed, and the Share button lights up. At
/// the end it points at the sample chips. Nothing here needs a model. A tap anywhere stops it.
///
/// Differences from the desktop: a fingertip instead of a pointer, a mock screen in a full-screen cover
/// instead of the live one (the stage and message box stay untouched), and no "More…" gallery or
/// "Get started" chip to point at (the iOS welcome has neither).
struct TutorialView: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.reduceMotion) private var reduceMotion // Settings > Reduce motion (Motion.swift)
    @Environment(\.colorScheme) private var scheme

    @State private var typed = ""
    @State private var caption: String?
    @State private var thinking = false
    @State private var appShown = false
    @State private var demo = false
    @State private var smaller = false
    @State private var shareShown = false
    @State private var sharePulse = false
    @State private var shared = false
    @State private var chipsShown = false
    @State private var finger: CGPoint?
    @State private var taps = 0
    @State private var frames: [TutorialTarget: CGRect] = [:]

    /// The demo text is red, so it is clear it is not the person typing.
    private static let typedColor = Color(red: 0.86, green: 0.15, blue: 0.15)

    var body: some View {
        ZStack {
            Color(.systemBackground).ignoresSafeArea()
            VStack(spacing: 12) {
                header
                stage.frame(maxWidth: .infinity, maxHeight: .infinity)
                captionBubble
                messageBox
            }
            .padding(16)
            if let finger { fingertip(at: finger) }
            // A tap anywhere stops it; VoiceOver gets a button for that.
            Color.clear.contentShape(Rectangle()).ignoresSafeArea().onTapGesture { dismiss() }
                .accessibilityLabel("Tap anywhere to stop")
                .accessibilityAddTraits(.isButton)
                .accessibilityIdentifier("tutorial-close")
        }
        .coordinateSpace(name: tutorialSpace)
        .onPreferenceChange(FrameKey.self) { frames = $0 }
        .task { await play() }
    }

    // MARK: pieces

    private var header: some View {
        HStack {
            Text("Tap anywhere to stop").font(.footnote).foregroundStyle(.secondary)
            Spacer()
            if shareShown {
                Label("Share", systemImage: "square.and.arrow.up")
                    .font(.callout.weight(.semibold))
                    .padding(.horizontal, 14).padding(.vertical, 8)
                    .background(Color.accentColor, in: Capsule())
                    .foregroundStyle(.white)
                    .scaleEffect(sharePulse ? 1.15 : 1)
                    .target(.share)
                    .transition(.scale.combined(with: .opacity))
            }
        }
        .frame(minHeight: 36)
    }

    private var stage: some View {
        ZStack {
            if appShown {
                card.transition(.opacity.combined(with: .scale(scale: 0.96)))
            } else if thinking {
                VStack(spacing: 10) {
                    ProgressView()
                    Text("Thinking…").font(.callout).foregroundStyle(.secondary)
                }
            } else if chipsShown {
                VStack(spacing: 14) {
                    Image("Wordmark").resizable().scaledToFit().frame(maxWidth: 180)
                        .foregroundStyle(scheme == .dark ? Color(red: 0.95, green: 0.94, blue: 0.91) : Color(red: 0.06, green: 0.13, blue: 0.28))
                    VStack(spacing: 8) {
                        ForEach(Sample.all) { s in
                            Text("\(s.icon) \(s.chip)").font(.callout)
                                .padding(.horizontal, 14).padding(.vertical, 9)
                                .background(.thinMaterial, in: Capsule())
                        }
                    }
                    .target(.chips)
                }
                .transition(.opacity)
            } else {
                Image("Wordmark").resizable().scaledToFit().frame(maxWidth: 180)
                    .foregroundStyle(scheme == .dark ? Color(red: 0.95, green: 0.94, blue: 0.91) : Color(red: 0.06, green: 0.13, blue: 0.28))
                    .opacity(0.9)
            }
        }
    }

    /// The Solar System, as a card. "20% smaller" is a scale; the change itself is the app's own `#demo` state.
    private var card: some View {
        ZStack {
            if demo { WidgetWebView(appID: nil, html: Self.html(demo: true), dark: scheme == .dark).id("demo").transition(.opacity) }
            else { WidgetWebView(appID: nil, html: Self.html(demo: false), dark: scheme == .dark).id("first").transition(.opacity) }
        }
        .allowsHitTesting(false)
        .clipShape(RoundedRectangle(cornerRadius: 16))
        .overlay(RoundedRectangle(cornerRadius: 16).stroke(shared ? Color.accentColor.opacity(0.5) : Color.secondary.opacity(0.3), lineWidth: shared ? 4 : 1))
        .shadow(color: .black.opacity(0.2), radius: 16, y: 8)
        .scaleEffect(smaller ? 0.8 : 1)
        .accessibilityLabel(String(localized: "Solar System"))
    }

    private var captionBubble: some View {
        Text(caption ?? " ")
            .font(.callout.weight(.semibold))
            .multilineTextAlignment(.center)
            .padding(.horizontal, 16).padding(.vertical, 10)
            .frame(maxWidth: 420, minHeight: 56)
            .background(.thinMaterial, in: RoundedRectangle(cornerRadius: 18))
            .opacity(caption == nil ? 0 : 1)
            .accessibilityAddTraits(.updatesFrequently)
    }

    private var messageBox: some View {
        HStack(spacing: 10) {
            Text(typed.isEmpty ? " " : typed)
                .foregroundStyle(Self.typedColor)
                .lineLimit(3)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 14).padding(.vertical, 10)
                .frame(minHeight: 44)
                .background(Color(.secondarySystemBackground), in: RoundedRectangle(cornerRadius: 22))
                .target(.input)
            Image(systemName: "arrow.up.circle.fill")
                .font(.system(size: 36))
                .foregroundStyle(Color.accentColor)
                .scaleEffect(taps.isMultiple(of: 2) ? 1 : 0.88)
                .target(.send)
                .accessibilityHidden(true)
        }
    }

    private func fingertip(at p: CGPoint) -> some View {
        ZStack {
            Circle().stroke(Color.accentColor, lineWidth: 2).frame(width: 44, height: 44)
                .scaleEffect(taps.isMultiple(of: 2) ? 0.5 : 1.2).opacity(taps.isMultiple(of: 2) ? 0 : 0.9)
            Image(systemName: "hand.point.up.left.fill").font(.system(size: 34))
                .foregroundStyle(.primary)
                .shadow(color: .black.opacity(0.35), radius: 4, y: 3)
                .offset(x: 10, y: 14)
        }
        .position(p)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    // MARK: the animation

    /// The Solar System as shipped, with its three.js inline (it works offline) and, for `demo`, already
    /// changed ("zoom in on the Earth": the app reads `#demo` from the address).
    static func html(demo: Bool) -> String {
        func file(_ name: String, _ ext: String) -> String? {
            Bundle.main.url(forResource: name, withExtension: ext).flatMap { try? String(contentsOf: $0, encoding: .utf8) }
        }
        guard var html = file("solar-system", "html") else { return "<body></body>" }
        let cdn = #"<script src="https://cdnjs.cloudflare.com/ajax/libs/three.js/r128/three.min.js"></script>"#
        if let three = file("three.min", "js"), let range = html.range(of: cdn) {
            html.replaceSubrange(range, with: "<script>\(three)</script>")
        }
        if demo { html = html.replacingOccurrences(of: ##"location.hash==="#demo""##, with: "true") }
        return html
    }

    private func wait(_ ms: Int) async throws {
        try await Task.sleep(for: .milliseconds(reduceMotion ? min(ms, 600) : ms))
    }

    private func point(at target: TutorialTarget, say: String?, tap: Bool = false) async throws {
        if let r = frames[target] {
            withAnimation(.easeInOut(duration: reduceMotion ? 0.01 : 0.8)) { finger = CGPoint(x: r.midX, y: r.midY) }
        }
        if let say { withAnimation { caption = say } }
        try await wait(900)
        if tap {
            withAnimation(.easeOut(duration: 0.4)) { taps += 1 }
            try await wait(350)
        }
    }

    private func type(_ text: String, ms: Int) async throws {
        typed = ""
        for ch in text {
            typed.append(ch)
            try await wait(reduceMotion ? 0 : ms)
        }
    }

    private func play() async {
        do { try await run() } catch { return }
        dismiss()
    }

    private func run() async throws {
        // Let the layout settle so the targets have frames.
        try await Task.sleep(for: .milliseconds(400))

        // 1. Say what you want, in the message box.
        try await point(at: .input, say: String(localized: "Start here: tell Tinker.click what you want, in plain words"))
        try await type(String(localized: "Build me an accurate 3D model of the solar system"), ms: 90)
        try await wait(600)

        // 2. Send it; the app is built.
        try await point(at: .send, say: String(localized: "Press send…"), tap: true)
        typed = ""
        withAnimation { finger = nil; caption = nil; thinking = true }
        try await wait(1400)
        withAnimation(.easeOut(duration: 0.6)) { thinking = false; appShown = true }
        withAnimation { caption = String(localized: "And just like that, your app is ready!") }
        try await wait(2800)

        // 3. Ask for a change in the same box.
        try await point(at: .input, say: String(localized: "Want it different? Just ask again"))
        try await type(String(localized: "Make the application 20% smaller and zoom in on the Earth"), ms: 55)
        try await wait(500)
        try await point(at: .send, say: nil, tap: true)
        typed = ""
        withAnimation(.easeInOut(duration: 0.8)) { finger = nil; caption = nil; demo = true; smaller = true }
        try await wait(5000) // the Earth turning up close

        // 4. Share it.
        withAnimation(.spring) { shareShown = true }
        withAnimation(.easeInOut(duration: 0.5).repeatCount(3, autoreverses: true)) { sharePulse = true }
        try await wait(250)
        try await point(at: .share, say: String(localized: "Love it? Share it with the world in one click"), tap: true)
        withAnimation { shared = true }
        try await wait(2600)

        // 5. Back on the first screen: where the ready-made apps are.
        withAnimation(.easeInOut(duration: 0.6)) {
            finger = nil; caption = nil; appShown = false; shared = false; shareShown = false; sharePulse = false
            smaller = false; demo = false; chipsShown = true
        }
        try await wait(900)
        try await point(at: .chips, say: String(localized: "Tap one of these to see a ready-made app"))
        try await wait(3200)
    }
}

// MARK: targets

private enum TutorialTarget: Hashable { case input, send, share, chips }
private let tutorialSpace = "tutorial"

private struct FrameKey: PreferenceKey {
    static var defaultValue: [TutorialTarget: CGRect] = [:]
    static func reduce(value: inout [TutorialTarget: CGRect], nextValue: () -> [TutorialTarget: CGRect]) {
        value.merge(nextValue()) { $1 }
    }
}

private extension View {
    /// Report this view's frame in the tutorial's space, for the fingertip to find.
    func target(_ id: TutorialTarget) -> some View {
        background(GeometryReader { g in
            Color.clear.preference(key: FrameKey.self, value: [id: g.frame(in: .named(tutorialSpace))])
        })
    }
}
