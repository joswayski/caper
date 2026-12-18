import Foundation

/// "3 unread messages", as web's banner over the top of a timeline: shown
/// while the visit's first unread message (the one under "New messages")
/// lies wholly above the viewport, or while it is still in older history
/// that has not loaded. Its primary button jumps to the divider ("Jump to
/// unread") or loads the next older page ("Load unread", reading "Loading…"
/// and disabled while a page loads); "Mark as read" drops the divider and
/// marks the conversation read through its newest message. Either dismisses
/// it for that divider (`key`) until a different one comes.
public struct UnreadBanner: Equatable, Sendable {
    public static let name = "Unread messages"
    public static let jump = "Jump to unread"
    public static let load = "Load unread"
    public static let loadingLabel = "Loading…"
    public static let markRead = "Mark as read"

    /// The divider's message ID, or "older:<readSeq>" while the unread
    /// messages are in older history.
    public let key: String
    /// The divider's index among the timeline's messages, which "Jump to
    /// unread" scrolls to the top; nil while it is not loaded ("Load unread").
    public let target: Int?
    /// The unread messages it counts (0 reads "Unread messages").
    public let count: Int
    public let loading: Bool

    public var text: String {
        switch count {
        case 0: Self.name
        case 1: "1 unread message"
        default: "\(count) unread messages"
        }
    }

    public var button: String {
        target != nil ? Self.jump : loading ? Self.loadingLabel : Self.load
    }

    /// The primary button can be pressed: not while an older page loads.
    public var enabled: Bool { target != nil || !loading }

    /// The banner, if any: `dividerID` is the message "New messages" sits
    /// above, at `dividerIndex` of the timeline's `rows` messages (nil while
    /// it is not loaded), `above` whether its row is wholly above the
    /// viewport, `snapshot` the visit's unread snapshot, and `dismissed` the
    /// key the reader dismissed.
    public static func make(dividerID: String?, dividerIndex: Int?, rows: Int, above: Bool,
                            snapshot: UnreadChannel?, hasMore: Bool, loadingOlder: Bool,
                            dismissed: String?) -> UnreadBanner? {
        var older = false
        if dividerIndex == nil, let snapshot, hasMore {
            let ahead = snapshot.readSeq.flatMap { try? Sequence.compare(snapshot.lastSeq, $0) } == .orderedDescending
            older = (snapshot.unreadCount ?? 0) > 0 || ahead
        }
        guard let key = dividerID ?? (older ? "older:\(snapshot?.readSeq ?? "")" : nil), key != dismissed else { return nil }
        if let dividerIndex {
            guard above else { return nil }
            return UnreadBanner(key: key, target: dividerIndex, count: max(rows - dividerIndex, 0), loading: loadingOlder)
        }
        guard older else { return nil }
        return UnreadBanner(key: key, target: nil, count: snapshot?.unreadCount ?? 0, loading: loadingOlder)
    }
}
