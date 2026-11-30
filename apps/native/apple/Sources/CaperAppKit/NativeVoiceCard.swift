import AppKit
import CaperCore

/// A stable channel row grows into an Ambient Deck call card: corner emerald/amber
/// wash over ceramic surface, unified 12pt left/right rails, quiet top-right timer
/// (hidden while joining), clean faces, and a recessed bottom control deck.
@MainActor final class NativeVoiceCard: NativeView {
    let heading: NSView
    var changed: (() -> Void)?
    private let model: AppModel
    private let channelID: String
    private let panels: NativeVoicePanels
    private let openChat: () -> Void
    private let observation = NativeObservation()
    private let washLayer = CAGradientLayer()
    private let dotLayer = CALayer()
    private let body = NativeView()
    private let deck = NativeView()
    private let deckBorder = CALayer()
    private let state = NativeStyle.label("", size: 11, bold: true)
    private let clock = NativeStyle.label("", size: 11)
    private let roomOverflow = NativeStyle.label("", size: 10, bold: true)
    private var timer: Timer?
    private var availability: Task<Void, Never>?
    private lazy var visibility = AppKitWindowVisibility { [weak self] in self?.updateClock(); self?.updateTimer() }
    private var startedAt: Double?
    private var own = false
    private var live = false
    private var people: [CallPerson] = []
    private var occupants: [VoiceSpectator] = []
    private var faces: [String: NativeVoiceFace] = [:]
    private var faceOrder: [NativeVoiceFace] = []
    private var previousHeight: CGFloat = 32
    private lazy var mute: NativeButton = {
        let button = NativeButton(" Mute") { [weak self] in
            guard let self else { return }; VoicePresentation.toggleMute(self.model.voice)
        }
        button.imagePosition = .imageLeading
        button.imageHugsTitle = true
        button.alignment = .center
        button.font = NativeStyle.font(11, bold: true)
        return button
    }()
    private lazy var deafen: NativeButton = NativeButton.icon("Deafen audio", symbol: "headphones") { [weak self] in
        guard let self else { return }; VoicePresentation.toggleDeafen(self.model.voice); self.deafen.squashGlyph()
    }
    /// Share your screen, or Stop sharing (web's live toggle).
    private lazy var share = NativeButton.icon("Share your screen", symbol: "display") { [weak self] in
        guard let self else { return }; ScreenSharePresentation.toggle(self.model)
    }
    private lazy var leave = NativeButton.icon("Disconnect", symbol: "phone.down.fill") { [weak self] in
        guard let self else { return }; VoicePresentation.leave(self.model)
    }
    lazy var join = NativeButton("Join") { [weak self] in
        guard let self, let channel = self.channel else { return }
        ChannelVoiceAction(model: self.model, channel: channel).join()
    }
    private var channel: Channel? {
        model.detail?.channels.first { $0.id == channelID } ?? (model.visitChannel?.id == channelID ? model.visitChannel : nil)
            ?? (model.directCallChannel?.id == channelID ? model.directCallChannel : nil)
    }
    private var isJoining: Bool { own && model.voice.phase == .joining }
    private var hasStatusLine: Bool { own && (VoicePresentation.pending(model.voice) != nil || model.voice.ring != nil) }

    init(model: AppModel, channelID: String, heading: NSView, panels: NativeVoicePanels, openChat: @escaping () -> Void) {
        self.model = model; self.channelID = channelID; self.heading = heading
        self.panels = panels; self.openChat = openChat
        super.init()
        tracksHover = true
        layer?.cornerRadius = CaperTheme.Radius.card
        layer?.masksToBounds = true
        washLayer.startPoint = CGPoint(x: 0.1, y: 0)
        washLayer.endPoint = CGPoint(x: 0.55, y: 0.62)
        layer?.addSublayer(washLayer)
        dotLayer.cornerRadius = 3.5
        dotLayer.shadowRadius = 4
        dotLayer.shadowOpacity = 0.8
        dotLayer.shadowOffset = .zero
        layer?.addSublayer(dotLayer)
        addSubview(heading); addSubview(clock); addSubview(body); addSubview(deck); addSubview(join)
        [state, roomOverflow].forEach { body.addSubview($0) }
        deck.layer?.addSublayer(deckBorder)
        [mute, deafen, share, leave].forEach { deck.addSubview($0) }
        roomOverflow.alignment = .center; roomOverflow.wantsLayer = true
        roomOverflow.layer?.backgroundColor = NativeStyle.raised.cgColor
        roomOverflow.layer?.cornerRadius = 10
        roomOverflow.setAccessibilityIdentifier("room-faces-more")
        setAccessibilityElement(true); setAccessibilityRole(.group)
        clock.font = .monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        clock.alignment = .right
        clock.setAccessibilityLabel("Voice session duration")
        state.setAccessibilityIdentifier("voice-call-status")
        mute.setAccessibilityIdentifier("voice-call-mute")
        deafen.setAccessibilityIdentifier("voice-call-deafen")
        leave.setAccessibilityIdentifier("voice-call-leave")
        share.setAccessibilityIdentifier("voice-call-share")
        leave.mutesAtRest = false
        leave.font = NativeStyle.font(11, bold: true)
        join.font = NativeStyle.font(12, bold: true)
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
        let joining = isJoining
        let row = heading as? NavigationRow
        row?.inCallCard = own

        body.isHidden = !live
        deck.isHidden = !own
        washLayer.isHidden = !own
        dotLayer.isHidden = !own

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer?.backgroundColor = live ? (own ? CaperThemeStore.callFillColor : CaperThemeStore.roomFillColor).cgColor : NSColor.clear.cgColor
        layer?.borderWidth = live ? 1 : 0
        layer?.borderColor = (own ? (pending != nil ? CaperThemeStore.callAmberBorderColor : CaperThemeStore.callBorderColor) : CaperThemeStore.roomBorderColor).cgColor
        if own {
            let washTop = (pending != nil ? CaperThemeStore.callAmberWashColor : CaperThemeStore.callTopWashColor).cgColor
            washLayer.colors = [washTop, NSColor.clear.cgColor]
            let dotColor = (pending != nil ? NSColor(VoicePresentation.connecting) : NSColor(CaperTheme.voiceSessionGreen)).cgColor
            dotLayer.backgroundColor = dotColor
            dotLayer.shadowColor = dotColor
            deck.layer?.backgroundColor = CaperThemeStore.callTrayFillColor.cgColor
            deckBorder.backgroundColor = CaperThemeStore.callTrayBorderColor.cgColor
        }
        CATransaction.commit()

        if own && pending != nil && !CaperAccessibility.reduceMotion {
            if dotLayer.animation(forKey: "pulse") == nil {
                let pulse = CABasicAnimation(keyPath: "opacity")
                pulse.fromValue = 1.0; pulse.toValue = 0.4; pulse.duration = 0.7
                pulse.autoreverses = true; pulse.repeatCount = .infinity
                pulse.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
                dotLayer.add(pulse, forKey: "pulse")
            }
        } else {
            dotLayer.removeAnimation(forKey: "pulse")
            dotLayer.opacity = 1
        }

        setAccessibilityIdentifier(own ? "voice-call-card" : "live-room-\(channelID)")
        // A DM call you started: "Calling…" (live green), then "No answer" (quiet).
        let ring = own && pending == nil ? model.voice.ring : nil
        state.isHidden = own && pending == nil && ring == nil
        state.stringValue = own ? (pending ?? ring?.label ?? "") : LiveNow.names(occupants.map(\.name))
        state.toolTip = state.stringValue.isEmpty ? nil : state.stringValue
        state.textColor = !own ? NativeStyle.muted
            : pending != nil ? NSColor(VoicePresentation.connecting)
            : ring == .calling ? NativeStyle.voiceSessionGreen : NativeStyle.muted

        updateMuteButton(muted: model.voice.muted)
        updateDeafenButton(deafened: model.voice.deafened)
        updateShareButton()
        leave.title = joining ? " Cancel" : ""
        leave.image = NSImage(systemSymbolName: "phone.down.fill", accessibilityDescription: nil)
        leave.imagePosition = joining ? .imageLeading : .imageOnly
        leave.imageHugsTitle = true
        leave.alignment = .center
        leave.setAccessibilityLabel("Disconnect")
        leave.toolTip = joining ? "Cancel join" : "Disconnect"
        leave.contentTintColor = NSColor(VoicePresentation.disconnect)
        leave.layer?.cornerRadius = CaperTheme.Radius.control
        leave.layer?.backgroundColor = NSColor(VoicePresentation.disconnect).withAlphaComponent(0.14).cgColor
        leave.layer?.borderWidth = 1
        leave.layer?.borderColor = NSColor(VoicePresentation.disconnect).withAlphaComponent(0.22).cgColor

        if let channel {
            let action = ChannelVoiceAction(model: model, channel: channel)
            join.isHidden = own
            join.title = live ? action.title : ""
            join.image = live ? nil : NSImage(systemSymbolName: "headphones", accessibilityDescription: nil)
            join.imagePosition = live ? .noImage : .imageOnly
            join.isEnabled = action.enabled
            join.setAccessibilityLabel(action.description); join.toolTip = action.help
            join.setAccessibilityIdentifier("\(live ? "live-join" : "channel-voice")-\(channelID)")
            join.contentTintColor = live && !action.switches ? NativeStyle.onAction : NativeStyle.text
            join.layer?.backgroundColor = live ? (action.switches ? NativeStyle.composer : NativeStyle.action).cgColor : NSColor.clear.cgColor
            if action.busy { join.alphaValue = 1 }
        } else { join.isHidden = true }
        updateJoinVisibility()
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
                body.layer?.add(fade, forKey: "entrance")
                deck.layer?.add(fade, forKey: "entrance")
            }
        }
    }

    private func updateMuteButton(muted: Bool) {
        mute.title = muted ? " Muted" : " Mute"
        mute.image = NSImage(systemSymbolName: muted ? "mic.slash" : "mic", accessibilityDescription: nil)
        mute.imagePosition = .imageLeading
        mute.imageHugsTitle = true
        mute.alignment = .center
        mute.setAccessibilityLabel(muted ? "Unmute microphone" : "Mute microphone")
        mute.setAccessibilityValue(muted ? "Muted" : "On")
        mute.toolTip = model.voice.speakBlocked ? VoiceClient.speakBlockedHelp : muted ? "Unmute microphone" : "Mute microphone"
        mute.isEnabled = !model.voice.speakBlocked
        mute.contentTintColor = muted ? NativeStyle.voiceOff : NativeStyle.text
        mute.layer?.cornerRadius = CaperTheme.Radius.control
        mute.layer?.backgroundColor = (muted ? NativeStyle.voiceOff.withAlphaComponent(0.16) : CaperThemeStore.callControlFillColor).cgColor
        mute.layer?.borderWidth = 1
        mute.layer?.borderColor = (muted ? NativeStyle.voiceOff.withAlphaComponent(0.26) : CaperThemeStore.callControlBorderColor).cgColor
    }

    private func updateDeafenButton(deafened: Bool) {
        deafen.image = NSImage(systemSymbolName: deafened ? "speaker.slash" : "headphones", accessibilityDescription: nil)
        deafen.setAccessibilityLabel(deafened ? "Undeafen audio" : "Deafen audio")
        deafen.setAccessibilityValue(deafened ? "Deafened" : "On")
        deafen.toolTip = deafened ? "Undeafen audio" : "Deafen audio"
        deafen.contentTintColor = deafened ? NativeStyle.voiceOff : NativeStyle.text
        deafen.layer?.cornerRadius = CaperTheme.Radius.control
        deafen.layer?.backgroundColor = (deafened ? NativeStyle.voiceOff.withAlphaComponent(0.16) : CaperThemeStore.callControlFillColor).cgColor
        deafen.layer?.borderWidth = 1
        deafen.layer?.borderColor = (deafened ? NativeStyle.voiceOff.withAlphaComponent(0.26) : CaperThemeStore.callControlBorderColor).cgColor
    }

    private func updateShareButton() {
        let sharing = model.voice.screenShare != nil
        share.isHidden = !own || isJoining || !(sharing || ScreenSharePresentation.canShare(model.voice))
        guard !share.isHidden else { return }
        let full = ScreenSharePresentation.full(model)
        share.image = NSImage(systemSymbolName: sharing ? "rectangle.slash" : "display", accessibilityDescription: nil)
        share.setAccessibilityLabel(sharing ? "Stop sharing your screen" : "Share your screen")
        share.setAccessibilityValue(sharing ? "Sharing" : "Off")
        share.toolTip = ScreenSharePresentation.toggleHelp(model)
        share.isEnabled = sharing || !full
        let live = NativeStyle.voiceSessionGreen
        share.contentTintColor = sharing ? live : NativeStyle.text
        share.layer?.cornerRadius = CaperTheme.Radius.control
        share.layer?.backgroundColor = (sharing ? live.withAlphaComponent(0.16) : CaperThemeStore.callControlFillColor).cgColor
        share.layer?.borderWidth = 1
        share.layer?.borderColor = (sharing ? live.withAlphaComponent(0.3) : CaperThemeStore.callControlBorderColor).cgColor
    }

    func height(width: CGFloat) -> CGFloat {
        guard live else { return 32 }
        guard own else { return 104 }
        if isJoining { return 34 + 24 + 48 }
        let rows = max(1, faceRows(width: width))
        let statusExtra: CGFloat = hasStatusLine ? 20 : 0
        return 34 + statusExtra + 8 + CGFloat(rows) * 42 + 6 + 48
    }

    private func faceRows(width: CGFloat) -> Int {
        let columns = LiveNow.columns(width: Double(max(0, width - 24)), pitch: 42)
        let count = min(people.count, LiveNow.faceSlots(columns: columns))
        return count == 0 ? 0 : (count + columns - 1) / columns
    }

    override func layout() {
        super.layout()
        let row = heading as? NavigationRow
        let showTimer = !clock.isHidden
        if !live {
            row?.trailingReserve = 28
        } else if own {
            row?.trailingReserve = showTimer ? 50 : 0
        } else {
            row?.trailingReserve = showTimer ? 50 : 0
        }

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        washLayer.frame = bounds
        dotLayer.frame = NSRect(x: 12, y: 15, width: 7, height: 7)
        CATransaction.commit()

        if live, row == nil {
            // Another conversation's call: the title's hover wash starts 6
            // points in, as a row's, and pads the live dot with the title.
            (heading as? NativeButton)?.contentInset(own ? 24 - 6 : 6, trailing: 6)
            heading.frame = NSRect(x: 6, y: 4, width: max(0, bounds.width - (showTimer ? 56 : 12) - 6), height: 30)
        } else if live {
            heading.frame = NSRect(x: 6, y: 4, width: max(0, bounds.width - 12), height: 30)
        } else {
            (heading as? NativeButton)?.contentInset(6)
            heading.frame = NSRect(x: 0, y: 0, width: max(0, bounds.width - (row == nil ? 32 : 0)), height: 32)
        }

        // Quiet de-emphasized timer in top-right header beside the row's ellipsis.
        let clockRight = bounds.width - (row == nil ? 12 : 34)
        clock.frame = NSRect(x: max(12, clockRight - 48), y: 11, width: 48, height: 16)

        let deckHeight: CGFloat = own ? 48 : 0
        body.frame = NSRect(x: 0, y: 34, width: bounds.width, height: max(0, bounds.height - 34 - deckHeight))
        state.frame = NSRect(x: 12, y: 2, width: max(0, bounds.width - 24), height: 16)
        updateFaces()

        deck.frame = NSRect(x: 0, y: bounds.height - deckHeight, width: bounds.width, height: deckHeight)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        deckBorder.frame = NSRect(x: 0, y: 0, width: deck.bounds.width, height: 1)
        CATransaction.commit()

        let leaveWidth: CGFloat = isJoining ? 74 : 36
        let deafenWidth: CGFloat = 36
        let shareWidth: CGFloat = share.isHidden ? 0 : 36
        let muteWidth = max(64, deck.bounds.width - 24 - deafenWidth - leaveWidth - 12 - (shareWidth > 0 ? shareWidth + 6 : 0))
        mute.frame = NSRect(x: 12, y: 8, width: muteWidth, height: 32)
        deafen.frame = NSRect(x: mute.frame.maxX + 6, y: 8, width: deafenWidth, height: 32)
        share.frame = NSRect(x: deafen.frame.maxX + 6, y: 8, width: shareWidth, height: 32)
        leave.frame = NSRect(x: deck.bounds.width - 12 - leaveWidth, y: 8, width: leaveWidth, height: 32)

        join.frame = live ? NSRect(x: bounds.width - 84, y: bounds.height - 44, width: 72, height: 32)
            : NSRect(x: bounds.width - (row == nil ? 30 : 56), y: 0, width: 28, height: 32)

        let nextHeight = height(width: bounds.width)
        if nextHeight != previousHeight { previousHeight = nextHeight; changed?() }
    }

    private func updateFaces() {
        var next: [String: NativeVoiceFace] = [:]
        faceOrder = []
        roomOverflow.isHidden = own || occupants.count <= 3
        roomOverflow.stringValue = "+\(max(0, occupants.count - 3))"
        roomOverflow.setAccessibilityLabel("\(max(0, occupants.count - 3)) more in the room")
        let columns = LiveNow.columns(width: Double(max(0, body.bounds.width - 24)), pitch: 42)
        if own && !isJoining {
            let split = LiveNow.fold(people, slots: LiveNow.faceSlots(columns: columns))
            for person in split.shown {
                let face = faces[person.id] ?? makeFace(id: person.id)
                face.update(person)
                next[person.id] = face; faceOrder.append(face)
            }
            if !split.folded.isEmpty {
                let face = faces["+more"] ?? makeFace(id: nil)
                face.updateMore(split.folded.count, speaking: split.folded.contains(where: \.speaking))
                next["+more"] = face; faceOrder.append(face)
            }
        } else if !own && live {
            for person in occupants.prefix(3) {
                let face = faces[person.id] ?? makeFace(id: person.id)
                face.updateRoom(person)
                next[person.id] = face; faceOrder.append(face)
            }
        }
        for face in faces.values where !next.values.contains(where: { $0 === face }) { face.removeFromSuperview() }
        faces = next
        let overflowWidth: CGFloat = roomOverflow.isHidden ? 0 : (roomOverflow.cell?.cellSize.width ?? 0) + 12
        let roomWidth = max(0, bounds.width - 84 - 12 - 8)
        let roomPitch = min(26, max(0, (roomWidth - 32 - (overflowWidth > 0 ? overflowWidth + 4 : 0)) / CGFloat(max(1, faceOrder.count - 1))))
        let faceTop: CGFloat = own ? (hasStatusLine ? 24 : 6) : 24
        for (index, face) in faceOrder.enumerated() {
            if face.superview == nil { body.addSubview(face) }
            // Avatar inside NativeVoiceFace is inset 2pt, so x = 10 aligns avatar edge strictly to the 12pt rail.
            face.frame = own ? NSRect(x: 10 + CGFloat(index % columns) * 42, y: faceTop + CGFloat(index / columns) * 42, width: 38, height: 38)
                : NSRect(x: 10 + CGFloat(index) * roomPitch, y: faceTop, width: 32, height: 32)
        }
        roomOverflow.frame = NSRect(x: 10 + CGFloat(max(0, faceOrder.count - 1)) * roomPitch + 36, y: faceTop + 6, width: overflowWidth, height: 20)
    }

    private func makeFace(id: String?) -> NativeVoiceFace {
        let face = NativeVoiceFace(open: openChat)
        face.showList = { [weak self, weak face] in
            guard let self, let face, self.own else { return }
            self.panels.participants(from: face, expanding: id)
        }
        return face
    }
    override func mouseDown(with event: NSEvent) { if live { openChat() } else { super.mouseDown(with: event) } }
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard let hit = super.hitTest(point) else { return nil }
        return live && !(hit is NSButton) ? self : hit
    }
    override func hoverChanged() { updateJoinVisibility(); if isHovered { prepareJoin() } }
    private func prepareJoin() { if let channel { model.prepareVoiceJoin(channel: channel) } }
    private func updateJoinVisibility(focused: Bool? = nil) {
        join.layer?.opacity = live || isHovered || (focused ?? (window?.firstResponder === join)) ? 1 : 0
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow(); visibility.track(window); updateTimer()
        availability?.cancel(); availability = nil
        if window != nil, let channel {
            availability = Task { [weak model] in
                guard let model else { return }; await model.refreshVoiceAvailability(channel: channel)
            }
        }
    }
    private func updateTimer() {
        guard visibility.visible, live, startedAt != nil, !isJoining else { timer?.invalidate(); timer = nil; return }
        guard timer == nil else { return }
        let timer = Timer(timeInterval: 1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.updateClock() }
        }
        RunLoop.main.add(timer, forMode: .common); self.timer = timer
    }
    private func updateClock() {
        let hide = !live || isJoining || startedAt == nil
        clock.isHidden = hide
        clock.textColor = (own && model.voice.phase == .reconnecting)
            ? NativeStyle.muted.withAlphaComponent(0.75)
            : NSColor(CaperTheme.voiceSessionGreen).withAlphaComponent(0.78)
        clock.stringValue = hide ? "" : (startedAt.map { VoicePresentation.duration(startedAt: $0, now: .now) } ?? "")
        clock.setAccessibilityValue(clock.stringValue)
    }
}

/// One native button owns the face's hit testing, keyboard and AX actions;
/// decorative avatar/badge subviews never steal the click.
@MainActor private final class NativeVoiceFace: NSButton {
    private let avatar = NativeAvatar()
    private let badge = NSImageView()
    /// Sharing their screen (web's live-screen-badge).
    private let screenBadge = NSImageView()
    private let ring = CALayer()
    private let open: () -> Void
    var showList: (() -> Void)?
    private var rounded = false
    init(open: @escaping () -> Void) {
        self.open = open
        super.init(frame: .zero)
        title = ""; isBordered = false; wantsLayer = true
        font = NativeStyle.font(12, bold: true); contentTintColor = NativeStyle.text
        target = self; action = #selector(opened)
        addSubview(avatar); addSubview(badge); addSubview(screenBadge); layer?.addSublayer(ring)
        screenBadge.image = NSImage(systemSymbolName: "display", accessibilityDescription: nil)
        screenBadge.contentTintColor = NSColor(CaperTheme.voiceSessionGreen)
        screenBadge.wantsLayer = true; screenBadge.layer?.backgroundColor = NativeStyle.blackout.cgColor
        screenBadge.layer?.cornerRadius = 8; screenBadge.setAccessibilityElement(false); screenBadge.isHidden = true
        ring.borderWidth = 2; ring.borderColor = NSColor(CaperTheme.voiceSessionGreen).cgColor
        badge.contentTintColor = NSColor(CaperTheme.error)
        badge.wantsLayer = true; badge.layer?.backgroundColor = NativeStyle.blackout.cgColor
        badge.layer?.cornerRadius = 8; badge.setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func resetCursorRects() { if isEnabled { addCursorRect(bounds, cursor: .pointingHand) } }
    @objc private func opened() { open() }
    func update(_ person: CallPerson) {
        title = ""; avatar.isHidden = false; rounded = person.picture != nil
        avatar.update(name: person.name, avatarId: person.avatarID, picture: person.picture)
        badge.isHidden = !person.muted && !person.deafened
        badge.image = NSImage(systemSymbolName: person.deafened ? "speaker.slash.fill" : "mic.slash.fill", accessibilityDescription: nil)
        ring.isHidden = !person.speaking
        screenBadge.isHidden = !person.sharing
        setAccessibilityLabel(person.name + (person.isSelf ? " (you)" : ""))
        setAccessibilityValue(VoicePresentation.state(person)); setAccessibilityIdentifier("voice-face-\(person.id)")
        toolTip = person.isSelf ? "\(person.name) (you): right-click for everyone" : "\(person.name): right-click for volume"
        setAccessibilityCustomActions([NSAccessibilityCustomAction(name: person.isSelf ? "Show everyone" : "Volume", handler: { [weak self] in self?.showList?(); return true })])
    }
    func updateMore(_ count: Int, speaking: Bool) {
        title = "+\(count)"; avatar.isHidden = true; badge.isHidden = true; screenBadge.isHidden = true; rounded = false; ring.isHidden = !speaking
        setAccessibilityLabel("\(count) more in the call"); setAccessibilityIdentifier("voice-faces-more")
        toolTip = "Right-click for everyone in the call"
        setAccessibilityCustomActions([NSAccessibilityCustomAction(name: "Show everyone", handler: { [weak self] in self?.showList?(); return true })])
    }
    func updateRoom(_ person: VoiceSpectator) {
        title = ""; avatar.isHidden = false; badge.isHidden = true; ring.isHidden = true
        screenBadge.isHidden = person.sharing != true
        avatar.update(name: person.name, avatarId: person.avatarId, picture: person.avatarPicture)
        setAccessibilityLabel(person.name); setAccessibilityValue(""); setAccessibilityCustomActions([])
        setAccessibilityIdentifier("room-face-\(person.id)"); toolTip = nil
    }
    override func layout() {
        super.layout()
        avatar.frame = bounds.insetBy(dx: 2, dy: 2)
        badge.frame = NSRect(x: bounds.width - 15, y: 0, width: 15, height: 15)
        screenBadge.frame = NSRect(x: bounds.width - 15, y: bounds.height - 15, width: 15, height: 15)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        ring.frame = bounds; ring.cornerRadius = rounded ? ProfilePicturePolicy.cornerRadius(side: bounds.width) : bounds.width / 2
        CATransaction.commit()
    }
    override func hitTest(_ point: NSPoint) -> NSView? { frame.contains(point) ? self : nil }
    override func rightMouseDown(with event: NSEvent) { showList?() }
}
