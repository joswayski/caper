import Foundation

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
        createdAt = value("createdAt").flatMap { text in
            let fractional = ISO8601DateFormatter()
            fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
            return fractional.date(from: text) ?? ISO8601DateFormatter().date(from: text)
        }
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
