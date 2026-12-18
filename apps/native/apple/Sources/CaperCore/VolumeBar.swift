import CoreGraphics
import SwiftUI
#if os(macOS)
import AppKit
#elseif os(iOS)
import UIKit
#endif

/// The Fill bar: Caper's volume control for input, output and each person's
/// volume. The whole bar is the control: 0–200 %, a mark at 100 %, the label
/// on the left and the percent on the right, over the prismatic voice palette
/// revealed from the left up to the value. Every client draws the same bar.
public enum VolumeBar {
    public static let minimum = 0
    public static let maximum = 200
    public static let neutral = 100
    /// Arrow keys and VoiceOver adjust by this much; drags round to it.
    public static let step = 5
    /// A drag this close to 100 % lands on it.
    static let snap = 6
    /// Desktop and touch heights.
    public static let desktopHeight: CGFloat = 24
    public static let touchHeight: CGFloat = 32
    /// The prismatic voice palette (web's strata.ts), spanning the whole bar.
    static let stops: [(hex: UInt32, location: CGFloat)] = [
        (0xA780F2, 0), (0x68AFEC, 0.28), (0x63D2C1, 0.52), (0xD7CD82, 0.76), (0xE58BB7, 1),
    ]
    /// The palette's opacity at rest, under the pointer, and while dragged or focused.
    static let restOpacity: CGFloat = 0.42
    static let hoverOpacity: CGFloat = 0.5
    static let activeOpacity: CGFloat = 0.56

    public static func clamp(_ value: Int) -> Int { min(maximum, max(minimum, value)) }

    /// The value under the pointer, `fraction` of the way across: 100 within
    /// 6 of it, else the nearest 5.
    public static func dragged(_ fraction: Double) -> Int {
        let raw = min(1, max(0, fraction.isFinite ? fraction : 0)) * Double(maximum)
        if abs(raw - Double(neutral)) < Double(snap) { return neutral }
        return clamp(Int((raw / Double(step)).rounded()) * step)
    }

    /// How much of the bar the value reveals.
    public static func fraction(_ value: Int) -> CGFloat { CGFloat(clamp(value)) / CGFloat(maximum) }

    /// "100%".
    public static func percent(_ value: Int) -> String { "\(clamp(value))%" }

    /// The accessible name: "Input volume", "Judy volume".
    public static func accessibilityName(label: String) -> String { "\(label) volume" }

    static func opacity(active: Bool, hovered: Bool) -> CGFloat {
        active ? activeOpacity : hovered ? hoverOpacity : restOpacity
    }

    static func gradient() -> CGGradient? {
        let colors = stops.map { stop in
            CGColor(srgbRed: CGFloat((stop.hex >> 16) & 0xFF) / 255, green: CGFloat((stop.hex >> 8) & 0xFF) / 255,
                    blue: CGFloat(stop.hex & 0xFF) / 255, alpha: 1)
        }
        var locations = stops.map(\.location)
        return CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB), colors: colors as CFArray, locations: &locations)
    }

    /// Draws the palette across `bounds`, clipped to `clip` (the track) and
    /// revealed up to `value`. The gradient spans the whole bar; only the clip moves.
    static func drawFill(in context: CGContext, bounds: CGRect, clip: CGPath, value: Int, opacity: CGFloat) {
        guard let gradient = gradient() else { return }
        context.saveGState()
        context.addPath(clip)
        context.clip()
        context.clip(to: CGRect(x: bounds.minX, y: bounds.minY, width: bounds.width * fraction(value), height: bounds.height))
        context.setAlpha(opacity)
        context.drawLinearGradient(gradient, start: CGPoint(x: bounds.minX, y: bounds.midY),
                                   end: CGPoint(x: bounds.maxX, y: bounds.midY), options: [])
        context.restoreGState()
    }
}

#if os(macOS)
/// The Fill bar for AppKit. Press or drag anywhere to set the value;
/// arrow keys step by 5, Home and End go to 0 and 200 %, and a double-click
/// resets to 100 %.
@MainActor public final class AppKitVolumeBar: NSControl, HoverSyncing {
    public var onChange: ((Int) -> Void)?
    /// The visible label inside the bar ("Input", "Volume").
    public var label: String { didSet { if label != oldValue { needsDisplay = true; updateAccessibility() } } }
    /// The accessible name; defaults to "<label> volume".
    public var accessibleName: String? { didSet { if accessibleName != oldValue { updateAccessibility() } } }
    private var current = VolumeBar.neutral
    private var hovered = false
    private var dragging = false
    private var tracking: NSTrackingArea?

    /// Set from outside (the model); ignored mid-drag so the pointer keeps it.
    public var value: Int {
        get { current }
        set {
            let next = VolumeBar.clamp(newValue)
            guard next != current, !dragging else { return }
            current = next
            updateAccessibility()
            needsDisplay = true
        }
    }

    public init(label: String, accessibleName: String? = nil, onChange: ((Int) -> Void)? = nil) {
        self.label = label
        self.accessibleName = accessibleName
        self.onChange = onChange
        super.init(frame: .zero)
        focusRingType = .none
        // A cell-less NSControl is not an accessibility element by default.
        setAccessibilityElement(true)
        setAccessibilityRole(.slider)
        setAccessibilityMinValue(VolumeBar.minimum)
        setAccessibilityMaxValue(VolumeBar.maximum)
        updateAccessibility()
        NotificationCenter.default.addObserver(self, selector: #selector(themeChanged),
                                               name: CaperThemeStore.didChangeNotification, object: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    @objc private func themeChanged() { needsDisplay = true }

    private func updateAccessibility() {
        setAccessibilityLabel(accessibleName ?? VolumeBar.accessibilityName(label: label))
        setAccessibilityValue(VolumeBar.percent(current))
    }

    public override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: VolumeBar.desktopHeight) }
    public override var isFlipped: Bool { true }
    public override var isEnabled: Bool {
        didSet {
            alphaValue = isEnabled ? 1 : 0.5
            needsDisplay = true
            window?.invalidateCursorRects(for: self)
        }
    }
    public override var acceptsFirstResponder: Bool { isEnabled }
    public override func becomeFirstResponder() -> Bool { needsDisplay = true; return super.becomeFirstResponder() }
    public override func resignFirstResponder() -> Bool { needsDisplay = true; return super.resignFirstResponder() }
    private var focused: Bool { window?.firstResponder === self && window?.isKeyWindow == true }

    public override func draw(_ dirtyRect: NSRect) {
        let radius = CaperTheme.Radius.item
        // A rounded CGPath needs room for both corners.
        guard bounds.width > radius * 2, bounds.height > radius * 2, let context = NSGraphicsContext.current?.cgContext else { return }
        let track = NSBezierPath(roundedRect: bounds, xRadius: radius, yRadius: radius)
        AppKitKit.composer.setFill()
        track.fill()
        let clip = CGPath(roundedRect: bounds, cornerWidth: radius, cornerHeight: radius, transform: nil)
        VolumeBar.drawFill(in: context, bounds: bounds, clip: clip, value: current,
                           opacity: VolumeBar.opacity(active: dragging || focused, hovered: hovered && isEnabled))
        // The 100 % mark.
        AppKitKit.text.withAlphaComponent(0.32).setFill()
        NSRect(x: bounds.midX.rounded(.down), y: 6, width: 1, height: max(0, bounds.height - 12)).fill()
        let rim = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: radius - 0.5, yRadius: radius - 0.5)
        rim.lineWidth = 1
        (focused && isEnabled ? AppKitKit.terracottaBright : CaperThemeStore.borderSubtleColor).setStroke()
        rim.stroke()

        let percent = NSAttributedString(string: VolumeBar.percent(current), attributes: [
            .font: NSFont.monospacedDigitSystemFont(ofSize: 11, weight: .medium), .foregroundColor: AppKitKit.text,
        ])
        let percentSize = percent.size()
        percent.draw(at: NSPoint(x: bounds.maxX - 8 - percentSize.width, y: ((bounds.height - percentSize.height) / 2).rounded()))
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineBreakMode = .byTruncatingTail
        let name = NSAttributedString(string: label, attributes: [
            .font: AppKitKit.font(11, weight: .medium), .foregroundColor: AppKitKit.text, .paragraphStyle: paragraph,
        ])
        let nameHeight = name.size().height
        name.draw(in: NSRect(x: 8, y: ((bounds.height - nameHeight) / 2).rounded(),
                             width: max(0, bounds.width - 24 - percentSize.width), height: nameHeight))
    }

    private func dragged(_ event: NSEvent) -> Int {
        let point = convert(event.locationInWindow, from: nil)
        return VolumeBar.dragged(Double(point.x / max(1, bounds.width)))
    }

    public override func mouseDown(with event: NSEvent) {
        guard isEnabled else { return }
        window?.makeFirstResponder(self)
        if event.clickCount >= 2 { commit(VolumeBar.neutral); return }
        dragging = true
        needsDisplay = true
        commit(dragged(event))
        while let next = window?.nextEvent(matching: [.leftMouseDragged, .leftMouseUp]) {
            if next.type == .leftMouseUp { break }
            commit(dragged(next))
        }
        dragging = false
        needsDisplay = true
    }

    public override func keyDown(with event: NSEvent) {
        guard isEnabled else { super.keyDown(with: event); return }
        switch event.keyCode {
        case 123, 125: commit(current - VolumeBar.step)
        case 124, 126: commit(current + VolumeBar.step)
        case 115: commit(VolumeBar.minimum)
        case 119: commit(VolumeBar.maximum)
        default: super.keyDown(with: event)
        }
    }

    // NSControl forwards hit tests to its cell, and this control has none.
    public override func accessibilityHitTest(_ point: NSPoint) -> Any? { self }
    public override func accessibilityPerformIncrement() -> Bool {
        guard isEnabled else { return false }
        commit(current + VolumeBar.step); return true
    }
    public override func accessibilityPerformDecrement() -> Bool {
        guard isEnabled else { return false }
        commit(current - VolumeBar.step); return true
    }

    private func commit(_ next: Int) {
        let clamped = VolumeBar.clamp(next)
        guard clamped != current else { return }
        current = clamped
        updateAccessibility()
        needsDisplay = true
        onChange?(clamped)
    }

    public override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(area); tracking = area
    }
    public override func mouseEntered(with event: NSEvent) { hovered = true; HoverSync.noteHover(self, true); needsDisplay = true }
    public override func mouseExited(with event: NSEvent) { hovered = false; HoverSync.noteHover(self, false); needsDisplay = true }
    public func syncHover() {
        let next = window?.isKeyWindow == true && pointerIsOver
        guard hovered != next else { return }
        hovered = next; HoverSync.noteHover(self, next); needsDisplay = true
    }
    public override func resetCursorRects() { if isEnabled { addCursorRect(bounds, cursor: .resizeLeftRight) } }
}
#endif

#if os(iOS)
/// The Fill bar for UIKit: 32 points tall. Touch or drag anywhere to set the
/// value; a double tap resets to 100 %; VoiceOver adjusts it by 5.
@MainActor public final class UIKitVolumeBar: UIControl {
    public var onChange: ((Int) -> Void)?
    public var label: String { didSet { if label != oldValue { setNeedsDisplay(); updateAccessibility() } } }
    public var accessibleName: String? { didSet { if accessibleName != oldValue { updateAccessibility() } } }
    private var current = VolumeBar.neutral
    private var dragging = false
    private var hovered = false

    /// Set from outside (the model); ignored mid-drag so the finger keeps it.
    public var value: Int {
        get { current }
        set {
            let next = VolumeBar.clamp(newValue)
            guard next != current, !dragging else { return }
            current = next
            updateAccessibility()
            setNeedsDisplay()
        }
    }

    public init(label: String, accessibleName: String? = nil, onChange: ((Int) -> Void)? = nil) {
        self.label = label
        self.accessibleName = accessibleName
        self.onChange = onChange
        super.init(frame: .zero)
        isOpaque = false
        backgroundColor = .clear
        contentMode = .redraw
        isAccessibilityElement = true
        accessibilityTraits = .adjustable
        let reset = UITapGestureRecognizer(target: self, action: #selector(resetToNeutral))
        reset.numberOfTapsRequired = 2
        addGestureRecognizer(reset)
        addGestureRecognizer(UIHoverGestureRecognizer(target: self, action: #selector(hoverChanged(_:))))
        NotificationCenter.default.addObserver(self, selector: #selector(themeChanged),
                                               name: CaperThemeStore.didChangeNotification, object: nil)
        updateAccessibility()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    @objc private func themeChanged() { setNeedsDisplay() }
    @objc private func resetToNeutral() { if isEnabled { commit(VolumeBar.neutral) } }
    @objc private func hoverChanged(_ recognizer: UIHoverGestureRecognizer) {
        let next = recognizer.state == .began || recognizer.state == .changed
        guard next != hovered else { return }
        hovered = next; setNeedsDisplay()
    }

    private func updateAccessibility() {
        accessibilityLabel = accessibleName ?? VolumeBar.accessibilityName(label: label)
        accessibilityValue = VolumeBar.percent(current)
    }

    public override var intrinsicContentSize: CGSize { CGSize(width: UIView.noIntrinsicMetric, height: VolumeBar.touchHeight) }
    public override var isEnabled: Bool { didSet { alpha = isEnabled ? 1 : 0.5; setNeedsDisplay() } }
    public override var canBecomeFocused: Bool { isEnabled }

    public override func draw(_ rect: CGRect) {
        let radius = CaperTheme.Radius.item
        guard bounds.width > radius * 2, bounds.height > radius * 2, let context = UIGraphicsGetCurrentContext() else { return }
        let track = UIBezierPath(roundedRect: bounds, cornerRadius: radius)
        CaperTheme.UI.composer.setFill()
        track.fill()
        VolumeBar.drawFill(in: context, bounds: bounds, clip: track.cgPath, value: current,
                           opacity: VolumeBar.opacity(active: dragging || isFocused, hovered: hovered && isEnabled))
        CaperTheme.UI.text.withAlphaComponent(0.32).setFill()
        UIRectFill(CGRect(x: bounds.midX.rounded(.down), y: 6, width: 1, height: max(0, bounds.height - 12)))
        let rim = UIBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), cornerRadius: radius - 0.5)
        rim.lineWidth = 1
        (isFocused ? CaperTheme.UI.terracottaBright : CaperTheme.UI.borderSubtle).setStroke()
        rim.stroke()

        let percent = NSAttributedString(string: VolumeBar.percent(current), attributes: [
            .font: UIFont.monospacedDigitSystemFont(ofSize: 12, weight: .medium), .foregroundColor: CaperTheme.UI.text,
        ])
        let percentSize = percent.size()
        percent.draw(at: CGPoint(x: bounds.maxX - 8 - percentSize.width, y: ((bounds.height - percentSize.height) / 2).rounded()))
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineBreakMode = .byTruncatingTail
        let name = NSAttributedString(string: label, attributes: [
            .font: UIFont(name: "Figtree-Medium", size: 12) ?? .systemFont(ofSize: 12, weight: .medium),
            .foregroundColor: CaperTheme.UI.text, .paragraphStyle: paragraph,
        ])
        let nameHeight = name.size().height
        name.draw(in: CGRect(x: 8, y: ((bounds.height - nameHeight) / 2).rounded(),
                             width: max(0, bounds.width - 24 - percentSize.width), height: nameHeight))
    }

    private func dragged(_ touch: UITouch) -> Int {
        VolumeBar.dragged(Double(touch.location(in: self).x / max(1, bounds.width)))
    }

    public override func beginTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
        dragging = true
        setNeedsDisplay()
        commit(dragged(touch))
        return true
    }
    public override func continueTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
        commit(dragged(touch))
        return true
    }
    public override func endTracking(_ touch: UITouch?, with event: UIEvent?) {
        dragging = false
        setNeedsDisplay()
    }
    public override func cancelTracking(with event: UIEvent?) {
        dragging = false
        setNeedsDisplay()
    }

    public override func accessibilityIncrement() { commit(current + VolumeBar.step) }
    public override func accessibilityDecrement() { commit(current - VolumeBar.step) }

    /// A hardware keyboard on a focused bar (iPad), as desktop's arrow keys.
    public override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        guard isFocused, isEnabled, let key = presses.first?.key else { super.pressesBegan(presses, with: event); return }
        switch key.keyCode {
        case .keyboardLeftArrow, .keyboardDownArrow: commit(current - VolumeBar.step)
        case .keyboardRightArrow, .keyboardUpArrow: commit(current + VolumeBar.step)
        case .keyboardHome: commit(VolumeBar.minimum)
        case .keyboardEnd: commit(VolumeBar.maximum)
        default: super.pressesBegan(presses, with: event)
        }
    }

    public override func didUpdateFocus(in context: UIFocusUpdateContext, with coordinator: UIFocusAnimationCoordinator) {
        super.didUpdateFocus(in: context, with: coordinator)
        setNeedsDisplay()
    }

    private func commit(_ next: Int) {
        let clamped = VolumeBar.clamp(next)
        guard clamped != current else { return }
        current = clamped
        updateAccessibility()
        setNeedsDisplay()
        onChange?(clamped)
        sendActions(for: .valueChanged)
    }
}
#endif

/// The Fill bar for the SwiftUI app.
struct VolumeFillBar: View {
    let label: String
    var accessibleName: String? = nil
    @Binding var value: Int
    @Environment(\.isEnabled) private var enabled
    @State private var dragging = false
    @State private var hovered = false
    @FocusState private var focused: Bool

    private static func color(_ hex: UInt32) -> Color {
        Color(red: Double((hex >> 16) & 0xFF) / 255, green: Double((hex >> 8) & 0xFF) / 255, blue: Double(hex & 0xFF) / 255)
    }
    private static let palette = Gradient(stops: VolumeBar.stops.map { Gradient.Stop(color: color($0.hex), location: $0.location) })
    #if os(iOS)
    private static let height = VolumeBar.touchHeight
    private static let textSize: CGFloat = 12
    #else
    private static let height = VolumeBar.desktopHeight
    private static let textSize: CGFloat = 11
    #endif

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: CaperTheme.Radius.item, style: .continuous)
        GeometryReader { geometry in
            let width = max(1, geometry.size.width)
            ZStack(alignment: .leading) {
                shape.fill(CaperTheme.composer)
                LinearGradient(gradient: Self.palette, startPoint: .leading, endPoint: .trailing)
                    .opacity(Double(VolumeBar.opacity(active: dragging || focused, hovered: hovered && enabled)))
                    .mask(alignment: .leading) { Rectangle().frame(width: width * VolumeBar.fraction(value)) }
                Rectangle().fill(CaperTheme.text.opacity(0.32))
                    .frame(width: 1, height: max(0, Self.height - 12))
                    .position(x: (width / 2).rounded(.down) + 0.5, y: Self.height / 2)
                HStack(spacing: 8) {
                    Text(label).lineLimit(1)
                    Spacer(minLength: 0)
                    Text(VolumeBar.percent(value)).monospacedDigit()
                }
                .font(CaperTheme.font(Self.textSize, weight: .medium))
                .foregroundStyle(CaperTheme.text)
                .padding(.horizontal, 8)
            }
            .clipShape(shape)
            .overlay(shape.strokeBorder(focused ? CaperTheme.terracottaBright : CaperTheme.borderSubtle, lineWidth: 1))
            .contentShape(shape)
            .gesture(DragGesture(minimumDistance: 0)
                .onChanged { drag in
                    dragging = true
                    let next = VolumeBar.dragged(Double(drag.location.x / width))
                    if next != value { value = next }
                }
                .onEnded { _ in dragging = false })
            .simultaneousGesture(TapGesture(count: 2).onEnded { value = VolumeBar.neutral })
        }
        .frame(height: Self.height)
        .opacity(enabled ? 1 : 0.5)
        .onHover { hovered = $0 }
        .focusable(enabled)
        .focusEffectDisabled()
        .focused($focused)
        .onKeyPress { press in
            guard enabled else { return .ignored }
            switch press.key {
            case .leftArrow, .downArrow: value = VolumeBar.clamp(value - VolumeBar.step)
            case .rightArrow, .upArrow: value = VolumeBar.clamp(value + VolumeBar.step)
            case .home: value = VolumeBar.minimum
            case .end: value = VolumeBar.maximum
            default: return .ignored
            }
            return .handled
        }
        // A real slider to VoiceOver and UI automation, as the sidebar's handle.
        .accessibilityRepresentation {
            Slider(value: Binding(get: { Double(value) }, set: { value = VolumeBar.clamp(Int($0.rounded())) }),
                   in: Double(VolumeBar.minimum)...Double(VolumeBar.maximum), step: Double(VolumeBar.step))
        }
        .accessibilityLabel(accessibleName ?? VolumeBar.accessibilityName(label: label))
        .accessibilityValue(VolumeBar.percent(value))
    }
}
