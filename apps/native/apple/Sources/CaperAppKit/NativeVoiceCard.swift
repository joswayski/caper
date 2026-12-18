import AppKit
import CaperCore

/// Your call, docked above the account row. When its channel's card is listed
/// beside it, one slim row: dot, `#channel`, Share and Leave; the card carries
/// the time and the people. Otherwise (another space, a DM, a visited channel)
/// the drawer: `#channel` over dot · timer · space, Share and Leave, and the
/// others, which open everyone's volume beneath it.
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
            self.peopleShown.toggle()
            // Re-observe, so the opened list follows volume changes made elsewhere.
            self.observation.start { [weak self] in self?.render() }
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
    private let othersCue = NSImageView()
    private lazy var peopleList: NativeCallPeopleList = {
        let list = NativeCallPeopleList(model: model)
        list.hide = { [weak self] in
            self?.peopleShown = false
            self?.observation.start { [weak self] in self?.render() }
        }
        list.changed = { [weak self] in self?.peopleChanged() }
        return list
    }()
    /// The call's card is listed in the space shown: the dock is one slim row.
    private var slim = false
    private var showOthers = false
    private var peopleShown = false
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
         othersButton, othersOverflow, othersNames, othersCue, peopleList].forEach { addSubview($0) }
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
        othersCue.image = NSImage(systemSymbolName: "slider.horizontal.3", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 11, weight: .medium))
        othersCue.contentTintColor = NativeStyle.muted
        peopleList.isHidden = true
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
        if !peopleList.isHidden, hit.isDescendant(of: peopleList) { return hit }
        let local = convert(point, from: superview)
        if !othersButton.isHidden, othersButton.frame.contains(local) { return othersButton }
        if channelButton.frame.contains(local) { return channelButton }
        return self
    }

    func height(width: CGFloat) -> CGFloat {
        guard active else { return 0 }
        if slim { return 38 }
        // Fixed two-line header (`#channel` over status, timer, and optional space name)
        // keeps one constant height across every call phase and space switch.
        let headerHeight: CGFloat = 50
        let othersHeight: CGFloat = showOthers ? 32 : 0
        let listHeight: CGFloat = peopleShown ? peopleList.height(width: max(0, width - 16)) + 8 : 0
        return headerHeight + othersHeight + listHeight
    }

    /// A person opened or closed: re-observe (their volume now reads the
    /// model), which re-renders and reports the new height.
    private func peopleChanged() {
        observation.start { [weak self] in self?.render() }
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
        slim = false
        if active, let context, !context.direct, !context.spaceID.isEmpty, context.spaceID == model.detail?.space.id,
           model.detail?.channels.contains(where: { $0.id == context.channelID }) == true {
            slim = true
        }

        isHidden = !active
        guard active, let context else {
            dotLayer.removeAnimation(forKey: "pulse")
            slim = false; peopleShown = false; peopleList.isHidden = true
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
        statusLabel.isHidden = slim || (!hasStatusLine && !showFallbackLive)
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

        showOthers = !slim && !isJoining && !otherPeople.isEmpty
        if !showOthers { peopleShown = false }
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
            othersButton.setAccessibilityLabel("Others in \(place): \(names)")
            othersButton.setAccessibilityValue(peopleShown ? "Expanded" : "Collapsed")
            othersButton.toolTip = "Everyone's volume"
        }
        updateOtherFaces(visible: showOthers)
        peopleList.isHidden = !peopleShown
        if peopleShown { peopleList.update() }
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
        guard visibility.visible, active, !slim, startedAt != nil, !isJoining, !isLeaving else { timer?.invalidate(); timer = nil; return }
        guard timer == nil else { return }
        let timer = Timer(timeInterval: 1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.updateClock() }
        }
        timer.tolerance = 0.2
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    private func updateClock() {
        let hide = !active || slim || isJoining || isLeaving || startedAt == nil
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
        let headerHeight: CGFloat = slim ? 38 : 50
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        // Two small 26-point icons: Share, then Leave (or Cancel while joining).
        let leaveWidth: CGFloat = isJoining ? 56 : 26
        let shareWidth: CGFloat = share.isHidden ? 0 : 26
        let actionsWidth = leaveWidth + (shareWidth > 0 ? shareWidth + 4 : 0)
        let buttonY = ((headerHeight - 26) / 2).rounded()
        leave.frame = NSRect(x: bounds.width - 8 - leaveWidth, y: buttonY, width: leaveWidth, height: 26)
        share.frame = NSRect(x: leave.frame.minX - 4 - shareWidth, y: buttonY, width: shareWidth, height: 26)

        let targetWidth = max(0, bounds.width - 12 - actionsWidth - 8)
        channelButton.frame = NSRect(x: 4, y: 4, width: max(0, targetWidth), height: headerHeight - 8)

        let textLeft: CGFloat = 12
        let textRight = max(textLeft, channelButton.frame.maxX - 4)
        if slim {
            // Dot and `#channel` on one line; the card above carries the time and people.
            dotLayer.frame = NSRect(x: textLeft, y: ((headerHeight - 6) / 2).rounded(), width: 6, height: 6)
            titleLabel.frame = NSRect(x: textLeft + 12, y: ((headerHeight - 17) / 2).rounded(),
                                      width: max(0, textRight - textLeft - 12), height: 17)
            CATransaction.commit()
            return
        }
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
            othersCue.frame = NSRect(x: bounds.width - 10 - 14, y: headerHeight + 8, width: 14, height: 15)
            othersNames.frame = NSRect(x: x, y: headerHeight + 8, width: max(0, othersCue.frame.minX - x - 6), height: 15)
        }
        if peopleShown {
            let width = max(0, bounds.width - 16)
            let top = headerHeight + (othersButton.isHidden ? 0 : 32) + 4
            peopleList.frame = NSRect(x: 8, y: top, width: width, height: peopleList.height(width: width))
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

/// A channel row, and once anyone is in its voice one card in its place: the
/// channel and the room's shared session time, then faces, names and Join or
/// Switch. Your own call's card opens into everyone in it, each with their
/// volume (yours: Input and Output).
@MainActor final class NativeVoiceCard: NativeView {
    let heading: NSView
    var changed: (() -> Void)?
    private let model: AppModel
    private let channelID: String
    private let panels: NativeVoicePanels
    private let openChat: () -> Void
    private let observation = NativeObservation()
    private let subRow = NativeView()
    private let state = NativeStyle.label("", size: 11)
    private let clock = NativeStyle.label("", size: 11)
    private let roomOverflow = NativeStyle.label("", size: 10, bold: true)
    private lazy var peopleList: NativeCallPeopleList = {
        let list = NativeCallPeopleList(model: model)
        list.hide = { [weak self] in self?.setExpanded(false, person: nil) }
        list.changed = { [weak self] in self?.peopleChanged() }
        return list
    }()
    private var timer: Timer?
    private var availability: Task<Void, Never>?
    private lazy var visibility = AppKitWindowVisibility { [weak self] in self?.updateClock(); self?.updateTimer() }
    private var startedAt: Double?
    private var own = false
    private var live = false
    /// Your own card lists everyone in the call.
    private var expanded = false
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
        addSubview(clock)
        addSubview(subRow)
        addSubview(join)
        addSubview(peopleList)
        peopleList.isHidden = true
        layer?.cornerRadius = CaperTheme.Radius.control
        layer?.cornerCurve = .continuous
        // Inside the card's padding: its radius less the 4 points between them.
        subRow.layer?.cornerRadius = CaperTheme.Radius.control - 4
        [state, roomOverflow].forEach { subRow.addSubview($0) }
        roomOverflow.alignment = .center
        roomOverflow.wantsLayer = true
        roomOverflow.layer?.backgroundColor = NativeStyle.composer.cgColor
        roomOverflow.layer?.cornerRadius = CaperTheme.Radius.control - 4
        roomOverflow.setAccessibilityIdentifier("room-faces-more")
        state.usesSingleLineMode = true
        state.lineBreakMode = .byTruncatingTail
        clock.font = .monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        clock.alignment = .right
        clock.setAccessibilityLabel("Voice session duration")
        clock.isHidden = true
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
        if !own || isJoining { expanded = false }
        startedAt = own ? VoicePresentation.startedAt(model)
            : model.voicePresence.sessionStartedAt(for: channelID) ?? model.visitVoicePresence.sessionStartedAt(for: channelID)
            ?? model.directCallPresence.sessionStartedAt(for: channelID)
        let pending = own ? VoicePresentation.pending(model.voice) : nil
        let row = heading as? NavigationRow
        row?.inCallCard = false

        subRow.isHidden = !live || expanded
        peopleList.isHidden = !expanded
        if expanded { peopleList.update() }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        if live {
            layer?.borderWidth = 1
            if own {
                // Voice green, or amber while connecting or reconnecting.
                layer?.backgroundColor = (pending != nil ? CaperThemeStore.callAmberWashColor
                    : NativeStyle.voiceSessionGreen.withAlphaComponent(0.06)).cgColor
                layer?.borderColor = (pending != nil ? CaperThemeStore.callAmberBorderColor
                    : NativeStyle.voiceSessionGreen.withAlphaComponent(0.34)).cgColor
            } else {
                layer?.backgroundColor = CaperThemeStore.liveCardWashColor.cgColor
                layer?.borderColor = CaperThemeStore.borderSubtleColor.cgColor
            }
        } else {
            layer?.backgroundColor = NSColor.clear.cgColor
            layer?.borderWidth = 0
        }
        subRow.layer?.backgroundColor = (live && isHovered ? NativeStyle.hoverWash : NSColor.clear).cgColor
        roomOverflow.layer?.backgroundColor = NativeStyle.composer.cgColor
        CATransaction.commit()

        setAccessibilityIdentifier(own ? "own-voice-channel-\(channelID)" : live ? "live-room-\(channelID)" : "")
        setAccessibilityHelp(own ? "Shows everyone in the call" : nil)
        var actions: [NSAccessibilityCustomAction] = []
        if own && !isJoining {
            actions.append(NSAccessibilityCustomAction(name: expanded ? "Hide everyone" : "Show everyone", handler: { [weak self] in
                guard let self else { return false }
                self.setExpanded(!self.expanded, person: nil); return true
            }))
            actions.append(NSAccessibilityCustomAction(name: "Open volume controls", handler: { [weak self] in
                guard let self else { return false }
                self.panels.volume(from: self.expanded ? self : self.subRow); return true
            }))
        }
        setAccessibilityCustomActions(actions)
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
            join.layer?.cornerRadius = live ? CaperTheme.Radius.control - 4 : CaperTheme.Radius.control
            join.layer?.borderWidth = live && action.switches ? 1 : 0
            join.layer?.borderColor = NativeStyle.border.cgColor
            if action.busy { join.alphaValue = 1 }
        } else {
            join.isHidden = true
        }
        updateJoinVisibility()
        updateSummary()
        updateClock()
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

    private func setExpanded(_ next: Bool, person: String?) {
        expanded = next && own && !isJoining
        peopleList.open(expanded ? person : nil)
        // Re-observe, so the opened list follows volume changes made elsewhere.
        observation.start { [weak self] in self?.render() }
    }

    /// A person opened or closed: re-observe (their volume now reads the
    /// model), which re-renders and reports the new height.
    private func peopleChanged() {
        observation.start { [weak self] in self?.render() }
    }

    /// Others' rooms: their names. Your call: "Just you", else everyone with
    /// You first; Connecting… and Reconnecting… in amber.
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
                state.stringValue = "Just you"
                state.textColor = NativeStyle.voiceSessionGreen
            } else {
                state.stringValue = LiveNow.names(people.map { $0.isSelf ? "You" : $0.name })
                state.textColor = NativeStyle.voiceSessionGreen
            }
        } else {
            state.stringValue = LiveNow.roomNames(occupants)
            state.textColor = NativeStyle.muted
        }
        state.toolTip = state.stringValue.isEmpty ? nil : state.stringValue
    }

    /// The room's shared session time, for everyone: voice green on your
    /// call's card, muted on others'. While your call joins, its summary says
    /// Connecting… instead.
    private func updateClock() {
        let show = live && startedAt != nil && !isJoining
        let text = show ? startedAt.map { VoicePresentation.duration(startedAt: $0, now: .now) } ?? "" : ""
        let width = clock.stringValue.count
        clock.isHidden = !show
        clock.stringValue = text
        clock.textColor = own ? NativeStyle.voiceSessionGreen : NativeStyle.muted
        clock.setAccessibilityValue(text)
        if text.count != width { needsLayout = true }
    }

    func height(width: CGFloat) -> CGFloat {
        guard live else { return 32 }
        if expanded { return 31 + peopleList.height(width: max(0, width - 10)) + 6 }
        return 61
    }

    override func layout() {
        super.layout()
        let row = heading as? NavigationRow
        if live {
            // Row 1: the channel, then its session time right-aligned (left of the row's options).
            let clockWidth: CGFloat = clock.isHidden ? 0 : ceil(clock.cell?.cellSize.width ?? 0) + 2
            row?.trailingReserve = clockWidth > 0 ? clockWidth + 4 : 0
            if row == nil { (heading as? NativeButton)?.contentInset(6) }
            heading.frame = NSRect(x: 1, y: 2, width: max(0, bounds.width - 2 - (row == nil && clockWidth > 0 ? clockWidth + 10 : 0)), height: 28)
            if clockWidth > 0 {
                let right = row == nil ? bounds.width - 8 : heading.frame.maxX - 28 - 4
                clock.frame = NSRect(x: right - clockWidth, y: 8, width: clockWidth, height: 15)
            }
            // Row 2: faces, names, and Join or Switch on others' rooms; or everyone in your call.
            subRow.frame = NSRect(x: 4, y: 31, width: max(0, bounds.width - 8), height: 26)
            updateFaces()
            let joinWidth: CGFloat = (!own && !join.isHidden) ? max(48, min(68, ceil(join.intrinsicContentSize.width) + 16)) : 0
            if joinWidth > 0 {
                join.frame = NSRect(x: bounds.width - joinWidth - 6, y: subRow.frame.minY + 2, width: joinWidth, height: 22)
            }
            let facesEnd = layoutFaces()
            let labelEnd = joinWidth > 0 ? max(facesEnd, subRow.bounds.width - joinWidth - 8) : max(facesEnd, subRow.bounds.width - 6)
            state.frame = NSRect(x: facesEnd, y: 5, width: max(0, labelEnd - facesEnd), height: 16)
            if expanded {
                let width = max(0, bounds.width - 10)
                peopleList.frame = NSRect(x: 5, y: 31, width: width, height: peopleList.height(width: width))
            }
        } else {
            row?.trailingReserve = 28
            if row == nil { (heading as? NativeButton)?.contentInset(6) }
            heading.frame = NSRect(x: 0, y: 0, width: max(0, bounds.width - (row == nil ? 32 : 0)), height: 32)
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
        var x: CGFloat = 4
        for (index, face) in faceOrder.enumerated() {
            face.frame = NSRect(x: x + CGFloat(index) * 15, y: 3, width: 20, height: 20)
        }
        if !faceOrder.isEmpty {
            x += CGFloat(faceOrder.count - 1) * 15 + 22
        }
        if !roomOverflow.isHidden {
            let overflowWidth = max(18, ceil(roomOverflow.cell?.cellSize.width ?? 0) + 8)
            roomOverflow.frame = NSRect(x: x - 3, y: 4, width: overflowWidth, height: 18)
            x += overflowWidth + 3
        } else if !faceOrder.isEmpty {
            x += 4
        }
        return x
    }

    /// In your own call a face opens everyone, with that person's volume open
    /// (your own face: your Input and Output); another room's face opens its chat.
    private func makeFace(id: String?) -> NativeVoiceFace {
        let face = NativeVoiceFace { [weak self] _ in
            guard let self else { return }
            if self.own { self.setExpanded(true, person: id) } else { self.openChat() }
        }
        face.showList = { [weak self, weak face] in
            guard let self, let face, self.own else { return }
            self.panels.volume(from: face, person: id)
        }
        return face
    }

    /// Your own call's faces and names open everyone in it; its channel row
    /// and other rooms open the chat.
    override func mouseDown(with event: NSEvent) {
        guard live else { super.mouseDown(with: event); return }
        let point = convert(event.locationInWindow, from: nil)
        if point.y < 31 || !own { openChat() }
        else if !expanded && subRow.frame.contains(point) { setExpanded(true, person: nil) }
    }
    override func rightMouseDown(with event: NSEvent) {
        if own && live { panels.volume(from: expanded ? self : subRow) }
        else { super.rightMouseDown(with: event) }
    }
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard let hit = super.hitTest(point) else { return nil }
        if !peopleList.isHidden, hit.isDescendant(of: peopleList) { return hit }
        return live && !(hit is NSButton) ? self : hit
    }
    override func hoverChanged() {
        updateJoinVisibility()
        if live {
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
    /// Every live card ticks, yours and others', while its window shows.
    private func updateTimer() {
        guard visibility.visible, live, startedAt != nil, !isJoining else { timer?.invalidate(); timer = nil; return }
        guard timer == nil else { return }
        let timer = Timer(timeInterval: 1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.updateClock() }
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }
}

/// Everyone in your call, as your card and the dock list them. Pressing a
/// person opens their volume under them (yours: Input and Output; others':
/// Volume and Mute for me), one person at a time; Hide closes the list.
@MainActor final class NativeCallPeopleList: NativeView {
    var changed: (() -> Void)?
    var hide: (() -> Void)?
    private let model: AppModel
    private var rows: [String: NativeCallPersonRow] = [:]
    private var order: [NativeCallPersonRow] = []
    private var openID: String?
    private lazy var hideButton: NativeButton = {
        let button = NativeButton("Hide") { [weak self] in self?.hide?() }
        button.font = NativeStyle.font(11)
        button.alignment = .left
        button.layer?.backgroundColor = NSColor.clear.cgColor
        button.mutesAtRest = true
        button.contentTintColor = NativeStyle.muted
        button.contentInset(4)
        button.setAccessibilityLabel("Hide everyone in the call")
        button.setAccessibilityIdentifier("call-people-hide")
        return button
    }()

    init(model: AppModel) {
        self.model = model
        super.init()
        addSubview(hideButton)
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel("Everyone in the call")
        setAccessibilityIdentifier("call-people")
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    /// The person whose volume shows; applied on the next `update()`.
    func open(_ id: String?) { openID = id }

    /// Call from the owner's observed render, so the roster and gains stay tracked.
    func update() {
        let people = VoicePresentation.people(model)
        if let openID, !people.contains(where: { $0.id == openID }) { self.openID = nil }
        var next: [String: NativeCallPersonRow] = [:]
        order = []
        for person in people {
            let id = person.id
            let row = rows[id] ?? NativeCallPersonRow(voice: model.voice, id: id) { [weak self] in
                guard let self else { return }
                self.openID = self.openID == id ? nil : id
                self.update()
                self.changed?()
            }
            row.update(person, open: openID == id)
            next[id] = row
            order.append(row)
            if row.superview == nil { addSubview(row) }
        }
        for row in rows.values where !next.values.contains(where: { $0 === row }) { row.removeFromSuperview() }
        rows = next
        setAccessibilityChildren(order.map { $0 as NSView } + [hideButton as NSView])
        needsLayout = true
    }

    func height(width: CGFloat) -> CGFloat {
        order.reduce(CGFloat(0)) { $0 + $1.preferredHeight + 1 } + 22
    }

    override func layout() {
        super.layout()
        var y: CGFloat = 0
        for row in order {
            row.frame = NSRect(x: 0, y: y, width: bounds.width, height: row.preferredHeight)
            y += row.preferredHeight + 1
        }
        hideButton.frame = NSRect(x: 0, y: y + 2, width: min(bounds.width, 44), height: 20)
    }
}

/// One person in the call: face (speaking ring), name ("You" for yourself), a
/// screen icon while sharing, a red mic-off while muted; pressing it opens
/// their Fill bars beneath.
@MainActor private final class NativeCallPersonRow: NativeView {
    private let voice: VoiceClient
    private let id: String
    private let button: NativeButton
    private let avatar = NativeDrawerAvatar()
    private let name = NativeStyle.label("", size: 12)
    private let shareIcon = NSImageView()
    private let localIcon = NSImageView()
    private let micIcon = NSImageView()
    private var own = false
    private var open = false
    /// Your input volume on your own row; their volume on anyone else's.
    private lazy var volume = AppKitVolumeBar(label: "Volume") { [weak self] value in
        guard let self else { return }
        if self.own { self.voice.setInputGain(value) } else { self.voice.setParticipantGain(value, participantID: self.id) }
    }
    private lazy var output = AppKitVolumeBar(label: "Output") { [weak self] value in self?.voice.setOutputGain(value) }
    private let muted = NSButton(checkboxWithTitle: "Mute for me", target: nil, action: nil)

    var preferredHeight: CGFloat { open ? (own ? 89 : 85) : 26 }

    init(voice: VoiceClient, id: String, toggle: @escaping () -> Void) {
        self.voice = voice
        self.id = id
        button = NativeButton("", action: toggle)
        super.init()
        layer?.cornerRadius = CaperTheme.Radius.control - 4
        button.layer?.backgroundColor = NSColor.clear.cgColor
        button.showsDefaultHover = true
        button.setAccessibilityIdentifier("call-person-\(id)")
        for (icon, symbol) in [(shareIcon, "display"), (localIcon, "speaker.slash.fill"), (micIcon, "mic.slash.fill")] {
            icon.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)?
                .withSymbolConfiguration(.init(pointSize: 10, weight: .semibold))
            icon.setAccessibilityElement(false)
        }
        name.usesSingleLineMode = true
        name.setAccessibilityElement(false)
        muted.target = self
        muted.action = #selector(muteChanged)
        muted.font = NativeStyle.font(12)
        [button, avatar, name, shareIcon, localIcon, micIcon, volume, output, muted].forEach { addSubview($0) }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func applyTheme() {
        super.applyTheme()
        layer?.backgroundColor = (open ? NativeStyle.hoverWash : NSColor.clear).cgColor
    }

    @objc private func muteChanged() { voice.setParticipantMuted(muted.state == .on, participantID: id) }

    func update(_ person: CallPerson, open: Bool) {
        own = person.isSelf
        self.open = open
        name.stringValue = person.isSelf ? "You" : person.name
        name.textColor = NativeStyle.text
        avatar.update(person)
        shareIcon.isHidden = !person.sharing
        localIcon.isHidden = !person.locallyMuted
        micIcon.isHidden = !(person.muted || person.deafened)
        shareIcon.contentTintColor = NativeStyle.muted
        localIcon.contentTintColor = NativeStyle.muted
        micIcon.contentTintColor = NativeStyle.voiceOff
        let status = [person.locallyMuted ? "You muted \(person.name)" : "", VoicePresentation.state(person)]
            .filter { !$0.isEmpty }.joined(separator: ", ")
        button.setAccessibilityLabel(status.isEmpty ? name.stringValue : "\(name.stringValue), \(status)")
        button.setAccessibilityValue(open ? "Expanded" : "Collapsed")
        button.toolTip = person.isSelf ? "Your input and output volume" : "\(person.name)'s volume"
        volume.isHidden = !open
        output.isHidden = !open || !own
        muted.isHidden = !open || own
        volume.label = own ? "Input" : "Volume"
        volume.accessibleName = own ? nil : VolumeBar.accessibilityName(label: person.name)
        volume.value = own ? voice.inputGain : voice.participantGains[id] ?? VolumeBar.neutral
        output.value = voice.outputGain
        muted.state = person.locallyMuted ? .on : .off
        layer?.backgroundColor = (open ? NativeStyle.hoverWash : NSColor.clear).cgColor
        needsLayout = true
    }

    /// The name, face and icons press the row's button; the bars and the
    /// checkbox keep their own clicks.
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard let hit = super.hitTest(point) else { return nil }
        if hit === volume || hit === output || hit === muted || hit.isDescendant(of: muted) { return hit }
        return convert(point, from: superview).y < 26 ? button : hit
    }

    override func layout() {
        super.layout()
        button.frame = NSRect(x: 0, y: 0, width: bounds.width, height: 26)
        avatar.frame = NSRect(x: 4, y: 4, width: 18, height: 18)
        var right = bounds.width - 6
        for icon in [micIcon, localIcon, shareIcon] where !icon.isHidden {
            icon.frame = NSRect(x: right - 12, y: 7, width: 12, height: 12)
            right -= 16
        }
        name.frame = NSRect(x: 29, y: 5, width: max(0, right - 31), height: 16)
        let barWidth = max(0, bounds.width - 8)
        volume.frame = NSRect(x: 4, y: 30, width: barWidth, height: VolumeBar.desktopHeight)
        output.frame = NSRect(x: 4, y: 59, width: barWidth, height: VolumeBar.desktopHeight)
        // A checkbox only tracks its box and label.
        muted.sizeToFit()
        muted.frame = NSRect(x: 4, y: 59, width: min(barWidth, muted.frame.width), height: 20)
    }
}

/// Compact face button on a live channel card's second row.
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
