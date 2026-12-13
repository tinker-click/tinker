import Combine
import SwiftUI
import WebKit

/// Runs a saved app the way the desktop does: the same runtime (`window.tinker`,
/// theme tokens, the `tk` kit) is put at the top of the page, and the calls the
/// page makes reach the host through a message handler.
///
/// The runtime talks to `parent.postMessage`. Here the page is top level, so
/// `parent` is the page itself; a small shim forwards those messages to Swift,
/// and the answers come back as `window.postMessage`.
struct WidgetWebView: UIViewRepresentable {
    /// Its library row; storage is kept per app. `nil` until a new app is saved.
    let appID: Int?
    let html: String
    /// An error the app reported (uncaught, or through the runtime).
    var onError: (String) -> Void = { _ in }
    /// The app has loaded (its picture can be taken).
    var onLoaded: (WKWebView) -> Void = { _ in }
    /// Handles the app's `tinker` calls.
    var bridge: StageSession?
    /// The theme's `--tk-*` tokens for the current appearance, and that appearance.
    var theme: [String: String] = [:]
    var dark = false
    /// The app is locked to the screen's height but needs this many points to
    /// show everything (see `Fit`).
    var onNeedsHeight: (CGFloat) -> Void = { _ in }
    /// Its address among the stage's windows (`tinker.peer`); `nil`: the only one.
    var peerID: UUID?
    /// On screen (a phone keeps the other windows running, out of sight and out of
    /// VoiceOver's reach: reading a hidden page would wake its process each time).
    var visible = true
    /// Changes when the page must start afresh (a new version, Restart); with the same
    /// `html` and `peerID`, a parked web view is taken back instead (LiveWebs.swift).
    var generation = ""
    /// An older version on trial (the history's Try): it reads no saved data, keeps
    /// nothing it saves, and reaches nothing beyond the SoundFont.
    var trial = false
    /// Publish's Preview as a visitor: the page answers its own calls as the published page
    /// would (`Runtime.inject(_:visitorPictures:shares:)`); nothing reaches the app or the device.
    var visitor: Visitor?
    struct Visitor {
        /// `publishVisitorPictures`' JSON.
        let pictures: String
        let shares: Bool
        /// What the app asked for that the page cannot give, by kind (`missingKind`), so far.
        var onMissed: ([String: Int]) -> Void
    }

    func makeCoordinator() -> Coordinator {
        let c = Coordinator(appID: appID, onError: onError, onLoaded: onLoaded, onNeedsHeight: onNeedsHeight)
        c.trial = trial || visitor != nil
        c.onMissed = visitor?.onMissed
        c.bridge = bridge
        c.peerID = peerID
        c.theme = (theme, dark)
        return c
    }

    func makeUIView(context: Context) -> WKWebView {
        // A stage that was parked comes back to its running page.
        if let peerID, bridge != nil, let live = LiveWebs.shared.take(peer: peerID, key: generation, html: html, holder: ObjectIdentifier(context.coordinator)) {
            context.coordinator.adopted = live.coordinator
            live.coordinator.measureSoon()
            return live.web
        }
        let config = WKWebViewConfiguration()
        config.allowsInlineMediaPlayback = true
        config.mediaTypesRequiringUserActionForPlayback = []
        // A page's own full screen (`element.requestFullscreen()`, a game's or a video's button), as the
        // desktop's frames allow and Android's FullScreen.kt gives: over everything until the page leaves it.
        config.preferences.isElementFullscreenEnabled = true
        let proxy = ScriptProxy(context.coordinator)
        config.userContentController.add(proxy, name: "tenkts")
        // The synthesizer and the SoundFont behind tk.synth load from here (SoundFonts.swift).
        config.setURLSchemeHandler(SoundFontScheme.shared, forURLScheme: SoundFontStore.scheme)
        let web = StageWebView(frame: .zero, configuration: config)
        web.onHeightChange = { [weak coordinator = context.coordinator] in coordinator?.measureSoon() }
        web.navigationDelegate = context.coordinator
        web.uiDelegate = context.coordinator
        web.isOpaque = false
        web.backgroundColor = .clear
        web.scrollView.backgroundColor = .clear
        web.scrollView.contentInsetAdjustmentBehavior = .automatic
        if #available(iOS 16.4, *) { web.isInspectable = true }
        context.coordinator.web = web
        if let peerID, bridge != nil {
            let entry = LiveWebs.Entry(web: web, coordinator: context.coordinator, key: generation, html: html, peer: peerID)
            entry.holder = ObjectIdentifier(context.coordinator)
            LiveWebs.shared.register(entry)
        }
        // The page is served from the tinker-sf scheme (SoundFonts.swift), so it can load the synthesizer and the font
        // from there as its own origin; the scheme counts as a secure context, which audio worklets need.
        let page = visitor.map { Runtime.inject(html, visitorPictures: $0.pictures, shares: $0.shares) } ?? Runtime.inject(html)
        web.loadHTMLString(page, baseURL: URL(string: "\(SoundFontStore.scheme)://widget/"))
        return web
    }

    func updateUIView(_ web: WKWebView, context: Context) {
        let coordinator = context.coordinator.adopted ?? context.coordinator
        coordinator.appID = appID
        coordinator.onError = onError
        coordinator.onLoaded = onLoaded
        coordinator.onNeedsHeight = onNeedsHeight
        coordinator.bridge = bridge
        coordinator.setTheme(theme, dark: dark)
        if web.accessibilityElementsHidden == visible { web.accessibilityElementsHidden = !visible }
    }

    static func dismantleUIView(_ web: WKWebView, coordinator: Coordinator) {
        let live = coordinator.adopted ?? coordinator
        // Off the screen but not closed: the page keeps running (LiveWebs.swift).
        if let peer = live.livePeer, LiveWebs.shared.park(peer: peer, web: web, holder: ObjectIdentifier(coordinator)) { return }
        live.tearDown(web)
    }

    // Avoids the retain cycle between the web view and its message handler.
    private final class ScriptProxy: NSObject, WKScriptMessageHandler {
        weak var target: Coordinator?
        init(_ t: Coordinator) { target = t }
        func userContentController(_ c: WKUserContentController, didReceive m: WKScriptMessage) {
            // Only the app's own page talks to the bridge: not a frame inside it, and not a
            // page it navigated to (WidgetWebView.isAppOrigin).
            guard m.frameInfo.isMainFrame, WidgetWebView.isAppOrigin(m.frameInfo.securityOrigin) else { return }
            target?.receive(m.body)
        }
    }

    /// The origin app pages are served from (`tinker-sf://widget/`, see makeUIView).
    static func isAppOrigin(_ origin: WKSecurityOrigin) -> Bool {
        origin.protocol == SoundFontStore.scheme && origin.host == "widget"
    }

    @MainActor
    final class Coordinator: NSObject, WKNavigationDelegate, WKUIDelegate, PeerEndpoint {
        var appID: Int?
        var peerID: UUID?
        var trial = false
        /// Preview as a visitor: the counts of what the page refused (`WidgetWebView.Visitor`).
        var onMissed: (([String: Int]) -> Void)?
        var onError: (String) -> Void
        var onLoaded: (WKWebView) -> Void
        var onNeedsHeight: (CGFloat) -> Void
        weak var bridge: StageSession?
        weak var web: WKWebView?
        /// The coordinator of a parked page this one took back; it keeps handling the page.
        var adopted: Coordinator?
        /// The window's address, while its web view is kept by LiveWebs.
        var livePeer: UUID? { peerID }
        /// The app's MIDI ports, once it asked (Midi.swift).
        private var midi: MidiOwner?
        private var measuring: DispatchWorkItem?
        private var loaded = false

        init(appID: Int?, onError: @escaping (String) -> Void, onLoaded: @escaping (WKWebView) -> Void,
             onNeedsHeight: @escaping (CGFloat) -> Void) {
            self.appID = appID
            self.onError = onError
            self.onLoaded = onLoaded
            self.onNeedsHeight = onNeedsHeight
            super.init()
            fontWatch = NotificationCenter.default.publisher(for: .soundFontChanged).sink { [weak self] _ in
                self?.post(["__tenkts": "soundfont"])
            }
            zoomWatch = NotificationCenter.default.publisher(for: .stageZoomChanged).sink { [weak self] _ in
                if let web = self?.web { StageZoom.apply(to: web) }
            }
        }

        /// Close the page for good: its popups, and the link to this handler.
        func tearDown(_ web: WKWebView) {
            midi?.shutDown()
            adopted?.midi?.shutDown()
            Popups.shared.close(popups)
            web.configuration.userContentController.removeScriptMessageHandler(forName: "tenkts")
        }

        // MARK: fitting

        /// Measure once the layout has settled (after loading, and when the web view
        /// changes height: the app's layout follows its viewport).
        func measureSoon(after delay: TimeInterval = 0.25) {
            guard loaded else { return }
            measuring?.cancel()
            let work = DispatchWorkItem { [weak self] in self?.measure() }
            measuring = work
            DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
        }

        private func measure() {
            web?.evaluateJavaScript(Fit.script) { [weak self] result, _ in
                guard let self, let need = (result as? NSNumber)?.doubleValue, need > 0 else { return }
                self.onNeedsHeight(CGFloat(need))
            }
        }

        // MARK: messages from the page

        func receive(_ body: Any) {
            guard let text = body as? String,
                  let data = text.data(using: .utf8),
                  let msg = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let kind = msg["__tenkts"] as? String else { return }
            switch kind {
            case "ready":
                ready = true
                sendTheme()
                if let peerID, let bridge {
                    bridge.peerReady(peerID, self)
                } else {
                    send(["__tenkts": "peer-state", "index": 0, "count": 1, "role": "main", "open": false])
                }
            case "peer":
                // A message for the stage's other windows.
                if let peerID, let bridge {
                    bridge.relayPeer(from: peerID, payload: msg["payload"] ?? NSNull(), to: msg["to"] as? Int)
                }
            case "call":
                handleCall(msg)
            case "visitor-missed":
                if let counts = msg["counts"] as? [String: Int] { onMissed?(counts) }
            case "error":
                if let message = msg["message"] as? String, !message.isEmpty { onError(message) }
            default:
                break // keys have no meaning here
            }
        }

        /// The theme the page has (or gets once it is ready).
        var theme: ([String: String], Bool) = ([:], false)
        private var ready = false
        /// The person chose another SoundFont: the page swaps it in under the running app.
        private var fontWatch: AnyCancellable?
        private var zoomWatch: AnyCancellable?

        /// A new theme or appearance: the page restyles itself live (`tenkts-theme`).
        func setTheme(_ tokens: [String: String], dark: Bool) {
            guard tokens != theme.0 || dark != theme.1 else { return }
            theme = (tokens, dark)
            if ready { sendTheme() }
        }

        private func sendTheme() {
            send(["__tenkts": "theme", "tokens": theme.0, "dark": theme.1])
        }

        /// A relayed message, or the windows' state (`PeerEndpoint`).
        func post(_ message: [String: Any]) { send(message) }

        private func send(_ message: [String: Any]) {
            guard let data = try? JSONSerialization.data(withJSONObject: message),
                  let json = String(data: data, encoding: .utf8) else { return }
            web?.evaluateJavaScript("window.postMessage(\(json), '*')", completionHandler: nil)
        }

        private func handleCall(_ msg: [String: Any]) {
            guard let id = msg["id"] else { return }
            let method = msg["method"] as? String ?? ""
            let args = msg["args"] as? [String: Any] ?? [:]
            func reply(_ value: Any?) { send(["__tenkts": "result", "id": id, "ok": true, "value": value ?? NSNull()]) }
            func fail(_ text: String) { send(["__tenkts": "result", "id": id, "ok": false, "error": text]) }

            if trial {
                switch method {
                case "storage_get", "storage_set": return reply(nil) // starts with nothing, keeps nothing
                case "soundfont_current": return reply(SoundFontStore.shared.pageInfo())
                default: return fail(String(localized: "Not available while trying an older version."))
                }
            }
            // Everything goes to the stage the app runs on (Bridge.swift).
            guard let bridge else { return fail("This app is not on a stage.") }
            let appID = appID
            if method.hasPrefix("midi_"), midi == nil {
                let owner = MidiOwner()
                owner.post = { [weak self] in self?.post($0) }
                midi = owner
            }
            let midi = midi
            Task { @MainActor in
                do {
                    let value = try await bridge.handle(method, args, appID: appID, midi: midi)
                    // Only JSON goes back to the page.
                    if let value, !JSONSerialization.isValidJSONObject(["v": value]) {
                        return fail("The answer could not be sent to the app.")
                    }
                    reply(value)
                } catch {
                    fail(describe(error))
                }
            }
        }

        // MARK: navigation

        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                     decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
            // The first load is the app, and frames inside it load as the page's CSP allows. After
            // that the page itself never navigates away: a page it went to would get the bridge.
            // Links the person taps open in the stage's browser; navigations a script starts
            // (`location = …`, which WebKit reports as .other) are dropped.
            let url = action.request.url
            let mainFrame = action.targetFrame?.isMainFrame ?? true
            if !loaded || !mainFrame || url?.scheme == "about" || action.navigationType == .reload
                || Self.sameDocument(url, webView.url) {
                decisionHandler(.allow)
                return
            }
            if action.navigationType == .linkActivated, let url {
                if ["http", "https"].contains(url.scheme ?? "") {
                    if let bridge { bridge.openBrowser(url) } else { UIApplication.shared.open(url) }
                } else if url.scheme == "mailto" {
                    UIApplication.shared.open(url)
                }
            }
            decisionHandler(.cancel)
        }

        /// A move within the page (`#anchor`), not to another page.
        static func sameDocument(_ a: URL?, _ b: URL?) -> Bool {
            guard let a, let b, var x = URLComponents(url: a, resolvingAgainstBaseURL: false),
                  var y = URLComponents(url: b, resolvingAgainstBaseURL: false) else { return false }
            x.fragment = nil
            y.fragment = nil
            return x == y
        }

        /// The page's process ended (out of memory, a crash): start it again, and report it.
        func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
            midi?.shutDown()
            ErrorReports.shared.add("ios-webview", "An app's web content process ended.", context: "app \(appID.map(String.init) ?? "unsaved")")
            webView.reload()
        }

        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            if !loaded { onLoaded(webView) }
            loaded = true
            StageZoom.apply(to: webView)
            measureSoon(after: 0.2)
            // Fonts and scripts can change the layout after loading.
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.2) { [weak self] in self?.measure() }
        }

        /// `window.open`: a web address opens in the stage's browser (the
        /// runtime sends those through `browse`, with approval, so only links get
        /// here); a blank window is a popup the app fills (Browser.swift).
        func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                     for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
            let url = action.request.url
            let scheme = url?.scheme?.lowercased() ?? ""
            if let url, ["http", "https"].contains(scheme) {
                if let bridge { bridge.openBrowser(url) } else { UIApplication.shared.open(url) }
                return nil
            }
            guard scheme.isEmpty || scheme == "about", let model = bridge?.model,
                  let popup = Popups.shared.make(configuration: configuration, model: model) else { return nil }
            popups.append(popup)
            return popup.webView
        }

        /// The popups this app opened; they close with it.
        var popups: [Popup] = []

        /// The runtime asks the user (`media_access`) before the page reaches the
        /// camera or microphone, so the page's own request is granted here.
        func webView(_ webView: WKWebView, requestMediaCapturePermissionFor origin: WKSecurityOrigin,
                     initiatedByFrame frame: WKFrameInfo, type: WKMediaCaptureType,
                     decisionHandler: @escaping (WKPermissionDecision) -> Void) {
            decisionHandler(.grant)
        }

        func webView(_ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String,
                     initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping () -> Void) {
            present(title: nil, message: message, actions: [("OK", .default, { completionHandler() })])
        }

        func webView(_ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String,
                     initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping (Bool) -> Void) {
            present(title: nil, message: message, actions: [
                ("Cancel", .cancel, { completionHandler(false) }),
                ("OK", .default, { completionHandler(true) }),
            ])
        }

        private func present(title: String?, message: String, actions: [(String, UIAlertAction.Style, () -> Void)]) {
            guard let top = web?.window?.rootViewController?.topMost else { actions.last?.2(); return }
            let alert = UIAlertController(title: title, message: message, preferredStyle: .alert)
            for (label, style, run) in actions { alert.addAction(.init(title: label, style: style) { _ in run() }) }
            top.present(alert, animated: true)
        }
    }
}

/// A web view that says when its height changes, so the app can be measured again.
final class StageWebView: WKWebView {
    var onHeightChange: () -> Void = {}
    private var lastHeight: CGFloat = 0

    override func layoutSubviews() {
        super.layoutSubviews()
        if abs(bounds.height - lastHeight) > 0.5 {
            lastHeight = bounds.height
            onHeightChange()
        }
    }
}

/// Apps made on a large desktop window are often locked to the screen's height
/// (`html, body { height: 100%; overflow: hidden }`, or a `100vh` box that cuts
/// off what does not fit), so on a shorter stage their bottom is out of reach.
/// This finds the height such an app needs; the stage then gives it that much
/// and scrolls it. A page that scrolls by itself, or fits, needs nothing (0).
enum Fit {
    static let script = """
    (() => {
      const vh = window.innerHeight, de = document.documentElement, b = document.body;
      if (!b || vh < 50) return 0;
      const clips = (el) => { const o = getComputedStyle(el).overflowY; return o === "hidden" || o === "clip"; };
      let need = 0;
      // The page cannot scroll, but its content is taller than the screen.
      if (clips(de) || clips(b)) need = Math.max(de.scrollHeight, b.scrollHeight);
      // A box (nearly) the screen's height that cuts off what does not fit.
      const boxes = [b, ...b.children];
      for (const c of b.children) boxes.push(...c.children);
      for (const el of boxes) {
        const r = el.getBoundingClientRect();
        if (r.height >= vh * 0.8 && clips(el) && el.scrollHeight > el.clientHeight + 4) {
          need = Math.max(need, vh + el.scrollHeight - el.clientHeight);
        }
      }
      // More than this is not a layout that ran short: it is content kept off screen.
      return need > vh + 4 && need < vh * 3 ? Math.ceil(need) : 0;
    })()
    """
}

private extension UIViewController {
    var topMost: UIViewController { presentedViewController?.topMost ?? self }
}

/// Mirrors `widgets.rs::inject`: the runtime goes at the top of `<head>`.
/// The engine's prompt test asks for each app it shows as a page that stands on its own.
final class StandalonePages: PageMaker, @unchecked Sendable {
    func standalone(html: String) -> String { Runtime.standalone(html) }
}

enum Runtime {
    private static func resource(_ name: String, _ ext: String) -> String {
        guard let url = Bundle.main.url(forResource: name, withExtension: ext),
              let text = try? String(contentsOf: url, encoding: .utf8) else { return "" }
        return text
    }

    // Sends the runtime's `parent.postMessage` calls (which land on this very
    // window) to Swift, and nothing else.
    private static let shim = """
    window.addEventListener("message", function (e) {
      var m = e.data;
      if (e.source !== window || !m || typeof m !== "object") return;
      if (["call", "ready", "error", "key", "peer"].indexOf(m.__tenkts) < 0) return;
      window.webkit.messageHandlers.tenkts.postMessage(JSON.stringify(m));
    });
    """

    // Same policy as the desktop: no network from the app itself; the page may load the
    // SoundFont synthesizer and the current font from the tinker-sf scheme (tk.synth), and the
    // microphone worklet that SpeechRecognition makes from a Blob.
    private static let csp = "default-src 'none'; "
        + "script-src 'unsafe-inline' 'unsafe-eval' tinker-sf: blob: https://cdn.jsdelivr.net https://cdnjs.cloudflare.com https://unpkg.com https://esm.sh; "
        + "style-src 'unsafe-inline' https://cdn.jsdelivr.net https://cdnjs.cloudflare.com https://unpkg.com https://fonts.googleapis.com; "
        + "font-src data: https://fonts.gstatic.com https://cdn.jsdelivr.net https://cdnjs.cloudflare.com; "
        + "img-src data: blob:; media-src data: blob:; worker-src blob:; connect-src tinker-sf:; form-action 'none'; base-uri 'none'"

    private static let preludeHead: String = {
        let css = resource("widget_runtime", "css") + resource("widget_kit", "css")
        return "<meta charset=\"utf-8\">"
            + "<meta http-equiv=\"Content-Security-Policy\" content=\"\(csp)\">"
            + "<meta name=\"viewport\" content=\"width=device-width,initial-scale=1,viewport-fit=cover\">"
            + "<style>\(css)</style>"
    }()

    private static let prelude: String = preludeHead + preludeScripts

    private static let preludeScripts: String = {
        "<script>\(shim)</script>"
            + "<script>\(resource("widget_runtime", "js"))</script>"
            + "<script>\(resource("widget_kit", "js"))</script>"
    }()

    /// The renderer of OpenUI apps (`openui_renderer.js`, built by `tools/openui`): only
    /// pages that carry an openui-lang program get it, after the runtime and the kit.
    private static func openui(_ html: String) -> String {
        isOpenui(html: html) ? "<script>\(resource("openui_renderer", "js"))</script>" : ""
    }

    /// For a page the model wrote privacy placeholders into: the script that shows their real
    /// values on screen (`AppModel.revealScript`, set at start). The page as kept keeps them.
    nonisolated(unsafe) static var reveal: ((String) -> String?)?

    static func inject(_ html: String) -> String { insert(prelude + (reveal?(html) ?? "") + openui(html), into: html) }

    /// Publish's Preview as a visitor: the page as `inject` makes it, but its calls are answered
    /// in the page itself, the way the published page answers them (`visitorBridge`, the desktop's
    /// ui/js/publish-preview.js, copied in by build-ios-core.sh). `pictures` is the JSON
    /// `publishVisitorPictures` gives; `shares`: the page takes answers from its visitors. What the
    /// app asked for and the page would refuse goes to Swift as `visitor-missed`, with the counts.
    static func inject(_ html: String, visitorPictures pictures: String, shares: Bool) -> String {
        // The module's exports become plain declarations of this script.
        let bridge = resource("publish_preview", "js").replacingOccurrences(of: "export function", with: "function")
        let data = pictures.replacingOccurrences(of: "</", with: "<\\/")
        // Before the usual shim, so a call is answered here and never reaches Swift.
        let script = """
        (function () {
        \(bridge)
        var visitor = visitorBridge(\(data), \(shares), function () {
          window.webkit.messageHandlers.tenkts.postMessage(JSON.stringify({ __tenkts: "visitor-missed", counts: visitor.missed() }));
        });
        window.addEventListener("message", function (e) {
          var m = e.data;
          if (e.source !== window || !m || typeof m !== "object" || m.__tenkts !== "call") return;
          e.stopImmediatePropagation();
          var reply = function (r) { r.__tenkts = "result"; r.id = m.id; window.postMessage(r, "*"); };
          Promise.resolve()
            .then(function () { return visitor.bridge(String(m.method), m.args || {}); })
            .then(function (value) { reply({ ok: true, value: value === undefined ? null : value }); },
                  function (err) { reply({ ok: false, error: String((err && err.message) || err) }); });
        });
        })();
        """
        return insert(preludeHead + "<script>\(script)</script>" + preludeScripts + openui(html), into: html)
    }

    /// A page that stands on its own in any browser (the desktop's
    /// `widgets::standalone`): the theme tokens, the kit and a background, but
    /// no `window.tenkts` bridge.
    static func standalone(_ html: String) -> String {
        let css = resource("widget_runtime", "css") + resource("widget_kit", "css")
        let head = "<meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">"
            + "<style>\(css)\nhtml{background:var(--tk-bg)}</style>\(SoundFontStore.standaloneScript(for: html))"
            + "<script>\(resource("widget_kit", "js"))</script>"
        return insert(head + openui(html), into: html)
    }

    private static func insert(_ prelude: String, into html: String) -> String {
        // ASCII-only lowercasing keeps every offset the same as in `html`.
        let lower = String(html.map { $0.isASCII ? Character($0.lowercased()) : $0 })
        let doctype = lower.trimmingCharacters(in: .whitespacesAndNewlines).hasPrefix("<!doctype") ? "" : "<!doctype html>"
        for tag in ["<head", "<html"] {
            guard let start = lower.range(of: tag),
                  let close = lower.range(of: ">", range: start.upperBound..<lower.endIndex) else { continue }
            let offset = lower.distance(from: lower.startIndex, to: close.upperBound)
            let at = html.index(html.startIndex, offsetBy: offset)
            let before = html[..<at], after = html[at...]
            return tag == "<head"
                ? "\(doctype)\(before)\(prelude)\(after)"
                : "\(doctype)\(before)<head>\(prelude)</head>\(after)"
        }
        return "<!doctype html><html><head>\(prelude)</head><body>\(html)</body></html>"
    }
}


extension Notification.Name {
    static let stageZoomChanged = Notification.Name("tinker.stageZoomChanged")
}

/// Zooming the stage's apps (⌘+, ⌘− and ⌘0, as on the desktop): the app is laid out in a smaller
/// viewport and drawn larger, as a browser's own zoom does.
enum StageZoom {
    static let steps: [Double] = [0.5, 0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3]
    private static let key = "stage.zoom"

    static var current: Double {
        let saved = UserDefaults.standard.double(forKey: key)
        return steps.contains(saved) ? saved : 1
    }

    /// One step in (+1) or out (−1), or back to 100% (0). Answers the new zoom.
    @discardableResult
    static func step(_ dir: Int) -> Double {
        let at = steps.firstIndex(of: current) ?? steps.firstIndex(of: 1)!
        let next = dir == 0 ? 1 : steps[min(max(at + dir, 0), steps.count - 1)]
        if next != current {
            if next == 1 { UserDefaults.standard.removeObject(forKey: key) } else { UserDefaults.standard.set(next, forKey: key) }
            NotificationCenter.default.post(name: .stageZoomChanged, object: nil)
        }
        return next
    }

    static func apply(to web: WKWebView) {
        let zoom = current
        if #available(iOS 18.0, *) {
            if web.pageZoom != zoom { web.pageZoom = zoom }
        } else {
            web.evaluateJavaScript("document.documentElement.style.zoom = '\(zoom)'")
        }
    }
}
