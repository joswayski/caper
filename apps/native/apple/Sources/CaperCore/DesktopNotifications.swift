#if os(macOS)
import AppKit
import Security
import UserNotifications

public extension Notification.Name {
    /// Asks the app to show its main window, which may be closed while Caper
    /// keeps running (a notification was clicked).
    static let caperShowMainWindow = Notification.Name("CaperShowMainWindow")
}

/// The main window closed during a call while Caper keeps running
/// (`DesktopWindowSettings`): says so, every time. A click brings it back.
@MainActor public enum BackgroundCallNotice {
    static let identifier = "caper-background-call"

    /// `channelName` is how the call is named: "#general" or a DM's name.
    public static func post(channelName: String, direct: Bool = false) {
        guard ProcessInfo.processInfo.environment["CAPER_TEST_MODE"] != "parity",
              Bundle.main.bundleURL.pathExtension == "app" else { return }
        let content = UNMutableNotificationContent()
        content.title = "You’re still in the call \(direct ? "with" : "in") \(channelName)"
        content.body = "Caper keeps running. Right-click Caper in the Dock to mute, deafen or leave the call."
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: identifier, content: content, trigger: nil)) { _ in }
    }
}

/// The Mac app's notifications. While Caper runs, the account gateway feed
/// shows local ones; APNs carries them while it doesn't (the server drops a
/// push while this Mac's session has a gateway connection), so the two never
/// repeat each other. Taps, Reply and Mark as read work the same on both.
@MainActor
final class DesktopNotifications: NSObject, UNUserNotificationCenterDelegate {
    private weak var model: AppModel?
    private var gateway: Gateway?
    private var notificationSubscriptionID: String?
    private var stateObserverID: UUID?
    private var accountID: String?
    /// The APNs platform this account registered its device token for.
    private var pushPlatform: String?
    private var pushToken: String?
    private var epoch = 0
    /// The gateway refused the notifications subscription.
    private var refused = false
    /// Deleted messages (`notification.retracted`, from the `profiles` feed),
    /// so an original still downloading or arriving late is never shown.
    private var retracted: [String] = []
    private var avatarPNGCache: [Int: Data] = [:]
    nonisolated static let retractedLimit = 200

    init(model: AppModel) { self.model = model }

    /// UNUserNotificationCenter throws outside an app bundle, as in the
    /// bundle-less xctest host that runs CaperCore's unit tests.
    private static var available: Bool {
        ProcessInfo.processInfo.environment["CAPER_TEST_MODE"] != "parity" && Bundle.main.bundleURL.pathExtension == "app"
    }

    /// At launch, before any account loads: a push clicked while Caper was
    /// not running reaches the delegate only if it is already in place.
    func install() {
        guard Self.available else { return }
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        NotificationActions.register(on: center)
    }

    func start() {
        guard Self.available, let model, let account = model.account, accountID != account.id else { return }
        stop()
        accountID = account.id
        let epoch = self.epoch
        install()
        let center = UNUserNotificationCenter.current()
        // Share the signed-in account's profiles socket so macOS does not keep
        // a second always-on account WebSocket open for notifications.
        let gateway = model.profileGateway
        self.gateway = gateway
        model.removeDeliveredNotifications = { id in
            Task {
                let notifications = await center.deliveredNotifications()
                center.removeDeliveredNotifications(withIdentifiers: notifications.filter { $0.request.content.threadIdentifier == id }.map(\.request.identifier))
            }
        }
        model.retractNotification = { [weak self] messageID in self?.retract(messageID) }
        Task { [weak self] in
            let observerID = await gateway.addStateObserver { [weak self] state, _ in
                guard let self, self.accountID == account.id, self.epoch == epoch else { return }
                if state != .connected { self.refused = false }
                self.model?.notificationFeedChanged(live: state == .connected && !self.refused)
            }
            guard let self, self.accountID == account.id, self.epoch == epoch else {
                await gateway.removeStateObserver(observerID)
                return
            }
            self.stateObserverID = observerID
            let granted = (try? await center.requestAuthorization(options: [.alert, .sound, .badge])) == true
            guard self.accountID == account.id, self.epoch == epoch else { return }
            if granted { await self.registerForPush(account: account.id, epoch: epoch) }
            guard self.accountID == account.id, self.epoch == epoch else { return }
            let subscriptionID = await gateway.subscribeNotifications { [weak self] event in
                guard let self, self.accountID == account.id, self.epoch == epoch else { return }
                if event["type"] as? String == "subscription.error" { self.refused = true; self.model?.notificationFeedChanged(live: false) }
                // A reaction, a held-back message or a read elsewhere: the
                // inbox count and Dock badge refresh, active or not.
                if event["type"] as? String == "inbox.changed" { self.model?.scheduleUnreadRefresh(); return }
                self.receive(event)
            }
            guard self.accountID == account.id, self.epoch == epoch else {
                await gateway.unsubscribe(subscriptionID)
                return
            }
            self.notificationSubscriptionID = subscriptionID
            let state = await gateway.connectionState()
            guard self.accountID == account.id, self.epoch == epoch else { return }
            self.model?.notificationFeedChanged(live: state == .connected && !self.refused)
        }
    }

    /// Builds signed with the push entitlement (Developer ID releases with
    /// their provisioning profile) say which APNs environment they use; any
    /// other build (development, CI, ad hoc) never registers.
    nonisolated static let apnsPlatform: String? = {
        guard let task = SecTaskCreateFromSelf(nil),
              let value = SecTaskCopyValueForEntitlement(task, "com.apple.developer.aps-environment" as CFString, nil) as? String
        else { return nil }
        return value == "production" ? "apns" : value == "development" ? "apnsSandbox" : nil
    }()

    /// Push is on whenever macOS allows Caper's notifications and the server
    /// offers this build's APNs platform; System Settings is the switch.
    private func registerForPush(account: String, epoch: Int) async {
        guard let platform = Self.apnsPlatform, let model,
              let config = try? await model.api.pushConfiguration(), config.platforms.contains(platform),
              accountID == account, self.epoch == epoch else { return }
        pushPlatform = platform
        // A token from before this account signed in registers right away.
        if let pushToken { register(pushToken) }
        NSApplication.shared.registerForRemoteNotifications()
    }

    /// The device token from `application(_:didRegisterForRemoteNotificationsWithDeviceToken:)`.
    func registered(deviceToken: Data) {
        let token = deviceToken.map { String(format: "%02x", $0) }.joined()
        guard token != pushToken else { return }
        pushToken = token
        register(token)
    }

    /// The bundle ID is the device's `appId`, which the server uses as its
    /// APNs topic (`APNS_MACOS_TOPIC`).
    private func register(_ token: String) {
        guard let model, let platform = pushPlatform, let account = accountID, model.account?.id == account else { return }
        let api = model.api
        let appID = Bundle.main.bundleIdentifier
        Task { try? await api.registerPushDevice(platform: platform, token: token, appID: appID) }
    }

    /// Input in the app: this feed's socket carries it like the chat socket.
    func reportActivity() {
        let gateway = gateway
        Task { await gateway?.reportActivity() }
    }

    func stop() {
        epoch += 1
        accountID = nil
        // Logout revokes the session, and with it the server's registration.
        pushPlatform = nil
        refused = false
        model?.notificationFeedChanged(live: false)
        retracted = []
        let previousGateway = gateway; gateway = nil
        let previousSubscription = notificationSubscriptionID; notificationSubscriptionID = nil
        let previousObserver = stateObserverID; stateObserverID = nil
        if let previousGateway {
            Task {
                if let previousObserver { await previousGateway.removeStateObserver(previousObserver) }
                if let previousSubscription { await previousGateway.unsubscribe(previousSubscription) }
            }
        }
        // Logout reaches this in unit tests, whose xctest host is not an app
        // bundle; there the notification center throws.
        guard Bundle.main.bundleURL.pathExtension == "app" else { return }
        UNUserNotificationCenter.current().removeAllDeliveredNotifications()
        UNUserNotificationCenter.current().removeAllPendingNotificationRequests()
    }

    /// Closes the notification shown for a deleted message and drops one
    /// that is still being prepared.
    private func retract(_ messageID: String) {
        guard accountID != nil, !messageID.isEmpty else { return }
        retracted = Self.remembering(messageID, in: retracted)
        Task { await NotificationRetraction.remove(messageID: messageID) }
    }

    /// The newest retracted ids, oldest first, at most `retractedLimit`.
    nonisolated static func remembering(_ messageID: String, in list: [String]) -> [String] {
        Array((list.filter { $0 != messageID } + [messageID]).suffix(retractedLimit))
    }

    private func isRetracted(_ event: [String: Any]) -> Bool {
        guard let id = event["messageId"] as? String else { return false }
        return retracted.contains(id)
    }

    private func receive(_ event: [String: Any]) {
        let prefix = event["kind"] as? String == "voice.started" ? "voice" : event["kind"] as? String == "direct.request" ? "request" : "invitation"
        guard event["type"] as? String == "notification.created", let model, model.account?.id == accountID,
              let route = NotificationRoute(userInfo: event),
              let messageID = (event["notificationId"] as? String).map({ "\(prefix):\($0)" }) ?? event["messageId"] as? String,
              let title = event["title"] as? String, let body = event["body"] as? String,
              let timestamp = event["createdAt"] as? String else { return }
        model.scheduleUnreadRefresh()
        // A DM call ringing you also shows its incoming-call card.
        model.receiveIncomingCall(event)
        // A new report for the feedback team's inbox.
        if event["kind"] as? String == NotificationRoute.feedbackKind { model.feedbackNotificationArrived() }
        // Do Not Disturb: unread state and the inbox update, but no banner.
        guard model.doNotDisturb == nil else { return }
        let date = CaperDates.parseISO8601(timestamp)
        // `quiet`: another device of this account was used more recently and alerts instead.
        guard let date, (-30...120).contains(Date().timeIntervalSince(date)), !isRetracted(event),
              event["quiet"] as? Bool != true else { return }
        if model.foreground && !model.navigationOpen && model.isShowing(route) { return }
        let content = UNMutableNotificationContent()
        content.title = title; content.body = body; content.sound = .default; content.userInfo = event
        if NotificationActions.actionable(event) { content.categoryIdentifier = NotificationActions.category }
        content.threadIdentifier = (event["notificationId"] as? String).map({ "\(prefix):\($0)" }) ?? event["conversationId"] as? String ?? event["channelId"] as? String ?? ""
        let account = accountID
        let generation = epoch
        let senderAvatarID = event["senderAvatarId"] as? Int
        Task { [weak self] in
            let media = await NotificationAttachment.load(event)
            guard let self, self.accountID == account, self.epoch == generation, !self.isRetracted(event), model.doNotDisturb == nil,
                  !(model.foreground && !model.navigationOpen && model.isShowing(route)) else {
                if let media { try? FileManager.default.removeItem(at: media.url) }
                return
            }
            var senderTemporary: URL?
            if let media {
                content.attachments = [media]
            } else if let senderAvatarID {
                let cachedPNG = self.avatarPNGCache[senderAvatarID]
                let image = cachedPNG == nil ? CaperAvatar.image(for: senderAvatarID, side: 64) : nil
                let cgImage = image?.cgImage(forProposedRect: nil, context: nil, hints: nil)
                let tiff = (cachedPNG == nil && cgImage == nil) ? image?.tiffRepresentation : nil
                if cachedPNG != nil || cgImage != nil || tiff != nil {
                    let prepared = await Task.detached(priority: .utility) { () -> (Data?, URL?) in
                        let png: Data?
                        if let cachedPNG {
                            png = cachedPNG
                        } else if let cgImage {
                            png = NSBitmapImageRep(cgImage: cgImage).representation(using: .png, properties: [:])
                        } else if let tiff, let bitmap = NSBitmapImageRep(data: tiff) {
                            png = bitmap.representation(using: .png, properties: [:])
                        } else {
                            png = nil
                        }
                        guard let png else { return (nil, nil) }
                        let url = FileManager.default.temporaryDirectory.appendingPathComponent("caper-notification-\(UUID().uuidString).png")
                        return (try? png.write(to: url, options: .atomic)) != nil ? (png, url) : (png, nil)
                    }.value
                    if cachedPNG == nil, let png = prepared.0 {
                        if self.avatarPNGCache.count >= 64 { self.avatarPNGCache.removeAll(keepingCapacity: true) }
                        self.avatarPNGCache[senderAvatarID] = png
                    }
                    if let url = prepared.1 {
                        guard self.accountID == account, self.epoch == generation, !self.isRetracted(event), model.doNotDisturb == nil,
                              !(model.foreground && !model.navigationOpen && model.isShowing(route)) else {
                            try? FileManager.default.removeItem(at: url)
                            return
                        }
                        senderTemporary = url
                        if let attachment = try? UNNotificationAttachment(identifier: "sender", url: url, options: nil) {
                            content.attachments = [attachment]
                        }
                    }
                }
            }
            let temporaryURL = senderTemporary
            let request = UNNotificationRequest(identifier: "\(account ?? ""):\(generation):\(messageID)", content: content, trigger: nil)
            UNUserNotificationCenter.current().add(request) { error in
                if let temporaryURL { try? FileManager.default.removeItem(at: temporaryURL) }
                // Successful attachments belong to the system until notification removal.
                if error != nil, let media { try? FileManager.default.removeItem(at: media.url) }
            }
        }
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        if notification.request.identifier == BackgroundCallNotice.identifier { return [.banner, .list] }
        if notification.request.trigger is UNPushNotificationTrigger { return await presentPush(notification) }
        guard let model, model.account?.id == accountID,
              notification.request.identifier.hasPrefix("\(accountID ?? ""):\(epoch):") else { return [] }
        model.scheduleUnreadRefresh()
        if model.doNotDisturb != nil { return [] }
        if let route = NotificationRoute(userInfo: notification.request.content.userInfo), model.foreground && !model.navigationOpen && model.isShowing(route) { return [] }
        return [.banner, .list, .sound]
    }

    /// A push that arrives while Caper is the active app. The server sends
    /// none while this Mac's feed is connected, so this is a push that crossed
    /// a connection starting or dropping: the feed shows it once it is live.
    private func presentPush(_ notification: UNNotification) async -> UNNotificationPresentationOptions {
        let userInfo = notification.request.content.userInfo
        guard let model, model.account != nil else { return [] }
        model.scheduleUnreadRefresh()
        if NotificationRoute.isBadgeSync(userInfo) { return [] }
        if let deleted = NotificationRetraction.deletedMessageID(userInfo) {
            await NotificationRetraction.remove(messageID: deleted)
            return []
        }
        if model.notificationFeedLive || model.doNotDisturb != nil { return [] }
        model.receiveIncomingCall(userInfo)
        // The incoming-call card rings instead of the push's own ringtone.
        if let call = IncomingCall(userInfo: userInfo) { return model.incomingCall?.id == call.id ? [.list] : [] }
        if case .feedback? = NotificationRoute(userInfo: userInfo) { model.feedbackNotificationArrived() }
        if let route = NotificationRoute(userInfo: userInfo), model.foreground && !model.navigationOpen && model.isShowing(route) { return [] }
        return [.banner, .list, .sound]
    }

    /// Local notifications from this account's feed, and pushes, which may
    /// have launched Caper: the model then holds the route until spaces load,
    /// and Reply and Mark as read use the saved session.
    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        if response.notification.request.identifier == BackgroundCallNotice.identifier {
            NSApp.activate(ignoringOtherApps: true)
            NotificationCenter.default.post(name: .caperShowMainWindow, object: nil)
            return
        }
        let push = response.notification.request.trigger is UNPushNotificationTrigger
        guard let model, push || model.account?.id == accountID && response.notification.request.identifier.hasPrefix("\(accountID ?? ""):\(epoch):"),
              let route = NotificationRoute(userInfo: response.notification.request.content.userInfo) else { return }
        // Reply and Mark as read stay in the notification; the Dock badge follows the unread refresh.
        if [NotificationActions.reply, NotificationActions.read].contains(response.actionIdentifier) {
            if await NotificationActions.handle(response, api: model.api) != nil { model.scheduleUnreadRefresh() }
            return
        }
        NSApp.activate(ignoringOtherApps: true)
        NotificationCenter.default.post(name: .caperShowMainWindow, object: nil)
        await model.open(route)
    }
}
#endif
