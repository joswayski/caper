import Foundation
@_implementationOnly import CaperMobile

/// A composer `@` suggestion: a person, the `everyone`/`here` specials
/// offered only in space channels, or `feedback`, offered in every conversation.
public struct MentionCandidate: Equatable, Identifiable, Sendable {
    public enum Kind: Equatable, Sendable { case member, everyone, here, feedback }
    public let kind: Kind
    /// The user's external id, or the special's name.
    public let id: String
    /// Inserted as `@username `.
    public let username: String
    /// A member's display name, or the special's muted description.
    public let displayName: String
    public internal(set) var avatarId: Int? = nil
    /// Already has a pending invitation to the space or channel being
    /// managed; the username field's row says so.
    var invited = false
    /// A person's custom picture over their mascot.
    public internal(set) var picture: CaperPicture? = nil

    public var accessibilityLabel: String {
        kind == .member ? "\(displayName), @\(username)\(invited ? ", already invited" : "")"
            : "@\(username), \(displayName)"
    }

    static let everyone = MentionCandidate(kind: .everyone, id: "everyone", username: "everyone",
                                           displayName: "Everyone in this channel")
    static let here = MentionCandidate(kind: .here, id: "here", username: "here",
                                       displayName: "Everyone online in this channel")
    /// One of the Caper team's names (`MentionAutocomplete.feedbackAliases`),
    /// inserted as typed. At most one is offered, so its id is fixed.
    static func team(_ name: String) -> MentionCandidate {
        MentionCandidate(kind: .feedback, id: "feedback", username: name, displayName: "Notify the Caper team")
    }
    static let feedback = team("feedback")

    static func member(id: String, username: String, displayName: String, avatarId: Int? = nil, picture: CaperPicture? = nil) -> MentionCandidate {
        MentionCandidate(kind: .member, id: id, username: username, displayName: displayName, avatarId: avatarId, picture: picture)
    }
}

extension MentionCandidate {
    init(_ person: Person) {
        self = .member(id: person.id, username: person.username, displayName: person.displayName, avatarId: person.avatarId,
                       picture: person.avatarPicture)
    }
    init(_ member: Member, invited: Bool = false) {
        self = .member(id: member.id, username: member.username, displayName: member.displayName, avatarId: member.avatarId,
                       picture: member.avatarPicture)
        self.invited = invited
    }
}

/// Who the composer may suggest in the open conversation.
public struct MentionSource: Equatable, Sendable {
    var members: [MentionCandidate]
    /// `everyone` and `here`: space channels only.
    var specials: Bool
    /// `feedback`: every conversation (channels, threads, DMs, notes, visits).
    var feedback: Bool = true

    /// Nothing to suggest at all.
    static let empty = MentionSource(members: [], specials: false, feedback: false)

    /// A space channel: the members from `GET /api/spaces/{space}` (empty
    /// until loaded) except the signed-in account, then `everyone`/`here`.
    static func space(members: [Member], excluding accountID: String?) -> MentionSource {
        MentionSource(members: members.filter { $0.id != accountID }.map { MentionCandidate($0) }, specials: true)
    }

    /// Any DM, self-notes included: everyone from `GET /api/people` once it
    /// has loaded (plus the DM peer if that list predates the conversation);
    /// until then only the other participant, so nobody in self-notes (only
    /// `@feedback` once typed). Never `everyone`/`here`.
    static func direct(peer: DirectMessagePeer?, people: [Person]? = nil, accountID: String?) -> MentionSource {
        var members = (people ?? []).filter { $0.id != accountID }.map { MentionCandidate($0) }
        if let peer, peer.id != accountID, !members.contains(where: { $0.id == peer.id }) {
            members.append(.member(id: peer.id, username: peer.username, displayName: peer.displayName))
        }
        return MentionSource(members: members, specials: false)
    }

    /// A group DM: its members except you, in the order they joined. Never `everyone`/`here`.
    static func group(_ group: DirectMessageGroup, accountID: String?) -> MentionSource {
        MentionSource(members: group.others(accountID: accountID).map { MentionCandidate($0) }, specials: false)
    }

    /// A feedback visit has no member list: the reporter, then people who
    /// already appear in the loaded messages (authors `GET /api/people` can
    /// name, and resolved `@` mentions), never yourself; plus `@feedback`.
    static func visit(reporter: FeedbackReport.Reporter?, messages: [ChatMessage], people: [Person]?, accountID: String?) -> MentionSource {
        var members: [MentionCandidate] = []
        func add(_ candidate: MentionCandidate) {
            guard candidate.id != accountID, !candidate.username.isEmpty, !members.contains(where: { $0.id == candidate.id }) else { return }
            members.append(candidate)
        }
        let known = Dictionary((people ?? []).map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        func person(_ id: String) -> MentionCandidate? {
            known[id].map { MentionCandidate.member(id: $0.id, username: $0.username, displayName: $0.displayName, avatarId: $0.avatarId,
                                                    picture: $0.avatarPicture) }
        }
        if let reporter {
            add(.member(id: reporter.id, username: reporter.username, displayName: reporter.displayName, avatarId: reporter.avatarId,
                        picture: reporter.avatarPicture))
        }
        for message in messages {
            if !message.author.isGuest, let author = person(message.author.id) { add(author) }
            for mention in message.content.mentions {
                guard case let .user(id, username) = mention else { continue }
                add(person(id) ?? .member(id: id, username: username, displayName: username))
            }
        }
        return MentionSource(members: members, specials: false)
    }
}

/// The `@` token ending at the composer caret.
struct MentionQuery: Equatable {
    /// UTF-16 range from the `@` through the caret, as text views report it.
    let range: NSRange
    /// The typed name, lowercased (possibly empty).
    let query: String
}

public struct MentionAutocompleteMatch: Equatable {
    public let replacementRange: NSRange
    public let choices: [MentionCandidate]
}

/// One `@name` token in message text.
struct MentionToken: Equatable {
    /// From the `@` through the end of the name, aligned to Unicode scalars.
    let range: Range<String.Index>
    /// Lowercased, without the `@`.
    let name: String
}

/// A run of message text and whether it renders as a mention pill.
struct MentionSegment: Equatable {
    let text: String
    let highlighted: Bool
    /// A highlighted person (`user` entry), which opens the mention card;
    /// nil for plain text and the `@everyone`/`@here`/`@feedback` pills.
    var user: MentionPill? = nil
    /// Resolved role RGB color for `@role` mentions, if any.
    var roleColor: Int? = nil
}

/// A person's pill in message text: the `user` entry it resolved to.
struct MentionPill: Equatable, Hashable, Identifiable, Sendable {
    let id: String
    let username: String
}

/// The shared `@mention` contract: a token starts at an `@` at the start of the
/// text or after whitespace, `(`, `[` or `{` (the `:` emoji start rule), and its
/// name is the maximal following run of ASCII `[A-Za-z0-9_]`; runs over 32
/// characters are not mentions. Names compare lowercased. The text is scanned by
/// Unicode scalar, exactly as the server parses it.
enum MentionAutocomplete {
    static let maximumNameLength = 32
    static let maximumChoices = 6
    /// Every name that asks the Caper team (reserved usernames, the server's
    /// list), in suggestion order.
    static let feedbackAliases = [
        "feedback", "caper", "capers", "caperchat", "caper_feedback", "caper_support", "support", "team", "staff",
        "admin", "admins", "administrator", "administrators", "mod", "mods", "moderator", "moderators",
    ]

    static func isFeedbackAlias(_ name: String) -> Bool { feedbackAliases.contains(name.lowercased()) }

    static func isNameScalar(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.value {
        case 48...57, 65...90, 97...122, 95: return true
        default: return false
        }
    }

    /// Whether an `@` after `previous` (nil at the start of the text) can begin a token.
    static func startsToken(after previous: Unicode.Scalar?) -> Bool {
        guard let previous else { return true }
        return previous.properties.isWhitespace || previous == "(" || previous == "[" || previous == "{"
    }

    // MARK: Composer

    /// The active token: a collapsed selection outside IME composition, right
    /// after `@` plus 0–32 name characters, where that `@` satisfies the start
    /// rule and the character at the caret (if any) is neither a name character
    /// nor `@`.
    static func activeQuery(text: String, selection: NSRange, markedText: Bool) -> MentionQuery? {
        guard !markedText, selection.length == 0,
              let caret = Range(NSRange(location: selection.location, length: 0), in: text)?.lowerBound else { return nil }
        let scalars = text.unicodeScalars
        if caret < scalars.endIndex, isNameScalar(scalars[caret]) || scalars[caret] == "@" { return nil }
        var start = caret
        var name: [Unicode.Scalar] = []
        while start > scalars.startIndex {
            let previous = scalars.index(before: start)
            guard isNameScalar(scalars[previous]) else { break }
            name.insert(scalars[previous], at: 0)
            guard name.count <= maximumNameLength else { return nil }
            start = previous
        }
        guard start > scalars.startIndex else { return nil }
        let at = scalars.index(before: start)
        guard scalars[at] == "@" else { return nil }
        guard startsToken(after: at > scalars.startIndex ? scalars[scalars.index(before: at)] : nil) else { return nil }
        return MentionQuery(range: NSRange(at..<caret, in: text), query: string(name).lowercased())
    }

    /// A person's rank for a lowercased query: 0 (exact username), 1 (username
    /// prefix), 2 (display name or one of its space-separated words starts with
    /// the query), 3 (username contains it), nil otherwise. Shared by `@`
    /// suggestions and the exact-username fields' people suggestions.
    static func personRank(query: String, username: String, displayName: String) -> Int? {
        let username = username.lowercased(), displayName = displayName.lowercased()
        if username == query { return 0 }
        if username.hasPrefix(query) { return 1 }
        if displayName.hasPrefix(query) || displayName.split(separator: " ").contains(where: { $0.hasPrefix(query) }) { return 2 }
        if username.contains(query) { return 3 }
        return nil
    }

    /// The people that match `query`, best `personRank` first, ties by
    /// lowercased username; an empty query puts everyone at 1. Uncapped.
    static func rankPeople(query: String, _ people: [MentionCandidate]) -> [MentionCandidate] {
        let query = query.lowercased()
        return people.compactMap { candidate -> (rank: Int, username: String, candidate: MentionCandidate)? in
            guard let rank = query.isEmpty ? 1 : personRank(query: query, username: candidate.username,
                                                            displayName: candidate.displayName) else { return nil }
            return (rank, candidate.username.lowercased(), candidate)
        }.sorted { ($0.rank, $0.username) < ($1.rank, $1.username) }.map { $0.candidate }
    }

    /// Members ranked by `rankPeople`. Matching specials (`everyone`, `here`,
    /// then the team) follow the members and keep their slots within the cap
    /// of six. A bare `@` leads with `@feedback`, so the team is easy to find;
    /// a typed query offers the first team name it starts after everyone else
    /// (`@ad` offers `@admin`, but Enter still picks a person first).
    static func rank(query: String, source: MentionSource) -> [MentionCandidate] {
        let query = query.lowercased()
        var specials = source.specials ? [MentionCandidate.everyone, .here].filter { $0.username.hasPrefix(query) } : []
        let leading: [MentionCandidate] = source.feedback && query.isEmpty ? [.feedback] : []
        if source.feedback, !query.isEmpty, let name = feedbackAliases.first(where: { $0.hasPrefix(query) }) { specials.append(.team(name)) }
        let members = rankPeople(query: query, source.members)
        return leading + Array(members.prefix(max(0, maximumChoices - leading.count - specials.count))) + specials
    }

    static func match(text: String, selection: NSRange, markedText: Bool, source: MentionSource) -> MentionAutocompleteMatch? {
        guard let token = activeQuery(text: text, selection: selection, markedText: markedText) else { return nil }
        let choices = rank(query: token.query, source: source)
        guard !choices.isEmpty else { return nil }
        return MentionAutocompleteMatch(replacementRange: token.range, choices: choices)
    }

    /// Replaces `@` through the caret with `@username ` and leaves the caret
    /// after the space; nil when the draft would exceed `scalarLimit`.
    static func inserting(_ candidate: MentionCandidate, in text: String, match: MentionAutocompleteMatch,
                          scalarLimit: Int = 4_000) -> (text: String, selection: NSRange)? {
        guard Range(match.replacementRange, in: text) != nil else { return nil }
        let source = text as NSString, visible = Set(MessageFormatting.projection(text).sourceIndices)
        var end = NSMaxRange(match.replacementRange)
        while end < source.length, !visible.contains(end) { end += 1 }
        // The completion separator follows closing styles rather than invalidating them.
        let closing = source.substring(with: NSRange(location: NSMaxRange(match.replacementRange), length: end - NSMaxRange(match.replacementRange)))
        guard let range = Range(NSRange(location: match.replacementRange.location, length: end - match.replacementRange.location), in: text) else { return nil }
        let insertion = "@\(candidate.username)\(closing) "
        let result = text.replacingCharacters(in: range, with: insertion)
        guard result.unicodeScalars.count <= scalarLimit else { return nil }
        return MessageFormatting.repairEdit(text, text: result, selection: NSRange(location: match.replacementRange.location + insertion.utf16.count, length: 0))
    }

    /// Complete locally known names, without changing the editable text or its UTF-16 offsets.
    static func draftHighlights(in text: String, source: MentionSource) -> [NSRange] {
        guard text.utf8.contains(0x40) else { return [] }
        let people = Set(source.members.map { $0.username.lowercased() })
        return tokens(in: text).filter { token in
            switch token.name {
            case "everyone", "here": return source.specials
            case let name where isFeedbackAlias(name): return source.feedback
            default: return people.contains(token.name)
            }
        }.map { NSRange($0.range, in: text) }
    }

    // MARK: Messages

    /// Every grammar token in `text`, in order (names of 1–32 characters):
    /// shared/messages/mentions.rs, through Rust.
    static func tokens(in text: String) -> [MentionToken] {
        guard text.utf8.contains(0x40) else { return [] }
        var source = text
        return source.withUTF8 { bytes in
            let spans = caper_mobile_mention_spans(bytes.baseAddress, bytes.count)
            defer { caper_mobile_ints_free(spans) }
            let utf8 = text.utf8
            var index = utf8.startIndex, offset = 0
            func at(_ target: Int) -> String.Index {
                index = utf8.index(index, offsetBy: target - offset)
                offset = target
                return index
            }
            return stride(from: 0, to: spans.len, by: 4).map { span in
                let values = spans.data.advanced(by: span)
                let start = Int(values[2]), end = Int(values[3])
                // The name is ASCII, so its bytes are its characters.
                let name = String(decoding: UnsafeBufferPointer(rebasing: bytes[(start + 1)..<end]), as: UTF8.self).lowercased()
                return MentionToken(range: at(start)..<at(end), name: name)
            }
        }
    }

    /// A token is highlighted only when `content.mentions` resolves it:
    /// `everyone`/`here` need their entry, every team name (`@feedback`,
    /// `@caper`, `@admin`…) the `feedback` entry, other names a `user` entry with that username.
    /// Unresolved names stay plain text.
    static func isHighlighted(name: String, mentions: [MessageMention]) -> Bool {
        let name = name.lowercased()
        return mentions.contains { mention in
            switch mention {
            case .everyone: return name == "everyone"
            case .here: return name == "here"
            case .feedback: return isFeedbackAlias(name)
            case let .user(_, username): return username.lowercased() == name
            case let .role(_, roleName, _):
                let lower = roleName.lowercased()
                return lower == name || lower.replacingOccurrences(of: " ", with: "_") == name
            case .channel: return false
            }
        }
    }

    private static func channelTokens(in text: String) -> [MentionToken] {
        let scalars = text.unicodeScalars
        var found: [MentionToken] = []
        var previous: Unicode.Scalar? = nil
        var i = scalars.startIndex
        while i < scalars.endIndex {
            let scalar = scalars[i]
            let atBoundary = previous.map { CharacterSet.whitespacesAndNewlines.contains($0) || $0 == "(" || $0 == "[" || $0 == "{" } ?? true
            let start = i
            i = scalars.index(after: i)
            previous = scalar
            guard scalar == "#", atBoundary else { continue }
            var end = i
            var len = 0
            while end < scalars.endIndex {
                let c = scalars[end]
                let ok = (c >= "a" && c <= "z") || (c >= "A" && c <= "Z") || (c >= "0" && c <= "9") || c == "_" || c == "-"
                if !ok { break }
                previous = c
                end = scalars.index(after: end)
                len += 1
            }
            if len >= 1 && len <= 64 {
                found.append(MentionToken(range: start..<end, name: string(scalars[i..<end]).lowercased()))
            }
            i = end
        }
        return found
    }

    /// The message asked the Caper team (shows "Caper team notified").
    static func asksFeedback(_ message: ChatMessage) -> Bool {
        message.content.mentions.contains(.feedback)
    }

    /// `text` split into plain and highlighted runs; concatenating them
    /// reproduces `text` exactly.
    static func segments(in text: String, mentions: [MessageMention]) -> [MentionSegment] {
        guard !mentions.isEmpty else { return text.isEmpty ? [] : [MentionSegment(text: text, highlighted: false)] }
        let scalars = text.unicodeScalars
        var matched: [(range: Range<String.Index>, user: MentionPill?, roleColor: Int?)] = tokens(in: text)
            .filter { isHighlighted(name: $0.name, mentions: mentions) }
            .map { token in
                let feedback = isFeedbackAlias(token.name) && mentions.contains(.feedback)
                let resolvedUser = feedback ? nil : user(named: token.name, in: mentions)
                let resolvedRoleColor = feedback || resolvedUser != nil ? nil : roleColor(named: token.name, in: mentions)
                return (token.range, resolvedUser, resolvedRoleColor)
            }
        let channelNames = Set(mentions.compactMap { mention -> String? in
            if case let .channel(_, name) = mention { return name.lowercased() }
            return nil
        })
        if !channelNames.isEmpty {
            for token in channelTokens(in: text) where channelNames.contains(token.name) {
                matched.append((token.range, nil, nil))
            }
            matched.sort { $0.range.lowerBound < $1.range.lowerBound }
        }
        var segments: [MentionSegment] = []
        var cursor = scalars.startIndex
        for item in matched {
            guard item.range.lowerBound >= cursor else { continue }
            if cursor < item.range.lowerBound {
                segments.append(MentionSegment(text: string(scalars[cursor..<item.range.lowerBound]), highlighted: false))
            }
            segments.append(MentionSegment(text: string(scalars[item.range]), highlighted: true, user: item.user, roleColor: item.roleColor))
            cursor = item.range.upperBound
        }
        if cursor < scalars.endIndex {
            segments.append(MentionSegment(text: string(scalars[cursor..<scalars.endIndex]), highlighted: false))
        }
        return segments
    }

    /// The `user` entry a highlighted token resolved to, if any.
    static func user(named name: String, in mentions: [MessageMention]) -> MentionPill? {
        let name = name.lowercased()
        for mention in mentions {
            if case let .user(id, username) = mention, username.lowercased() == name {
                return MentionPill(id: id, username: username)
            }
        }
        return nil
    }

    /// The role RGB color a highlighted `@role` token resolved to, if any.
    static func roleColor(named name: String, in mentions: [MessageMention]) -> Int? {
        let name = name.lowercased()
        for mention in mentions {
            if case let .role(_, roleName, color) = mention {
                let lower = roleName.lowercased()
                if lower == name || lower.replacingOccurrences(of: " ", with: "_") == name {
                    return color
                }
            }
        }
        return nil
    }

    /// Distinct person pills in `text`, in order of first appearance.
    static func pills(in text: String, mentions: [MessageMention]) -> [MentionPill] {
        var seen = Set<String>()
        return segments(in: text, mentions: mentions).compactMap(\.user).filter { seen.insert($0.id).inserted }
    }

    /// A message mentions the signed-in account when a `user` entry carries its
    /// id, or when it has an `everyone`/`here` entry and someone else wrote it.
    static func mentionsCurrentUser(_ message: ChatMessage, currentUserID: String?) -> Bool {
        guard let currentUserID, !currentUserID.isEmpty else { return false }
        return message.content.mentions.contains { mention in
            switch mention {
            case let .user(id, _): return id == currentUserID
            case .everyone, .here: return message.author.id != currentUserID
            case .feedback, .role, .channel: return false
            }
        }
    }

    // `Swift.` because Models.swift declares a `Sequence` enum for message seqs.
    private static func string<S: Swift.Sequence>(_ scalars: S) -> String where S.Element == Unicode.Scalar {
        var result = ""
        result.unicodeScalars.append(contentsOf: scalars)
        return result
    }
}
