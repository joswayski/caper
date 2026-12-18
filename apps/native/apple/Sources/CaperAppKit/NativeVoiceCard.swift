import AppKit
import CaperCore

/// A2 attached voice drawer docked inside the top of the bottom account panel:
/// pure neutral surface matching the account card, fixed two-line header
/// (`#channel` over flat status dot, emerald timer or amber status, and
/// cross-space name), flat Share + soft red-wash Disconnect, and a compact
/// clickable others-only participant strip (zero duplicate self-profile).
@MainActor final class NativeVoiceDrawer: NativeView {
    var changed: (() -> Void)?
    private let model: AppModel
    private let panels: NativeVoicePanels
    private let observation = NativeObservation()
    private let dotLayer = CALayer()
    private lazy var channelButton: NativeButton = {
        let button = NativeButton("") { [weak self] in
            guard let self else { return }
            Task { await self.model.openVoiceContext() }
        }
        button.layer?.backgroundColor = NSColor.clear.cgColor
        button.showsDefaultHover = true
        button.setAccessibilityIdentifier("voice-call-channel")
        return button
    }()
    private let titleLabel = NativeStyle.label("", size: 12.5, bold: true)
    private let clockLabel = NativeStyle.label("", size: 11)
    private let statusLabel = NativeStyle.label("", size: 11, bold: false)
    private let timerSepLabel = NativeStyle.label("·", size: 11)
    private let spaceSepLabel = NativeStyle.label("·", size: 11)
    private let spaceLabel = NativeStyle.label("", size: 11)
    private lazy var share: NativeButton = NativeButton.icon("Share your screen", symbol: "display") { [weak self] in
        guard let self else { return }
        // Starting asks about sound first, as the desktop pickers do.
        let voice = self.model.voice
        if voice.screenShare == nil, ScreenSharePresentation.canShare(voice), !ScreenSharePresentation.full(self.model) {
            self.panels.shareOptions(from: self.share)
        } else {
            ScreenSharePresentation.toggle(self.model)
        }
    }
    private lazy var leave = NativeButton.icon("Disconnect", symbol: "phone.down.fill") { [weak self] in
        guard let self else { return }; VoicePresentation.leave(self.model)
    }
    private let othersDivider = CALayer()
    private lazy var othersButton: NativeButton = {
        let button = NativeButton("") { [weak self] in
            guard let self else { return }
            self.panels.participants(from: self.othersButton, expanding: nil)
        }
        button.layer?.backgroundColor = NSColor.clear.cgColor
        button.showsDefaultHover = true
        button.setAccessibilityIdentifier("voice-drawer-others")
        return button
    }()
    private var otherFaces: [String: NativeDrawerAvatar] = [:]
    private var otherFaceOrder: [NativeDrawerAvatar] = []
    private let othersOverflow = NativeStyle.label("", size: 10, bold: true)
    private let othersNames = NativeStyle.label("", size: 11)
    private let othersCue = NativeStyle.label("Volume ⌄", size: 11)
    private var timer: Timer?
    private lazy var visibility = AppKitWindowVisibility { [weak self] in self?.updateClock(); self?.updateTimer() }
    private var startedAt: Double?
    private var active = false
    private var pending = false
    private var isJoining = false
    private var isLeaving = false
    private var showSpace = false
    private var hasStatusLine = false
    private var otherPeople: [CallPerson] = []
    private var previousHeight: CGFloat = 0

    var isActive: Bool { active }
    var isPending: Bool { pending }

    init(model: AppModel, panels: NativeVoicePanels) {
        self.model = model
        self.panels = panels
        super.init()
        dotLayer.cornerRadius = 3
        layer?.addSublayer(dotLayer)
        layer?.addSublayer(othersDivider)
        [channelButton, titleLabel, clockLabel, statusLabel, timerSepLabel, spaceSepLabel, spaceLabel, share, leave,
         othersButton, othersOverflow, othersNames, othersCue].forEach { addSubview($0) }
        [titleLabel, clockLabel, timerSepLabel, spaceSepLabel, spaceLabel, othersOverflow, othersNames, othersCue].forEach {
            $0.setAccessibilityElement(false)
        }
        titleLabel.usesSingleLineMode = true
        titleLabel.lineBreakMode = .byTruncatingTail
        clockLabel.font = .monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        clockLabel.setAccessibilityLabel("Voice session duration")
        statusLabel.font = NativeStyle.font(11, bold: false)
        statusLabel.usesSingleLineMode = true
        statusLabel.lineBreakMode = .byTruncatingTail
        statusLabel.setAccessibilityIdentifier("voice-call-status")
        timerSepLabel.textColor = NativeStyle.muted
        spaceSepLabel.textColor = NativeStyle.muted
        spaceLabel.usesSingleLineMode = true
        spaceLabel.lineBreakMode = .byTruncatingTail
        spaceLabel.textColor = NativeStyle.muted
        othersOverflow.alignment = .center
        othersOverflow.wantsLayer = true
        othersOverflow.layer?.backgroundColor = NativeStyle.raised.cgColor
        othersOverflow.layer?.cornerRadius = 9
        othersNames.usesSingleLineMode = true
        othersNames.textColor = NativeStyle.muted
        othersCue.usesSingleLineMode = true
        othersCue.textColor = NativeStyle.muted
        othersCue.alignment = .right
        share.setAccessibilityIdentifier("voice-call-share")
        share.showsDefaultHover = true
        leave.setAccessibilityIdentifier("voice-call-leave")
        leave.mutesAtRest = false
        leave.font = NativeStyle.font(11, bold: false)
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityIdentifier("voice-call-card")
        isHidden = true
        observation.start { [weak self] in self?.render() }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    deinit { timer?.invalidate() }

    override func applyTheme() {
        super.applyTheme()
        render()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        visibility.track(window)
        updateTimer()
    }

    override func rightMouseDown(with event: NSEvent) {
        if active { panels.participants(from: self, expanding: nil) }
        else { super.rightMouseDown(with: event) }
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        guard let hit = super.hitTest(point) else { return nil }
        if hit === share || hit === leave || hit === othersButton || hit === channelButton { return hit }
        let local = convert(point, from: superview)
        if !othersButton.isHidden, othersButton.frame.contains(local) { return othersButton }
        if channelButton.frame.contains(local) { return channelButton }
        return self
    }

    func height(width: CGFloat) -> CGFloat {
        guard active else { return 0 }
        // Fixed two-line header (`#channel` over status, timer, and optional space name)
        // keeps one constant height across every call phase and space switch.
        let headerHeight: CGFloat = 50
        let othersHeight: CGFloat = (!isJoining && !otherPeople.isEmpty) ? 32 : 0
        return headerHeight + othersHeight
    }

    private func render() {
        let wasActive = active
        let wasPending = pending
        active = VoicePresentation.active(model.voice)
        let context = model.voice.context
        let pendingText = active ? VoicePresentation.pending(model.voice) : nil
        isJoining = active && model.voice.phase == .joining
        isLeaving = active && model.voice.phase == .leaving
        pending = active && (model.voice.phase == .joining || model.voice.phase == .reconnecting)
        startedAt = active ? VoicePresentation.startedAt(model) : nil
        // ZERO duplicate self-profile: keep only other participants in the drawer strip.
        otherPeople = active ? VoicePresentation.people(model).filter { !$0.isSelf } : []
        let ring = active && pendingText == nil ? model.voice.ring : nil
        let statusText = pendingText ?? ring?.label
        hasStatusLine = statusText != nil
        let quietStatus = isLeaving || ring == .noAnswer
        let elsewhere = active && context.map { !$0.direct && !$0.spaceID.isEmpty && $0.spaceID != model.detail?.space.id } == true
        showSpace = elsewhere && !(context?.spaceName.isEmpty ?? true)

        isHidden = !active
        guard active, let context else {
            dotLayer.removeAnimation(forKey: "pulse")
            updateTimer()
            if wasActive != active || wasPending != pending || previousHeight != 0 {
                previousHeight = 0
                changed?()
            }
            return
        }

        let place = context.label
        setAccessibilityLabel("Your call in \(place)")
        titleLabel.stringValue = place
        titleLabel.textColor = NativeStyle.text
        let channelLabel = showSpace ? "\(place) · \(context.spaceName)" : place
        channelButton.setAccessibilityLabel(channelLabel)
        channelButton.toolTip = channelLabel

        let showFallbackLive = !hasStatusLine && (isJoining || isLeaving || startedAt == nil)
        statusLabel.isHidden = !hasStatusLine && !showFallbackLive
        statusLabel.stringValue = statusText ?? (showFallbackLive ? "In voice" : "")
        statusLabel.textColor = quietStatus ? NativeStyle.muted
            : pending ? NSColor(VoicePresentation.connecting)
            : (ring == .calling || showFallbackLive) ? NativeStyle.voiceSessionGreen : NativeStyle.muted

        spaceLabel.isHidden = !showSpace
        spaceLabel.stringValue = showSpace ? context.spaceName : ""
        spaceLabel.textColor = NativeStyle.muted
        timerSepLabel.textColor = NativeStyle.muted
        spaceSepLabel.textColor = NativeStyle.muted

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let dotColor = (quietStatus ? NativeStyle.muted
            : pending ? NSColor(VoicePresentation.connecting)
            : NSColor(CaperTheme.voiceSessionGreen)).cgColor
        dotLayer.backgroundColor = dotColor
        othersDivider.backgroundColor = NativeStyle.border.cgColor
        CATransaction.commit()

        // Pulses only while connecting or reconnecting; a connected call's dot holds a steady flat green.
        if pending, !CaperAccessibility.reduceMotion {
            if dotLayer.animation(forKey: "pulse") == nil {
                let pulse = CABasicAnimation(keyPath: "opacity")
                pulse.fromValue = 1.0
                pulse.toValue = 0.35
                pulse.duration = 0.7
                pulse.autoreverses = true
                pulse.repeatCount = .infinity
                pulse.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
                dotLayer.add(pulse, forKey: "pulse")
            }
        } else {
            dotLayer.removeAnimation(forKey: "pulse")
            dotLayer.opacity = 1
        }

        updateShareButton()
        leave.title = isJoining ? "Cancel" : ""
        leave.image = isJoining ? nil : NSImage(systemSymbolName: "phone.down.fill", accessibilityDescription: nil)
        leave.imagePosition = isJoining ? .noImage : .imageOnly
        leave.alignment = .center
        leave.setAccessibilityLabel("Disconnect")
        leave.toolTip = isJoining ? "Cancel join" : "Disconnect"
        leave.contentTintColor = isJoining ? NativeStyle.muted : NSColor(VoicePresentation.disconnect)
        leave.layer?.cornerRadius = CaperTheme.Radius.item
        leave.layer?.backgroundColor = (isJoining ? NativeStyle.hoverWash : NSColor(VoicePresentation.disconnect).withAlphaComponent(0.15)).cgColor
        leave.layer?.borderWidth = 0

        let showOthers = !isJoining && !otherPeople.isEmpty
        othersButton.isHidden = !showOthers
        othersDivider.isHidden = !showOthers
        othersNames.isHidden = !showOthers
        othersCue.isHidden = !showOthers
        othersOverflow.isHidden = !showOthers || otherPeople.count <= 4
        if showOthers {
            let names = LiveNow.names(otherPeople.map(\.name))
            othersNames.stringValue = names
            othersOverflow.stringValue = "+\(max(0, otherPeople.count - 4))"
            othersOverflow.layer?.backgroundColor = NativeStyle.raised.cgColor
            othersButton.setAccessibilityLabel("Others in \(place): \(names). Open volume controls")
            othersButton.toolTip = "Volume & participants"
        }
        updateOtherFaces(visible: showOthers)
        updateClock()
        updateTimer()
        needsLayout = true

        let nextHeight = height(width: max(200, bounds.width))
        if wasActive != active || wasPending != pending || nextHeight != previousHeight {
            previousHeight = nextHeight
            changed?()
        }
    }

    private func updateShareButton() {
        let sharing = model.voice.screenShare != nil
        share.isHidden = isJoining || !(sharing || ScreenSharePresentation.canShare(model.voice))
        guard !share.isHidden else { return }
        let full = ScreenSharePresentation.full(model)
        share.image = NSImage(systemSymbolName: sharing ? "rectangle.slash" : "display", accessibilityDescription: nil)
        share.setAccessibilityLabel(sharing ? "Stop sharing your screen" : "Share your screen")
        share.setAccessibilityValue(sharing ? "Sharing" : "Off")
        share.toolTip = ScreenSharePresentation.toggleHelp(model)
        share.isEnabled = sharing || !full
        let liveGreen = NativeStyle.voiceSessionGreen
        share.contentTintColor = sharing ? liveGreen : NativeStyle.muted
        share.layer?.cornerRadius = CaperTheme.Radius.item
        share.layer?.backgroundColor = (sharing ? liveGreen.withAlphaComponent(0.14) : NSColor.clear).cgColor
        share.layer?.borderWidth = 0
    }

    private func updateOtherFaces(visible: Bool) {
        var next: [String: NativeDrawerAvatar] = [:]
        otherFaceOrder = []
        if visible {
            for person in otherPeople.prefix(4) {
                let face = otherFaces[person.id] ?? NativeDrawerAvatar()
                face.update(person)
                next[person.id] = face
                otherFaceOrder.append(face)
            }
        }
        for face in otherFaces.values where !next.values.contains(where: { $0 === face }) { face.removeFromSuperview() }
        otherFaces = next
        for face in otherFaceOrder where face.superview == nil { addSubview(face) }
    }

    private func updateTimer() {
        guard visibility.visible, active, startedAt != nil, !isJoining, !isLeaving else { timer?.invalidate(); timer = nil; return }
        guard timer == nil else { return }
        let timer = Timer(timeInterval: 1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.updateClock() }
        }
        timer.tolerance = 0.2
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    private func updateClock() {
        let hide = !active || isJoining || isLeaving || startedAt == nil
        clockLabel.isHidden = hide
        clockLabel.textColor = (active && model.voice.phase == .reconnecting)
            ? NativeStyle.muted
            : NSColor(CaperTheme.voiceSessionGreen)
        clockLabel.stringValue = hide ? "" : (startedAt.map { VoicePresentation.duration(startedAt: $0, now: .now) } ?? "")
        clockLabel.setAccessibilityValue(clockLabel.stringValue)
        timerSepLabel.isHidden = hide || statusLabel.isHidden
        spaceSepLabel.isHidden = !showSpace || (hide && statusLabel.isHidden)
        needsLayout = true
    }

    override func layout() {
        super.layout()
        guard active else { return }
        let headerHeight: CGFloat = 50
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let leaveWidth: CGFloat = isJoining ? 56 : 28
        let shareWidth: CGFloat = share.isHidden ? 0 : 28
        let actionsWidth = leaveWidth + (shareWidth > 0 ? shareWidth + 4 : 0)
        let buttonY = ((headerHeight - 28) / 2).rounded()
        leave.frame = NSRect(x: bounds.width - 8 - leaveWidth, y: buttonY, width: leaveWidth, height: 28)
        share.frame = NSRect(x: leave.frame.minX - 4 - shareWidth, y: buttonY, width: shareWidth, height: 28)

        let targetWidth = max(0, bounds.width - 12 - actionsWidth - 8)
        channelButton.frame = NSRect(x: 4, y: 4, width: max(0, targetWidth), height: headerHeight - 8)

        let textLeft: CGFloat = 12
        let textRight = max(textLeft, channelButton.frame.maxX - 4)
        titleLabel.frame = NSRect(x: textLeft, y: 8, width: max(0, textRight - textLeft), height: 17)

        let metaY: CGFloat = 27
        dotLayer.frame = NSRect(x: textLeft, y: metaY + 4.5, width: 6, height: 6)
        var x = textLeft + 11
        if !statusLabel.isHidden {
            let statusW = ceil(statusLabel.cell?.cellSize.width ?? 0) + 2
            let fit = max(0, min(statusW, textRight - x))
            statusLabel.frame = NSRect(x: x, y: metaY, width: fit, height: 15)
            x += fit + 4
        }
        if !timerSepLabel.isHidden {
            let sepW = ceil(timerSepLabel.cell?.cellSize.width ?? 0) + 2
            timerSepLabel.frame = NSRect(x: x, y: metaY, width: min(sepW, max(0, textRight - x)), height: 15)
            x += sepW + 4
        }
        if !clockLabel.isHidden {
            let clockW = ceil(clockLabel.cell?.cellSize.width ?? 0) + 4
            let fit = max(0, min(clockW, textRight - x))
            clockLabel.frame = NSRect(x: x, y: metaY, width: fit, height: 15)
            x += fit + 4
        }
        if !spaceSepLabel.isHidden {
            let sepW = ceil(spaceSepLabel.cell?.cellSize.width ?? 0) + 2
            spaceSepLabel.frame = NSRect(x: x, y: metaY, width: min(sepW, max(0, textRight - x)), height: 15)
            x += sepW + 4
        }
        if showSpace {
            spaceLabel.frame = NSRect(x: x, y: metaY, width: max(0, textRight - x), height: 15)
        }

        if !othersButton.isHidden {
            othersDivider.frame = NSRect(x: 8, y: headerHeight, width: max(0, bounds.width - 16), height: 1)
            othersButton.frame = NSRect(x: 4, y: headerHeight + 2, width: max(0, bounds.width - 8), height: 28)
            let faceY = headerHeight + 6
            var x: CGFloat = 10
            for (index, face) in otherFaceOrder.enumerated() {
                face.frame = NSRect(x: x + CGFloat(index) * 15, y: faceY, width: 20, height: 20)
            }
            if !otherFaceOrder.isEmpty {
                x += CGFloat(otherFaceOrder.count - 1) * 15 + 22
            }
            if !othersOverflow.isHidden {
                let overflowW = max(18, ceil(othersOverflow.cell?.cellSize.width ?? 0) + 8)
                othersOverflow.frame = NSRect(x: x, y: faceY + 1, width: overflowW, height: 18)
                x += overflowW + 4
            } else {
                x += 2
            }
            let cueW = ceil(othersCue.cell?.cellSize.width ?? 0) + 4
            othersCue.frame = NSRect(x: bounds.width - 10 - cueW, y: headerHeight + 8, width: cueW, height: 15)
            othersNames.frame = NSRect(x: x, y: headerHeight + 8, width: max(0, othersCue.frame.minX - x - 6), height: 15)
        }
        CATransaction.commit()
    }
}

/// Decorative compact avatar inside the attached voice drawer's others strip.
@MainActor private final class NativeDrawerAvatar: NativeView {
    private let avatar = NativeAvatar()
    private let ring = CALayer()
    private var rounded = false

    init() {
        super.init()
        addSubview(avatar)
        layer?.addSublayer(ring)
        ring.borderWidth = 1.5
        ring.borderColor = NativeStyle.voiceSessionGreen.cgColor
        ring.isHidden = true
        setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func applyTheme() {
        super.applyTheme()
        ring.borderColor = NativeStyle.voiceSessionGreen.cgColor
    }
    func update(_ person: CallPerson) {
        rounded = person.picture != nil
        avatar.update(name: person.name, avatarId: person.avatarID, picture: person.picture)
        ring.isHidden = !person.speaking
        needsLayout = true
    }
    override func layout() {
        super.layout()
        avatar.frame = bounds.insetBy(dx: 1.5, dy: 1.5)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        ring.frame = bounds
        ring.cornerRadius = rounded ? ProfilePicturePolicy.cornerRadius(side: bounds.width) : bounds.width / 2
        CATransaction.commit()
    }
}

/// B1 channel wrapper: keeps the channel title row strictly free of avatars and
/// live-count shift (ZERO hover slide), and renders a compact, 16pt-indented
/// nested presence sub-row beneath any live channel (both own call and other rooms).
@MainActor final class NativeVoiceCard: NativeView {
    let heading: NSView
    var changed: (() -> Void)?
    private let model: AppModel
    private let channelID: String
    private let panels: NativeVoicePanels
    private let openChat: () -> Void
    private let observation = NativeObservation()
    private let subRow = NativeView()
    private let accentBar = CALayer()
    private let state = NativeStyle.label("", size: 11)
    private let roomOverflow = NativeStyle.label("", size: 10, bold: true)
    private var timer: Timer?
    private var availability: Task<Void, Never>?
    private lazy var visibility = AppKitWindowVisibility { [weak self] in self?.updateSummary(); self?.updateTimer() }
    private var startedAt: Double?
    private var own = false
    private var live = false
    private var people: [CallPerson] = []
    private var occupants: [VoiceSpectator] = []
    private var faces: [String: NativeVoiceFace] = [:]
    private var faceOrder: [NativeVoiceFace] = []
    private var previousHeight: CGFloat = 32
    lazy var join = NativeButton("Join") { [weak self] in
        guard let self, let channel = self.channel else { return }
        ChannelVoiceAction(model: self.model, channel: channel).join()
    }
    private var channel: Channel? {
        model.detail?.channels.first { $0.id == channelID } ?? (model.visitChannel?.id == channelID ? model.visitChannel : nil)
            ?? (model.directCallChannel?.id == channelID ? model.directCallChannel : nil)
    }
    private var isJoining: Bool { own && model.voice.phase == .joining }

    init(model: AppModel, channelID: String, heading: NSView, panels: NativeVoicePanels, openChat: @escaping () -> Void) {
        self.model = model
        self.channelID = channelID
        self.heading = heading
        self.panels = panels
        self.openChat = openChat
        super.init()
        tracksHover = true
        addSubview(heading)
        addSubview(subRow)
        addSubview(join)
        subRow.layer?.cornerRadius = CaperTheme.Radius.item
        subRow.layer?.addSublayer(accentBar)
        accentBar.cornerRadius = 1
        [state, roomOverflow].forEach { subRow.addSubview($0) }
        roomOverflow.alignment = .center
        roomOverflow.wantsLayer = true
        roomOverflow.layer?.backgroundColor = NativeStyle.raised.cgColor
        roomOverflow.layer?.cornerRadius = 9
        roomOverflow.setAccessibilityIdentifier("room-faces-more")
        state.usesSingleLineMode = true
        state.lineBreakMode = .byTruncatingTail
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        join.font = NativeStyle.font(11, bold: true)
        join.focusChanged = { [weak self] focused in
            self?.updateJoinVisibility(focused: focused)
            if focused { self?.prepareJoin() }
        }
        observation.start { [weak self] in self?.render() }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    deinit { timer?.invalidate(); availability?.cancel() }

    override func applyTheme() {
        super.applyTheme()
        render()
    }

    private func render() {
        let wasLive = live
        own = model.voice.isActive(channelID: channelID)
        people = own ? VoicePresentation.people(model) : []
        occupants = own ? [] : VoicePresentation.occupants(model, channelID: channelID)
        live = own || !occupants.isEmpty
        startedAt = own ? VoicePresentation.startedAt(model)
            : model.voicePresence.sessionStartedAt(for: channelID) ?? model.visitVoicePresence.sessionStartedAt(for: channelID)
            ?? model.directCallPresence.sessionStartedAt(for: channelID)
        let pending = own ? VoicePresentation.pending(model.voice) : nil
        let row = heading as? NavigationRow
        row?.inCallCard = false

        subRow.isHidden = !live
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        if live {
            if own {
                // The washes carry their own faint alpha; withAlphaComponent would replace it
                // and paint the row solid green.
                subRow.layer?.backgroundColor = (pending != nil
                    ? CaperThemeStore.callAmberWashColor
                    : CaperThemeStore.callTopWashColor).cgColor
                accentBar.backgroundColor = (pending != nil
                    ? NSColor(VoicePresentation.connecting)
                    : NativeStyle.voiceSessionGreen).cgColor
            } else {
                subRow.layer?.backgroundColor = (isHovered ? NativeStyle.hoverWash : NSColor.clear).cgColor
                accentBar.backgroundColor = NativeStyle.border.cgColor
            }
        } else {
            subRow.layer?.backgroundColor = NSColor.clear.cgColor
        }
        CATransaction.commit()

        setAccessibilityIdentifier(own ? "own-voice-channel-\(channelID)" : live ? "live-room-\(channelID)" : "")
        setAccessibilityHelp(own ? "Open volume controls" : nil)
        setAccessibilityCustomActions(own ? [NSAccessibilityCustomAction(name: "Open volume controls", handler: { [weak self] in
            guard let self else { return false }
            self.panels.volume(from: self.subRow); return true
        })] : [])
        if let channel {
            let action = ChannelVoiceAction(model: model, channel: channel)
            join.isHidden = own
            join.title = live ? action.title : ""
            join.image = live ? nil : NSImage(systemSymbolName: "headphones", accessibilityDescription: nil)
            join.imagePosition = live ? .noImage : .imageOnly
            join.isEnabled = action.enabled
            join.setAccessibilityLabel(action.description)
            join.toolTip = action.help
            join.setAccessibilityIdentifier("\(live ? "live-join" : "channel-voice")-\(channelID)")
            join.contentTintColor = live && !action.switches ? NativeStyle.onAction : NativeStyle.text
            join.layer?.backgroundColor = live ? (action.switches ? NativeStyle.composer : NativeStyle.action).cgColor : NSColor.clear.cgColor
            join.layer?.cornerRadius = live ? 11 : CaperTheme.Radius.control
            if action.busy { join.alphaValue = 1 }
        } else {
            join.isHidden = true
        }
        updateJoinVisibility()
        updateSummary()
        updateTimer()
        needsLayout = true

        let nextHeight = height(width: max(200, bounds.width))
        if wasLive != live || nextHeight != previousHeight {
            previousHeight = nextHeight
            changed?()
            if wasLive != live && live && window != nil && !CaperAccessibility.reduceMotion {
                let fade = CABasicAnimation(keyPath: "opacity")
                fade.fromValue = 0; fade.toValue = 1; fade.duration = 0.14
                fade.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
                subRow.layer?.add(fade, forKey: "entrance")
            }
        }
    }

    private func updateSummary() {
        guard live else { state.stringValue = ""; return }
        if own {
            let pending = VoicePresentation.pending(model.voice)
            let ring = pending == nil ? model.voice.ring : nil
            if let pending {
                state.stringValue = pending
                state.textColor = NSColor(VoicePresentation.connecting)
            } else if let ring {
                state.stringValue = ring.label
                state.textColor = ring == .calling ? NativeStyle.voiceSessionGreen : NativeStyle.muted
            } else if people.count <= 1 {
                state.stringValue = "In voice"
                state.textColor = NativeStyle.voiceSessionGreen
            } else {
                let names = people.map { $0.isSelf ? "You" : $0.name }
                state.stringValue = LiveNow.names(names)
                state.textColor = NativeStyle.voiceSessionGreen
            }
        } else {
            state.stringValue = LiveNow.roomNames(occupants)
            state.textColor = NativeStyle.muted
        }
        state.toolTip = state.stringValue.isEmpty ? nil : state.stringValue
    }

    func height(width: CGFloat) -> CGFloat {
        live ? 64 : 32
    }

    override func layout() {
        super.layout()
        let row = heading as? NavigationRow
        row?.trailingReserve = live ? 0 : 28
        if row == nil {
            (heading as? NativeButton)?.contentInset(6)
        }
        heading.frame = NSRect(x: 0, y: 0, width: max(0, bounds.width - (row == nil && !live ? 32 : 0)), height: 32)

        if live {
            subRow.frame = NSRect(x: 16, y: 34, width: max(0, bounds.width - 16), height: 30)
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            accentBar.frame = NSRect(x: 0, y: 5, width: 1.5, height: max(0, subRow.bounds.height - 10))
            CATransaction.commit()
            updateFaces()
            let joinWidth: CGFloat = (!own && !join.isHidden) ? max(48, min(68, ceil(join.intrinsicContentSize.width) + 16)) : 0
            if joinWidth > 0 {
                join.frame = NSRect(x: bounds.width - joinWidth - 4, y: subRow.frame.minY + 4, width: joinWidth, height: 22)
            }
            let facesEnd = layoutFaces()
            let labelEnd = joinWidth > 0 ? max(facesEnd, subRow.bounds.width - joinWidth - 10) : max(facesEnd, subRow.bounds.width - 8)
            state.frame = NSRect(x: facesEnd, y: 7, width: max(0, labelEnd - facesEnd), height: 16)
        } else {
            updateFaces()
            join.frame = NSRect(x: bounds.width - (row == nil ? 30 : 56), y: 0, width: 28, height: 32)
        }

        let nextHeight = height(width: bounds.width)
        if nextHeight != previousHeight { previousHeight = nextHeight; changed?() }
    }

    private func updateFaces() {
        var next: [String: NativeVoiceFace] = [:]
        faceOrder = []
        let total = own ? (isJoining ? 0 : people.count) : occupants.count
        let overflowCount = max(0, total - 3)
        roomOverflow.isHidden = !live || overflowCount == 0
        roomOverflow.stringValue = "+\(overflowCount)"
        roomOverflow.setAccessibilityIdentifier(own ? "voice-faces-more" : "room-faces-more")
        roomOverflow.setAccessibilityLabel(own ? "\(overflowCount) more in the call" : "\(overflowCount) more in the room")
        roomOverflow.layer?.backgroundColor = NativeStyle.raised.cgColor

        if own && !isJoining {
            for person in people.prefix(3) {
                let face = faces[person.id] ?? makeFace(id: person.id)
                face.update(person)
                next[person.id] = face
                faceOrder.append(face)
            }
        } else if !own && live {
            for person in occupants.prefix(3) {
                let face = faces[person.id] ?? makeFace(id: person.id)
                face.updateRoom(person)
                next[person.id] = face
                faceOrder.append(face)
            }
        }
        for face in faces.values where !next.values.contains(where: { $0 === face }) { face.removeFromSuperview() }
        faces = next
        for face in faceOrder where face.superview == nil { subRow.addSubview(face) }
    }

    private func layoutFaces() -> CGFloat {
        var x: CGFloat = 8
        for (index, face) in faceOrder.enumerated() {
            face.frame = NSRect(x: x + CGFloat(index) * 15, y: 5, width: 20, height: 20)
        }
        if !faceOrder.isEmpty {
            x += CGFloat(faceOrder.count - 1) * 15 + 22
        }
        if !roomOverflow.isHidden {
            let overflowWidth = max(18, ceil(roomOverflow.cell?.cellSize.width ?? 0) + 8)
            roomOverflow.frame = NSRect(x: x, y: 6, width: overflowWidth, height: 18)
            x += overflowWidth + 6
        } else if !faceOrder.isEmpty {
            x += 4
        }
        return x
    }

    /// In your own call a face opens that person's audio controls (your own
    /// face, your input and output volume); another room's face opens its chat.
    private func makeFace(id: String?) -> NativeVoiceFace {
        let face = NativeVoiceFace { [weak self] sender in
            guard let self else { return }
            if self.own { self.panels.volume(from: sender, person: id) } else { self.openChat() }
        }
        face.showList = { [weak self, weak face] in
            guard let self, let face, self.own else { return }
            self.panels.volume(from: face, person: id)
        }
        return face
    }

    /// Your own call's sub-row opens everyone's volume (your own when you are
    /// alone); its channel row and other rooms still open the chat.
    override func mouseDown(with event: NSEvent) {
        guard live else { super.mouseDown(with: event); return }
        if own && subRow.frame.contains(convert(event.locationInWindow, from: nil)) { panels.volume(from: subRow) }
        else { openChat() }
    }
    override func rightMouseDown(with event: NSEvent) {
        if own && live { panels.volume(from: subRow) }
        else { super.rightMouseDown(with: event) }
    }
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard let hit = super.hitTest(point) else { return nil }
        return live && !(hit is NSButton) ? self : hit
    }
    override func hoverChanged() {
        updateJoinVisibility()
        if live && !own {
            subRow.layer?.backgroundColor = (isHovered ? NativeStyle.hoverWash : NSColor.clear).cgColor
        }
        if isHovered { prepareJoin() }
    }
    private func prepareJoin() { if let channel { model.prepareVoiceJoin(channel: channel) } }
    private func updateJoinVisibility(focused: Bool? = nil) {
        join.layer?.opacity = live || isHovered || (focused ?? (window?.firstResponder === join)) ? 1 : 0
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        visibility.track(window)
        updateTimer()
        availability?.cancel(); availability = nil
        if window != nil, let channel {
            availability = Task { [weak model] in
                guard let model else { return }; await model.refreshVoiceAvailability(channel: channel)
            }
        }
    }
    private func updateTimer() {
        // The attached bottom dock owns the call timer; the channel sub-row no longer ticks every second.
        timer?.invalidate()
        timer = nil
    }
}

/// Compact face button inside a live channel's nested presence sub-row.
@MainActor private final class NativeVoiceFace: NSButton {
    private let avatar = NativeAvatar()
    private let screenBadge = NSImageView()
    private let ring = CALayer()
    private let open: (NativeVoiceFace) -> Void
    var showList: (() -> Void)?
    private var rounded = false

    init(open: @escaping (NativeVoiceFace) -> Void) {
        self.open = open
        super.init(frame: .zero)
        title = ""; isBordered = false; wantsLayer = true
        font = NativeStyle.font(10, bold: true); contentTintColor = NativeStyle.text
        target = self; action = #selector(opened)
        addSubview(avatar); addSubview(screenBadge); layer?.addSublayer(ring)
        screenBadge.image = NSImage(systemSymbolName: "display", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 7, weight: .bold))
        screenBadge.contentTintColor = NSColor(CaperTheme.voiceSessionGreen)
        screenBadge.wantsLayer = true; screenBadge.layer?.backgroundColor = NativeStyle.blackout.cgColor
        screenBadge.layer?.cornerRadius = 5; screenBadge.setAccessibilityElement(false); screenBadge.isHidden = true
        ring.borderWidth = 1.5; ring.borderColor = NSColor(CaperTheme.voiceSessionGreen).cgColor
        ring.isHidden = true
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func resetCursorRects() { if isEnabled { addCursorRect(bounds, cursor: .pointingHand) } }
    @objc private func opened() { open(self) }

    func update(_ person: CallPerson) {
        title = ""; avatar.isHidden = false; rounded = person.picture != nil
        avatar.update(name: person.name, avatarId: person.avatarID, picture: person.picture)
        ring.isHidden = !person.speaking
        screenBadge.isHidden = !person.sharing
        setAccessibilityLabel(person.name + (person.isSelf ? " (you)" : ""))
        setAccessibilityValue(VoicePresentation.state(person))
        setAccessibilityIdentifier("voice-face-\(person.id)")
        toolTip = person.isSelf ? "Your audio settings" : "\(person.name)'s volume"
        setAccessibilityHelp("Open volume controls")
        setAccessibilityCustomActions([NSAccessibilityCustomAction(name: person.isSelf ? "Your audio settings" : "Volume", handler: { [weak self] in self?.showList?(); return true })])
        needsLayout = true
    }

    func updateRoom(_ person: VoiceSpectator) {
        title = ""; avatar.isHidden = false; ring.isHidden = true; rounded = person.avatarPicture != nil
        screenBadge.isHidden = person.sharing != true
        avatar.update(name: person.name, avatarId: person.avatarId, picture: person.avatarPicture)
        setAccessibilityLabel(person.name); setAccessibilityValue(""); setAccessibilityCustomActions([])
        setAccessibilityIdentifier("room-face-\(person.id)"); toolTip = nil; setAccessibilityHelp(nil)
        needsLayout = true
    }

    override func layout() {
        super.layout()
        avatar.frame = bounds.insetBy(dx: 1.5, dy: 1.5)
        screenBadge.frame = NSRect(x: bounds.width - 10, y: bounds.height - 10, width: 10, height: 10)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        ring.frame = bounds
        ring.cornerRadius = rounded ? ProfilePicturePolicy.cornerRadius(side: bounds.width) : bounds.width / 2
        CATransaction.commit()
    }
    override func hitTest(_ point: NSPoint) -> NSView? { frame.contains(point) ? self : nil }
    override func rightMouseDown(with event: NSEvent) { showList?() }
}
