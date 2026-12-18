import CaperCore
import UIKit

/// A reusable native list cell, with the same full-width insets as channel rows.
final class NativeBrowseCell: UICollectionViewListCell {
    private var displayed: UIView?
    func show(_ view: UIView, inset: CGFloat = 16) {
        guard displayed !== view || view.superview !== contentView else { return }
        if displayed?.superview === contentView { displayed?.removeFromSuperview() }
        displayed = view
        view.translatesAutoresizingMaskIntoConstraints = false; contentView.addSubview(view)
        NSLayoutConstraint.activate([
            view.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: inset),
            view.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -inset),
            view.topAnchor.constraint(equalTo: contentView.topAnchor), view.bottomAnchor.constraint(equalTo: contentView.bottomAnchor),
        ])
    }
    override func prepareForReuse() {
        super.prepareForReuse()
        if displayed?.superview === contentView { displayed?.removeFromSuperview() }
        displayed = nil
    }
}

/// The rail observes badges independently of Browse's structural snapshots.
/// The selected space sits in the rail's SpaceGlowView plate behind it; only
/// where that can't draw does a thin accent ring mark it.
final class NativeSpaceTile: UIButton {
    static let side: CGFloat = 44
    static let corner: CGFloat = 12
    private let model: AppModel
    private let space: Space
    private let avatar = AvatarView(side: NativeSpaceTile.side, corner: NativeSpaceTile.corner)
    private let unread = UIView()
    private var pointerOver = false
    private let mentions = UIKitStyle.label(size: 11, weight: .bold)
    private let muted = UIImageView(image: UIKitStyle.icon("bell-off"))
    private let voice = UIImageView(image: UIKitStyle.icon("volume-2"))
    /// The official Caper space's check seal, on the tile's bottom-left corner.
    private let official = NativeSpaceTile.officialBadge()
    private let observer = ModelObserver()
    /// A check seal in the botanical accent on the rail's backdrop, as web's `space-rail-official`.
    static func officialBadge() -> UIImageView {
        let badge = UIImageView(image: UIImage(systemName: OfficialSpace.symbol, withConfiguration: UIImage.SymbolConfiguration(pointSize: 11, weight: .bold)))
        badge.tintColor = UIKitStyle.terracottaBright; badge.backgroundColor = UIKitStyle.blackout
        badge.contentMode = .center; badge.layer.cornerRadius = 9; badge.isUserInteractionEnabled = false
        badge.isAccessibilityElement = false
        return badge
    }
    init(model: AppModel, space: Space) {
        self.model = model; self.space = space
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        avatar.isUserInteractionEnabled = false; addSubview(avatar)
        NSLayoutConstraint.activate([avatar.centerXAnchor.constraint(equalTo: centerXAnchor), avatar.centerYAnchor.constraint(equalTo: centerYAnchor)])
        [unread, mentions, muted, voice, official].forEach { $0.isUserInteractionEnabled = false; addSubview($0) }
        addGestureRecognizer(UIHoverGestureRecognizer(target: self, action: #selector(hover(_:))))
        mentions.translatesAutoresizingMaskIntoConstraints = true; mentions.textAlignment = .center
        mentions.backgroundColor = UIKitStyle.terracotta; mentions.layer.cornerRadius = 9; mentions.clipsToBounds = true
        unread.backgroundColor = UIKitStyle.text; unread.layer.cornerRadius = 3
        for badge in [muted, voice] { badge.tintColor = UIKitStyle.text; badge.backgroundColor = UIKitStyle.blackout; badge.contentMode = .center; badge.layer.cornerRadius = 9 }
        layer.cornerRadius = Self.corner
        accessibilityIdentifier = "space-\(space.id)"
        addAction(UIAction { [weak self] _ in
            guard let self, !SwipeTapGuard.swiping else { return }; Task { await model.select(space: space) }
        }, for: .primaryActionTriggered)
        render()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    @objc private func hover(_ recognizer: UIHoverGestureRecognizer) {
        let next = recognizer.state == .began || recognizer.state == .changed
        guard next != pointerOver else { return }
        pointerOver = next; render()
    }
    override func didMoveToWindow() { super.didMoveToWindow(); if window != nil { observer.start { [weak self] in self?.render() } } else { observer.stop() } }
    override func layoutSubviews() {
        super.layoutSubviews()
        unread.frame = CGRect(x: -7, y: 19, width: 6, height: 6)
        let width = max(18, mentions.intrinsicContentSize.width + 8)
        mentions.frame = CGRect(x: bounds.width - width + 3, y: bounds.height - 15, width: width, height: 18)
        muted.frame = CGRect(x: -3, y: -3, width: 18, height: 18)
        voice.frame = CGRect(x: bounds.width - 15, y: -3, width: 18, height: 18)
        official.frame = CGRect(x: -3, y: bounds.height - 15, width: 18, height: 18)
    }
    private func render() {
        let selected = model.selectedSpaceID == space.id
        let isMuted = space.demo != true && model.notificationsMuted(.space(space.id))
        let activity = model.unreadSpaces.first { $0.id == space.id }
        let count = activity?.channels.reduce(0) { $0 + ($1.mentionCount ?? 0) } ?? 0
        let connected = model.account != nil && model.voice.phase == .connected && model.voice.context?.spaceID == space.id
        let voiceActive = model.account != nil && (connected || model.voiceActivitySpaceIDs.contains(space.id))
        let name = space.demo == true ? "Caper" : space.name
        avatar.show(name: name, avatarID: nil, picture: space.iconPicture); avatar.alpha = isMuted ? 0.55 : 1
        unread.isHidden = activity == nil; mentions.isHidden = count == 0; mentions.text = count > 99 ? "99+" : "\(count)"
        muted.isHidden = !isMuted; voice.isHidden = !voiceActive
        official.isHidden = !space.isOfficial
        voice.backgroundColor = connected ? UIColor(CaperTheme.voiceSessionGreen) : UIKitStyle.blackout
        // A hovered space gets a brighter ring.
        let lifted = pointerOver && !selected
        let ringed = selected && !SpaceGlowView.available
        layer.borderWidth = ringed ? 1.5 : lifted ? 1 : 0
        layer.borderColor = (ringed ? UIKitStyle.terracotta : UIKitStyle.text.withAlphaComponent(0.26)).cgColor
        accessibilityLabel = space.isOfficial ? "\(name), official" : name
        accessibilityValue = [model.openingSpaceID == space.id ? "Opening" : selected ? "Selected" : "",
            activity != nil ? "Unread messages" : "", count > 0 ? "\(count) \(count == 1 ? "mention" : "mentions")" : "",
            isMuted ? "Muted" : "", connected ? "Connected to voice" : voiceActive ? "Voice active" : ""].filter { !$0.isEmpty }.joined(separator: ", ")
        setNeedsLayout()
    }
}

/// A channel row, and once anyone is in its voice one card in its place: the
/// channel and the room's shared session time, then faces, names and Join or
/// Switch. Your own call's card opens everyone's volume.
final class NativeChannelView: UIStackView {
    /// Others' live cards: a 3% wash of the text color.
    private static let cardWash = CaperTheme.themed(UIColor.white.withAlphaComponent(0.03),
                                                    UIColor(red: 11 / 255, green: 11 / 255, blue: 12 / 255, alpha: 0.03))
    private let model: AppModel
    private let id: String
    private let show: (WorkspaceSheet) -> Void
    private let present: (UIViewController) -> Void
    private let openChat: () -> Void
    private let observer = ModelObserver()
    private let header = UIStackView()
    private let name = UIButton(type: .system)
    private let muteIcon = UIImageView(image: UIKitStyle.icon("bell-off")?.resized(to: 12))
    private let options = UIButton(type: .system)
    private let quick = UIButton(type: .system)
    private let presence: NativeChannelPresenceRow
    private var availability: Task<Void, Never>?
    private let external: Bool
    private var channel: Channel? {
        model.detail?.channels.first { $0.id == id } ?? (model.visitChannel?.id == id ? model.visitChannel : nil)
            ?? (model.directCallChannel?.id == id ? model.directCallChannel : nil)
    }
    init(model: AppModel, id: String, external: Bool = false, show: @escaping (WorkspaceSheet) -> Void,
         present: @escaping (UIViewController) -> Void, open: @escaping () -> Void) {
        self.model = model; self.id = id; self.external = external; self.show = show; self.present = present; self.openChat = open
        presence = NativeChannelPresenceRow(model: model, channelID: id, present: present, open: open)
        super.init(frame: .zero); axis = .vertical; spacing = 0
        header.spacing = 2; header.alignment = .center
        for view in [name, muteIcon, quick, presence.clock, options] { header.addArrangedSubview(view) }
        addArrangedSubview(header); addArrangedSubview(presence)
        name.titleLabel?.font = UIKitStyle.font(13, .medium); name.contentHorizontalAlignment = .leading
        name.titleLabel?.lineBreakMode = .byTruncatingTail
        name.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        muteIcon.contentMode = .center; muteIcon.isAccessibilityElement = false
        muteIcon.widthAnchor.constraint(equalToConstant: 12).isActive = true
        muteIcon.tintColor = UIKitStyle.muted
        name.addAction(UIAction { _ in if !SwipeTapGuard.swiping { open() } }, for: .primaryActionTriggered)
        quick.setImage(UIKitStyle.icon("headphones")?.resized(to: 18), for: .normal)
        quick.tintColor = UIKitStyle.muted
        quick.addAction(UIAction { [weak self] _ in
            guard let self, let channel, !SwipeTapGuard.swiping else { return }; ChannelVoiceAction(model: model, channel: channel).join()
        }, for: .primaryActionTriggered)
        quick.addAction(UIAction { [weak self] _ in self?.prepare() }, for: .touchDown)
        options.setImage(UIKitStyle.icon("ellipsis")?.resized(to: 18), for: .normal); options.tintColor = UIKitStyle.muted
        options.showsMenuAsPrimaryAction = true
        options.menu = UIMenu(children: [UIDeferredMenuElement.uncached { [weak self] completion in completion(self?.menu() ?? []) }])
        for button in [quick, options] { button.widthAnchor.constraint(equalToConstant: 44).isActive = true }
        header.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        render()
    }
    required init(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    deinit { availability?.cancel() }
    override func didMoveToWindow() {
        super.didMoveToWindow(); availability?.cancel(); availability = nil
        if window != nil {
            observer.start { [weak self] in self?.render() }
            if let channel { availability = Task { [model] in await model.refreshVoiceAvailability(channel: channel) } }
        } else { observer.stop() }
    }
    private func prepare() { if let channel { model.prepareVoiceJoin(channel: channel) } }
    private func menu() -> [UIMenuElement] {
        guard let channel else { return [] }
        var items: [UIMenuElement] = []
        if !channel.private, model.detail?.space.demo != true, model.can(Permission.createInvites) {
            items.append(UIAction(title: "Invite people…", image: UIImage(systemName: "person.badge.plus")) { [show] _ in show(.invitePeople(spaceID: channel.spaceId, channelID: channel.id)) })
        }
        if model.canOpenChannelSettings {
            items.append(UIAction(title: "Channel settings", image: UIImage(systemName: "gearshape")) { [show] _ in show(.manageChannel(channel)) })
        }
        if model.account != nil { items.append(UIMenu(options: .displayInline, children: NotificationMenus.channel(model, channel: channel))) }
        if channel.joined { items.append(UIAction(title: "Leave channel", image: UIImage(systemName: "rectangle.portrait.and.arrow.right"), attributes: .destructive) { [model, present] _ in present(UIKitHosting.leaveChannel(model: model, channel: channel)) }) }
        return items
    }
    private func render() {
        let own = model.voice.isActive(channelID: id)
        let people = VoicePresentation.occupants(model, channelID: id)
        let live = own || !people.isEmpty
        let channel = self.channel
        let channelName = channel?.name ?? (model.voice.context?.channelID == id ? model.voice.context?.channelName : nil) ?? ""
        // A DM's call has no channel row: a phone, not a hash, and the DM's own notification scope.
        let directCall = channel.map { $0.spaceId.isEmpty } ?? (model.voice.context?.channelID == id && model.voice.context?.direct == true)
        let muted = directCall ? model.notificationsMuted(.direct(id))
            : channel.map { model.notificationsMuted(.channel(spaceID: $0.spaceId, channelID: $0.id)) } ?? false
        let unread = channel.map { model.channelUnread($0.id) } ?? false
        var configuration = UIButton.Configuration.plain()
        var attributes = AttributeContainer(); attributes.font = UIKitStyle.font(13, .medium)
        configuration.attributedTitle = AttributedString(channelName + (unread ? " •" : ""), attributes: attributes)
        configuration.image = UIKitStyle.icon(directCall ? "phone" : channel?.private == true ? "lock" : "hash")?.resized(to: 14)
        configuration.imagePadding = 6; configuration.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 8, bottom: 0, trailing: 2)
        configuration.baseForegroundColor = model.selectedChannelID == id || live ? UIKitStyle.text : UIKitStyle.muted
        name.configuration = configuration; name.alpha = muted ? 0.55 : 1; muteIcon.isHidden = !muted
        name.accessibilityLabel = channelName + (channel?.private == true && !directCall ? ", private" : "")
        name.accessibilityValue = [model.openingChannelID == id ? "Opening" : model.selectedChannelID == id ? "Selected" : "", unread ? "Unread activity" : "", muted ? "Muted" : ""].filter { !$0.isEmpty }.joined(separator: ", ")
        name.accessibilityIdentifier = external ? "live-room-channel-\(id)" : "channel-\(id)"
        options.isHidden = external || model.detail?.space.demo == true; options.accessibilityLabel = "Channel options for \(channelName)"; options.accessibilityIdentifier = "channel-options-\(id)"
        quick.isHidden = live || channel == nil
        if let channel {
            let action = ChannelVoiceAction(model: model, channel: channel)
            quick.isEnabled = action.enabled; quick.isHidden = live || action.here
            quick.accessibilityLabel = action.description; quick.accessibilityHint = action.help; quick.accessibilityIdentifier = "join-voice-\(id)"
        }
        presence.isHidden = !live
        // A live channel is one card: voice green for your call (amber while
        // it connects), a faint wash for others'.
        let pending = own ? VoicePresentation.pending(model.voice) : nil
        isLayoutMarginsRelativeArrangement = live
        directionalLayoutMargins = live ? NSDirectionalEdgeInsets(top: 0, leading: 4, bottom: 4, trailing: 0) : .zero
        layer.cornerRadius = CaperTheme.Radius.control
        layer.cornerCurve = .continuous
        if live {
            backgroundColor = own ? (pending != nil ? UIColor(VoicePresentation.callAmberWash) : CaperTheme.UI.voiceSessionGreen.withAlphaComponent(0.06))
                : Self.cardWash
            layer.borderWidth = 1
            layer.borderColor = (own ? (pending != nil ? UIColor(VoicePresentation.callAmberBorder) : CaperTheme.UI.voiceSessionGreen.withAlphaComponent(0.34))
                : CaperTheme.UI.borderSubtle).cgColor
        } else {
            backgroundColor = .clear
            layer.borderWidth = 0
        }
        header.backgroundColor = (model.selectedChannelID == id && !SpaceGlowView.available) ? UIKitStyle.terracotta.withAlphaComponent(0.16) : .clear
        header.layer.cornerRadius = CaperTheme.Radius.control
        accessibilityIdentifier = own ? "own-voice-channel-\(id)" : live ? "live-room-\(id)" : nil
        accessibilityLabel = own ? (directCall ? "Your call with \(channelName)" : "Your call in #\(channelName)") : nil
    }
}

/// A live channel card's second row: faces with speaking rings, the names, and
/// Join or Switch on others' rooms. It also keeps the card's session time,
/// which its channel's header shows right-aligned.
private final class NativeChannelPresenceRow: UIView {
    private let model: AppModel
    private let channelID: String
    private let present: (UIViewController) -> Void
    private let open: () -> Void
    private let observer = ModelObserver()
    private let surface = UIView()
    /// The room's shared session time, for everyone: voice green on your
    /// call's card, muted on others'. NativeChannelView places it.
    let clock = UIKitStyle.label(size: 11, weight: .medium, color: UIKitStyle.muted)
    private let facesStack = UIStackView()
    private let overflowLabel = UIKitStyle.label(size: 10, weight: .bold)
    private let summary = UIKitStyle.label(size: 11, color: UIKitStyle.muted)
    private lazy var join = CaperButton("Join", kind: .primary, size: 12) { [weak self] in
        guard let self, let channel else { return }; ChannelVoiceAction(model: model, channel: channel).join()
    }
    private var timer: Timer?
    private var backgrounded = false
    private var lifecycleObservers: [NSObjectProtocol] = []
    private var own = false
    private var live = false
    private var people: [CallPerson] = []
    private var occupants: [VoiceSpectator] = []
    private var startedAt: Double?
    private var faceKey: [String] = []
    private var faceIDs: [String] = []
    private var channel: Channel? {
        model.detail?.channels.first { $0.id == channelID } ?? (model.visitChannel?.id == channelID ? model.visitChannel : nil)
            ?? (model.directCallChannel?.id == channelID ? model.directCallChannel : nil)
    }

    init(model: AppModel, channelID: String, present: @escaping (UIViewController) -> Void, open: @escaping () -> Void) {
        self.model = model; self.channelID = channelID; self.present = present; self.open = open
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        surface.translatesAutoresizingMaskIntoConstraints = false
        surface.layer.cornerRadius = CaperTheme.Radius.item
        surface.clipsToBounds = true
        addSubview(surface)
        clock.font = UIFontMetrics.default.scaledFont(for: .monospacedDigitSystemFont(ofSize: 11, weight: .medium))
        clock.accessibilityLabel = "Voice session duration"
        clock.setContentHuggingPriority(.required, for: .horizontal)
        clock.setContentCompressionResistancePriority(.required, for: .horizontal)
        clock.isHidden = true

        facesStack.axis = .horizontal
        facesStack.spacing = -5
        facesStack.alignment = .center
        facesStack.isUserInteractionEnabled = false

        overflowLabel.backgroundColor = UIKitStyle.composer
        overflowLabel.layer.cornerRadius = CaperTheme.Radius.control - 4
        overflowLabel.clipsToBounds = true
        overflowLabel.textAlignment = .center
        overflowLabel.setContentCompressionResistancePriority(.required, for: .horizontal)

        summary.lineBreakMode = .byTruncatingTail
        summary.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        summary.setContentHuggingPriority(.defaultLow, for: .horizontal)

        join.addAction(UIAction { [weak self] _ in if let self, let channel { model.prepareVoiceJoin(channel: channel) } }, for: .touchDown)
        join.setContentCompressionResistancePriority(.required, for: .horizontal)

        let content = UIStackView(arrangedSubviews: [facesStack, overflowLabel, summary, join])
        content.axis = .horizontal
        content.spacing = 6
        content.alignment = .center
        content.translatesAutoresizingMaskIntoConstraints = false
        surface.addSubview(content)

        let tap = UITapGestureRecognizer(target: self, action: #selector(opened(_:)))
        tap.delegate = self
        addGestureRecognizer(tap)
        addGestureRecognizer(UILongPressGestureRecognizer(target: self, action: #selector(held)))

        NSLayoutConstraint.activate([
            surface.leadingAnchor.constraint(equalTo: leadingAnchor),
            surface.trailingAnchor.constraint(equalTo: trailingAnchor),
            surface.topAnchor.constraint(equalTo: topAnchor),
            surface.bottomAnchor.constraint(equalTo: bottomAnchor),
            surface.heightAnchor.constraint(greaterThanOrEqualToConstant: 36),
            overflowLabel.heightAnchor.constraint(equalToConstant: 18),
            overflowLabel.widthAnchor.constraint(greaterThanOrEqualToConstant: 22),
            join.heightAnchor.constraint(equalToConstant: 30),
            content.leadingAnchor.constraint(equalTo: surface.leadingAnchor, constant: 6),
            content.trailingAnchor.constraint(equalTo: surface.trailingAnchor, constant: -6),
            content.topAnchor.constraint(equalTo: surface.topAnchor, constant: 4),
            content.bottomAnchor.constraint(equalTo: surface.bottomAnchor, constant: -4),
        ])
        // A call keeps Caper running in the background; the clock stops
        // there and shows the current time again as soon as it returns.
        backgrounded = UIApplication.shared.applicationState == .background
        let center = NotificationCenter.default
        lifecycleObservers = [
            center.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.backgrounded = true; self?.syncTimer() }
            },
            center.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.backgrounded = false; self?.updateSummary(); self?.syncTimer() }
            },
        ]
        render()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { timer?.invalidate(); lifecycleObservers.forEach(NotificationCenter.default.removeObserver) }

    override func didMoveToWindow() {
        super.didMoveToWindow(); timer?.invalidate(); timer = nil
        if window != nil {
            observer.start { [weak self] in self?.render() }
            syncTimer()
        } else { observer.stop() }
    }

    private func syncTimer() {
        if window != nil && startedAt != nil && !backgrounded {
            if timer == nil {
                timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
                    MainActor.assumeIsolated { self?.updateSummary() }
                }
            }
        } else {
            timer?.invalidate(); timer = nil
        }
    }

    /// In your own call a tap on another person's face opens their audio
    /// controls; anywhere else, everyone's volume. Other rooms open their chat.
    @objc private func opened(_ gesture: UITapGestureRecognizer) {
        guard !SwipeTapGuard.swiping else { return }
        guard own else { open(); return }
        let point = gesture.location(in: facesStack)
        // Faces overlap; the later one draws on top.
        let hit = zip(facesStack.arrangedSubviews, faceIDs).reversed().first { $0.0.frame.insetBy(dx: -2, dy: -8).contains(point) }
        showVolume(person: hit?.1)
    }
    @objc private func held(_ gesture: UILongPressGestureRecognizer) {
        guard gesture.state == .began, own else { return }
        showVolume(person: nil)
    }
    /// The drawer's volume sheet, opened on `id` (your own face opens your
    /// input and output volume), else on the only other person when there is
    /// just one, or on your own when you are alone.
    private func showVolume(person id: String?) {
        let others = people.filter { !$0.isSelf }.map(\.id)
        let me = people.first { $0.isSelf }?.id
        let target = id.flatMap { $0 == me || others.contains($0) ? $0 : nil }
            ?? (others.count == 1 ? others.first : others.isEmpty ? me : nil)
        present(NativeVoiceParticipants(model: model, channelID: channelID, expanded: target))
    }

    private func render() {
        own = model.voice.isActive(channelID: channelID)
        people = own ? VoicePresentation.people(model) : []
        occupants = own ? [] : VoicePresentation.occupants(model, channelID: channelID)
        live = own || !occupants.isEmpty
        startedAt = own ? VoicePresentation.startedAt(model)
            : model.voicePresence.sessionStartedAt(for: channelID) ?? model.visitVoicePresence.sessionStartedAt(for: channelID)
            ?? model.directCallPresence.sessionStartedAt(for: channelID)
        syncTimer()
        let isJoining = own && model.voice.phase == .joining
        // The card (NativeChannelView) carries the wash; this row stays clear.
        surface.backgroundColor = .clear
        overflowLabel.backgroundColor = UIKitStyle.composer

        let shown: [(id: String, name: String, avatarID: Int?, picture: CaperPicture?, speaking: Bool)]
        let total: Int
        if own && !isJoining {
            shown = people.prefix(3).map { ($0.id, $0.name, $0.avatarID, $0.picture, $0.speaking) }
            total = people.count
        } else if !own {
            shown = occupants.prefix(3).map { ($0.id, $0.name, $0.avatarId, $0.avatarPicture, false) }
            total = occupants.count
        } else {
            shown = []
            total = 0
        }
        let key = shown.map { "\(own)|\($0.id)|\($0.name)|\($0.avatarID ?? -1)|\($0.picture?.asset ?? "")" }
        if key != faceKey {
            faceKey = key
            faceIDs = shown.map { $0.id }
            facesStack.arrangedSubviews.forEach { $0.removeFromSuperview() }
            for item in shown {
                let face = NativeCompactAvatar(side: 22)
                face.update(name: item.name, avatarID: item.avatarID, picture: item.picture, speaking: item.speaking)
                face.accessibilityIdentifier = own ? "voice-face-\(item.id)" : "room-face-\(item.id)"
                if own {
                    // VoiceOver activation taps the face's centre, which the row's tap reads.
                    let isSelf = people.first { $0.id == item.id }?.isSelf == true
                    face.isAccessibilityElement = true
                    face.accessibilityLabel = item.name + (isSelf ? " (you)" : "")
                    face.accessibilityTraits = .button
                    face.accessibilityHint = "Opens volume controls"
                }
                facesStack.addArrangedSubview(face)
            }
        } else {
            for (view, item) in zip(facesStack.arrangedSubviews, shown) {
                (view as? NativeCompactAvatar)?.setSpeaking(item.speaking)
            }
        }
        facesStack.isHidden = shown.isEmpty
        let extra = max(0, total - 3)
        overflowLabel.isHidden = extra == 0
        overflowLabel.text = "+\(extra)"
        overflowLabel.accessibilityIdentifier = own ? "voice-faces-more" : "room-faces-more"
        summary.accessibilityTraits = own ? .button : .staticText
        summary.accessibilityHint = own ? "Opens volume controls" : nil

        join.isHidden = own || channel == nil
        if let channel, !own {
            let action = ChannelVoiceAction(model: model, channel: channel)
            join.setTitle(action.title)
            join.isEnabled = action.enabled
            join.accessibilityLabel = action.description
            join.accessibilityHint = action.help
            join.accessibilityIdentifier = "live-join-\(channelID)"
        }
        updateSummary()
    }

    private func updateSummary() {
        if own {
            let pending = VoicePresentation.pending(model.voice)
            let ring = pending == nil ? model.voice.ring : nil
            if let pending {
                summary.text = pending
                summary.textColor = UIColor(VoicePresentation.connecting)
            } else if let ring {
                summary.text = ring.label
                summary.textColor = ring == .calling ? CaperTheme.UI.voiceSessionGreen : UIKitStyle.muted
            } else if people.count <= 1 {
                summary.text = "Just you"
                summary.textColor = CaperTheme.UI.voiceSessionGreen
            } else {
                summary.text = LiveNow.names(people.map { $0.isSelf ? "You" : $0.name })
                summary.textColor = CaperTheme.UI.voiceSessionGreen
            }
        } else {
            summary.text = LiveNow.roomNames(occupants)
            summary.textColor = UIKitStyle.muted
        }
        // While your call joins, its summary says Connecting… instead.
        let time = live && !(own && model.voice.phase == .joining) ? startedAt.map { VoicePresentation.duration(startedAt: $0, now: .now) } : nil
        clock.isHidden = time == nil
        clock.text = time
        clock.accessibilityValue = time
        clock.textColor = own ? CaperTheme.UI.voiceSessionGreen : UIKitStyle.muted
    }
}

extension NativeChannelPresenceRow: UIGestureRecognizerDelegate {
    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        var view = touch.view
        while let current = view, current !== self { if current is UIControl { return false }; view = current.superview }
        return true
    }
}

/// Your call, docked above the account row, with Share and Leave beside its
/// name. When its channel's card is listed above, the name is one slim line
/// (dot and `#channel`): the card carries the time and the people. Otherwise
/// (another space, a DM, a visited channel) `#channel` sits over dot · timer
/// · space, with the others beneath, who open everyone's volume. Mute, Deafen
/// and the loudspeaker stay in the deck below, as the phone's account row has none.
final class NativeVoiceDrawer: UIView {
    var onStateChange: ((_ active: Bool, _ pending: Bool) -> Void)? {
        didSet { onStateChange?(active, pending) }
    }
    private let model: AppModel
    private let present: (UIViewController) -> Void
    private let observer = ModelObserver()
    private let stack = UIStackView()
    private let dot = UIView()
    /// The slim line's dot, beside `#channel`.
    private let titleDot = UIView()
    private let channelButton = UIButton(type: .custom)
    private let titleLabel = UIKitStyle.label(size: 13, weight: .bold)
    private let clockLabel = UIKitStyle.label(size: 11, color: CaperTheme.UI.voiceSessionGreen)
    private let statusLabel = UIKitStyle.label(size: 11, weight: .medium, color: UIKitStyle.muted)
    private let timerSepLabel = UIKitStyle.label("·", size: 11, color: UIKitStyle.muted)
    private let spaceSepLabel = UIKitStyle.label("·", size: 11, color: UIKitStyle.muted)
    private let spaceLabel = UIKitStyle.label(size: 11, color: UIKitStyle.muted)
    private let metaLine = UIStackView()
    private let othersDivider = UIView()
    private let othersButton = UIButton(type: .custom)
    private let otherFacesStack = UIStackView()
    private let othersOverflow = UIKitStyle.label(size: 10, weight: .bold)
    private let othersNames = UIKitStyle.label(size: 12, color: UIKitStyle.muted)
    private let othersCue = UIImageView(image: UIImage(systemName: "slider.horizontal.3"))
    private let deckDivider = UIView()
    private let deck = UIStackView()
    private lazy var mute = IconButton(icon: "mic", label: "Mute microphone", side: 44) { [model] in VoicePresentation.toggleMute(model.voice) }
    private lazy var deafen = IconButton(icon: "headphones", label: "Deafen audio", side: 44) { [model] in VoicePresentation.toggleDeafen(model.voice) }
    /// Loudspeaker or earpiece, while the call plays on the phone itself.
    private lazy var speaker = IconButton(icon: "volume-2", label: "Speaker", side: 44) { [model] in
        CaperHaptics.tap(); model.voice.setSpeakerOutput(!model.voice.speakerOutput)
    }
    /// Share your screen through the system's broadcast picker.
    private lazy var share = ScreenShareButton(model: model)
    private lazy var leave: IconButton = {
        let button = IconButton(icon: "phone-off", label: "Disconnect", size: 18, side: 44) { [model] in VoicePresentation.leave(model) }
        button.tintColor = UIKitStyle.voiceOff
        button.backgroundColor = UIKitStyle.voiceOff.withAlphaComponent(0.15)
        button.layer.cornerRadius = CaperTheme.Radius.control
        return button
    }()
    /// The call's channel card is listed in the space shown: one slim line.
    private var slim = false
    private var timer: Timer?
    private var backgrounded = false
    private var lifecycleObservers: [NSObjectProtocol] = []
    private var active = false
    private var pending = false
    private var showSpace = false
    private var startedAt: Double?
    private var otherKey: [String] = []

    init(model: AppModel, present: @escaping (UIViewController) -> Void) {
        self.model = model
        self.present = present
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        clipsToBounds = true
        accessibilityIdentifier = "voice-call-card"

        dot.layer.cornerRadius = 3
        dot.translatesAutoresizingMaskIntoConstraints = false
        dot.isAccessibilityElement = false

        titleLabel.lineBreakMode = .byTruncatingTail
        titleLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        clockLabel.font = .monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        clockLabel.accessibilityLabel = "Voice session duration"
        clockLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        statusLabel.accessibilityIdentifier = "voice-call-status"
        statusLabel.lineBreakMode = .byTruncatingTail
        statusLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        timerSepLabel.isAccessibilityElement = false
        timerSepLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        spaceSepLabel.isAccessibilityElement = false
        spaceSepLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        spaceLabel.lineBreakMode = .byTruncatingTail
        spaceLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        // `#channel` on top, flat dot + status/timer + space below; slim, the dot leads `#channel`.
        titleDot.layer.cornerRadius = 3
        titleDot.translatesAutoresizingMaskIntoConstraints = false
        titleDot.isAccessibilityElement = false
        let titleLine = UIStackView(arrangedSubviews: [titleDot, titleLabel])
        titleLine.spacing = 7; titleLine.alignment = .center
        metaLine.addArrangedSubview(dot)
        [statusLabel, timerSepLabel, clockLabel, spaceSepLabel, spaceLabel, UIView()].forEach(metaLine.addArrangedSubview)
        metaLine.spacing = 5; metaLine.alignment = .center
        let headerInner = UIStackView(arrangedSubviews: [titleLine, metaLine])
        headerInner.axis = .vertical; headerInner.spacing = 2
        headerInner.isUserInteractionEnabled = false
        headerInner.translatesAutoresizingMaskIntoConstraints = false
        channelButton.translatesAutoresizingMaskIntoConstraints = false
        channelButton.accessibilityIdentifier = "voice-call-channel"
        channelButton.addSubview(headerInner)
        channelButton.addAction(UIAction { [model] _ in
            Task { await model.openVoiceContext() }
        }, for: .primaryActionTriggered)

        othersDivider.translatesAutoresizingMaskIntoConstraints = false
        otherFacesStack.axis = .horizontal
        otherFacesStack.spacing = -5
        otherFacesStack.alignment = .center
        otherFacesStack.isUserInteractionEnabled = false
        othersOverflow.backgroundColor = UIKitStyle.raised
        othersOverflow.layer.cornerRadius = 9
        othersOverflow.clipsToBounds = true
        othersOverflow.textAlignment = .center
        othersOverflow.setContentCompressionResistancePriority(.required, for: .horizontal)
        othersNames.lineBreakMode = .byTruncatingTail
        othersNames.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        othersCue.tintColor = UIKitStyle.muted
        othersCue.contentMode = .center
        othersCue.preferredSymbolConfiguration = UIImage.SymbolConfiguration(pointSize: 11, weight: .medium)
        othersCue.setContentCompressionResistancePriority(.required, for: .horizontal)
        let othersInner = UIStackView(arrangedSubviews: [otherFacesStack, othersOverflow, othersNames, othersCue])
        othersInner.spacing = 6; othersInner.alignment = .center
        othersInner.isUserInteractionEnabled = false
        othersInner.translatesAutoresizingMaskIntoConstraints = false
        othersButton.translatesAutoresizingMaskIntoConstraints = false
        othersButton.accessibilityIdentifier = "voice-drawer-others"
        othersButton.addSubview(othersInner)
        othersButton.addAction(UIAction { [weak self] _ in
            guard let self, let channelID = self.model.voice.context?.channelID else { return }
            self.present(NativeVoiceParticipants(model: self.model, channelID: channelID, expanded: nil))
        }, for: .primaryActionTriggered)

        deckDivider.translatesAutoresizingMaskIntoConstraints = false
        mute.accessibilityIdentifier = "voice-call-mute"
        deafen.accessibilityIdentifier = "voice-call-deafen"
        speaker.accessibilityIdentifier = "voice-call-loudspeaker"
        leave.accessibilityIdentifier = "voice-call-leave"
        for button in [mute, deafen, speaker] {
            button.layer.cornerRadius = CaperTheme.Radius.control
            button.layer.borderWidth = 0
        }
        deck.axis = .horizontal
        deck.spacing = 8
        deck.alignment = .center
        deck.distribution = .fill
        deck.isLayoutMarginsRelativeArrangement = true
        deck.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 6, leading: 10, bottom: 8, trailing: 10)
        let deckSpacer = UIView()
        deckSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        deckSpacer.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        [mute, deafen, speaker, deckSpacer].forEach(deck.addArrangedSubview)

        // Share and Leave: two small icons beside the call's name.
        let head = UIStackView(arrangedSubviews: [channelButton, share.view, leave])
        head.spacing = 4; head.alignment = .center
        head.isLayoutMarginsRelativeArrangement = true
        head.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 8)

        stack.axis = .vertical
        stack.spacing = 0
        stack.translatesAutoresizingMaskIntoConstraints = false
        [head, othersDivider, othersButton, deckDivider, deck].forEach(stack.addArrangedSubview)
        addSubview(stack)

        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: trailingAnchor),
            stack.topAnchor.constraint(equalTo: topAnchor),
            stack.bottomAnchor.constraint(equalTo: bottomAnchor),
            dot.widthAnchor.constraint(equalToConstant: 6),
            dot.heightAnchor.constraint(equalToConstant: 6),
            titleDot.widthAnchor.constraint(equalToConstant: 6),
            titleDot.heightAnchor.constraint(equalToConstant: 6),
            headerInner.leadingAnchor.constraint(equalTo: channelButton.leadingAnchor, constant: 12),
            headerInner.trailingAnchor.constraint(equalTo: channelButton.trailingAnchor, constant: -12),
            headerInner.topAnchor.constraint(equalTo: channelButton.topAnchor, constant: 8),
            headerInner.bottomAnchor.constraint(equalTo: channelButton.bottomAnchor, constant: -8),
            channelButton.heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
            othersDivider.heightAnchor.constraint(equalToConstant: 1),
            othersOverflow.heightAnchor.constraint(equalToConstant: 18),
            othersOverflow.widthAnchor.constraint(greaterThanOrEqualToConstant: 22),
            othersInner.leadingAnchor.constraint(equalTo: othersButton.leadingAnchor, constant: 12),
            othersInner.trailingAnchor.constraint(equalTo: othersButton.trailingAnchor, constant: -12),
            othersInner.topAnchor.constraint(equalTo: othersButton.topAnchor, constant: 6),
            othersInner.bottomAnchor.constraint(equalTo: othersButton.bottomAnchor, constant: -6),
            othersButton.heightAnchor.constraint(greaterThanOrEqualToConstant: 38),
            deckDivider.heightAnchor.constraint(equalToConstant: 1),
        ])
        isHidden = true
        // A call keeps Caper running in the background; the clock stops
        // there and shows the current time again as soon as it returns.
        backgrounded = UIApplication.shared.applicationState == .background
        let center = NotificationCenter.default
        lifecycleObservers = [
            center.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.backgrounded = true; self?.syncTimer() }
            },
            center.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.backgrounded = false; self?.updateClock(); self?.syncTimer() }
            },
        ]
        render()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit { timer?.invalidate(); lifecycleObservers.forEach(NotificationCenter.default.removeObserver) }

    override func didMoveToWindow() {
        super.didMoveToWindow(); timer?.invalidate(); timer = nil
        if window != nil {
            observer.start { [weak self] in self?.render() }
            syncTimer()
        } else { observer.stop() }
    }

    private func syncTimer() {
        if window != nil && startedAt != nil && !backgrounded {
            if timer == nil {
                timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
                    MainActor.assumeIsolated { self?.updateClock() }
                }
            }
        } else {
            timer?.invalidate(); timer = nil
        }
    }

    private func render() {
        let wasActive = active
        let wasPending = pending
        active = VoicePresentation.active(model.voice)
        let context = model.voice.context
        let pendingText = active ? VoicePresentation.pending(model.voice) : nil
        let isJoining = active && model.voice.phase == .joining
        let isLeaving = active && model.voice.phase == .leaving
        pending = active && (model.voice.phase == .joining || model.voice.phase == .reconnecting)
        startedAt = active ? VoicePresentation.startedAt(model) : nil
        syncTimer()
        isHidden = !active

        guard active, let context else {
            dot.layer.removeAnimation(forKey: "pulse")
            titleDot.layer.removeAnimation(forKey: "pulse")
            if wasActive != active || wasPending != pending { onStateChange?(false, false) }
            return
        }

        let place = context.label
        accessibilityLabel = "Your call in \(place)"
        let elsewhere = !context.direct && !context.spaceID.isEmpty && context.spaceID != model.detail?.space.id
        showSpace = elsewhere && !context.spaceName.isEmpty
        // Its card is listed in the space shown: the card carries the time and people.
        slim = !context.direct && !context.spaceID.isEmpty && context.spaceID == model.detail?.space.id
            && model.detail?.channels.contains(where: { $0.id == context.channelID }) == true
        metaLine.isHidden = slim
        titleDot.isHidden = !slim
        titleLabel.text = place
        channelButton.accessibilityLabel = showSpace ? "\(place) · \(context.spaceName)" : place
        spaceLabel.text = showSpace ? context.spaceName : nil
        spaceLabel.isHidden = !showSpace

        let ring = pendingText == nil ? model.voice.ring : nil
        let statusText = pendingText ?? ring?.label
        let quietStatus = isLeaving || ring == .noAnswer
        let showFallbackLive = statusText == nil && (isJoining || isLeaving || startedAt == nil)
        statusLabel.text = statusText ?? (showFallbackLive ? "In voice" : nil)
        statusLabel.isHidden = statusText == nil && !showFallbackLive
        statusLabel.textColor = quietStatus ? UIKitStyle.muted
            : pending ? UIColor(VoicePresentation.connecting)
            : (ring == .calling || showFallbackLive) ? CaperTheme.UI.voiceSessionGreen : UIKitStyle.muted

        dot.backgroundColor = quietStatus ? UIKitStyle.muted
            : pending ? UIColor(VoicePresentation.connecting) : CaperTheme.UI.voiceSessionGreen
        titleDot.backgroundColor = dot.backgroundColor
        othersDivider.backgroundColor = UIKitStyle.border
        deckDivider.backgroundColor = UIKitStyle.border
        deck.backgroundColor = .clear

        // Pulses only while connecting or reconnecting; a connected call's dot holds a steady flat green.
        for shown in [dot, titleDot] {
            if pending, !UIKitStyle.reduceMotion {
                if shown.layer.animation(forKey: "pulse") == nil {
                    let pulse = CABasicAnimation(keyPath: "opacity")
                    pulse.fromValue = 1.0; pulse.toValue = 0.35; pulse.duration = 0.7
                    pulse.autoreverses = true; pulse.repeatCount = .infinity
                    pulse.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
                    shown.layer.add(pulse, forKey: "pulse")
                }
            } else {
                shown.layer.removeAnimation(forKey: "pulse")
                shown.layer.opacity = 1
            }
        }

        // ZERO duplicate self-profile: filter out self from the drawer strip.
        let others = VoicePresentation.people(model).filter { !$0.isSelf }
        let showOthers = !slim && !isJoining && !others.isEmpty
        othersDivider.isHidden = !showOthers
        othersButton.isHidden = !showOthers
        if showOthers {
            let names = LiveNow.names(others.map(\.name))
            othersNames.text = names
            othersButton.accessibilityLabel = "Others in \(place): \(names)"
            othersButton.accessibilityHint = "Opens everyone's volume"
            let shown = Array(others.prefix(4))
            let key = shown.map { "\($0.id)|\($0.name)|\($0.avatarID ?? -1)|\($0.picture?.asset ?? "")" }
            if key != otherKey {
                otherKey = key
                otherFacesStack.arrangedSubviews.forEach { $0.removeFromSuperview() }
                for person in shown {
                    let face = NativeCompactAvatar(side: 22)
                    face.update(name: person.name, avatarID: person.avatarID, picture: person.picture, speaking: person.speaking)
                    face.accessibilityIdentifier = "voice-face-\(person.id)"
                    otherFacesStack.addArrangedSubview(face)
                }
            } else {
                for (view, person) in zip(otherFacesStack.arrangedSubviews, shown) {
                    (view as? NativeCompactAvatar)?.setSpeaking(person.speaking)
                }
            }
            let extra = max(0, others.count - 4)
            othersOverflow.isHidden = extra == 0
            othersOverflow.text = "+\(extra)"
        }

        let controlFill = UIColor(VoicePresentation.callControlFill)
        mute.setImage(UIKitStyle.icon(model.voice.muted ? "mic-off" : "mic")?.resized(to: 18), for: .normal)
        mute.accessibilityLabel = model.voice.muted ? "Unmute microphone" : "Mute microphone"
        mute.accessibilityValue = model.voice.muted ? "Muted" : "On"
        mute.isEnabled = !model.voice.speakBlocked
        mute.accessibilityHint = model.voice.speakBlocked ? VoiceClient.speakBlockedHelp : nil
        mute.tintColor = model.voice.muted ? UIKitStyle.voiceOff : UIKitStyle.text
        mute.backgroundColor = model.voice.muted ? UIKitStyle.voiceOff.withAlphaComponent(0.15) : controlFill

        deafen.setImage(UIKitStyle.icon(model.voice.deafened ? "headphone-off" : "headphones")?.resized(to: 18), for: .normal)
        deafen.accessibilityLabel = model.voice.deafened ? "Undeafen audio" : "Deafen audio"
        deafen.accessibilityValue = model.voice.deafened ? "Deafened" : "On"
        deafen.tintColor = model.voice.deafened ? UIKitStyle.voiceOff : UIKitStyle.text
        deafen.backgroundColor = model.voice.deafened ? UIKitStyle.voiceOff.withAlphaComponent(0.15) : controlFill

        speaker.isHidden = !model.voice.builtInOutput
        let loud = model.voice.speakerOutput
        speaker.setImage(UIKitStyle.icon(loud ? "volume-2" : "smartphone")?.resized(to: 18), for: .normal)
        speaker.accessibilityValue = loud ? "On" : "Off, earpiece"
        speaker.accessibilityTraits = loud ? [.button, .selected] : .button
        speaker.tintColor = UIKitStyle.text
        speaker.backgroundColor = controlFill

        // Share stays neutral beside the name; it washes green while sharing.
        share.render(joining: isJoining, controlFill: .clear)

        updateClock()
        if wasActive != active || wasPending != pending { onStateChange?(active, pending) }
    }

    private func updateClock() {
        let hide = !active || slim || model.voice.phase == .joining || model.voice.phase == .leaving || startedAt == nil
        clockLabel.isHidden = hide
        clockLabel.textColor = (active && model.voice.phase == .reconnecting)
            ? UIKitStyle.muted
            : CaperTheme.UI.voiceSessionGreen
        clockLabel.text = hide ? nil : startedAt.map { VoicePresentation.duration(startedAt: $0, now: .now) }
        clockLabel.accessibilityValue = clockLabel.text
        timerSepLabel.isHidden = hide || statusLabel.isHidden
        spaceSepLabel.isHidden = !showSpace || (hide && statusLabel.isHidden)
    }
}

/// Compact circular/rounded avatar with a live emerald speaking ring, shared by
/// B1 nested presence sub-rows and the A2 attached drawer's others strip.
private final class NativeCompactAvatar: UIView {
    private let side: CGFloat
    private let avatar: AvatarView
    private let ring = CALayer()
    private var rounded = false

    init(side: CGFloat) {
        self.side = side
        self.avatar = AvatarView(side: side - 3)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        isUserInteractionEnabled = false
        addSubview(avatar)
        layer.addSublayer(ring)
        ring.borderColor = CaperTheme.UI.voiceSessionGreen.cgColor
        ring.borderWidth = 1.5
        ring.isHidden = true
        NSLayoutConstraint.activate([
            widthAnchor.constraint(equalToConstant: side),
            heightAnchor.constraint(equalToConstant: side),
            avatar.centerXAnchor.constraint(equalTo: centerXAnchor),
            avatar.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func update(name: String, avatarID: Int?, picture: CaperPicture?, speaking: Bool) {
        rounded = picture != nil
        avatar.show(name: name, avatarID: avatarID, picture: picture)
        ring.isHidden = !speaking
        setNeedsLayout()
    }

    func setSpeaking(_ speaking: Bool) {
        ring.isHidden = !speaking
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        ring.frame = bounds
        ring.cornerRadius = rounded ? ProfilePicturePolicy.cornerRadius(side: side) : side / 2
        CATransaction.commit()
    }
}

/// Participant volume bars are retained while speech/roster observations refresh.
private final class NativeVoiceParticipants: UIViewController {
    private let model: AppModel
    private let channelID: String
    private var expanded: String?
    private let observer = ModelObserver()
    private let body = UIStackView()
    private let titleLabel = UIKitStyle.label(size: 15, weight: .bold)
    private var rows: [String: NativeParticipantRow] = [:]
    init(model: AppModel, channelID: String, expanded: String?) {
        self.model = model; self.channelID = channelID; self.expanded = expanded
        super.init(nibName: nil, bundle: nil); modalPresentationStyle = .pageSheet
        sheetPresentationController?.detents = [.medium(), .large()]
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidLoad() {
        super.viewDidLoad(); view.backgroundColor = UIKitStyle.surface; view.accessibilityIdentifier = "voice-participants"
        let scroll = UIScrollView(); scroll.translatesAutoresizingMaskIntoConstraints = false; view.addSubview(scroll)
        body.axis = .vertical; body.spacing = 8; body.translatesAutoresizingMaskIntoConstraints = false; scroll.addSubview(body)
        titleLabel.accessibilityIdentifier = "voice-list-title"
        let close = CaperButton("Close", kind: .plain) { [weak self] in self?.dismiss(animated: false) }; close.accessibilityIdentifier = "voice-list-close"
        let header = UIStackView(arrangedSubviews: [titleLabel, close]); header.spacing = 8; body.addArrangedSubview(header)
        NSLayoutConstraint.activate([
            scroll.leadingAnchor.constraint(equalTo: view.leadingAnchor), scroll.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            scroll.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor), scroll.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            body.leadingAnchor.constraint(equalTo: scroll.contentLayoutGuide.leadingAnchor, constant: 16), body.trailingAnchor.constraint(equalTo: scroll.contentLayoutGuide.trailingAnchor, constant: -16),
            body.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor, constant: 16), body.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor, constant: -16),
            body.widthAnchor.constraint(equalTo: scroll.frameLayoutGuide.widthAnchor, constant: -32),
        ])
    }
    override func viewWillAppear(_ animated: Bool) { super.viewWillAppear(animated); observer.start { [weak self] in self?.render() } }
    override func viewDidDisappear(_ animated: Bool) { super.viewDidDisappear(animated); observer.stop() }
    private func render() {
        guard VoicePresentation.active(model.voice), model.voice.context?.channelID == channelID else { dismiss(animated: false); return }
        let people = VoicePresentation.people(model)
        titleLabel.text = "In \(model.voice.context?.label ?? "") · \(LiveNow.people(people.count))"
        let ids = Set(people.map(\.id))
        for id in Array(rows.keys) where !ids.contains(id) { rows.removeValue(forKey: id)?.removeFromSuperview() }
        for (index, person) in people.enumerated() {
            let row = rows[person.id] ?? NativeParticipantRow(voice: model.voice, id: person.id) { [weak self] in
                guard let self else { return }; expanded = expanded == person.id ? nil : person.id; render()
            }
            rows[person.id] = row; row.update(person, expanded: expanded == person.id)
            if !body.arrangedSubviews.indices.contains(index + 1) || body.arrangedSubviews[index + 1] !== row {
                body.removeArrangedSubview(row); body.insertArrangedSubview(row, at: index + 1)
            }
        }
    }
}

private final class NativeParticipantRow: UIStackView {
    private let voice: VoiceClient
    private let id: String
    private let avatar = AvatarView(side: 30)
    private let name = UIKitStyle.label(size: 13)
    private let status = UIKitStyle.label(size: 11, color: UIKitStyle.muted)
    /// Your input volume on your own row; their volume on anyone else's.
    private lazy var slider = UIKitVolumeBar(label: "Volume") { [weak self] value in
        guard let self else { return }
        if self.own { self.voice.setInputGain(value) } else { self.voice.setParticipantGain(value, participantID: self.id) }
    }
    private let localMute = UISwitch()
    private let muteRow = UIStackView()
    private let note = UIKitStyle.label("Only changes what you hear.", size: 10, color: UIKitStyle.muted)
    /// Your own row: Input, with Output beneath it.
    private var own = false
    private lazy var outputSlider = UIKitVolumeBar(label: "Output") { [weak self] value in self?.voice.setOutputGain(value) }
    private let controls = UIStackView()
    private let audio: CaperButton
    init(voice: VoiceClient, id: String, toggle: @escaping () -> Void) {
        self.voice = voice; self.id = id; audio = CaperButton("Audio ⌄", kind: .compact, size: 11, handler: toggle)
        super.init(frame: .zero); axis = .vertical; spacing = 8
        isLayoutMarginsRelativeArrangement = true; directionalLayoutMargins = NSDirectionalEdgeInsets(top: 8, leading: 8, bottom: 8, trailing: 8)
        let words = UIStackView(arrangedSubviews: [name, status]); words.axis = .vertical; words.spacing = 2
        let header = UIStackView(arrangedSubviews: [avatar, words, audio]); header.spacing = 10; header.alignment = .center; addArrangedSubview(header)
        controls.axis = .vertical; controls.spacing = 6; addArrangedSubview(controls)
        for gain in [slider, outputSlider] { gain.heightAnchor.constraint(equalToConstant: VolumeBar.touchHeight).isActive = true }
        localMute.onTintColor = UIKitStyle.terracotta; localMute.accessibilityLabel = "Mute for me"
        localMute.addTarget(self, action: #selector(muted), for: .valueChanged)
        [UIKitStyle.label("Mute for me", size: 12), localMute].forEach(muteRow.addArrangedSubview); muteRow.alignment = .center
        [slider, outputSlider, muteRow, note].forEach(controls.addArrangedSubview)
        accessibilityIdentifier = "voice-participant-\(id)"; audio.accessibilityIdentifier = "participant-audio-\(id)"; layer.cornerRadius = CaperTheme.Radius.control
    }
    required init(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    func update(_ person: CallPerson, expanded: Bool) {
        avatar.show(name: person.name, avatarID: person.avatarID, picture: person.picture); name.text = person.name + (person.isSelf ? " (you)" : "")
        status.text = person.locallyMuted ? "You muted \(person.name)" : person.speaking ? "Speaking" : person.sharing ? "Sharing their screen" : person.deafened ? "Deafened" : person.muted ? "Muted" : ""
        status.accessibilityIdentifier = person.locallyMuted ? "participant-local-muted-\(id)" : "participant-status-\(id)"
        own = person.isSelf
        audio.accessibilityLabel = own ? "Your audio settings" : "Audio controls for \(person.name)"; audio.accessibilityValue = expanded ? "Expanded" : "Collapsed"
        controls.isHidden = !expanded; backgroundColor = expanded ? UIKitStyle.raised : .clear
        outputSlider.isHidden = !own
        [muteRow, note].forEach { $0.isHidden = own }
        slider.label = own ? "Input" : "Volume"
        slider.accessibleName = own ? nil : VolumeBar.accessibilityName(label: person.name)
        slider.value = own ? voice.inputGain : voice.participantGains[id] ?? VolumeBar.neutral
        outputSlider.value = voice.outputGain
        localMute.isOn = person.locallyMuted
    }
    @objc private func muted() { voice.setParticipantMuted(localMute.isOn, participantID: id) }
}

final class NativeLiveNowView: UIStackView {
    private let model: AppModel
    private let present: (UIViewController) -> Void
    private let observer = ModelObserver()
    private var rows: [String: NativeChannelView] = [:]
    init(model: AppModel, present: @escaping (UIViewController) -> Void) {
        self.model = model; self.present = present; super.init(frame: .zero); axis = .vertical; spacing = 8
        isLayoutMarginsRelativeArrangement = true; directionalLayoutMargins = NSDirectionalEdgeInsets(top: 10, leading: 0, bottom: 2, trailing: 0)
    }
    required init(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func didMoveToWindow() { super.didMoveToWindow(); if window != nil { observer.start { [weak self] in self?.render() } } else { observer.stop() } }
    private static func ids(_ model: AppModel) -> [String] {
        var ids: [String] = []
        // Your own active call lives in the attached NativeVoiceDrawer inside the account box;
        // only keep visited/DM live rooms here when others are in them and you are not.
        if let channel = model.visitChannel, VoicePresentation.isVisit(model, channel), !model.voice.isActive(channelID: channel.id),
           !VoicePresentation.occupants(model, channelID: channel.id).isEmpty { ids.append(channel.id) }
        // The open DM's call while others are in it and you are not.
        if let channel = model.directCallChannel, !model.voice.isActive(channelID: channel.id), !ids.contains(channel.id),
           !VoicePresentation.occupants(model, channelID: channel.id).isEmpty { ids.append(channel.id) }
        return ids
    }
    static func shows(_ model: AppModel) -> Bool { !ids(model).isEmpty }
    private func render() {
        let ids = Self.ids(model)
        for id in Array(rows.keys) where !ids.contains(id) { rows.removeValue(forKey: id)?.removeFromSuperview() }
        for (index, id) in ids.enumerated() {
            let row = rows[id] ?? NativeChannelView(model: model, id: id, external: true, show: { _ in }, present: present) { [model] in
                model.navigationOpen = false
            }
            rows[id] = row
            if !arrangedSubviews.indices.contains(index) || arrangedSubviews[index] !== row { removeArrangedSubview(row); insertArrangedSubview(row, at: index) }
        }
    }
}

final class NativeNotificationError: UIStackView {
    private let model: AppModel
    private let text = UIKitStyle.label(size: 11, color: UIKitStyle.error)
    private let observer = ModelObserver()
    init(model: AppModel) {
        self.model = model; super.init(frame: .zero); spacing = 8; alignment = .center
        text.numberOfLines = 0; addArrangedSubview(text)
        let dismiss = CaperButton("Dismiss", kind: .plain, size: 11) { [model] in model.notificationError = nil }
        addArrangedSubview(dismiss); dismiss.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        accessibilityIdentifier = "notification-error"
    }
    required init(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func didMoveToWindow() { super.didMoveToWindow(); if window != nil { observer.start { [weak self] in self?.text.text = self?.model.notificationError } } else { observer.stop() } }
}

/// Phones: the strip under the conversation's header. Your call reads like the
/// account card's call drawer (the room and its time over everyone in it, with
/// Mute, Deafen and End call); otherwise it shows the channel's live room and Join.
final class NativeVoiceStripController: UIViewController {
    private let model: AppModel
    private let browse: () -> Void
    private let observer = ModelObserver()
    private let body = UIStackView()
    private let dot = UIView()
    private let open = UIButton(type: .system)
    private let faces = UIStackView()
    private let detail = UIKitStyle.label(size: 12, color: UIKitStyle.muted)
    private let clock = UIKitStyle.label(size: 11, weight: .bold, color: UIColor(CaperTheme.voiceSessionGreen))
    private lazy var mute = IconButton(icon: "mic", label: "Mute microphone", side: 42) { [model] in VoicePresentation.toggleMute(model.voice) }
    private lazy var deafen = IconButton(icon: "headphones", label: "Deafen audio", side: 42) { [model] in VoicePresentation.toggleDeafen(model.voice) }
    /// The one solid control, so it never reads as another muted toggle.
    private lazy var leave: IconButton = {
        let button = IconButton(icon: "phone-off", label: "Disconnect", size: 18, side: 42) { [model] in VoicePresentation.leave(model) }
        button.tintColor = .white
        button.backgroundColor = UIKitStyle.voiceOff
        button.layer.cornerRadius = CaperTheme.Radius.control
        return button
    }()
    private lazy var join = CaperButton("Join", kind: .primary, size: 12) { [weak self] in
        guard let self, let channel = Self.channel(model) else { return }; ChannelVoiceAction(model: model, channel: channel).join()
    }
    private var height: NSLayoutConstraint!
    private var timer: Timer?
    private var backgrounded = false
    private var lifecycleObservers: [NSObjectProtocol] = []
    private var availability: Task<Void, Never>?
    private var channelID: String?
    /// Your call's time, or the shown room's shared session time.
    private var clockStart: Double?
    private var faceKey: [String] = []
    private var lastWidth: CGFloat = 0
    init(model: AppModel, browse: @escaping () -> Void) {
        self.model = model; self.browse = browse; super.init(nibName: nil, bundle: nil)
        // A call keeps Caper running in the background; the clock stops
        // there and shows the current time again as soon as it returns.
        backgrounded = UIApplication.shared.applicationState == .background
        let center = NotificationCenter.default
        lifecycleObservers = [
            center.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.backgrounded = true; self?.syncTimer() }
            },
            center.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.backgrounded = false; self?.updateClock(); self?.syncTimer() }
            },
        ]
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit {
        timer?.invalidate(); availability?.cancel()
        lifecycleObservers.forEach(NotificationCenter.default.removeObserver)
    }
    static func channel(_ model: AppModel) -> Channel? {
        if model.visit != nil { return model.visitChannel.flatMap { VoicePresentation.isVisit(model, $0) ? $0 : nil } }
        // A DM's call, when it may hold one.
        if model.selectedDirectMessageID != nil { return model.directCallChannel }
        guard let channel = model.selectedChannel, channel.joined else { return nil }; return channel
    }
    static func inVoice(_ model: AppModel) -> Int { channel(model).map { VoicePresentation.occupants(model, channelID: $0.id).count } ?? 0 }
    override func loadView() {
        view = UIView(); view.translatesAutoresizingMaskIntoConstraints = false
        view.clipsToBounds = true
        view.accessibilityIdentifier = "voice-strip"
        dot.layer.cornerRadius = 4; dot.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([dot.widthAnchor.constraint(equalToConstant: 8), dot.heightAnchor.constraint(equalToConstant: 8)])
        open.titleLabel?.font = UIKitStyle.font(14, .bold); open.titleLabel?.lineBreakMode = .byTruncatingTail
        open.contentHorizontalAlignment = .leading; open.tintColor = UIKitStyle.text
        open.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        open.setContentHuggingPriority(.required, for: .horizontal)
        open.addAction(UIAction { [browse] _ in if !SwipeTapGuard.swiping { browse() } }, for: .primaryActionTriggered)
        clock.setContentCompressionResistancePriority(.required, for: .horizontal)
        let title = UIStackView(arrangedSubviews: [dot, open, clock, UIView()]); title.spacing = 7; title.alignment = .center
        faces.spacing = -5; faces.alignment = .center
        detail.lineBreakMode = .byTruncatingTail; detail.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let people = UIStackView(arrangedSubviews: [faces, detail]); people.spacing = 7; people.alignment = .center
        let left = UIStackView(arrangedSubviews: [title, people]); left.axis = .vertical; left.spacing = 2; left.alignment = .leading
        left.setContentHuggingPriority(.defaultLow, for: .horizontal)
        left.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        // The whole left side opens Browse, as its title does.
        left.addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(openBrowse)))
        body.spacing = 6; body.alignment = .center; body.translatesAutoresizingMaskIntoConstraints = false; view.addSubview(body)
        [left, mute, deafen, leave, join].forEach(body.addArrangedSubview)
        for button in [mute, deafen] { button.layer.cornerRadius = CaperTheme.Radius.control; button.layer.borderWidth = 1 }
        join.addAction(UIAction { [model] _ in if let channel = Self.channel(model) { model.prepareVoiceJoin(channel: channel) } }, for: .touchDown)
        mute.accessibilityIdentifier = "voice-strip-mute"; deafen.accessibilityIdentifier = "voice-strip-deafen"
        leave.accessibilityIdentifier = "voice-strip-leave"; join.accessibilityIdentifier = "voice-strip-join"
        height = view.heightAnchor.constraint(equalToConstant: 0); height.isActive = true
        NSLayoutConstraint.activate([
            body.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 14), body.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -10),
            body.centerYAnchor.constraint(equalTo: view.centerYAnchor), body.heightAnchor.constraint(equalToConstant: 60),
        ])
    }
    @objc private func openBrowse() { if open.isEnabled, !SwipeTapGuard.swiping { browse() } }
    private var visible = false
    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated); visible = true; observer.start { [weak self] in self?.render() }
        syncTimer()
    }
    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        if lastWidth != view.bounds.width { lastWidth = view.bounds.width; render() }
    }
    override func viewDidDisappear(_ animated: Bool) { super.viewDidDisappear(animated); visible = false; observer.stop(); timer?.invalidate(); timer = nil; availability?.cancel(); channelID = nil }
    private func syncTimer() {
        if visible && clockStart != nil && !backgrounded {
            if timer == nil {
                timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.updateClock() } }
            }
        } else {
            timer?.invalidate(); timer = nil
        }
    }
    private func updateClock() {
        clock.text = clockStart.map { VoicePresentation.duration(startedAt: $0, now: .now) }
        clock.accessibilityValue = clock.text
    }
    private func render() {
        let channel = Self.channel(model)
        if channelID != channel?.id {
            channelID = channel?.id; availability?.cancel()
            if let channel { availability = Task { [model] in await model.refreshVoiceAvailability(channel: channel) } }
        }
        let own = VoicePresentation.active(model.voice) && model.voice.context != nil
        let occupants = channel.map { VoicePresentation.occupants(model, channelID: $0.id) } ?? []
        let visible = own || !occupants.isEmpty
        // Your call's time; else the room's shared session time, muted beside its names.
        clockStart = own ? VoicePresentation.startedAt(model)
            : channel.flatMap { channel in
                model.voicePresence.sessionStartedAt(for: channel.id) ?? model.visitVoicePresence.sessionStartedAt(for: channel.id)
                    ?? model.directCallPresence.sessionStartedAt(for: channel.id)
            }
        syncTimer()
        height.constant = visible ? 60 : 0; view.accessibilityElementsHidden = !visible
        let pending = own ? VoicePresentation.status(model.voice) : nil
        // "Calling…" is connected; only connection progress turns the strip amber.
        let connected = !own || VoicePresentation.pending(model.voice) == nil
        // Pure neutral raised surface matching the attached dock; the dot and timer carry state.
        view.backgroundColor = UIKitStyle.raised
        dot.isHidden = !own
        dot.backgroundColor = connected ? UIColor(CaperTheme.voiceSessionGreen) : UIColor(red: 0.85, green: 0.65, blue: 0.31, alpha: 1)
        open.isEnabled = own; [mute, deafen, leave].forEach { $0.isHidden = !own }; join.isHidden = own; clock.isHidden = !visible || clockStart == nil
        clock.textColor = own ? UIColor(CaperTheme.voiceSessionGreen) : UIKitStyle.muted
        let people = VoicePresentation.people(model)
        if own, let context = model.voice.context {
            open.setTitle(context.label, for: .normal)
            open.accessibilityLabel = context.direct ? "Call with \(context.channelName)" : "Voice in #\(context.channelName)"; open.accessibilityValue = [pending, LiveNow.people(people.count)].compactMap { $0 }.joined(separator: ", ")
            open.accessibilityIdentifier = "voice-strip-open"
            let names = people.map { $0.isSelf ? "You" : $0.name }
            detail.text = pending ?? (people.count <= 1 ? "Just you" : LiveNow.names(names))
            detail.textColor = connected ? UIKitStyle.muted : UIColor(red: 0.85, green: 0.67, blue: 0.36, alpha: 1)
        } else {
            // A DM's call reads "2 in call", beside its Join.
            let summary = channel?.spaceId.isEmpty == true ? DirectCall.inCall(occupants.count) : "\(occupants.count) talking"
            open.setTitle(summary, for: .normal); open.accessibilityLabel = summary; open.accessibilityValue = nil; open.accessibilityIdentifier = "voice-strip-count"
            detail.text = LiveNow.roomNames(occupants); detail.textColor = UIKitStyle.muted
            if let channel { let action = ChannelVoiceAction(model: model, channel: channel); join.setTitle(action.title); join.isEnabled = action.enabled; join.accessibilityLabel = action.description; join.accessibilityHint = action.help }
        }
        let controlFill = UIColor(VoicePresentation.callControlFill)
        let controlBorder = UIColor(VoicePresentation.callTrayBorder).cgColor
        mute.setImage(UIKitStyle.icon(model.voice.muted ? "mic-off" : "mic")?.resized(to: 18), for: .normal)
        mute.accessibilityLabel = model.voice.muted ? "Unmute microphone" : "Mute microphone"; mute.accessibilityValue = model.voice.muted ? "Muted" : "On"
        mute.isEnabled = !model.voice.speakBlocked; mute.accessibilityHint = model.voice.speakBlocked ? VoiceClient.speakBlockedHelp : nil
        deafen.setImage(UIKitStyle.icon(model.voice.deafened ? "headphone-off" : "headphones")?.resized(to: 18), for: .normal)
        deafen.accessibilityLabel = model.voice.deafened ? "Undeafen audio" : "Deafen audio"; deafen.accessibilityValue = model.voice.deafened ? "Deafened" : "On"
        for (button, off) in [(mute, model.voice.muted), (deafen, model.voice.deafened)] {
            button.tintColor = off ? UIKitStyle.voiceOff : UIKitStyle.text
            button.backgroundColor = off ? UIKitStyle.voiceOff.withAlphaComponent(0.16) : controlFill
            button.layer.borderColor = off ? UIKitStyle.voiceOff.withAlphaComponent(0.28).cgColor : controlBorder
        }
        let faceData: [(String, String, Int?, CaperPicture?, Bool)] = own ? people.map { ($0.id, $0.name, $0.avatarID, $0.picture, $0.speaking) } : occupants.map { ($0.id, $0.name, $0.avatarId, $0.avatarPicture, false) }
        let slots = view.bounds.width >= 460 ? 5 : 3
        let split = LiveNow.fold(faceData, slots: slots)
        let key = [String(slots), String(own && connected)] + faceData.map { "\($0.0)|\($0.1)|\(String(describing: $0.2))|\(String(describing: $0.3))" }
        if key != faceKey {
            faceKey = key; faces.arrangedSubviews.forEach { $0.removeFromSuperview() }
            for item in split.shown {
                let avatar = AvatarView(side: 20); avatar.show(name: item.1, avatarID: item.2, picture: item.3)
                // A ring in the strip's colour keeps overlapping faces apart; a speaker's turns green.
                avatar.layer.borderWidth = item.4 ? 2 : 1.5
                avatar.layer.borderColor = item.4 ? UIColor(CaperTheme.voiceSessionGreen).cgColor : view.backgroundColor?.cgColor
                faces.addArrangedSubview(avatar)
            }
            if !split.folded.isEmpty { faces.addArrangedSubview(UIKitStyle.label("+\(split.folded.count)", size: 10, weight: .bold)) }
        } else {
            for (avatar, item) in zip(faces.arrangedSubviews, split.shown) {
                avatar.layer.borderWidth = item.4 ? 2 : 1.5
                avatar.layer.borderColor = item.4 ? UIColor(CaperTheme.voiceSessionGreen).cgColor : view.backgroundColor?.cgColor
            }
        }
        updateClock()
    }
}
