import AppKit
import CaperCore

/// Screen shares in your call, above its conversation: a Watch card per share
/// (Stop sharing for your own), a viewer for each one you watch, and why your
/// share ended. Leaving the conversation stops watching (web's screensHere).
@MainActor final class NativeScreenShares: NativeView {
    private let model: AppModel
    private let observation = NativeObservation()
    private let notice = NativeStyle.label("", size: 12)
    private var cards: [String: NativeShareCard] = [:]
    private var viewers: [String: NativeScreenViewer] = [:]
    private var order: [NSView] = []
    private var fullScreen: NativeScreenWindow?
    private var shownHeight: CGFloat = 0
    var changed: (() -> Void)?

    init(model: AppModel) {
        self.model = model
        super.init()
        notice.textColor = NativeStyle.muted
        notice.lineBreakMode = .byWordWrapping; notice.maximumNumberOfLines = 0
        notice.setAccessibilityIdentifier("screen-share-notice")
        addSubview(notice)
        setAccessibilityElement(true); setAccessibilityRole(.group)
        setAccessibilityLabel("Screen shares"); setAccessibilityIdentifier("screen-shares")
        isHidden = true
        observation.start { [weak self] in self?.render() }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private func render() {
        let voice = model.voice
        let here = ScreenSharePresentation.here(model)
        // Unwatched shares cost no bandwidth: leaving the call's conversation stops watching.
        if !here, !voice.watching.isEmpty { Task { await voice.unwatchAllScreens() } }
        let sharers = here ? ScreenSharePresentation.sharers(model) : []
        let text = here ? voice.screenShareNotice ?? "" : ""
        isHidden = sharers.isEmpty && text.isEmpty
        notice.stringValue = text; notice.isHidden = text.isEmpty
        var nextCards: [String: NativeShareCard] = [:], nextViewers: [String: NativeScreenViewer] = [:]
        order = []
        for sharer in sharers {
            if sharer.watching && !sharer.isSelf {
                let viewer = viewers[sharer.id] ?? NativeScreenViewer(voice: voice, id: sharer.id) { [weak self] in
                    self?.openFullScreen(sharer.id)
                }
                viewer.update(name: sharer.name)
                nextViewers[sharer.id] = viewer; order.append(viewer)
            } else {
                let card = cards[sharer.id] ?? NativeShareCard(voice: voice, id: sharer.id)
                card.update(sharer)
                nextCards[sharer.id] = card; order.append(card)
            }
        }
        for view in cards.values.map({ $0 as NSView }) + viewers.values.map({ $0 as NSView }) where !order.contains(where: { $0 === view }) {
            (view as? NativeScreenViewer)?.detach()
            view.removeFromSuperview()
        }
        for view in order where view.superview == nil { addSubview(view) }
        cards = nextCards; viewers = nextViewers
        if let fullScreen, !voice.watching.contains(fullScreen.participantID) { fullScreen.close() }
        setAccessibilityChildren([notice] + order)
        needsLayout = true
        let next = height(width: bounds.width, available: superview?.bounds.height ?? 600)
        if next != shownHeight { shownHeight = next; changed?() }
    }

    private func viewerHeight(width: CGFloat, available: CGFloat) -> CGFloat {
        min(max(160, width * 9 / 16 + 40), max(160, available * 0.55))
    }

    /// The panel's height at a width, given the pane's height for its viewers.
    func height(width: CGFloat, available: CGFloat) -> CGFloat {
        guard !isHidden else { return 0 }
        let inner = max(1, width - 40)
        var height: CGFloat = 8
        if !notice.isHidden { height += textHeight(width: inner) + 8 }
        for view in order { height += (view is NativeScreenViewer ? viewerHeight(width: inner, available: available) : 48) + 8 }
        return height
    }

    private func textHeight(width: CGFloat) -> CGFloat {
        ceil(notice.attributedStringValue.boundingRect(with: NSSize(width: width, height: .greatestFiniteMagnitude),
                                                       options: [.usesLineFragmentOrigin, .usesFontLeading]).height) + 2
    }

    override func layout() {
        super.layout()
        let inner = max(1, bounds.width - 40)
        let available = superview?.bounds.height ?? 600
        var y: CGFloat = 8
        if !notice.isHidden {
            let height = textHeight(width: inner)
            notice.frame = NSRect(x: 20, y: y, width: inner, height: height); y += height + 8
        }
        for view in order {
            let height = view is NativeScreenViewer ? viewerHeight(width: inner, available: available) : 48
            view.frame = NSRect(x: 20, y: y, width: inner, height: height); y += height + 8
        }
    }

    private func openFullScreen(_ id: String) {
        fullScreen?.close()
        let name = ScreenSharePresentation.sharers(model).first { $0.id == id }?.name ?? "Guest"
        let window = NativeScreenWindow(voice: model.voice, participantID: id, name: name)
        window.closed = { [weak self, weak window] in if self?.fullScreen === window { self?.fullScreen = nil } }
        fullScreen = window
        window.present()
    }
}

/// "Sam is sharing their screen · Watch", or your own share's "Stop sharing".
@MainActor private final class NativeShareCard: NativeView {
    private let voice: VoiceClient
    private let id: String
    private let icon = NSImageView()
    private let text = NativeStyle.label("", size: 13)
    private var isSelf = false
    private lazy var action = NativeButton("Watch", primary: true) { [weak self] in
        guard let self else { return }
        CaperHaptics.tap()
        if self.isSelf { Task { await self.voice.stopScreenShare() } }
        else { Task { await self.voice.watchScreen(participantID: self.id) } }
    }

    init(voice: VoiceClient, id: String) {
        self.voice = voice; self.id = id
        super.init(NativeStyle.raised)
        layer?.cornerRadius = CaperTheme.Radius.card
        layer?.borderWidth = 1
        icon.image = NSImage(systemSymbolName: "display", accessibilityDescription: nil)
        icon.contentTintColor = NativeStyle.voiceSessionGreen
        icon.setAccessibilityElement(false)
        action.font = NativeStyle.font(12, bold: true)
        [icon, text, action].forEach { addSubview($0) }
        setAccessibilityElement(true); setAccessibilityRole(.group)
        setAccessibilityIdentifier("screen-share-card-\(id)")
        applyTheme()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func applyTheme() {
        super.applyTheme()
        layer?.borderColor = NativeStyle.border.cgColor
    }

    func update(_ sharer: ScreenSharer) {
        isSelf = sharer.isSelf
        let words = ScreenSharePresentation.cardText(sharer)
        let line = NSMutableAttributedString(string: words.name, attributes: [.font: NativeStyle.font(13, bold: true), .foregroundColor: NativeStyle.text])
        line.append(NSAttributedString(string: words.rest, attributes: [.font: NativeStyle.font(13), .foregroundColor: NativeStyle.text]))
        text.attributedStringValue = line
        setAccessibilityLabel(words.name + words.rest)
        action.title = sharer.isSelf ? "Stop sharing" : "Watch"
        action.setAccessibilityLabel(sharer.isSelf ? "Stop sharing" : "Watch \(sharer.name)’s screen")
        action.setAccessibilityIdentifier(sharer.isSelf ? "screen-share-stop" : "screen-share-watch-\(id)")
        // Your own share's Stop sharing is secondary, as web's.
        action.contentTintColor = sharer.isSelf ? NativeStyle.text : NativeStyle.onAction
        action.layer?.backgroundColor = (sharer.isSelf ? NativeStyle.composer : NativeStyle.action).cgColor
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let buttonWidth = max(76, ceil(action.fittingSize.width) + 24)
        icon.frame = NSRect(x: 12, y: (bounds.height - 18) / 2, width: 18, height: 18)
        action.frame = NSRect(x: bounds.width - 8 - buttonWidth, y: 8, width: buttonWidth, height: bounds.height - 16)
        text.frame = NSRect(x: 40, y: (bounds.height - 18) / 2, width: max(0, action.frame.minX - 48), height: 18)
    }
}

/// A watched share inline: its picture, the sharer's name, Full screen and Stop watching.
@MainActor private final class NativeScreenViewer: NativeView {
    private let voice: VoiceClient
    private let id: String
    private let video = ScreenVideoView()
    private let waiting = NativeStyle.label("", size: 12)
    private let caption = NativeView()
    private let dot = CALayer()
    private let name = NativeStyle.label("", size: 12, bold: true)
    private let openFullScreen: () -> Void
    private lazy var full = NativeButton.icon("Full screen", symbol: "arrow.up.left.and.arrow.down.right") { [weak self] in self?.openFullScreen() }
    private lazy var close = NativeButton.icon("Stop watching", symbol: "xmark") { [weak self] in
        guard let self else { return }
        Task { await self.voice.unwatchScreen(participantID: self.id) }
    }

    init(voice: VoiceClient, id: String, openFullScreen: @escaping () -> Void) {
        self.voice = voice; self.id = id; self.openFullScreen = openFullScreen
        super.init(NSColor.black)
        layer?.cornerRadius = CaperTheme.Radius.card
        layer?.masksToBounds = true
        waiting.textColor = NSColor.white.withAlphaComponent(0.7); waiting.alignment = .center
        caption.layer?.backgroundColor = NativeStyle.raised.cgColor
        dot.backgroundColor = NativeStyle.voiceSessionGreen.cgColor; dot.cornerRadius = 3.5
        caption.layer?.addSublayer(dot)
        [name, full, close].forEach { caption.addSubview($0) }
        [video, waiting, caption].forEach { addSubview($0) }
        full.setAccessibilityIdentifier("screen-view-full-screen-\(id)")
        close.setAccessibilityIdentifier("screen-view-close-\(id)")
        video.receivingChanged = { [weak self] receiving in self?.waiting.isHidden = receiving }
        video.show(participantID: id, voice: voice)
        setAccessibilityElement(true); setAccessibilityRole(.group)
        setAccessibilityIdentifier("screen-view-\(id)")
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func update(name value: String) {
        name.stringValue = value
        waiting.stringValue = "Connecting to \(value)’s screen…"
        setAccessibilityLabel("\(value)’s screen")
        full.setAccessibilityLabel("Show \(value)’s screen full screen")
        close.setAccessibilityLabel("Stop watching \(value)’s screen")
    }
    func detach() { video.show(participantID: nil, voice: nil) }

    override func mouseDown(with event: NSEvent) {
        if event.clickCount == 2 { openFullScreen() } else { super.mouseDown(with: event) }
    }

    override func layout() {
        super.layout()
        let captionHeight: CGFloat = 40
        video.frame = NSRect(x: 0, y: 0, width: bounds.width, height: max(0, bounds.height - captionHeight))
        waiting.frame = NSRect(x: 12, y: video.frame.midY - 10, width: max(0, bounds.width - 24), height: 20)
        caption.frame = NSRect(x: 0, y: bounds.height - captionHeight, width: bounds.width, height: captionHeight)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        dot.frame = NSRect(x: 12, y: 16.5, width: 7, height: 7)
        CATransaction.commit()
        close.frame = NSRect(x: caption.bounds.width - 36, y: 6, width: 28, height: 28)
        full.frame = NSRect(x: close.frame.minX - 32, y: 6, width: 28, height: 28)
        name.frame = NSRect(x: 26, y: 11, width: max(0, full.frame.minX - 34), height: 18)
    }
}

/// A watched share filling the screen; leaving full screen or Escape closes it.
@MainActor final class NativeScreenWindow: NSWindow, NSWindowDelegate {
    let participantID: String
    private let video = ScreenVideoView()
    var closed: (() -> Void)?

    init(voice: VoiceClient, participantID: String, name: String) {
        self.participantID = participantID
        super.init(contentRect: NSRect(x: 0, y: 0, width: 1280, height: 720),
                   styleMask: [.titled, .closable, .resizable, .fullSizeContentView], backing: .buffered, defer: false)
        title = "\(name)’s screen"
        isReleasedWhenClosed = false
        collectionBehavior = [.fullScreenPrimary]
        backgroundColor = .black
        contentView = video
        delegate = self
        video.show(participantID: participantID, voice: voice)
        setAccessibilityIdentifier("screen-view-window")
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func present() {
        center()
        makeKeyAndOrderFront(nil)
        toggleFullScreen(nil)
    }

    override func cancelOperation(_ sender: Any?) { close() }
    func windowDidExitFullScreen(_ notification: Notification) { close() }
    func windowWillClose(_ notification: Notification) {
        video.show(participantID: nil, voice: nil)
        closed?(); closed = nil
    }
}

/// "Still sharing your screen?": answer before the countdown ends, or the
/// share stops. Shown over the workspace wherever you are.
@MainActor final class NativeShareCheckCard: NativeView {
    private let model: AppModel
    private let observation = NativeObservation()
    private let title = NativeStyle.label("Still sharing your screen?", size: 14, bold: true)
    private let detail = NativeStyle.label("", size: 12)
    private var timer: Timer?
    private var deadline: Date?
    private lazy var stop = NativeButton("Stop sharing") { [weak self] in
        guard let voice = self?.model.voice else { return }
        Task { await voice.stopScreenShare() }
    }
    private lazy var keep = NativeButton("Keep sharing", primary: true) { [weak self] in
        guard let voice = self?.model.voice else { return }
        Task { await voice.confirmScreenShare() }
    }
    static let size = NSSize(width: 380, height: 104)

    init(model: AppModel) {
        self.model = model
        super.init(NativeStyle.raised)
        layer?.cornerRadius = CaperTheme.Radius.card
        layer?.borderWidth = 1
        let lift = NSShadow()
        lift.shadowColor = NSColor.black.withAlphaComponent(0.35)
        lift.shadowBlurRadius = 24
        lift.shadowOffset = NSSize(width: 0, height: -8)
        shadow = lift
        detail.textColor = NativeStyle.muted
        detail.lineBreakMode = .byWordWrapping; detail.maximumNumberOfLines = 2
        [stop, keep].forEach { $0.font = NativeStyle.font(12, bold: true) }
        stop.setAccessibilityIdentifier("share-check-stop")
        keep.setAccessibilityIdentifier("share-check-keep")
        [title, detail, stop, keep].forEach { addSubview($0) }
        setAccessibilityElement(true); setAccessibilityRole(.group)
        setAccessibilityLabel("Still sharing your screen?")
        setAccessibilityIdentifier("share-check")
        isHidden = true
        applyTheme()
        observation.start { [weak self] in self?.render() }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    deinit { timer?.invalidate() }

    override func applyTheme() {
        super.applyTheme()
        layer?.borderColor = CaperThemeStore.callAmberBorderColor.cgColor
    }

    private func render() {
        let next = model.voice.screenShare?.checkDeadline
        let arrived = next != nil && deadline == nil
        deadline = next
        isHidden = next == nil
        timer?.invalidate(); timer = nil
        guard next != nil else { return }
        tick()
        let timer = Timer(timeInterval: 1, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.tick() } }
        RunLoop.main.add(timer, forMode: .common); self.timer = timer
        if arrived {
            NSAccessibility.post(element: self, notification: .announcementRequested,
                                 userInfo: [.announcement: "Still sharing your screen?", .priority: NSAccessibilityPriorityLevel.high.rawValue])
            window?.makeFirstResponder(keep)
        }
    }

    private func tick() {
        guard let deadline else { return }
        detail.stringValue = ScreenSharePresentation.checkDetail(deadline: deadline, now: Date())
    }

    override func layout() {
        super.layout()
        title.frame = NSRect(x: 16, y: 14, width: bounds.width - 32, height: 20)
        detail.frame = NSRect(x: 16, y: 36, width: bounds.width - 32, height: 18)
        let keepWidth = max(110, ceil(keep.fittingSize.width) + 24)
        let stopWidth = max(110, ceil(stop.fittingSize.width) + 24)
        keep.frame = NSRect(x: bounds.width - 16 - keepWidth, y: bounds.height - 44, width: keepWidth, height: 32)
        stop.frame = NSRect(x: keep.frame.minX - 8 - stopWidth, y: keep.frame.minY, width: stopWidth, height: 32)
    }
}
