import BackgroundTasks
import SwiftUI
import UserNotifications

// Checking the inbox on the library's server for apps people sent you, every few minutes
// (Settings > Check the inbox every, never fewer than 3; the desktop's `ui/js/inbox-watch.js`,
// Android's `InboxWatch`): a local notification when one arrives while Tinker is not on screen,
// a message at the bottom of the screen when it is. The apps already told about are kept on this
// device, so each one is told about once. Invitations to groups and requests to join yours count
// and are told about too, and while anything waits its count sits on the message box (Composer),
// which opens the inbox, as on the desktop.
//
// There is no push server, so the checks run where iOS lets them: on a timer while Tinker is
// open, and in the occasional background refresh iOS grants (`BGAppRefreshTask`, which iOS runs
// when it chooses, so a notification can come late). The checks never ask to sign in: signed
// out or offline, they just try again next time.

enum InboxWatch {
    static let minMinutes = 3
    static let maxMinutes = 24 * 60
    /// The background refresh's identifier (also in Info.plist, `BGTaskSchedulerPermittedIdentifiers`).
    static let refreshID = "com.gepsoft.tinker.inbox"

    private static let defaults = UserDefaults.standard

    static var minutes: Int {
        get { min(maxMinutes, max(minMinutes, defaults.object(forKey: "inboxCheckMinutes") as? Int ?? 10)) }
        set { defaults.set(min(maxMinutes, max(minMinutes, newValue)), forKey: "inboxCheckMinutes") }
    }

    /// Something waiting: an id of its own kind (an app's number, `gi<id>` for an invitation,
    /// `gr<id>` for a request to join) and what to say about it alone.
    struct Waiting {
        let id: String
        let say: String
    }

    /// Everything waiting: the apps sent to you, then the groups' invitations and requests.
    static func waiting(_ apps: [InboxItem], _ groups: GroupInbox) -> [Waiting] {
        let where_ = "\(String(localized: "Share")) > \(String(localized: "View Inbox"))"
        return apps.map { Waiting(id: String($0.id), say: String(localized: "\($0.sender) sent you “\($0.title)”. Open it from \(where_).")) }
            + groups.invitations.map { Waiting(id: "gi\($0.id)", say: String(localized: "\($0.sender) invited you to “\($0.groupName)”. Open it from \(where_).")) }
            + groups.requests.map { Waiting(id: "gr\($0.id)", say: String(localized: "\($0.sender) asks to join “\($0.groupName)”. Open it from \(where_).")) }
    }

    /// What is waiting, asked of the server: nil when it cannot be reached (try again next time).
    /// The groups' part counts as empty when only it fails, as on the desktop.
    static func load(_ client: APIClient) async -> [Waiting]? {
        guard let apps = try? await client.inbox(pictures: false) else { return nil }
        let groups = (try? await client.groupInbox()) ?? .empty
        return waiting(apps, groups)
    }

    private static func told() -> Set<String> {
        Set((defaults.string(forKey: "inbox.told") ?? "").split(separator: ",").map(String.init))
    }

    /// What arrived since the last check, told about once; what left the inbox is forgotten.
    static func fresh(_ items: [Waiting]) -> [Waiting] {
        let known = told()
        defaults.set(items.map(\.id).joined(separator: ","), forKey: "inbox.told")
        return items.filter { !known.contains($0.id) }
    }

    /// What to say about `fresh` (not empty).
    static func message(_ fresh: [Waiting]) -> String {
        guard fresh.count == 1, let one = fresh.first else { return String(localized: "Inbox: \(fresh.count) waiting") }
        return one.say
    }

    // MARK: permission and notifying

    /// Ask once, when the checks first start, for leave to notify. Saying no is respected: the
    /// news then shows only inside Tinker.
    static func askOnce() async {
        guard !defaults.bool(forKey: "askedNotifications") else { return }
        defaults.set(true, forKey: "askedNotifications")
        _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])
    }

    /// A local notification; false when notifications are not allowed (the caller says it in the app instead).
    static func notify(_ body: String) async -> Bool {
        let center = UNUserNotificationCenter.current()
        let allowed = await center.notificationSettings().authorizationStatus
        guard allowed == .authorized || allowed == .provisional else { return false }
        let content = UNMutableNotificationContent()
        content.title = String(localized: "Inbox")
        content.body = body
        content.sound = .default
        return (try? await center.add(UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil))) != nil
    }

    // MARK: while Tinker is in the background

    /// Register the refresh task (once, as the app launches).
    static func register() {
        BGTaskScheduler.shared.register(forTaskWithIdentifier: refreshID, using: nil) { task in
            guard let task = task as? BGAppRefreshTask else { return }
            scheduleRefresh()
            let work = Task {
                await checkInBackground()
                task.setTaskCompleted(success: true)
            }
            task.expirationHandler = { work.cancel() }
        }
    }

    /// Ask iOS for a background refresh after the chosen interval (it decides when, and may skip it).
    static func scheduleRefresh() {
        guard !UserDefaults.standard.bool(forKey: "libraryOnDevice") else { return }
        let request = BGAppRefreshTaskRequest(identifier: refreshID)
        request.earliestBeginDate = Date(timeIntervalSinceNow: TimeInterval(minutes * 60))
        try? BGTaskScheduler.shared.submit(request)
    }

    /// The check iOS runs in the background, with the saved session; nothing when signed out.
    private static func checkInBackground() async {
        guard !defaults.bool(forKey: "libraryOnDevice"),
              let token = Keychain.get("token"), !token.isEmpty,
              let base = try? APIClient.normalize(defaults.string(forKey: "serverURL") ?? "") else { return }
        guard let items = await load(APIClient(base: base, token: token)) else { return }
        let fresh = fresh(items)
        if !fresh.isEmpty { _ = await notify(message(fresh)) }
    }
}

/// The checks while Tinker is open: now, then every few minutes. One for the whole app, whatever
/// the number of windows.
@MainActor
final class InboxWatcher {
    static let shared = InboxWatcher()
    private var task: Task<Void, Never>?

    /// Start (or, with `restart`, start again) for a signed-in server library; stop for anything else.
    func sync(_ model: AppModel, restart: Bool = false) {
        guard model.phase == .ready, !model.onDevice else {
            task?.cancel()
            task = nil
            // Signed out, or a library on the device: no inbox, so no count.
            model.inboxWaiting = 0
            return
        }
        guard restart || task == nil else { return }
        task?.cancel()
        task = Task { [weak model] in
            await InboxWatch.askOnce()
            while !Task.isCancelled {
                guard let model else { return }
                await check(model)
                try? await Task.sleep(for: .seconds(InboxWatch.minutes * 60))
            }
        }
    }

    /// The inbox screen closed: count again what is left after accepting and declining.
    func recount(_ model: AppModel) {
        guard model.phase == .ready, !model.onDevice else { return }
        Task { await check(model) }
    }

    private func check(_ model: AppModel) async {
        guard let client = model.client, !model.offline, let items = await InboxWatch.load(client) else { return }
        model.inboxWaiting = items.count
        let fresh = InboxWatch.fresh(items)
        guard !fresh.isEmpty else { return }
        let body = InboxWatch.message(fresh)
        // On screen: a message at the bottom. Elsewhere: a notification, if the person allowed them.
        if UIApplication.shared.applicationState != .active, await InboxWatch.notify(body) { return }
        model.show(body)
    }
}
