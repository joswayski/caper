import Foundation
#if os(macOS)
import AppKit
#else
import UIKit
#endif
@_implementationOnly import CaperMobile

/// Style bits of formatted message text (shared/messages/formatting.rs).
public struct MessageStyle: OptionSet, Sendable {
    public let rawValue: Int32
    public init(rawValue: Int32) { self.rawValue = rawValue }
    public static let bold = MessageStyle(rawValue: 1)
    public static let italic = MessageStyle(rawValue: 2)
    public static let underline = MessageStyle(rawValue: 4)
    public static let strikethrough = MessageStyle(rawValue: 8)
    public static let spoiler = MessageStyle(rawValue: 16)
    public static let quote = MessageStyle(rawValue: 32)
    public static let code = MessageStyle(rawValue: 64)
    public static let codeBlock = MessageStyle(rawValue: 128)
}

/// One button of the formatting toolbar (and the composer menus), in web's order.
public struct MessageFormattingAction: Sendable {
    public let style: MessageStyle
    /// The accessible name.
    public let title: String
    /// Web's icon in CaperIcons.xcassets (`caper-<icon>`), as every client draws it.
    public let icon: String
    /// The lowercase Command shortcut, if any.
    public let key: String?
    /// Whether the shortcut requires Shift (e.g. ⌘⇧X, ⌘⇧C, ⌘⇧>).
    public let shift: Bool
    /// Quote, Code block and Spoiler follow the inline styles after a divider.
    public var block: Bool { style == .quote || style == .codeBlock || style == .spoiler }

    public static let all: [MessageFormattingAction] = [
        .init(style: .bold, title: "Bold", icon: "bold", key: "b", shift: false),
        .init(style: .italic, title: "Italic", icon: "italic", key: "i", shift: false),
        .init(style: .underline, title: "Underline", icon: "underline", key: "u", shift: false),
        .init(style: .strikethrough, title: "Strikethrough", icon: "strikethrough", key: "x", shift: true),
        .init(style: .code, title: "Inline code", icon: "code", key: "e", shift: false),
        .init(style: .quote, title: "Quote", icon: "text-quote", key: ">", shift: true),
        .init(style: .codeBlock, title: "Code block", icon: "square-code", key: "c", shift: true),
        .init(style: .spoiler, title: "Spoiler", icon: "eye-off", key: nil, shift: false),
    ]

    #if os(macOS)
    /// The icon at `size` points, tinted like text (a template).
    @MainActor public func image(size: CGFloat) -> NSImage? {
        guard let source = NSImage(named: "caper-\(icon)") ?? caperResourceBundle.image(forResource: "caper-\(icon)"),
              let image = source.copy() as? NSImage else { return nil }
        image.size = NSSize(width: size, height: size)
        image.isTemplate = true
        image.accessibilityDescription = title
        return image
    }
    #else
    /// The icon at `size` points, tinted like text (a template).
    @MainActor public func image(size: CGFloat) -> UIImage? {
        guard let source = UIImage(named: "caper-\(icon)") ?? UIImage(named: "caper-\(icon)", in: caperResourceBundle, compatibleWith: nil) else { return nil }
        return UIGraphicsImageRenderer(size: CGSize(width: size, height: size)).image { _ in
            source.draw(in: CGRect(x: 0, y: 0, width: size, height: size))
        }.withRenderingMode(.alwaysTemplate)
    }
    #endif

    /// The action for a Command (or Command+Shift) shortcut.
    public static func shortcut(_ key: String, shift: Bool = false) -> MessageFormattingAction? {
        let lower = key.lowercased()
        return all.first { action in
            guard action.shift == shift, let expected = action.key else { return false }
            if expected == ">" { return lower == ">" || lower == "." }
            return expected == lower
        }
    }
}

struct FormattedMessageRun: Equatable, Decodable {
    var text: String
    let style: MessageStyle
    var bold: Bool { style.contains(.bold) }
    var italic: Bool { style.contains(.italic) }
    var underline: Bool { style.contains(.underline) }
    var strikethrough: Bool { style.contains(.strikethrough) }
    var spoiler: Bool { style.contains(.spoiler) }
    var quote: Bool { style.contains(.quote) }
    var code: Bool { style.contains(.code) }
    var codeBlock: Bool { style.contains(.codeBlock) }

    init(text: String, style: MessageStyle) {
        self.text = text
        self.style = style
    }

    private enum CodingKeys: String, CodingKey { case text, bold, italic, underline, strikethrough, spoiler, quote, code, codeBlock }

    /// The shared fixtures list `bold` and `italic`, and the other styles only when true.
    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        text = try container.decode(String.self, forKey: .text)
        var style: MessageStyle = []
        let keys: [(CodingKeys, MessageStyle)] = [(.bold, .bold), (.italic, .italic), (.underline, .underline),
                                                  (.strikethrough, .strikethrough), (.spoiler, .spoiler), (.quote, .quote),
                                                  (.code, .code), (.codeBlock, .codeBlock)]
        for (key, bit) in keys {
            if try container.decodeIfPresent(Bool.self, forKey: key) == true { style.insert(bit) }
        }
        self.style = style
    }
}

/// The style web carries from one typed key to the next one typed at the caret
/// it left (shared/messages/composer.rs). Each composer keeps one.
public struct ComposerTyping {
    private var pending: Int32 = -1
    private var left: (text: String, caret: Int)?
    public init() {}

    /// `MessageFormatting.repairEdit` for an edit that replaced `range` in
    /// `previous`. The last key's style continues only when this edit types at
    /// the caret it left, in the text it left: any edit made elsewhere (a draft
    /// swap, undo, an IME) ends it.
    public mutating func repairEdit(_ previous: String, text: String, selection: NSRange, replacing range: NSRange) -> (text: String, selection: NSRange) {
        let continuing = range.length == 0 && left?.caret == range.location && left?.text == previous ? pending : -1
        let result = MessageFormatting.edit(previous, text: text, selection: selection, continuing: continuing)
        // The caret the composer shows: every composer normalizes it past a
        // closed style's delimiters (and lets the system place it there when
        // the text is unchanged), so the next key arrives at this one.
        let shown = MessageFormatting.normalizedSelection(result.text, selection: result.selection)
        pending = result.pending
        left = shown.length == 0 ? (result.text, shown.location) : nil
        return (result.text, shown)
    }

    /// Call on every selection change: the style ends unless the composer still
    /// shows the text and caret the last edit left (typing's own notifications
    /// do), so a moved caret, undo, redo or an input method ends it.
    /// The system reports its own caret before the composer moves it off
    /// hidden delimiters, so this compares the caret the composer will show.
    public mutating func observe(_ text: String, selection: NSRange) {
        guard let left, left.text == text, selection.length == 0,
              MessageFormatting.normalizedSelection(text, selection: selection).location == left.caret else { return end() }
    }

    /// Ends the style: when the composer loses focus or shows another draft or
    /// conversation, even an identical one.
    public mutating func end() {
        pending = -1
        left = nil
    }
}

/// The deliberately small Markdown subset shared with the web composer.
public enum MessageFormatting {
    /// Fast ASCII scan matching web/Android: plain messages without any Markdown
    /// delimiter skip crossing the C ABI into Rust entirely.
    private static func hasFormatTrigger(_ text: String) -> Bool {
        for byte in text.utf8 {
            switch byte {
            case 0x2A, 0x5F, 0x7E, 0x7C, 0x60, 0x3E, 0x5C: // * _ ~ | ` > \
                return true
            default:
                continue
            }
        }
        return false
    }

    static func runs(_ text: String) -> [FormattedMessageRun] {
        if text.isEmpty { return [] }
        if !hasFormatTrigger(text) { return [.init(text: text, style: [])] }
        var source = text
        return source.withUTF8 { bytes in
            let spans = caper_mobile_format_spans(bytes.baseAddress, bytes.count)
            defer { caper_mobile_ints_free(spans) }
            var result: [FormattedMessageRun] = []
            result.reserveCapacity(spans.len / 5)
            for span in stride(from: 0, to: spans.len, by: 5) {
                let values = spans.data.advanced(by: span)
                let value = String(decoding: UnsafeBufferPointer(rebasing: bytes[Int(values[2])..<Int(values[3])]), as: UTF8.self)
                let style = MessageStyle(rawValue: values[4])
                if let last = result.last, last.style == style { result[result.count - 1].text += value }
                else { result.append(.init(text: value, style: style)) }
            }
            return result
        }
    }

    struct Projection {
        let runs: [FormattedMessageRun]
        /// Visible UTF-16 code units mapped back to the unmodified wire draft.
        let sourceIndices: [Int]
        /// The wire draft's UTF-16 length.
        let sourceLength: Int

        var text: String { runs.map(\.text).joined() }
        func displayed(_ offset: Int) -> Int {
            var lo = 0
            var hi = sourceIndices.count
            while lo < hi {
                let mid = (lo + hi) >> 1
                if sourceIndices[mid] < offset { lo = mid + 1 } else { hi = mid }
            }
            return lo
        }
        /// A caret before a visible unit sits just before its source unit; the
        /// end sits after any closing delimiters, so typing on leaves the style.
        func original(_ offset: Int) -> Int {
            offset < sourceIndices.count ? sourceIndices[max(0, offset)] : sourceLength
        }
        func sourceRange(_ range: NSRange) -> NSRange {
            guard range.length > 0 else { return NSRange(location: original(range.location), length: 0) }
            let start = sourceIndices[range.location], end = sourceIndices[NSMaxRange(range) - 1] + 1
            return NSRange(location: start, length: end - start)
        }
        func visibleRange(_ range: NSRange) -> NSRange {
            let start = displayed(range.location), end = displayed(NSMaxRange(range))
            return NSRange(location: start, length: end - start)
        }
    }

    public static func normalizedSelection(_ text: String, selection: NSRange) -> NSRange {
        if !hasFormatTrigger(text) {
            let length = text.utf16.count
            let loc = min(max(selection.location, 0), length)
            let end = min(max(NSMaxRange(selection), loc), length)
            return NSRange(location: loc, length: end - loc)
        }
        let parsed = projection(text)
        return parsed.sourceRange(parsed.visibleRange(selection))
    }

    /// Whether the caret sits inside an unclosed fenced code block (```), so
    /// Enter inserts a newline instead of sending the message.
    public static func inOpenCodeBlock(_ text: String, selection: NSRange) -> Bool {
        let ns = text as NSString
        let end = min(max(selection.location, 0), ns.length)
        let before = ns.substring(to: end)
        let fences = before.split(separator: "\n", omittingEmptySubsequences: false)
            .filter { $0.drop(while: { $0 == " " || $0 == "\t" }).hasPrefix("```") }
            .count
        return fences % 2 == 1
    }

    static func copiedText(_ text: String, selection: NSRange) -> String {
        let parsed = projection(text)
        return (parsed.text as NSString).substring(with: parsed.visibleRange(selection))
    }

    /// Native keyboard movement is in visible graphemes, not Markdown code units.
    static func movedSelection(_ text: String, selection: NSRange, backward: Bool, extending: Bool, activeAtStart: Bool = false) -> NSRange {
        let parsed = projection(text), visible = parsed.visibleRange(selection)
        let string = parsed.text as NSString
        let active = activeAtStart ? visible.location : NSMaxRange(visible)
        let anchor = activeAtStart ? NSMaxRange(visible) : visible.location
        let next: Int
        if visible.length > 0 && !extending { next = backward ? visible.location : NSMaxRange(visible) }
        else if backward { next = active > 0 ? string.rangeOfComposedCharacterSequence(at: active - 1).location : 0 }
        else { next = active < string.length ? NSMaxRange(string.rangeOfComposedCharacterSequence(at: active)) : string.length }
        return parsed.sourceRange(extending ? NSRange(location: min(anchor, next), length: abs(anchor - next)) : NSRange(location: next, length: 0))
    }

    static func deletionRange(_ text: String, selection: NSRange, backward: Bool) -> NSRange? {
        let parsed = projection(text), visible = parsed.visibleRange(selection)
        if visible.length > 0 { return parsed.sourceRange(visible) }
        let string = parsed.text as NSString
        if backward {
            guard visible.location > 0 else { return nil }
            return parsed.sourceRange(string.rangeOfComposedCharacterSequence(at: visible.location - 1))
        }
        guard visible.location < string.length else { return nil }
        return parsed.sourceRange(string.rangeOfComposedCharacterSequence(at: visible.location))
    }

    /// Parsed by the shared Rust grammar (shared/messages/formatting.rs), which
    /// returns each visible span's UTF-16 and UTF-8 offsets.
    static func projection(_ text: String) -> Projection {
        if text.isEmpty { return Projection(runs: [], sourceIndices: [], sourceLength: 0) }
        if !hasFormatTrigger(text) {
            let length = text.utf16.count
            return Projection(runs: [.init(text: text, style: [])], sourceIndices: Array(0..<length), sourceLength: length)
        }
        var source = text
        return source.withUTF8 { bytes in
            let spans = caper_mobile_format_spans(bytes.baseAddress, bytes.count)
            defer { caper_mobile_ints_free(spans) }
            var result: [FormattedMessageRun] = []
            var sourceIndices: [Int] = []
            for span in stride(from: 0, to: spans.len, by: 5) {
                let values = spans.data.advanced(by: span)
                let value = String(decoding: UnsafeBufferPointer(rebasing: bytes[Int(values[2])..<Int(values[3])]), as: UTF8.self)
                let style = MessageStyle(rawValue: values[4])
                sourceIndices.append(contentsOf: Int(values[0])..<Int(values[1]))
                if let last = result.last, last.style == style { result[result.count - 1].text += value }
                else { result.append(.init(text: value, style: style)) }
            }
            return Projection(runs: result, sourceIndices: sourceIndices, sourceLength: text.utf16.count)
        }
    }

    /// One composer edit without a style carried from the previous key:
    /// autocomplete and other replacements. Composers use `ComposerTyping`.
    public static func repairEdit(_ previous: String, text: String, selection: NSRange) -> (text: String, selection: NSRange) {
        let result = edit(previous, text: text, selection: selection, continuing: -1)
        return (result.text, result.selection)
    }

    /// One composer edit as web makes it (shared/messages/composer.rs, through
    /// Rust). `continuing` is the previous edit's `pending` when this one types
    /// at the caret it left, otherwise -1.
    static func edit(_ previous: String, text: String, selection: NSRange, continuing: Int32) -> (text: String, selection: NSRange, pending: Int32) {
        guard previous != text else { return (text, selection, -1) }
        if continuing < 0 && !hasFormatTrigger(previous) && !hasFormatTrigger(text) {
            let length = text.utf16.count
            let location = min(max(0, selection.location), length)
            let span = min(max(0, selection.length), length - location)
            return (text, NSRange(location: location, length: span), -1)
        }
        var old = previous, new = text
        return old.withUTF8 { oldBytes in
            new.withUTF8 { newBytes in
                let result = caper_mobile_composer_edit(oldBytes.baseAddress, oldBytes.count, newBytes.baseAddress, newBytes.count,
                                                        Int32(selection.location), Int32(NSMaxRange(selection)), continuing)
                defer { caper_mobile_ints_free(result) }
                let units = UnsafeBufferPointer(start: result.data.advanced(by: 3), count: result.len - 3).map { UInt16(truncatingIfNeeded: $0) }
                let start = Int(result.data[0]), end = Int(result.data[1])
                return (String(decoding: units, as: UTF16.self), NSRange(location: start, length: end - start), result.data[2])
            }
        }
    }

    /// Displayed-text UTF-16 ranges of quoted and unquoted runs, in order (web's quoteBlocks).
    static func quoteBlocks(_ runs: [FormattedMessageRun]) -> [(range: Range<Int>, quote: Bool)] {
        var blocks: [(range: Range<Int>, quote: Bool)] = []
        var offset = 0
        for run in runs {
            let end = offset + run.text.utf16.count
            if let last = blocks.last, last.quote == run.quote { blocks[blocks.count - 1].range = last.range.lowerBound..<end }
            else { blocks.append((offset..<end, run.quote)) }
            offset = end
        }
        return blocks
    }

    /// Whether a source selection is a valid UTF-16 range of `text`.
    private static func valid(_ selection: NSRange, in text: String) -> Bool {
        selection.location != NSNotFound && selection.location >= 0 && selection.length >= 0
            && selection.length <= text.utf16.count - selection.location
    }

    /// Turns `style` on or off for the selection as web's toolbar does, through
    /// the shared composer (shared/messages/composer.rs `toggle`): the new
    /// draft and its selection, or nil when the selection cannot take that
    /// style (an empty selection, part of a link, part of a word for italic or
    /// underline, or a change that would not survive its own Markdown).
    public static func toggle(_ text: String, selection: NSRange, style: MessageStyle) -> (text: String, selection: NSRange)? {
        guard valid(selection, in: text) else { return nil }
        var source = text
        return source.withUTF8 { bytes -> (text: String, selection: NSRange)? in
            let result = caper_mobile_composer_toggle(bytes.baseAddress, bytes.count, Int32(selection.location),
                                                      Int32(NSMaxRange(selection)), style.rawValue)
            defer { caper_mobile_ints_free(result) }
            guard result.len >= 2 else { return nil }
            let units = UnsafeBufferPointer(start: result.data.advanced(by: 2), count: result.len - 2).map { UInt16(truncatingIfNeeded: $0) }
            let start = Int(result.data[0]), end = Int(result.data[1])
            return (String(decoding: units, as: UTF16.self), NSRange(location: start, length: end - start))
        }
    }

    /// The styles any visible character of the source selection has: the
    /// pressed toolbar buttons (shared/messages/composer.rs `selection_styles`).
    public static func selectionStyles(_ text: String, selection: NSRange) -> MessageStyle {
        guard selection.length > 0, valid(selection, in: text) else { return [] }
        var source = text
        let bits = source.withUTF8 { bytes in
            caper_mobile_selection_styles(bytes.baseAddress, bytes.count, Int32(selection.location), Int32(NSMaxRange(selection)))
        }
        return MessageStyle(rawValue: bits)
    }

    public struct CodeToken: Equatable, Sendable {
        public let text: String
        /// Semantic kind matching `shared/messages/code.rs::TokenKind`.
        public let kind: Int32
    }

    public enum ParsedBlock: Equatable, Sendable {
        case prose(String)
        case code(text: String, language: Int32, detected: Bool)
    }

    /// Display name for a `shared/messages/code.rs::Language` id.
    public static func languageName(_ id: Int32) -> String {
        switch id {
        case 1: return "Rust"
        case 2: return "TypeScript"
        case 3: return "JavaScript"
        case 4: return "Python"
        case 5: return "Swift"
        case 6: return "Kotlin"
        case 7: return "Go"
        case 8: return "C"
        case 9: return "C++"
        case 10: return "Java"
        case 11: return "C#"
        case 12: return "SQL"
        case 13: return "JSON"
        case 14: return "HTML"
        case 15: return "CSS"
        case 16: return "Shell"
        case 17: return "YAML"
        case 18: return "TOML"
        case 19: return "Ruby"
        case 20: return "PHP"
        case 21: return "Diff"
        default: return "Plain text"
        }
    }

    /// Splits a message into alternating prose and fenced code blocks via the shared Rust parser.
    public static func codeBlocks(_ text: String) -> [ParsedBlock] {
        if text.isEmpty { return [] }
        if !text.contains("```") { return [.prose(text)] }
        var source = text
        return source.withUTF8 { bytes in
            let raw = caper_mobile_code_blocks(bytes.baseAddress, bytes.count)
            defer { caper_mobile_ints_free(raw) }
            var blocks: [ParsedBlock] = []
            for offset in stride(from: 0, to: raw.len, by: 6) {
                let values = raw.data.advanced(by: offset)
                let kind = values[0]
                let slice = String(decoding: UnsafeBufferPointer(rebasing: bytes[Int(values[3])..<Int(values[4])]), as: UTF8.self)
                let flags = values[5]
                if kind == 1 {
                    blocks.append(.code(text: slice, language: flags & 0xFF, detected: (flags & 256) != 0))
                } else {
                    blocks.append(.prose(slice))
                }
            }
            return blocks
        }
    }

    /// Syntax-highlights `code` in `language` (`shared/messages/code.rs`) via Rust.
    public static func highlightCode(_ code: String, language: Int32) -> [CodeToken] {
        var source = code
        return source.withUTF8 { bytes in
            let raw = caper_mobile_highlight_code(bytes.baseAddress, bytes.count, language)
            defer { caper_mobile_ints_free(raw) }
            var tokens: [CodeToken] = []
            for offset in stride(from: 0, to: raw.len, by: 5) {
                let values = raw.data.advanced(by: offset)
                let slice = String(decoding: UnsafeBufferPointer(rebasing: bytes[Int(values[2])..<Int(values[3])]), as: UTF8.self)
                tokens.append(CodeToken(text: slice, kind: values[4]))
            }
            return tokens
        }
    }
}
