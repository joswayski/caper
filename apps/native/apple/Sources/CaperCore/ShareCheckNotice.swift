#if os(iOS)
import UserNotifications

/// "Still sharing your screen?" as a notification: sharing from an iPhone or
/// iPad usually puts another app in front, so the question also arrives here,
/// with Stop sharing and Keep sharing (`PushNotifications` runs them).
enum ShareCheckNotice {
    static let category = "caper.share-check"
    static let identifier = "caper.share-check"
    static let keep = "caper.share-keep"
    static let stop = "caper.share-stop"

    static var notificationCategory: UNNotificationCategory {
        UNNotificationCategory(identifier: category, actions: [
            UNNotificationAction(identifier: stop, title: "Stop sharing", options: [.destructive]),
            UNNotificationAction(identifier: keep, title: "Keep sharing", options: []),
        ], intentIdentifiers: [], options: [])
    }

    static func post(detail: String) {
        let content = UNMutableNotificationContent()
        content.title = "Still sharing your screen?"
        content.body = detail
        content.categoryIdentifier = category
        content.sound = .default
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: identifier, content: content, trigger: nil))
    }

    static func remove() {
        let center = UNUserNotificationCenter.current()
        center.removePendingNotificationRequests(withIdentifiers: [identifier])
        center.removeDeliveredNotifications(withIdentifiers: [identifier])
    }
}
#endif
