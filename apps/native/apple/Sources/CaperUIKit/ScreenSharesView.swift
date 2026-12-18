import UIKit
import CaperCore

/// Screen shares in your call, above its conversation: a Watch card per share,
/// a viewer for each one you watch, your own share with Stop sharing, and why
/// it ended. Leaving the conversation stops watching. There's no self-preview:
/// it would show this screen inside itself.
final class ScreenSharesView: UIStackView {
    private let model: AppModel
    private let observer = ModelObserver()
    private let notice = UIKitStyle.label(size: 12, color: UIKitStyle.muted)
    private var cards: [String: ScreenShareCard] = [:]
    private var viewers: [String: ScreenViewer] = [:]
    /// Presents the full-screen viewer.
    var present: ((UIViewController) -> Void)?

    init(model: AppModel) {
        self.model = model
        super.init(frame: .zero)
        axis = .vertical; spacing = 8
        translatesAutoresizingMaskIntoConstraints = false
        notice.numberOfLines = 0; notice.accessibilityIdentifier = "screen-share-notice"
        accessibilityIdentifier = "screen-shares"
        isHidden = true
    }
    required init(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil { observer.start { [weak self] in self?.render() } } else { observer.stop() }
    }

    private func render() {
        let voice = model.voice
        let here = ScreenSharePresentation.here(model)
        // Unwatched shares cost no bandwidth: leaving the call's conversation stops watching.
        if !here, !voice.watching.isEmpty { Task { await voice.unwatchAllScreens() } }
        let sharers = here ? ScreenSharePresentation.sharers(model) : []
        let text = here ? voice.screenShareNotice : nil
        isHidden = sharers.isEmpty && text == nil
        isLayoutMarginsRelativeArrangement = !isHidden
        directionalLayoutMargins = isHidden ? .zero : NSDirectionalEdgeInsets(top: 8, leading: 12, bottom: 4, trailing: 12)
        notice.text = text
        var views: [UIView] = text == nil ? [] : [notice]
        var nextCards: [String: ScreenShareCard] = [:], nextViewers: [String: ScreenViewer] = [:]
        for sharer in sharers {
            if sharer.watching && !sharer.isSelf {
                let viewer = viewers[sharer.id] ?? ScreenViewer(voice: voice, id: sharer.id) { [weak self] name in
                    self?.present?(ScreenFullScreenController(voice: voice, participantID: sharer.id, name: name))
                }
                viewer.update(name: sharer.name)
                nextViewers[sharer.id] = viewer; views.append(viewer)
            } else {
                let card = cards[sharer.id] ?? ScreenShareCard(voice: voice, id: sharer.id)
                card.update(sharer)
                nextCards[sharer.id] = card; views.append(card)
            }
        }
        for viewer in viewers.values where nextViewers.values.allSatisfy({ $0 !== viewer }) { viewer.detach() }
        cards = nextCards; viewers = nextViewers
        if arrangedSubviews != views {
            arrangedSubviews.forEach { $0.removeFromSuperview() }
            views.forEach(addArrangedSubview)
        }
    }
}

/// "Sam is sharing their screen · Watch".
private final class ScreenShareCard: UIView {
    private let voice: VoiceClient
    private let id: String
    private let text = UIKitStyle.label(size: 13)
    private var isSelf = false
    private lazy var action = CaperButton("Watch", kind: .primary, size: 12) { [weak self] in
        guard let self else { return }
        CaperHaptics.tap()
        if self.isSelf { Task { await self.voice.stopScreenShare() } }
        else { Task { await self.voice.watchScreen(participantID: self.id) } }
    }

    init(voice: VoiceClient, id: String) {
        self.voice = voice; self.id = id
        super.init(frame: .zero)
        backgroundColor = UIKitStyle.raised
        layer.cornerRadius = CaperTheme.Radius.card
        layer.borderWidth = 1; layer.borderColor = UIKitStyle.border.cgColor
        let icon = UIImageView(image: UIImage(systemName: "display"))
        icon.tintColor = UIColor(CaperTheme.voiceSessionGreen); icon.isAccessibilityElement = false
        icon.setContentHuggingPriority(.required, for: .horizontal)
        text.numberOfLines = 2
        action.setContentHuggingPriority(.required, for: .horizontal)
        action.setContentCompressionResistancePriority(.required, for: .horizontal)
        let row = UIStackView(arrangedSubviews: [icon, text, action])
        row.spacing = 10; row.alignment = .center; row.translatesAutoresizingMaskIntoConstraints = false
        addSubview(row)
        NSLayoutConstraint.activate([
            row.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12), row.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -8),
            row.topAnchor.constraint(equalTo: topAnchor, constant: 6), row.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -6),
            heightAnchor.constraint(greaterThanOrEqualToConstant: 56),
        ])
        accessibilityIdentifier = "screen-share-card-\(id)"
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func update(_ sharer: ScreenSharer) {
        isSelf = sharer.isSelf
        let words = ScreenSharePresentation.cardText(sharer)
        let line = NSMutableAttributedString(string: words.name, attributes: [.font: UIKitStyle.font(13, .bold)])
        line.append(NSAttributedString(string: words.rest, attributes: [.font: UIKitStyle.font(13)]))
        text.attributedText = line
        action.setTitle(sharer.isSelf ? "Stop sharing" : "Watch")
        action.accessibilityLabel = sharer.isSelf ? "Stop sharing" : "Watch \(sharer.name)’s screen"
        action.accessibilityIdentifier = sharer.isSelf ? "screen-share-stop" : "screen-share-watch-\(id)"
    }
}

/// A watched share inline: its picture, the sharer's name, Full screen and Stop watching.
private final class ScreenViewer: UIView {
    private let voice: VoiceClient
    private let id: String
    private let video = ScreenVideoView()
    private let waiting = UIKitStyle.label(size: 12, color: UIColor.white.withAlphaComponent(0.7))
    private let name = UIKitStyle.label(size: 12, weight: .bold)
    private let full = UIButton(type: .system)
    private var shownName = ""

    init(voice: VoiceClient, id: String, openFullScreen: @escaping (String) -> Void) {
        self.voice = voice; self.id = id
        super.init(frame: .zero)
        let stage = UIColor(red: 9 / 255, green: 10 / 255, blue: 12 / 255, alpha: 1)
        let dock = UIColor(red: 18 / 255, green: 19 / 255, blue: 23 / 255, alpha: 0.88)
        let ink = UIColor(red: 244 / 255, green: 244 / 255, blue: 246 / 255, alpha: 1)
        backgroundColor = stage
        layer.cornerRadius = CaperTheme.Radius.card
        layer.borderWidth = 1; layer.borderColor = UIKitStyle.border.cgColor
        clipsToBounds = true
        video.translatesAutoresizingMaskIntoConstraints = false
        waiting.textAlignment = .center; waiting.numberOfLines = 2
        let dot = UIView(); dot.backgroundColor = UIColor(CaperTheme.voiceSessionGreen); dot.layer.cornerRadius = 3.5
        dot.translatesAutoresizingMaskIntoConstraints = false
        name.textColor = ink
        full.setImage(UIImage(systemName: "arrow.up.left.and.arrow.down.right"), for: .normal)
        full.tintColor = ink
        full.addAction(UIAction { [weak self] _ in guard let self else { return }; openFullScreen(self.shownName) }, for: .primaryActionTriggered)
        let close = IconButton(icon: "x", label: "Stop watching", size: 16, side: 40) { [weak self] in
            guard let self else { return }
            Task { await self.voice.unwatchScreen(participantID: self.id) }
        }
        close.tintColor = ink
        close.accessibilityIdentifier = "screen-view-close-\(id)"
        full.accessibilityIdentifier = "screen-view-full-screen-\(id)"
        let caption = UIStackView(arrangedSubviews: [dot, name, full, close])
        caption.spacing = 6; caption.alignment = .center; caption.backgroundColor = dock
        caption.layer.cornerRadius = CaperTheme.Radius.popover
        caption.layer.borderWidth = 1; caption.layer.borderColor = UIColor.white.withAlphaComponent(0.12).cgColor
        caption.isLayoutMarginsRelativeArrangement = true
        caption.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 0, leading: 12, bottom: 0, trailing: 4)
        caption.translatesAutoresizingMaskIntoConstraints = false
        [video, waiting, caption].forEach { addSubview($0) }
        waiting.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            video.topAnchor.constraint(equalTo: topAnchor), video.leadingAnchor.constraint(equalTo: leadingAnchor),
            video.trailingAnchor.constraint(equalTo: trailingAnchor), video.bottomAnchor.constraint(equalTo: bottomAnchor),
            video.heightAnchor.constraint(equalTo: video.widthAnchor, multiplier: 9.0 / 16.0),
            waiting.centerYAnchor.constraint(equalTo: video.centerYAnchor),
            waiting.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12), waiting.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
            caption.centerXAnchor.constraint(equalTo: centerXAnchor),
            caption.leadingAnchor.constraint(greaterThanOrEqualTo: leadingAnchor, constant: 10),
            caption.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -10),
            caption.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -10),
            caption.heightAnchor.constraint(equalToConstant: 42),
            dot.widthAnchor.constraint(equalToConstant: 7), dot.heightAnchor.constraint(equalToConstant: 7),
            full.widthAnchor.constraint(equalToConstant: 40), full.heightAnchor.constraint(equalToConstant: 40),
        ])
        name.setContentHuggingPriority(.defaultLow, for: .horizontal)
        video.receivingChanged = { [weak self] receiving in self?.waiting.isHidden = receiving }
        video.show(participantID: id, voice: voice)
        let twice = UITapGestureRecognizer(target: self, action: #selector(doubleTapped))
        twice.numberOfTapsRequired = 2
        addGestureRecognizer(twice)
        self.openFullScreen = openFullScreen
        accessibilityIdentifier = "screen-view-\(id)"
    }
    private var openFullScreen: ((String) -> Void)?
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    @objc private func doubleTapped() { openFullScreen?(shownName) }

    func update(name value: String) {
        shownName = value
        name.text = value
        waiting.text = "Connecting to \(value)’s screen…"
        video.accessibilityLabel = "\(value)’s screen"
        full.accessibilityLabel = "Show \(value)’s screen full screen"
    }
    func detach() { video.show(participantID: nil, voice: nil) }
}

/// A watched share filling the screen, with Close.
private final class ScreenFullScreenController: UIViewController {
    private let voice: VoiceClient
    private let participantID: String
    private let name: String
    private let video = ScreenVideoView()
    private let observer = ModelObserver()

    init(voice: VoiceClient, participantID: String, name: String) {
        self.voice = voice; self.participantID = participantID; self.name = name
        super.init(nibName: nil, bundle: nil)
        // Over the conversation, which keeps watching underneath.
        modalPresentationStyle = .overFullScreen
        modalTransitionStyle = .crossDissolve
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override var prefersStatusBarHidden: Bool { true }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        view.accessibilityIdentifier = "screen-view-full"
        video.translatesAutoresizingMaskIntoConstraints = false
        video.isAccessibilityElement = true; video.accessibilityLabel = "\(name)’s screen"
        view.addSubview(video)
        let close = IconButton(icon: "x", label: "Close", size: 18, side: 44) { [weak self] in self?.dismiss(animated: !UIKitStyle.reduceMotion) }
        close.tintColor = .white; close.backgroundColor = UIColor.black.withAlphaComponent(0.5); close.layer.cornerRadius = 22
        close.accessibilityIdentifier = "screen-view-full-close"
        view.addSubview(close)
        NSLayoutConstraint.activate([
            video.topAnchor.constraint(equalTo: view.topAnchor), video.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            video.leadingAnchor.constraint(equalTo: view.leadingAnchor), video.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            close.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 8),
            close.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor, constant: -8),
        ])
        video.show(participantID: participantID, voice: voice)
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        // Closes itself once the share ends or is no longer watched.
        observer.start { [weak self] in
            guard let self else { return }
            if !self.voice.watching.contains(self.participantID) { self.dismiss(animated: false) }
        }
    }
    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated); observer.stop()
        video.show(participantID: nil, voice: nil)
    }
}
