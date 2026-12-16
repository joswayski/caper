import CoreGraphics
import Foundation
import ImageIO
import Observation
import UniformTypeIdentifiers

// Custom emoji (docs/media.md, "Custom emoji"): images a space's members
// uploaded and named, used as reactions. A reaction stores `custom:{id}`;
// snapshots carry `custom: {id, name, emojiAsset, emojiUrl}` so any reader can
// draw it. Message text and channel categories stay standard emoji.

/// A custom emoji as reactions, the picker catalog and the inbox carry it.
public struct CustomEmoji: Codable, Equatable, Hashable, Sendable {
    public let id: String
    public let name: String
    /// Stable image ID: the display cache key.
    public let emojiAsset: String
    /// Signed CDN URL for `emojiAsset`, re-signed daily.
    public var emojiUrl: String?

    public init(id: String, name: String, emojiAsset: String, emojiUrl: String? = nil) {
        self.id = id; self.name = name; self.emojiAsset = emojiAsset; self.emojiUrl = emojiUrl
    }

    private enum CodingKeys: String, CodingKey { case id, name, emojiAsset, emojiUrl }

    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decode(String.self, forKey: .id)
        name = try values.decode(String.self, forKey: .name)
        emojiAsset = try values.decode(String.self, forKey: .emojiAsset)
        emojiUrl = try? values.decodeIfPresent(String.self, forKey: .emojiUrl)
        guard !id.isEmpty, !emojiAsset.isEmpty else {
            throw DecodingError.dataCorruptedError(forKey: .id, in: values, debugDescription: "A custom emoji needs an id and an image.")
        }
    }

    /// The reaction key, `custom:{id}`.
    public var key: String { CustomEmojiRules.key(id) }
    /// What a label or screen reader calls it.
    public var label: String { ":\(name):" }
    /// The picture to draw, when the URL is usable.
    public var picture: CaperPicture? { CaperPicture(asset: emojiAsset, url: emojiUrl) }
}

/// Decodes a value, or nil when it is malformed, so the value around it still decodes.
struct Lossy<Value: Decodable>: Decodable {
    let value: Value?
    init(_ value: Value?) { self.value = value }
    init(from decoder: Decoder) throws { value = try? Value(from: decoder) }
}
extension Lossy: Sendable where Value: Sendable {}

/// One of your spaces in the picker: its emoji (oldest first), sharing setting, and whether you may add more.
public struct EmojiSpace: Decodable, Equatable, Sendable, Identifiable {
    public let id: String
    public let name: String
    public let iconAsset: String?
    public let iconUrl: String?
    public let canCreate: Bool
    public let emojiSharing: Bool
    public let emojis: [CustomEmoji]

    public init(id: String, name: String, iconAsset: String? = nil, iconUrl: String? = nil, canCreate: Bool, emojiSharing: Bool = false, emojis: [CustomEmoji]) {
        self.id = id; self.name = name; self.iconAsset = iconAsset; self.iconUrl = iconUrl
        self.canCreate = canCreate; self.emojiSharing = emojiSharing; self.emojis = emojis
    }

    private enum CodingKeys: String, CodingKey { case id, name, iconAsset, iconUrl, canCreate, emojiSharing, emojis }

    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decode(String.self, forKey: .id)
        name = try values.decode(String.self, forKey: .name)
        iconAsset = try? values.decodeIfPresent(String.self, forKey: .iconAsset)
        iconUrl = try? values.decodeIfPresent(String.self, forKey: .iconUrl)
        canCreate = try values.decode(Bool.self, forKey: .canCreate)
        emojiSharing = (try? values.decodeIfPresent(Bool.self, forKey: .emojiSharing)) == true
        emojis = try values.decode([Lossy<CustomEmoji>].self, forKey: .emojis).compactMap(\.value)
    }

    public var iconPicture: CaperPicture? { CaperPicture(asset: iconAsset, url: iconUrl) }
}

/// `GET /api/emojis`.
struct EmojiCatalogResponse: Decodable {
    let spaces: [EmojiSpace]
    private enum CodingKeys: String, CodingKey { case spaces }
    init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        spaces = try values.decode([Lossy<EmojiSpace>].self, forKey: .spaces).compactMap(\.value)
    }
}

/// A space's emoji in its settings, with who added it.
public struct SpaceEmoji: Decodable, Equatable, Sendable, Identifiable {
    public struct Creator: Decodable, Equatable, Sendable {
        public let id: String
        public let username: String?
        public let displayName: String?
    }
    public let emoji: CustomEmoji
    public let createdAt: String?
    public let creator: Creator?

    public init(emoji: CustomEmoji, createdAt: String? = nil, creator: Creator? = nil) {
        self.emoji = emoji; self.createdAt = createdAt; self.creator = creator
    }

    private enum CodingKeys: String, CodingKey { case createdAt, creator }

    public init(from decoder: Decoder) throws {
        emoji = try CustomEmoji(from: decoder)
        let values = try decoder.container(keyedBy: CodingKeys.self)
        createdAt = try? values.decodeIfPresent(String.self, forKey: .createdAt)
        creator = try? values.decodeIfPresent(Creator.self, forKey: .creator)
    }

    public var id: String { emoji.id }
    /// "Added by …": display name, username, or a former member.
    public var addedBy: String {
        let names = [creator?.displayName, creator?.username].compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
        return "Added by \(names.first { !$0.isEmpty } ?? "a former member")"
    }
}

/// `GET /api/spaces/{space}/emojis`.
public struct SpaceEmojiList: Decodable, Equatable, Sendable {
    public let emojis: [SpaceEmoji]
    public let canCreate: Bool
    public let canManage: Bool
    public let emojiSharing: Bool

    public init(emojis: [SpaceEmoji], canCreate: Bool, canManage: Bool, emojiSharing: Bool = false) {
        self.emojis = emojis; self.canCreate = canCreate; self.canManage = canManage; self.emojiSharing = emojiSharing
    }

    private enum CodingKeys: String, CodingKey { case emojis, canCreate, canManage, emojiSharing }

    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        emojis = try values.decode([Lossy<SpaceEmoji>].self, forKey: .emojis).compactMap(\.value)
        canCreate = (try? values.decodeIfPresent(Bool.self, forKey: .canCreate)) == true
        canManage = (try? values.decodeIfPresent(Bool.self, forKey: .canManage)) == true
        emojiSharing = (try? values.decodeIfPresent(Bool.self, forKey: .emojiSharing)) == true
    }

    /// Rename and remove: anyone's with `canManage`, your own with `canCreate`.
    public func editable(_ emoji: SpaceEmoji, accountID: String?) -> Bool {
        canManage || (canCreate && accountID != nil && emoji.creator?.id == accountID)
    }
}

/// Why a picked file can't become an emoji, before anything is uploaded.
public enum CustomEmojiError: Error, Equatable, Sendable {
    /// An animated WebP or APNG over 256 KB or 256 × 256.
    case animationLimit
    /// A GIF that couldn't shrink under 256 KB.
    case gifTooLarge
}

/// Pure custom emoji rules, shared by both apps and the unit tests.
public enum CustomEmojiRules {
    public static let prefix = "custom:"
    /// A custom emoji's side in a reaction chip: larger than a standard
    /// emoji's 18, since custom pictures carry detail and often a margin.
    public static let chipSide: CGFloat = 22
    /// Uploads are prepared to fit these; the API refuses more.
    public static let maxBytes = 256 * 1_024
    public static let maxEdge = 256
    /// Stills fit whole within this square, then smaller ones if still too big.
    public static let stillEdges = [128, 96, 64]
    /// Shrunk GIFs are center-cropped squares of this edge.
    public static let gifEdge = 128

    public static let invalidNameMessage = "Use 2–32 letters, numbers or underscores."
    public static let animationLimitMessage = "Animated WebP and PNG emoji can be up to 256 KB and 256 × 256. Try a GIF or a still picture."
    public static let gifTooLargeMessage = "That GIF couldn’t be made small enough for an emoji. Try a shorter one."
    public static let unavailableMessage = "That emoji is no longer available."

    public static func key(_ id: String) -> String { prefix + id }
    public static func isCustom(_ emoji: String) -> Bool { emoji.hasPrefix(prefix) }

    /// What a label or screen reader calls a reaction: the glyph, or `:name:`
    /// for a custom emoji (`:custom emoji:` when its details are missing).
    public static func label(_ emoji: String, custom: CustomEmoji?) -> String {
        guard isCustom(emoji) else { return emoji }
        return ":\(custom?.name ?? "custom emoji"):"
    }

    /// The name `ReactionSummary` wraps in colons: a custom emoji's name, or the catalog's.
    static func summaryName(_ emoji: String, custom: CustomEmoji?) -> String? {
        guard isCustom(emoji) else { return EmojiArtwork.name(for: emoji) }
        return custom?.name ?? "custom emoji"
    }

    /// `party_parrot` from `Party Parrot!.gif`; empty when nothing usable is left.
    public static func suggestedName(_ filename: String) -> String {
        var stem = filename
        if let dot = stem.lastIndex(of: ".") { stem = String(stem[..<dot]) }
        var result = ""
        var gap = false
        for character in stem.lowercased() {
            if character.isASCII, character.isLetter || character.isNumber || character == "_" {
                result.append(character); gap = false
            } else if !gap {
                result.append("_"); gap = true
            }
        }
        let trimmed = result.drop { $0 == "_" }.reversed().drop { $0 == "_" }.reversed()
        return String(String(trimmed).prefix(32))
    }

    /// Web's typedEmojiName, a name as typed (like channel names): lowercased, each run of white
    /// space or dashes one underscore, then only letters, digits and single underscores, without a
    /// leading underscore (a trailing one stays while typing), at most 32.
    public static func typedName(_ value: String) -> String {
        var result = ""
        for scalar in value.lowercased().unicodeScalars {
            let c = scalar == "-" || scalar.properties.isWhitespace ? "_" : scalar
            if ("a"..."z").contains(c) || ("0"..."9").contains(c) || (c == "_" && !result.isEmpty && !result.hasSuffix("_")) {
                result.unicodeScalars.append(c)
            }
        }
        return String(result.prefix(32))
    }

    /// The name to send: trimmed, without the colons or underscores around it, lowercased.
    public static func normalizedName(_ value: String) -> String {
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        let outer: (Character) -> Bool = { $0 == ":" || $0 == "_" }
        return String(trimmed.drop(while: outer).reversed().drop(while: outer).reversed()).lowercased()
    }

    /// `^[a-z0-9_]{2,32}$`.
    public static func isValidName(_ name: String) -> Bool {
        (2...32).contains(name.unicodeScalars.count) && name.unicodeScalars.allSatisfy {
            (97...122).contains($0.value) || (48...57).contains($0.value) || $0.value == 95
        }
    }

    /// Whether an animation (or GIF) can upload byte for byte.
    public static func fitsUnchanged(byteSize: Int, width: Int, height: Int) -> Bool {
        byteSize <= maxBytes && (1...maxEdge).contains(width) && (1...maxEdge).contains(height)
    }

    /// Where a `width` × `height` picture sits, whole, in a square of at most
    /// `edge` px (never enlarged); `x`/`y` from the top left.
    public static func fit(width: Int, height: Int, edge: Int) -> (side: Int, x: Int, y: Int, width: Int, height: Int) {
        let long = max(1, max(width, height))
        let scale = min(1, Double(edge) / Double(long))
        let w = max(1, Int((Double(width) * scale).rounded()))
        let h = max(1, Int((Double(height) * scale).rounded()))
        let side = max(w, h)
        return (side, (side - w) / 2, (side - h) / 2, w, h)
    }

    /// Picker search: a custom emoji matches on its name, with underscores as spaces too.
    public static func matches(_ emoji: CustomEmoji, term: String) -> Bool {
        let name = emoji.name.lowercased()
        return name.contains(term) || name.replacingOccurrences(of: "_", with: " ").contains(term)
    }

    /// The inline message for anything adding, renaming or removing an emoji can throw.
    public static func message(for error: Error) -> String {
        if let error = error as? CustomEmojiError {
            switch error {
            case .animationLimit: return animationLimitMessage
            case .gifTooLarge: return gifTooLargeMessage
            }
        }
        if let error = error as? APIError {
            switch error.code ?? "" {
            case "emoji_name_taken": return "This space already has an emoji with that name."
            case "emoji_name_invalid": return invalidNameMessage
            case "emoji_unavailable": return unavailableMessage
            case "upload_incomplete": return "The upload didn’t finish. Try again."
            default: break
            }
        }
        return ProfilePicturePolicy.message(for: error, purpose: .emoji)
    }
}

// MARK: Catalog

/// Your spaces' emoji for the reaction pickers and the Add emoji form
/// (`GET /api/emojis`), shared by every picker. Pickers show the last list at
/// once and refresh it each time they open; a failed load keeps the last one
/// (none at first), so pickers just show no custom categories.
@MainActor @Observable public final class CustomEmojiCatalog {
    public static let shared = CustomEmojiCatalog()

    /// As last loaded; nil before the first load.
    public private(set) var spaces: [EmojiSpace]?
    /// Bumped whenever an emoji is added, renamed or removed here, so space settings reload.
    public private(set) var revision = 0
    /// `custom:{id}` → its details, from the catalog and emoji added here.
    @ObservationIgnored private var known: [String: CustomEmoji] = [:]
    @ObservationIgnored private(set) var api: APIClient?
    @ObservationIgnored private var loading: Task<[EmojiSpace]?, Never>?
    @ObservationIgnored private var epoch = 0

    init() {}

    /// A new account (or none): forget everything the last one could add or see.
    func reset(api: APIClient?) {
        epoch += 1
        loading?.cancel(); loading = nil
        self.api = api
        spaces = nil; known = [:]; revision += 1
    }

    /// Spaces you may add emoji to, in rail order.
    public var creatable: [EmojiSpace] { (spaces ?? []).filter(\.canCreate) }
    public var canAdd: Bool { !creatable.isEmpty }
    /// Spaces with emoji to choose from, in rail order.
    public var withEmoji: [EmojiSpace] { (spaces ?? []).filter { !$0.emojis.isEmpty } }

    /// Spaces whose emoji can start a reaction in `spaceID` (or a DM when nil).
    public func withEmoji(in spaceID: String?) -> [EmojiSpace] {
        (spaces ?? []).filter { !$0.emojis.isEmpty && ($0.emojiSharing || (spaceID != nil && $0.id == spaceID)) }
    }

    /// Spaces you can add emoji to from a reaction picker in `spaceID` (or a DM when nil).
    public func creatable(in spaceID: String?) -> [EmojiSpace] {
        (spaces ?? []).filter { $0.canCreate && ($0.emojiSharing || (spaceID != nil && $0.id == spaceID)) }
    }

    public func canAdd(in spaceID: String?) -> Bool { !creatable(in: spaceID).isEmpty }

    /// A custom reaction key's details, for an optimistic reaction that starts a group.
    public func custom(forKey key: String) -> CustomEmoji? {
        CustomEmojiRules.isCustom(key) ? known[key] : nil
    }

    /// Loads (or refreshes) the list. Concurrent callers share one request.
    @discardableResult public func load() async -> [EmojiSpace]? {
        if let loading { return await loading.value }
        guard let api else { return spaces }
        let current = epoch
        let task = Task { @MainActor [weak self] () -> [EmojiSpace]? in
            guard let loaded = try? await api.emojiCatalog() else { return nil }
            guard let self, self.epoch == current, !Task.isCancelled else { return nil }
            for space in loaded { for emoji in space.emojis { self.remember(emoji) } }
            if self.spaces != loaded { self.spaces = loaded }
            return loaded
        }
        loading = task
        let result = await task.value
        if epoch == current { loading = nil }
        return result
    }

    /// Starts a refresh without waiting for it (a picker opening).
    public func refresh() { Task { await load() } }

    func remember(_ emoji: CustomEmoji) {
        var merged = emoji
        // A response without a URL keeps the one already known.
        if merged.emojiUrl == nil { merged.emojiUrl = known[emoji.key]?.emojiUrl }
        known[emoji.key] = merged
    }

    /// Puts a just-added emoji into the list at once, ahead of the next load.
    func added(_ emoji: CustomEmoji, spaceID: String) {
        remember(emoji)
        if let spaces {
            self.spaces = spaces.map { space in
                guard space.id == spaceID, !space.emojis.contains(where: { $0.id == emoji.id }) else { return space }
                return EmojiSpace(id: space.id, name: space.name, iconAsset: space.iconAsset, iconUrl: space.iconUrl,
                                  canCreate: space.canCreate, emojiSharing: space.emojiSharing, emojis: space.emojis + [emoji])
            }
        }
        changed()
    }

    /// Updates a space's emoji sharing flag in the local catalog at once.
    func setEmojiSharing(_ enabled: Bool, spaceID: String) {
        if let spaces {
            self.spaces = spaces.map { space in
                guard space.id == spaceID else { return space }
                return EmojiSpace(id: space.id, name: space.name, iconAsset: space.iconAsset, iconUrl: space.iconUrl,
                                  canCreate: space.canCreate, emojiSharing: enabled, emojis: space.emojis)
            }
        }
        changed()
    }

    /// Something was renamed or removed: space settings reload and pickers refresh.
    func changed() {
        revision += 1
        refresh()
    }
}

// MARK: Preparation

/// Turns picked bytes into an uploadable emoji (docs/media.md, "Uploads"):
/// GIFs keep every frame (unchanged when small enough, else center-cropped
/// and shrunk by `GIFShrink` to 128 px, then fewer frames, under 256 KB);
/// animated WebP and APNG upload unchanged only within the limits; stills fit
/// whole within 128 px on a transparent square as WebP (PNG if WebP fails),
/// stepping down to 96 and 64 px until the file fits. Synchronous ImageIO
/// work: call it off the main actor.
public enum CustomEmojiPreparer {
    public static func prepare(_ data: Data) throws -> PreparedPicture {
        guard data.count <= PictureFile.maxBytes else { throw PictureError.tooLarge }
        if let animation = ProfilePicturePolicy.animatedPicture(data) {
            guard CustomEmojiRules.fitsUnchanged(byteSize: data.count, width: animation.width, height: animation.height) else {
                throw CustomEmojiError.animationLimit
            }
            guard decodable(data) else { throw PictureError.unreadable }
            return PreparedPicture(data: data, contentType: animation.contentType, width: animation.width, height: animation.height)
        }
        if ProfilePicturePolicy.isGIF(data) {
            guard let size = ProfilePicturePolicy.gifSize(data), decodable(data) else { throw PictureError.unreadable }
            if CustomEmojiRules.fitsUnchanged(byteSize: data.count, width: size.width, height: size.height) {
                return PreparedPicture(data: data, contentType: "image/gif", width: size.width, height: size.height)
            }
            do { return try GIFShrink.shrink(data, budget: CustomEmojiRules.maxBytes, sizes: [CustomEmojiRules.gifEdge]) }
            catch PictureError.tooLarge { throw CustomEmojiError.gifTooLarge }
        }
        return try prepareStill(data)
    }

    private static func decodable(_ data: Data) -> Bool {
        guard let source = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary) else { return false }
        return CGImageSourceGetCount(source) > 0
    }

    static func prepareStill(_ data: Data) throws -> PreparedPicture {
        guard let source = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
              CGImageSourceGetCount(source) > 0,
              // The thumbnail applies the EXIF orientation; the largest edge is all a fit needs.
              let decoded = AttachmentPreparer.thumbnail(source, index: CGImageSourceGetPrimaryImageIndex(source),
                                                         maxPixelSize: CustomEmojiRules.stillEdges[0]) else { throw PictureError.unreadable }
        for edge in CustomEmojiRules.stillEdges {
            let fit = CustomEmojiRules.fit(width: decoded.width, height: decoded.height, edge: edge)
            guard let image = render(decoded, fit: fit) else { throw PictureError.unreadable }
            if let encoded = encode(image), encoded.data.count <= CustomEmojiRules.maxBytes {
                return PreparedPicture(data: encoded.data, contentType: encoded.contentType, width: fit.side, height: fit.side)
            }
        }
        throw PictureError.tooLarge
    }

    /// The whole picture on a transparent sRGB square.
    static func render(_ image: CGImage, fit: (side: Int, x: Int, y: Int, width: Int, height: Int)) -> CGImage? {
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let context = CGContext(data: nil, width: fit.side, height: fit.side, bitsPerComponent: 8, bytesPerRow: 0, space: space,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue) else { return nil }
        context.clear(CGRect(x: 0, y: 0, width: fit.side, height: fit.side))
        context.interpolationQuality = .high
        // Core Graphics counts y from the bottom.
        context.draw(image, in: CGRect(x: fit.x, y: fit.side - fit.y - fit.height, width: fit.width, height: fit.height))
        return context.makeImage()
    }

    /// Lossy WebP (quality 90, as web), else PNG. Only pixels are written.
    static func encode(_ image: CGImage) -> (data: Data, contentType: String)? {
        if let pixels = AttachmentPreparer.rgbaPixels(image), let webp = AttachmentPreparer.encodeLossyWebP(pixels, quality: 90) {
            return (webp, "image/webp")
        }
        guard let png = AttachmentPreparer.encode(image, type: UTType.png.identifier, quality: 1) else { return nil }
        return (png, "image/png")
    }
}

/// Adds a prepared emoji: the picture upload (purpose `emoji`), then naming it.
public enum CustomEmojiUploader {
    /// Uploads to `spaceID`; returns the upload's asset ID.
    public static func upload(_ picture: PreparedPicture, spaceID: String, api: APIClient,
                              completeRetryDelays: [Duration] = AttachmentUploader.completeRetryDelays) async throws -> String {
        try await ProfilePictureUploader.uploadEmoji(picture, spaceID: spaceID, api: api, completeRetryDelays: completeRetryDelays)
    }
}

// MARK: Display

/// Decoded custom emoji pictures, through the profile picture loader and
/// cache (keyed by `emojiAsset`), so they animate like profile pictures.
@MainActor enum CustomEmojiPictures {
    static func pixelSize(points: CGFloat, scale: CGFloat) -> Int {
        ProfilePicturePolicy.displayPixelSize(points: points, scale: scale)
    }
    static func cached(_ emoji: CustomEmoji, pixelSize: Int) -> ProfilePictureFrames? {
        ProfilePictureLoader.shared.cached(ProfilePictureLoader.key(asset: emoji.emojiAsset, pixelSize: pixelSize))
    }
    static func load(_ emoji: CustomEmoji, pixelSize: Int) async -> ProfilePictureFrames? {
        guard let picture = emoji.picture else { return nil }
        return await ProfilePictureLoader.shared.load(asset: picture.asset, url: picture.url, pixelSize: pixelSize)
    }
    /// A custom emoji's first frame for inline text (a forwarded message's
    /// reactions), or nil until it loads; `loaded` runs once it has.
    static func still(_ emoji: CustomEmoji?, pixelSize: Int, loaded: @escaping @MainActor () -> Void) -> CGImage? {
        guard let emoji, emoji.picture != nil else { return nil }
        if let frames = cached(emoji, pixelSize: pixelSize) { return frames.images.first }
        Task { @MainActor in if await load(emoji, pixelSize: pixelSize) != nil { loaded() } }
        return nil
    }

    /// A prepared upload's frames, for the Add emoji preview.
    nonisolated static func decode(_ data: Data) -> ProfilePictureFrames? {
        try? ProfilePictureDecoder.decode(data, pixelSize: 128)
    }
}

// MARK: Add emoji form

/// The Add emoji form's state (web's AddEmojiDialog): choose a picture,
/// name it (suggested from the file name), pick the space when you may add
/// to more than one, and Save. An upload kept after a name clash is reused,
/// so another name sends only the name.
@MainActor @Observable final class NativeAddEmoji {
    enum Stage { case idle, preparing, saving }
    private let initialSpaceID: String?
    var spaceID: String?
    private(set) var picture: PreparedPicture?
    private(set) var preview: ProfilePictureFrames?
    var name = ""
    var error: String?
    private(set) var stage = Stage.idle
    @ObservationIgnored private var uploaded: (picture: PreparedPicture, spaceID: String, asset: String)?
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var filename: String?
    let close: () -> Void
    private var catalog: CustomEmojiCatalog { .shared }

    init(spaceID: String?, close: @escaping () -> Void) {
        self.initialSpaceID = spaceID; self.spaceID = spaceID; self.close = close
    }

    var allowed: [EmojiSpace] { catalog.creatable }
    /// The space Add emoji opened for, when you may add emoji there.
    var knownSpace: EmojiSpace? { initialSpaceID.flatMap { id in allowed.first { $0.id == id } } }
    /// The single destination space shown in the description when the chooser is skipped.
    var targetSpace: EmojiSpace? { knownSpace ?? (allowed.count == 1 ? allowed.first : nil) }
    var showsSpaceChooser: Bool { knownSpace == nil && allowed.count > 1 }
    var chosen: EmojiSpace? { knownSpace ?? allowed.first { $0.id == spaceID } ?? allowed.first }
    var busy: Bool { stage != .idle }
    var canSave: Bool { !busy && picture != nil && !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && chosen != nil }
    var chooseTitle: String { stage == .preparing ? "Preparing…" : picture == nil ? "Choose picture" : "Choose another" }
    var saveTitle: String { stage == .saving ? "Saving…" : "Save" }

    func start() { catalog.refresh() }

    /// The picked file's name, for the suggested emoji name.
    func picked(filename: String) { self.filename = filename }

    func choose(_ load: @escaping () async throws -> Data) {
        guard !busy else { return }
        error = nil; stage = .preparing
        task = Task { [weak self] in
            do {
                let data = try await load()
                let prepared = try await Task.detached(priority: .userInitiated) { try CustomEmojiPreparer.prepare(data) }.value
                let frames = await Task.detached(priority: .userInitiated) { CustomEmojiPictures.decode(prepared.data) }.value
                guard let self, !Task.isCancelled else { return }
                self.picture = prepared; self.preview = frames
                if self.name.isEmpty, let filename = self.filename { self.name = CustomEmojiRules.suggestedName(filename) }
                self.stage = .idle
            } catch is CancellationError {
                self?.stage = .idle
            } catch {
                guard let self else { return }
                self.error = error is PictureError || error is CustomEmojiError
                    ? CustomEmojiRules.message(for: error) : "That picture couldn’t be opened. Try another one."
                self.stage = .idle
            }
            self?.filename = nil
        }
    }

    func save() {
        let normalized = CustomEmojiRules.normalizedName(name)
        guard !busy else { return }
        guard let picture else { error = "Choose a picture first."; return }
        guard CustomEmojiRules.isValidName(normalized) else { error = CustomEmojiRules.invalidNameMessage; return }
        guard let space = chosen else { error = "You can’t add emoji to any of your spaces."; return }
        guard let api = catalog.api else { error = "You’re signed out. Sign in again to continue."; return }
        error = nil; stage = .saving
        let previous = uploaded
        task = Task { [weak self] in
            do {
                let asset: String
                if let previous, previous.picture == picture, previous.spaceID == space.id { asset = previous.asset }
                else { asset = try await CustomEmojiUploader.upload(picture, spaceID: space.id, api: api) }
                self?.uploaded = (picture, space.id, asset)
                let emoji = try await api.createEmoji(spaceID: space.id, asset: asset, name: normalized)
                guard let self else { return }
                self.catalog.added(emoji, spaceID: space.id)
                self.stage = .idle
                self.close()
            } catch is CancellationError {
                self?.stage = .idle
            } catch {
                self?.error = CustomEmojiRules.message(for: error)
                self?.stage = .idle
            }
        }
    }

    func stop() { task?.cancel(); task = nil }
}

// MARK: Space settings

/// Manage space → Emoji (web's SpaceEmojiSettings): the space's emoji, who
/// added each, Add emoji, and rename or remove where the API allows.
@MainActor @Observable final class NativeSpaceEmoji {
    let model: AppModel
    let spaceID: String
    private(set) var list: SpaceEmojiList?
    var error: String?
    var editing: String?
    /// The rename field's text; not observed, so typing never rebuilds the list.
    @ObservationIgnored var draft = ""
    private(set) var pending = false
    @ObservationIgnored private var loadedRevision: Int?
    @ObservationIgnored private var request = 0

    init(model: AppModel, spaceID: String) { self.model = model; self.spaceID = spaceID }

    /// Reloads when an emoji was added, renamed or removed anywhere here.
    func sync() {
        let revision = CustomEmojiCatalog.shared.revision
        guard loadedRevision != revision else { return }
        loadedRevision = revision
        Task { await load() }
    }

    func load() async {
        request += 1
        let attempt = request
        do {
            let loaded = try await model.api.spaceEmojis(spaceID: spaceID)
            guard attempt == request else { return }
            list = loaded
        } catch {
            guard attempt == request else { return }
            self.error = (error as? APIError)?.status == 404 ? "Emoji are unavailable." : FriendlyError.message(for: error)
        }
    }

    func editable(_ emoji: SpaceEmoji) -> Bool { list?.editable(emoji, accountID: model.account?.id) == true }

    func startRename(_ emoji: SpaceEmoji) { draft = emoji.emoji.name; editing = emoji.id; error = nil }
    func cancelRename() { editing = nil }

    func rename(_ emoji: SpaceEmoji) {
        let name = CustomEmojiRules.normalizedName(draft)
        guard CustomEmojiRules.isValidName(name) else { error = CustomEmojiRules.invalidNameMessage; return }
        run { [model, spaceID] in
            _ = try await model.api.renameEmoji(spaceID: spaceID, emojiID: emoji.id, name: name)
        } done: { [weak self] in self?.editing = nil }
    }

    func remove(_ emoji: SpaceEmoji) {
        run { [model, spaceID] in try await model.api.removeEmoji(spaceID: spaceID, emojiID: emoji.id) }
    }

    func setSharing(_ enabled: Bool) {
        guard !pending, let current = list, current.canManage else { return }
        pending = true; error = nil
        Task { [weak self] in
            guard let self else { return }
            do {
                let saved = try await self.model.api.setEmojiSharing(spaceID: self.spaceID, enabled: enabled)
                if let latest = self.list {
                    self.list = SpaceEmojiList(emojis: latest.emojis, canCreate: latest.canCreate, canManage: latest.canManage, emojiSharing: saved)
                }
                CustomEmojiCatalog.shared.setEmojiSharing(saved, spaceID: self.spaceID)
            } catch {
                self.error = CustomEmojiRules.message(for: error)
            }
            self.pending = false
        }
    }

    private func run(_ action: @escaping () async throws -> Void, done: (() -> Void)? = nil) {
        guard !pending else { return }
        pending = true; error = nil
        Task { [weak self] in
            do {
                try await action()
                done?()
                CustomEmojiCatalog.shared.changed()
            } catch {
                self?.error = CustomEmojiRules.message(for: error)
            }
            self?.pending = false
        }
    }
}
