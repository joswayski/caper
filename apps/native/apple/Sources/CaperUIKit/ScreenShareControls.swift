import CaperCore
import ReplayKit
import UIKit

/// Share your screen in the call drawer. Starting opens the system's broadcast
/// picker with Caper's extension chosen (apps can't start a broadcast
/// themselves); the extension then hands its frames to the call. Stopping
/// ends the share here and the broadcast with it.
@MainActor final class ScreenShareButton {
    private let model: AppModel
    let view: IconButton
    /// The system picker: it must sit in the window to present its sheet, so
    /// it hides inside the button and a tap there presses its own button.
    private let picker = RPSystemBroadcastPickerView(frame: CGRect(x: 0, y: 0, width: 44, height: 44))

    init(model: AppModel) {
        self.model = model
        weak var owner: ScreenShareButton?
        view = IconButton(icon: "screen-share", label: "Share your screen", size: 18, side: 44) { owner?.toggle() }
        owner = self
        picker.preferredExtension = VoiceClient.broadcastExtension
        picker.showsMicrophoneButton = false
        picker.isUserInteractionEnabled = false
        picker.alpha = 0
        picker.accessibilityElementsHidden = true
        view.addSubview(picker)
        view.accessibilityIdentifier = "voice-call-share-screen"
        view.layer.cornerRadius = CaperTheme.Radius.control
    }

    private func toggle() {
        let voice = model.voice
        if voice.screenShare != nil { ScreenSharePresentation.toggle(model); return }
        guard ScreenSharePresentation.canShare(voice), !ScreenSharePresentation.full(model) else { return }
        CaperHaptics.tap()
        picker.subviews.compactMap { $0 as? UIButton }.first?.sendActions(for: .allTouchEvents)
    }

    /// Hidden while joining or when this device or call can't share; dimmed
    /// while every share slot is taken.
    func render(joining: Bool, controlFill: UIColor) {
        let voice = model.voice
        let sharing = voice.screenShare != nil
        view.isHidden = joining || !(sharing || ScreenSharePresentation.canShare(voice))
        guard !view.isHidden else { return }
        let full = !sharing && ScreenSharePresentation.full(model)
        let green = CaperTheme.UI.voiceSessionGreen
        view.setImage(UIKitStyle.icon(sharing ? "screen-share-off" : "screen-share")?.resized(to: 18), for: .normal)
        view.accessibilityLabel = sharing ? "Stop sharing your screen" : "Share your screen"
        view.accessibilityValue = sharing ? "Sharing" : "Off"
        view.tip = ScreenSharePresentation.toggleHelp(model)
        view.accessibilityHint = full ? view.tip : nil
        view.isEnabled = !full
        view.tintColor = sharing ? green : UIKitStyle.text
        view.backgroundColor = sharing ? green.withAlphaComponent(0.14) : controlFill
    }
}

/// "Still sharing your screen?": answer before the countdown ends, or the
/// share stops. Shown over the workspace wherever you are; while Caper is in
/// the background a notification asks the same.
final class ShareCheckView: UIView {
    private let model: AppModel
    private let observer = ModelObserver()
    private let title = UIKitStyle.label("Still sharing your screen?", size: 15, weight: .bold)
    private let detail = UIKitStyle.label(size: 12, color: UIKitStyle.muted)
    private lazy var stop = CaperButton("Stop sharing", kind: .secondary, size: 13) { [weak self] in
        guard let voice = self?.model.voice else { return }
        CaperHaptics.tap(); Task { await voice.stopScreenShare() }
    }
    private lazy var keep = CaperButton("Keep sharing", kind: .primary, size: 13) { [weak self] in
        guard let voice = self?.model.voice else { return }
        CaperHaptics.tap(); Task { await voice.confirmScreenShare() }
    }
    private var timer: Timer?
    private var deadline: Date?

    init(model: AppModel) {
        self.model = model
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = UIKitStyle.raised
        layer.cornerRadius = CaperTheme.Radius.card
        layer.borderWidth = 1
        layer.borderColor = UIColor(VoicePresentation.callAmberBorder).cgColor
        layer.shadowColor = UIColor.black.cgColor
        layer.shadowOpacity = 0.35
        layer.shadowRadius = 12
        layer.shadowOffset = CGSize(width: 0, height: 8)
        title.accessibilityTraits = .header
        detail.numberOfLines = 2
        stop.accessibilityIdentifier = "share-check-stop"
        keep.accessibilityIdentifier = "share-check-keep"
        let buttons = UIStackView(arrangedSubviews: [UIView(), stop, keep])
        buttons.spacing = 8
        buttons.alignment = .center
        let column = UIStackView(arrangedSubviews: [title, detail, buttons])
        column.axis = .vertical
        column.spacing = 4
        column.setCustomSpacing(12, after: detail)
        column.isLayoutMarginsRelativeArrangement = true
        column.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 14, leading: 16, bottom: 14, trailing: 16)
        column.translatesAutoresizingMaskIntoConstraints = false
        addSubview(column)
        NSLayoutConstraint.activate([
            column.topAnchor.constraint(equalTo: topAnchor), column.bottomAnchor.constraint(equalTo: bottomAnchor),
            column.leadingAnchor.constraint(equalTo: leadingAnchor), column.trailingAnchor.constraint(equalTo: trailingAnchor),
        ])
        accessibilityIdentifier = "share-check"
        isHidden = true
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { timer?.invalidate() }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil { observer.start { [weak self] in self?.render() } } else { observer.stop(); timer?.invalidate(); timer = nil }
    }

    private func render() {
        let next = model.voice.screenShare?.checkDeadline
        let arrived = next != nil && deadline == nil
        deadline = next
        isHidden = next == nil
        timer?.invalidate(); timer = nil
        guard next != nil else { return }
        tick()
        timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.tick() } }
        guard arrived else { return }
        superview?.bringSubviewToFront(self)
        UIAccessibility.post(notification: .screenChanged, argument: title)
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

    private func tick() {
        guard let deadline else { return }
        detail.text = ScreenSharePresentation.checkDetail(deadline: deadline, now: Date())
    }
}
