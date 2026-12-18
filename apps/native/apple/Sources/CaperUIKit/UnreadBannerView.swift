import CaperCore
import UIKit

/// Web's "3 unread messages" banner (`UnreadBanner`), floating 10 points
/// below the timeline's top: the count, a primary "Jump to unread" (or "Load
/// unread") and "Mark as read". At most 520 points wide, and the timeline's
/// width less 24. It fades in and leaves at once.
final class UnreadBannerView: UIView {
    private let label = UIKitStyle.label("", size: 13, weight: .medium)
    let jumpButton = UIButton(type: .custom)
    let readButton = UIButton(type: .custom)
    private(set) var banner: UnreadBanner?

    init(jump: @escaping () -> Void, read: @escaping () -> Void) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = UIKitStyle.raised
        layer.cornerRadius = CaperTheme.Radius.control
        layer.borderWidth = 1
        layer.borderColor = UIKitStyle.terracotta.cgColor
        layer.shadowColor = UIColor.black.cgColor
        layer.shadowOpacity = 0.28
        layer.shadowRadius = 8
        layer.shadowOffset = CGSize(width: 0, height: 4)
        isAccessibilityElement = false
        accessibilityContainerType = .semanticGroup
        accessibilityLabel = UnreadBanner.name
        accessibilityIdentifier = "unread-banner"

        label.numberOfLines = 1
        label.lineBreakMode = .byTruncatingTail
        label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        label.setContentHuggingPriority(.defaultLow, for: .horizontal)

        configure(jumpButton, title: UnreadBanner.jump, primary: true, identifier: "unread-banner-jump")
        configure(readButton, title: UnreadBanner.markRead, primary: false, identifier: "unread-banner-read")
        jumpButton.addAction(UIAction { _ in jump() }, for: .primaryActionTriggered)
        readButton.addAction(UIAction { _ in read() }, for: .primaryActionTriggered)

        let stack = UIStackView(arrangedSubviews: [label, jumpButton, readButton])
        stack.axis = .horizontal
        stack.alignment = .center
        stack.spacing = 6
        stack.setCustomSpacing(12, after: label)
        stack.isLayoutMarginsRelativeArrangement = true
        stack.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 6, leading: 14, bottom: 6, trailing: 8)
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: topAnchor),
            stack.bottomAnchor.constraint(equalTo: bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: trailingAnchor),
            // Touch targets, taller than web's 28 points.
            jumpButton.heightAnchor.constraint(greaterThanOrEqualToConstant: 36),
            readButton.heightAnchor.constraint(greaterThanOrEqualToConstant: 36),
        ])
        isHidden = true
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private func configure(_ button: UIButton, title: String, primary: Bool, identifier: String) {
        var configuration = primary ? UIButton.Configuration.filled() : UIButton.Configuration.plain()
        configuration.cornerStyle = .fixed
        configuration.background.cornerRadius = CaperTheme.Radius.item
        configuration.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 10, bottom: 0, trailing: 10)
        if !primary {
            configuration.background.strokeColor = UIKitStyle.border
            configuration.background.strokeWidth = 1
        }
        button.configuration = configuration
        button.configurationUpdateHandler = { button in
            if primary {
                // Disabled while an older page loads: neutral chrome, as web.
                button.configuration?.baseBackgroundColor = !button.isEnabled ? UIKitStyle.hoverWash
                    : button.isHighlighted ? UIKitStyle.actionPress : UIKitStyle.action
                button.configuration?.baseForegroundColor = button.isEnabled ? UIKitStyle.onAction : UIKitStyle.muted
            } else {
                button.configuration?.baseForegroundColor = button.isHighlighted ? UIKitStyle.text : UIKitStyle.muted
                button.configuration?.background.backgroundColor = button.isHighlighted ? UIKitStyle.hoverWash : .clear
            }
        }
        setTitle(button, title)
        button.accessibilityIdentifier = identifier
        button.setContentHuggingPriority(.required, for: .horizontal)
        button.setContentCompressionResistancePriority(.required, for: .horizontal)
    }

    private func setTitle(_ button: UIButton, _ text: String) {
        var title = AttributeContainer()
        title.uiKit.font = UIKitStyle.font(12, .bold)
        button.configuration?.attributedTitle = AttributedString(text, attributes: title)
        button.accessibilityLabel = text
        button.setNeedsUpdateConfiguration()
    }

    /// Floats 10 points below `timeline`'s top, centered.
    func attach(over timeline: UIView, in container: UIView) {
        container.addSubview(self)
        NSLayoutConstraint.activate([
            topAnchor.constraint(equalTo: timeline.topAnchor, constant: 10),
            centerXAnchor.constraint(equalTo: timeline.centerXAnchor),
            widthAnchor.constraint(lessThanOrEqualTo: timeline.widthAnchor, constant: -24),
            widthAnchor.constraint(lessThanOrEqualToConstant: 520),
            // As wide as it may be, as web's strip.
            widthAnchor.constraint(equalToConstant: 520).withPriority(.defaultLow),
        ])
    }

    func update(_ next: UnreadBanner?) {
        guard next != banner else { return }
        let appearing = banner == nil && next != nil
        banner = next
        if let next {
            label.text = next.text
            setTitle(jumpButton, next.button)
            jumpButton.isEnabled = next.enabled
        }
        isHidden = next == nil
        layer.removeAnimation(forKey: "entrance")
        guard appearing, !UIKitStyle.reduceMotion else { return }
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 0; fade.toValue = 1
        fade.duration = UIKitStyle.motionFast
        fade.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
        layer.add(fade, forKey: "entrance")
    }
}
