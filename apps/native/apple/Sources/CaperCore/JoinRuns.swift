import Foundation

/// "Joined the space" messages, which the server posts for a newcomer
/// (`content.event == "joined"`; `content.text` is the fallback older clients
/// show). Consecutive joins, each within ten minutes of the one before and on
/// the same local day, read as one quiet line at the first of them: "Ana, Ben
/// and 3 others joined the space." Presentation only: they never group with
/// neighbouring messages and never take the "New messages" line. Mirrors
/// apps/web/src/chat/grouping.ts (`isJoin`, `joinRuns`).
public enum JoinRuns {
    static let joinedEvent = "joined"
    /// At most ten minutes after the previous join.
    static let window: TimeInterval = 10 * 60

    /// One line of joins: `people` are the join messages (each by the person
    /// who joined), and `first` is the id of the one that shows the line.
    public struct Run: Equatable, Sendable {
        public let first: String
        public let people: [ChatMessage]
    }

    /// Maps each channel join's message id to its run. Any other message ends
    /// a run, and so does a `hidden` one (a blocked author's, folded into its
    /// blocked run), which never joins one either.
    public static func runs(_ messages: [ChatMessage], hidden: Set<String> = [], calendar: Calendar = .current) -> [String: Run] {
        var groups: [[ChatMessage]] = []
        var current: [ChatMessage] = []
        func flush() { if !current.isEmpty { groups.append(current) }; current = [] }
        for message in messages {
            guard message.isJoin, !message.isDeleted, message.isChannelMessage, !hidden.contains(message.id) else { flush(); continue }
            if let last = current.last {
                if let date = ChatTimestamp.date(message.createdAt), let previous = ChatTimestamp.date(last.createdAt),
                   (0...window).contains(date.timeIntervalSince(previous)), calendar.isDate(date, inSameDayAs: previous) {
                    current.append(message)
                    continue
                }
                flush()
            }
            current.append(message)
        }
        flush()
        var result: [String: Run] = [:]
        for group in groups {
            let run = Run(first: group[0].id, people: group)
            for message in group { result[message.id] = run }
        }
        return result
    }

    /// The line's parts in order: each named person (with `author` set, so it
    /// can open their profile card) and the plain text between and after them.
    /// One to three people are all named; more name the first two and count
    /// the rest ("and 3 others").
    public static func parts(_ people: [ChatMessage]) -> [(text: String, author: ChatAuthor?)] {
        let shown = people.count > 3 ? Array(people.prefix(2)) : people
        let others = people.count - shown.count
        var parts: [(text: String, author: ChatAuthor?)] = []
        for (index, person) in shown.enumerated() {
            if index > 0 { parts.append((index == shown.count - 1 && others == 0 ? " and " : ", ", nil)) }
            parts.append((person.author.name, person.author))
        }
        if others > 0 { parts.append((" and \(others) others", nil)) }
        parts.append((" joined the space.", nil))
        return parts
    }

    /// The whole sentence, as VoiceOver reads it.
    public static func sentence(_ people: [ChatMessage]) -> String {
        parts(people).map { $0.text }.joined()
    }
}
