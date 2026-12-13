import UIKit
import UserNotifications

/// A request that ends while the person is in another app: it keeps running for as long as iOS
/// lets an app finish its work in the background, and its end is said with a notification titled
/// with the stage's name, as the desktop (`notify_turn_end`) and Android (`TurnNotice`) do.
/// Nothing is shown while Tinker is on screen, or when the person stopped the request.
@MainActor
enum TurnNotice {
    /// The work a request holds open in the background; end it with `ended`.
    final class Hold {
        fileprivate var task = UIBackgroundTaskIdentifier.invalid
    }

    /// A request starts: ask once for leave to notify (the inbox's checks ask the same), and
    /// hold the work open should the person leave Tinker while it runs.
    static func started() -> Hold {
        Task { await InboxWatch.askOnce() }
        let hold = Hold()
        hold.task = UIApplication.shared.beginBackgroundTask(withName: "Tinker request") {
            // iOS's time is up: the request goes on when Tinker is opened again.
            MainActor.assumeIsolated { release(hold) }
        }
        return hold
    }

    /// The request ended: say so if Tinker is not on screen (unless it was stopped), then let go.
    static func ended(_ hold: Hold, title: String, failed: Bool, stopped: Bool) {
        let away = UIApplication.shared.applicationState != .active
        guard away, !stopped else { return release(hold) }
        Task {
            await notify(title: title, failed: failed)
            release(hold)
        }
    }

    private static func release(_ hold: Hold) {
        guard hold.task != .invalid else { return }
        UIApplication.shared.endBackgroundTask(hold.task)
        hold.task = .invalid
    }

    private static func notify(title: String, failed: Bool) async {
        let center = UNUserNotificationCenter.current()
        let allowed = await center.notificationSettings().authorizationStatus
        guard allowed == .authorized || allowed == .provisional else { return }
        let content = UNMutableNotificationContent()
        let name = title.isEmpty ? "Tinker" : title
        content.title = name.count > 60 ? String(name.prefix(59)) + "…" : name
        content.body = failed ? String(localized: "Your request ran into a problem.") : String(localized: "Your request is done.")
        content.sound = .default
        // One at a time: a newer request's end replaces the last one's.
        _ = try? await center.add(UNNotificationRequest(identifier: "tinker.turn", content: content, trigger: nil))
    }
}
