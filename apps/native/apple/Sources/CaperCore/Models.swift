import Foundation
@_implementationOnly import CaperMobile

public struct UnreadThread: Codable, Equatable, Sendable {
    public let rootId: String
    public let seq: String
}

public struct UnreadThreadsResponse: Codable, Sendable {
    public let threads: [UnreadThread]
}

public enum CaperAvatar {
    public static func index(for avatarID: Int?) -> Int? { avatarID.flatMap { (0...799).contains($0) ? $0 : nil } }
}

/// A custom profile picture or space icon: the stable asset id, which keys
/// every cache, and its signed CDN URL, which re-signs daily. Absent unless
/// the server sent both (old servers send neither): show the saved mascot or
/// the space initial instead.
public struct CaperPicture: Equatable, Hashable, Sendable {
    public let asset: String
    public let url: URL

    public init?(asset: String?, url: String?) {
        guard let asset, !asset.isEmpty, let url, ChatAttachment.isWebURL(url), let parsed = URL(string: url) else { return nil }
        self.asset = asset
        self.url = parsed
    }
}

/// A person carrying `avatarAsset`/`avatarUrl` beside `avatarId`.
public protocol AvatarPictureCarrying {
    var avatarAsset: String? { get }
    var avatarUrl: String? { get }
}

extension AvatarPictureCarrying {
    /// Their custom picture, or nil for the saved mascot.
    public var avatarPicture: CaperPicture? { CaperPicture(asset: avatarAsset, url: avatarUrl) }
}

public struct AvatarHistoryPicture: Codable, Equatable, Sendable, AvatarPictureCarrying {
    public let avatarAsset: String?
    public let avatarUrl: String?
}
public struct AvatarHistory: Codable, Sendable {
    public let pictures: [AvatarHistoryPicture]
    public let nextCursor: String?
}

public struct Account: Codable, Equatable, Sendable {
    public let id: String
    public var username: String?
    public var displayName: String?
    public var debugEnabled: Bool?
    public var avatarId: Int? = nil
    /// `true` for Caper's feedback team, who get the Feedback inbox. Absent for
    /// everyone else.
    public var feedbackTeam: Bool? = nil
    /// `true` for the app-review account, which only reads spaces it doesn't
    /// own. Absent for everyone else.
    public var reviewAccount: Bool? = nil
    /// The custom profile picture (`avatarAsset`/`avatarUrl`); absent for the saved mascot.
    public var avatarAsset: String? = nil
    public var avatarUrl: String? = nil
    /// The hover bar's reactions: the account's most used in the last 30
    /// days, then defaults. Old servers omit it; read `quickReactionList`.
    public var quickReactions: [String]? = nil
    /// Your typing status as others see it; older servers omit it.
    public var typingStatus: TypingStatus? = nil

    public var isFeedbackTeam: Bool { feedbackTeam == true }
    public var isReviewAccount: Bool { reviewAccount == true }

    public static let defaultQuickReactions = ["👍", "❤️", "😂"]
    /// Always three: the server's list, filled from the defaults.
    public var quickReactionList: [String] {
        var list = Array((quickReactions ?? []).prefix(3))
        for emoji in Self.defaultQuickReactions where list.count < 3 && !list.contains(emoji) { list.append(emoji) }
        return list
    }

    /// The account's own picture for a retained snapshot of the same person:
    /// for the same asset, whichever URL expires later (the snapshot may be
    /// newer), otherwise the account's. No account picture means the mascot.
    func ownPicture(asset snapshotAsset: String?, url snapshotURL: String?) -> (asset: String?, url: String?) {
        PictureMerge.newer(asset: avatarAsset, url: avatarUrl, over: snapshotAsset, snapshotURL)
    }
}

extension Account: AvatarPictureCarrying {}

public struct Inviter: Codable, Equatable, Sendable {
    public let username: String
    public let displayName: String
}

public struct Space: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let ownerId: String
    public var demo: Bool?
    public var inviter: Inviter?
    /// The owner's custom icon (`iconAsset`/`iconUrl`); absent for the initial.
    public var iconAsset: String? = nil
    public var iconUrl: String? = nil
    /// The official Caper space, shown with an Official badge. The server sets
    /// it (absent otherwise, and on older servers); no owner can claim it.
    public var official: Bool? = nil
    /// The viewer's space permission bits as a decimal string; absent from
    /// `space.updated` and older servers (keep the bits you had).
    public var permissions: String? = nil

    public var isOfficial: Bool { official == true }

    /// This space carrying `other`'s bits when it arrived without its own.
    func keepingPermissions(of other: Space?) -> Space {
        guard permissions == nil, let other, other.id == id, let bits = other.permissions else { return self }
        var space = self; space.permissions = bits; return space
    }

    /// The space's icon, or nil for its initial. The demo space never has one.
    public var iconPicture: CaperPicture? { demo == true ? nil : CaperPicture(asset: iconAsset, url: iconUrl) }
}

/// `GET /api/official-space`: the official Caper space (nil when there is
/// none), its member count, and whether to show the one-time offer to join it.
public struct OfficialSpaceOffer: Codable, Equatable, Sendable {
    public var space: Space?
    public var memberCount: Int? = nil
    public var member: Bool? = nil
    public var offer: Bool? = nil

    /// Shown once: answered by Join space or Not now, on any device.
    public var shows: Bool { offer == true && space != nil }
}

/// The official space offer's wording, shared by the Mac and iPhone sheets.
public enum OfficialSpace {
    public static let title = "Welcome to Caper"
    public static let badge = "Official"
    public static let badgeHelp = "Official Caper space"
    public static let body = "Give feedback, ask for help and see what’s new. The Caper team is there, so if anything trips you up while you’re getting set up, just ask."
    /// The second paragraph; `teamName` is shown bold.
    public static let mentionLead = "Anywhere in Caper, mention "
    public static let teamName = "@caper"
    public static let mentionTail = " (or @feedback) in a message to send it to the team."
    public static let symbol = "checkmark.seal.fill"

    public static func heading(_ space: Space) -> String { "Join the official \(space.name) space?" }
    public static func members(_ count: Int) -> String? { count > 0 ? "\(count) \(count == 1 ? "member" : "members")" : nil }
    public static func joinedNotice(_ space: Space) -> String { "You joined \(space.name). Find it in your spaces." }
}

public struct Channel: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let spaceId: String
    public let name: String
    public let `private`: Bool
    public let joined: Bool
    /// The category the sidebar lists this channel under; nil for none.
    public let categoryId: String?
    /// The viewer's bits in this channel as a decimal string; nil from older
    /// servers and partial payloads (keep the bits you had).
    public var permissions: String?

    private enum CodingKeys: String, CodingKey { case id, spaceId, name, `private`, joined, categoryId, permissions }
    public init(id: String, spaceId: String, name: String, private: Bool, joined: Bool = true, categoryId: String? = nil, permissions: String? = nil) {
        self.id = id; self.spaceId = spaceId; self.name = name; self.private = `private`; self.joined = joined
        self.categoryId = categoryId; self.permissions = permissions
    }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decode(String.self, forKey: .id)
        spaceId = try values.decode(String.self, forKey: .spaceId)
        name = try values.decode(String.self, forKey: .name)
        `private` = try values.decode(Bool.self, forKey: .private)
        joined = try values.decodeIfPresent(Bool.self, forKey: .joined) ?? true
        categoryId = try values.decodeIfPresent(String.self, forKey: .categoryId)
        permissions = try values.decodeIfPresent(String.self, forKey: .permissions)
    }

    /// The same channel listed under `categoryID` (nil for none).
    public func inCategory(_ categoryID: String?) -> Channel {
        Channel(id: id, spaceId: spaceId, name: name, private: `private`, joined: joined, categoryId: categoryID, permissions: permissions)
    }

    /// This channel carrying `other`'s bits when it arrived without its own.
    func keepingPermissions(of other: Channel?) -> Channel {
        guard permissions == nil, let other, other.id == id, let bits = other.permissions else { return self }
        var channel = self; channel.permissions = bits; return channel
    }
}

/// An owner-named group of channels, titled with an optional emoji.
public struct ChannelCategory: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let emoji: String?

    public init(id: String, name: String, emoji: String? = nil) { self.id = id; self.name = name; self.emoji = emoji }

    /// The emoji, then the name, as pickers list it.
    public var title: String { emoji.map { "\($0) \(name)" } ?? name }
}

/// One sidebar group of joined channels: `category` nil for those outside any.
public struct ChannelGroup: Equatable, Sendable {
    public let category: ChannelCategory?
    public let channels: [Channel]
}

/// Shared category rules: web's CATEGORY_LIMIT, name check and collapsed set.
public enum ChannelCategories {
    /// The server's per-space category limit (409 past it).
    public static let limit = 50
    public static let deleteDetail = "Its channels stay, listed without a category."
    private static let collapsedKey = "caper.collapsedCategories"

    /// Nil when the server accepts `name` once trimmed: 1-50 characters.
    public static func nameError(_ name: String) -> String? {
        let clean = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if clean.isEmpty { return "Enter a category name." }
        return clean.count > 50 ? "Use 50 characters or fewer." : nil
    }

    /// The picker's choices: No category (nil), then each category's title.
    public static func choices(_ categories: [ChannelCategory]) -> [(id: String?, title: String)] {
        [(nil, "No category")] + categories.map { ($0.id, $0.title) }
    }

    static func savedCollapsed(_ defaults: UserDefaults = .standard) -> Set<String> {
        Set(defaults.stringArray(forKey: collapsedKey) ?? [])
    }
    static func saveCollapsed(_ ids: Set<String>, _ defaults: UserDefaults = .standard) {
        defaults.set(ids.sorted(), forKey: collapsedKey)
    }
}

public struct ChannelInvitation: Codable, Equatable, Identifiable, Sendable {
    public var id: String { channel.id }
    public let channel: Channel
    public let inviter: Inviter
}

public struct UnreadChannel: Codable, Equatable, Sendable {
    public let id: String
    public let lastSeq: String
    public var readSeq: String? = nil
    public var unreadCount: Int? = nil
    /// Unread messages that @mention or reply to the reader.
    public var mentionCount: Int? = nil
}

public struct UnreadSpace: Codable, Equatable, Sendable {
    public let id: String
    public var channels: [UnreadChannel]
}

public struct SpaceVoiceActivityResponse: Codable, Sendable {
    public let spaceIds: [String]
}

public struct UnreadSpacesResponse: Codable, Sendable {
    public let spaces: [UnreadSpace]
    public let feedbackWaiting: Int
    public let badgeCount: Int?

    private enum CodingKeys: String, CodingKey { case spaces, feedbackWaiting, badgeCount }

    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        spaces = try values.decode([UnreadSpace].self, forKey: .spaces)
        feedbackWaiting = try values.decodeIfPresent(Int.self, forKey: .feedbackWaiting) ?? 0
        badgeCount = try values.decodeIfPresent(Int.self, forKey: .badgeCount)
    }
}

public struct DirectMessagePeer: Codable, Equatable, Sendable {
    public var admin: Bool? = nil
    public let id: String
    public let username: String
    public let displayName: String
    public var avatarId: Int? = nil
    /// The server-side "Caper" account: every top-level message sent to it is
    /// a feedback report. Missing means false.
    public var team: Bool? = nil
    public var avatarAsset: String? = nil
    public var avatarUrl: String? = nil

    public var isTeam: Bool { team == true }
    public var canBlock: Bool { admin != true && !isTeam }
}

extension DirectMessagePeer: AvatarPictureCarrying {}

/// A group DM's name and people, listed with `GET /api/dms?groups=1`.
public struct DirectMessageGroup: Codable, Equatable, Sendable {
    /// Groups hold up to ten people, you included.
    public static let memberLimit = 10
    /// Nil shows `title`, the other members' names.
    public let name: String?
    /// The name, or the other members' display names joined with ", ".
    public let title: String
    /// Who started it (or the longest-standing member after they left): only they remove people.
    public let ownerId: String
    /// In the order they joined, you included.
    public let members: [Person]

    public init(name: String?, title: String, ownerId: String, members: [Person]) {
        self.name = name; self.title = title; self.ownerId = ownerId; self.members = members
    }

    /// Everyone but you, in join order: who the group's picture and `@` suggestions show.
    public func others(accountID: String?) -> [Person] { members.filter { $0.id != accountID } }

    func with(members: [Person]) -> DirectMessageGroup {
        DirectMessageGroup(name: name, title: title, ownerId: ownerId, members: members)
    }
}

/// A two-person DM (or your notes) has `peer`; a group DM has `group` instead.
public struct DirectMessageConversation: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    /// The other person, or you in your notes; nil for a group.
    public let peer: DirectMessagePeer?
    /// Nil for a two-person DM.
    public let group: DirectMessageGroup?
    public let lastSeq: String
    public let readSeq: String
    /// Missing on older servers: `accepted`.
    public let status: DirectMessageStatus
    /// You blocked the peer (they are never told). Missing means false.
    public let blocked: Bool
    /// Incoming main-timeline messages; nil on older servers (never infer from event cursors).
    public let unreadCount: Int?

    /// Server message counts override event gaps; the cursor still clears local read acknowledgements.
    public var unread: Bool {
        status != .incoming && !blocked && (unreadCount.map { $0 > 0 } ?? true)
            && (try? Sequence.compare(lastSeq, readSeq)) == .orderedDescending
    }

    /// What it is called: the peer's name, or the group's title.
    public var title: String { group?.title ?? peer?.displayName ?? "" }
    /// Your notes: the pair whose other side is you.
    public func isSelf(accountID: String?) -> Bool { accountID != nil && peer?.id == accountID }
    /// Everyone in it whose profile the list returned: the peer, or the group's members.
    public var people: [DirectMessagePeer] {
        if let peer { return [peer] }
        return (group?.members ?? []).map {
            DirectMessagePeer(admin: $0.admin, id: $0.id, username: $0.username, displayName: $0.displayName, avatarId: $0.avatarId,
                              avatarAsset: $0.avatarAsset, avatarUrl: $0.avatarUrl)
        }
    }
    /// Whose faces its picture shows: the peer, or two of a group's other
    /// members, front first (web's GroupAvatar).
    public func pictured(accountID: String?) -> [DirectMessagePeer] {
        guard group != nil else { return people }
        let others = people.filter { $0.id != accountID }
        return Array((others.isEmpty ? people : others).prefix(2))
    }

    private enum CodingKeys: String, CodingKey { case id, peer, group, lastSeq, readSeq, status, blocked, unreadCount }
    public init(id: String, peer: DirectMessagePeer?, group: DirectMessageGroup? = nil, lastSeq: String, readSeq: String,
                status: DirectMessageStatus = .accepted, blocked: Bool = false, unreadCount: Int? = nil) {
        self.id = id; self.peer = peer; self.group = group; self.lastSeq = lastSeq; self.readSeq = readSeq
        self.status = status; self.blocked = blocked; self.unreadCount = unreadCount
    }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decode(String.self, forKey: .id)
        // A group row has no `peer`; every other row still requires one.
        let group = try values.decodeIfPresent(DirectMessageGroup.self, forKey: .group)
        self.group = group
        if group == nil { peer = try values.decode(DirectMessagePeer.self, forKey: .peer) } else { peer = nil }
        lastSeq = try values.decode(String.self, forKey: .lastSeq)
        readSeq = try values.decode(String.self, forKey: .readSeq)
        // An unknown future status is treated like an older server's omission.
        status = (try? values.decodeIfPresent(DirectMessageStatus.self, forKey: .status)) ?? .accepted
        blocked = (try? values.decodeIfPresent(Bool.self, forKey: .blocked)) ?? false
        unreadCount = try values.decodeIfPresent(Int.self, forKey: .unreadCount)
    }

    func with(readSeq: String) -> DirectMessageConversation {
        DirectMessageConversation(id: id, peer: peer, group: group, lastSeq: lastSeq, readSeq: readSeq, status: status, blocked: blocked, unreadCount: unreadCount)
    }
    func with(blocked: Bool) -> DirectMessageConversation {
        DirectMessageConversation(id: id, peer: peer, group: group, lastSeq: lastSeq, readSeq: readSeq, status: status, blocked: blocked, unreadCount: unreadCount)
    }
    func with(peer: DirectMessagePeer?, group: DirectMessageGroup?) -> DirectMessageConversation {
        DirectMessageConversation(id: id, peer: peer, group: group, lastSeq: lastSeq, readSeq: readSeq, status: status, blocked: blocked, unreadCount: unreadCount)
    }
}

public struct DirectMessagesResponse: Codable, Sendable {
    public let conversations: [DirectMessageConversation]
}

/// An account that shares an active space or a DM with you, from
/// `GET /api/people` (you excluded, ordered by username, at most 500).
public struct Person: Codable, Equatable, Identifiable, Sendable {
    public var admin: Bool? = nil
    public let id: String
    public let username: String
    public let displayName: String
    public var avatarId: Int? = nil
    public var avatarAsset: String? = nil
    public var avatarUrl: String? = nil
}

extension Person: AvatarPictureCarrying {}

public struct PeopleResponse: Codable, Sendable {
    public let people: [Person]
}

public struct PushConfiguration: Codable, Equatable, Sendable {
    public let platforms: [String]
}

public struct Member: Codable, Equatable, Identifiable, Sendable {
    public var admin: Bool? = nil
    public let id: String
    public let username: String
    public let displayName: String
    public let owner: Bool
    public var avatarId: Int? = nil
    public var avatarAsset: String? = nil
    public var avatarUrl: String? = nil
    /// The member's roles (never `@everyone`); nil from older servers.
    public var roleIds: [String]? = nil

    func withProfile(_ account: Account?) -> Member {
        guard let account, id == account.id else { return self }
        // A regenerated mascot shows on your own row even before your profile is complete.
        let avatarId = account.avatarId ?? avatarId
        guard let username = account.username, let name = account.displayName else {
            return Member(admin: admin, id: id, username: username, displayName: displayName, owner: owner,
                          avatarId: avatarId, avatarAsset: avatarAsset, avatarUrl: avatarUrl, roleIds: roleIds)
        }
        let picture = account.ownPicture(asset: avatarAsset, url: avatarUrl)
        return Member(admin: admin, id: id, username: username, displayName: name, owner: owner,
                      avatarId: avatarId, avatarAsset: picture.asset, avatarUrl: picture.url, roleIds: roleIds)
    }
}

extension Member: AvatarPictureCarrying {}

public struct SpaceLimits: Codable, Equatable, Sendable {
    public let ownedSpaces: Int
    public let totalSpaces: Int
    public let channelsPerSpace: Int
}

public struct SpacesResponse: Codable, Sendable {
    public let spaces: [Space]
    public let invitations: [Space]
    public let limits: SpaceLimits

    private enum CodingKeys: String, CodingKey { case spaces, invitations, limits }
    public init(spaces: [Space], invitations: [Space] = [], limits: SpaceLimits) {
        self.spaces = spaces; self.invitations = invitations; self.limits = limits
    }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        spaces = try values.decode([Space].self, forKey: .spaces)
        invitations = try values.decodeIfPresent([Space].self, forKey: .invitations) ?? []
        limits = try values.decode(SpaceLimits.self, forKey: .limits)
    }
}

public struct SpaceDetail: Codable, Equatable, Sendable {
    public let space: Space
    public let channels: [Channel]
    /// The space's channel categories in display order; empty on older servers.
    public let categories: [ChannelCategory]
    public let members: [Member]
    public let channelInvitations: [ChannelInvitation]
    /// Private channels you can read: who can read each (owner and grants).
    public let channelMembers: [String: [String]]
    /// The public channel "joined the space" messages go to; nil when they're
    /// off (and from servers without them).
    public var joinChannelId: String?
    /// Everyone in the space; `members` is only the first page when this is
    /// larger. Nil from servers that send the whole roster.
    public var memberCount: Int?
    /// The space's roles, highest first with `@everyone` last; empty on older servers.
    public var roles: [SpaceRole]

    /// The space payload lists only the first page of a larger space, whose
    /// later pages and search come from the members endpoint (web's `paged`).
    public var membersPaged: Bool { space.demo != true && (memberCount ?? 0) > members.count }

    /// A copy with the given parts replaced and every other field kept, so a
    /// new field can't be dropped by a partial rebuild.
    func with(space: Space? = nil, channels: [Channel]? = nil, categories: [ChannelCategory]? = nil, members: [Member]? = nil,
              channelInvitations: [ChannelInvitation]? = nil, channelMembers: [String: [String]]? = nil) -> SpaceDetail {
        SpaceDetail(space: space ?? self.space, channels: channels ?? self.channels, categories: categories ?? self.categories,
                    members: members ?? self.members,
                    channelInvitations: channelInvitations ?? self.channelInvitations, channelMembers: channelMembers ?? self.channelMembers,
                    joinChannelId: joinChannelId, memberCount: memberCount, roles: roles)
    }

    /// This detail keeping `previous`'s permission bits where it arrived
    /// without them (an older server or a partial rebuild).
    func keepingPermissions(of previous: SpaceDetail?) -> SpaceDetail {
        guard let previous, previous.space.id == space.id else { return self }
        let known = Dictionary(previous.channels.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        var next = with(space: space.keepingPermissions(of: previous.space), channels: channels.map { $0.keepingPermissions(of: known[$0.id]) })
        if next.roles.isEmpty { next.roles = previous.roles }
        return next
    }

    /// The sidebar's joined channels in order: those outside any category first
    /// (a channel whose category is gone counts as outside), then each category
    /// with its channels. Categories with no joined channels appear only when
    /// `includeEmpty` (owners fill them).
    public func channelGroups(includeEmpty: Bool) -> [ChannelGroup] {
        let joined = channels.filter(\.joined)
        let known = Set(categories.map(\.id))
        var groups = [ChannelGroup(category: nil, channels: joined.filter { $0.categoryId.map { !known.contains($0) } ?? true })]
        for category in categories {
            let listed = joined.filter { $0.categoryId == category.id }
            if includeEmpty || !listed.isEmpty { groups.append(ChannelGroup(category: category, channels: listed)) }
        }
        return groups
    }

    /// The category `channel` lists under, nil when none or when it is gone.
    public func category(of channel: Channel) -> ChannelCategory? {
        channel.categoryId.flatMap { id in categories.first { $0.id == id } }
    }

    func withProfile(_ account: Account?) -> SpaceDetail {
        with(members: members.map { $0.withProfile(account) })
    }

    /// The member list for a channel: a private channel's readers first, then
    /// the rest of the space, each in the space's order. Nil groups for public channels.
    public func memberGroups(channelID: String?) -> (inChannel: [Member], others: [Member])? {
        guard let channelID, let ids = channelMembers[channelID].map(Set.init) else { return nil }
        return (members.filter { ids.contains($0.id) }, members.filter { !ids.contains($0.id) })
    }

    /// `members` in the order the member list shows them for `channelID`.
    public func memberOrder(channelID: String?) -> [Member] {
        memberGroups(channelID: channelID).map { $0.inChannel + $0.others } ?? members
    }

    private enum CodingKeys: String, CodingKey { case space, channels, categories, members, channelInvitations, channelMembers, joinChannelId, memberCount, roles }
    public init(space: Space, channels: [Channel], categories: [ChannelCategory] = [], members: [Member], channelInvitations: [ChannelInvitation] = [],
                channelMembers: [String: [String]] = [:], joinChannelId: String? = nil, memberCount: Int? = nil, roles: [SpaceRole] = []) {
        self.space = space; self.channels = channels; self.categories = categories; self.members = members
        self.channelInvitations = channelInvitations
        self.channelMembers = channelMembers; self.joinChannelId = joinChannelId; self.memberCount = memberCount; self.roles = roles
    }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        space = try values.decode(Space.self, forKey: .space)
        channels = try values.decode([Channel].self, forKey: .channels)
        categories = try values.decodeIfPresent([ChannelCategory].self, forKey: .categories) ?? []
        members = try values.decode([Member].self, forKey: .members)
        channelInvitations = try values.decodeIfPresent([ChannelInvitation].self, forKey: .channelInvitations) ?? []
        channelMembers = try values.decodeIfPresent([String: [String]].self, forKey: .channelMembers) ?? [:]
        joinChannelId = try values.decodeIfPresent(String.self, forKey: .joinChannelId)
        memberCount = try values.decodeIfPresent(Int.self, forKey: .memberCount)
        roles = try values.decodeIfPresent([SpaceRole].self, forKey: .roles) ?? []
    }
}

/// `dnd`: connected with Do Not Disturb on, shown instead of online or idle.
public enum PresenceStatus: String, Codable, Sendable {
    case online, idle, dnd, offline, unknown

    /// A gateway snapshot entry's status; `doNotDisturb` replaces a connected one.
    public init?(snapshot value: [String: Any]) {
        guard let raw = value["status"] as? String, let status = PresenceStatus(rawValue: raw), status != .dnd else { return nil }
        self = value["doNotDisturb"] as? Bool == true && (status == .online || status == .idle) ? .dnd : status
    }

    /// Listed under Online: online, idle or Do Not Disturb.
    public var connected: Bool { self == .online || self == .idle || self == .dnd }

    /// The status as member lists and screen readers name it.
    public var label: String {
        switch self {
        case .online: "Online"
        case .idle: "Idle"
        case .dnd: "Do Not Disturb"
        case .offline: "Offline"
        case .unknown: "Status unavailable"
        }
    }
}

public struct PresenceMember: Codable, Equatable, Sendable {
    public let userId: String
    public let status: PresenceStatus
}

public enum WorkspaceValidation {
    public static func normalizeUsername(_ value: String) -> String {
        String(value.lowercased().filter { $0.isASCII && ($0.isLowercase || $0.isNumber || $0 == "_") }.prefix(32))
    }

    public static func usernameError(_ value: String) -> String? {
        (3...32).contains(value.utf8.count) && value.utf8.allSatisfy({
            (97...122).contains($0) || (48...57).contains($0) || $0 == 95
        }) ? nil : "Username must be 3–32 lowercase letters, numbers, or underscores."
    }

    /// Web's confirmation after inviting someone to a space or a private channel.
    public static let invitationSent = "Invitation sent. They must accept before joining."

    /// Web's check before inviting: someone already a member or already invited.
    public static func inviteError(username: String, members: [Member], invited: [Member], channel: Bool) -> String? {
        if members.contains(where: { $0.username == username }) {
            return channel ? "This person already has access to this channel." : "This person is already in the space."
        }
        if invited.contains(where: { $0.username == username }) { return "This person already has a pending invitation." }
        return nil
    }

    /// Web's wording for the server's member and invitation errors.
    public static func memberMessage(_ error: Error) -> String {
        guard let api = error as? APIError else { return error.localizedDescription }
        switch api.message {
        case "user not found": return "User not found. Check the username and try again."
        case "user already in space": return "This person is already in the space."
        case "user already in channel": return "This person already has access to this channel."
        case "user already invited": return "This person already has a pending invitation."
        case "invalid username": return "Use 3–32 lowercase letters, numbers, or underscores."
        default: return api.message
        }
    }

    /// Web's spaceNameError (apps/web/src/spaces/client.ts) on the name as
    /// typed, through shared Rust (shared/names/channel-cases.json).
    public static func spaceNameError(_ value: String) -> String? {
        ascii(value) { caper_mobile_name_error($0, $1, false) }
    }

    /// The space name web sends: `name.trim()`, with JavaScript's white space.
    public static func spaceName(_ value: String) -> String {
        var source = value
        return source.withUTF8 { bytes in
            let span = caper_mobile_space_name(bytes.baseAddress, bytes.count)
            defer { caper_mobile_ints_free(span) }
            return String(decoding: UnsafeBufferPointer(rebasing: bytes[Int(span.data[2])..<Int(span.data[3])]), as: UTF8.self)
        }
    }

    /// Web's normalizeChannelName: a channel name as typed, keeping a trailing dash.
    public static func normalizeChannelName(_ value: String) -> String {
        ascii(value) { bytes, count in caper_mobile_channel_name(bytes, count) } ?? ""
    }

    /// Web's channelNameError; check the name without its trailing dash.
    public static func channelNameError(_ value: String) -> String? {
        ascii(value) { caper_mobile_name_error($0, $1, true) }
    }

    /// The ASCII text `call` returns for `value`, or nil when it returns none.
    private static func ascii(_ value: String, _ call: (UnsafePointer<UInt8>?, Int) -> CaperMobileInts) -> String? {
        var source = value
        return source.withUTF8 { bytes in
            let result = call(bytes.baseAddress, bytes.count)
            defer { caper_mobile_ints_free(result) }
            guard result.len > 0 else { return nil }
            return String(decoding: UnsafeBufferPointer(start: result.data, count: result.len).map { UInt8(truncatingIfNeeded: $0) }, as: UTF8.self)
        }
    }
}

public struct ChatAuthor: Codable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let isGuest: Bool
    public var avatarId: Int? = nil
    /// Sent by a Caper feedback team member, stamped by the server at send
    /// time. Missing means not an admin.
    public var admin: Bool? = nil
    public var avatarAsset: String? = nil
    public var avatarUrl: String? = nil
    /// Their personal typing indicator; only `typing.updated` events carry it.
    public var typingStatus: TypingStatus? = nil

    public var isAdmin: Bool { admin == true }
}

extension ChatAuthor: AvatarPictureCarrying {}

/// `GET`/`PUT /api/account/typing-status`, `typingStatus` on
/// `/api/account/me` and on a `typing.updated` author: up to three Unicode
/// emoji (order kept, repeats allowed) and the word that replaces "typing".
/// A nil `verb` is the plain "typing".
public struct TypingStatus: Codable, Equatable, Hashable, Sendable {
    public static let emojiMax = 3
    public static let verbMax = 24
    public static let plain = TypingStatus(emojis: [], verb: nil)

    public var emojis: [String]
    public var verb: String?

    public init(emojis: [String], verb: String?) {
        self.emojis = emojis; self.verb = verb
    }

    /// What Settings would save: a blank word is the plain "typing".
    public static func draft(emojis: [String], verb: String) -> TypingStatus {
        let word = verb.trimmingCharacters(in: .whitespacesAndNewlines)
        return TypingStatus(emojis: Array(emojis.prefix(emojiMax)), verb: word.isEmpty ? nil : word)
    }

    /// The word field's text cut to the server's 24 characters.
    public static func limitVerb(_ text: String) -> String {
        guard text.unicodeScalars.count > verbMax else { return text }
        var scalars = String.UnicodeScalarView()
        scalars.append(contentsOf: text.unicodeScalars.prefix(verbMax))
        return String(scalars)
    }

    /// Anything but the plain indicator.
    public var isCustom: Bool { !emojis.isEmpty || verb != nil }

    private enum CodingKeys: String, CodingKey { case emojis, verb }

    /// Lenient: a malformed status reads as the plain one rather than failing
    /// the account or the typing event that carries it.
    public init(from decoder: Decoder) throws {
        let values = try? decoder.container(keyedBy: CodingKeys.self)
        let list: [String]? = try? values?.decodeIfPresent([String].self, forKey: .emojis)
        emojis = Array((list ?? []).prefix(Self.emojiMax))
        let word: String? = try? values?.decodeIfPresent(String.self, forKey: .verb)
        verb = word.flatMap { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : $0 }
    }

    /// `verb` is sent as `null` for the plain word.
    public func encode(to encoder: Encoder) throws {
        var values = encoder.container(keyedBy: CodingKeys.self)
        try values.encode(emojis, forKey: .emojis)
        if let verb { try values.encode(verb, forKey: .verb) } else { try values.encodeNil(forKey: .verb) }
    }
}

/// The row under a conversation while people type, as web's `typingIndicator`:
/// one person shows their own status ("Rose is yapping…" beside their emoji,
/// which replace the dots); two or more keep the plain wording and the dots,
/// so nobody's status speaks for the group.
public struct TypingIndicator: Equatable, Sendable {
    public let label: String
    /// Up to three emoji shown in place of the dots; empty shows the dots.
    public let emojis: [String]

    /// `status`: the typist's own, used only when one person types.
    public init(names: [String], status: TypingStatus?) {
        switch names.count {
        case 0: label = ""; emojis = []
        case 1:
            let verb = status?.verb.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.flatMap { $0.isEmpty ? nil : $0 } ?? "typing"
            label = "\(names[0]) is \(verb)…"; emojis = Array((status?.emojis ?? []).prefix(TypingStatus.emojiMax))
        case 2: label = "\(names.joined(separator: " and ")) are typing…"; emojis = []
        default: label = "Several people are typing…"; emojis = []
        }
    }

    public init(_ authors: [ChatAuthor]) {
        self.init(names: authors.map(\.name), status: authors.count == 1 ? authors[0].typingStatus : nil)
    }

    public var isEmpty: Bool { label.isEmpty }
}

/// One `content.mentions` entry, as resolved by the server on send.
public enum MessageMention: Codable, Equatable, Hashable, Sendable {
    case user(id: String, username: String)
    case role(id: String, name: String, color: Int?)
    case channel(id: String, name: String)
    case everyone
    case here
    /// `@feedback` or `@caper`: the Caper team was asked to look at this conversation.
    case feedback

    private enum Keys: String, CodingKey { case type, id, username, name, color }

    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: Keys.self)
        let type = try values.decode(String.self, forKey: .type)
        switch type {
        case "user": self = .user(id: try values.decode(String.self, forKey: .id), username: try values.decode(String.self, forKey: .username))
        case "role": self = .role(id: try values.decode(String.self, forKey: .id), name: try values.decode(String.self, forKey: .name), color: try values.decodeIfPresent(Int.self, forKey: .color))
        case "channel": self = .channel(id: try values.decode(String.self, forKey: .id), name: try values.decode(String.self, forKey: .name))
        case "everyone": self = .everyone
        case "here": self = .here
        case "feedback": self = .feedback
        default: throw DecodingError.dataCorruptedError(forKey: .type, in: values, debugDescription: "Unknown mention type \(type)")
        }
    }

    public func encode(to encoder: Encoder) throws {
        var values = encoder.container(keyedBy: Keys.self)
        switch self {
        case let .user(id, username):
            try values.encode("user", forKey: .type)
            try values.encode(id, forKey: .id)
            try values.encode(username, forKey: .username)
        case let .role(id, name, color):
            try values.encode("role", forKey: .type)
            try values.encode(id, forKey: .id)
            try values.encode(name, forKey: .name)
            try values.encodeIfPresent(color, forKey: .color)
        case let .channel(id, name):
            try values.encode("channel", forKey: .type)
            try values.encode(id, forKey: .id)
            try values.encode(name, forKey: .name)
        case .everyone: try values.encode("everyone", forKey: .type)
        case .here: try values.encode("here", forKey: .type)
        case .feedback: try values.encode("feedback", forKey: .type)
        }
    }
}

/// Decodes one `mentions` element without failing the message: entries of an
/// unknown type (from a newer server) or a malformed shape become nil.
private struct LenientMessageMention: Decodable {
    let value: MessageMention?
    init(from decoder: Decoder) throws { value = try? MessageMention(from: decoder) }
}

public struct ChatContent: Codable, Equatable, Sendable {
    public let version: Int
    public let type: String
    public let text: String
    /// Additive and optional. Malformed entries are skipped, never failing the
    /// message or its history page; `nil` when the field is absent or unusable.
    public var attachments: [ChatAttachment]?
    /// `content.mentions`, in first-appearance order. Optional on the wire:
    /// older messages and servers omit it, so it decodes as empty.
    public let mentions: [MessageMention]
    /// `content.gif`: a KLIPY GIF or sticker shown below the text. nil when
    /// absent or when it breaks the shared rules; the text then shows alone.
    public var gif: ChatGif?
    /// Link preview cards (`LinkEmbeds`), filled in after sending. Malformed
    /// cards are skipped like attachments; nil when absent or unusable.
    public var embeds: [ChatEmbed]?
    /// Sent with the composer's preview removed: the server makes no cards.
    public var suppressEmbeds: Bool?
    /// `"joined"`: the server announced the author joining the space
    /// (`JoinRuns`); `text` is the fallback older clients show.
    public var event: String?

    private enum CodingKeys: String, CodingKey { case version, type, text, attachments, mentions, gif, embeds, suppressEmbeds, event }
    public init(version: Int, type: String, text: String, attachments: [ChatAttachment]? = nil, mentions: [MessageMention] = [], gif: ChatGif? = nil,
                embeds: [ChatEmbed]? = nil, suppressEmbeds: Bool? = nil, event: String? = nil) {
        self.version = version; self.type = type; self.text = text; self.attachments = attachments; self.mentions = mentions; self.gif = gif
        self.embeds = embeds; self.suppressEmbeds = suppressEmbeds; self.event = event
    }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        version = try values.decode(Int.self, forKey: .version)
        type = try values.decode(String.self, forKey: .type)
        text = try values.decode(String.self, forKey: .text)
        // Not an array (or null): ignore the field. Otherwise keep valid entries.
        attachments = values.decodeLossyAttachments(forKey: .attachments)
        // Mentions are decoration: a malformed list must not drop the message.
        let entries = try? values.decodeIfPresent([LenientMessageMention].self, forKey: .mentions)
        mentions = entries?.compactMap { $0.value } ?? []
        // Malformed or unsafe GIFs are ignored, never failing the message or its page.
        gif = try? values.decodeIfPresent(ChatGif.self, forKey: .gif)
        // Cards are decoration too: a bad card never drops the message.
        embeds = values.decodeLossyEmbeds(forKey: .embeds)
        suppressEmbeds = (try? values.decodeIfPresent(Bool.self, forKey: .suppressEmbeds)) ?? nil
        event = (try? values.decodeIfPresent(String.self, forKey: .event)) ?? nil
    }
    public func encode(to encoder: Encoder) throws {
        var values = encoder.container(keyedBy: CodingKeys.self)
        try values.encode(version, forKey: .version)
        try values.encode(type, forKey: .type)
        try values.encode(text, forKey: .text)
        try values.encodeIfPresent(attachments, forKey: .attachments)
        if !mentions.isEmpty { try values.encode(mentions, forKey: .mentions) }
        try values.encodeIfPresent(gif, forKey: .gif)
        try values.encodeIfPresent(embeds, forKey: .embeds)
        try values.encodeIfPresent(suppressEmbeds, forKey: .suppressEmbeds)
        try values.encodeIfPresent(event, forKey: .event)
    }
}

public struct MessageVersion: Codable, Equatable, Identifiable, Sendable {
    public let revision: Int
    public let content: ChatContent
    public let createdAt: String
    public var id: Int { revision }
}

public struct MessageVersions: Codable, Sendable {
    public let messageId: String
    public let versions: [MessageVersion]
    public let hasMore: Bool

    func isValid(messageID: String, before: Int?) -> Bool {
        return messageId == messageID && versions.count <= 50 && versions.enumerated().allSatisfy { index, version in
            version.revision > 0 && (before == nil || version.revision < before!)
                && (index == 0 || version.revision < versions[index - 1].revision)
                && version.content.version == 1 && version.content.type == "text"
                && MessageValidation.error(for: version.content.text, attachmentCount: version.content.attachments?.count ?? 0, hasGif: version.content.gif != nil) == nil
                && CaperDates.parseISO8601(version.createdAt) != nil
        }
    }
}

struct MessageDiffToken: Equatable {
    let text: String
    let changed: Bool
}

/// Each version as runs, marked where web's history view highlights it (shared/messages/history_diff.rs).
func messageDiff(before: String, after: String) -> ([MessageDiffToken], [MessageDiffToken]) {
    var old = before, new = after
    return old.withUTF8 { oldBytes in
        new.withUTF8 { newBytes in
            let spans = caper_mobile_history_diff_spans(oldBytes.baseAddress, oldBytes.count, newBytes.baseAddress, newBytes.count)
            defer { caper_mobile_ints_free(spans) }
            let split = 1 + Int(spans.data[0]) * 4
            func runs(_ bytes: UnsafeBufferPointer<UInt8>, _ range: Range<Int>) -> [MessageDiffToken] {
                var result: [MessageDiffToken] = []
                var end = 0
                func add(_ start: Int, _ limit: Int, _ changed: Bool) {
                    if start < limit { result.append(.init(text: String(decoding: UnsafeBufferPointer(rebasing: bytes[start..<limit]), as: UTF8.self), changed: changed)) }
                }
                for span in stride(from: range.lowerBound, to: range.upperBound, by: 4) {
                    let start = Int(spans.data[span + 2]), limit = Int(spans.data[span + 3])
                    add(end, start, false)
                    add(start, limit, true)
                    end = limit
                }
                add(end, bytes.count, false)
                return result
            }
            return (runs(oldBytes, 1..<split), runs(newBytes, split..<spans.len))
        }
    }
}

public struct MessagePin: Codable, Equatable, Sendable {
    public let author: ChatAuthor
    public let createdAt: String
}

/// A DM call record's state (`call` next to `content`): the server posts the
/// record, authored by the caller, when the first person joins an empty DM
/// call. `endedAt` is set once the room empties and never clears; `answered`
/// is final then. Malformed fields read as an open, unanswered call.
public struct MessageCall: Codable, Equatable, Sendable {
    public var endedAt: String?
    public var answered: Bool

    public init(endedAt: String? = nil, answered: Bool = false) {
        self.endedAt = endedAt; self.answered = answered
    }

    private enum CodingKeys: String, CodingKey { case endedAt, answered }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        endedAt = (try? values.decodeIfPresent(String.self, forKey: .endedAt)) ?? nil
        answered = (try? values.decodeIfPresent(Bool.self, forKey: .answered)) ?? false
    }

    public var ended: Bool { endedAt != nil }
}

/// Local presentation only. Never seed revision caches or history with these values.
struct MessageMutations {
    struct PinIntent { let message: ChatMessage; let pin: MessagePin? }
    var pins: [String: PinIntent] = [:]
    var edits: [String: (text: String, revision: Int)] = [:]

    func project(_ message: ChatMessage) -> ChatMessage {
        var result = message
        if let intent = pins[message.id] { result.pin = intent.pin }
        if let edit = edits[message.id], (message.revision ?? 1) <= edit.revision {
            // Edits change text only; the message keeps its files, GIF and cards. Mentions are resolved by the server.
            result.content = ChatContent(version: 1, type: "text", text: edit.text, attachments: message.content.attachments, gif: message.content.gif,
                                         embeds: message.content.embeds, suppressEmbeds: message.content.suppressEmbeds)
        }
        return result
    }

    func pinned(messages: [ChatMessage], confirmed: [ChatMessage]) -> [ChatMessage] {
        var rows = Dictionary(uniqueKeysWithValues: confirmed.map { ($0.id, $0) })
        for (id, intent) in pins {
            if intent.pin == nil { rows[id] = nil }
            else { rows[id] = messages.first { $0.id == id } ?? rows[id] ?? intent.message }
        }
        return rows.values.map(project).sorted {
            (try? Sequence.compare($0.pinSeq ?? "0", $1.pinSeq ?? "0")) == .orderedDescending
        }
    }
}

public struct ChatMessage: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let channelId: String
    public let seq: String
    public var author: ChatAuthor
    public var content: ChatContent
    public let createdAt: String
    public let clientMessageId: String
    public var reactions: [MessageReaction]? = nil
    public var reactionSeq: String? = nil
    /// The `message.attachments` event that produced `content.attachments`;
    /// absent until the media worker first updates this message's files.
    public var attachmentsSeq: String? = nil
    public var pin: MessagePin? = nil
    public var pinSeq: String? = nil
    public var threadRootId: String? = nil
    public var broadcast: Bool? = nil
    public var thread: ThreadSummary? = nil
    public var forward: MessageForward? = nil
    public var forwardSeq: String? = nil
    public var revision: Int? = nil
    public var editedAt: String? = nil
    public var editSeq: String? = nil
    public var replyTo: MessageReply? = nil
    /// Set once the author deleted it: a tombstone with empty content that
    /// keeps its place, author and thread summary.
    public var deletedAt: String? = nil
    /// Set on a DM call record (`CallRecord`): a system row with no actions.
    public var call: MessageCall? = nil
    public var isChannelMessage: Bool { threadRootId == nil || broadcast == true }
    public var isCallRecord: Bool { call != nil }
    public var isDeleted: Bool { deletedAt != nil }
    /// A "joined the space" announcement by its author (`JoinRuns`).
    public var isJoin: Bool { content.event == JoinRuns.joinedEvent }

    func withProfile(_ own: ChatAuthor?) -> ChatMessage {
        guard let own, !own.isGuest else { return self }
        func author(_ value: ChatAuthor) -> ChatAuthor {
            guard value.id == own.id else { return value }
            // A snapshot's signature for the same picture may be newer.
            var result = own
            if value.avatarAsset == own.avatarAsset { result.avatarUrl = PictureMerge.fresher(own.avatarUrl, over: value.avatarUrl) }
            // The admin badge is stamped per message by the server; the profile has none.
            result.admin = value.admin
            return result
        }
        var result = self
        result.author = author(self.author)
        if var reply = replyTo, reply.author.id == own.id {
            let admin = reply.author.admin
            reply.author = author(reply.author)
            reply.author.admin = admin
            result.replyTo = reply
        }
        if let pin { result.pin = MessagePin(author: author(pin.author), createdAt: pin.createdAt) }
        if let thread { result.thread = ThreadSummary(replyCount: thread.replyCount, participants: thread.participants.map(author), seq: thread.seq) }
        if let forward { result.forward = MessageForward(message: forward.message?.withProfile(own), seq: forward.seq, origin: forward.origin) }
        return result
    }
}

public struct MessageReply: Codable, Equatable, Sendable {
    public let id: String
    /// Variable so the viewer's own name and picture refresh in place.
    public var author: ChatAuthor
    public let text: String
    public let fullText: String?
    public let hasAttachments: Bool
    public let threadRootId: String?
    public var attachments: [ChatAttachment]? = nil
    /// The quoted message was deleted; its text is no longer sent.
    public var deleted: Bool? = nil
    /// The source's resolved mentions, highlighted in the quote; they never notify.
    public var mentions: [MessageMention] = []
    /// The source's KLIPY GIF or sticker, projected at delivery.
    public var gif: ChatGif? = nil
    /// The source's link preview cards, projected at delivery.
    public var embeds: [ChatEmbed]? = nil
    /// The source's `content.event` (e.g. `"joined"`), projected at delivery.
    public var event: String? = nil
    private enum CodingKeys: String, CodingKey {
        case id, author, text, fullText, hasAttachments, threadRootId, attachments, deleted, mentions, gif, embeds, event
    }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decode(String.self, forKey: .id)
        author = try values.decode(ChatAuthor.self, forKey: .author)
        deleted = try values.decodeIfPresent(Bool.self, forKey: .deleted)
        text = deleted == true ? "" : try values.decode(String.self, forKey: .text)
        fullText = deleted == true ? nil : try values.decodeIfPresent(String.self, forKey: .fullText)
        hasAttachments = deleted == true ? false : try values.decode(Bool.self, forKey: .hasAttachments)
        threadRootId = try values.decodeIfPresent(String.self, forKey: .threadRootId)
        attachments = deleted == true ? nil : values.decodeLossyAttachments(forKey: .attachments)
        let entries = deleted == true ? nil : try? values.decodeIfPresent([LenientMessageMention].self, forKey: .mentions)
        mentions = entries?.compactMap { $0.value } ?? []
        gif = deleted == true ? nil : (try? values.decodeIfPresent(ChatGif.self, forKey: .gif)) ?? nil
        embeds = deleted == true ? nil : values.decodeLossyEmbeds(forKey: .embeds)
        event = deleted == true ? nil : (try? values.decodeIfPresent(String.self, forKey: .event)) ?? nil
    }
    public init(message: ChatMessage) {
        id = message.id; author = message.author; threadRootId = message.threadRootId
        // As the API quotes them: a captionless GIF reads `GIF` / `Sticker`.
        let source = message.content.text.isEmpty && message.forward != nil ? "Forwarded message"
            : message.content.text.isEmpty ? message.content.gif?.kind.label ?? "" : message.content.text
        text = message.isDeleted ? "" : String(String.UnicodeScalarView(source.unicodeScalars.prefix(200)))
        fullText = !message.isDeleted && source.unicodeScalars.count > 200 ? source : nil
        hasAttachments = !message.isDeleted && !(message.content.attachments ?? []).isEmpty
        attachments = message.isDeleted ? nil : message.content.attachments
        deleted = message.isDeleted ? true : nil
        mentions = message.isDeleted ? [] : message.content.mentions
        gif = message.isDeleted ? nil : message.content.gif
        embeds = message.isDeleted || message.content.suppressEmbeds == true ? nil : message.content.embeds
        event = message.isDeleted ? nil : message.content.event
    }

    public var isJoin: Bool { deleted != true && (event == "joined" || text == "joined the space.") }

    /// The quoted message carries a voice note: excerpts read "Voice message".
    public var hasVoice: Bool { deleted != true && (attachments ?? []).contains(where: \.voice) }
}

/// The wording every client uses for deleted messages.
public enum MessageDeletion {
    public static let placeholder = "This message was deleted."
    public static let quote = "Original message was deleted."
    public static let confirmTitle = "Delete message?"
    public static let confirmMessage = "This removes the message for everyone. This can’t be undone."
    public static let failure = "Couldn’t delete the message. Try again."

    /// The server's refusal ("only the author…", "deleting too quickly…") as a
    /// sentence; anything else, such as a dropped connection, reads as `failure`.
    static func failureMessage(for error: Error) -> String {
        guard let refusal = error as? APIError, (400..<500).contains(refusal.status),
              !refusal.message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return failure }
        return FriendlyError.sentence(refusal.message)
    }
}

/// Up in an empty composer edits the viewer's newest message in that
/// composer's conversation, as in Discord and Slack (web `lastEditableMessage`):
/// the channel timeline (top-level messages and broadcast thread replies), or
/// one thread's root and replies. `messages` run oldest to newest.
enum LastEditableMessage {
    static func find(in messages: [ChatMessage], viewerID: String?, threadRootID: String?) -> ChatMessage? {
        guard let viewerID else { return nil }
        return messages.last { message in
            let here = threadRootID.map { message.id == $0 || message.threadRootId == $0 } ?? message.isChannelMessage
            return here && message.author.id == viewerID && !message.isDeleted && message.forward == nil && message.call == nil && !message.isJoin
        }
    }
}

/// Immutable reference breaks the recursive message/forward value layout.
public final class MessageForward: Codable, Equatable, Sendable {
    public let message: ChatMessage?
    public let seq: String
    /// Where the original was posted; absent on an unavailable original.
    public let origin: ForwardOrigin?
    public init(message: ChatMessage?, seq: String, origin: ForwardOrigin? = nil) { self.message = message; self.seq = seq; self.origin = origin }
    public static func == (lhs: MessageForward, rhs: MessageForward) -> Bool { lhs.seq == rhs.seq && lhs.origin == rhs.origin && lhs.message == rhs.message }
    /// The card's label, like Slack's: a private channel or DM stays unnamed.
    public var label: String {
        switch (origin?.kind, origin?.name) {
        case ("channel", let name?): "Forwarded from #\(name)"
        case ("private", _): "Forwarded from a private channel"
        case ("direct", _): "Forwarded from a direct message"
        default: "Forwarded"
        }
    }
}
/// `channel` (with its name), `private` or `direct`; only a public channel is named.
public struct ForwardOrigin: Codable, Equatable, Sendable {
    public let kind: String
    public let name: String?
}
public struct ThreadSummary: Codable, Equatable, Sendable {
    public let replyCount: Int
    public let participants: [ChatAuthor]
    public let seq: String
}
public struct ThreadHistory: Codable, Sendable {
    public let root: ChatMessage
    public let messages: [ChatMessage]
    public let cursor: String
    public let hasMore: Bool
    public let hasNewer: Bool?
    /// The viewer reads this conversation as a feedback team visitor, not a member.
    public var visitor: Bool? = nil
}
public struct ForwardDestination: Codable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let spaceName: String
    public let direct: Bool
    /// Set for channels; sharing into Caper opens the channel in its space.
    public var spaceId: String? = nil
}
public struct ForwardDestinations: Decodable, Sendable { public let destinations: [ForwardDestination] }
public struct ForwardSource: Decodable, Sendable {
    public let spaceId: String?
    public let message: ChatMessage
}
public struct ForwardConversationHistory: Decodable, Sendable {
    public let root: ChatMessage?
    public var messages: [ChatMessage]
    public let cursor: String
    public var hasMore: Bool
    public let source: ForwardSource?
}
public struct MessageForwardEvent: Decodable, Sendable {
    public let type: String
    public let schemaVersion: Int
    public let channelId: String
    public let seq: String
    public let message: ChatMessage
    public var isValid: Bool {
        type == "message.forward" && schemaVersion == 1 && channelId == message.channelId
            && message.forward != nil && message.forwardSeq == seq && message.isValidForward
            && (try? Sequence.compare(seq, "0")) != nil
    }
}
extension ChatMessage {
    var isValidForward: Bool {
        guard let forward else { return true }
        guard (try? Sequence.compare(forward.seq, "0")) != nil,
              forward.message?.forward == nil else { return false }
        return forward.message.map { $0.content.version == 1 && $0.content.type == "text" && (try? Sequence.compare($0.seq, "0")) != nil } ?? true
    }
}

public struct MessageReaction: Codable, Equatable, Sendable, Identifiable {
    public let emoji: String
    public let authorIds: [String]
    /// A custom emoji's details (`emoji` is `custom:{id}`). A malformed or
    /// missing value leaves nil, and the reaction shows `:custom emoji:`.
    public var custom: CustomEmoji? = nil
    public var id: String { emoji }

    public init(emoji: String, authorIds: [String], custom: CustomEmoji? = nil) {
        self.emoji = emoji; self.authorIds = authorIds; self.custom = custom
    }

    private enum CodingKeys: String, CodingKey { case emoji, authorIds, custom }

    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        emoji = try values.decode(String.self, forKey: .emoji)
        authorIds = try values.decode([String].self, forKey: .authorIds)
        custom = CustomEmojiRules.isCustom(emoji) ? (try? values.decodeIfPresent(Lossy<CustomEmoji>.self, forKey: .custom))?.value : nil
    }
}

/// One person in a who-reacted list. `id` is the public user ID used in
/// snapshot `authorIds`; names may be missing.
public struct ReactorPerson: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let username: String?
    public let displayName: String?
    public let avatarId: Int?
    public var avatarAsset: String? = nil
    public var avatarUrl: String? = nil

    public init(id: String, username: String? = nil, displayName: String? = nil, avatarId: Int? = nil,
                avatarAsset: String? = nil, avatarUrl: String? = nil) {
        self.id = id; self.username = username; self.displayName = displayName; self.avatarId = avatarId
        self.avatarAsset = avatarAsset; self.avatarUrl = avatarUrl
    }

    /// Display name, then username, then "Someone".
    public var name: String {
        if let displayName, !displayName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return displayName }
        if let username, !username.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return username }
        return "Someone"
    }
}

extension ReactorPerson: AvatarPictureCarrying {}

public struct ReactorGroup: Codable, Equatable, Sendable {
    public let emoji: String
    /// In reaction order: the first person to react comes first.
    public let authors: [ReactorPerson]
    /// A custom emoji with its current name.
    public var custom: CustomEmoji? = nil

    public init(emoji: String, authors: [ReactorPerson], custom: CustomEmoji? = nil) {
        self.emoji = emoji; self.authors = authors; self.custom = custom
    }

    private enum CodingKeys: String, CodingKey { case emoji, authors, custom }

    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        emoji = try values.decode(String.self, forKey: .emoji)
        authors = try values.decode([ReactorPerson].self, forKey: .authors)
        custom = CustomEmojiRules.isCustom(emoji) ? (try? values.decodeIfPresent(Lossy<CustomEmoji>.self, forKey: .custom))?.value : nil
    }
}

/// `GET /api/chat/channels/{channel}/messages/{message}/reactions`.
public struct ReactorList: Codable, Equatable, Sendable {
    public let messageId: String
    public let reactionSeq: String
    public let reactions: [ReactorGroup]

    public init(messageId: String, reactionSeq: String, reactions: [ReactorGroup]) {
        self.messageId = messageId; self.reactionSeq = reactionSeq; self.reactions = reactions
    }

    func isValid(messageID: String) -> Bool {
        messageId == messageID && (try? Sequence.compare(reactionSeq, "0")) != nil
            && Set(reactions.map(\.emoji)).count == reactions.count
            && reactions.allSatisfy { group in
                !group.emoji.isEmpty && Set(group.authors.map(\.id)).count == group.authors.count
                    && group.authors.allSatisfy { !$0.id.isEmpty }
            }
    }

    /// The people behind `reaction` as the snapshot shows it now, in this
    /// list's reaction order. The list only supplies names: people who have
    /// since removed their reaction are left out, and the viewer's own newer
    /// reaction is added. Returns nil when anyone else is missing, so callers
    /// show the count-only summary and fetch again.
    public func people(for reaction: MessageReaction, viewer: ReactorPerson?) -> [ReactorPerson]? {
        let current = Set(reaction.authorIds)
        var people = (reactions.first { $0.emoji == reaction.emoji }?.authors ?? []).filter { current.contains($0.id) }
        let named = Set(people.map(\.id))
        for id in reaction.authorIds where !named.contains(id) {
            guard let viewer, id == viewer.id else { return nil }
            people.append(reactions.flatMap(\.authors).first(where: { $0.id == id }) ?? viewer)
        }
        return people
    }
}

/// Who reacted, in the wording every Caper client uses.
public enum ReactionSummary {
    /// "You, Alice A, Bob B and 2 others reacted with :thumbs-up:". The
    /// viewer moves to the front as "You"; others keep reaction order.
    public static func text(authors: [ReactorPerson], selfID: String?, emojiName: String?, emoji: String) -> String {
        guard !authors.isEmpty else { return fallback(authorIDs: [], selfID: selfID, emojiName: emojiName, emoji: emoji) }
        var names = authors.map(\.name)
        if let selfID, let index = authors.firstIndex(where: { $0.id == selfID }) {
            names.remove(at: index)
            names.insert("You", at: 0)
        }
        return list(names) + reacted(emojiName: emojiName, emoji: emoji)
    }

    /// Before names load, or when loading fails: only the snapshot's count.
    public static func fallback(authorIDs: [String], selfID: String?, emojiName: String?, emoji: String) -> String {
        let count = authorIDs.count
        let subject: String
        if let selfID, authorIDs == [selfID] { subject = "You" }
        else { subject = "\(count) \(count == 1 ? "person" : "people")" }
        return subject + reacted(emojiName: emojiName, emoji: emoji)
    }

    /// ":thumbs-up:" for a catalog emoji, otherwise the emoji itself.
    public static func emojiLabel(emojiName: String?, emoji: String) -> String {
        guard let emojiName, !emojiName.isEmpty else { return emoji }
        return ":\(emojiName):"
    }

    static func list(_ names: [String]) -> String {
        switch names.count {
        case 0: return ""
        case 1: return names[0]
        case 2: return "\(names[0]) and \(names[1])"
        case 3: return "\(names[0]), \(names[1]) and \(names[2])"
        default:
            let others = names.count - 3
            return "\(names[0]), \(names[1]), \(names[2]) and \(others) \(others == 1 ? "other" : "others")"
        }
    }

    private static func reacted(emojiName: String?, emoji: String) -> String {
        " reacted with \(emojiLabel(emojiName: emojiName, emoji: emoji))"
    }
}

public struct MessageReactionsEvent: Codable, Equatable, Sendable {
    public let type: String
    public let schemaVersion: Int
    public let channelId: String
    public let seq: String
    public let messageId: String
    public let reactions: [MessageReaction]

    public var isValid: Bool {
        type == "message.reactions" && schemaVersion == 1 && !channelId.isEmpty && !messageId.isEmpty
            && (try? Sequence.compare(seq, "0")) != nil
            && Set(reactions.map(\.emoji)).count == reactions.count
            && reactions.allSatisfy {
                !$0.emoji.isEmpty && !$0.authorIds.isEmpty
                    && Set($0.authorIds).count == $0.authorIds.count
                    && $0.authorIds.allSatisfy { !$0.isEmpty }
            }
    }
}

public struct MessagePinEvent: Codable, Equatable, Sendable {
    public let type: String
    public let schemaVersion: Int
    public let channelId: String
    public let seq: String
    public let message: ChatMessage

    public var isValid: Bool {
        type == "message.pin" && schemaVersion == 1 && !channelId.isEmpty
            && message.channelId == channelId && message.pinSeq == seq
            && (try? Sequence.compare(seq, "0")) != nil
            && (try? Sequence.compare(message.seq, "0")) != nil
    }
}

/// `message.attachments`: the worker added a preview, finished or failed.
/// Sequenced like `message.reactions`; replaces the message's attachments.
public struct MessageAttachmentsEvent: Decodable, Equatable, Sendable {
    public let type: String
    public let schemaVersion: Int
    public let channelId: String
    public let seq: String
    public let messageId: String
    /// Malformed entries are skipped, as in `ChatContent`.
    public let attachments: [ChatAttachment]

    private enum CodingKeys: String, CodingKey { case type, schemaVersion, channelId, seq, messageId, attachments }

    public init(type: String = "message.attachments", schemaVersion: Int = 1, channelId: String, seq: String, messageId: String,
                attachments: [ChatAttachment]) {
        self.type = type; self.schemaVersion = schemaVersion; self.channelId = channelId
        self.seq = seq; self.messageId = messageId; self.attachments = attachments
    }

    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        type = try values.decode(String.self, forKey: .type)
        schemaVersion = try values.decode(Int.self, forKey: .schemaVersion)
        channelId = try values.decode(String.self, forKey: .channelId)
        seq = try values.decode(String.self, forKey: .seq)
        messageId = try values.decode(String.self, forKey: .messageId)
        guard let decoded = values.decodeLossyAttachments(forKey: .attachments) else {
            throw DecodingError.dataCorruptedError(forKey: .attachments, in: values, debugDescription: "attachments must be an array")
        }
        attachments = decoded
    }

    public var isValid: Bool {
        type == "message.attachments" && schemaVersion == 1 && !channelId.isEmpty && !messageId.isEmpty
            && (try? Sequence.compare(seq, "0")) != nil
    }
}

/// `message.call`: a DM call record's call ended. Sequenced like
/// `message.reactions`; replaces only that message's `call`.
public struct MessageCallEvent: Codable, Equatable, Sendable {
    public let type: String
    public let schemaVersion: Int
    public let channelId: String
    public let seq: String
    public let messageId: String
    public let call: MessageCall

    public var isValid: Bool {
        type == "message.call" && schemaVersion == 1 && !channelId.isEmpty && !messageId.isEmpty
            && (try? Sequence.compare(seq, "0")) != nil
    }
}

/// Each loaded call record's `call`, so a refetched or late copy that still
/// shows the call open never replaces an ended one (`endedAt` never clears).
struct CallSnapshots: Sendable {
    private var values: [String: MessageCall] = [:]

    @discardableResult mutating func apply(messageID: String, call: MessageCall) -> Bool {
        if let current = values[messageID], current == call || (current.ended && !call.ended) { return false }
        values[messageID] = call
        return true
    }

    mutating func seed(_ messages: [ChatMessage]) {
        for message in messages { if let call = message.call { apply(messageID: message.id, call: call) } }
    }

    func overlay(_ message: ChatMessage) -> ChatMessage {
        guard message.call != nil, let call = values[message.id], call != message.call else { return message }
        var result = message
        result.call = call
        return result
    }

    mutating func reset() { values.removeAll(keepingCapacity: false) }
}

public struct ChatHistory: Codable, Sendable {
    public let space: HistoryIdentity?
    public let channel: HistoryIdentity?
    public let messages: [ChatMessage]
    public let pinnedMessages: [ChatMessage]
    public let cursor: String
    public let hasMore: Bool
    public let hasNewer: Bool
    /// The viewer is a feedback team member reading a conversation they are
    /// not a member of (`"visitor": true`). Missing means a member.
    public let visitor: Bool

    private enum CodingKeys: String, CodingKey { case space, channel, messages, pinnedMessages, cursor, hasMore, hasNewer, visitor }
    public init(space: HistoryIdentity?, channel: HistoryIdentity?, messages: [ChatMessage], pinnedMessages: [ChatMessage] = [], cursor: String, hasMore: Bool, hasNewer: Bool = false,
                visitor: Bool = false) {
        self.space = space; self.channel = channel; self.messages = messages; self.pinnedMessages = pinnedMessages
        self.cursor = cursor; self.hasMore = hasMore; self.hasNewer = hasNewer; self.visitor = visitor
    }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        space = try values.decodeIfPresent(HistoryIdentity.self, forKey: .space)
        channel = try values.decodeIfPresent(HistoryIdentity.self, forKey: .channel)
        messages = try values.decode([ChatMessage].self, forKey: .messages)
        pinnedMessages = try values.decodeIfPresent([ChatMessage].self, forKey: .pinnedMessages) ?? []
        cursor = try values.decode(String.self, forKey: .cursor)
        hasMore = try values.decode(Bool.self, forKey: .hasMore)
        hasNewer = try values.decodeIfPresent(Bool.self, forKey: .hasNewer) ?? false
        visitor = (try? values.decodeIfPresent(Bool.self, forKey: .visitor)) ?? false
    }
}

public struct HistoryIdentity: Codable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let direct: Bool?

    public init(id: String, name: String, direct: Bool? = nil) {
        self.id = id; self.name = name; self.direct = direct
    }
}

public struct ChatSession: Codable, Sendable {
    public let token: String
    public let author: ChatAuthor
}

public enum Sequence: Error, Equatable {
    case invalid

    public static func compare(_ lhs: String, _ rhs: String) throws -> ComparisonResult {
        guard valid(lhs), valid(rhs) else { throw Sequence.invalid }
        // Validated values are ASCII digits, so UTF-8 bytes compare like characters.
        let a = lhs.utf8.drop(while: { $0 == UInt8(ascii: "0") })
        let b = rhs.utf8.drop(while: { $0 == UInt8(ascii: "0") })
        if a.count != b.count { return a.count < b.count ? .orderedAscending : .orderedDescending }
        if a.elementsEqual(b) { return .orderedSame }
        return a.lexicographicallyPrecedes(b) ? .orderedAscending : .orderedDescending
    }

    public static func isSuccessor(_ value: String, of previous: String) -> Bool {
        guard valid(value), valid(previous), let p = UInt64(previous), p < UInt64.max else { return false }
        return value == String(p + 1)
    }

    private static func valid(_ value: String) -> Bool {
        !value.isEmpty && value.utf8.allSatisfy({ $0 >= 48 && $0 <= 57 }) && (value == "0" || value.first != "0")
    }
}

public enum ProfileValidation {
    public static func normalizeUsername(_ value: String) -> String {
        String(value.lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "_") }.prefix(32))
    }

    /// `saved` is the account's current name: one stored before the
    /// invisible-character rule stays savable while it is unchanged.
    public static func error(username: String, displayName: String, saved: String? = nil) -> String? {
        let username = username.trimmingCharacters(in: .whitespacesAndNewlines)
        if !(3...32).contains(username.utf8.count) || !username.utf8.allSatisfy({
            (65...90).contains($0) || (97...122).contains($0) || (48...57).contains($0) || $0 == 95
        }) { return "Username must be 3–32 letters, numbers, or underscores." }
        let name = displayName.trimmingCharacters(in: .whitespacesAndNewlines)
        if !(1...64).contains(name.unicodeScalars.count)
            || name.unicodeScalars.contains(where: { $0.properties.generalCategory == .control }) {
            return "Display name must be 1–64 characters without control characters."
        }
        return hiddenCharacterError(displayName: name, saved: saved)
    }

    /// Shown under the display name field before saving, as on web and Android.
    public static func hiddenCharacterError(displayName: String, saved: String?) -> String? {
        let name = displayName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard name != saved?.trimmingCharacters(in: .whitespacesAndNewlines), NameCharacters.hasHidden(name) else { return nil }
        return "Display names cannot contain invisible or text-direction characters."
    }
}

public enum MessageValidation {
    /// A GIF, like files, may be sent without text.
    public static func error(for text: String, attachmentCount: Int = 0, hasGif: Bool = false) -> String? {
        if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && attachmentCount == 0 && !hasGif { return "Write a message first." }
        if attachmentCount > AttachmentPolicy.maxAttachments { return "You can attach up to \(AttachmentPolicy.maxAttachments) files." }
        if text.unicodeScalars.count > 4_000 { return "Messages can be at most 4,000 characters." }
        if text.unicodeScalars.contains(where: { $0.properties.generalCategory == .control && $0 != "\n" && $0 != "\t" }) {
            return "Messages cannot contain control characters."
        }
        return nil
    }

    public static func acceptsResponse(_ message: ChatMessage, channelID: String, command: PendingMessage, authorID: String) -> Bool {
        message.channelId == channelID
            && message.clientMessageId == command.id
            && message.author.id == authorID
            && message.content.version == 1
            && message.content.type == "text"
            && message.content.text == command.text
            && message.content.gif?.kind == command.gif?.kind && message.content.gif?.slug == command.gif?.slug
            && message.threadRootId == command.threadRootId
            && message.replyTo?.id == command.replyTo?.id
            && (message.broadcast ?? false) == command.broadcast
            && (try? Sequence.compare(message.seq, "0")) != nil
    }
}

public struct PendingMessage: Equatable, Sendable {
    public let id: String
    public let text: String
    /// Uploaded files sent with this command. Until the server confirms the
    /// message, their `url` points at the local copy for previews.
    public let attachments: [ChatAttachment]
    public let createdAt: String
    public let threadRootId: String?
    public let broadcast: Bool
    public let replyTo: MessageReply?
    /// A KLIPY GIF sent as its own message (never with files). It joins the
    /// server's idempotency hash, so retries resend it unchanged.
    public let gif: ChatGif?
    /// The composer's link preview was removed: retries keep sending `suppressEmbeds`.
    public let suppressEmbeds: Bool
    /// The composer's loaded preview card, shown on the pending row and kept on
    /// the confirmed message until the server's `message.embeds` replaces it.
    /// Local only: never sent. Always empty with `suppressEmbeds`.
    public let embeds: [ChatEmbed]
    /// Ids join the server's idempotency hash, so retries resend the same ids.
    public var attachmentIDs: [String] { attachments.map(\.id) }

    public init(id: String, text: String, attachments: [ChatAttachment] = [], createdAt: String = CaperDates.formatISO8601(Date()),
                threadRootId: String? = nil, broadcast: Bool = false, replyTo: MessageReply? = nil, gif: ChatGif? = nil, suppressEmbeds: Bool = false,
                embeds: [ChatEmbed] = []) {
        self.id = id
        self.gif = gif
        self.text = text
        self.attachments = attachments
        self.createdAt = createdAt
        self.threadRootId = threadRootId
        self.broadcast = broadcast
        self.replyTo = replyTo
        self.suppressEmbeds = suppressEmbeds
        self.embeds = suppressEmbeds ? [] : embeds
    }

    /// The confirmed copy of this command keeps the card the sender already
    /// saw while the server unfurls its own: its `message.embeds` event
    /// replaces it, or removes it when it has none.
    public func carryingEmbeds(_ message: ChatMessage) -> ChatMessage {
        guard message.clientMessageId == id, !embeds.isEmpty, !suppressEmbeds, message.content.embeds == nil,
              message.content.suppressEmbeds != true, !message.isDeleted else { return message }
        var result = message
        result.content.embeds = embeds
        return result
    }
}

/// Owns the send/replay invariants shared by HTTP confirmation and gateway
/// delivery. HTTP can confirm a write but only ordered gateway events advance
/// the durable replay cursor.
/// A failure the network caused (no connection, timeout, a server error),
/// as opposed to the server refusing the request; only these retry by themselves.
enum NetworkFailure {
    static func isTransient(_ error: Error) -> Bool {
        if let error = error as? URLError { return ![.cancelled, .badURL, .unsupportedURL].contains(error.code) }
        if let error = error as? StorageUploadError { return error.status == 0 || error.status == 408 || error.status == 429 || error.status >= 500 }
        if let error = error as? APIError { return error.status == 0 || error.status == 408 || error.status == 429 || error.status >= 500 }
        return false
    }
}

public struct ChatDeliveryState: Sendable {
    public private(set) var cursor: String
    public private(set) var pending: PendingMessage?
    public private(set) var rejected = false

    public init(cursor: String = "0") { self.cursor = cursor }

    public mutating func begin(text: String, attachments: [ChatAttachment] = [], threadRootId: String? = nil, broadcast: Bool = false, replyTo: MessageReply? = nil,
                               gif: ChatGif? = nil, suppressEmbeds: Bool = false, embeds: [ChatEmbed] = [],
                               makeID: () -> String = { UUID().uuidString }) -> PendingMessage {
        if let pending { return pending }
        // Rust's UUID serialization returns lowercase in both HTTP and replay.
        let command = PendingMessage(id: makeID().lowercased(), text: text, attachments: attachments, threadRootId: threadRootId, broadcast: broadcast,
                                     replyTo: replyTo, gif: gif, suppressEmbeds: suppressEmbeds, embeds: embeds)
        pending = command
        return command
    }

    /// Only before HTTP, or after a definitive attachment refusal; never on timeout.
    public mutating func replaceAttachments(id: String, attachments: [ChatAttachment]) -> PendingMessage? {
        guard let old = pending, old.id == id else { return nil }
        let command = PendingMessage(id: UUID().uuidString.lowercased(), text: old.text, attachments: attachments,
                                     createdAt: old.createdAt, threadRootId: old.threadRootId, broadcast: old.broadcast, replyTo: old.replyTo, gif: old.gif,
                                     suppressEmbeds: old.suppressEmbeds, embeds: old.embeds)
        pending = command
        return command
    }

    public mutating func confirmHTTP(id: String) {
        if pending?.id == id { pending = nil; rejected = false }
    }

    public mutating func reject(id: String) {
        if pending?.id == id { rejected = true }
    }

    public mutating func discardRejected() -> String? {
        guard rejected else { return nil }
        let text = pending?.text
        pending = nil; rejected = false
        return text
    }

    @discardableResult
    public mutating func confirmGateway(clientMessageID: String, authorID: String, ownAuthorID: String?) -> Bool {
        guard authorID == ownAuthorID, pending?.id == clientMessageID else { return false }
        pending = nil; rejected = false
        return true
    }

    public mutating func receive(seq: String) -> Bool {
        if (try? Sequence.compare(seq, cursor)) == .orderedSame { return true }
        guard Sequence.isSuccessor(seq, of: cursor) else { return false }
        cursor = seq
        return true
    }

    public mutating func reset(cursor: String = "0", preservingPending: Bool = false) {
        self.cursor = cursor
        if !preservingPending { pending = nil; rejected = false }
    }
}

enum ReactionEvent {
    static func sequence(_ event: [String: Any], channelID: String) -> String? {
        guard event["schemaVersion"] as? Int == 1,
              event["channelId"] as? String == channelID,
              let messageID = event["messageId"] as? String, !messageID.isEmpty,
              let reactions = event["reactions"] as? [[String: Any]],
              reactions.allSatisfy({ reaction in
                  guard let emoji = reaction["emoji"] as? String, !emoji.isEmpty,
                        let authorIDs = reaction["authorIds"] as? [String], !authorIDs.isEmpty else { return false }
                  return Set(authorIDs).count == authorIDs.count && authorIDs.allSatisfy { !$0.isEmpty }
              }), Set(reactions.compactMap { $0["emoji"] as? String }).count == reactions.count,
              let seq = event["seq"] as? String, (try? Sequence.compare(seq, "0")) != nil else { return nil }
        return seq
    }
}

enum EditEvent {
    private static let decoder = JSONDecoder()

    static func message(_ event: [String: Any], channelID: String) -> ChatMessage? {
        guard event["type"] as? String == "message.edited", event["schemaVersion"] as? Int == 1,
              event["channelId"] as? String == channelID,
              let raw = event["message"], let data = try? JSONSerialization.data(withJSONObject: raw),
              let message = try? Self.decoder.decode(ChatMessage.self, from: data),
              message.channelId == channelID, (message.revision ?? 1) > 1,
              message.content.version == 1, message.content.type == "text",
              let editedAt = message.editedAt,
              CaperDates.parseISO8601(editedAt) != nil,
              let seq = event["seq"] as? String, message.editSeq == seq,
              (try? Sequence.compare(seq, message.seq)) == .orderedDescending else { return nil }
        return message
    }
}

/// The newest summary of each thread, by parent. A deleted reply carries its thread's
/// summary without it; the last one carries none, which takes the summary off the parent.
struct ThreadSummaries: Sendable {
    /// Parents whose last reply was deleted, by that deletion's sequence, so an
    /// older copy of a reply cannot bring the summary back.
    private var emptied: [String: String] = [:]

    mutating func reset() { emptied = [:] }

    mutating func newest(among rows: [ChatMessage]) -> [String: ThreadSummary] {
        var summaries: [String: ThreadSummary] = [:]
        for row in rows {
            let root = row.threadRootId ?? row.id
            if let summary = row.thread {
                if Self.newer(summary.seq, than: summaries[root]?.seq) { summaries[root] = summary }
            } else if row.isDeleted, row.threadRootId != nil, let seq = row.editSeq, Self.newer(seq, than: emptied[root]) {
                emptied[root] = seq
            }
        }
        return summaries.filter { Self.newer($0.value.seq, than: emptied[$0.key]) }
    }

    private static func newer(_ seq: String, than other: String?) -> Bool {
        guard let other else { return true }
        return (try? Sequence.compare(seq, other)) == .orderedDescending
    }
}

/// Overlays only content. Never inserts an unloaded message into a timeline.
struct EditSnapshots: Sendable {
    private var values: [String: ChatMessage] = [:]
    private var knownMessageIDs: Set<String> = []
    private(set) var unseenOverflowed = false

    mutating func apply(_ message: ChatMessage) {
        guard (message.revision ?? 1) > 1 else { return }
        if let current = values[message.id], (current.revision ?? 1) >= (message.revision ?? 1) { return }
        guard knownMessageIDs.contains(message.id) || values[message.id] != nil || values.keys.filter({ !knownMessageIDs.contains($0) }).count < 256 else {
            unseenOverflowed = true; return
        }
        values[message.id] = message
    }

    mutating func seed(_ messages: [ChatMessage]) {
        knownMessageIDs.formUnion(messages.map(\.id))
        messages.forEach { apply($0) }
    }

    func overlay(_ message: ChatMessage) -> ChatMessage {
        var message = message
        if let reference = message.replyTo, let source = values[reference.id], source.isDeleted,
           source.channelId == message.channelId {
            message.replyTo = MessageReply(message: source)
        }
        guard let snapshot = values[message.id], snapshot.channelId == message.channelId,
              (snapshot.revision ?? 1) > (message.revision ?? 1) else { return message }
        var result = message
        // Keep existing attachments unless the edit carries a newer `attachmentsSeq` (e.g. removed or added files).
        let attachments = message.content.attachments
        result.content = snapshot.content; result.revision = snapshot.revision
        let snapshotHasNewerAttachments: Bool = {
            guard let snapshotSeq = snapshot.attachmentsSeq else { return false }
            guard let messageSeq = message.attachmentsSeq else { return true }
            return (try? Sequence.compare(snapshotSeq, messageSeq)) == .orderedDescending
        }()
        if snapshotHasNewerAttachments {
            result.attachmentsSeq = snapshot.attachmentsSeq
        } else if attachments != nil {
            result.content.attachments = attachments
        }
        result.editedAt = snapshot.editedAt; result.editSeq = snapshot.editSeq
        if snapshot.deletedAt != nil {
            // A deletion also drops the files, at the tombstone's newer `attachmentsSeq`.
            result.deletedAt = snapshot.deletedAt
            result.forward = snapshot.forward
            result.forwardSeq = snapshot.forwardSeq
            result.content.attachments = nil
            result.attachmentsSeq = snapshot.attachmentsSeq ?? message.attachmentsSeq
        }
        return result
    }

    mutating func reset() { values = [:]; knownMessageIDs = []; unseenOverflowed = false }
}

enum PinEvent {
    private static let decoder = JSONDecoder()

    static func sequence(_ event: [String: Any], channelID: String) -> String? {
        guard event["schemaVersion"] as? Int == 1, event["channelId"] as? String == channelID,
              let raw = event["message"], let data = try? JSONSerialization.data(withJSONObject: raw),
              let message = try? Self.decoder.decode(ChatMessage.self, from: data),
              let seq = event["seq"] as? String,
              MessagePinEvent(type: event["type"] as? String ?? "", schemaVersion: 1,
                              channelId: channelID, seq: seq, message: message).isValid else { return nil }
        return seq
    }
}

/// Keeps each message's reaction snapshot monotonic independently of the
/// channel delivery cursor. This lets delayed HTTP acknowledgements and older
/// history pages fill missing messages without reverting a newer replay.
struct ReactionSnapshots: Sendable {
    private var values: [String: (seq: String?, reactions: [MessageReaction])] = [:]
    private var knownMessageIDs: Set<String> = []
    private(set) var unseenOverflowed = false
    static let maximumUnseen = 256

    mutating func apply(messageID: String, seq: String?, reactions: [MessageReaction]) -> Bool {
        guard let seq, (try? Sequence.compare(seq, "0")) != nil else { return false }
        if let current = values[messageID], let currentSeq = current.seq,
           (try? Sequence.compare(seq, currentSeq)) != .orderedDescending { return false }
        let unseenCount = values.keys.filter { !knownMessageIDs.contains($0) }.count
        guard knownMessageIDs.contains(messageID) || values[messageID] != nil || unseenCount < Self.maximumUnseen else {
            unseenOverflowed = true
            return false
        }
        values[messageID] = (seq, reactions)
        return true
    }

    mutating func seed(_ messages: [ChatMessage]) {
        knownMessageIDs.formUnion(messages.map(\.id))
        for message in messages {
            if message.reactionSeq == nil, values[message.id] == nil {
                values[message.id] = (nil, message.reactions ?? [])
            } else {
                _ = apply(messageID: message.id, seq: message.reactionSeq, reactions: message.reactions ?? [])
            }
        }
    }

    func overlay(_ message: ChatMessage) -> ChatMessage {
        guard let snapshot = values[message.id] else { return message }
        var result = message
        result.reactions = snapshot.reactions
        result.reactionSeq = snapshot.seq
        return result
    }

    mutating func reset() {
        values.removeAll(keepingCapacity: false)
        knownMessageIDs.removeAll(keepingCapacity: false)
        unseenOverflowed = false
    }
}

/// Keeps each message's attachment list monotonic by `attachmentsSeq`, like
/// `ReactionSnapshots`: a replayed older event, a late send response or an
/// older history page never replaces a newer state (such as "ready" with a
/// stale "processing"). Messages without `attachmentsSeq` were never updated
/// by the media worker, so any event is newer.
struct AttachmentSnapshots: Sendable {
    private var values: [String: (seq: String, attachments: [ChatAttachment])] = [:]
    private var knownMessageIDs: Set<String> = []
    private(set) var unseenOverflowed = false
    static let maximumUnseen = 256

    mutating func apply(messageID: String, seq: String?, attachments: [ChatAttachment]) -> Bool {
        guard let seq, (try? Sequence.compare(seq, "0")) != nil else { return false }
        if let current = values[messageID], (try? Sequence.compare(seq, current.seq)) != .orderedDescending { return false }
        let unseenCount = values.keys.filter { !knownMessageIDs.contains($0) }.count
        guard knownMessageIDs.contains(messageID) || values[messageID] != nil || unseenCount < Self.maximumUnseen else {
            unseenOverflowed = true
            return false
        }
        values[messageID] = (seq, attachments)
        return true
    }

    /// Records versioned attachment lists from fetched or replayed messages.
    mutating func seed(_ messages: [ChatMessage]) {
        knownMessageIDs.formUnion(messages.map(\.id))
        for message in messages where message.attachmentsSeq != nil {
            _ = apply(messageID: message.id, seq: message.attachmentsSeq, attachments: message.content.attachments ?? [])
        }
    }

    /// A message keeps its own attachments when they are at least as new as
    /// the snapshot (they may carry fresher signed URLs).
    func overlay(_ message: ChatMessage) -> ChatMessage {
        guard let snapshot = values[message.id] else { return message }
        if let own = message.attachmentsSeq, let order = try? Sequence.compare(own, snapshot.seq), order != .orderedAscending {
            return message
        }
        var result = message
        result.content.attachments = snapshot.attachments
        result.attachmentsSeq = snapshot.seq
        return result
    }

    /// Keeps refreshed signatures in snapshots so a later overlay cannot
    /// restore an expired URL.
    mutating func updateAttachments(_ transform: (ChatAttachment) -> ChatAttachment) {
        values = values.mapValues { (seq: $0.seq, attachments: $0.attachments.map(transform)) }
    }

    mutating func reset() {
        values.removeAll(keepingCapacity: false)
        knownMessageIDs.removeAll(keepingCapacity: false)
        unseenOverflowed = false
    }
}

struct PinSnapshots: Sendable {
    private var values: [String: (seq: String, pin: MessagePin?)] = [:]
    private var snapshotCursor: String?

    mutating func apply(_ message: ChatMessage) -> Bool {
        guard let seq = message.pinSeq, (try? Sequence.compare(seq, "0")) != nil else { return false }
        if let snapshotCursor, (try? Sequence.compare(seq, snapshotCursor)) != .orderedDescending { return false }
        if let current = values[message.id], (try? Sequence.compare(seq, current.seq)) != .orderedDescending { return false }
        values[message.id] = (seq, message.pin)
        return true
    }

    mutating func replace(_ messages: [ChatMessage], cursor: String) {
        let newer = values.filter { (try? Sequence.compare($0.value.seq, cursor)) == .orderedDescending }
        values.removeAll(keepingCapacity: true)
        snapshotCursor = nil
        seed(messages)
        values.merge(newer) { _, next in next }
        snapshotCursor = cursor
    }

    mutating func seed(_ messages: [ChatMessage]) { messages.forEach { _ = apply($0) } }
    func overlay(_ message: ChatMessage) -> ChatMessage {
        var result = message
        if let value = values[message.id] {
            result.pin = value.pin; result.pinSeq = value.seq
        } else if let snapshotCursor, (try? Sequence.compare(message.pinSeq ?? "0", snapshotCursor)) != .orderedDescending {
            result.pin = nil; result.pinSeq = snapshotCursor
        }
        return result
    }
    mutating func reset() { values.removeAll(keepingCapacity: false); snapshotCursor = nil }
}

/// Accepts only snapshots that cannot move an already-versioned view
/// backwards. Unversioned snapshots remain usable until a revision is seen.
struct MonotonicRevision: Sendable {
    private(set) var latest: Int?

    mutating func accept(_ revision: Int?) -> Bool {
        if let latest {
            guard let revision, revision > latest else { return false }
            self.latest = revision
        } else if let revision {
            latest = revision
        }
        return true
    }
}
