import Foundation

// Space roles and permissions (docs/media.md, "Space permissions"). The bits,
// labels, descriptions, templates, @everyone default and channel mask mirror
// shared/permissions/permissions.json; SpacePermissionsTests checks them
// against the file. Clients never resolve permissions themselves: they show
// controls from the bits the API sends, as decimal strings.

/// One permission bit, as `Int64` (every bit stays below 2^53).
public enum Permission {
    public static let viewChannel: Int64 = 1 << 0
    public static let sendMessages: Int64 = 1 << 1
    public static let attachFiles: Int64 = 1 << 2
    public static let addReactions: Int64 = 1 << 3
    public static let mentionEveryone: Int64 = 1 << 4
    public static let pinMessages: Int64 = 1 << 5
    public static let manageMessages: Int64 = 1 << 6
    public static let connect: Int64 = 1 << 7
    public static let speak: Int64 = 1 << 8
    public static let stream: Int64 = 1 << 9
    public static let administrator: Int64 = 1 << 16
    public static let manageSpace: Int64 = 1 << 17
    public static let manageRoles: Int64 = 1 << 18
    public static let manageChannels: Int64 = 1 << 19
    public static let viewSettings: Int64 = 1 << 20
    public static let viewAuditLog: Int64 = 1 << 21
    public static let createInvites: Int64 = 1 << 22
    public static let manageInvites: Int64 = 1 << 23
    public static let removeMembers: Int64 = 1 << 24
    public static let createExpressions: Int64 = 1 << 25
    public static let manageExpressions: Int64 = 1 << 26
}

/// A permission's label and description, as every client shows it.
public struct PermissionInfo: Equatable, Sendable, Identifiable {
    public enum Scope: String, Sendable { case channel, space }
    public let key: String
    public let bit: Int
    public let scope: Scope
    public let label: String
    public let description: String
    public var id: String { key }
    public var value: Int64 { Int64(1) << Int64(bit) }
}

/// A role template the API fills a new role from (`template` on create).
public struct RoleTemplate: Equatable, Sendable, Identifiable {
    public let key: String
    public let name: String
    public let description: String
    public let permissions: Int64
    public var id: String { key }
}

public enum SpacePermissions {
    /// What the owner holds: every bit below 2^53.
    public static let all: Int64 = (1 << 53) - 1
    /// The `@everyone` role's bits in a new space.
    public static let everyoneDefault: Int64 = 33555391
    /// Bits a channel overwrite may carry.
    public static let channelMask: Int64 = 1023

    public static let permissions: [PermissionInfo] = [
        PermissionInfo(key: "VIEW_CHANNEL", bit: 0, scope: .channel, label: "View channels", description: "See the channel, read its history and join it."),
        PermissionInfo(key: "SEND_MESSAGES", bit: 1, scope: .channel, label: "Send messages", description: "Post messages and thread replies."),
        PermissionInfo(key: "ATTACH_FILES", bit: 2, scope: .channel, label: "Attach files", description: "Upload photos, videos and files."),
        PermissionInfo(key: "ADD_REACTIONS", bit: 3, scope: .channel, label: "Add reactions", description: "React to messages with emoji."),
        PermissionInfo(key: "MENTION_EVERYONE", bit: 4, scope: .channel, label: "Mention @everyone", description: "Notify everyone with @everyone and @here."),
        PermissionInfo(key: "PIN_MESSAGES", bit: 5, scope: .channel, label: "Pin messages", description: "Pin and unpin messages."),
        PermissionInfo(key: "MANAGE_MESSAGES", bit: 6, scope: .channel, label: "Manage messages", description: "Delete other people's messages."),
        PermissionInfo(key: "CONNECT", bit: 7, scope: .channel, label: "Connect", description: "Join voice in the channel."),
        PermissionInfo(key: "SPEAK", bit: 8, scope: .channel, label: "Speak", description: "Talk in voice. Without it, people join muted."),
        PermissionInfo(key: "STREAM", bit: 9, scope: .channel, label: "Share screen", description: "Share a screen in a voice call."),
        PermissionInfo(key: "ADMINISTRATOR", bit: 16, scope: .space, label: "Administrator", description: "Every permission, and every private channel. Grant with care."),
        PermissionInfo(key: "MANAGE_SPACE", bit: 17, scope: .space, label: "Manage space", description: "Change the space's name, icon and join-message channel."),
        PermissionInfo(key: "MANAGE_ROLES", bit: 18, scope: .space, label: "Manage roles", description: "Create, edit and assign roles below their own, and edit channel permissions."),
        PermissionInfo(key: "MANAGE_CHANNELS", bit: 19, scope: .space, label: "Manage channels", description: "Create, edit, order and delete channels and categories."),
        PermissionInfo(key: "VIEW_SETTINGS", bit: 20, scope: .space, label: "View settings", description: "See invite links, invitations and channel permissions without changing them."),
        PermissionInfo(key: "VIEW_AUDIT_LOG", bit: 21, scope: .space, label: "View audit log", description: "See who changed roles, permissions and members."),
        PermissionInfo(key: "CREATE_INVITES", bit: 22, scope: .space, label: "Create invites", description: "Create invite links and invite people by username."),
        PermissionInfo(key: "MANAGE_INVITES", bit: 23, scope: .space, label: "Manage invites", description: "Revoke invite links and invitations, and set the vanity link."),
        PermissionInfo(key: "REMOVE_MEMBERS", bit: 24, scope: .space, label: "Remove members", description: "Remove members whose highest role is below their own."),
        PermissionInfo(key: "CREATE_EXPRESSIONS", bit: 25, scope: .space, label: "Add emoji", description: "Add custom emoji, and rename or remove their own."),
        PermissionInfo(key: "MANAGE_EXPRESSIONS", bit: 26, scope: .space, label: "Manage emoji", description: "Rename or remove anyone's custom emoji, and change emoji sharing."),
    ]

    public static let templates: [RoleTemplate] = [
        RoleTemplate(key: "admin", name: "Admin", description: "Runs the space: every permission except Administrator.", permissions: 134087679),
        RoleTemplate(key: "moderator", name: "Moderator", description: "Keeps conversations healthy: deletes and pins messages, removes members, reads the audit log.", permissions: 23068768),
        RoleTemplate(key: "readOnlyAdmin", name: "Read-only admin", description: "Sees settings and the audit log, and can't change anything.", permissions: 3145728),
    ]

    /// Role settings group toggles under these headings, space bits first.
    public static let groups: [(title: String, permissions: [PermissionInfo])] = [
        ("Space", permissions.filter { $0.scope == .space }),
        ("Channels", permissions.filter { $0.scope == .channel }),
    ]
    /// The bits a channel overwrite shows, in order.
    public static var channelPermissions: [PermissionInfo] { permissions.filter { $0.scope == .channel } }

    /// The composer's replacement without Send messages. The app-review
    /// account, which only reads spaces it doesn't own, is told why.
    public static func cannotSend(_ account: Account?) -> String {
        account?.isReviewAccount == true
            ? "We got complaints from a few people, so this review account can only read spaces it doesn't own. Create your own space to test sending messages."
            : "You don't have permission to send messages in this channel."
    }

    /// A decimal string of bits; nil when absent or unreadable (keep what you had).
    public static func parse(_ value: String?) -> Int64? {
        guard let value, !value.isEmpty, value.utf8.allSatisfy({ (48...57).contains($0) }), let bits = Int64(value) else { return nil }
        return bits & all
    }

    public static func string(_ bits: Int64) -> String { String(bits & all) }

    /// Whether `bits` hold every bit of `permission`.
    public static func has(_ bits: Int64, _ permission: Int64) -> Bool { bits & permission == permission }

    /// The bits to use before the server sends any: the owner holds all,
    /// anyone else the `@everyone` default, so nothing regresses on an older server.
    public static func fallback(owner: Bool) -> Int64 { owner ? all : everyoneDefault }

    /// "#RRGGBB" for a role's RGB color.
    public static func hex(_ color: Int) -> String { String(format: "#%06lX", color & 0xFFFFFF) }

    /// Colors offered for a role; nil is no color.
    public static let roleColors: [Int?] = [nil, 0x638E46, 0x4CC970, 0x3AA8C1, 0x4F7BE8, 0x8E63D9, 0xD15FAE, 0xE5534B, 0xE8833A, 0xD8B23A, 0x9AA0A6]
}

/// A space role (`GET /api/spaces/{space}` `roles`, highest first, `@everyone` last).
public struct SpaceRole: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public var name: String
    /// An RGB integer, or nil for no color.
    public var color: Int?
    public var position: Int
    public var permissions: String
    public var everyone: Bool

    public init(id: String, name: String, color: Int? = nil, position: Int, permissions: String, everyone: Bool = false) {
        self.id = id; self.name = name; self.color = color; self.position = position; self.permissions = permissions; self.everyone = everyone
    }

    private enum CodingKeys: String, CodingKey { case id, name, color, position, permissions, everyone }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decode(String.self, forKey: .id)
        name = try values.decode(String.self, forKey: .name)
        color = try values.decodeIfPresent(Int.self, forKey: .color)
        position = try values.decodeIfPresent(Int.self, forKey: .position) ?? 0
        permissions = try values.decodeIfPresent(String.self, forKey: .permissions) ?? "0"
        everyone = try values.decodeIfPresent(Bool.self, forKey: .everyone) ?? false
    }

    public var bits: Int64 { SpacePermissions.parse(permissions) ?? 0 }
    /// "@everyone" for the everyone role, otherwise the name.
    public var title: String { everyone ? "@everyone" : name }
}

/// One channel overwrite (`GET …/channels/{channel}/overwrites`).
public struct ChannelOverwrite: Codable, Equatable, Identifiable, Sendable {
    public enum Kind: String, Codable, Sendable { case role, member }
    public let type: Kind
    public let targetId: String
    public var allow: String
    public var deny: String
    public var name: String?

    public var id: String { "\(type.rawValue):\(targetId)" }
    public var allowBits: Int64 { SpacePermissions.parse(allow) ?? 0 }
    public var denyBits: Int64 { SpacePermissions.parse(deny) ?? 0 }

    public init(type: Kind, id: String, allow: Int64 = 0, deny: Int64 = 0, name: String? = nil) {
        self.type = type; targetId = id; self.allow = SpacePermissions.string(allow); self.deny = SpacePermissions.string(deny); self.name = name
    }

    private enum CodingKeys: String, CodingKey { case type, id, allow, deny, name }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        type = try values.decode(Kind.self, forKey: .type)
        targetId = try values.decode(String.self, forKey: .id)
        allow = try values.decodeIfPresent(String.self, forKey: .allow) ?? "0"
        deny = try values.decodeIfPresent(String.self, forKey: .deny) ?? "0"
        name = try values.decodeIfPresent(String.self, forKey: .name)
    }
    public func encode(to encoder: Encoder) throws {
        var values = encoder.container(keyedBy: CodingKeys.self)
        try values.encode(type, forKey: .type); try values.encode(targetId, forKey: .id)
        try values.encode(allow, forKey: .allow); try values.encode(deny, forKey: .deny)
        try values.encodeIfPresent(name, forKey: .name)
    }

    /// One bit's three-state setting.
    public func state(_ permission: Int64) -> OverwriteState {
        if denyBits & permission != 0 { return .deny }
        if allowBits & permission != 0 { return .allow }
        return .inherit
    }

    /// The overwrite with `permission` set to `state` (never in both lists).
    public func setting(_ permission: Int64, to state: OverwriteState) -> ChannelOverwrite {
        var allow = allowBits & ~permission, deny = denyBits & ~permission
        switch state {
        case .allow: allow |= permission
        case .deny: deny |= permission
        case .inherit: break
        }
        var next = self
        next.allow = SpacePermissions.string(allow & SpacePermissions.channelMask)
        next.deny = SpacePermissions.string(deny & SpacePermissions.channelMask)
        return next
    }
}

/// A channel overwrite bit: deny, inherit (unset) or allow.
public enum OverwriteState: Int, CaseIterable, Sendable {
    case deny, inherit, allow
    public var label: String {
        switch self { case .deny: "Deny"; case .inherit: "Inherit"; case .allow: "Allow" }
    }
}

/// A space audit log entry (`GET /api/spaces/{space}/audit-log`).
public struct AuditEntry: Decodable, Equatable, Identifiable, Sendable {
    public struct ActorInfo: Decodable, Equatable, Sendable {
        public let id: String
        public let username: String
        public let displayName: String
    }
    public struct Change: Decodable, Equatable, Sendable {
        public let key: String
        public let old: String?
        public let new: String?
        private enum CodingKeys: String, CodingKey { case key, old, new }
        public init(key: String, old: String?, new: String?) { self.key = key; self.old = old; self.new = new }
        public init(from decoder: Decoder) throws {
            let values = try decoder.container(keyedBy: CodingKeys.self)
            key = try values.decode(String.self, forKey: .key)
            old = try values.decodeIfPresent(AuditValue.self, forKey: .old)?.text
            new = try values.decodeIfPresent(AuditValue.self, forKey: .new)?.text
        }
    }
    public let id: String
    public let action: String
    public let actor: ActorInfo?
    public let targetId: String?
    public let targetName: String?
    public let channelId: String?
    public let channelName: String?
    public let changes: [Change]
    public let createdAt: String

    public static let categories: [(key: String, label: String)] = [
        ("", "All events"),
        ("members", "Members"),
        ("channels", "Channels"),
        ("roles", "Roles"),
        ("invites", "Invites"),
        ("emoji", "Emoji"),
        ("messages", "Messages"),
        ("space", "Space"),
    ]

    public init(id: String, action: String, actor: ActorInfo?, targetId: String? = nil, targetName: String? = nil,
                channelId: String? = nil, channelName: String? = nil, changes: [Change] = [], createdAt: String) {
        self.id = id; self.action = action; self.actor = actor; self.targetId = targetId; self.targetName = targetName
        self.channelId = channelId; self.channelName = channelName; self.changes = changes; self.createdAt = createdAt
    }

    private enum CodingKeys: String, CodingKey { case id, action, actor, targetId, targetName, channelId, channelName, changes, createdAt }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decodeIfPresent(AuditValue.self, forKey: .id)?.text ?? ""
        action = try values.decode(String.self, forKey: .action)
        actor = try values.decodeIfPresent(ActorInfo.self, forKey: .actor)
        targetId = try values.decodeIfPresent(AuditValue.self, forKey: .targetId)?.text
        targetName = try values.decodeIfPresent(String.self, forKey: .targetName)
        channelId = try values.decodeIfPresent(AuditValue.self, forKey: .channelId)?.text
        channelName = try values.decodeIfPresent(String.self, forKey: .channelName)
        changes = (try? values.decodeIfPresent([Change].self, forKey: .changes)) ?? []
        createdAt = try values.decodeIfPresent(String.self, forKey: .createdAt) ?? ""
    }

    private static func hashName(_ target: String) -> String {
        target.hasPrefix("#") ? target : "#\(target)"
    }

    private static func onOff(_ raw: String?) -> String {
        raw == "on" || raw == "true" ? "On" : "Off"
    }

    /// "Alice updated role Moderator".
    public var summary: String {
        let who: String = {
            if let name = actor?.displayName, !name.isEmpty { return name }
            if let user = actor?.username, !user.isEmpty { return user }
            return "Someone"
        }()
        let target = targetName ?? ""
        let phrase: String
        switch action {
        case "role.create": phrase = "created role \(target)"
        case "role.update": phrase = "updated role \(target)"
        case "role.delete": phrase = "deleted role \(target)"
        case "role.order": phrase = "reordered roles"
        case "member.join":
            switch changes.first(where: { $0.key == "via" })?.new {
            case "vanity": phrase = "joined the space via vanity link"
            case "invite": phrase = "joined the space via invite link"
            default: phrase = "joined the space"
            }
        case "member.leave": phrase = "left the space"
        case "member.invite": phrase = "invited \(target)"
        case "member.invite.cancel": phrase = "cancelled invitation for \(target)"
        case "member.roles": phrase = "changed roles for \(target)"
        case "member.remove": phrase = "removed \(target)"
        case "channel.overwrite": phrase = "changed permissions in \(Self.hashName(target))"
        case "channel.create": phrase = "created channel \(Self.hashName(target))"
        case "channel.update": phrase = "updated channel \(Self.hashName(target))"
        case "channel.delete": phrase = "deleted channel \(Self.hashName(target))"
        case "channel.category": phrase = "moved channel \(Self.hashName(target))"
        case "channel.member.invite": phrase = "invited to \(Self.hashName(target))"
        case "channel.member.remove": phrase = "removed from \(Self.hashName(target))"
        case "channel.message.delete":
            if let ch = channelName, !ch.isEmpty {
                phrase = "deleted a message by \(target) in \(Self.hashName(ch))"
            } else {
                phrase = "deleted a message by \(target)"
            }
        case "channel.message.pin": phrase = "pinned a message in \(Self.hashName(target))"
        case "channel.message.unpin": phrase = "unpinned a message in \(Self.hashName(target))"
        case "category.create": phrase = "created category \(target)"
        case "category.update": phrase = "updated category \(target)"
        case "category.delete": phrase = "deleted category \(target)"
        case "invite.create": phrase = "created invite link \(target)"
        case "invite.revoke": phrase = "revoked invite link \(target)"
        case "invite.regenerate": phrase = "regenerated invite link \(target)"
        case "vanity.set": phrase = "set vanity link to /invite/\(target)"
        case "vanity.remove": phrase = "removed vanity link /invite/\(target)"
        case "emoji.create": phrase = "added emoji :\(target):"
        case "emoji.rename": phrase = "renamed emoji to :\(target):"
        case "emoji.delete": phrase = "removed emoji :\(target):"
        case "space.join_channel":
            phrase = target.isEmpty || target == "None" ? "turned off join messages" : "set join messages to \(Self.hashName(target))"
        case "space.icon.update": phrase = "updated the space icon"
        case "space.icon.remove": phrase = "removed the space icon"
        case "space.update":
            if changes.count == 1, changes[0].key == "emojiSharing" {
                phrase = "changed Emoji sharing from \(Self.onOff(changes[0].old)) to \(Self.onOff(changes[0].new))"
            } else {
                phrase = "updated the space"
            }
        default: phrase = target.isEmpty ? action : "\(action) \(target)"
        }
        return "\(who) \(phrase)".trimmingCharacters(in: .whitespaces)
    }

    private static let changeLabels: [String: String] = [
        "permissions": "Permissions",
        "allow": "Allowed",
        "deny": "Denied",
        "name": "Name",
        "color": "Color",
        "position": "Position",
        "roleIds": "Roles",
        "roles": "Roles",
        "emojiSharing": "Emoji sharing",
        "private": "Private",
        "channelId": "Channel",
        "category": "Category",
        "via": "Joined via",
        "code": "Invite code",
        "vanity": "Vanity link",
        "maxUses": "Max uses",
        "expiresAt": "Expires",
        "messageId": "Message",
        "member": "Member",
        "icon": "Icon",
        "emoji": "Emoji",
    ]

    /// "Name: Mods → Moderator", with permission bitmasks decoded to labels and colors as #RRGGBB.
    public var changeLines: [String] {
        changes.map { change in
            let label = Self.changeLabels[change.key]
                ?? SpacePermissions.permissions.first { $0.key == change.key }?.label
                ?? change.key
            if change.key == "permissions" || change.key == "allow" || change.key == "deny" {
                let before = change.old.flatMap { SpacePermissions.parse($0) } ?? (change.old == nil ? 0 : nil)
                let after = change.new.flatMap { SpacePermissions.parse($0) } ?? (change.new == nil ? 0 : nil)
                if let before, let after {
                    let named: (Int64) -> [String] = { bits in
                        SpacePermissions.permissions.filter { bits & $0.value != 0 }.map(\.label)
                    }
                    let added = named(after & ~before)
                    let removed = named(before & ~after)
                    var parts: [String] = []
                    if !added.isEmpty { parts.append("added \(added.joined(separator: ", "))") }
                    if !removed.isEmpty { parts.append("removed \(removed.joined(separator: ", "))") }
                    return "\(label): \(parts.isEmpty ? "no change" : parts.joined(separator: "; "))"
                }
            }
            if change.key == "emojiSharing" {
                return "\(label): \(Self.onOff(change.old)) → \(Self.onOff(change.new))"
            }
            if change.key == "private" {
                let yn: (String?) -> String = { v in
                    if v == "on" || v == "true" { return "Yes" }
                    if v == "off" || v == "false" { return "No" }
                    return v?.isEmpty == false ? v! : "none"
                }
                return "\(label): \(yn(change.old)) → \(yn(change.new))"
            }
            if change.key == "color" {
                let fmt: (String?) -> String = { v in
                    guard let v, !v.isEmpty else { return "none" }
                    if let rgb = Int(v) { return String(format: "#%06X", rgb & 0xFFFFFF) }
                    return v
                }
                return "\(label): \(fmt(change.old)) → \(fmt(change.new))"
            }
            let oldText = change.old.flatMap { $0.isEmpty ? nil : $0 } ?? "none"
            let newText = change.new.flatMap { $0.isEmpty ? nil : $0 } ?? "none"
            return "\(label): \(oldText) → \(newText)"
        }
    }

    /// The entry's time, shown in the reader's locale; the raw value when unreadable.
    public var time: String {
        guard let date = CaperDates.parseISO8601(createdAt) else { return createdAt }
        return date.formatted(date: .abbreviated, time: .shortened)
    }
}

/// Any JSON value in an audit change, as text.
private struct AuditValue: Decodable {
    let text: String?
    init(from decoder: Decoder) throws {
        let value = try decoder.singleValueContainer()
        if value.decodeNil() { text = nil }
        else if let string = try? value.decode(String.self) { text = string }
        else if let bool = try? value.decode(Bool.self) { text = bool ? "on" : "off" }
        else if let number = try? value.decode(Int64.self) { text = String(number) }
        else if let number = try? value.decode(Double.self) { text = String(number) }
        else if let list = try? value.decode([AuditValue].self) { text = list.compactMap(\.text).joined(separator: ", ") }
        else { text = "…" }
    }
}

public struct AuditLogPage: Decodable, Sendable {
    public let entries: [AuditEntry]
    public let next: String?
    private enum CodingKeys: String, CodingKey { case entries, next }
    public init(entries: [AuditEntry], next: String? = nil) { self.entries = entries; self.next = next }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        entries = try values.decodeIfPresent([AuditEntry].self, forKey: .entries) ?? []
        // The cursor may be a string or a number; either way it goes back as text.
        next = try values.decodeIfPresent(AuditValue.self, forKey: .next)?.text
    }
}

public struct ChannelOverwritesResponse: Decodable, Sendable {
    public let overwrites: [ChannelOverwrite]
}

public struct MemberRolesResponse: Decodable, Sendable {
    public let roleIds: [String]
}

extension SpaceDetail {
    /// The `@everyone` role, when the server sent roles.
    public var everyoneRole: SpaceRole? { roles.first(where: \.everyone) }

    /// Roles highest first, `@everyone` last, whatever order they arrived in.
    public var orderedRoles: [SpaceRole] {
        roles.sorted { $0.everyone != $1.everyone ? !$0.everyone : $0.position > $1.position }
    }

    /// Pre-indexed map of colored non-`@everyone` role IDs to `(position, color)`
    /// so member lists resolve each member's color in O(member_roles) without
    /// scanning all roles on every row.
    public func roleColorMap() -> [String: (position: Int, color: Int)] {
        var map: [String: (position: Int, color: Int)] = [:]
        map.reserveCapacity(roles.count)
        for role in roles where !role.everyone {
            if let color = role.color {
                map[role.id] = (role.position, color)
            }
        }
        return map
    }

    /// Resolves `member`'s highest colored role using a map from `roleColorMap()`.
    public static func roleColor(of member: Member, using map: [String: (position: Int, color: Int)]) -> Int? {
        guard !map.isEmpty, let ids = member.roleIds, !ids.isEmpty else { return nil }
        var bestPosition = Int.min
        var bestColor: Int?
        for id in ids {
            if let entry = map[id], bestColor == nil || entry.position > bestPosition {
                bestPosition = entry.position
                bestColor = entry.color
            }
        }
        return bestColor
    }

    /// The color of `member`'s highest colored role, if any.
    public func roleColor(of member: Member) -> Int? {
        guard let ids = member.roleIds, !ids.isEmpty else { return nil }
        let held = ids.count > 4 ? Set(ids) : nil
        var bestPosition = Int.min
        var bestColor: Int?
        for role in roles where !role.everyone {
            guard let color = role.color else { continue }
            let matches = held?.contains(role.id) ?? ids.contains(role.id)
            if matches, bestColor == nil || role.position > bestPosition {
                bestPosition = role.position
                bestColor = color
            }
        }
        return bestColor
    }

    /// The highest position among `roleIds` (0, `@everyone`'s, without any).
    public func rank(roleIds: [String]?) -> Int {
        let held = Set(roleIds ?? [])
        return roles.filter { held.contains($0.id) }.map(\.position).max() ?? 0
    }

    /// Members who hold `role`, among those loaded; nil when the roster is paged.
    public func memberCount(of role: SpaceRole) -> Int? {
        guard !membersPaged else { return nil }
        return role.everyone ? members.count : members.filter { $0.roleIds?.contains(role.id) == true }.count
    }
}
