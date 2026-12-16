import CoreGraphics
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
        return "DM · \(channelName)"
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

    public struct Thumbnail: Equatable, Sendable {
        public let key: String
        public let url: String
        public let isEmoji: Bool
        public let isMatched: Bool
    }

    /// Primary visual preview thumbnail for this hit, matching web's `SearchDialog`.
    public var thumbnail: Thumbnail? {
        if matchKind == "emoji", let url = matchedAssetUrl, !url.isEmpty {
            let key = matchedAssetId.map { "search-emoji:\($0)" } ?? "search-emoji:\(message.id)"
            return Thumbnail(key: key, url: url, isEmoji: true, isMatched: true)
        }
        let visuals: [(ChatAttachment, String)] = (message.content.attachments ?? []).compactMap { att in
            guard att.kind == .image || att.kind == .video else { return nil }
            guard let url = att.previewUrl ?? att.url, !url.isEmpty else { return nil }
            return (att, url)
        }
        if let matchedAssetId, let found = visuals.first(where: { $0.0.id == matchedAssetId }) {
            return Thumbnail(key: "search-att:\(found.0.id)", url: found.1, isEmoji: false, isMatched: true)
        }
        if let first = visuals.first {
            let matched = matchKind == "image" || matchKind == "video" || matchedAssetId == first.0.id
            return Thumbnail(key: "search-att:\(first.0.id)", url: first.1, isEmoji: false, isMatched: matched)
        }
        if let gif = message.content.gif, let url = gif.still ?? gif.webp ?? gif.gif, !url.isEmpty {
            return Thumbnail(
                key: "search-gif:\(gif.slug)",
                url: url,
                isEmoji: false,
                isMatched: matchKind == "image" || matchKind == "video" || matchKind == "embed_image"
            )
        }
        for embed in message.content.embeds ?? [] {
            var firstImage: String?
            var poster: String?
            for block in embed.blocks {
                switch block {
                case .images(let images):
                    if let first = images.items.first, !first.url.isEmpty {
                        if images.thumbnail {
                            return Thumbnail(key: "search-embed:\(message.id)", url: first.url, isEmoji: false, isMatched: matchKind == "embed_image")
                        }
                        if firstImage == nil { firstImage = first.url }
                    }
                case .player(let player):
                    if poster == nil, let p = player.poster, !p.isEmpty { poster = p }
                case .video(let video):
                    if poster == nil, let p = video.poster, !p.isEmpty { poster = p }
                default:
                    break
                }
            }
            if let url = firstImage ?? poster {
                return Thumbnail(key: "search-embed:\(message.id)", url: url, isEmoji: false, isMatched: matchKind == "embed_image")
            }
        }
        if let url = matchedAssetUrl, !url.isEmpty {
            let key = matchedAssetId.map { "search-asset:\($0)" } ?? "search-asset:\(message.id)"
            return Thumbnail(key: key, url: url, isEmoji: false, isMatched: true)
        }
        return nil
    }

    /// Returns `(mainText, subtleFilename)` so filename-only photo/video hits
    /// de-emphasize `IMG_6370.avif` below the thumbnail instead of showing it bold.
    public var displayText: (main: String, subtleFilename: String?) {
        let raw = ((snippet?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false ? snippet! : message.content.text))
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let visuals = (message.content.attachments ?? []).filter { $0.kind == .image || $0.kind == .video }
        let isFilenameOnly = message.content.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && visuals.contains { $0.name.trimmingCharacters(in: .whitespacesAndNewlines).caseInsensitiveCompare(raw) == .orderedSame }
        if isFilenameOnly && !raw.isEmpty {
            return ("", raw)
        }
        return (raw, nil)
    }
}

/// Shared thumbnail loader for macOS AppKit and iOS UIKit search result cells.
public enum SearchThumbnailLoader {
    public static func cached(key: String) -> CGImage? {
        AttachmentImageLoader.shared.cached(key)
    }

    public static func load(key: String, url: URL, maxPixelSize: Int = 240) async -> CGImage? {
        try? await AttachmentImageLoader.shared.load(key: key, url: url, maxPixelSize: maxPixelSize)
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
