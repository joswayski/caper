import Foundation

public enum SearchScope: String, Sendable, CaseIterable {
    case space
    case direct
    case all
}

public enum SearchSort: String, Sendable, CaseIterable {
    case relevant
    case newest
    case oldest
}

public struct SearchQuery: Sendable, Equatable {
    public var q: String
    public var scope: SearchScope
    public var spaceId: String?
    public var preferSpaceId: String?
    public var preferChannelId: String?
    public var from: [String]
    public var inChannels: [String]
    public var mentions: [String]
    public var has: [String]
    public var authorType: String?
    public var pinned: Bool?
    public var after: String?
    public var before: String?
    public var sort: SearchSort?
    public var limit: Int
    public var offset: Int

    public init(
        q: String = "",
        scope: SearchScope = .all,
        spaceId: String? = nil,
        preferSpaceId: String? = nil,
        preferChannelId: String? = nil,
        from: [String] = [],
        inChannels: [String] = [],
        mentions: [String] = [],
        has: [String] = [],
        authorType: String? = nil,
        pinned: Bool? = nil,
        after: String? = nil,
        before: String? = nil,
        sort: SearchSort? = nil,
        limit: Int = 25,
        offset: Int = 0
    ) {
        self.q = q
        self.scope = scope
        self.spaceId = spaceId
        self.preferSpaceId = preferSpaceId
        self.preferChannelId = preferChannelId
        self.from = from
        self.inChannels = inChannels
        self.mentions = mentions
        self.has = has
        self.authorType = authorType
        self.pinned = pinned
        self.after = after
        self.before = before
        self.sort = sort
        self.limit = limit
        self.offset = offset
    }

    public var requestPath: String {
        var items: [URLQueryItem] = []
        let trimmed = q.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty {
            items.append(URLQueryItem(name: "q", value: trimmed))
        }
        items.append(URLQueryItem(name: "scope", value: scope.rawValue))
        if scope == .space, let spaceId, !spaceId.isEmpty {
            items.append(URLQueryItem(name: "spaceId", value: spaceId))
        }
        if let preferSpaceId, !preferSpaceId.isEmpty {
            items.append(URLQueryItem(name: "preferSpaceId", value: preferSpaceId))
        }
        if let preferChannelId, !preferChannelId.isEmpty {
            items.append(URLQueryItem(name: "preferChannelId", value: preferChannelId))
        }
        if !from.isEmpty { items.append(URLQueryItem(name: "from", value: from.joined(separator: ","))) }
        if !inChannels.isEmpty { items.append(URLQueryItem(name: "in", value: inChannels.joined(separator: ","))) }
        if !mentions.isEmpty { items.append(URLQueryItem(name: "mentions", value: mentions.joined(separator: ","))) }
        if !has.isEmpty { items.append(URLQueryItem(name: "has", value: has.joined(separator: ","))) }
        if let authorType, !authorType.isEmpty {
            items.append(URLQueryItem(name: "authorType", value: authorType))
        }
        if let pinned {
            items.append(URLQueryItem(name: "pinned", value: pinned ? "true" : "false"))
        }
        if let after, !after.isEmpty { items.append(URLQueryItem(name: "after", value: after)) }
        if let before, !before.isEmpty { items.append(URLQueryItem(name: "before", value: before)) }
        if let sort { items.append(URLQueryItem(name: "sort", value: sort.rawValue)) }
        items.append(URLQueryItem(name: "limit", value: String(limit)))
        if offset > 0 { items.append(URLQueryItem(name: "offset", value: String(offset))) }

        var components = URLComponents()
        components.path = "api/search"
        components.queryItems = items
        return components.string ?? "api/search"
    }
}

public struct SearchHit: Codable, Equatable, Identifiable, Sendable {
    public let message: ChatMessage
    public let spaceId: String?
    public let spaceName: String?
    public let channelId: String
    public let channelName: String
    public let channelKind: String
    public let matchKind: String
    public let matchSource: String
    public let matchedAssetId: String?
    public let matchedAssetUrl: String?
    public let matchedTimestampSeconds: Int?
    public let snippet: String?
    public let score: Double

    public var id: String { "\(channelId)-\(message.id)" }

    public var locationLabel: String {
        locationLabel(inSpace: nil)
    }

    public func locationLabel(inSpace currentSpaceId: String?) -> String {
        if let spaceName, !spaceName.isEmpty {
            if let currentSpaceId, spaceId == currentSpaceId {
                return "#\(channelName)"
            }
            return "\(spaceName) / #\(channelName)"
        }
        return channelName
    }

    public var matchBadge: String? {
        switch matchKind {
        case "image":
            return "Photo match"
        case "video":
            if let secs = matchedTimestampSeconds, secs >= 0 {
                let hours = secs / 3600
                let mins = (secs % 3600) / 60
                let rem = secs % 60
                let stamp = hours > 0
                    ? String(format: "%d:%02d:%02d", hours, mins, rem)
                    : String(format: "%d:%02d", mins, rem)
                return "Video match · \(stamp)"
            }
            return "Video match"
        case "transcript":
            return "Transcript"
        case "document":
            return "Document match"
        case "embed_image":
            return "Link image"
        case "emoji":
            return "Emoji match"
        default:
            return nil
        }
    }
}

public struct SearchPage: Codable, Equatable, Sendable {
    public let results: [SearchHit]
    public let hasMore: Bool
    public let nextOffset: Int?
    public let engine: String
    public let sort: String
}

public struct SearchHistoryItem: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let scope: String
    public let spaceId: String?
    public let query: String
    public let sort: String
    public let lastUsedAt: String
}

public struct SearchHistoryPage: Codable, Equatable, Sendable {
    public let items: [SearchHistoryItem]
}
