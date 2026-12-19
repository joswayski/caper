import Foundation
import UserNotifications

/// Calling in DMs. A DM's call is its voice room on the per-channel media API,
/// with the conversation's id as the channel; anyone in the DM can join or
/// leave, and it ends when empty. The first join of an empty call rings the
/// other members with a `voice.started` notification that has a
/// `conversationId` and no `spaceId`.
public enum DirectCall {
    /// How long an incoming call rings before its card goes on its own.
    public static let ringSeconds: TimeInterval = 45
    /// A DM call you started: calling until someone joins, then no answer
    /// once it stops ringing them; you can hang up or keep waiting.
    public enum Ring: Equatable, Sendable {
        case calling, noAnswer
        public var label: String { self == .calling ? "Calling…" : "No answer" }
    }
    /// Allowance for a clock behind the server's when judging a ring's age.
    static let clockSkew: TimeInterval = 30
    /// The shortest ring a late (but still current) notification gets.
    static let shortestRing: TimeInterval = 10

    /// Accepted two-person DMs and group DMs may hold a call; message
    /// requests (either way), your notes and a DM you blocked may not. The
    /// server also refuses one whose peer blocked you.
    public static func callable(_ conversation: DirectMessageConversation, accountID: String?) -> Bool {
        guard conversation.status == .accepted, !conversation.blocked else { return false }
        if conversation.group != nil { return true }
        return conversation.peer != nil && !conversation.isSelf(accountID: accountID)
    }

    /// The DM as a voice room: no space, named for the peer or the group.
    public static func channel(_ conversation: DirectMessageConversation) -> Channel {
        Channel(id: conversation.id, spaceId: "", name: conversation.title, private: true, joined: true)
    }

    /// "1 in call", "3 in call".
    public static func inCall(_ count: Int) -> String { "\(count) in call" }

    /// The Call button's accessible name.
    public static func callTitle(_ name: String) -> String { name.isEmpty ? "Start a call" : "Call \(name)" }
}

/// A DM call record's row (`ChatMessage.call`): a phone glyph, one line and
/// the message time, as on every client. No avatar and no message actions.
public enum CallRecord {
    /// The glyph's colour: live emerald, quiet, or the danger red.
    public enum Tone: Equatable, Sendable { case live, neutral, missed }

    /// The line, split so the author's name can take the bold name style.
    public struct Line: Equatable, Sendable {
        public let lead: String
        public let name: String
        public let trail: String
        public let tone: Tone
        public var text: String { lead + name + trail }
    }

    /// "Maya started a call.", "… that lasted 20 minutes.", "… No answer."
    /// for the caller, or "You missed a call from Maya." for anyone else.
    public static func line(_ message: ChatMessage, viewerID: String?) -> Line? {
        guard let call = message.call else { return nil }
        let name = message.author.name
        guard let endedAt = call.endedAt else { return Line(lead: "", name: name, trail: " started a call.", tone: .live) }
        if call.answered {
            let lasted = duration(from: message.createdAt, to: endedAt)
            return Line(lead: "", name: name, trail: " started a call that lasted \(lasted).", tone: .neutral)
        }
        if viewerID != nil, message.author.id == viewerID {
            return Line(lead: "", name: name, trail: " started a call. No answer.", tone: .neutral)
        }
        return Line(lead: "You missed a call from ", name: name, trail: ".", tone: .missed)
    }

    /// The accessible name: the line, then the time.
    public static func accessibilityLabel(_ line: Line, time: String) -> String {
        time.isEmpty ? line.text : "\(line.text) \(time)"
    }

    /// `endedAt - createdAt` in whole seconds, never below zero.
    static func duration(from createdAt: String, to endedAt: String) -> String {
        guard let start = ChatTimestamp.date(createdAt), let end = ChatTimestamp.date(endedAt) else { return duration(seconds: 0) }
        return duration(seconds: Int(max(0, end.timeIntervalSince(start)).rounded(.down)))
    }

    /// "a few seconds", "1 minute", "5 minutes", "1 hour", "1 hour 5 minutes", "2 hours".
    public static func duration(seconds: Int) -> String {
        let seconds = max(0, seconds)
        guard seconds >= 60 else { return "a few seconds" }
        func minutes(_ count: Int) -> String { count == 1 ? "1 minute" : "\(count) minutes" }
        let total = seconds / 60
        guard total >= 60 else { return minutes(total) }
        let hours = total / 60, rest = total % 60
        let lead = hours == 1 ? "1 hour" : "\(hours) hours"
        return rest > 0 ? "\(lead) \(minutes(rest))" : lead
    }
}

/// A DM call ringing you, from the live `notification.created` event or the
/// APNs payload (the same custom keys): kind `voice.started` with a
/// `conversationId` and no `spaceId` or `channelId`. A space's
/// `voice.started` is not a call.
public struct IncomingCall: Equatable, Identifiable, Sendable {
    public let notificationID: String
    public let conversationID: String
    /// "Maya", or "Maya · Weekend plans" for a group DM.
    public let title: String
    /// "Maya is calling you." or "Maya started a call."
    public let body: String
    public let callerID: String?
    public let callerName: String
    public let callerAvatarID: Int?
    /// When the server created the notification; nil when the payload has no time.
    public let createdAt: Date?

    public var id: String { notificationID }

    public init?(userInfo: [AnyHashable: Any]) {
        func value(_ key: String) -> String? {
            guard let string = userInfo[key] as? String, !string.isEmpty else { return nil }
            return string
        }
        guard value("kind") == "voice.started", value("spaceId") == nil, value("channelId") == nil,
              let conversationID = value("conversationId"), let notificationID = value("notificationId") else { return nil }
        self.notificationID = notificationID
        self.conversationID = conversationID
        let caller = value("sender") ?? value("title") ?? "Someone"
        callerName = caller
        title = value("title") ?? caller
        body = value("body") ?? "\(caller) is calling you."
        callerID = value("senderId")
        callerAvatarID = userInfo["senderAvatarId"] as? Int
        createdAt = value("createdAt").flatMap(CaperDates.parseISO8601)
    }

    /// How much longer it rings at `now`, or nil when it is too old to ring at
    /// all (a notification replayed after a reconnect, or delivered late).
    /// Without a time it rings for the full `DirectCall.ringSeconds`.
    public func remaining(at now: Date = Date()) -> TimeInterval? {
        guard let createdAt else { return DirectCall.ringSeconds }
        let age = now.timeIntervalSince(createdAt)
        guard age < DirectCall.ringSeconds + DirectCall.clockSkew else { return nil }
        return min(DirectCall.ringSeconds, max(DirectCall.shortestRing, DirectCall.ringSeconds - age))
    }
}

// Lives beside IncomingCall rather than in NotificationAttachment.swift, which
// the notification service extension compiles on its own without this file.
extension NotificationRetraction {
    /// Removes a declined or answered call's delivered push, which stops its ringtone.
    public static func remove(callNotificationID: String) async {
        let center = UNUserNotificationCenter.current()
        let delivered = await center.deliveredNotifications()
            .filter { IncomingCall(userInfo: $0.request.content.userInfo)?.notificationID == callNotificationID }
            .map(\.request.identifier)
        if !delivered.isEmpty { center.removeDeliveredNotifications(withIdentifiers: delivered) }
    }
}
