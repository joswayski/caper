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

public struct SearchHasOption: Equatable, Sendable {
    public let value: String
    public let label: String
    public let detail: String

    public init(value: String, label: String, detail: String) {
        self.value = value
        self.label = label
        self.detail = detail
    }
}

public let searchHasOptions: [SearchHasOption] = [
    SearchHasOption(value: "image", label: "Image", detail: "Photos and screenshots"),
    SearchHasOption(value: "video", label: "Video", detail: "Uploaded videos"),
    SearchHasOption(value: "voice", label: "Voice note", detail: "Recorded voice messages"),
    SearchHasOption(value: "audio", label: "Audio", detail: "Audio files"),
    SearchHasOption(value: "file", label: "File / PDF", detail: "Documents and attachments"),
    SearchHasOption(value: "gif", label: "GIF", detail: "GIFs and stickers"),
    SearchHasOption(value: "link", label: "Link", detail: "Messages with URLs"),
    SearchHasOption(value: "embed", label: "Embed", detail: "Link previews"),
    SearchHasOption(value: "reaction", label: "Reaction", detail: "Messages with reactions"),
    SearchHasOption(value: "emoji", label: "Custom emoji", detail: "Messages with custom emojis"),
    SearchHasOption(value: "pin", label: "Pinned", detail: "Pinned messages"),
]

public struct SearchFilters: Codable, Equatable, Sendable {
    public var from: [String]
    public var inChannels: [String]
    public var mentions: [String]
    public var has: [String]
    public var authorType: String
    public var pinned: String
    public var after: String
    public var before: String

    public init(
        from: [String] = [],
        inChannels: [String] = [],
        mentions: [String] = [],
        has: [String] = [],
        authorType: String = "",
        pinned: String = "",
        after: String = "",
        before: String = ""
    ) {
        self.from = from
        self.inChannels = inChannels
        self.mentions = mentions
        self.has = has
        self.authorType = authorType
        self.pinned = pinned
        self.after = after
        self.before = before
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.from = (try? c.decode([String].self, forKey: .from)) ?? []
        self.inChannels = (try? c.decode([String].self, forKey: .inChannels)) ?? []
        self.mentions = (try? c.decode([String].self, forKey: .mentions)) ?? []
        self.has = (try? c.decode([String].self, forKey: .has)) ?? []
        self.authorType = (try? c.decode(String.self, forKey: .authorType)) ?? ""
        self.pinned = (try? c.decode(String.self, forKey: .pinned)) ?? ""
        self.after = (try? c.decode(String.self, forKey: .after)) ?? ""
        self.before = (try? c.decode(String.self, forKey: .before)) ?? ""
    }

    public var activeCount: Int {
        from.count + inChannels.count + mentions.count + has.count
            + (authorType.isEmpty ? 0 : 1)
            + (pinned.isEmpty ? 0 : 1)
            + (after.isEmpty ? 0 : 1)
            + (before.isEmpty ? 0 : 1)
    }

    public var isEmpty: Bool { activeCount == 0 }

    public var pinnedBool: Bool? {
        switch pinned {
        case "true": return true
        case "false": return false
        default: return nil
        }
    }

    public mutating func toggleHas(_ tag: String) {
        if let idx = has.firstIndex(of: tag) {
            has.remove(at: idx)
        } else {
            has.append(tag)
        }
    }

    public mutating func addFrom(_ raw: String) {
        let cleaned = raw.trimmingCharacters(in: .whitespacesAndNewlines).trimmingCharacters(in: CharacterSet(charactersIn: "@#"))
        if !cleaned.isEmpty, !from.contains(cleaned) { from.append(cleaned) }
    }

    public mutating func addIn(_ raw: String) {
        var cleaned = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if cleaned.hasPrefix("#") { cleaned.removeFirst() }
        if !cleaned.isEmpty, !inChannels.contains(cleaned) { inChannels.append(cleaned) }
    }

    public mutating func addMention(_ raw: String) {
        let cleaned = raw.trimmingCharacters(in: .whitespacesAndNewlines).trimmingCharacters(in: CharacterSet(charactersIn: "@#"))
        if !cleaned.isEmpty, !mentions.contains(cleaned) { mentions.append(cleaned) }
    }

    public func describeTokens() -> [String] {
        var parts: [String] = []
        for u in from { parts.append("from:@\(u)") }
        for ch in inChannels { parts.append(formatInFilterToken(ch)) }
        for h in has { parts.append("has:\(h)") }
        for m in mentions { parts.append("mentions:@\(m)") }
        if !after.isEmpty { parts.append("after:\(after)") }
        if !before.isEmpty { parts.append("before:\(before)") }
        if !authorType.isEmpty { parts.append("author:\(authorType)") }
        if pinned == "true" { parts.append("is:pinned") }
        else if pinned == "false" { parts.append("pinned:false") }
        return parts
    }
}

public func formatInFilterToken(_ value: String) -> String {
    let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return "" }
    let lower = trimmed.lowercased()
    if lower == "dm" || lower == "dms" || lower == "direct" || lower == "directs" {
        return "in:dms"
    }
    if trimmed.hasPrefix("@") { return "in:\(trimmed)" }
    if trimmed.contains(" ") { return "in:\"\(trimmed)\"" }
    let stripped = trimmed.hasPrefix("#") ? String(trimmed.dropFirst()) : trimmed
    return "in:#\(stripped)"
}

public func isoDateDaysAgo(_ days: Int) -> String {
    searchDayString(Date().addingTimeInterval(TimeInterval(-days * 86_400)))
}

private final class SearchDateFormatters: @unchecked Sendable {
    static let shared = SearchDateFormatters()
    private let lock = NSLock()
    private let day: DateFormatter = {
        let f = DateFormatter()
        f.calendar = Calendar(identifier: .gregorian)
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = TimeZone(secondsFromGMT: 0)
        f.dateFormat = "yyyy-MM-dd"
        return f
    }()
    private let isoFractional: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()
    private let isoBasic = ISO8601DateFormatter()
    private let sameYear: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "MMM d"
        return f
    }()
    private let otherYear: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "MMM d, yyyy"
        return f
    }()

    func dayString(_ date: Date) -> String { lock.withLock { day.string(from: date) } }
    func parseDay(_ text: String) -> Date? { lock.withLock { day.date(from: text) } }
    func formatHitDate(_ iso: String) -> String {
        lock.withLock {
            guard let date = isoFractional.date(from: iso) ?? isoBasic.date(from: iso) else { return "" }
            let cal = Calendar.current
            let isSameYear = cal.component(.year, from: date) == cal.component(.year, from: Date())
            return (isSameYear ? sameYear : otherYear).string(from: date)
        }
    }
}

/// A search filter's `YYYY-MM-DD` day, in UTC as the date presets: pickers
/// that show it set their time zone to UTC so the day they show is the day sent.
public func searchDayString(_ date: Date) -> String { SearchDateFormatters.shared.dayString(date) }
public func searchDay(_ day: String) -> Date? { SearchDateFormatters.shared.parseDay(day) }

/// "After" or "Before" with its chosen day, as the Date filter's buttons.
public func searchDateLabel(_ label: String, _ day: String) -> String { day.isEmpty ? label : "\(label) \(day)" }

public func formatSearchHitDate(_ iso: String) -> String {
    SearchDateFormatters.shared.formatHitDate(iso)
}

public struct SearchSuggestion: Equatable, Sendable {
    public let label: String
    public let detail: String?
    public let insertText: String

    public init(label: String, detail: String? = nil, insertText: String) {
        self.label = label
        self.detail = detail
        self.insertText = insertText
    }
}

public struct SearchSuggestionGroup: Equatable, Sendable {
    public let tokenRange: Range<String.Index>
    public let heading: String
    public let items: [SearchSuggestion]
}

public func searchSuggestions(
    query: String,
    members: [(username: String, displayName: String)],
    channels: [String],
    directs: [(id: String, label: String, username: String?, isGroup: Bool)],
    currentChannelName: String? = nil,
    currentDirectID: String? = nil
) -> SearchSuggestionGroup? {
    guard !query.isEmpty else { return nil }
    let end = query.endIndex
    var start = end
    while start > query.startIndex {
        let prev = query.index(before: start)
        if query[prev].isWhitespace { break }
        start = prev
    }
    let token = String(query[start..<end])
    guard !token.isEmpty else { return nil }
    let lower = token.lowercased()
    let range = start..<end

    func matchMembers(_ partial: String, prefix: String) -> [SearchSuggestion] {
        members.filter {
            partial.isEmpty || $0.username.lowercased().contains(partial) || $0.displayName.lowercased().contains(partial)
        }.prefix(7).map {
            SearchSuggestion(label: $0.displayName, detail: "@\($0.username)", insertText: "\(prefix)\($0.username) ")
        }
    }

    func matchChannels(_ partial: String) -> [SearchSuggestion] {
        let cur = currentChannelName?.lowercased()
        let filtered = channels.filter { partial.isEmpty || $0.lowercased().contains(partial) }
            .sorted { ($0.lowercased() == cur ? 0 : 1) < ($1.lowercased() == cur ? 0 : 1) }
        return filtered.prefix(8).map {
            SearchSuggestion(label: "#\($0)", detail: $0.lowercased() == cur ? "Current channel" : nil, insertText: "in:#\($0) ")
        }
    }

    if token.hasPrefix("@"), !token.contains(":") {
        let items = matchMembers(String(lower.dropFirst()), prefix: "from:@")
        return items.isEmpty ? nil : SearchSuggestionGroup(tokenRange: range, heading: "From user", items: items)
    }
    if token.hasPrefix("#"), !token.contains(":") {
        let items = matchChannels(String(lower.dropFirst()))
        return items.isEmpty ? nil : SearchSuggestionGroup(tokenRange: range, heading: "In channel", items: items)
    }
    guard let colon = token.firstIndex(of: ":"), colon > token.startIndex else { return nil }
    let prefix = String(lower[..<colon])
    let rawVal = String(token[token.index(after: colon)...])
    let val = rawVal.lowercased()

    switch prefix {
    case "from":
        let items = matchMembers(val.hasPrefix("@") ? String(val.dropFirst()) : val, prefix: "from:@")
        return items.isEmpty ? nil : SearchSuggestionGroup(tokenRange: range, heading: "From user", items: items)
    case "author" where rawVal.hasPrefix("@"):
        let items = matchMembers(String(val.dropFirst()), prefix: "from:@")
        return items.isEmpty ? nil : SearchSuggestionGroup(tokenRange: range, heading: "From user", items: items)
    case "mentions", "mention":
        let items = matchMembers(val.hasPrefix("@") ? String(val.dropFirst()) : val, prefix: "mentions:@")
        return items.isEmpty ? nil : SearchSuggestionGroup(tokenRange: range, heading: "Mentions user", items: items)
    case "in", "channel":
        let dmOnly = rawVal.hasPrefix("@")
        let partial = val.trimmingCharacters(in: CharacterSet(charactersIn: "#@"))
        var out: [SearchSuggestion] = dmOnly ? [] : matchChannels(partial)
        if !directs.isEmpty, !dmOnly, partial.isEmpty || "dms".contains(partial) || "direct messages".contains(partial) {
            out.append(SearchSuggestion(label: "All DMs", detail: "in:dms", insertText: "in:dms "))
        }
        let dms = directs.filter {
            partial.isEmpty || $0.label.lowercased().contains(partial) || ($0.username?.lowercased().contains(partial) ?? false)
        }.sorted { ($0.id == currentDirectID ? 0 : 1) < ($1.id == currentDirectID ? 0 : 1) }
        for d in dms.prefix(6) {
            let insert = d.username.map { "in:@\($0) " } ?? (d.label.contains(" ") ? "in:\"\(d.label)\" " : "in:\(d.label) ")
            let detail = d.id == currentDirectID ? "Current DM" : (d.username.map { "@\($0)" } ?? (d.isGroup ? "Group DM" : "Direct message"))
            out.append(SearchSuggestion(label: d.label, detail: detail, insertText: insert))
        }
        let limited = Array(out.prefix(10))
        return limited.isEmpty ? nil : SearchSuggestionGroup(tokenRange: range, heading: directs.isEmpty ? "In channel" : "In channel or DM", items: limited)
    case "has":
        let items = searchHasOptions.filter {
            val.isEmpty || $0.value.contains(val) || $0.label.lowercased().contains(val)
        }.prefix(8).map {
            SearchSuggestion(label: "has:\($0.value)", detail: $0.detail, insertText: "has:\($0.value) ")
        }
        return items.isEmpty ? nil : SearchSuggestionGroup(tokenRange: range, heading: "Contains", items: items)
    case "is":
        let items = [("pinned", "Pinned messages"), ("thread", "Messages in threads")]
            .filter { val.isEmpty || $0.0.contains(val) }
            .map { SearchSuggestion(label: "is:\($0.0)", detail: $0.1, insertText: "is:\($0.0) ") }
        return items.isEmpty ? nil : SearchSuggestionGroup(tokenRange: range, heading: "Message state", items: items)
    case "author":
        let items = [("user", "Member", "Signed-in account"), ("guest", "Guest", "Guest sender"), ("bot", "Bot", "Automated sender")]
            .filter { val.isEmpty || $0.0.contains(val) || $0.1.lowercased().contains(val) }
            .map { SearchSuggestion(label: "author:\($0.0)", detail: $0.2, insertText: "author:\($0.0) ") }
        return items.isEmpty ? nil : SearchSuggestionGroup(tokenRange: range, heading: "Author type", items: items)
    case "after", "before", "during":
        let presets = [(isoDateDaysAgo(0), "Today"), (isoDateDaysAgo(1), "Yesterday"), (isoDateDaysAgo(7), "7 days ago"), (isoDateDaysAgo(30), "30 days ago")]
        let items = presets.filter { val.isEmpty || $0.0.contains(val) || $0.1.lowercased().contains(val) }
            .map { SearchSuggestion(label: "\(prefix):\($0.0)", detail: $0.1, insertText: "\(prefix):\($0.0) ") }
        return items.isEmpty ? nil : SearchSuggestionGroup(tokenRange: range, heading: "Date", items: items)
    default:
        return nil
    }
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

    public init(
        q: String,
        scope: SearchScope,
        spaceId: String?,
        preferSpaceId: String?,
        preferChannelId: String?,
        filters: SearchFilters,
        sort: SearchSort?,
        limit: Int = 25,
        offset: Int = 0
    ) {
        self.init(
            q: q,
            scope: scope,
            spaceId: spaceId,
            preferSpaceId: preferSpaceId,
            preferChannelId: preferChannelId,
            from: filters.from,
            inChannels: filters.inChannels,
            mentions: filters.mentions,
            has: filters.has,
            authorType: filters.authorType.isEmpty ? nil : filters.authorType,
            pinned: filters.pinnedBool,
            after: filters.after.isEmpty ? nil : filters.after,
            before: filters.before.isEmpty ? nil : filters.before,
            sort: sort,
            limit: limit,
            offset: offset
        )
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
            if let assetId = matchedAssetId,
               let att = (message.content.attachments ?? []).first(where: { $0.id == assetId }) {
                if att.kind == .video { return "Video transcript" }
                if att.voice { return "Voice transcript" }
            }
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

public struct SearchCorrection: Codable, Equatable, Sendable {
    public let from: String
    public let to: String
}

public struct SearchDidYouMean: Codable, Equatable, Sendable {
    public let query: String
    public let corrections: [SearchCorrection]

    public var displayLabel: String {
        corrections.count == 1 ? corrections[0].to : query
    }
}

public struct SearchPage: Codable, Equatable, Sendable {
    public let results: [SearchHit]
    public let hasMore: Bool
    public let nextOffset: Int?
    public let engine: String
    public let sort: String
    public let didYouMean: SearchDidYouMean?
}

public struct SearchHistoryItem: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let scope: String
    public let spaceId: String?
    public let query: String
    public let filters: SearchFilters?
    public let sort: String
    public let lastUsedAt: String
}

public struct SearchHistoryPage: Codable, Equatable, Sendable {
    public let items: [SearchHistoryItem]
}
