import Foundation

/// Which message rows show compactly, without avatar and name, under the
/// previous visible row in the same list (the timeline, or a thread's
/// replies). Presentation only: ordering, paging, unread state and actions
/// are unchanged. Mirrors apps/web/src/chat/grouping.ts; see docs/media.md
/// "Message text: links and grouping".
enum MessageGrouping {
    /// At most five minutes apart, in either direction.
    static let window: TimeInterval = 5 * 60

    /// One list's grouping.
    struct Layout: Equatable {
        /// Rows shown compactly under the row above them.
        var grouped: Set<String> = []
        /// Rows with a grouped row right below: they give up their bottom
        /// padding so the run reads as one block.
        var continued: Set<String> = []
        /// The pending (still sending) message groups under the last row.
        var pendingGrouped = false
    }

    /// `message` groups under `previous`, the visible row above it, when the
    /// same account wrote both within five minutes on the same local day (no
    /// date divider between them). A "Replied to a thread" broadcast in the
    /// channel keeps its full header; in its thread it is an ordinary reply.
    /// A "joined the space" line (`JoinRuns`) never groups either way.
    static func isGrouped(_ message: ChatMessage, after previous: ChatMessage?, inThread: Bool,
                          calendar: Calendar = .current) -> Bool {
        // A DM call record is a system row: it never groups, and the next message starts afresh.
        guard let previous, message.replyTo == nil, inThread || message.threadRootId == nil,
              !message.isJoin, !previous.isJoin, message.call == nil, previous.call == nil else { return false }
        return follows(authorID: message.author.id, at: ChatTimestamp.date(message.createdAt),
                       previousAuthorID: previous.author.id, previousDate: ChatTimestamp.date(previous.createdAt),
                       calendar: calendar)
    }

    static func isGrouped(_ pending: PendingMessage, author: ChatAuthor?, after previous: ChatMessage?, inThread: Bool,
                          calendar: Calendar = .current) -> Bool {
        guard let previous, pending.replyTo == nil, inThread || pending.threadRootId == nil, !previous.isJoin, previous.call == nil else { return false }
        return follows(authorID: author?.id, at: ChatTimestamp.date(pending.createdAt),
                       previousAuthorID: previous.author.id, previousDate: ChatTimestamp.date(previous.createdAt),
                       calendar: calendar)
    }

    /// One list's rows, then the pending message shown after them, if any
    /// (it counts with its author's id). A collapsed blocked run is a
    /// placeholder row: nothing groups across it. A revealed run's messages
    /// sit under its Hide bar, so its first message keeps its header.
    static func layout(_ entries: [TimelineEntry], inThread: Bool, pending: PendingMessage? = nil,
                       author: ChatAuthor? = nil, calendar: Calendar = .current, breakBeforeID: String? = nil) -> Layout {
        var result = Layout()
        var previous: (id: String, authorID: String, date: Date?)?
        func visit(_ message: ChatMessage) {
            if message.id == breakBeforeID { previous = nil }
            // A join line stands alone: nothing groups under it.
            if message.isJoin { previous = nil; return }
            let date = ChatTimestamp.date(message.createdAt)
            if let previous, message.replyTo == nil, inThread || message.threadRootId == nil, message.call == nil,
               follows(authorID: message.author.id, at: date, previousAuthorID: previous.authorID,
                       previousDate: previous.date, calendar: calendar) {
                result.grouped.insert(message.id)
                result.continued.insert(previous.id)
            }
            previous = message.call == nil ? (message.id, message.author.id, date) : nil
        }
        for entry in entries {
            switch entry {
            case let .message(message): visit(message)
            case let .blocked(run):
                previous = nil
                guard run.revealed else { continue }
                run.messages.forEach(visit)
            }
        }
        if let pending, pending.replyTo == nil, inThread || pending.threadRootId == nil, let previous,
           follows(authorID: author?.id, at: ChatTimestamp.date(pending.createdAt), previousAuthorID: previous.authorID,
                   previousDate: previous.date, calendar: calendar) {
            result.pendingGrouped = true
            result.continued.insert(previous.id)
        }
        return result
    }

    private static func follows(authorID: String?, at date: Date?, previousAuthorID: String, previousDate: Date?,
                                calendar: Calendar) -> Bool {
        guard let authorID, !authorID.isEmpty, authorID == previousAuthorID,
              let date, let previousDate else { return false }
        return abs(date.timeIntervalSince(previousDate)) <= window && calendar.isDate(date, inSameDayAs: previousDate)
    }
}

/// Do not relocate a boundary into a truncated latest window. Older paging
/// must first reach the read side (or the beginning) before choosing a row.
enum ChannelUnreadDivider {
    static func messageID(messages: [ChatMessage], readSeq: String, lastSeq: String,
                          hasMore: Bool, viewerID: String?, blocked: Set<String>) -> String? {
        guard (try? Sequence.compare(lastSeq, readSeq)) == .orderedDescending,
              !hasMore || messages.contains(where: {
                  (try? Sequence.compare($0.seq, readSeq)).map { $0 != .orderedDescending } == true
                      || Sequence.isSuccessor($0.seq, of: readSeq)
              }) else { return nil }
        return messages.first {
            $0.isChannelMessage && !$0.isDeleted && !$0.isJoin && $0.author.id != viewerID && !blocked.contains($0.author.id)
                && (try? Sequence.compare($0.seq, readSeq)) == .orderedDescending
                && (try? Sequence.compare($0.seq, lastSeq)).map { $0 != .orderedDescending } == true
        }?.id
    }
}
