import UIKit
import WebKit

/// Parked apps keep running, as on the desktop (`ui/js/stage/tasks.js`): when a stage
/// leaves the screen (another app takes the iPad stage, a phone app is dismissed) its
/// web views are not torn down. They move to an invisible spot at the bottom of the key
/// window, still attached so their timers, audio and widgets keep going, and the stage
/// takes the very same web view back when it returns: nothing reloads.
///
/// Memory: only the most recently parked `limit` web views stay alive; the older ones
/// are let go and reload when their stage comes back (as before this existed).
@MainActor
final class LiveWebs {
    static let shared = LiveWebs()

    /// Web views kept running off screen at once.
    static let limit = 4

    final class Entry {
        let web: WKWebView
        let coordinator: WidgetWebView.Coordinator
        let key: String
        let html: String
        let peer: UUID
        /// The representable (its coordinator) that shows the web view now. SwiftUI may build the
        /// new host before it dismantles the old one: only the current host may park it.
        var holder: ObjectIdentifier?
        init(web: WKWebView, coordinator: WidgetWebView.Coordinator, key: String, html: String, peer: UUID) {
            self.web = web
            self.coordinator = coordinator
            self.key = key
            self.html = html
            self.peer = peer
        }
    }

    /// Web views on screen or parked, by the window's address.
    private var entries: [UUID: Entry] = [:]
    /// Parked ones, most recent first.
    private var parked: [UUID] = []
    private var lot: UIView?

    private init() {
        // Short of memory, the parked pages go first (their stages reload on return).
        NotificationCenter.default.addObserver(forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.parked.forEach { self?.discard($0) } }
        }
    }

    /// The web view a window had when it left, if it is still the same page.
    func take(peer: UUID, key: String, html: String, holder: ObjectIdentifier) -> Entry? {
        purge()
        guard let e = entries[peer] else { return nil }
        parked.removeAll { $0 == peer }
        guard e.key == key, e.html == html, e.coordinator.bridge != nil else {
            discard(peer)
            return nil
        }
        e.web.removeFromSuperview()
        e.holder = holder
        return e
    }

    /// A window's web view is on screen (new or taken back): remember it.
    func register(_ e: Entry) { entries[e.peer] = e }

    /// The window left the screen. Keep its web view running if its stage is still open.
    /// Returns whether it was kept (otherwise the caller tears it down).
    func park(peer: UUID, web: WKWebView, holder: ObjectIdentifier) -> Bool {
        purge()
        // Another host has taken the web view since: leave it be.
        if let e = entries[peer], e.web === web, let current = e.holder, current != holder { return true }
        // Not this web view's entry (a newer page took its place): the caller tears its own down.
        guard let e = entries[peer], e.web === web else { return false }
        guard e.coordinator.bridge != nil, let lot = parkingLot() else {
            discard(peer)
            return false
        }
        web.accessibilityElementsHidden = true
        lot.addSubview(web)
        web.frame = lot.bounds
        parked.removeAll { $0 == peer }
        parked.insert(peer, at: 0)
        while parked.count > Self.limit { discard(parked.removeLast()) }
        return true
    }

    /// A stage closed (or its apps changed): let its web views go.
    func purge() {
        for peer in parked where entries[peer]?.coordinator.bridge == nil { discard(peer) }
    }

    /// Tear a web view down for good.
    func discard(_ peer: UUID) {
        parked.removeAll { $0 == peer }
        guard let e = entries.removeValue(forKey: peer) else { return }
        e.web.removeFromSuperview()
        e.coordinator.tearDown(e.web)
    }

    var parkedCount: Int { parked.count }

    /// An invisible view under everything in the key window: attached, so WebKit keeps the
    /// pages running, but never seen or touched.
    private func parkingLot() -> UIView? {
        if let lot, lot.window != nil { return lot }
        let window = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows)
            .first { $0.isKeyWindow } ?? UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }.flatMap(\.windows).first
        guard let window else { return nil }
        let v = UIView(frame: window.bounds)
        v.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        v.alpha = 0
        v.isUserInteractionEnabled = false
        v.isAccessibilityElement = false
        v.accessibilityElementsHidden = true
        window.insertSubview(v, at: 0)
        lot = v
        return v
    }
}
