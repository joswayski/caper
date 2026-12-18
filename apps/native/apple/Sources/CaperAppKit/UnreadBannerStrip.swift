import AppKit
import CaperCore

/// Web's "3 unread messages" banner (`UnreadBanner`), floating 10 points
/// below the history's top: the count, a primary "Jump to unread" (or "Load
/// unread") and "Mark as read". The host sizes it with `size(maxWidth:)`, at
/// most 520 points wide. It fades in and leaves at once.
@MainActor final class UnreadBannerStrip: NativeView {
    let jump: NativeButton
    let read: NativeButton
    private let label = NativeStyle.label("", size: 13, bold: false)
    private(set) var banner: UnreadBanner?
    private static let buttonHeight: CGFloat = 28

    init(jump: @escaping () -> Void, read: @escaping () -> Void) {
        self.jump = NativeButton(UnreadBanner.jump, primary: true, action: jump)
        self.read = NativeButton(UnreadBanner.markRead, action: read)
        super.init(NativeStyle.raised)
        layer?.cornerRadius = CaperTheme.Radius.control
        layer?.borderWidth = 1
        label.lineBreakMode = .byTruncatingTail
        label.maximumNumberOfLines = 1
        for button in [self.jump, self.read] { button.font = NativeStyle.font(12, bold: true) }
        let lift = NSShadow()
        lift.shadowColor = NSColor.black.withAlphaComponent(0.28)
        lift.shadowBlurRadius = 16
        lift.shadowOffset = NSSize(width: 0, height: -4)
        shadow = lift
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(UnreadBanner.name)
        setAccessibilityIdentifier("unread-banner")
        self.jump.setAccessibilityIdentifier("unread-banner-jump")
        self.read.setAccessibilityIdentifier("unread-banner-read")
        [label, self.jump, self.read].forEach { addSubview($0) }
        isHidden = true
        render()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func applyTheme() {
        super.applyTheme()
        render()
    }

    func update(_ next: UnreadBanner?) {
        guard next != banner else { return }
        let appearing = banner == nil && next != nil
        banner = next
        render()
        isHidden = next == nil
        layer?.removeAnimation(forKey: "entrance")
        guard appearing, !CaperAccessibility.reduceMotion, let layer else { return }
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 0; fade.toValue = 1; fade.duration = 0.14
        fade.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
        layer.add(fade, forKey: "entrance")
    }

    private func render() {
        label.stringValue = banner?.text ?? ""
        label.textColor = NativeStyle.text
        layer?.borderColor = NativeStyle.accent.cgColor
        if let banner {
            jump.title = banner.button
            jump.setAccessibilityLabel(banner.button)
            jump.isEnabled = banner.enabled
        }
        needsLayout = true
    }

    private func width(_ button: NativeButton) -> CGFloat {
        ceil((button.title as NSString).size(withAttributes: [.font: NativeStyle.font(12, bold: true)]).width) + 20
    }

    /// As wide as it may be, up to 520 points: 14 before the label, 12 after
    /// it, 6 between the buttons and 8 after them.
    func size(maxWidth: CGFloat) -> NSSize {
        NSSize(width: min(520, maxWidth), height: Self.buttonHeight + 12)
    }

    override func layout() {
        super.layout()
        let readWidth = width(read), jumpWidth = width(jump)
        let y = (bounds.height - Self.buttonHeight) / 2
        read.frame = NSRect(x: bounds.width - 8 - readWidth, y: y, width: readWidth, height: Self.buttonHeight)
        jump.frame = NSRect(x: read.frame.minX - 6 - jumpWidth, y: y, width: jumpWidth, height: Self.buttonHeight)
        let textHeight = ceil(label.intrinsicContentSize.height)
        label.frame = NSRect(x: 14, y: (bounds.height - textHeight) / 2, width: max(0, jump.frame.minX - 12 - 14), height: textHeight)
    }
}
