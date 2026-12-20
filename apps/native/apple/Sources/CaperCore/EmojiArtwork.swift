import Foundation
import SwiftUI
import ImageIO
import Accelerate
@_implementationOnly import CaperMobile

public struct EmojiCatalogEntry: Codable, Identifiable, Sendable, Equatable {
    public let id: String
    public let emoji: String
    public let name: String
    let keywords: String
    let category: String
    let selectable: Bool
    let sheet: Int
    let x: Int
    let y: Int
}

private final class EmojiBundleToken {}

enum EmojiArtwork {
    private static let entries: [EmojiCatalogEntry] = {
        guard let url = resourceURL(name: "catalog", extension: "json"),
              let data = try? Data(contentsOf: url),
              let entries = try? JSONDecoder().decode([EmojiCatalogEntry].self, from: data) else { return [] }
        // The shared autocomplete searches these same bytes (shared/messages/emoji.rs).
        _ = data.withUnsafeBytes { caper_mobile_emoji_catalog($0.bindMemory(to: UInt8.self).baseAddress, $0.count) }
        return entries
    }()
    /// The catalog entry at a position the shared autocomplete returned.
    static func entry(at index: Int) -> EmojiCatalogEntry? {
        entries.indices.contains(index) ? entries[index] : nil
    }
    static var choices: [EmojiCatalogEntry] { entries.filter(\.selectable) }
    /// Picker order approximating web's: smileys (the emoticon block, then
    /// other faces) before people, then the other categories with flags last.
    /// The catalog itself is in code point order. Stored as indices into
    /// `entries` to avoid retaining duplicate copies of the full catalog.
    static let pickerChoiceIndices: [Int] = {
        let order = ["smileys_people", "animals_nature", "food_drink", "travel_places", "activities", "objects", "symbols", "flags"]
        func rank(_ entry: EmojiCatalogEntry) -> (Int, Int) {
            let category = order.firstIndex(of: entry.category) ?? order.count
            let point = entry.id.split(separator: "-").first.flatMap { UInt32($0, radix: 16) } ?? 0
            let face = entry.category != "smileys_people" || (0x1f600...0x1f64f).contains(point) ? 0
                : entry.name.contains("face") || entry.keywords.split(separator: " ").contains("face") ? 1 : 2
            return (category, face)
        }
        return entries.indices.compactMap { index -> (Int, Int, Int)? in
            let entry = entries[index]
            guard entry.selectable else { return nil }
            let r = rank(entry)
            return (r.0, r.1, index)
        }.sorted { left, right in
            (left.0, left.1, left.2) < (right.0, right.1, right.2)
        }.map(\.2)
    }()
    static var pickerChoices: [EmojiCatalogEntry] { pickerChoiceIndices.map { entries[$0] } }
    private static let entriesByID: [String: Int] = Dictionary(uniqueKeysWithValues: entries.enumerated().map { ($0.element.id, $0.offset) })

    static func id(for emoji: String) -> String {
        emoji.unicodeScalars.filter { $0.value != 0xfe0f || emoji.unicodeScalars.contains(where: { $0.value == 0x200d }) }
            .map { String($0.value, radix: 16) }.joined(separator: "-")
    }

    static func entry(for emoji: String) -> EmojiCatalogEntry? {
        entriesByID[id(for: emoji)].map { entries[$0] }
    }

    /// The catalog's dash-separated name, as web derives it ("thumbs-up",
    /// "red-heart"). Reactions are stored fully qualified, while the catalog
    /// keys some emoji without U+FE0F, so a miss retries with every U+FE0F
    /// removed from both sides. Entries without a real name (their name is
    /// only the code point ID) return nil, and callers show the glyph.
    static func name(for emoji: String) -> String? {
        // Pure ASCII sequences can never match an emoji entry (even keycap
        // emoji include U+20E3 / U+FE0F >= 0x80). Skipping them avoids both
        // per-character hex allocations and cold-loading catalog.json on keystroke #1.
        if emoji.unicodeScalars.allSatisfy({ $0.value < 0x80 }) { return nil }
        guard let entry = EmojiArtwork.entry(for: emoji) ?? entriesByBareEmoji[bare(emoji)].map({ entries[$0] }),
              !entry.name.isEmpty, entry.name != entry.id else { return nil }
        return entry.name
    }

    /// UTF-16 ranges for the native text views; a joined emoji is one target.
    static func namedRanges(in text: String) -> [(range: NSRange, name: String)] {
        if text.unicodeScalars.allSatisfy({ $0.value < 0x80 }) { return [] }
        var result: [(range: NSRange, name: String)] = []
        text.enumerateSubstrings(in: text.startIndex..<text.endIndex, options: .byComposedCharacterSequences) { value, range, _, _ in
            if let value, let name = name(for: value) { result.append((NSRange(range, in: text), name)) }
        }
        return result
    }

    private static let entriesByBareEmoji: [String: Int] = {
        var result: [String: Int] = [:]
        result.reserveCapacity(entries.count)
        for (index, entry) in EmojiArtwork.entries.enumerated() {
            let key = EmojiArtwork.bare(entry.emoji)
            if result[key] == nil { result[key] = index }
        }
        return result
    }()

    private static func bare(_ emoji: String) -> String {
        var scalars = String.UnicodeScalarView()
        scalars.append(contentsOf: emoji.unicodeScalars.filter { $0.value != 0xfe0f })
        return String(scalars)
    }

    static func image(for entry: EmojiCatalogEntry) -> CGImage? {
        EmojiImageCache.shared.image(for: entry)
    }

    /// Cuts `emoji`'s artwork off the main thread, so the first long-press or
    /// reaction chip that shows them doesn't decode their sheets (16 MiB
    /// each, tens of milliseconds) on it.
    static func prewarm(_ emoji: [String]) {
        DispatchQueue.global(qos: .utility).async {
            for entry in emoji.compactMap(entry(for:)) { _ = image(for: entry) }
        }
    }

    static func resourceURL(name: String, extension ext: String) -> URL? {
        #if SWIFT_PACKAGE
        let bundle = Bundle.module
        #else
        let bundle = Bundle(for: EmojiBundleToken.self)
        #endif
        return bundle.url(forResource: name, withExtension: ext, subdirectory: "EmojiAssets")
            ?? bundle.url(forResource: name, withExtension: ext)
    }

    static let cellEdge = 128

    private final class EmojiImageCache: @unchecked Sendable {
        static let shared = EmojiImageCache()
        /// Each emoji is its own 128 px bitmap (64 KiB): a `cropping(to:)` image
        /// would keep its whole decoded 2048 px sheet (16 MiB) alive. Decoded
        /// sheets stay only for a run of emoji from them: they are released
        /// once no lookup has needed one for `sheetIdle` seconds, as `NSCache`
        /// alone keeps them until the system is short of memory.
        private let cache: NSCache<NSString, CGImageBox> = {
            let cache = NSCache<NSString, CGImageBox>()
            cache.countLimit = 512
            cache.totalCostLimit = 16 * 1024 * 1024
            return cache
        }()
        private let sheetCache: NSCache<NSNumber, SheetBox> = {
            let cache = NSCache<NSNumber, SheetBox>()
            cache.countLimit = 3
            return cache
        }()
        private let lock = NSLock()
        private static let sheetIdle = 3.0
        /// Under `lock`: when a lookup last needed a sheet, and whether their release is scheduled.
        private var sheetUsedAt = DispatchTime.now()
        private var sheetReleaseScheduled = false

        init() {
            #if os(macOS) || os(iOS)
            // Drop cached bitmaps and sheets on background/memory-pressure trim
            // so a suspended iOS app or idle Mac window doesn't hold mapped sheets.
            _ = NotificationCenter.default.addObserver(forName: BackgroundMemoryTrim.notification, object: nil, queue: nil) { [weak self] _ in
                guard let self else { return }
                cache.removeAllObjects()
                lock.lock(); defer { lock.unlock() }
                sheetCache.removeAllObjects()
            }
            #endif
        }

        /// Releases the decoded sheets once they have gone unused for
        /// `sheetIdle` seconds. Call with `lock` held.
        private func scheduleSheetRelease(after delay: Double) {
            guard !sheetReleaseScheduled else { return }
            sheetReleaseScheduled = true
            DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + delay) { [self] in
                lock.lock(); defer { lock.unlock() }
                sheetReleaseScheduled = false
                let idle = Double(DispatchTime.now().uptimeNanoseconds - sheetUsedAt.uptimeNanoseconds) / 1_000_000_000
                if idle >= EmojiImageCache.sheetIdle { sheetCache.removeAllObjects() }
                else { scheduleSheetRelease(after: EmojiImageCache.sheetIdle - idle) }
            }
        }

        func image(for entry: EmojiCatalogEntry) -> CGImage? {
            if let cached = cache.object(forKey: entry.id as NSString)?.image { return cached }
            lock.lock(); defer { lock.unlock() }
            if let cached = cache.object(forKey: entry.id as NSString)?.image { return cached }
            sheetUsedAt = .now()
            scheduleSheetRelease(after: EmojiImageCache.sheetIdle)
            let key = NSNumber(value: entry.sheet)
            let sheet: SheetBox
            if let existing = sheetCache.object(forKey: key) {
                sheet = existing
            } else {
                guard let url = EmojiArtwork.resourceURL(name: "sheet-\(entry.sheet)", extension: "webp"),
                      let source = CGImageSourceCreateWithURL(url as CFURL, nil),
                      let loaded = CGImageSourceCreateImageAtIndex(source, 0, [kCGImageSourceShouldCache: false] as CFDictionary),
                      let decoded = SheetBox(image: loaded) else { return nil }
                sheetCache.setObject(decoded, forKey: key)
                sheet = decoded
            }
            let image = sheet.image
            let base = UnsafePointer(sheet.pixels.assumingMemoryBound(to: UInt8.self))
            // The catalog contains CGImage pixel coordinates, not grid indices.
            // Copy that block's decoded bytes, in the sheet's own format.
            let edge = EmojiArtwork.cellEdge
            let bytesPerPixel = image.bitsPerPixel / 8, rowBytes = edge * bytesPerPixel
            guard entry.x + edge <= image.width, entry.y + edge <= image.height else { return nil }
            var block = Data(count: rowBytes * edge)
            block.withUnsafeMutableBytes { out in
                for row in 0..<edge {
                    memcpy(out.baseAddress! + row * rowBytes, base + (entry.y + row) * sheet.bytesPerRow + entry.x * bytesPerPixel, rowBytes)
                }
            }
            guard let provider = CGDataProvider(data: block as CFData),
                  let emoji = CGImage(width: edge, height: edge, bitsPerComponent: image.bitsPerComponent, bitsPerPixel: image.bitsPerPixel,
                                      bytesPerRow: rowBytes, space: image.colorSpace ?? CGColorSpaceCreateDeviceRGB(), bitmapInfo: image.bitmapInfo,
                                      provider: provider, decode: nil, shouldInterpolate: image.shouldInterpolate, intent: image.renderingIntent) else { return nil }
            cache.setObject(CGImageBox(emoji), forKey: entry.id as NSString, cost: block.count)
            return emoji
        }
    }

    /// A sheet decoded, in its own pixel format, into pages it maps itself.
    /// Released, they go straight back to the system: malloc keeps a freed
    /// block this large in the app's footprint, and `CGDataProvider.data`
    /// grew each 16 MiB sheet into a 32 MiB one.
    private final class SheetBox {
        let image: CGImage
        let pixels: UnsafeMutableRawPointer
        let bytesPerRow: Int
        private let size: Int

        init?(image: CGImage) {
            guard let space = image.colorSpace else { return nil }
            bytesPerRow = image.width * image.bitsPerPixel / 8
            size = bytesPerRow * image.height
            guard let mapped = mmap(nil, size, PROT_READ | PROT_WRITE, MAP_ANON | MAP_PRIVATE, -1, 0),
                  mapped != UnsafeMutableRawPointer(bitPattern: -1) else { return nil }
            var format = vImage_CGImageFormat(bitsPerComponent: UInt32(image.bitsPerComponent), bitsPerPixel: UInt32(image.bitsPerPixel),
                colorSpace: Unmanaged.passUnretained(space), bitmapInfo: image.bitmapInfo, version: 0, decode: nil,
                renderingIntent: image.renderingIntent)
            var buffer = vImage_Buffer(data: mapped, height: vImagePixelCount(image.height), width: vImagePixelCount(image.width), rowBytes: bytesPerRow)
            guard vImageBuffer_InitWithCGImage(&buffer, &format, nil, image, vImage_Flags(kvImageNoAllocate)) == kvImageNoError else {
                munmap(mapped, size)
                return nil
            }
            self.image = image
            pixels = mapped
        }
        deinit { munmap(pixels, size) }
    }
    private final class CGImageBox { let image: CGImage; init(_ image: CGImage) { self.image = image } }
}

struct EmojiArtworkView: View {
    let emoji: String
    var size: CGFloat = 22
    var body: some View {
        if let entry = EmojiArtwork.entry(for: emoji), let image = EmojiArtwork.image(for: entry) {
            Image(decorative: image, scale: 1).resizable().interpolation(.high).frame(width: size, height: size)
        } else {
            Color.clear.frame(width: size, height: size).accessibilityHidden(true)
        }
    }
}
