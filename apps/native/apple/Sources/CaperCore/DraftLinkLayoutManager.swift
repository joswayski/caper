import SwiftUI
#if os(iOS)
import UIKit
#elseif os(macOS)
import AppKit
#endif

#if os(iOS) || os(macOS)
extension NSAttributedString.Key {
    public static let draftLink = NSAttributedString.Key("chat.caper.draftLink")
    /// Spoiler text's rounded fill, a platform colour: #34383B in drafts and
    /// over a hidden spoiler, faint white once revealed.
    public static let spoilerFill = NSAttributedString.Key("chat.caper.spoilerFill")
    /// Quoted text: its lines get a 3pt #34383B bar on the left.
    public static let quoteBar = NSAttributedString.Key("chat.caper.quoteBar")
    /// Inline code pill: a subtle rounded monospace background.
    public static let inlineCodeFill = NSAttributedString.Key("chat.caper.inlineCodeFill")
    /// Fenced code block card: full-width recessed rounded fill + hairline border.
    public static let codeBlockFill = NSAttributedString.Key("chat.caper.codeBlockFill")
}

/// TextKit 1 decoration, not an attachment or a replacement string. Reserve
/// space after the first ASCII URL character with kerning, then draw that
/// character after the icon instead. All UTF-16 offsets, native editing,
/// pasteboard text, accessibility and undo remain owned by the text view.
/// The icon belongs to the first character's selection/hit area, not a new
/// caret stop. A wrapped URL gets one leading icon and a pill on each line.
/// Spoilers get the same kind of rounded fill, and quoted lines a 3pt bar;
/// the AppKit timeline draws sent messages' spoilers and quotes with it too.
public final class DraftLinkLayoutManager: NSLayoutManager {
    static let iconAdvance: CGFloat = 14

    /// Inspects attribute runs once in `range` to skip the per-attribute `enumerateAttribute`
    /// scans completely on plain-text cells (the common case during scrolling).
    private static func backgroundFlags(in storage: NSTextStorage, range: NSRange) -> UInt8 {
        var flags: UInt8 = 0
        guard range.length > 0 else { return 0 }
        storage.enumerateAttributes(in: range, options: []) { attrs, _, stop in
            if attrs[.codeBlockFill] != nil { flags |= 1 }
            if attrs[.quoteBar] != nil { flags |= 2 }
            if attrs[.inlineCodeFill] != nil { flags |= 4 }
            if attrs[.spoilerFill] != nil { flags |= 8 }
            if attrs[.draftLink] != nil { flags |= 16 }
            if flags == 31 { stop.pointee = true }
        }
        return flags
    }

    public override func drawBackground(forGlyphRange glyphsToShow: NSRange, at origin: CGPoint) {
        guard let storage = textStorage, storage.length > 0 else {
            super.drawBackground(forGlyphRange: glyphsToShow, at: origin)
            return
        }
        let visibleChars = NSIntersectionRange(
            characterRange(forGlyphRange: glyphsToShow, actualCharacterRange: nil),
            NSRange(location: 0, length: storage.length)
        )
        guard visibleChars.length > 0 else {
            super.drawBackground(forGlyphRange: glyphsToShow, at: origin)
            return
        }
        let flags = Self.backgroundFlags(in: storage, range: visibleChars)
        guard flags != 0 else {
            super.drawBackground(forGlyphRange: glyphsToShow, at: origin)
            return
        }
        #if os(iOS)
        let context = UIGraphicsGetCurrentContext()
        let color = UIColor(CaperTheme.link)
        let border = UIColor(CaperTheme.border)
        let inlineCodeBg = UIColor(CaperTheme.raised).withAlphaComponent(0.92).cgColor
        let codeBlockBg = (CaperThemeStore.isLightTheme
            ? UIColor(red: 243/255, green: 242/255, blue: 238/255, alpha: 1)
            : UIColor(red: 14/255, green: 14/255, blue: 17/255, alpha: 1)).cgColor
        #else
        let context = NSGraphicsContext.current?.cgContext
        let color = CaperThemeStore.linkColor
        let border = CaperThemeStore.borderColor
        let inlineCodeBg = CaperThemeStore.raisedColor.withAlphaComponent(0.92).cgColor
        let codeBlockBg = (CaperThemeStore.isLightTheme
            ? NSColor(srgbRed: 243/255, green: 242/255, blue: 238/255, alpha: 1)
            : NSColor(srgbRed: 14/255, green: 14/255, blue: 17/255, alpha: 1)).cgColor
        #endif
        if let context {
            context.saveGState()
            if (flags & 1) != 0 {
                // Full-width recessed cards for fenced code blocks.
                storage.enumerateAttribute(.codeBlockFill, in: visibleChars) { value, characters, _ in
                    guard value != nil else { return }
                    let glyphs = NSIntersectionRange(self.glyphRange(forCharacterRange: characters, actualCharacterRange: nil), glyphsToShow)
                    guard glyphs.length > 0 else { return }
                    var union: CGRect?
                    self.enumerateLineFragments(forGlyphRange: glyphs) { line, _, container, _, _ in
                        let full = CGRect(
                            x: origin.x + line.minX + container.lineFragmentPadding,
                            y: origin.y + line.minY,
                            width: max(line.width - container.lineFragmentPadding * 2, 0),
                            height: line.height
                        )
                        union = union.map { $0.union(full) } ?? full
                    }
                    if let rect = union, rect.width > 0, rect.height > 0 {
                        let card = rect.insetBy(dx: 0, dy: -3)
                        let path = CGPath(roundedRect: card, cornerWidth: CaperTheme.Radius.item, cornerHeight: CaperTheme.Radius.item, transform: nil)
                        context.setFillColor(codeBlockBg)
                        context.addPath(path)
                        context.fillPath()
                        context.setStrokeColor(border.cgColor)
                        context.setLineWidth(1)
                        context.addPath(path)
                        context.strokePath()
                    }
                }
            }
            if (flags & 2) != 0 {
                context.setFillColor(border.cgColor)
                storage.enumerateAttribute(.quoteBar, in: visibleChars) { value, characters, _ in
                    guard value != nil else { return }
                    let glyphs = NSIntersectionRange(self.glyphRange(forCharacterRange: characters, actualCharacterRange: nil), glyphsToShow)
                    guard glyphs.length > 0 else { return }
                    // Whole line fragments, so consecutive quoted lines join into one bar.
                    self.enumerateLineFragments(forGlyphRange: glyphs) { line, _, container, _, _ in
                        context.fill(CGRect(x: origin.x + line.minX + container.lineFragmentPadding, y: origin.y + line.minY,
                                            width: 3, height: line.height))
                    }
                }
            }
            if (flags & 4) != 0 {
                self.fillRoundedRuns(.inlineCodeFill, in: storage, range: visibleChars, glyphsToShow: glyphsToShow, at: origin, context: context) { _ in inlineCodeBg }
            }
            if (flags & 8) != 0 {
                self.fillRoundedRuns(.spoilerFill, in: storage, range: visibleChars, glyphsToShow: glyphsToShow, at: origin, context: context) { value in
                    #if os(iOS)
                    return (value as? UIColor)?.cgColor
                    #else
                    return (value as? NSColor)?.cgColor
                    #endif
                }
            }
            if (flags & 16) != 0 {
                let linkFill = color.withAlphaComponent(0.10).cgColor
                self.fillRoundedRuns(.draftLink, in: storage, range: visibleChars, glyphsToShow: glyphsToShow, at: origin, context: context) { _ in linkFill }
            }
            context.restoreGState()
        }
        // Native selection/marked-text and mention backgrounds stay on top.
        super.drawBackground(forGlyphRange: glyphsToShow, at: origin)
    }

    /// A rounded fill behind each line's part of every run carrying `key`,
    /// in the colour `fill` gives for the attribute's value.
    private func fillRoundedRuns(_ key: NSAttributedString.Key, in storage: NSTextStorage, range: NSRange, glyphsToShow: NSRange,
                                 at origin: CGPoint, context: CGContext, fill: (Any) -> CGColor?) {
        storage.enumerateAttribute(key, in: range) { value, characters, _ in
            guard let value, let color = fill(value) else { return }
            context.setFillColor(color)
            let glyphs = self.glyphRange(forCharacterRange: characters, actualCharacterRange: nil)
            let visible = NSIntersectionRange(glyphs, glyphsToShow)
            guard visible.length > 0 else { return }
            self.enumerateLineFragments(forGlyphRange: visible) { line, used, _, lineGlyphs, _ in
                let fragment = NSIntersectionRange(glyphs, lineGlyphs)
                // Both ink bounds and enclosing rectangles can retain the
                // previous line's pen x after a hidden delimiter at a wrap.
                // Use the actual glyph positions, skipping null delimiters
                // at either edge, and the used line end for a wrapped tail.
                guard let first = (fragment.location..<NSMaxRange(fragment)).first(where: {
                    !self.propertyForGlyph(at: $0).contains(.null)
                }) else { return }
                let left = line.minX + self.location(forGlyphAt: first).x
                let next = (NSMaxRange(fragment)..<NSMaxRange(lineGlyphs)).first {
                    !self.propertyForGlyph(at: $0).contains(.null)
                }
                let right = next.map { line.minX + self.location(forGlyphAt: $0).x } ?? used.maxX
                guard right > left else { return }
                let rect = CGRect(x: origin.x + left, y: origin.y + used.minY,
                                  width: right - left, height: used.height).insetBy(dx: -2, dy: -1)
                context.addPath(CGPath(roundedRect: rect, cornerWidth: CaperTheme.Radius.small, cornerHeight: CaperTheme.Radius.small, transform: nil))
                context.fillPath()
            }
        }
    }

    #if os(macOS)
    /// The link run under the pointer (a character range) and the colour its
    /// text takes, as web's `.chat-link:hover`. Text views set both while the
    /// pointer moves; a range no longer covering a link draws nothing special.
    public var hoveredLink: NSRange?
    public var hoveredLinkColor: NSColor?
    private var drawingHoveredLink = false

    /// New text (a reused row, an edit) may put other characters under the
    /// old range; the next pointer move finds the link again.
    public override func processEditing(for textStorage: NSTextStorage, edited editMask: NSTextStorageEditActions, range newCharRange: NSRange,
                                        changeInLength delta: Int, invalidatedRange invalidatedCharRange: NSRange) {
        hoveredLink = nil
        super.processEditing(for: textStorage, edited: editMask, range: newCharRange, changeInLength: delta, invalidatedRange: invalidatedCharRange)
    }

    private var hoveredGlyphs: NSRange? {
        guard let range = hoveredLink, hoveredLinkColor != nil, let storage = textStorage,
              range.length > 0, NSMaxRange(range) <= storage.length,
              storage.attribute(.link, at: range.location, effectiveRange: nil) != nil else { return nil }
        return glyphRange(forCharacterRange: range, actualCharacterRange: nil)
    }

    /// The text view applies `linkTextAttributes` as temporary attributes, so
    /// a second temporary colour has no defined winner. The hovered run is
    /// drawn in its own pass instead, and recoloured at the final primitive.
    public override func showCGGlyphs(_ glyphs: UnsafePointer<CGGlyph>, positions: UnsafePointer<CGPoint>, count glyphCount: Int,
                                      font: NSFont, textMatrix: CGAffineTransform, attributes: [NSAttributedString.Key: Any] = [:],
                                      in context: CGContext) {
        guard drawingHoveredLink, let color = hoveredLinkColor else {
            super.showCGGlyphs(glyphs, positions: positions, count: glyphCount, font: font, textMatrix: textMatrix, attributes: attributes, in: context)
            return
        }
        var hovered = attributes; hovered[.foregroundColor] = color
        context.setFillColor(color.cgColor)
        super.showCGGlyphs(glyphs, positions: positions, count: glyphCount, font: font, textMatrix: textMatrix, attributes: hovered, in: context)
    }
    #endif

    public override func drawGlyphs(forGlyphRange glyphsToShow: NSRange, at origin: CGPoint) {
        #if os(macOS)
        if let hovered = hoveredGlyphs, case let shown = NSIntersectionRange(hovered, glyphsToShow), shown.length > 0 {
            if shown.location > glyphsToShow.location {
                drawDecoratedGlyphs(NSRange(location: glyphsToShow.location, length: shown.location - glyphsToShow.location), at: origin)
            }
            drawingHoveredLink = true
            drawDecoratedGlyphs(shown, at: origin)
            drawingHoveredLink = false
            if NSMaxRange(shown) < NSMaxRange(glyphsToShow) {
                drawDecoratedGlyphs(NSRange(location: NSMaxRange(shown), length: NSMaxRange(glyphsToShow) - NSMaxRange(shown)), at: origin)
            }
            return
        }
        #endif
        drawDecoratedGlyphs(glyphsToShow, at: origin)
    }

    private func drawDecoratedGlyphs(_ glyphsToShow: NSRange, at origin: CGPoint) {
        guard let storage = textStorage, storage.length > 0 else {
            super.drawGlyphs(forGlyphRange: glyphsToShow, at: origin)
            return
        }
        let visibleChars = NSIntersectionRange(
            characterRange(forGlyphRange: glyphsToShow, actualCharacterRange: nil),
            NSRange(location: 0, length: storage.length)
        )
        guard visibleChars.length > 0 else {
            super.drawGlyphs(forGlyphRange: glyphsToShow, at: origin)
            return
        }
        var hasDraftLink = false
        var hasHiddenSpoiler = false
        storage.enumerateAttributes(in: visibleChars, options: []) { attrs, _, stop in
            if attrs[.draftLink] != nil { hasDraftLink = true }
            if attrs[NativePresentation.hiddenSpoilerAttribute] != nil { hasHiddenSpoiler = true }
            if hasDraftLink && hasHiddenSpoiler { stop.pointee = true }
        }
        guard hasDraftLink || hasHiddenSpoiler else {
            super.drawGlyphs(forGlyphRange: glyphsToShow, at: origin)
            return
        }
        var starts: [Int] = []
        if hasDraftLink {
            storage.enumerateAttribute(.draftLink, in: visibleChars) { value, range, _ in
                // Marked-text input can split a decorated run while highlighting
                // is deliberately paused. Only the character with reserved width
                // owns an icon; never shift a suffix's first glyph over its neighbour.
                guard value != nil,
                      (storage.attribute(.kern, at: range.location, effectiveRange: nil) as? NSNumber)?.doubleValue == Double(Self.iconAdvance) else { return }
                let glyph = self.glyphIndexForCharacter(at: range.location)
                if NSLocationInRange(glyph, glyphsToShow) { starts.append(glyph) }
            }
        }
        var cursor = glyphsToShow.location
        for glyph in starts {
            if glyph > cursor {
                super.drawGlyphs(forGlyphRange: NSRange(location: cursor, length: glyph - cursor), at: origin)
            }
            super.drawGlyphs(forGlyphRange: NSRange(location: glyph, length: 1),
                             at: CGPoint(x: origin.x + Self.iconAdvance, y: origin.y))
            // The glyph's position is relative to its line fragment, including
            // after zero-advance Markdown glyphs. Ink bounds are not an anchor.
            let line = lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
            let used = lineFragmentUsedRect(forGlyphAt: glyph, effectiveRange: nil)
            let position = location(forGlyphAt: glyph)
            drawChain(in: CGRect(x: origin.x + line.minX + position.x + 1,
                                 y: origin.y + used.midY - 5, width: 10, height: 10))
            cursor = glyph + 1
        }
        if cursor < NSMaxRange(glyphsToShow) {
            super.drawGlyphs(forGlyphRange: NSRange(location: cursor, length: NSMaxRange(glyphsToShow) - cursor), at: origin)
        }
        guard hasHiddenSpoiler else { return }
        // A hidden spoiler's fill goes over its glyphs too: colour emoji
        // ignore the clear text colour.
        #if os(iOS)
        let context = UIGraphicsGetCurrentContext()
        let cover = UIColor(CaperTheme.border).cgColor
        #else
        let context = NSGraphicsContext.current?.cgContext
        let cover = CaperThemeStore.borderColor.cgColor
        #endif
        if let context {
            context.saveGState()
            fillRoundedRuns(NativePresentation.hiddenSpoilerAttribute, in: storage, range: visibleChars, glyphsToShow: glyphsToShow, at: origin, context: context) { _ in cover }
            context.restoreGState()
        }
    }

    private func drawChain(in rect: CGRect) {
        #if os(iOS)
        UIImage(systemName: "link")?.withTintColor(UIColor(CaperTheme.link), renderingMode: .alwaysOriginal).draw(in: rect)
        #else
        let image = NSImage(systemSymbolName: "link", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(paletteColors: [CaperThemeStore.linkColor]))
        image?.draw(in: rect, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
        #endif
    }
}

#if os(macOS)
extension NSTextView {
    /// The whole link run under `point` (in view coordinates), with its value,
    /// or nil off a link's glyphs or inside a hidden spoiler.
    public func caperLink(at point: NSPoint) -> (range: NSRange, value: Any)? {
        guard let layoutManager, let textContainer, let storage = textStorage, storage.length > 0 else { return nil }
        let local = NSPoint(x: point.x - textContainerOrigin.x, y: point.y - textContainerOrigin.y)
        let glyph = layoutManager.glyphIndex(for: local, in: textContainer)
        guard glyph < layoutManager.numberOfGlyphs,
              layoutManager.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: textContainer).contains(local) else { return nil }
        let index = layoutManager.characterIndexForGlyph(at: glyph)
        guard index < storage.length,
              storage.attribute(NativePresentation.hiddenSpoilerAttribute, at: index, effectiveRange: nil) == nil else { return nil }
        var range = NSRange(location: NSNotFound, length: 0)
        guard let value = storage.attribute(.link, at: index, longestEffectiveRange: &range,
                                            in: NSRange(location: 0, length: storage.length)) else { return nil }
        return (range, value)
    }

    /// Draws the link run `range` (nil: none) in the theme's link-hover colour.
    public func setHoveredLink(_ range: NSRange?) {
        guard let layout = layoutManager as? DraftLinkLayoutManager, layout.hoveredLink != range else { return }
        layout.hoveredLink = range; layout.hoveredLinkColor = CaperThemeStore.linkHoverColor
        needsDisplay = true
    }
}
#endif
#endif
