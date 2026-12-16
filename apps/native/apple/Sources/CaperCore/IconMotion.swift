import QuartzCore
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Small, playful icon motion on interaction (web's icon-motion.css), keyed by
/// icon kind: hover poses the glyph on the Mac and an iPad pointer, a press
/// squashes it everywhere, and touch plays the pose briefly on release. Only
/// the glyph moves, never its button; nothing idles, and Reduce Motion turns
/// all of it off.
public enum IconMotion: Sendable {
    case gear, bell, phone, mic, headphones, chevron, smile, plus, gif, reply, forward, lift, pin, users, search, moon, send, close, trash, more

    /// The kind for an SF Symbol (AppKit) or a Lucide asset name (UIKit,
    /// without the `caper-` prefix); nil for icons that stay still.
    public init?(icon name: String) {
        switch name {
        case "gearshape", "gearshape.fill", "gear", "settings": self = .gear
        case _ where name.hasPrefix("bell"): self = .bell
        case "phone", "phone.fill", "phone-call": self = .phone
        case _ where name.hasPrefix("mic"): self = .mic
        case "headphones", "headphone-off", "speaker.slash", "speaker.slash.fill", "volume-x": self = .headphones
        case "chevron.down", "chevron-down": self = .chevron
        case "face.smiling", "face.smiling.inverse", "smile", "smile-plus": self = .smile
        case "plus", "plus.circle", "plus.circle.fill": self = .plus
        case "gif": self = .gif
        case "arrowshape.turn.up.left", "arrowshape.turn.up.left.fill", "corner-up-left", "reply": self = .reply
        case "arrowshape.turn.up.right", "arrowshape.turn.up.right.fill", "forward": self = .forward
        case "bubble.left.and.bubble.right", "text.bubble", "thread", "doc.on.doc", "copy", "link", "external-link", "arrow.up.right.square":
            self = .lift
        case _ where name.hasPrefix("pin"): self = .pin
        case "person.2", "person.2.fill", "person.3", "person.3.fill", "person.badge.plus", "users", "user-plus": self = .users
        case "magnifyingglass", "search": self = .search
        case _ where name.hasPrefix("moon"): self = .moon
        case "paperplane", "paperplane.fill", "send": self = .send
        case "xmark", "xmark.circle.fill", "x": self = .close
        case _ where name.hasPrefix("trash"): self = .trash
        case "ellipsis", "ellipsis.circle", "ellipsis-vertical", "ellipsis.vertical": self = .more
        default: return nil
        }
    }

    /// A held pose: degrees clockwise, a scale, and points right and down.
    public struct Pose: Equatable, Sendable {
        public var rotation: CGFloat = 0
        public var scale: CGFloat = 1
        public var x: CGFloat = 0
        public var y: CGFloat = 0

        /// `flipped`: the layer's y axis points down (UIKit, a flipped NSView).
        public func transform(flipped: Bool) -> CATransform3D {
            let sign: CGFloat = flipped ? 1 : -1
            var transform = CATransform3DMakeTranslation(x, y * sign, 0)
            transform = CATransform3DRotate(transform, rotation * .pi / 180 * sign, 0, 0, 1)
            return CATransform3DScale(transform, scale, scale, 1)
        }
    }

    /// The hover pose this kind holds, if it holds one.
    public var pose: Pose? {
        switch self {
        case .gear: return Pose(rotation: 40)
        case .mic, .lift: return Pose(y: -1)
        case .chevron: return Pose(y: 1)
        case .smile: return Pose(rotation: -5, scale: 1.06)
        case .plus, .close: return Pose(rotation: 90)
        case .gif: return Pose(scale: 1.05)
        case .reply: return Pose(x: -1.25)
        case .forward: return Pose(x: 1.25)
        case .pin: return Pose(rotation: -10)
        case .users: return Pose(scale: 1.04)
        case .search: return Pose(rotation: -6, scale: 1.04)
        case .moon: return Pose(rotation: -12)
        case .send: return Pose(x: 1.25, y: -1.25)
        case .more: return Pose(scale: 1.05)
        case .bell, .phone, .headphones, .trash: return nil
        }
    }

    /// A one-off swing instead of a held pose: degrees clockwise at each key
    /// time, and its length (web's icon-wiggle, icon-rock and icon-shake).
    public var swing: (degrees: [CGFloat], times: [Double], duration: Double)? {
        switch self {
        case .bell, .phone: return (degrees: [0, 8, -8, 5, -2.5, 0], times: [0, 0.2, 0.45, 0.7, 0.85, 1], duration: 0.32)
        case .headphones: return (degrees: [0, 5, -5, 0], times: [0, 0.35, 0.7, 1], duration: 0.26)
        case .trash: return (degrees: [0, 4, -4, 0], times: [0, 0.25, 0.6, 1], duration: 0.24)
        default: return nil
        }
    }

    /// The bell swings from its top, like a bell.
    public var pivotsFromTop: Bool { self == .bell }

    /// The shared motion tokens (shared/design.css): leaving returns in
    /// --motion-fast, arriving takes --motion-hover, a press 60 ms.
    public static let fast: Double = 0.14
    public static let base: Double = 0.2
    public static let slow: Double = 0.26
    public static let press: Double = 0.06
    public static let pressedScale: CGFloat = 0.92

    /// --motion-hover and --ease-hover: hover fills, colours and icon poses
    /// fade evenly. --ease-out front-loads so hard that a hover change lands
    /// most of the way in two frames and reads as a snap.
    public static let hover: Double = 0.18
    public static var hoverCurve: CAMediaTimingFunction { CAMediaTimingFunction(controlPoints: 0.25, 0.1, 0.25, 1) }
    /// --ease-in-out, for each step of a swing.
    static var swingCurve: CAMediaTimingFunction { CAMediaTimingFunction(controlPoints: 0.45, 0, 0.2, 1) }

    /// Call before setting `layer`'s `keyPath` for a hover change: the new
    /// value fades in from what is on screen. At once under Reduce Motion.
    @MainActor public static func fadeHover(_ layer: CALayer, _ keyPath: String) {
        guard !CaperAccessibility.reduceMotion else { return }
        let fade = CABasicAnimation(keyPath: keyPath)
        fade.fromValue = (layer.presentation() ?? layer).value(forKeyPath: keyPath)
        fade.duration = hover
        fade.timingFunction = hoverCurve
        layer.add(fade, forKey: "hover-\(keyPath)")
    }
}

/// Plays one glyph's `IconMotion` on its layer. The layer's own transform
/// stays identity; poses are held animations, so the owner may keep setting
/// the layer's frame. Call `hover`/`press` as state changes, `squash()` when
/// a toggle (mute, deafen) swaps the glyph, `flourish()` after a touch press.
@MainActor public final class IconMotionPlayer {
    public let kind: IconMotion
    private weak var layer: CALayer?
    private let flipped: Bool
    private var hovered = false
    private var pressed = false
    private static let poseKey = "icon-motion-pose"
    private static let swingKey = "icon-motion-swing"

    /// `flipped`: the layer's y axis points down (always on UIKit).
    public init(_ kind: IconMotion, layer: CALayer, flipped: Bool) {
        self.kind = kind; self.layer = layer; self.flipped = flipped
    }

    private var target: CATransform3D {
        var transform = hovered ? (kind.pose?.transform(flipped: flipped) ?? CATransform3DIdentity) : CATransform3DIdentity
        if pressed { transform = CATransform3DConcat(transform, CATransform3DMakeScale(IconMotion.pressedScale, IconMotion.pressedScale, 1)) }
        return transform
    }

    private var current: CATransform3D {
        guard let layer, layer.animation(forKey: Self.poseKey) != nil else { return CATransform3DIdentity }
        return layer.presentation()?.transform ?? CATransform3DIdentity
    }

    public func hover(_ on: Bool) {
        guard hovered != on else { return }
        hovered = on
        settle(on ? IconMotion.hover : IconMotion.fast)
        if on, !pressed { swing() }
    }

    public func press(_ on: Bool) {
        guard pressed != on else { return }
        pressed = on
        settle(on ? IconMotion.press : IconMotion.fast)
    }

    /// The new glyph settles from a squash (web's icon-squash).
    public func squash() {
        guard let layer, !CaperAccessibility.reduceMotion else { return }
        let to = target
        let animation = CABasicAnimation(keyPath: "transform")
        animation.fromValue = NSValue(caTransform3D: CATransform3DConcat(to, CATransform3DMakeScale(IconMotion.pressedScale, IconMotion.pressedScale, 1)))
        animation.toValue = NSValue(caTransform3D: to)
        animation.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
        hold(animation, duration: IconMotion.base, to: to, on: layer)
    }

    /// Touch has no hover: after a press the glyph plays its pose (or swing)
    /// briefly and comes back.
    public func flourish() {
        guard let layer, !CaperAccessibility.reduceMotion, !hovered else { return }
        if let pose = kind.pose {
            let animation = CAKeyframeAnimation(keyPath: "transform")
            animation.values = [current, pose.transform(flipped: flipped), target].map { NSValue(caTransform3D: $0) }
            animation.keyTimes = [0, 0.45, 1]
            animation.timingFunctions = [IconMotion.hoverCurve, IconMotion.hoverCurve]
            hold(animation, duration: 0.28, to: target, on: layer)
        } else {
            settle(IconMotion.fast)
            swing()
        }
    }

    /// Stops any motion and shows the glyph at rest (Reduce Motion turned on, reuse).
    public func reset() {
        hovered = false; pressed = false
        layer?.removeAnimation(forKey: Self.poseKey); layer?.removeAnimation(forKey: Self.swingKey)
    }

    private func settle(_ duration: Double) {
        guard let layer else { return }
        guard !CaperAccessibility.reduceMotion else { reset(); return }
        let to = target
        let animation = CABasicAnimation(keyPath: "transform")
        animation.fromValue = NSValue(caTransform3D: current)
        animation.toValue = NSValue(caTransform3D: to)
        hold(animation, duration: duration, to: to, on: layer)
    }

    /// Holds a non-identity end pose; an identity one simply ends, back on the model.
    private func hold(_ animation: CAPropertyAnimation, duration: Double, to: CATransform3D, on layer: CALayer) {
        animation.duration = duration
        if !(animation is CAKeyframeAnimation), animation.timingFunction == nil { animation.timingFunction = IconMotion.hoverCurve }
        animation.fillMode = .forwards
        animation.isRemovedOnCompletion = CATransform3DIsIdentity(to)
        layer.add(animation, forKey: Self.poseKey)
    }

    private func swing() {
        guard let layer, let swing = kind.swing, !CaperAccessibility.reduceMotion else { return }
        let sign: CGFloat = flipped ? 1 : -1
        let animation = CAKeyframeAnimation(keyPath: "transform.rotation.z")
        animation.values = swing.degrees.map { $0 * .pi / 180 * sign }
        animation.keyTimes = swing.times.map { NSNumber(value: $0) }
        animation.duration = swing.duration
        animation.isAdditive = true
        animation.timingFunctions = Array(repeating: IconMotion.swingCurve, count: swing.degrees.count - 1)
        layer.add(animation, forKey: Self.swingKey)
    }
}

/// Where a tooltip sits, in y-down coordinates (web's Tooltip/HoverTips
/// placement): `gap` from its anchor and centred on it, above unless there is
/// no room, clamped `edge` inside `bounds`, its caret still on the anchor's centre.
public struct TooltipPlacement: Equatable, Sendable {
    public var frame: CGRect
    /// The tooltip sits under its anchor, so the caret points up.
    public var below: Bool
    /// The caret's centre, from the body's left edge.
    public var caretX: CGFloat

    public static let gap: CGFloat = 8
    public static let edge: CGFloat = 8
    public static let maxWidth: CGFloat = 280
    public static let caretWidth: CGFloat = 10
    public static let caretHeight: CGFloat = 5
    /// The entrance slides this far from the anchor's side.
    public static let slide: CGFloat = 4
    /// The hover delay before the first tooltip; one opening within this long
    /// of another closing (or while it shows) hands off at once.
    public static let delay: Double = 0.3

    public static func place(_ size: CGSize, anchor: CGRect, in bounds: CGRect) -> TooltipPlacement {
        let left = max(bounds.minX + edge, min(anchor.midX - size.width / 2, bounds.maxX - size.width - edge))
        let below = anchor.minY - bounds.minY < size.height + gap + edge
        let top = below ? min(anchor.maxY + gap, bounds.maxY - size.height - edge) : anchor.minY - size.height - gap
        let inset = min(CaperTheme.Radius.item + caretWidth / 2, size.width / 2)
        let caret = max(inset, min(anchor.midX - left, size.width - inset))
        return TooltipPlacement(frame: CGRect(x: left, y: max(bounds.minY + edge, top), width: size.width, height: size.height),
                                below: below, caretX: caret)
    }

    /// The body (`size` at the origin, `item` corners) and its caret outside
    /// the facing edge, as one outline, y-down.
    public static func outline(_ size: CGSize, caretX: CGFloat, below: Bool) -> CGPath {
        let w = size.width, h = size.height, r = min(CaperTheme.Radius.item, h / 2, w / 2)
        let half = caretWidth / 2, c = caretX
        let path = CGMutablePath()
        path.move(to: CGPoint(x: r, y: 0))
        if below {
            path.addLine(to: CGPoint(x: c - half, y: 0))
            path.addLine(to: CGPoint(x: c, y: -caretHeight))
            path.addLine(to: CGPoint(x: c + half, y: 0))
        }
        path.addLine(to: CGPoint(x: w - r, y: 0))
        path.addArc(tangent1End: CGPoint(x: w, y: 0), tangent2End: CGPoint(x: w, y: r), radius: r)
        path.addLine(to: CGPoint(x: w, y: h - r))
        path.addArc(tangent1End: CGPoint(x: w, y: h), tangent2End: CGPoint(x: w - r, y: h), radius: r)
        if !below {
            path.addLine(to: CGPoint(x: c + half, y: h))
            path.addLine(to: CGPoint(x: c, y: h + caretHeight))
            path.addLine(to: CGPoint(x: c - half, y: h))
        }
        path.addLine(to: CGPoint(x: r, y: h))
        path.addArc(tangent1End: CGPoint(x: 0, y: h), tangent2End: CGPoint(x: 0, y: h - r), radius: r)
        path.addLine(to: CGPoint(x: 0, y: r))
        path.addArc(tangent1End: CGPoint(x: 0, y: 0), tangent2End: CGPoint(x: r, y: 0), radius: r)
        path.closeSubpath()
        return path
    }
}

#if os(macOS)
/// Caper's tooltip in place of the system one (web's tooltip.css): a raised
/// label with a hairline, `item` corners, a soft shadow and a caret on its
/// anchor's centre, 8 points away, above unless there's no room, kept inside
/// the window. It opens after 300 ms of hover; moving straight to another
/// control hands off at once, without the entrance. It hides instantly.
/// Buttons call `hover` as the pointer enters and leaves.
@MainActor public enum AppKitTooltip {
    private static weak var anchor: NSView?
    private static var view: AppKitTooltipView?
    private static var task: Task<Void, Never>?
    private static var hiddenAt = Date.distantPast
    private static var observing = false

    public static func hover(_ anchor: NSView, text: String?, entered: Bool) {
        guard entered else { if self.anchor === anchor { hide() }; return }
        guard let text, !text.isEmpty else { hide(); return }
        if self.anchor === anchor, view != nil { return }
        let warm = view != nil || Date().timeIntervalSince(hiddenAt) < TooltipPlacement.delay
        hide()
        self.anchor = anchor
        observe()
        if warm { show(text, at: anchor, animated: false); return }
        task = Task { @MainActor [weak anchor] in
            do { try await Task.sleep(for: .milliseconds(Int(TooltipPlacement.delay * 1000))) } catch { return }
            guard let anchor, self.anchor === anchor else { return }
            show(text, at: anchor, animated: true)
        }
    }

    /// New text for a tooltip that is showing on `anchor` (Mute → Unmute).
    public static func update(_ anchor: NSView, text: String?) {
        guard self.anchor === anchor else { return }
        guard let text, !text.isEmpty else { hide(); return }
        if view != nil { show(text, at: anchor, animated: false) }
    }

    /// Closes it now (a press, the window resigning key, the anchor leaving).
    public static func hide() {
        task?.cancel(); task = nil
        if let view { view.removeFromSuperview(); hiddenAt = Date() }
        view = nil; anchor = nil
    }

    private static func observe() {
        guard !observing else { return }
        observing = true
        _ = NotificationCenter.default.addObserver(forName: NSWindow.didResignKeyNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { hide() }
        }
    }

    private static func show(_ text: String, at anchor: NSView, animated: Bool) {
        guard let window = anchor.window, window.isKeyWindow, let content = window.contentView,
              !anchor.isHiddenOrHasHiddenAncestor, !anchor.visibleRect.isEmpty else { hide(); return }
        view?.removeFromSuperview()
        let tip = AppKitTooltipView(text: text)
        let area = CGRect(origin: .zero, size: content.bounds.size)
        let body = tip.bodySize(maxWidth: min(TooltipPlacement.maxWidth, max(40, area.width - 2 * TooltipPlacement.edge)))
        // Placement works top-down, as web's does.
        var rect = anchor.convert(anchor.bounds, to: content)
        if !content.isFlipped { rect.origin.y = area.height - rect.maxY }
        let placement = TooltipPlacement.place(body, anchor: rect, in: area)
        tip.below = placement.below; tip.caretX = placement.caretX; tip.body = body
        let caret = TooltipPlacement.caretHeight
        var frame = placement.frame
        frame.size.height += caret
        if placement.below { frame.origin.y -= caret }
        // It slides 4 points from the anchor's side.
        var from = frame
        from.origin.y += placement.below ? -TooltipPlacement.slide : TooltipPlacement.slide
        if !content.isFlipped {
            frame.origin.y = area.height - frame.maxY
            from.origin.y = area.height - from.maxY
        }
        content.addSubview(tip, positioned: .above, relativeTo: nil)
        view = tip
        guard animated, !CaperAccessibility.reduceMotion else { tip.frame = frame; return }
        tip.frame = from; tip.alphaValue = 0
        NSAnimationContext.runAnimationGroup { context in
            context.duration = IconMotion.fast
            context.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
            tip.animator().alphaValue = 1
            tip.animator().setFrameOrigin(frame.origin)
        }
    }
}

/// The tooltip's body and caret, drawn top-down; it never takes the pointer.
@MainActor private final class AppKitTooltipView: NSView {
    private let text: NSAttributedString
    var below = false
    var caretX: CGFloat = 0
    var body: CGSize = .zero

    init(text: String) {
        let paragraph = NSMutableParagraphStyle(); paragraph.lineBreakMode = .byWordWrapping
        self.text = NSAttributedString(string: text, attributes: [
            .font: AppKitKit.font(14, weight: .semibold), .foregroundColor: CaperThemeStore.textColor, .paragraphStyle: paragraph,
        ])
        super.init(frame: .zero)
        wantsLayer = true
        layer?.masksToBounds = false
        layer?.shadowColor = NSColor.black.cgColor; layer?.shadowOpacity = 0.24
        layer?.shadowRadius = 8; layer?.shadowOffset = CGSize(width: 0, height: -8)
        setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    /// 6 points above and below the text, 10 beside it, at most `maxWidth` wide.
    func bodySize(maxWidth: CGFloat) -> CGSize {
        let fit = text.boundingRect(with: NSSize(width: maxWidth - 20, height: .greatestFiniteMagnitude),
                                    options: [.usesLineFragmentOrigin, .usesFontLeading])
        return CGSize(width: min(maxWidth, ceil(fit.width) + 20), height: ceil(fit.height) + 12)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        let top = below ? TooltipPlacement.caretHeight : 0
        // Half a point in, so the 1-point hairline lands on whole pixels.
        let outline = TooltipPlacement.outline(CGSize(width: body.width - 1, height: body.height - 1), caretX: caretX - 0.5, below: below)
        context.saveGState()
        context.translateBy(x: 0.5, y: top + 0.5)
        context.addPath(outline)
        context.setFillColor(CaperThemeStore.raisedColor.cgColor)
        context.setStrokeColor(CaperThemeStore.borderColor.cgColor)
        context.setLineWidth(1)
        context.drawPath(using: .fillStroke)
        context.restoreGState()
        text.draw(with: NSRect(x: 10, y: top + 6, width: body.width - 20, height: body.height - 12),
                  options: [.usesLineFragmentOrigin, .usesFontLeading])
    }
}
#endif

#if os(iOS)
/// The Mac's tooltip for an iPad pointer (UIHoverGestureRecognizer), in place
/// of UIToolTipInteraction's system bubble: the same body, caret, placement,
/// 300 ms delay, instant handoff and instant hide. Touch never shows it.
@MainActor public enum UIKitTooltip {
    private static weak var anchor: UIView?
    private static var view: UIView?
    private static var task: Task<Void, Never>?
    private static var hiddenAt = Date.distantPast

    public static func hover(_ anchor: UIView, text: String?, entered: Bool) {
        guard entered else { if self.anchor === anchor { hide() }; return }
        guard let text, !text.isEmpty else { hide(); return }
        if self.anchor === anchor { return }
        let warm = view != nil || Date().timeIntervalSince(hiddenAt) < TooltipPlacement.delay
        hide()
        self.anchor = anchor
        if warm { show(text, at: anchor, animated: false); return }
        task = Task { @MainActor [weak anchor] in
            do { try await Task.sleep(for: .milliseconds(Int(TooltipPlacement.delay * 1000))) } catch { return }
            guard let anchor, self.anchor === anchor else { return }
            show(text, at: anchor, animated: true)
        }
    }

    public static func hide() {
        task?.cancel(); task = nil
        if let view { view.removeFromSuperview(); hiddenAt = Date() }
        view = nil; anchor = nil
    }

    private static func show(_ text: String, at anchor: UIView, animated: Bool) {
        guard let window = anchor.window, !anchor.isHidden, anchor.alpha > 0 else { hide(); return }
        let label = UILabel()
        label.text = text
        label.font = UIFont(name: "Figtree-Bold", size: 14) ?? .systemFont(ofSize: 14, weight: .semibold)
        label.textColor = CaperTheme.UI.text
        label.numberOfLines = 0
        let maxWidth = min(TooltipPlacement.maxWidth, max(40, window.bounds.width - 2 * TooltipPlacement.edge))
        let fit = label.sizeThatFits(CGSize(width: maxWidth - 20, height: .greatestFiniteMagnitude))
        let body = CGSize(width: min(maxWidth, ceil(fit.width) + 20), height: ceil(fit.height) + 12)
        let placement = TooltipPlacement.place(body, anchor: anchor.convert(anchor.bounds, to: window), in: window.bounds)
        let caret = TooltipPlacement.caretHeight, top = placement.below ? caret : 0
        let tip = UIView(frame: CGRect(x: placement.frame.minX, y: placement.frame.minY - top,
                                       width: body.width, height: body.height + caret))
        tip.isUserInteractionEnabled = false
        tip.isAccessibilityElement = false
        let shape = CAShapeLayer()
        var shift = CGAffineTransform(translationX: 0, y: top)
        shape.path = TooltipPlacement.outline(body, caretX: placement.caretX, below: placement.below).copy(using: &shift)
        shape.fillColor = CaperTheme.UI.raised.cgColor
        shape.strokeColor = CaperTheme.UI.border.cgColor
        shape.lineWidth = 1
        shape.shadowColor = UIColor.black.cgColor; shape.shadowOpacity = 0.24
        shape.shadowRadius = 8; shape.shadowOffset = CGSize(width: 0, height: 8)
        tip.layer.addSublayer(shape)
        label.frame = CGRect(x: 10, y: top + 6, width: body.width - 20, height: body.height - 12)
        tip.addSubview(label)
        window.addSubview(tip)
        view = tip
        guard animated, !CaperAccessibility.reduceMotion else { return }
        // Fades in, sliding 4 points from the anchor's side.
        tip.alpha = 0
        tip.transform = CGAffineTransform(translationX: 0, y: placement.below ? -TooltipPlacement.slide : TooltipPlacement.slide)
        let animator = UIViewPropertyAnimator(duration: IconMotion.fast, timingParameters: UICubicTimingParameters(
            controlPoint1: CGPoint(x: 0.16, y: 1), controlPoint2: CGPoint(x: 0.3, y: 1)))
        animator.addAnimations { tip.alpha = 1; tip.transform = .identity }
        animator.startAnimation()
    }
}
#endif
