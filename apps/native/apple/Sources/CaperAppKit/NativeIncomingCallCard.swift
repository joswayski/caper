import AppKit
import CaperCore

/// A DM call ringing you: the caller's face and name over the top of the
/// workspace, with Decline and Accept. It arrives with the short fade and
/// drop (instant with Reduce Motion) and leaves at once: on either button,
/// when you join that call another way, or when it rings out.
@MainActor final class NativeIncomingCallCard: NativeView {
    private let model: AppModel
    private let observation = NativeObservation()
    private let avatar = NativeAvatar()
    private let title = NativeStyle.label("", size: 14, bold: true)
    private let detail = NativeStyle.label("", size: 12)
    private lazy var decline = NativeButton("Decline") { [weak self] in self?.model.dismissIncomingCall() }
    private lazy var accept = NativeButton("Accept", primary: true) { [weak self] in
        guard let model = self?.model else { return }
        Task { await model.acceptIncomingCall() }
    }
    private var shownID: String?
    static let size = NSSize(width: 360, height: 76)

    init(model: AppModel) {
        self.model = model
        super.init(NativeStyle.raised)
        layer?.cornerRadius = CaperTheme.Radius.card
        layer?.borderWidth = 1
        layer?.borderColor = CaperThemeStore.callBorderColor.cgColor
        let lift = NSShadow()
        lift.shadowColor = NSColor.black.withAlphaComponent(0.35)
        lift.shadowBlurRadius = 24
        lift.shadowOffset = NSSize(width: 0, height: -8)
        shadow = lift
        detail.textColor = NativeStyle.muted
        decline.font = NativeStyle.font(12, bold: true)
        decline.contentTintColor = NSColor(VoicePresentation.disconnect)
        decline.layer?.backgroundColor = NSColor(VoicePresentation.disconnect).withAlphaComponent(0.12).cgColor
        accept.font = NativeStyle.font(12, bold: true)
        decline.setAccessibilityIdentifier("incoming-call-decline")
        accept.setAccessibilityIdentifier("incoming-call-accept")
        [avatar, title, detail, decline, accept].forEach { addSubview($0) }
        setAccessibilityElement(true); setAccessibilityRole(.group)
        setAccessibilityIdentifier("incoming-call")
        isHidden = true
        observation.start { [weak self] in self?.render() }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func applyTheme() {
        super.applyTheme()
        layer?.borderColor = CaperThemeStore.callBorderColor.cgColor
        title.textColor = NativeStyle.text
        detail.textColor = NativeStyle.muted
    }

    private func render() {
        let call = model.incomingCall
        guard let call else { shownID = nil; isHidden = true; return }
        // The DM's peer (or the caller among a group's members) shows their picture.
        let conversation = model.directMessages.first { $0.id == call.conversationID }
        let caller = conversation?.people.first { $0.id == call.callerID }
        avatar.update(name: call.callerName, avatarId: caller?.avatarId ?? call.callerAvatarID, picture: caller?.avatarPicture)
        title.stringValue = call.title
        detail.stringValue = call.body
        accept.setAccessibilityLabel("Accept call from \(call.callerName)")
        decline.setAccessibilityLabel("Decline call from \(call.callerName)")
        setAccessibilityLabel("Incoming call. \(call.body)")
        needsLayout = true
        guard shownID != call.id else { return }
        shownID = call.id
        isHidden = false
        superview?.needsLayout = true
        NSAccessibility.post(element: self, notification: .announcementRequested, userInfo: [
            .announcement: call.body, .priority: NSAccessibilityPriorityLevel.high.rawValue,
        ])
        layer?.removeAnimation(forKey: "entrance")
        guard !CaperAccessibility.reduceMotion, let layer else { return }
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 0; fade.toValue = 1
        let drop = CABasicAnimation(keyPath: "transform.translation.y")
        drop.fromValue = -8; drop.toValue = 0
        let entrance = CAAnimationGroup()
        entrance.animations = [fade, drop]; entrance.duration = 0.14
        entrance.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
        layer.add(entrance, forKey: "entrance")
    }

    override func layout() {
        super.layout()
        let height = bounds.height, width = bounds.width
        avatar.frame = NSRect(x: 14, y: (height - 40) / 2, width: 40, height: 40)
        let acceptWidth: CGFloat = 76, declineWidth: CGFloat = 76
        accept.frame = NSRect(x: width - 14 - acceptWidth, y: (height - 32) / 2, width: acceptWidth, height: 32)
        decline.frame = NSRect(x: accept.frame.minX - 8 - declineWidth, y: (height - 32) / 2, width: declineWidth, height: 32)
        let textX = avatar.frame.maxX + 12, textWidth = max(0, decline.frame.minX - 10 - textX)
        title.frame = NSRect(x: textX, y: height / 2 - 20, width: textWidth, height: 20)
        detail.frame = NSRect(x: textX, y: height / 2 + 1, width: textWidth, height: 18)
    }

    override func cancelOperation(_ sender: Any?) { model.dismissIncomingCall() }
}
