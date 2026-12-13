import SwiftUI
import WebKit

/// The first thing a new installation shows (and /welcome again): the desktop's intro animation
/// (ui/js/intro.js), played by a web view from `Runtime/intro.html`, which scripts/export-ios-intro.mjs makes
/// from the desktop's own files. It ends on a choice, the tour or the plain screen, and `done` gets it.
struct IntroView: View {
    let done: (Pick) -> Void

    enum Pick: String { case tour, skip }

    var body: some View {
        IntroWeb(done: done)
            .ignoresSafeArea()
            .background(Color(.systemBackground))
            .accessibilityIdentifier("intro")
            .task {
                // The message box behind takes the keyboard (and its bar over the skip button) at its own time, as
                // the stage appears or a sign-in ends; ask it to let go for the first seconds.
                for _ in 0..<8 {
                    UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
                    try? await Task.sleep(for: .milliseconds(400))
                }
            }
    }

    /// Played once on the very first start; `/welcome` and the Welcome tour in Settings play it again.
    static let seenKey = "introSeen"
    static var seen: Bool {
        get { UserDefaults.standard.bool(forKey: seenKey) }
        set { UserDefaults.standard.set(newValue, forKey: seenKey) }
    }

    /// The desktop's language code for the page's words: `pt-br`, `fr-ca`, `de-formal`, … or `en`.
    static var language: String {
        let id = (Bundle.main.preferredLocalizations.first ?? "en").lowercased()
        if id == "pt-br" || id.hasPrefix("fr-ca") { return id.hasPrefix("fr") ? "fr-ca" : "pt-br" }
        let base = String(id.prefix { $0 != "-" })
        return Tone.modelCode(base)
    }
}

private struct IntroWeb: UIViewRepresentable {
    let done: (IntroView.Pick) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(done: done) }

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        let controller = WKUserContentController()
        controller.addUserScript(WKUserScript(
            source: "window.INTRO_LANG = \(String(reflecting: IntroView.language));",
            injectionTime: .atDocumentStart, forMainFrameOnly: true))
        controller.add(context.coordinator, name: "intro")
        config.userContentController = controller
        let web = WKWebView(frame: .zero, configuration: config)
        web.isOpaque = false
        web.backgroundColor = .clear
        web.scrollView.isScrollEnabled = false
        web.scrollView.contentInsetAdjustmentBehavior = .never
        if let page = Bundle.main.url(forResource: "intro", withExtension: "html") {
            web.loadFileURL(page, allowingReadAccessTo: Bundle.main.bundleURL)
        }
        return web
    }

    func updateUIView(_ web: WKWebView, context: Context) {}

    static func dismantleUIView(_ web: WKWebView, coordinator: Coordinator) {
        web.configuration.userContentController.removeScriptMessageHandler(forName: "intro")
    }

    final class Coordinator: NSObject, WKScriptMessageHandler {
        let done: (IntroView.Pick) -> Void
        private var answered = false
        init(done: @escaping (IntroView.Pick) -> Void) { self.done = done }

        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
            guard !answered else { return }
            answered = true
            done(IntroView.Pick(rawValue: message.body as? String ?? "") ?? .skip)
        }
    }
}
