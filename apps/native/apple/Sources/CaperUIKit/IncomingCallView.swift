import CaperCore
import UIKit

/// A DM call ringing you: the caller's face and name in a card over the top of
/// the workspace, with Decline and Accept. It arrives with the short fade and
/// drop (instant with Reduce Motion) and leaves at once: on either button,
/// when you join that call another way, or when it rings out.
final class IncomingCallView: UIView {
    private let model: AppModel
    private let observer = ModelObserver()
    private let avatar = AvatarView(side: 40)
    private let title = UIKitStyle.label(size: 15, weight: .bold)
    private let detail = UIKitStyle.label(size: 12, color: UIKitStyle.muted)
    private lazy var decline: IconButton = {
        let button = IconButton(icon: "phone-off", label: "Decline", size: 20, side: 48) { [weak self] in self?.model.dismissIncomingCall() }
        button.tintColor = UIKitStyle.voiceOff
        button.backgroundColor = UIKitStyle.voiceOff.withAlphaComponent(0.12)
        button.layer.cornerRadius = 24
        button.accessibilityIdentifier = "incoming-call-decline"
        return button
    }()
    private lazy var accept: IconButton = {
        let button = IconButton(icon: "phone", label: "Accept", size: 20, side: 48) { [weak self] in
            guard let model = self?.model else { return }
            Task { await model.acceptIncomingCall() }
        }
        button.tintColor = UIKitStyle.onAction
        button.backgroundColor = UIColor(CaperTheme.voiceSessionGreen)
        button.layer.cornerRadius = 24
        button.accessibilityIdentifier = "incoming-call-accept"
        return button
    }()
    private var shownID: String?

    init(model: AppModel) {
        self.model = model
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = UIKitStyle.raised
        layer.cornerRadius = 18
        layer.cornerCurve = .continuous
        layer.borderWidth = 1
        layer.borderColor = UIColor(VoicePresentation.callBorder).cgColor
        layer.shadowColor = UIColor.black.cgColor
        layer.shadowOpacity = 0.35
        layer.shadowRadius = 12
        layer.shadowOffset = CGSize(width: 0, height: 8)
        title.lineBreakMode = .byTruncatingTail
        detail.lineBreakMode = .byTruncatingTail
        let texts = UIStackView(arrangedSubviews: [title, detail])
        texts.axis = .vertical
        texts.spacing = 2
        texts.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let row = UIStackView(arrangedSubviews: [avatar, texts, decline, accept])
        row.spacing = 12
        row.alignment = .center
        row.setCustomSpacing(10, after: decline)
        row.isLayoutMarginsRelativeArrangement = true
        row.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 12, leading: 14, bottom: 12, trailing: 12)
        row.translatesAutoresizingMaskIntoConstraints = false
        addSubview(row)
        NSLayoutConstraint.activate([
            row.topAnchor.constraint(equalTo: topAnchor),
            row.bottomAnchor.constraint(equalTo: bottomAnchor),
            row.leadingAnchor.constraint(equalTo: leadingAnchor),
            row.trailingAnchor.constraint(equalTo: trailingAnchor),
        ])
        accessibilityIdentifier = "incoming-call"
        accessibilityElements = [texts, decline, accept]
        texts.isAccessibilityElement = true
        isHidden = true
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil { observer.start { [weak self] in self?.render() } } else { observer.stop() }
    }

    private func render() {
        guard let call = model.incomingCall else { shownID = nil; isHidden = true; return }
        // The DM's peer (or the caller among a group's members) shows their picture.
        let conversation = model.directMessages.first { $0.id == call.conversationID }
        let caller = conversation?.people.first { $0.id == call.callerID }
        avatar.show(name: call.callerName, avatarID: caller?.avatarId ?? call.callerAvatarID, picture: caller?.avatarPicture)
        title.text = call.title
        detail.text = call.body
        (title.superview as? UIStackView)?.accessibilityLabel = "Incoming call. \(call.body)"
        accept.accessibilityLabel = "Accept call from \(call.callerName)"
        decline.accessibilityLabel = "Decline call from \(call.callerName)"
        guard shownID != call.id else { return }
        shownID = call.id
        isHidden = false
        superview?.bringSubviewToFront(self)
        UIAccessibility.post(notification: .announcement, argument: call.body)
        layer.removeAnimation(forKey: "entrance")
        guard !UIKitStyle.reduceMotion else { return }
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 0; fade.toValue = 1
        let drop = CABasicAnimation(keyPath: "transform.translation.y")
        drop.fromValue = -8; drop.toValue = 0
        let entrance = CAAnimationGroup()
        entrance.animations = [fade, drop]
        entrance.duration = UIKitStyle.motionFast
        entrance.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
        layer.add(entrance, forKey: "entrance")
    }

    override func accessibilityPerformEscape() -> Bool {
        model.dismissIncomingCall()
        return true
    }
}
