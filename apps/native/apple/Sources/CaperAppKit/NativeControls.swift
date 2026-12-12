import AppKit
import CaperCore
import Observation

/// Each region observes only the model properties read by its update closure.
/// Composer edits must not invalidate the timeline or navigation views.
@MainActor final class NativeObservation {
    private var track: (() -> Void)?
    private var scheduled = false
    private var generation: UInt64 = 0

    func start(_ update: @escaping () -> Void) {
        start(reading: update, update: { _ in })
    }

    /// Read before rendering child controllers so their model reads do not
    /// accidentally subscribe the root controller to every child region.
    func start<Value>(reading: @escaping () -> Value, update: @escaping (Value) -> Void) {
        generation &+= 1
        scheduled = false
        let token = generation
        track = { [weak self] in
            guard let self, self.generation == token else { return }
            let value = withObservationTracking(reading) { [weak self] in
                Task { @MainActor [weak self] in self?.schedule(token: token) }
            }
            guard self.generation == token else { return }
            update(value)
        }
        track?()
    }

    func stop() {
        generation &+= 1
        scheduled = false
        track = nil
    }

    private func schedule(token: UInt64) {
        guard generation == token, !scheduled else { return }
        scheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self, self.generation == token else { return }
            self.scheduled = false
            self.track?()
        }
    }
}

class NativeView: NSView {
    override var isFlipped: Bool { true }
    private var backgroundColorProvider: () -> NSColor

    init(_ color: @autoclosure @escaping () -> NSColor = .clear) {
        self.backgroundColorProvider = color
        super.init(frame: .zero)
        wantsLayer = true
        layer?.backgroundColor = backgroundColorProvider().cgColor
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleThemeDidChange),
            name: CaperThemeStore.didChangeNotification,
            object: nil
        )
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    @objc private func handleThemeDidChange() {
        applyTheme()
    }

    func applyTheme() {
        layer?.backgroundColor = backgroundColorProvider().cgColor
        needsDisplay = true
    }

    // MARK: Hover

    /// Views that wash or reveal controls under the pointer set this, then
    /// read `isHovered` and override `hoverChanged()`.
    var tracksHover = false
    private(set) var isHovered = false
    private var hoverArea: NSTrackingArea?
    func hoverChanged() {}

    private func setHovered(_ hovered: Bool) {
        guard isHovered != hovered else { return }
        isHovered = hovered
        HoverSync.noteHover(self, hovered)
        hoverChanged()
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        guard tracksHover else { return }
        if let hoverArea { removeTrackingArea(hoverArea) }
        let area = NSTrackingArea(rect: .zero, options: [.inVisibleRect, .mouseEnteredAndExited, .activeInKeyWindow], owner: self, userInfo: nil)
        addTrackingArea(area); hoverArea = area
        syncHover()
    }
    override func mouseEntered(with event: NSEvent) { if tracksHover { setHovered(true) } else { super.mouseEntered(with: event) } }
    override func mouseExited(with event: NSEvent) { if tracksHover { setHovered(false) } else { super.mouseExited(with: event) } }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { setHovered(false) }
    }
}

extension NativeView: HoverSyncing {
    func syncHover() { if tracksHover { setHovered(window?.isKeyWindow == true && pointerIsOver) } }
}

@MainActor enum NativeStyle {
    static var blackout: NSColor { CaperThemeStore.frameColor }
    static var surface: NSColor { CaperThemeStore.baseColor }
    static var sidebar: NSColor { CaperThemeStore.sidebarColor }
    static var sidebarRaised: NSColor { CaperThemeStore.sidebarRaisedColor }
    static var conversation: NSColor { CaperThemeStore.conversationColor }
    static var raised: NSColor { CaperThemeStore.raisedColor }
    static var composer: NSColor { CaperThemeStore.composerColor }
    static var text: NSColor { CaperThemeStore.textColor }
    static var message: NSColor { CaperThemeStore.messageColor }
    static var muted: NSColor { CaperThemeStore.mutedColor }
    static var link: NSColor { CaperThemeStore.linkColor }
    static var border: NSColor { CaperThemeStore.borderColor }
    static var accent: NSColor { CaperThemeStore.accentColor }
    static var accentBright: NSColor { CaperThemeStore.accentBrightColor }
    static var action: NSColor { CaperThemeStore.actionColor }
    static var actionHover: NSColor { CaperThemeStore.actionHoverColor }
    static var onAction: NSColor { CaperThemeStore.onActionColor }
    static var green: NSColor { CaperThemeStore.caperColor }
    static var voiceSessionGreen: NSColor { CaperThemeStore.voiceSessionGreenColor }
    static var pinGold: NSColor { CaperThemeStore.pinGoldColor }
    static var error: NSColor { CaperThemeStore.errorColor }
    static var voiceOff: NSColor { CaperThemeStore.voiceOffColor }
    static var hoverWash: NSColor { CaperThemeStore.hoverWashColor }
    static var surfaceRim: NSColor { CaperThemeStore.surfaceRimColor }
    static var composerBorder: NSColor { CaperThemeStore.composerBorderColor }
    static var composerTopShine: NSColor { CaperThemeStore.composerTopShineColor }
    static var composerTopSheen: NSColor { CaperThemeStore.composerTopSheenColor }
    static var composerBottomShade: NSColor { CaperThemeStore.composerBottomShadeColor }
    static var composerFocusBorder: NSColor { CaperThemeStore.composerFocusBorderColor }
    static var composerOuterBg: NSColor { CaperThemeStore.composerOuterBgColor }
    static var composerOuterDepth: NSColor { CaperThemeStore.composerOuterDepthColor }
    static var composerOuterBorder: NSColor { CaperThemeStore.composerOuterBorderColor }
    /// A subtle olive (caper green mixed into the border) that replaces a panel's
    /// divider while its resize handle is dragged or keyboard-focused.
    static var resizeHighlight: NSColor { CaperThemeStore.resizeHighlightColor }
    static func font(_ size: CGFloat, bold: Bool = false) -> NSFont {
        NSFont(name: bold ? "Figtree-Bold" : "Figtree-Regular", size: size) ?? .systemFont(ofSize: size)
    }
    static func label(_ text: String, size: CGFloat = 14, bold: Bool = false) -> NSTextField {
        let label = NSTextField(labelWithString: text)
        label.font = font(size, bold: bold)
        label.textColor = self.text
        label.lineBreakMode = .byTruncatingTail
        return label
    }
}

/// Sculpted floating 3D capsule matching web's composer and account panel:
/// soft outer drop shadow, 20pt continuous surface fill, overhead top sheen,
/// curved 1pt inner top specular highlight, and subtle bottom inner shade.
final class AppKitElevatedCapsule: NativeView {
    /// Clipped inner container (`masksToBounds = true`, 20pt continuous corners)
    /// for child views such as the attached voice drawer.
    let contentView = NativeView()
    private let sheen = CAGradientLayer()
    private let topRim = CAGradientLayer()
    private let topRimMask = CAShapeLayer()
    private let bottomShade = CAGradientLayer()
    private let bottomShadeMask = CAShapeLayer()
    private let fillProvider: () -> NSColor
    private let passthrough: Bool

    init(fill: @autoclosure @escaping () -> NSColor = NativeStyle.composer, passthrough: Bool = false) {
        self.fillProvider = fill
        self.passthrough = passthrough
        super.init(.clear)
        layer?.masksToBounds = false
        contentView.wantsLayer = true
        contentView.layer?.cornerRadius = CaperTheme.Radius.composer
        contentView.layer?.cornerCurve = .continuous
        contentView.layer?.masksToBounds = true
        addSubview(contentView)

        // Flipped NativeView: (0.5, 0) is top and (0.5, 1) is bottom.
        sheen.startPoint = CGPoint(x: 0.5, y: 0)
        sheen.endPoint = CGPoint(x: 0.5, y: 1)
        sheen.locations = [0, 0.30]
        sheen.zPosition = 10
        contentView.layer?.addSublayer(sheen)

        topRim.startPoint = CGPoint(x: 0.5, y: 0)
        topRim.endPoint = CGPoint(x: 0.5, y: 1)
        topRim.locations = [0, 0.24]
        topRim.zPosition = 11
        topRimMask.fillColor = nil
        topRimMask.strokeColor = NSColor.black.cgColor
        topRimMask.lineWidth = 1
        topRim.mask = topRimMask
        contentView.layer?.addSublayer(topRim)

        bottomShade.startPoint = CGPoint(x: 0.5, y: 1)
        bottomShade.endPoint = CGPoint(x: 0.5, y: 0)
        bottomShade.locations = [0, 0.22]
        bottomShade.zPosition = 11
        bottomShadeMask.fillColor = nil
        bottomShadeMask.strokeColor = NSColor.black.cgColor
        bottomShadeMask.lineWidth = 1
        bottomShade.mask = bottomShadeMask
        contentView.layer?.addSublayer(bottomShade)

        if passthrough { setAccessibilityElement(false) }
        applyTheme()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func hitTest(_ point: NSPoint) -> NSView? {
        passthrough ? nil : super.hitTest(point)
    }

    func setBorder(width: CGFloat, color: NSColor?) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        contentView.layer?.borderWidth = width
        contentView.layer?.borderColor = color?.cgColor
        CATransaction.commit()
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        syncGeometry()
    }

    override func layout() {
        super.layout()
        syncGeometry()
    }

    private func syncGeometry() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        contentView.frame = bounds
        sheen.frame = bounds
        topRim.frame = bounds
        topRimMask.frame = bounds
        bottomShade.frame = bounds
        bottomShadeMask.frame = bounds
        let inset = bounds.insetBy(dx: 0.5, dy: 0.5)
        if inset.width > 0, inset.height > 0 {
            let radius = min(CaperTheme.Radius.composer - 0.5, inset.width / 2, inset.height / 2)
            let path = CGPath(roundedRect: inset, cornerWidth: radius, cornerHeight: radius, transform: nil)
            topRimMask.path = path
            bottomShadeMask.path = path
        } else {
            topRimMask.path = nil
            bottomShadeMask.path = nil
        }
        CATransaction.commit()
    }

    override func applyTheme() {
        super.applyTheme()
        let light = CaperThemeStore.isLightTheme
        let lift = NSShadow()
        lift.shadowColor = light
            ? NSColor(srgbRed: 15 / 255, green: 23 / 255, blue: 42 / 255, alpha: 0.08)
            : NSColor.black.withAlphaComponent(0.36)
        lift.shadowBlurRadius = light ? 8 : 10
        lift.shadowOffset = NSSize(width: 0, height: -2)
        shadow = lift

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        contentView.layer?.backgroundColor = fillProvider().cgColor
        let topSheen = NativeStyle.composerTopSheen
        sheen.colors = [topSheen.cgColor, topSheen.withAlphaComponent(0).cgColor]
        let topShine = NativeStyle.composerTopShine
        topRim.colors = [topShine.cgColor, topShine.withAlphaComponent(0).cgColor]
        let shade = NativeStyle.composerBottomShade
        bottomShade.colors = [shade.cgColor, shade.withAlphaComponent(0).cgColor]
        CATransaction.commit()
    }
}

/// Draws the title and image `leading`/`trailing` points inside the bounds, so
/// a hover wash pads its content instead of touching it.
private final class NativeButtonCell: NSButtonCell {
    var leading: CGFloat = 0
    var trailing: CGFloat = 0
    override func drawInterior(withFrame cellFrame: NSRect, in controlView: NSView) {
        var frame = cellFrame
        frame.origin.x += leading
        frame.size.width = max(0, frame.width - leading - trailing)
        super.drawInterior(withFrame: frame, in: controlView)
    }
    override var cellSize: NSSize {
        var size = super.cellSize
        size.width += leading + trailing
        return size
    }
    /// A button with an icon-motion glyph draws its image in that layer
    /// instead, at the frame the cell would have used.
    override func drawImage(_ image: NSImage, withFrame frame: NSRect, in controlView: NSView) {
        if let button = controlView as? NativeButton, button.drawGlyph(image, in: frame) { return }
        super.drawImage(image, withFrame: frame, in: controlView)
    }
}

final class NativeButton: NSButton, HoverSyncing {
    override class var cellClass: AnyClass? { get { NativeButtonCell.self } set {} }
    /// Room between the hover wash's edges and the title or image. Give a
    /// left-aligned title one, so the wash pads it as web's button padding
    /// does; `trailing` defaults to the same room.
    func contentInset(_ leading: CGFloat, trailing: CGFloat? = nil) {
        guard let cell = cell as? NativeButtonCell, cell.leading != leading || cell.trailing != trailing ?? leading else { return }
        cell.leading = leading; cell.trailing = trailing ?? leading
        invalidateIntrinsicContentSize(); needsDisplay = true
    }
    private let actionHandler: () -> Void
    private let isPrimary: Bool
    private var themeObserver: NSObjectProtocol?
    var focusChanged: ((Bool) -> Void)?
    var hoverChanged: ((Bool) -> Void)?
    /// Shows its own menu on a right-click, built when it opens, instead of `menu`.
    var contextMenu: (() -> Void)?
    enum DragPhase { case began, moved, ended }
    /// Drags the button vertically (space rail tiles): a press that travels
    /// more than 5 points calls `.began` with the press, `.moved` for each
    /// pointer move and `.ended` on release. Such a press doesn't click.
    var verticalDrag: ((DragPhase, NSEvent) -> Void)?
    /// Option+Up (-1) and Option+Down (+1) while focused, as dragging does.
    var optionArrow: ((Int) -> Void)?
    /// Set false only for buttons with a custom subview hover treatment (like space rail tiles).
    var showsDefaultHover = true {
        didSet { needsLayout = true }
    }
    /// Muted icons and badges brighten to primary text on hover, as web's composer tools.
    var mutesAtRest = false {
        didSet { if mutesAtRest != oldValue { needsLayout = true } }
    }
    var profileFeedback = false {
        didSet {
            guard profileFeedback != oldValue else { return }
            focusRingType = profileFeedback ? .none : .default
            needsLayout = true
        }
    }
    private var tracking: NSTrackingArea?
    private var hovered = false
    /// The hover state `layout` last drew, so only a hover change fades.
    private var washHovered = false
    private var pressing = false
    private let hoverWash = CALayer()
    /// Caper's tooltip (AppKitTooltip) in place of the system one.
    private var tip: String?
    override var toolTip: String? {
        get { tip }
        set { tip = newValue; if hovered { AppKitTooltip.update(self, text: newValue) } }
    }
    /// The glyph, in its own layer so only it moves (IconMotion).
    private var glyph: CALayer?
    private var glyphMotion: IconMotionPlayer?
    private var glyphImage: NSImage?
    private var glyphTint: NSColor?
    /// Gives the icon its IconMotion: hover poses it, a press squashes it.
    func setIconMotion(_ kind: IconMotion?) {
        glyphMotion?.reset(); glyph?.removeFromSuperlayer(); glyph = nil; glyphMotion = nil; glyphImage = nil
        if let kind, let layer {
            let glyph = CALayer()
            glyph.contentsGravity = .center
            layer.addSublayer(glyph)
            self.glyph = glyph
            glyphMotion = IconMotionPlayer(kind, layer: glyph, flipped: isFlipped)
        }
        needsDisplay = true
    }
    /// The toggled glyph (mute, deafen) settles from a squash.
    func squashGlyph() { glyphMotion?.squash() }
    fileprivate func drawGlyph(_ image: NSImage, in frame: NSRect) -> Bool {
        guard let glyph, let motion = glyphMotion else { return false }
        let tint = contentTintColor ?? NativeStyle.text
        CATransaction.begin(); CATransaction.setDisableActions(true)
        if glyphImage !== image || glyphTint != tint {
            // A new tint on the same glyph (muted to text on hover) cross-fades.
            if glyphImage === image, window != nil { IconMotion.fadeHover(glyph, "contents") }
            glyphImage = image; glyphTint = tint
            glyph.contents = NSImage(size: image.size, flipped: false) { rect in
                image.draw(in: rect)
                tint.set(); rect.fill(using: .sourceAtop)
                return true
            }
        }
        glyph.contentsScale = window?.backingScaleFactor ?? 2
        // The bell swings from its top; everything else turns about its centre.
        let top = min(0.5, 2 / max(1, image.size.height))
        glyph.anchorPoint = CGPoint(x: 0.5, y: motion.kind.pivotsFromTop ? (isFlipped ? top : 1 - top) : 0.5)
        // AppKit hands an imageOnly cell a squat frame (10pt tall for every
        // glyph); only its centre is right, so the glyph keeps its own size.
        glyph.frame = NSRect(x: frame.midX - image.size.width / 2, y: frame.midY - image.size.height / 2,
                             width: image.size.width, height: image.size.height)
        CATransaction.commit()
        return true
    }
    /// One part of a joined device + options control (web's voice-action-group):
    /// flush with `splitPartner`, `item` outer corners and a square shared
    /// edge. The hovered part takes the hover fill and its partner a lighter
    /// one; `splitAlert` (muted, deafened) keeps a red wash under both.
    weak var splitPartner: NativeButton? { didSet { needsLayout = true } }
    var splitLeading = true { didSet { needsLayout = true } }
    var splitAlert = false { didSet { if splitAlert != oldValue { needsLayout = true } } }
    private var splitFill: NSColor {
        let base = splitAlert ? NativeStyle.voiceOff : NativeStyle.text
        guard isEnabled else { return .clear }
        if pressing { return base.withAlphaComponent(splitAlert ? 0.22 : 0.12) }
        if hovered || window?.firstResponder === self { return base.withAlphaComponent(splitAlert ? 0.16 : 0.08) }
        if let partner = splitPartner, partner.isEnabled, partner.hovered || partner.pressing { return base.withAlphaComponent(splitAlert ? 0.07 : 0.04) }
        return .clear
    }
    init(_ title: String, primary: Bool = false, action: @escaping () -> Void) {
        actionHandler = action
        isPrimary = primary
        super.init(frame: .zero)
        self.title = title
        target = self; self.action = #selector(pressed)
        bezelStyle = .rounded
        isBordered = false
        font = NativeStyle.font(14, bold: primary)
        wantsLayer = true
        layer?.cornerRadius = primary ? 16 : CaperTheme.Radius.control
        hoverWash.cornerRadius = primary ? 16 : CaperTheme.Radius.control
        hoverWash.isHidden = true
        layer?.addSublayer(hoverWash)
        applyThemeColors()
        setAccessibilityLabel(title)
        themeObserver = NotificationCenter.default.addObserver(
            forName: CaperThemeStore.didChangeNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.applyThemeColors(); self?.needsLayout = true }
        }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit {
        if let themeObserver { NotificationCenter.default.removeObserver(themeObserver) }
    }

    private func applyThemeColors() {
        if isPrimary {
            layer?.backgroundColor = (hovered ? NativeStyle.actionHover : NativeStyle.action).cgColor
            contentTintColor = NativeStyle.onAction
            layer?.borderWidth = 1
            layer?.borderColor = (CaperThemeStore.shared.active.isLight
                ? NSColor.black.withAlphaComponent(0.24)
                : NSColor.white.withAlphaComponent(0.55)).cgColor
        } else if mutesAtRest {
            contentTintColor = (hovered && isEnabled) ? NativeStyle.text : NativeStyle.muted
        } else if imagePosition != .imageOnly && layer?.backgroundColor != NSColor.clear.cgColor {
            layer?.backgroundColor = NativeStyle.composer.cgColor
            contentTintColor = NativeStyle.text
        } else if contentTintColor == nil {
            contentTintColor = NativeStyle.text
        }
    }

    @objc private func pressed() { actionHandler() }
    var showsHandCursor = true {
        didSet { if showsHandCursor != oldValue { window?.invalidateCursorRects(for: self) } }
    }
    override var isEnabled: Bool {
        didSet {
            guard isEnabled != oldValue else { return }
            alphaValue = isEnabled ? 1 : 0.45; needsLayout = true; window?.invalidateCursorRects(for: self)
        }
    }
    /// The fill is the bounds. NSButton otherwise reports its bezel's alignment
    /// rect, which makes a 24-point icon 31 points tall and over its neighbours.
    override var alignmentRectInsets: NSEdgeInsets { NSEdgeInsetsZero }
    override func accessibilityFrame() -> NSRect {
        guard window != nil else { return super.accessibilityFrame() }
        return NSAccessibility.screenRect(fromView: self, rect: bounds)
    }

    /// A Tab stop, as web's buttons, whatever the Full Keyboard Access
    /// setting; a click still leaves focus where it was (the composer).
    override var acceptsFirstResponder: Bool { isEnabled && KeyboardTabOrder.keyboardFocusAllowed }
    override var canBecomeKeyView: Bool { acceptsFirstResponder && !isHiddenOrHasHiddenAncestor && window != nil }
    override func keyDown(with event: NSEvent) {
        if let optionArrow, event.modifierFlags.contains(.option), event.keyCode == 126 || event.keyCode == 125 {
            optionArrow(event.keyCode == 126 ? -1 : 1); return
        }
        guard event.keyCode == 48 else { super.keyDown(with: event); return }
        KeyboardTabOrder.step(in: window, forward: !event.modifierFlags.contains(.shift), from: self)
    }

    /// With `verticalDrag`, the press is tracked here: a release without
    /// travel clicks, as NSButton would; a drag never does.
    override func mouseDown(with event: NSEvent) {
        AppKitTooltip.hide()
        guard let verticalDrag, isEnabled, let window, !event.modifierFlags.contains(.control) else {
            // NSButton tracks the press here until release.
            setPressing(isEnabled); super.mouseDown(with: event); setPressing(false); return
        }
        let start = event.locationInWindow.y
        var dragging = false
        while let next = window.nextEvent(matching: [.leftMouseDragged, .leftMouseUp]) {
            if next.type == .leftMouseUp {
                if dragging { verticalDrag(.ended, next) }
                else if bounds.contains(convert(next.locationInWindow, from: nil)) { _ = sendAction(action, to: target) }
                return
            }
            if !dragging {
                guard abs(next.locationInWindow.y - start) > 5 else { continue }
                dragging = true
                verticalDrag(.began, event)
            }
            verticalDrag(.moved, next)
        }
    }

    private func setPressing(_ on: Bool) {
        guard pressing != on else { return }
        pressing = on; needsLayout = true; splitPartner?.needsLayout = true
        glyphMotion?.press(on)
    }

    override func becomeFirstResponder() -> Bool {
        let accepted = super.becomeFirstResponder()
        if accepted { needsLayout = true; focusChanged?(true) }
        return accepted
    }
    override func resignFirstResponder() -> Bool {
        let accepted = super.resignFirstResponder()
        if accepted { needsLayout = true; focusChanged?(false) }
        return accepted
    }

    override func layout() {
        super.layout()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        let focused = window?.firstResponder === self
        let radius = isPrimary ? min(bounds.height / 2, 18) : (layer?.cornerRadius ?? CaperTheme.Radius.control)
        if isPrimary { layer?.cornerRadius = radius }
        hoverWash.cornerRadius = radius
        hoverWash.frame = bounds
        // Hover fades the wash and a primary fill in and out, as web's
        // --motion-hover; focus and resizing stay instant.
        if hovered != washHovered {
            washHovered = hovered
            if window != nil, splitPartner == nil {
                IconMotion.fadeHover(hoverWash, "backgroundColor")
                IconMotion.fadeHover(hoverWash, "borderWidth")
                if isPrimary, let layer { IconMotion.fadeHover(layer, "backgroundColor") }
            }
        }
        if isPrimary {
            layer?.backgroundColor = (hovered && isEnabled ? NativeStyle.actionHover : NativeStyle.action).cgColor
            hoverWash.backgroundColor = NSColor.clear.cgColor
        } else {
            if splitPartner == nil { hoverWash.backgroundColor = (hovered && showsDefaultHover ? NativeStyle.hoverWash : .clear).cgColor }
            if mutesAtRest {
                contentTintColor = (hovered && isEnabled) ? NativeStyle.text : NativeStyle.muted
            }
        }
        hoverWash.borderColor = (focused ? NativeStyle.accentBright : NativeStyle.border).cgColor
        hoverWash.borderWidth = focused ? 2 : (hovered && showsDefaultHover && !isPrimary && bounds.height >= 24 ? 0.5 : 0)
        // Clear and borderless at rest, so it can fade out rather than vanish.
        hoverWash.isHidden = !isEnabled
        if splitPartner != nil { layoutSplit(focused: focused) }
        CATransaction.commit()
    }

    private func layoutSplit(focused: Bool) {
        let corners: CACornerMask = splitLeading ? [.layerMinXMinYCorner, .layerMinXMaxYCorner] : [.layerMaxXMinYCorner, .layerMaxXMaxYCorner]
        for part in [layer, hoverWash].compactMap({ $0 }) { part.cornerRadius = CaperTheme.Radius.item; part.maskedCorners = corners }
        layer?.backgroundColor = (splitAlert ? NativeStyle.voiceOff.withAlphaComponent(0.14) : .clear).cgColor
        contentTintColor = splitAlert ? NativeStyle.voiceOff : hovered && isEnabled ? NativeStyle.text : NativeStyle.muted
        hoverWash.isHidden = !isEnabled
        hoverWash.borderColor = NativeStyle.accentBright.cgColor
        // Keyboard focus rings only the focused part.
        hoverWash.borderWidth = focused ? 2 : 0
        let fill = splitFill.cgColor
        guard hoverWash.backgroundColor != fill else { return }
        // The fills fade over --motion-hover rather than jumping.
        if window != nil { IconMotion.fadeHover(hoverWash, "backgroundColor") }
        hoverWash.backgroundColor = fill
    }

    /// Hover moved on or off: the wash, the partner's lighter fill, the
    /// glyph's pose and the tooltip follow it.
    private func hoverDidChange() {
        needsLayout = true; hoverChanged?(hovered)
        splitPartner?.needsLayout = true
        glyphMotion?.hover(hovered && isEnabled)
        AppKitTooltip.hover(self, text: tip, entered: hovered)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let tracking = NSTrackingArea(rect: .zero, options: [.inVisibleRect, .mouseEnteredAndExited, .activeInKeyWindow], owner: self, userInfo: nil)
        self.tracking = tracking; addTrackingArea(tracking)
        syncHover()
    }
    func syncHover() {
        let next = window?.isKeyWindow == true && pointerIsOver
        guard hovered != next else { return }
        hovered = next; HoverSync.noteHover(self, next); hoverDidChange()
    }
    override func mouseEntered(with event: NSEvent) { hovered = true; HoverSync.noteHover(self, true); hoverDidChange() }
    override func mouseExited(with event: NSEvent) { hovered = false; HoverSync.noteHover(self, false); hoverDidChange() }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { hovered = false; HoverSync.noteHover(self, false); hoverDidChange() }
    }
    /// A right-click shows the button's `menu` as a Caper menu, not NSMenu's,
    /// and stops there rather than reaching the row or message behind it.
    override func rightMouseDown(with event: NSEvent) {
        if let contextMenu { contextMenu(); return }
        guard let menu else { super.rightMouseDown(with: event); return }
        CaperMenu.show(menu, at: convert(event.locationInWindow, from: nil), in: self)
    }
    /// Every enabled button shows the hand, as web's buttons do.
    override func resetCursorRects() {
        super.resetCursorRects()
        if isEnabled && showsHandCursor { addCursorRect(bounds, cursor: .pointingHand) }
    }

    static func icon(_ label: String, symbol: String, action: @escaping () -> Void) -> NativeButton {
        let button = NativeButton(label, action: action)
        button.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
        button.imagePosition = .imageOnly
        button.layer?.backgroundColor = NSColor.clear.cgColor
        button.mutesAtRest = true
        button.contentTintColor = NativeStyle.muted
        button.toolTip = label
        button.setIconMotion(IconMotion(icon: symbol))
        return button
    }
}

/// The host owns the preferred width. Pointer moves only preview it; releasing
/// the pointer, keyboard adjustments and AX adjustments commit a preference.
@MainActor final class NativePanelResizeHandle: NativeView {
    private let defaultWidth: CGFloat
    private var minimum: CGFloat
    private let widensToLeft: Bool
    private let resized: (CGFloat, Bool) -> Void
    private var width: CGFloat
    private var maximum: CGFloat = 440

    init(_ label: String, identifier: String, defaultWidth: CGFloat, minimum: CGFloat = 220, widensToLeft: Bool,
         resized: @escaping (CGFloat, Bool) -> Void) {
        self.defaultWidth = defaultWidth; self.width = defaultWidth; self.minimum = minimum
        self.widensToLeft = widensToLeft; self.resized = resized
        super.init()
        setAccessibilityElement(true); setAccessibilityRole(.slider)
        setAccessibilityLabel(label); setAccessibilityIdentifier(identifier)
        setAccessibilityOrientation(.horizontal)
        setAccessibilityHelp(widensToLeft
            ? "Drag to resize. Left widens and Right narrows by 10 pixels; Home and End select the bounds. Double-click resets."
            : "Drag to resize. Arrow keys adjust by 10 pixels; Home and End select the bounds. Double-click resets.")
        update(width: defaultWidth, maximum: 440)
        line.alphaValue = 0
        addSubview(line)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    /// Lit while hovered, dragged or keyboard-focused; a click's focus alone stays unlit, so releasing clears it.
    private let line = NativeView(NativeStyle.resizeHighlight)
    private var dragging = false { didSet { relight() } }
    private var keyboardFocus = false { didSet { relight() } }
    private var hovering = false { didSet { relight() } }
    private var cursorArea: NSTrackingArea?
    /// Fades the line in over 100 ms (at once with Reduce Motion); it leaves at once.
    private func relight() {
        let lit = dragging || keyboardFocus || hovering
        guard lit != (line.alphaValue > 0) else { return }
        if lit && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
            NSAnimationContext.runAnimationGroup { context in
                context.duration = 0.1
                context.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
                line.animator().alphaValue = 1
            }
        } else {
            line.alphaValue = lit ? 1 : 0
        }
    }
    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        // Over the panel's 1-point divider: the left edge of a panel that widens
        // leftward (thread, members), else the sidebar's right edge.
        line.frame = NSRect(x: widensToLeft ? 0 : newSize.width - 2, y: 0, width: 2, height: newSize.height)
    }
    override func mouseEntered(with event: NSEvent) { hovering = true }
    override func mouseExited(with event: NSEvent) { hovering = false }
    override var acceptsFirstResponder: Bool { true }
    override func becomeFirstResponder() -> Bool { keyboardFocus = NSApp.currentEvent?.type != .leftMouseDown; return true }
    override func resignFirstResponder() -> Bool { keyboardFocus = false; return true }
    override func resetCursorRects() { addCursorRect(bounds, cursor: .resizeLeftRight) }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let cursorArea { removeTrackingArea(cursorArea) }
        let area = NSTrackingArea(rect: .zero, options: [.inVisibleRect, .cursorUpdate, .mouseEnteredAndExited, .activeInKeyWindow], owner: self, userInfo: nil)
        addTrackingArea(area); cursorArea = area
    }
    override func cursorUpdate(with event: NSEvent) { NSCursor.resizeLeftRight.set() }

    func update(width: CGFloat, maximum: CGFloat, minimum: CGFloat? = nil) {
        self.minimum = max(0, minimum ?? self.minimum)
        self.maximum = max(self.minimum, maximum)
        let next = min(self.maximum, max(self.minimum, width))
        let changed = self.width != next
        self.width = next
        setAccessibilityMinValue(Double(self.minimum)); setAccessibilityMaxValue(Double(self.maximum))
        setAccessibilityValue("\(Int(next)) pixels")
        if changed { NSAccessibility.post(element: self, notification: .valueChanged) }
    }

    private func resize(_ value: CGFloat, commit: Bool = true) {
        update(width: commit ? value.rounded() : value, maximum: maximum)
        resized(width, commit)
    }
    override func mouseDown(with event: NSEvent) {
        guard let window else { return }
        window.makeFirstResponder(self)
        if event.clickCount == 2 { resize(defaultWidth); return }
        let start = event.locationInWindow.x, initialWidth = width
        var dragged = false
        keyboardFocus = false; dragging = true
        defer {
            // The drag loop swallows exits: a release away from the handle unlights it.
            hovering = bounds.contains(convert(window.mouseLocationOutsideOfEventStream, from: nil))
            dragging = false
        }
        while let next = window.nextEvent(matching: [.leftMouseDragged, .leftMouseUp]) {
            if next.type == .leftMouseUp {
                if dragged { resize(width) }
                break
            }
            dragged = true
            let delta = next.locationInWindow.x - start
            resize(initialWidth + (widensToLeft ? -delta : delta), commit: false)
        }
    }
    override func keyDown(with event: NSEvent) {
        keyboardFocus = true
        switch event.keyCode {
        case 123: resize(width + (widensToLeft ? 10 : -10))
        case 124: resize(width + (widensToLeft ? -10 : 10))
        case 115: resize(minimum)
        case 119: resize(maximum)
        default: super.keyDown(with: event)
        }
    }
    override func accessibilityPerformIncrement() -> Bool { resize(width + 10); return true }
    override func accessibilityPerformDecrement() -> Bool { resize(width - 10); return true }
}

/// The shipping sidebar stores a fraction; keyboard steps are physical points,
/// while VoiceOver steps are five percentage points. Resizing never saves a clamp.
@MainActor final class NativeSidebarDivider: NativeView {
    private let resized: (Double, Bool) -> Void
    private var available: CGFloat = 0
    private var lower = 0.0
    private(set) var share = 0.5

    init(resized: @escaping (Double, Bool) -> Void) {
        self.resized = resized
        super.init()
        setAccessibilityElement(true); setAccessibilityRole(.slider)
        setAccessibilityOrientation(.vertical)
        setAccessibilityIdentifier("sidebar-sections-resize")
        setAccessibilityLabel("Channels and direct messages divider")
        setAccessibilityHelp("Drag to resize the lists. Up and Down adjust by 10 pixels; Home and End select the bounds. Double-click resets.")
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    /// Lit while dragging or keyboard-focused, like NativePanelResizeHandle.
    private var dragging = false { didSet { needsDisplay = true } }
    private var keyboardFocus = false { didSet { needsDisplay = true } }
    private var cursorArea: NSTrackingArea?
    override var acceptsFirstResponder: Bool { true }
    override func becomeFirstResponder() -> Bool { keyboardFocus = NSApp.currentEvent?.type != .leftMouseDown; return true }
    override func resignFirstResponder() -> Bool { keyboardFocus = false; return true }
    override func resetCursorRects() { addCursorRect(bounds, cursor: .resizeUpDown) }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let cursorArea { removeTrackingArea(cursorArea) }
        let area = NSTrackingArea(rect: .zero, options: [.inVisibleRect, .cursorUpdate, .activeInKeyWindow], owner: self, userInfo: nil)
        addTrackingArea(area); cursorArea = area
    }
    override func cursorUpdate(with event: NSEvent) { NSCursor.resizeUpDown.set() }
    override func draw(_ dirtyRect: NSRect) {
        (dragging || keyboardFocus ? NativeStyle.resizeHighlight : NativeStyle.border).setFill()
        NSRect(x: 0, y: floor(bounds.midY), width: bounds.width, height: 1).fill()
    }
    func update(available: CGFloat, share: Double) {
        self.available = max(0, available)
        lower = Double(min(96, self.available / 3) / max(1, self.available))
        let next = min(1 - lower, max(lower, share.isFinite ? share : 0.5))
        let changed = next != self.share
        self.share = next
        setAccessibilityMinValue(lower); setAccessibilityMaxValue(1 - lower)
        setAccessibilityValue("\(Int(next * 100)) percent channels")
        if changed { NSAccessibility.post(element: self, notification: .valueChanged) }
    }
    private func resize(_ share: Double, commit: Bool = true) {
        guard available > 0 else { return }
        update(available: available, share: share)
        resized(self.share, commit)
    }
    override func mouseDown(with event: NSEvent) {
        guard let window else { return }
        window.makeFirstResponder(self)
        if event.clickCount == 2 { resize(0.5); return }
        let start = event.locationInWindow.y, initial = share
        var dragged = false
        keyboardFocus = false; dragging = true
        defer { dragging = false }
        while let next = window.nextEvent(matching: [.leftMouseDragged, .leftMouseUp]) {
            if next.type == .leftMouseUp {
                if dragged { resize(share) }
                break
            }
            dragged = true
            resize(initial + Double((start - next.locationInWindow.y) / max(available, 1)), commit: false)
        }
    }
    override func keyDown(with event: NSEvent) {
        switch event.keyCode {
        case 126: resize(share - 10 / Double(max(available, 1)))
        case 125: resize(share + 10 / Double(max(available, 1)))
        case 115: resize(lower)
        case 119: resize(1 - lower)
        default: super.keyDown(with: event)
        }
    }
    override func accessibilityPerformIncrement() -> Bool { resize(share + 0.05); return available > 0 }
    override func accessibilityPerformDecrement() -> Bool { resize(share - 0.05); return available > 0 }
}
