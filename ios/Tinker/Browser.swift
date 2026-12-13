import SwiftUI
import WebKit

// Web pages and second windows, as on the desktop (src-tauri/src/browser.rs and
// popups.rs).
//
// - The browser: a page an app or the model opens (`tinker.browse`, `open_url`)
//   shows on the stage, over the app, with an address bar. The app keeps
//   running beneath it and is back when the page closes.
// - Popups: an app's `window.open("", name)` gives it a blank window to fill
//   (a presenter view, a display for another screen). It opens as a sheet; on
//   an iPad it can move to a window of its own, to put beside Tinker or on
//   another display. Popups only show `about:` pages and open nothing further;
//   they close with the app that opened them.

// MARK: the browser

@MainActor
@Observable
final class BrowserPage: NSObject, WKNavigationDelegate, WKUIDelegate {
    let webView: WKWebView
    private(set) var url: URL?
    private(set) var title = ""
    private(set) var loading = false
    private(set) var progress = 0.0
    private(set) var canGoBack = false
    private(set) var canGoForward = false
    @ObservationIgnored private var observers: [NSKeyValueObservation] = []

    init(url: URL) {
        let config = WKWebViewConfiguration()
        config.allowsInlineMediaPlayback = true
        webView = WKWebView(frame: .zero, configuration: config)
        super.init()
        webView.navigationDelegate = self
        webView.uiDelegate = self
        webView.allowsBackForwardNavigationGestures = true
        if #available(iOS 16.4, *) { webView.isInspectable = true }
        observers = [
            webView.observe(\.url) { [weak self] w, _ in self?.update { $0.url = w.url } },
            webView.observe(\.title) { [weak self] w, _ in self?.update { $0.title = w.title ?? "" } },
            webView.observe(\.isLoading) { [weak self] w, _ in self?.update { $0.loading = w.isLoading } },
            webView.observe(\.estimatedProgress) { [weak self] w, _ in self?.update { $0.progress = w.estimatedProgress } },
            webView.observe(\.canGoBack) { [weak self] w, _ in self?.update { $0.canGoBack = w.canGoBack } },
            webView.observe(\.canGoForward) { [weak self] w, _ in self?.update { $0.canGoForward = w.canGoForward } },
        ]
        load(url)
    }

    /// Key-value changes arrive on the main thread.
    nonisolated private func update(_ change: @escaping @MainActor (BrowserPage) -> Void) {
        MainActor.assumeIsolated { change(self) }
    }

    func load(_ url: URL) {
        self.url = url
        webView.load(URLRequest(url: url))
    }

    /// What someone typed in the address bar: an address, or words to search for.
    func go(_ typed: String) {
        let typed = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !typed.isEmpty else { return }
        if let address = try? normalizeUrl(input: typed), let url = URL(string: address) {
            load(url)
        }
    }

    func stopOrReload() {
        if loading { webView.stopLoading() } else { webView.reload() }
    }

    // Only web pages; never file:, javascript: or other apps' schemes. Mail and
    // phone links go to their apps.
    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void) {
        let scheme = action.request.url?.scheme?.lowercased() ?? ""
        if ["http", "https", "about", "blob", "data"].contains(scheme) {
            decisionHandler(.allow)
        } else {
            if ["mailto", "tel", "sms", "facetime"].contains(scheme), let url = action.request.url {
                UIApplication.shared.open(url)
            }
            decisionHandler(.cancel)
        }
    }

    /// Links that want a new window open here instead.
    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                 for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        if let url = action.request.url, ["http", "https"].contains(url.scheme?.lowercased() ?? "") {
            load(url)
        }
        return nil
    }
}

// MARK: saving the page as an app

extension AppModel {
    /// Turn the page on screen into a library app, as the desktop's `/save-app` does on
    /// its browser view: a small launcher, titled with the page's host, that opens the
    /// page in the browser (the engine makes it: `webPageApp`). One saved already is reused.
    func saveWebPage(_ url: URL?) async {
        guard let url else { return show(String(localized: "There is no page to save.")) }
        guard config.role.createsApps else { return show(AppModel.noNewApps) }
        await perform(String(localized: "Could not save the page")) {
            let page = try webPageApp(url: url.absoluteString)
            let existing = try await call { try await $0.findByHTML(page.html) }
            if existing == nil {
                _ = try await call { try await $0.insertApp(prompt: page.title, title: page.title, html: page.html,
                                                            provider: "", model: "", language: "") }
            }
            await refresh()
            show(existing == nil ? String(localized: "\(page.title) is in your library now.")
                                 : String(localized: "\(page.title) is in your library already."))
        }
    }
}

/// The page on the stage, with its address bar: at the top on an iPad, at the
/// bottom on a phone (where the thumb is, as in Safari).
struct BrowserPane: View {
    let page: BrowserPage
    let close: () -> Void
    @Environment(\.horizontalSizeClass) private var size
    @Environment(\.palette) private var palette
    @Environment(AppModel.self) private var model
    @State private var address = ""
    @FocusState private var editing: Bool

    var body: some View {
        VStack(spacing: 0) {
            if size == .regular { bar; Divider() }
            WebViewHost(view: page.webView)
                .overlay(alignment: .top) {
                    if page.loading {
                        ProgressView(value: max(page.progress, 0.05)).progressViewStyle(.linear).tint(.accentColor)
                    }
                }
            if size != .regular { Divider(); bar }
        }
        .background(palette?.surface ?? Color(.systemBackground))
        .onAppear { address = page.url?.absoluteString ?? "" }
        .onChange(of: page.url) { _, url in if !editing { address = url?.absoluteString ?? "" } }
    }

    private var bar: some View {
        HStack(spacing: 14) {
            Button { page.webView.goBack() } label: { Image(systemName: "chevron.backward") }
                .disabled(!page.canGoBack)
                .accessibilityLabel("Back")
            Button { page.webView.goForward() } label: { Image(systemName: "chevron.forward") }
                .disabled(!page.canGoForward)
                .accessibilityLabel("Forward")
            TextField("Address", text: $address)
                .textFieldStyle(.roundedBorder)
                .keyboardType(.webSearch)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.go)
                .focused($editing)
                .onSubmit { page.go(address) }
                .accessibilityIdentifier("browser-address")
            Button { page.stopOrReload() } label: { Image(systemName: page.loading ? "xmark" : "arrow.clockwise") }
                .accessibilityLabel(page.loading ? "Stop loading" : "Reload")
            if model.config.role.createsApps {
                Button { Task { await model.saveWebPage(page.url) } } label: { Image(systemName: "plus.app") }
                    .accessibilityLabel("Save the page as an app")
                    .accessibilityIdentifier("browser-save")
            }
            Button {
                if let url = page.url { UIApplication.shared.open(url) }
            } label: { Image(systemName: "safari") }
                .accessibilityLabel("Open in Safari")
            Button(action: close) { Image(systemName: "xmark.circle.fill").symbolRenderingMode(.hierarchical) }
                .accessibilityLabel("Close the page")
                .keyboardShortcut("w", modifiers: [.command, .shift])
        }
        .font(.body.weight(.medium))
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
    }
}

/// A web view made elsewhere, shown here.
struct WebViewHost: UIViewRepresentable {
    let view: WKWebView
    func makeUIView(context: Context) -> WKWebView { view }
    func updateUIView(_ uiView: WKWebView, context: Context) {}
}

// MARK: popups

@MainActor
@Observable
final class Popup: NSObject, Identifiable, WKNavigationDelegate, WKUIDelegate {
    let id = UUID().uuidString
    let webView: WKWebView
    private(set) var title = ""
    /// Shown in a window of its own (iPad) rather than a sheet.
    var ownWindow = false
    private(set) var closed = false
    @ObservationIgnored weak var sheet: UIViewController?
    @ObservationIgnored private var observer: NSKeyValueObservation?

    init(configuration: WKWebViewConfiguration) {
        webView = WKWebView(frame: .zero, configuration: configuration)
        super.init()
        webView.navigationDelegate = self
        webView.uiDelegate = self
        if #available(iOS 16.4, *) { webView.isInspectable = true }
        observer = webView.observe(\.title) { [weak self] w, _ in
            MainActor.assumeIsolated { self?.title = w.title ?? "" }
        }
    }

    var heading: String { title.isEmpty ? String(localized: "Window") : title }

    func close() {
        guard !closed else { return }
        closed = true
        sheet?.dismiss(animated: true)
        webView.stopLoading()
        Popups.shared.remove(self)
    }

    // Blank pages only: the app fills them itself.
    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void) {
        decisionHandler(action.request.url?.scheme?.lowercased() == "about" ? .allow : .cancel)
    }

    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                 for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? { nil }

    /// The app called `close()` on it, or the app that opened it went away.
    func webViewDidClose(_ webView: WKWebView) { close() }
}

/// Every open popup, across the stages and windows.
@MainActor
@Observable
final class Popups {
    static let shared = Popups()
    /// Open popups at most, across all apps (as on the desktop).
    static let max = 8
    /// The scene a popup moves to (TinkerApp).
    static let windowID = "popup"

    private(set) var open: [Popup] = []

    func popup(_ id: String) -> Popup? { open.first { $0.id == id } }

    /// A new popup for `configuration` (WebKit's, from the opener), or nil when
    /// there are too many. Shown as a sheet once WebKit has it.
    func make(configuration: WKWebViewConfiguration, model: AppModel) -> Popup? {
        guard open.count < Self.max else { return nil }
        let popup = Popup(configuration: configuration)
        open.append(popup)
        DispatchQueue.main.async {
            guard !popup.closed else { return }
            let host = UIHostingController(rootView: PopupSheet(popup: popup).themedApp().environment(model))
            host.modalPresentationStyle = .pageSheet
            host.sheetPresentationController?.detents = [.medium(), .large()]
            host.sheetPresentationController?.prefersGrabberVisible = true
            popup.sheet = host
            Presenter.present(host)
        }
        return popup
    }

    func remove(_ popup: Popup) { open.removeAll { $0 === popup } }

    /// Close these (their app closed).
    func close(_ popups: [Popup]) { popups.forEach { $0.close() } }
}

private struct PopupSheet: View {
    let popup: Popup
    @Environment(\.openWindow) private var openWindow
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            WebViewHost(view: popup.webView)
                .ignoresSafeArea(.container, edges: .bottom)
                .navigationTitle(popup.heading)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Close") { popup.close() }
                    }
                    if UIApplication.shared.supportsMultipleScenes {
                        ToolbarItem(placement: .primaryAction) {
                            Button {
                                popup.ownWindow = true
                                dismiss()
                                openWindow(id: Popups.windowID, value: popup.id)
                            } label: { Label("Open in a new window", systemImage: "macwindow.badge.plus") }
                        }
                    }
                }
        }
        // Swiped away: the window closes, unless it moved to a window of its own.
        .onDisappear { if !popup.ownWindow { popup.close() } }
    }
}

/// A popup in a window of its own (iPad).
struct PopupScene: View {
    let id: String
    @Environment(\.dismissWindow) private var dismissWindow

    var body: some View {
        let popup = Popups.shared.popup(id)
        Group {
            if let popup, !popup.closed {
                NavigationStack {
                    WebViewHost(view: popup.webView)
                        .ignoresSafeArea(.container, edges: .bottom)
                        .navigationTitle(popup.heading)
                        .navigationBarTitleDisplayMode(.inline)
                }
            } else {
                ContentUnavailableView("This window has closed", systemImage: "macwindow",
                                       description: Text("The app that opened it is no longer running."))
            }
        }
        .onChange(of: popup?.closed ?? true) { _, closed in if closed { dismissWindow() } }
    }
}
