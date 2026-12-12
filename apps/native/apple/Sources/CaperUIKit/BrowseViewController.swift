import CaperCore
import UIKit

/// Browse on iPhone: the space rail beside the selected space's channels and
/// direct messages, with the account bar beneath. The conversation slides over it.
final class BrowseViewController: UIViewController, UICollectionViewDelegate {
    private enum Item: Hashable {
        case notificationError, liveNow, channelsHeader, categoryHeader(String), channel(String), search, browseResult(String), searchEmpty, channelInvitation(String), listError
        case directHeading, requests, selfDirect, direct(String), newMessage
    }

    private let model: AppModel
    var cached: StartupSnapshot? { didSet { if isViewLoaded { render() } } }
    /// A channel was chosen: show the conversation.
    var opened: (() -> Void)?
    /// SwiftUI's wide layout: a full-height rail and sidebar column, square,
    /// with the account bar inside the sidebar and no Close navigation.
    var wide = false { didSet { if wide != oldValue, isViewLoaded { applyWide() } } }
    private var phoneConstraints: [NSLayoutConstraint] = []
    private var wideConstraints: [NSLayoutConstraint] = []
    /// The sidebar's colour under the wide account bar, with its trailing rule.
    private let sidebarColumn = UIView()
    private let railRule = UIView()
    private let sidebarRule = UIView()

    private let rail = UIStackView()
    private let railScroll = UIScrollView()
    private let railFooter = UIStackView()
    private let railFooterRule = UIView()
    /// Soft bottom scroll-edge fade above the pinned rail footer when tiles extend beneath it.
    private let railFade = RailBottomFadeView()
    /// The selected space's liquid plate, pinned behind the rail viewport so it never drifts from the sidebar.
    private let glow = SpaceGlowView()
    private var glowSpaces: [Space] = []
    private var glowSelected: String?
    private var suppressScrollGlow = false
    private var glowMeasureQueued = false
    /// The phone's conversation covers the rail: its glow holds still.
    var railCovered = false { didSet { glow.covered = railCovered } }
    private let card = UIView()
    private let spaceName = UIKitStyle.label(size: 15, weight: .bold)
    /// SwiftUI's narrow "Close navigation": back to the open conversation.
    private lazy var closeNavigation = IconButton(icon: "x", label: "Close navigation", size: 16, side: 44) { [weak self] in self?.opened?() }
    private var closeWidth: NSLayoutConstraint!
    private let headerRule = UIView()
    private let spaceMenu = UIButton(type: .custom)
    private let spaceChevron = UIImageView(image: UIKitStyle.icon("chevron-down")?.resized(to: 16))
    /// Channels above SwiftUI's draggable divider, direct messages below it,
    /// each scrolling on its own.
    private var channels: UICollectionView!
    private var dataSource: UICollectionViewDiffableDataSource<Int, Item>!
    private var directs: UICollectionView!
    private var directSource: UICollectionViewDiffableDataSource<Int, Item>!
    private let divider = SectionDivider()
    private var channelsHeight: NSLayoutConstraint!
    private static let shareKey = "caper.channelSidebarChannelsShare"
    private var channelsShare = UserDefaults.standard.object(forKey: shareKey) == nil ? 0.5 : UserDefaults.standard.double(forKey: shareKey)
    private var dragShare: Double?
    private var dragStart: Double?
    /// SwiftUI's Channels toggle: collapsed keeps only live rows.
    private var channelsExpanded = true
    private var channelRows: [String: Channel] = [:]
    /// Each listed category and its joined-channel count, for its header.
    private var categoryRows: [String: (category: ChannelCategory, count: Int)] = [:]
    private var selectedChannelID: String?
    private var unread: Set<String> = []
    private var directRows: [String: DirectMessageConversation] = [:]
    private var channelInvitations: [String: ChannelInvitation] = [:]
    /// Browse channels: every channel in the space, searchable, joined or not.
    private var browsingChannels = false
    private var channelSearch = ""
    private var browseRows: [String: Channel] = [:]
    private var browsedSpaceID: String?
    private lazy var requests = UIKitBrowsePage(model: model, kind: .requests)
    private lazy var feedback = UIKitBrowsePage(model: model, kind: .feedback)
    private var nativeChannels: [String: NativeChannelView] = [:]
    private lazy var liveNow = NativeLiveNowView(model: model) { [weak self] controller in self?.present(controller, animated: false) }
    private lazy var notificationError = NativeNotificationError(model: model)
    /// D1 rail footer: Notifications and team-only Feedback sit pinned to the
    /// bottom of the 60pt Space Rail below a subtle hairline.
    private lazy var notificationsRailButton = NativeRailUtilityTile(
        icon: UIKitStyle.icon("bell"),
        label: "Notifications",
        identifier: "activity-inbox",
        hint: "Opens your notifications"
    ) { [weak self] in
        guard let self, self.live, self.presentedViewController == nil else { return }
        self.present(UIKitActivity.inbox(model: self.model), animated: !UIKitStyle.reduceMotion)
    }
    private lazy var feedbackRailButton = NativeRailUtilityTile(
        icon: UIImage(systemName: "lifepreserver"),
        label: FeedbackInbox.title,
        identifier: "feedback-inbox",
        hint: "Opens the feedback inbox"
    ) { [weak self] in
        guard let self, self.live else { return }
        self.model.showingFeedback = true
    }
    /// A2 account panel container: holds the attached voice drawer above the user row.
    private let accountShadow = UIView()
    private let accountBox = UIStackView()
    private let accountSheen = CAGradientLayer()
    private let accountTopRim = CAGradientLayer()
    private let accountTopRimMask = CAShapeLayer()
    private let accountBottomShade = CAGradientLayer()
    private let accountBottomShadeMask = CAShapeLayer()
    private lazy var voiceDrawer = NativeVoiceDrawer(model: model) { [weak self] controller in self?.present(controller, animated: false) }
    private let voiceRule = UIView()
    private let accountAvatar = AvatarView(side: 30)
    private let accountSpeakingRing = UIView()
    private let accountName = UIKitStyle.label(size: 13, weight: .medium)
    private let presenceDot = UIView()
    private let voiceError = UIStackView()
    private let voiceErrorText = UIKitStyle.label(size: 11, color: UIKitStyle.error)
    private let accountStatus = UIKitStyle.label(size: 11, color: UIKitStyle.muted)
    /// Do Not Disturb's mark, in place of the presence dot while it is on.
    private let moonBadge = UIImageView(image: UIImage(systemName: "moon.fill",
        withConfiguration: UIImage.SymbolConfiguration(pointSize: 7, weight: .bold)))
    /// The gear opens Settings.
    private lazy var accountMenu: UIButton = {
        let button = UIButton(type: .system)
        button.setImage(UIKitStyle.icon("settings")?.resized(to: 20), for: .normal)
        button.tintColor = UIKitStyle.text
        button.accessibilityLabel = "Account settings"
        button.accessibilityIdentifier = "account-settings"
        button.addAction(UIAction { [weak self] _ in self?.openSettings() }, for: .primaryActionTriggered)
        button.translatesAutoresizingMaskIntoConstraints = false
        return button
    }()
    private let observer = ModelObserver()
    /// Observed on its own so speaking level ticks only toggle the self avatar ring.
    private let speakingObserver = ModelObserver()
    private lazy var updateButton = UpdateAvailableButton(api: model.api)

    private func openSettings() {
        guard live, model.account != nil, presentedViewController == nil else { return }
        present(UIKitHosting.settings(model: model), animated: !UIKitStyle.reduceMotion)
    }

    /// Profile & Status menu: live status (Online / Do Not Disturb · <until>),
    /// Turn off Do Not Disturb when on, all DND presets, separator, Edit profile….
    private func profileMenuItems() -> [UIMenuElement] {
        guard live, let account = model.account else { return [] }
        let model = self.model
        model.refreshNotificationSettingsIfStale()
        let ready = model.notificationSettings != nil
        let presets: [UIMenuElement] = DoNotDisturbPreset.allCases.map { preset in
            let action = UIAction(title: preset.title, image: UIImage(systemName: "moon"), attributes: ready ? [] : .disabled) { _ in
                Task { await model.setDoNotDisturb(preset.until(from: Date())) }
            }
            action.accessibilityIdentifier = "do-not-disturb-\(preset.key)"
            return action
        }
        var items: [UIMenuElement] = []
        if let pause = model.doNotDisturb {
            let off = UIAction(title: "Turn off Do Not Disturb", image: UIImage(systemName: "bell"), attributes: ready ? [] : .disabled) { _ in
                Task { await model.setDoNotDisturb(nil) }
            }
            off.accessibilityIdentifier = "do-not-disturb-off"
            items.append(UIMenu(title: DoNotDisturbLabels.menuTitle(pause), options: .displayInline, children: [off]))
        } else {
            let liveStatus = model.ownPresence.flatMap { $0 == .unknown ? nil : $0.rawValue.capitalized } ?? "Online"
            let displayName = account.displayName ?? account.username ?? "Account"
            let statusItem = UIAction(title: "\(displayName) · \(liveStatus)", image: UIImage(systemName: "circle.fill"), attributes: .disabled) { _ in }
            items.append(UIMenu(options: .displayInline, children: [statusItem]))
            items.append(UIMenu(title: DoNotDisturbLabels.pause, options: .displayInline, children: presets))
        }
        let editProfile = UIAction(title: "Edit profile…", image: UIImage(systemName: "person.crop.circle")) { [weak self] _ in
            self?.dialog(.profile)
        }
        editProfile.accessibilityIdentifier = "account-edit-profile"
        items.append(UIMenu(options: .displayInline, children: [editProfile]))
        return items
    }

    init(model: AppModel) {
        self.model = model
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIKitStyle.blackout
        buildRail()
        buildCard()
        buildAccountBar()
        applyWide()
        observer.start { [weak self] in self?.render() }
        speakingObserver.start { [weak self] in self?.renderSpeaking() }
    }

    private func applyWide() {
        NSLayoutConstraint.deactivate(wide ? phoneConstraints : wideConstraints)
        NSLayoutConstraint.activate(wide ? wideConstraints : phoneConstraints)
        card.layer.cornerRadius = wide ? 0 : CaperTheme.Radius.canvas
        [sidebarColumn, railRule, sidebarRule].forEach { $0.isHidden = !wide }
        if isViewLoaded { render() }
    }

    private func buildRail() {
        railScroll.translatesAutoresizingMaskIntoConstraints = false
        railScroll.showsVerticalScrollIndicator = false
        railScroll.backgroundColor = .clear
        railScroll.delegate = self
        rail.axis = .vertical
        rail.spacing = 10
        rail.alignment = .center
        rail.translatesAutoresizingMaskIntoConstraints = false
        railScroll.addSubview(rail)
        // Stationary behind the scrolling tiles, pinned to `railScroll`'s viewport so
        // the rail and sidebar Metal slices stay locked across the seam during scroll.
        glow.translatesAutoresizingMaskIntoConstraints = false
        glow.clipsToBounds = true
        glow.sidebarColor = { UIKitStyle.sidebar }
        view.addSubview(glow)
        view.addSubview(railScroll)
        railFade.translatesAutoresizingMaskIntoConstraints = false
        railFade.isUserInteractionEnabled = false
        railFade.isHidden = true
        view.addSubview(railFade)
        // A group, so VoiceOver names the column when focus enters it.
        railScroll.accessibilityContainerType = .semanticGroup
        railScroll.accessibilityLabel = "Spaces"

        railFooter.axis = .vertical
        railFooter.alignment = .center
        railFooter.spacing = 8
        railFooter.isLayoutMarginsRelativeArrangement = true
        railFooter.directionalLayoutMargins = .zero
        railFooter.backgroundColor = .clear
        railFooter.translatesAutoresizingMaskIntoConstraints = false
        railFooterRule.backgroundColor = UIKitStyle.border
        railFooterRule.translatesAutoresizingMaskIntoConstraints = false
        railFooterRule.isHidden = true
        notificationsRailButton.isHidden = true
        feedbackRailButton.isHidden = true
        [railFooterRule, notificationsRailButton, feedbackRailButton].forEach(railFooter.addArrangedSubview)
        view.addSubview(railFooter)

        NSLayoutConstraint.activate([
            railScroll.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            railScroll.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor),
            railScroll.widthAnchor.constraint(equalToConstant: 60),
            railScroll.bottomAnchor.constraint(equalTo: railFooter.topAnchor),
            glow.topAnchor.constraint(equalTo: railScroll.topAnchor),
            glow.leadingAnchor.constraint(equalTo: railScroll.leadingAnchor),
            glow.trailingAnchor.constraint(equalTo: railScroll.trailingAnchor),
            glow.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            railFade.leadingAnchor.constraint(equalTo: railScroll.leadingAnchor),
            railFade.trailingAnchor.constraint(equalTo: railScroll.trailingAnchor, constant: -10),
            railFade.bottomAnchor.constraint(equalTo: railScroll.bottomAnchor),
            railFade.heightAnchor.constraint(equalToConstant: 12),
            railFooter.leadingAnchor.constraint(equalTo: railScroll.leadingAnchor),
            railFooter.trailingAnchor.constraint(equalTo: railScroll.trailingAnchor),
            railFooterRule.widthAnchor.constraint(equalToConstant: 36),
            railFooterRule.heightAnchor.constraint(equalToConstant: 1),
            rail.topAnchor.constraint(equalTo: railScroll.contentLayoutGuide.topAnchor, constant: 10),
            rail.bottomAnchor.constraint(equalTo: railScroll.contentLayoutGuide.bottomAnchor, constant: -14),
            rail.centerXAnchor.constraint(equalTo: railScroll.frameLayoutGuide.centerXAnchor),
        ])
    }

    private func buildCard() {
        card.backgroundColor = UIKitStyle.sidebar
        card.layer.cornerRadius = CaperTheme.Radius.canvas
        card.clipsToBounds = true
        card.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(card)
        // The unified liquid nav glow's sidebar layer sits behind the transparent channel/DM lists.
        let sideGlow = glow.sidebarView
        sideGlow.translatesAutoresizingMaskIntoConstraints = false
        card.insertSubview(sideGlow, at: 0)
        NSLayoutConstraint.activate([
            sideGlow.topAnchor.constraint(equalTo: card.topAnchor),
            sideGlow.leadingAnchor.constraint(equalTo: card.leadingAnchor),
            sideGlow.trailingAnchor.constraint(equalTo: card.trailingAnchor),
            sideGlow.bottomAnchor.constraint(equalTo: card.bottomAnchor),
        ])
        // The space name is its menu, as on SwiftUI: notifications, invite, settings, leave.
        spaceName.isAccessibilityElement = false
        spaceChevron.tintColor = UIKitStyle.muted
        spaceChevron.translatesAutoresizingMaskIntoConstraints = false
        spaceMenu.translatesAutoresizingMaskIntoConstraints = false
        spaceMenu.showsMenuAsPrimaryAction = true
        spaceMenu.accessibilityIdentifier = "selected-space-name"
        spaceMenu.accessibilityTraits = [.header, .button]
        spaceMenu.menu = UIMenu(children: [UIDeferredMenuElement.uncached { [weak self] completion in
            completion(self?.spaceMenuItems() ?? [])
        }])
        closeNavigation.tintColor = UIKitStyle.muted
        closeNavigation.translatesAutoresizingMaskIntoConstraints = false
        headerRule.backgroundColor = UIKitStyle.border
        headerRule.translatesAutoresizingMaskIntoConstraints = false

        var list = UICollectionLayoutListConfiguration(appearance: .plain)
        list.backgroundColor = .clear
        list.showsSeparators = false
        channels = UICollectionView(frame: .zero, collectionViewLayout: UICollectionViewCompositionalLayout.list(using: list))
        channels.backgroundColor = .clear
        // Native rows grow when voice cards or live-now rows change, without a reconfigure.
        channels.selfSizingInvalidation = .enabledIncludingConstraints
        channels.delegate = self
        channels.translatesAutoresizingMaskIntoConstraints = false
        channels.accessibilityIdentifier = "channel-list"
        directs = UICollectionView(frame: .zero, collectionViewLayout: UICollectionViewCompositionalLayout.list(using: list))
        directs.backgroundColor = .clear
        directs.delegate = self
        directs.translatesAutoresizingMaskIntoConstraints = false
        directs.accessibilityIdentifier = "direct-message-list"
        directs.contentInset.top = 6
        // Channel views retain their controls as presence expands a live card.
        let registration = UICollectionView.CellRegistration<NativeBrowseCell, Item> { [weak self] cell, _, item in
            guard let self else { return }
            cell.backgroundConfiguration = .clear()
            switch item {
            case let .channel(id):
                guard self.channelRows[id] != nil else { return }
                let row = self.nativeChannels[id] ?? NativeChannelView(model: self.model, id: id,
                    show: { [weak self] in self?.dialog($0) }, present: { [weak self] in self?.present($0, animated: false) },
                    open: { [weak self] in
                        guard let self, let channel = self.model.detail?.channels.first(where: { $0.id == id }) else { return }
                        Task { await self.model.select(channel: channel) }
                    })
                self.nativeChannels[id] = row; cell.show(row)
            case .liveNow:
                cell.show(self.liveNow)
            case .notificationError:
                cell.show(self.notificationError)
            default:
                break
            }
        }
        let searchRegistration = UICollectionView.CellRegistration<SearchFieldCell, Item> { [weak self] cell, _, _ in
            cell.changed = { [weak self] text in self?.channelSearch = text; self?.render() }
        }
        let resultRegistration = UICollectionView.CellRegistration<BrowseResultCell, Item> { [weak self] cell, _, item in
            guard let self, case let .browseResult(id) = item, let channel = self.browseRows[id] else { return }
            cell.show(channel, unread: self.model.channelUnread(channel.id), owner: self.model.canOpenChannelSettings) { [weak self] in
                self?.dialog(.manageChannel(channel))
            }
        }
        let invitationRegistration = UICollectionView.CellRegistration<DirectRowCell, Item> { [weak self] cell, _, item in
            guard let self, case let .channelInvitation(id) = item, let invitation = self.channelInvitations[id] else { return }
            cell.show(icon: "lock", text: invitation.channel.name, highlighted: true, count: "Invite", countStyle: .neutral)
            cell.isAccessibilityElement = true
            cell.accessibilityLabel = "Invitation to private channel \(invitation.channel.name) from \(invitation.inviter.displayName), @\(invitation.inviter.username)"
            cell.accessibilityTraits = .button
            cell.accessibilityIdentifier = "channel-invitation-\(invitation.id)"
        }
        let directRegistration = UICollectionView.CellRegistration<DirectRowCell, Item> { [weak self] cell, _, item in
            self?.configure(cell, item: item)
        }
        let headerRegistration = UICollectionView.CellRegistration<ChannelsHeaderCell, Item> { [weak self] cell, _, _ in
            self?.configure(cell)
        }
        let categoryRegistration = UICollectionView.CellRegistration<CategoryHeaderCell, Item> { [weak self] cell, _, item in
            guard let self, case let .categoryHeader(id) = item else { return }
            self.configure(cell, categoryID: id)
        }
        let provider: UICollectionViewDiffableDataSource<Int, Item>.CellProvider = { collection, path, item in
            switch item {
            case .channelsHeader: return collection.dequeueConfiguredReusableCell(using: headerRegistration, for: path, item: item)
            case .categoryHeader: return collection.dequeueConfiguredReusableCell(using: categoryRegistration, for: path, item: item)
            case .channel, .liveNow, .notificationError: return collection.dequeueConfiguredReusableCell(using: registration, for: path, item: item)
            case .search: return collection.dequeueConfiguredReusableCell(using: searchRegistration, for: path, item: item)
            case .browseResult: return collection.dequeueConfiguredReusableCell(using: resultRegistration, for: path, item: item)
            default: break
            }
            if case .channelInvitation = item { return collection.dequeueConfiguredReusableCell(using: invitationRegistration, for: path, item: item) }
            return collection.dequeueConfiguredReusableCell(using: directRegistration, for: path, item: item)
        }
        dataSource = UICollectionViewDiffableDataSource(collectionView: channels, cellProvider: provider)
        directSource = UICollectionViewDiffableDataSource(collectionView: directs, cellProvider: provider)
        buildDivider()
        [spaceName, spaceChevron, spaceMenu, closeNavigation, headerRule, channels, divider, directs].forEach(card.addSubview)
        closeWidth = closeNavigation.widthAnchor.constraint(equalToConstant: 44)
        channelsHeight = channels.heightAnchor.constraint(equalToConstant: 200)
        phoneConstraints += [
            card.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 8),
            card.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor, constant: -8),
            railFooter.bottomAnchor.constraint(equalTo: card.bottomAnchor),
        ]
        [sidebarColumn, railRule, sidebarRule].forEach {
            $0.translatesAutoresizingMaskIntoConstraints = false
            $0.isHidden = true
            // The rail's rule sits under the rail glow, so the glow's plate melts over it into the sidebar.
            view.insertSubview($0, belowSubview: $0 === railRule ? glow : card)
        }
        sidebarColumn.backgroundColor = UIKitStyle.sidebar
        railRule.backgroundColor = UIKitStyle.border
        sidebarRule.backgroundColor = UIKitStyle.border
        view.bringSubviewToFront(sidebarRule)
        wideConstraints += [
            card.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            card.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            railFooter.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor),
            sidebarColumn.topAnchor.constraint(equalTo: view.topAnchor),
            sidebarColumn.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            sidebarColumn.leadingAnchor.constraint(equalTo: card.leadingAnchor),
            sidebarColumn.trailingAnchor.constraint(equalTo: card.trailingAnchor),
            railRule.topAnchor.constraint(equalTo: view.topAnchor),
            railRule.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            railRule.trailingAnchor.constraint(equalTo: card.leadingAnchor),
            railRule.widthAnchor.constraint(equalToConstant: 1),
            sidebarRule.topAnchor.constraint(equalTo: view.topAnchor),
            sidebarRule.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            sidebarRule.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            sidebarRule.widthAnchor.constraint(equalToConstant: 1),
        ]
        NSLayoutConstraint.activate([
            card.leadingAnchor.constraint(equalTo: railScroll.trailingAnchor),
            // SwiftUI's 50pt header: name and chevron (the space menu), then X, over a rule.
            spaceName.centerYAnchor.constraint(equalTo: card.topAnchor, constant: 25),
            spaceName.leadingAnchor.constraint(equalTo: card.leadingAnchor, constant: 16),
            spaceName.trailingAnchor.constraint(lessThanOrEqualTo: spaceChevron.leadingAnchor, constant: -6),
            spaceChevron.centerYAnchor.constraint(equalTo: spaceName.centerYAnchor),
            spaceChevron.trailingAnchor.constraint(equalTo: closeNavigation.leadingAnchor, constant: -6),
            closeNavigation.trailingAnchor.constraint(equalTo: card.trailingAnchor, constant: -6),
            closeNavigation.centerYAnchor.constraint(equalTo: spaceName.centerYAnchor),
            closeNavigation.heightAnchor.constraint(equalToConstant: 44),
            closeWidth,
            spaceMenu.leadingAnchor.constraint(equalTo: card.leadingAnchor, constant: 8),
            spaceMenu.trailingAnchor.constraint(equalTo: spaceChevron.trailingAnchor, constant: 4),
            spaceMenu.centerYAnchor.constraint(equalTo: spaceName.centerYAnchor),
            spaceMenu.heightAnchor.constraint(equalToConstant: 44),
            headerRule.topAnchor.constraint(equalTo: card.topAnchor, constant: 50),
            headerRule.leadingAnchor.constraint(equalTo: card.leadingAnchor),
            headerRule.trailingAnchor.constraint(equalTo: card.trailingAnchor),
            headerRule.heightAnchor.constraint(equalToConstant: 1),
            channels.topAnchor.constraint(equalTo: headerRule.bottomAnchor),
            channels.leadingAnchor.constraint(equalTo: card.leadingAnchor),
            channels.trailingAnchor.constraint(equalTo: card.trailingAnchor),
            channelsHeight,
            divider.topAnchor.constraint(equalTo: channels.bottomAnchor),
            divider.leadingAnchor.constraint(equalTo: card.leadingAnchor),
            divider.trailingAnchor.constraint(equalTo: card.trailingAnchor),
            divider.heightAnchor.constraint(equalToConstant: Self.dividerHeight),
            directs.topAnchor.constraint(equalTo: divider.bottomAnchor),
            directs.leadingAnchor.constraint(equalTo: card.leadingAnchor),
            directs.trailingAnchor.constraint(equalTo: card.trailingAnchor),
            directs.bottomAnchor.constraint(equalTo: card.bottomAnchor),
        ])
    }

    // MARK: Sections divider

    private static let dividerHeight: CGFloat = 24
    /// Points the two lists share, below the header and above the card's end.
    private var available: Double { max(0, Double(card.bounds.height) - 51 - (model.account == nil ? 0 : Double(Self.dividerHeight))) }
    private var lowerShare: Double { min(96, available / 3) / max(available, 1) }
    private var split: Double { min(max(dragShare ?? channelsShare, lowerShare), 1 - lowerShare) }

    private func buildDivider() {
        divider.translatesAutoresizingMaskIntoConstraints = false
        divider.addGestureRecognizer(UIPanGestureRecognizer(target: self, action: #selector(dragDivider(_:))))
        let reset = UITapGestureRecognizer(target: self, action: #selector(resetDivider))
        reset.numberOfTapsRequired = 2
        divider.addGestureRecognizer(reset)
        divider.step = { [weak self] down in
            guard let self else { return }
            let delta = 10 / max(self.available, 1)
            self.setShare(down ? self.split + delta : self.split - delta)
        }
    }

    @objc private func dragDivider(_ pan: UIPanGestureRecognizer) {
        switch pan.state {
        case .began: dragStart = split
        case .changed:
            dragShare = min(max((dragStart ?? split) + Double(pan.translation(in: card).y) / max(available, 1), lowerShare), 1 - lowerShare)
            layoutSplit()
        default:
            if let dragShare { setShare(dragShare) }
            dragShare = nil; dragStart = nil
        }
    }

    @objc private func resetDivider() { setShare(0.5) }

    private func setShare(_ share: Double) {
        channelsShare = min(max(share, lowerShare), 1 - lowerShare)
        UserDefaults.standard.set(channelsShare, forKey: Self.shareKey)
        layoutSplit()
    }

    private func layoutSplit() {
        let hasDirects = model.account != nil && live
        divider.isHidden = !hasDirects
        directs.isHidden = !hasDirects
        let height = hasDirects ? available * split : max(0, Double(card.bounds.height) - 51)
        if abs(channelsHeight.constant - height) > 0.5 { channelsHeight.constant = height }
        divider.accessibilityValue = "\(Int((split * 100).rounded())) percent channels"
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        layoutSplit()
        updateGlow()
        layoutAccountCapsule()
    }

    private func layoutAccountCapsule() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let b = accountBox.bounds
        accountShadow.layer.shadowPath = b.width > 0 && b.height > 0
            ? UIBezierPath(roundedRect: b, cornerRadius: CaperTheme.Radius.composer).cgPath
            : nil
        accountSheen.frame = b
        accountTopRim.frame = b
        accountTopRimMask.frame = b
        accountBottomShade.frame = b
        accountBottomShadeMask.frame = b
        let inset = b.insetBy(dx: 0.5, dy: 0.5)
        if inset.width > 0, inset.height > 0 {
            let radius = min(CaperTheme.Radius.composer - 0.5, inset.width / 2, inset.height / 2)
            let path = UIBezierPath(roundedRect: inset, cornerRadius: radius).cgPath
            accountTopRimMask.path = path
            accountBottomShadeMask.path = path
        } else {
            accountTopRimMask.path = nil
            accountBottomShadeMask.path = nil
        }
        CATransaction.commit()
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        guard !suppressScrollGlow else { return }
        updateGlow(fromScroll: true)
    }

    /// Drives the unified rail + sidebar liquid navigation glow on iOS/iPadOS.
    private func updateGlow(fromScroll: Bool = false) {
        if !fromScroll {
            let wasSuppressed = suppressScrollGlow
            suppressScrollGlow = true
            defer { suppressScrollGlow = wasSuppressed }
            railScroll.layoutIfNeeded()
            card.layoutIfNeeded()
            channels.layoutIfNeeded()
            directs.layoutIfNeeded()
        }
        let stageHeight = max(card.bounds.height, railScroll.bounds.height)
        let railTopOffset = glow.convert(CGPoint.zero, to: card).y
        let hasFooter = !railFooterRule.isHidden
        let railBottom = hasFooter ? railScroll.convert(CGPoint(x: 0, y: railScroll.bounds.height), to: card).y : stageHeight
        let canScrollDown = railScroll.contentOffset.y + railScroll.bounds.height < railScroll.contentSize.height - 2
        railFade.isHidden = !(hasFooter && canScrollDown)
        let tiles = zip(glowSpaces, rail.arrangedSubviews).map { space, tile in
            let centerY = rail.convert(CGPoint(x: 0, y: tile.frame.midY), to: card).y
            return SpaceGlowTile(id: space.id, center: centerY, picture: space.iconPicture)
        }
        let inDirect = live && model.selectedDirectMessageID != nil
        let selectedSpace = inDirect ? nil : (live ? (model.openingSpaceID ?? glowSelected) : glowSelected)

        var activeRow: SpaceGlowRow?
        var expectingRow = false
        var activeDirectPicture: CaperPicture?
        var directItems: [SpaceGlowDirectItem] = []

        if inDirect, let dmID = model.selectedDirectMessageID {
            let conv = model.directMessages.first { $0.id == dmID }
            let isSelf = conv?.isSelf(accountID: model.account?.id) == true
            activeDirectPicture = isSelf
                ? model.account?.avatarPicture
                : (conv?.peer?.avatarPicture ?? conv?.pictured(accountID: model.account?.id).first?.avatarPicture)
            let targetItem: Item = isSelf ? .selfDirect : .direct(dmID)
            if let path = directSource.indexPath(for: targetItem) {
                expectingRow = true
                if let attrs = directs.layoutAttributesForItem(at: path) {
                    let rect = directs.convert(attrs.frame.insetBy(dx: 10, dy: 2), to: card)
                    if rect.width > 0 && rect.height > 0 {
                        activeRow = SpaceGlowRow(key: "dm:\(dmID)", rect: rect, radius: CaperTheme.Radius.control)
                    }
                }
            }
            for cell in directs.visibleCells {
                guard let path = directs.indexPath(for: cell), let item = directSource.itemIdentifier(for: path) else { continue }
                let centerY = cell.convert(CGPoint(x: 0, y: cell.bounds.midY), to: card).y
                switch item {
                case .selfDirect:
                    directItems.append(SpaceGlowDirectItem(center: centerY, picture: model.account?.avatarPicture))
                case let .direct(id):
                    let c = model.directMessages.first { $0.id == id }
                    let pic = c?.peer?.avatarPicture ?? c?.pictured(accountID: model.account?.id).first?.avatarPicture
                    directItems.append(SpaceGlowDirectItem(center: centerY, picture: pic))
                default: break
                }
            }
            directItems.sort { $0.center < $1.center }
        } else if let chID = selectedChannelID {
            let targetItem: Item = browsingChannels ? .browseResult(chID) : .channel(chID)
            if let path = dataSource.indexPath(for: targetItem) {
                expectingRow = true
                if let attrs = channels.layoutAttributesForItem(at: path) {
                    let raw = CGRect(x: attrs.frame.minX + 10, y: attrs.frame.minY, width: max(0, attrs.frame.width - 20), height: min(attrs.frame.height, 44))
                    let rect = channels.convert(raw, to: card)
                    if rect.width > 0 && rect.height > 0 {
                        activeRow = SpaceGlowRow(key: "ch:\(chID)", rect: rect, radius: CaperTheme.Radius.control)
                    }
                }
            }
        }

        glow.updateNav(
            railWidth: railScroll.bounds.width,
            sidebarWidth: card.bounds.width,
            stageHeight: stageHeight,
            headerHeight: headerRule.frame.maxY,
            tileSide: NativeSpaceTile.side,
            tileRadius: NativeSpaceTile.corner,
            tiles: tiles,
            selectedSpace: selectedSpace,
            activeRow: activeRow,
            expectingRow: expectingRow,
            inDirect: inDirect,
            activeDirectPicture: activeDirectPicture,
            directItems: directItems,
            railTopOffset: railTopOffset,
            sidebarTopOffset: 0,
            railTop: railTopOffset,
            railBottom: railBottom
        )

        if expectingRow && activeRow == nil && view.window != nil && card.bounds.width > 0 && !glowMeasureQueued {
            glowMeasureQueued = true
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                self.glowMeasureQueued = false
                self.updateGlow()
            }
        }
    }

    /// Channels, its count, and Manage channels' Create channel and ⋯ menu.
    private func configure(_ cell: ChannelsHeaderCell) {
        let live = self.live
        let count = (live ? model.detail : cached?.detail)?.channels.filter(\.joined).count ?? 0
        let owner = live && model.can(Permission.manageChannels)
        cell.configure(count: count, expanded: channelsExpanded, owner: owner, canCreate: model.canCreateChannel)
        cell.toggled = { [weak self] in
            guard let self else { return }
            self.channelsExpanded.toggle()
            self.render()
        }
        cell.create = { [weak self] in self?.dialog(.createChannel) }
        cell.menu = UIMenu(children: [UIDeferredMenuElement.uncached { [weak self] completion in
            guard let self else { return completion([]) }
            let create = UIAction(title: "Create channel", image: UIImage(systemName: "plus"), attributes: self.model.canCreateChannel ? [] : .disabled) { [weak self] _ in
                self?.dialog(.createChannel)
            }
            let category = UIAction(title: "Create category", image: UIImage(systemName: "folder.badge.plus"), attributes: self.model.canCreateCategory ? [] : .disabled) { [weak self] _ in
                self?.dialog(.createCategory)
            }
            let fold = UIAction(title: "\(self.channelsExpanded ? "Collapse" : "Expand") channels",
                                image: UIImage(systemName: self.channelsExpanded ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right")) { [weak self] _ in
                guard let self else { return }
                self.channelsExpanded.toggle()
                self.render()
            }
            completion([create, category, fold])
        }])
    }

    /// A category's header: its emoji, name and count, with Manage channels'
    /// Create channel in … and the category's menu.
    private func configure(_ cell: CategoryHeaderCell, categoryID id: String) {
        guard let row = categoryRows[id] else { return }
        let open = channelsExpanded && !model.collapsedCategoryIDs.contains(id)
        cell.configure(row.category, count: row.count, expanded: open, owner: live && model.can(Permission.manageChannels), canCreate: model.canCreateChannel)
        cell.toggled = { [weak self] in
            guard let self else { return }
            // Under a collapsed Channels section, opening a category expands both.
            if !self.channelsExpanded { self.channelsExpanded = true; self.model.setCategory(id, collapsed: false) }
            else { self.model.setCategory(id, collapsed: !self.model.collapsedCategoryIDs.contains(id)) }
            self.render()
        }
        cell.create = { [weak self] in
            guard let self, let category = self.model.detail?.categories.first(where: { $0.id == id }) else { return }
            self.dialog(.createChannelIn(category))
        }
        cell.menu = UIMenu(children: [UIDeferredMenuElement.uncached { [weak self] completion in
            guard let self, let category = self.model.detail?.categories.first(where: { $0.id == id }) else { return completion([]) }
            let create = UIAction(title: "Create channel in \(category.name)", image: UIImage(systemName: "plus"), attributes: self.model.canCreateChannel ? [] : .disabled) { [weak self] _ in
                self?.dialog(.createChannelIn(category))
            }
            let edit = UIAction(title: "Edit category", image: UIImage(systemName: "pencil")) { [weak self] _ in self?.dialog(.editCategory(category)) }
            completion([create, edit])
        }])
    }

    /// A2/D1 account bar: a bordered raised card holding the attached voice
    /// drawer above the 52pt user row (tapping opens Profile & Status menu) and Settings.
    private func buildAccountBar() {
        let box = accountBox
        accountShadow.translatesAutoresizingMaskIntoConstraints = false
        accountShadow.backgroundColor = .clear
        accountShadow.layer.shadowColor = UIKitStyle.composerShadow.cgColor
        accountShadow.layer.shadowOpacity = 1
        accountShadow.layer.shadowRadius = CaperThemeStore.isLightTheme ? 4 : 5
        accountShadow.layer.shadowOffset = CGSize(width: 0, height: 2)
        box.translatesAutoresizingMaskIntoConstraints = false
        accountShadow.addSubview(box)
        NSLayoutConstraint.activate([
            box.leadingAnchor.constraint(equalTo: accountShadow.leadingAnchor),
            box.trailingAnchor.constraint(equalTo: accountShadow.trailingAnchor),
            box.topAnchor.constraint(equalTo: accountShadow.topAnchor),
            box.bottomAnchor.constraint(equalTo: accountShadow.bottomAnchor),
        ])
        // "Update available" sits above the account bar, as on desktop.
        let column = UIStackView(arrangedSubviews: [updateButton, accountShadow])
        column.axis = .vertical
        column.spacing = 8
        column.translatesAutoresizingMaskIntoConstraints = false
        // Phones: full width beneath the rail and card. Wide: inside the sidebar.
        phoneConstraints += [
            column.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor, constant: 12),
            column.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor, constant: -12),
        ]
        wideConstraints += [
            column.leadingAnchor.constraint(equalTo: card.leadingAnchor, constant: 12),
            column.trailingAnchor.constraint(equalTo: card.trailingAnchor, constant: -12),
        ]
        box.axis = .vertical
        box.backgroundColor = UIKitStyle.composer
        box.layer.cornerRadius = CaperTheme.Radius.composer
        box.layer.cornerCurve = .continuous
        box.layer.borderWidth = 0
        box.layer.borderColor = nil
        box.clipsToBounds = true
        let sheenColor = UIKitStyle.composerTopSheen
        accountSheen.colors = [sheenColor.cgColor, sheenColor.withAlphaComponent(0).cgColor]
        accountSheen.startPoint = CGPoint(x: 0.5, y: 0)
        accountSheen.endPoint = CGPoint(x: 0.5, y: 1)
        accountSheen.locations = [0, 0.30]
        accountSheen.zPosition = 10
        box.layer.addSublayer(accountSheen)
        let topShine = UIKitStyle.composerTopShine
        accountTopRim.colors = [topShine.cgColor, topShine.withAlphaComponent(0).cgColor]
        accountTopRim.startPoint = CGPoint(x: 0.5, y: 0)
        accountTopRim.endPoint = CGPoint(x: 0.5, y: 1)
        accountTopRim.locations = [0, 0.24]
        accountTopRim.zPosition = 11
        accountTopRimMask.fillColor = nil
        accountTopRimMask.strokeColor = UIColor.black.cgColor
        accountTopRimMask.lineWidth = 1
        accountTopRim.mask = accountTopRimMask
        box.layer.addSublayer(accountTopRim)
        let bottomShade = UIKitStyle.composerBottomShade
        accountBottomShade.colors = [bottomShade.cgColor, bottomShade.withAlphaComponent(0).cgColor]
        accountBottomShade.startPoint = CGPoint(x: 0.5, y: 1)
        accountBottomShade.endPoint = CGPoint(x: 0.5, y: 0)
        accountBottomShade.locations = [0, 0.22]
        accountBottomShade.zPosition = 11
        accountBottomShadeMask.fillColor = nil
        accountBottomShadeMask.strokeColor = UIColor.black.cgColor
        accountBottomShadeMask.lineWidth = 1
        accountBottomShade.mask = accountBottomShadeMask
        box.layer.addSublayer(accountBottomShade)
        view.addSubview(column)

        voiceRule.backgroundColor = UIColor(VoicePresentation.callTrayBorder)
        voiceRule.isHidden = true
        voiceDrawer.onStateChange = { [weak self] active, pending in
            self?.updateAccountBoxBorder(active: active, pending: pending)
        }

        voiceErrorText.numberOfLines = 0
        let dismiss = IconButton(icon: "x", label: "Dismiss voice error", size: 14, side: 44) { [weak self] in self?.model.voice.error = nil }
        dismiss.tintColor = UIKitStyle.muted
        [voiceErrorText, dismiss].forEach(voiceError.addArrangedSubview)
        voiceError.alignment = .center
        voiceError.spacing = 8
        voiceError.isLayoutMarginsRelativeArrangement = true
        voiceError.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 0, leading: 9, bottom: 0, trailing: 0)
        voiceError.accessibilityIdentifier = "voice-error"
        voiceError.isHidden = true

        let row = UIView()
        accountName.lineBreakMode = .byTruncatingTail
        accountSpeakingRing.layer.borderWidth = 2
        accountSpeakingRing.layer.borderColor = CaperTheme.UI.voiceSessionGreen.cgColor
        accountSpeakingRing.layer.cornerRadius = 17
        accountSpeakingRing.isUserInteractionEnabled = false
        accountSpeakingRing.isHidden = true
        accountSpeakingRing.translatesAutoresizingMaskIntoConstraints = false
        // SwiftUI's PresenceDot: a 10pt dot under a 2pt centred stroke, over
        // the avatar's corner; outside the avatar, which clips to its circle.
        presenceDot.layer.cornerRadius = 5.5
        presenceDot.layer.borderWidth = 2
        presenceDot.layer.borderColor = UIKitStyle.composer.cgColor
        presenceDot.translatesAutoresizingMaskIntoConstraints = false
        accountStatus.text = DoNotDisturbLabels.title
        accountStatus.isHidden = true
        let names = UIStackView(arrangedSubviews: [accountName, accountStatus])
        names.axis = .vertical
        names.spacing = 1
        moonBadge.tintColor = UIKitStyle.muted
        moonBadge.backgroundColor = UIKitStyle.composer
        moonBadge.contentMode = .center
        moonBadge.layer.cornerRadius = 6.5
        moonBadge.isHidden = true
        moonBadge.isUserInteractionEnabled = false
        moonBadge.translatesAutoresizingMaskIntoConstraints = false
        let identity = UIStackView(arrangedSubviews: [accountAvatar, names])
        identity.spacing = 7
        identity.alignment = .center
        identity.isUserInteractionEnabled = false
        identity.translatesAutoresizingMaskIntoConstraints = false
        let profile = UIButton(type: .custom)
        profile.translatesAutoresizingMaskIntoConstraints = false
        profile.addSubview(accountSpeakingRing)
        profile.addSubview(identity)
        presenceDot.isUserInteractionEnabled = false
        profile.addSubview(presenceDot)
        profile.addSubview(moonBadge)
        profile.accessibilityIdentifier = "account-profile"
        profile.showsMenuAsPrimaryAction = true
        profile.menu = UIMenu(children: [UIDeferredMenuElement.uncached { [weak self] completion in
            completion(self?.profileMenuItems() ?? [])
        }])
        profile.addAction(UIAction { [weak self] _ in
            if self?.model.account == nil { self?.dialog(.profile) }
        }, for: .primaryActionTriggered)
        self.profile = profile
        row.addSubview(profile)
        row.addSubview(accountMenu)
        accountMenu.tintColor = UIKitStyle.muted
        [voiceDrawer, voiceRule, voiceError, row].forEach(box.addArrangedSubview)
        NSLayoutConstraint.activate([
            column.topAnchor.constraint(equalTo: card.bottomAnchor, constant: 12),
            column.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor, constant: -16),
            // 52pt, taller when a large text size wraps the name's line.
            voiceRule.heightAnchor.constraint(equalToConstant: 1),
            row.heightAnchor.constraint(greaterThanOrEqualToConstant: 52),
            row.heightAnchor.constraint(equalToConstant: 52).withPriority(.defaultLow),
            identity.topAnchor.constraint(greaterThanOrEqualTo: profile.topAnchor),
            accountSpeakingRing.widthAnchor.constraint(equalToConstant: 34),
            accountSpeakingRing.heightAnchor.constraint(equalToConstant: 34),
            accountSpeakingRing.centerXAnchor.constraint(equalTo: accountAvatar.centerXAnchor),
            accountSpeakingRing.centerYAnchor.constraint(equalTo: accountAvatar.centerYAnchor),
            presenceDot.widthAnchor.constraint(equalToConstant: 11),
            presenceDot.heightAnchor.constraint(equalToConstant: 11),
            presenceDot.trailingAnchor.constraint(equalTo: accountAvatar.trailingAnchor, constant: 0.5),
            presenceDot.bottomAnchor.constraint(equalTo: accountAvatar.bottomAnchor, constant: 0.5),
            moonBadge.widthAnchor.constraint(equalToConstant: 13),
            moonBadge.heightAnchor.constraint(equalToConstant: 13),
            moonBadge.trailingAnchor.constraint(equalTo: accountAvatar.trailingAnchor, constant: 1.5),
            moonBadge.bottomAnchor.constraint(equalTo: accountAvatar.bottomAnchor, constant: 1.5),
            profile.leadingAnchor.constraint(equalTo: row.leadingAnchor, constant: 8),
            profile.topAnchor.constraint(equalTo: row.topAnchor, constant: 4),
            profile.bottomAnchor.constraint(equalTo: row.bottomAnchor, constant: -4),
            profile.trailingAnchor.constraint(equalTo: accountMenu.leadingAnchor, constant: -4),
            identity.leadingAnchor.constraint(equalTo: profile.leadingAnchor),
            identity.centerYAnchor.constraint(equalTo: profile.centerYAnchor),
            identity.trailingAnchor.constraint(lessThanOrEqualTo: profile.trailingAnchor),
            accountMenu.trailingAnchor.constraint(equalTo: row.trailingAnchor, constant: -4),
            accountMenu.centerYAnchor.constraint(equalTo: row.centerYAnchor),
            accountMenu.widthAnchor.constraint(equalToConstant: 44),
            accountMenu.heightAnchor.constraint(equalToConstant: 44),
        ])
    }
    private var profile: UIButton!

    private func updateAccountBoxBorder(active: Bool, pending: Bool) {
        voiceRule.isHidden = !active
        accountBox.layer.borderWidth = active ? 1 : 0
        accountBox.layer.borderColor = active
            ? UIColor(pending ? VoicePresentation.callAmberBorder : VoicePresentation.callBorder).cgColor
            : nil
    }

    private func renderSpeaking() {
        let speaking = model.voice.isSelfSpeaking
        accountSpeakingRing.isHidden = !speaking
        accountSpeakingRing.layer.cornerRadius = model.account?.avatarPicture != nil
            ? ProfilePicturePolicy.cornerRadius(side: 34) : 17
    }

    // MARK: Rendering

    private var live: Bool { model.phase == .ready && !model.restoringWorkspace }

    private func render() {
        let live = self.live
        let spaces = live ? model.spaces : cached?.spaces ?? []
        let detail = live ? model.detail : cached?.detail
        let selectedSpace = live ? model.selectedSpaceID : cached?.detail?.space.id
        selectedChannelID = live ? model.selectedChannelID : cached?.channelID
        unread = live ? Set(model.unreadSpaces.flatMap(\.channels).map(\.id)) : []
        renderRail(spaces, selected: selectedSpace, unreadSpaces: live ? Set(model.unreadSpaces.map(\.id)) : [])
        glowSpaces = spaces; glowSelected = selectedSpace

        let shownName = detail.map { $0.space.demo == true ? "Caper" : $0.space.name } ?? ""
        if detail?.space.isOfficial == true, let seal = UIImage(systemName: OfficialSpace.symbol,
                withConfiguration: UIImage.SymbolConfiguration(pointSize: 13, weight: .bold))?.withTintColor(UIKitStyle.terracottaBright, renderingMode: .alwaysOriginal) {
            // The official Caper space: a check seal in the botanical accent beside its name.
            let title = NSMutableAttributedString(string: shownName + " ", attributes: [
                .font: spaceName.font ?? UIKitStyle.font(15, .bold), .foregroundColor: spaceName.textColor ?? UIKitStyle.text,
            ])
            title.append(NSAttributedString(attachment: NSTextAttachment(image: seal)))
            spaceName.attributedText = title
            spaceMenu.accessibilityLabel = "\(shownName), official"
        } else {
            spaceName.text = shownName
            spaceMenu.accessibilityLabel = shownName
        }
        let menuable = live && detail?.space.demo != true && model.account != nil
        spaceMenu.isEnabled = menuable
        spaceChevron.isHidden = !menuable
        // The X goes back to a conversation, so it shows only when one is open.
        let canClose = !wide && live && (model.selectedChannelID != nil || model.selectedDirectMessageID != nil || model.visit != nil)
        closeNavigation.isHidden = !canClose
        closeWidth.constant = canClose ? 44 : 0
        // Uncategorized channels under Channels, then each category under its header.
        let groups = live ? UIKitBrowse.listedGroups(model, expanded: channelsExpanded) : detail?.channelGroups(includeEmpty: false) ?? []
        let joined = groups.flatMap(\.channels)
        let counts = live ? model.channelGroups : groups
        let previous = channelRows
        let previousCategories = categoryRows
        let previousBrowse = browseRows
        channelRows = Dictionary(uniqueKeysWithValues: joined.map { ($0.id, $0) })
        categoryRows = [:]
        for group in counts { if let category = group.category { categoryRows[category.id] = (category, group.channels.count) } }
        var snapshot = NSDiffableDataSourceSnapshot<Int, Item>()
        snapshot.appendSections([0])
        if live && model.notificationError != nil { snapshot.appendItems([.notificationError]) }
        if live && NativeLiveNowView.shows(model) { snapshot.appendItems([.liveNow]) }
        snapshot.appendItems([.channelsHeader])
        snapshot.reconfigureItems(dataSource.snapshot().indexOfItem(.channelsHeader) != nil ? [.channelsHeader] : [])
        for group in groups {
            if let category = group.category { snapshot.appendItems([.categoryHeader(category.id)]) }
            snapshot.appendItems(group.channels.map { .channel($0.id) })
        }
        // Headers read the collapsed set and ownership at configure time; refresh every shown one.
        let shownCategories = groups.compactMap(\.category?.id).filter { previousCategories[$0] != nil }
        snapshot.reconfigureItems(shownCategories.map { .categoryHeader($0) })
        // Browse channels: a search field, then every matching channel.
        if live, selectedSpace != browsedSpaceID { browsedSpaceID = selectedSpace; browsingChannels = false; channelSearch = "" }
        if live && browsingChannels {
            // People often type the name as it is shown, with its `#`, as SwiftUI allows.
            let search = channelSearch.trimmingCharacters(in: .whitespaces).drop(while: { $0 == "#" }).trimmingCharacters(in: .whitespaces)
            let results = (detail?.channels ?? []).filter { search.isEmpty || $0.name.localizedCaseInsensitiveContains(search) }
            browseRows = Dictionary(results.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            snapshot.appendItems([.search] + results.map { .browseResult($0.id) })
            if results.isEmpty {
                snapshot.appendItems([.searchEmpty])
                snapshot.reconfigureItems(dataSource.snapshot().indexOfItem(.searchEmpty) != nil ? [.searchEmpty] : [])
            }
            snapshot.reconfigureItems(results.filter { previousBrowse[$0.id] != nil }.map { .browseResult($0.id) })
        } else { browseRows = [:] }
        // Private channel invitations, under the channels.
        let invitations = live ? detail?.channelInvitations ?? [] : []
        channelInvitations = Dictionary(invitations.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        snapshot.appendItems(invitations.map { .channelInvitation($0.id) })
        // Selection and unread state live in the cell; reconfigure all visible rows cheaply.
        // Native rows observe the model themselves; reconfigure only a changed channel.
        snapshot.reconfigureItems(joined.filter { previous[$0.id] != nil && previous[$0.id] != $0 }.map { .channel($0.id) })
        nativeChannels = nativeChannels.filter { channelRows[$0.key] != nil }
        listError = live ? model.error ?? model.directMessagesError : nil
        if listError != nil {
            snapshot.appendItems([.listError])
            snapshot.reconfigureItems(dataSource.snapshot().indexOfItem(.listError) != nil ? [.listError] : [])
        }
        let wasSuppressed = suppressScrollGlow
        suppressScrollGlow = true
        dataSource.apply(snapshot, animatingDifferences: false)
        var directSnapshot = NSDiffableDataSourceSnapshot<Int, Item>()
        appendDirect(to: &directSnapshot, live: live)
        directSource.apply(directSnapshot, animatingDifferences: false)
        layoutSplit()
        suppressScrollGlow = wasSuppressed
        updateGlow()
        let showingFeedback = live && model.isFeedbackTeam && model.showingFeedback
        render(page: feedback, showing: showingFeedback)
        render(page: requests, showing: !showingFeedback && live && model.account != nil && model.showingMessageRequests)
        [spaceMenu, closeNavigation, channels, divider, directs].forEach { $0.accessibilityElementsHidden = feedback.parent != nil || requests.parent != nil }

        let account = model.account
        let name = account?.displayName ?? account?.username ?? ""
        accountName.text = name
        accountAvatar.show(name: name, avatarID: account?.avatarId, picture: account?.avatarPicture)
        profile.accessibilityLabel = name.isEmpty ? "Sign in to edit your profile" : "Status and profile for \(name)"
        profile.showsMenuAsPrimaryAction = live && account != nil
        let presence = live ? model.ownPresence : nil
        presenceDot.backgroundColor = switch presence {
        case .online?: UIKitStyle.green
        case .idle?: UIColor(red: 0.72, green: 0.60, blue: 0.35, alpha: 1)
        default: UIKitStyle.border
        }
        let status = presence.map { $0.rawValue.prefix(1).uppercased() + $0.rawValue.dropFirst() } ?? "Status unavailable"
        // Do Not Disturb: a moon over the avatar and the subtitle, with its end spoken.
        let pause = live && account != nil ? model.doNotDisturb : nil
        let end = pause.map { DoNotDisturbLabels.endLabel($0) }
        profile.accessibilityValue = end.map { "\(status), \(DoNotDisturbLabels.title), \($0)" } ?? status
        presenceDot.isHidden = pause != nil
        moonBadge.isHidden = pause == nil
        accountStatus.isHidden = pause == nil
        // D1 rail footer: Notifications (with bell-off when DND) and team-only Feedback.
        let signedIn = live && account != nil
        let activityUnread = UIKitActivity.unread(model)
        notificationsRailButton.update(
            icon: UIKitStyle.icon(pause != nil ? "bell-off" : "bell"),
            count: activityUnread > 0 ? activityUnread : nil,
            mutedBadge: pause != nil,
            selected: false,
            value: [activityUnread > 0 ? "\(activityUnread) unread" : "", pause != nil ? DoNotDisturbLabels.title : ""]
                .filter { !$0.isEmpty }.joined(separator: ", ")
        )
        let waiting = model.feedbackWaiting
        feedbackRailButton.update(
            icon: UIImage(systemName: "lifepreserver"),
            count: waiting > 0 ? waiting : nil,
            mutedBadge: true,
            selected: showingFeedback,
            value: waiting > 0 ? FeedbackInbox.waitingLabel(waiting) : ""
        )
        railFooterRule.isHidden = !signedIn
        notificationsRailButton.isHidden = !signedIn
        feedbackRailButton.isHidden = !(signedIn && model.isFeedbackTeam)
        railFooter.directionalLayoutMargins = signedIn
            ? NSDirectionalEdgeInsets(top: 8, leading: 0, bottom: 10, trailing: 0) : .zero
        let error = live ? model.voice.error : nil
        voiceErrorText.text = error
        voiceError.isHidden = error == nil
    }

    private var railKey: [String] = []
    private var listError: String?

    /// A space tile held and dragged, as web's rail: where the finger started,
    /// each space tile's top then, and the slot it is over.
    private struct RailDrag { let tile: UIView; let index: Int; let start: CGFloat; let tops: [CGFloat]; var target: Int; var moved = false }
    private var railDrag: RailDrag?
    private static let lifted = CGAffineTransform(scaleX: 1.08, y: 1.08)

    /// Press and hold lifts a space tile (the same hold opens its menu); moving
    /// the finger then drags it, closing the menu, while the others step aside;
    /// releasing drops it in the slot it is over.
    @objc private func holdSpace(_ hold: UILongPressGestureRecognizer) {
        guard let tile = hold.view else { return }
        switch hold.state {
        case .began:
            let tiles = Array(rail.arrangedSubviews.prefix(glowSpaces.count))
            guard live, railDrag == nil, let index = tiles.firstIndex(of: tile) else { return }
            railDrag = RailDrag(tile: tile, index: index, start: hold.location(in: rail).y, tops: tiles.map(\.frame.minY), target: index)
            // The finger moves the tile now, not the rail.
            railScroll.panGestureRecognizer.isEnabled = false
            tile.layer.zPosition = 1
            CaperHaptics.hold()
            animateRail { tile.transform = Self.lifted }
        case .changed:
            guard var drag = railDrag, drag.tile === tile else { return }
            // Near an edge, a long rail scrolls toward the finger.
            let visible = hold.location(in: railScroll).y - railScroll.contentOffset.y
            let top = -railScroll.adjustedContentInset.top
            let bottom = max(top, railScroll.contentSize.height + railScroll.adjustedContentInset.bottom - railScroll.bounds.height)
            if visible < 32 { railScroll.contentOffset.y = max(top, railScroll.contentOffset.y - 8) }
            else if visible > railScroll.bounds.height - 32 { railScroll.contentOffset.y = min(bottom, railScroll.contentOffset.y + 8) }
            var delta = hold.location(in: rail).y - drag.start
            if !drag.moved {
                guard abs(delta) > 8 else { return }
                drag.moved = true
                (tile as? UIButton)?.contextMenuInteraction?.dismissMenu()
            }
            guard let first = drag.tops.first, let last = drag.tops.last else { return }
            delta = min(max(delta, first - drag.tops[drag.index]), last - drag.tops[drag.index])
            tile.transform = Self.lifted.concatenating(CGAffineTransform(translationX: 0, y: delta))
            let target = SpaceOrder.target(tops: drag.tops, index: drag.index, delta: delta)
            if target != drag.target {
                drag.target = target
                let tiles = Array(rail.arrangedSubviews.prefix(drag.tops.count)), shifted = drag
                animateRail {
                    for (slot, other) in tiles.enumerated() where other !== tile {
                        other.transform = CGAffineTransform(translationX: 0,
                            y: SpaceOrder.shift(tops: shifted.tops, index: shifted.index, target: shifted.target, slot: slot))
                    }
                }
            }
            railDrag = drag
            // The glow follows the selected tile, held or stepping aside.
            updateGlow()
        case .ended, .cancelled, .failed:
            finishSpaceDrag(commit: hold.state == .ended)
        default: break
        }
    }

    private func finishSpaceDrag(commit: Bool) {
        railScroll.panGestureRecognizer.isEnabled = true
        guard let drag = railDrag else { return }
        railDrag = nil
        drag.tile.layer.zPosition = 0
        let ids = glowSpaces.map(\.id)
        if commit, drag.moved, drag.target != drag.index, ids.count == drag.tops.count {
            model.reorderSpaces(SpaceOrder.moving(ids, from: drag.index, to: drag.target))
        }
        // Rebuilds the rail in its new order (or catches up on changes held
        // back during the drag); tiles still shown settle back into place.
        render()
        let tiles = rail.arrangedSubviews
        animateRail { tiles.forEach { $0.transform = .identity } }
        updateGlow()
    }

    /// Short and decelerating; immediate under Reduce Motion.
    private func animateRail(_ changes: @escaping () -> Void) {
        guard !UIKitStyle.reduceMotion else { return changes() }
        UIView.animate(withDuration: UIKitStyle.motionFast, delay: 0, options: [.curveEaseOut, .beginFromCurrentState, .allowUserInteraction],
                       animations: changes)
    }

    private func renderRail(_ spaces: [Space], selected: String?, unreadSpaces: Set<String>) {
        // Live tiles follow selection, unread and voice independently.
        let key = spaces.map { live ? "\($0.id)|\($0.name)|\($0.iconAsset ?? "")"
            : "\($0.id)|\($0.name)|\($0.id == selected)|\(unreadSpaces.contains($0.id))|\($0.iconAsset ?? "")" }
            + [live ? "live" : "", "\(model.canCreateSpace)"] + (live ? model.invitations.map { "invite|\($0.id)|\($0.name)" } : [])
        // A held tile stays put until it drops; the drop renders the rail again.
        guard key != railKey, railDrag == nil else { return }
        railKey = key
        rail.arrangedSubviews.forEach { $0.removeFromSuperview() }
        for space in spaces {
            if live {
                let tile = NativeSpaceTile(model: model, space: space)
                // Press and hold: the space name's menu, out from the tile.
                if space.demo != true, model.account != nil {
                    tile.menu = UIMenu(children: [UIDeferredMenuElement.uncached { [weak self] completion in
                        completion(self?.spaceMenuItems(for: space) ?? [])
                    }])
                    // The same hold lifts the tile to drag it; VoiceOver moves it with actions.
                    let hold = UILongPressGestureRecognizer(target: self, action: #selector(holdSpace(_:)))
                    hold.minimumPressDuration = 0.5
                    hold.delegate = self
                    tile.addGestureRecognizer(hold)
                    let movable = spaces.filter { $0.demo != true }.map(\.id)
                    let index = movable.firstIndex(of: space.id) ?? 0
                    var actions: [UIAccessibilityCustomAction] = []
                    if index > 0 {
                        actions.append(UIAccessibilityCustomAction(name: "Move up") { [weak self] _ in self?.model.moveSpace(space.id, by: -1) ?? false })
                    }
                    if index < movable.count - 1 {
                        actions.append(UIAccessibilityCustomAction(name: "Move down") { [weak self] _ in self?.model.moveSpace(space.id, by: 1) ?? false })
                    }
                    tile.accessibilityCustomActions = actions
                }
                NSLayoutConstraint.activate([tile.widthAnchor.constraint(equalToConstant: 44), tile.heightAnchor.constraint(equalToConstant: 44)])
                rail.addArrangedSubview(tile)
                continue
            }
            // The cached first paint: a plain tile until the live workspace is in.
            let name = space.demo == true ? "Caper" : space.name
            let tile = UIButton(type: .custom)
            tile.translatesAutoresizingMaskIntoConstraints = false
            // The owner's icon over the initial, once it loads.
            if let picture = space.iconPicture {
                let icon = AvatarView(side: 44, corner: 12)
                icon.show(name: name, avatarID: nil, picture: picture)
                icon.isUserInteractionEnabled = false
                tile.addSubview(icon)
                NSLayoutConstraint.activate([icon.centerXAnchor.constraint(equalTo: tile.centerXAnchor), icon.centerYAnchor.constraint(equalTo: tile.centerYAnchor)])
            }
            tile.setTitle(String(name.prefix(1)).uppercased(), for: .normal)
            tile.titleLabel?.font = UIKitStyle.font(16, .bold, scaled: false)
            tile.setTitleColor(UIKitStyle.text, for: .normal)
            tile.backgroundColor = UIKitStyle.surface
            tile.layer.cornerRadius = 12
            tile.layer.cornerCurve = .continuous
            let isSelected = space.id == selected
            // The glow marks the selection; a thin ring only where it can't draw.
            tile.layer.borderWidth = isSelected && !SpaceGlowView.available ? 1.5 : 0
            tile.layer.borderColor = UIKitStyle.terracotta.cgColor
            if space.isOfficial {
                let badge = NativeSpaceTile.officialBadge()
                badge.frame = CGRect(x: -3, y: 29, width: 18, height: 18)
                tile.addSubview(badge)
            }
            tile.accessibilityLabel = space.isOfficial ? "\(name), official" : name
            tile.accessibilityValue = [isSelected ? "Selected" : "", unreadSpaces.contains(space.id) ? "Unread messages" : ""]
                .filter { !$0.isEmpty }.joined(separator: ", ")
            if isSelected { tile.accessibilityTraits.insert(.selected) }
            tile.accessibilityIdentifier = "space-\(space.id)"
            tile.addAction(UIAction { [weak self] _ in
                guard let self, self.live, let space = self.model.spaces.first(where: { $0.id == space.id }) else { return }
                Task { await self.model.select(space: space) }
            }, for: .primaryActionTriggered)
            NSLayoutConstraint.activate([tile.widthAnchor.constraint(equalToConstant: 44), tile.heightAnchor.constraint(equalToConstant: 44)])
            rail.addArrangedSubview(tile)
        }
        guard live else { return }
        // Invitations to spaces, dashed; then create or join a space.
        if !model.invitations.isEmpty {
            let heading = UIKitStyle.label("INVITES", size: 8, weight: .bold, color: UIKitStyle.muted)
            heading.accessibilityLabel = "Pending invitations"
            rail.addArrangedSubview(heading)
        }
        for invitation in model.invitations {
            let tile = railTile(String(invitation.name.prefix(1)).uppercased(), dashed: UIKitStyle.terracottaBright)
            tile.accessibilityLabel = "Invitation to \(invitation.name)"
            tile.accessibilityIdentifier = "space-invitation-\(invitation.id)"
            tile.addAction(UIAction { [weak self] _ in self?.dialog(.invitation(invitation)) }, for: .primaryActionTriggered)
            rail.addArrangedSubview(tile)
        }
        let create = railTile(nil, dashed: UIKitStyle.border)
        create.setImage(UIKitStyle.icon("plus")?.resized(to: 20), for: .normal)
        create.tintColor = UIKitStyle.terracottaBright
        create.accessibilityLabel = model.canCreateSpace ? "Create space" : "Join a space"
        create.accessibilityIdentifier = "create-space"
        // Stays enabled at the space limit: the dialog also joins by invite link.
        create.addAction(UIAction { [weak self] _ in self?.dialog(.createSpace) }, for: .primaryActionTriggered)
        rail.addArrangedSubview(create)
    }

    private func railTile(_ title: String?, dashed color: UIColor) -> UIButton {
        let tile = UIButton(type: .custom)
        tile.translatesAutoresizingMaskIntoConstraints = false
        tile.setTitle(title, for: .normal)
        tile.titleLabel?.font = UIKitStyle.font(16, .bold, scaled: false)
        tile.setTitleColor(UIKitStyle.text, for: .normal)
        tile.backgroundColor = UIKitStyle.surface
        tile.layer.cornerRadius = 12
        tile.layer.cornerCurve = .continuous
        let border = CAShapeLayer()
        border.path = UIBezierPath(roundedRect: CGRect(x: 0.5, y: 0.5, width: 43, height: 43), cornerRadius: 12).cgPath
        border.fillColor = nil
        border.strokeColor = color.cgColor
        border.lineDashPattern = [4, 4]
        tile.layer.addSublayer(border)
        NSLayoutConstraint.activate([tile.widthAnchor.constraint(equalToConstant: 44), tile.heightAnchor.constraint(equalToConstant: 44)])
        return tile
    }

    // MARK: Direct messages

    /// Direct messages under the channels: requests, your notes, each DM, New message.
    private func appendDirect(to snapshot: inout NSDiffableDataSourceSnapshot<Int, Item>, live: Bool) {
        guard live, let account = model.account else { directRows = [:]; return }
        let previous = directRows
        let others = model.visibleDirectMessages.filter { !$0.isSelf(accountID: account.id) }
        directRows = Dictionary(model.directMessages.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        // The heading, then requests; Notifications and Feedback live in the account bar.
        var items: [Item] = [.directHeading]
        if !model.messageRequests.isEmpty { items.append(.requests) }
        items.append(.selfDirect)
        items += others.map { .direct($0.id) }
        items.append(.newMessage)
        snapshot.appendSections([1])
        snapshot.appendItems(items, toSection: 1)
        // Unread, selection and mute live in the cells; reconfigure the survivors.
        snapshot.reconfigureItems(items.filter {
            if case let .direct(id) = $0 { return previous[id] != nil }
            return directSource.snapshot().indexOfItem($0) != nil
        })
    }

    /// A page pushed over the lists (requests, the feedback inbox), as on iPhone.
    private func render(page: UIViewController, showing: Bool) {
        if showing, page.parent == nil {
            addChild(page)
            card.addSubview(page.view)
            NSLayoutConstraint.activate([
                page.view.topAnchor.constraint(equalTo: card.topAnchor, constant: 8),
                page.view.leadingAnchor.constraint(equalTo: card.leadingAnchor),
                page.view.trailingAnchor.constraint(equalTo: card.trailingAnchor),
                page.view.bottomAnchor.constraint(equalTo: card.bottomAnchor),
            ])
            page.didMove(toParent: self)
            UIAccessibility.post(notification: .screenChanged, argument: page.view)
        } else if !showing, page.parent != nil {
            page.willMove(toParent: nil)
            page.view.removeFromSuperview()
            page.removeFromParent()
            UIAccessibility.post(notification: .screenChanged, argument: channels)
        }
    }

    private func configure(_ cell: DirectRowCell, item: Item) {
        switch item {
        case .directHeading:
            cell.heading("Direct messages") { [weak self] in self?.newDirectMessage() }
        case .searchEmpty:
            cell.note(channelSearch.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                      ? "This space has no channels yet." : "No channels match your search.", id: "browse-channels-empty")
        case .listError:
            cell.note(listError ?? "", id: "browse-error", color: UIKitStyle.error, size: 11)
        case .requests:
            let count = model.messageRequests.count
            cell.show(icon: "chevron-right", text: "Message requests", count: "\(count)", countStyle: .neutral)
            cell.accessibilityLabel = "Message requests"
            cell.accessibilityValue = "\(count) \(count == 1 ? "request" : "requests")"
            cell.accessibilityHint = "Opens the list of requests"
            cell.accessibilityIdentifier = "message-requests"
        case .selfDirect:
            guard let account = model.account else { return }
            let conversation = model.directMessages.first { $0.isSelf(accountID: account.id) }
            let name = account.displayName ?? account.username ?? "You"
            let selected = conversation.map { model.selectedDirectMessageID == $0.id } == true
            let unread = conversation?.unread == true
            cell.show(avatar: (name, account.avatarId, account.avatarPicture), text: name, bold: unread,
                      highlighted: unread, selected: selected, tag: "you", unread: unread ? conversation?.unreadCount ?? 0 : nil)
            cell.accessibilityLabel = "\(name), you"
            cell.accessibilityValue = selected ? "Selected" : unread ? "Unread" : ""
            cell.accessibilityIdentifier = "dm-self"
        case let .direct(id):
            guard let conversation = directRows[id] else { return }
            let peer = conversation.peer
            let title = conversation.title
            let selected = model.selectedDirectMessageID == id
            let muted = model.notificationsMuted(.direct(id))
            let unread = conversation.unread && !muted && !(peer.map { model.chat.blockedAuthorIDs.contains($0.id) } ?? false)
            // A group shows two of its other members, overlapping.
            let faces = conversation.group == nil ? nil : conversation.pictured(accountID: model.account?.id)
            cell.show(avatar: (peer?.displayName ?? title, peer?.avatarId, peer?.avatarPicture), faces: faces, text: title,
                      bold: unread, highlighted: unread, selected: selected, muted: muted,
                      unread: unread ? conversation.unreadCount ?? 0 : nil)
            let state = selected ? "Selected" : unread ? "Unread" : ""
            cell.accessibilityLabel = conversation.group == nil ? title : "\(title), group"
            cell.accessibilityValue = muted ? (state.isEmpty ? "Muted" : state + ", Muted") : state
            cell.accessibilityIdentifier = "dm-\(id)"
        case .newMessage:
            cell.show(icon: "plus", text: "New message")
            cell.accessibilityLabel = "New message"
            cell.accessibilityIdentifier = "new-message"
        case .channel, .channelInvitation, .liveNow, .search, .browseResult, .channelsHeader, .categoryHeader, .notificationError:
            break
        }
        switch item { case .directHeading, .searchEmpty, .listError: return; default: break }
        cell.isAccessibilityElement = true
        // The value already says "Selected", as SwiftUI's; a selected trait would repeat it.
        cell.accessibilityTraits = .button
    }

    private func newDirectMessage() {
        guard live else { return }
        present(UIKitHosting.newDirectMessage(model: model), animated: true)
    }

    /// Press and hold a DM: notifications on or off, and mute, as on SwiftUI.
    /// Press and hold a channel or DM for its options, as SwiftUI's menus offer.
    func collectionView(_ collectionView: UICollectionView, contextMenuConfigurationForItemsAt indexPaths: [IndexPath],
                        point: CGPoint) -> UIContextMenuConfiguration? {
        guard live, let path = indexPaths.first else { return nil }
        let model = self.model
        switch source(for: collectionView).itemIdentifier(for: path) {
        case let .direct(id):
            model.refreshNotificationSettingsIfStale()
            var items = NotificationMenus.direct(model, conversationID: id)
            // A group's row also leaves it; groups have no Block.
            if model.directMessages.first(where: { $0.id == id })?.group != nil {
                let leave = UIAction(title: "Leave group", image: UIImage(systemName: "rectangle.portrait.and.arrow.right"), attributes: .destructive) { [weak self] _ in self?.dialog(.leaveGroup(id)) }
                leave.accessibilityIdentifier = "dm-leave-group-\(id)"
                items.append(UIMenu(options: .displayInline, children: [leave]))
            }
            return UIContextMenuConfiguration(actionProvider: { _ in UIMenu(children: items) })
        default:
            return nil
        }
    }

    /// The space name's menu: notifications, then Invite and Space settings, or Leave.
    /// Pressing and holding a rail tile shows the same menu for that space;
    /// its Browse and dialog items open the space first.
    private func spaceMenuItems(for target: Space? = nil) -> [UIMenuElement] {
        guard live, let space = target ?? model.detail?.space else { return [] }
        let run: (@escaping () -> Void) -> Void = { [weak self] action in
            guard let self else { return }
            guard self.model.detail?.space.id != space.id else { return action() }
            Task {
                await self.model.select(space: space)
                guard self.live, self.model.detail?.space.id == space.id else { return }
                self.render()
                action()
            }
        }
        let browse = UIAction(title: browsingChannels && target == nil ? "Exit Browse channels" : "Browse channels",
                              image: UIImage(systemName: browsingChannels && target == nil ? "xmark" : "magnifyingglass")) { [weak self] _ in
            run {
                guard let self else { return }
                self.browsingChannels = target == nil ? !self.browsingChannels : true
                self.channelSearch = ""
                self.render()
                // The search field sits under the joined channels: bring it into the pane.
                if self.browsingChannels, let path = self.dataSource.indexPath(for: .search) {
                    self.channels.scrollToItem(at: path, at: .top, animated: !UIKitStyle.reduceMotion)
                }
            }
        }
        browse.accessibilityIdentifier = "browse-channels"
        var items: [UIMenuElement] = [browse]
        guard space.demo != true, let account = model.account else { return items }
        model.refreshNotificationSettingsIfStale()
        items.append(UIMenu(options: .displayInline, children: NotificationMenus.space(model, spaceID: space.id)))
        if let icon = space.iconPicture {
            items.append(UIAction(title: "Copy space icon link", image: UIImage(systemName: "link")) { _ in UIPasteboard.general.url = icon.url })
        }
        var manage: [UIMenuElement] = []
        if model.can(Permission.createInvites, in: space) {
            manage.append(UIAction(title: "Invite people…", image: UIImage(systemName: "person.badge.plus")) { [weak self] _ in
                run { self?.dialog(.invitePeople(spaceID: space.id, channelID: nil)) }
            })
        }
        if model.canOpenSpaceSettings(space) {
            manage.append(UIAction(title: "Space settings", image: UIImage(systemName: "gearshape")) { [weak self] _ in run { self?.dialog(.manageSpace) } })
        }
        if !manage.isEmpty { items.append(UIMenu(options: .displayInline, children: manage)) }
        // The owner can't leave their own space.
        if space.ownerId != account.id {
            items.append(UIAction(title: "Leave space", image: UIImage(systemName: "rectangle.portrait.and.arrow.right"), attributes: .destructive) { [weak self] _ in run { self?.dialog(.leaveSpace) } })
        }
        return items
    }

    private func source(for collection: UICollectionView) -> UICollectionViewDiffableDataSource<Int, Item> {
        collection === directs ? directSource : dataSource
    }

    /// A workspace dialog over Browse.
    func dialog(_ item: WorkspaceSheet) {
        guard presentedViewController == nil else { return }
        present(UIKitHosting.workspaceDialog(model: model, item), animated: false)
    }

    func collectionView(_ collectionView: UICollectionView, didSelectItemAt indexPath: IndexPath) {
        collectionView.deselectItem(at: indexPath, animated: false)
        switch source(for: collectionView).itemIdentifier(for: indexPath) {
        case let .browseResult(id):
            if live, let channel = browseRows[id] { Task { await model.select(channel: channel) } }
        case .channel, .liveNow, .search, .channelsHeader, .categoryHeader, .searchEmpty, .listError, .notificationError:
            break
        case let .channelInvitation(id):
            if let invitation = channelInvitations[id] { dialog(.channelInvitation(invitation)) }
        case .requests:
            model.showingMessageRequests = true
        case .selfDirect:
            // The workspace slides to the conversation once the model selects it.
            Task { await model.openSelfDirectMessage() }
        case let .direct(id):
            guard let conversation = directRows[id] else { return }
            if model.selectedDirectMessageID == id { opened?() }
            Task { await model.select(directMessage: conversation) }
        case .newMessage:
            newDirectMessage()
        case .directHeading, nil:
            break
        }
    }
}

/// A row in Browse's direct-message section: a 24pt avatar or icon, the name,
/// an optional "you" tag, a muted bell and an unread badge or count.
final class DirectRowCell: UICollectionViewListCell {
    enum CountStyle { case neutral, unread }

    private let icon = UIImageView()
    /// SwiftUI's 20pt avatar in a 24pt column, aligned with the icons.
    private let avatar = AvatarView(side: 20)
    private let groupAvatar = UIKitGroupAvatar(side: 20, ring: UIKitStyle.sidebar)
    private let avatarBox = UIView()
    private let name = UIKitStyle.label(size: 13, weight: .medium)
    private let youTag = UIKitStyle.label(size: 10, weight: .bold, color: UIKitStyle.muted)
    private let bell = UIImageView(image: UIKitStyle.icon("bell-off")?.resized(to: 14))
    private let count = PaddedLabel()
    private let dot = UIView()
    private let stack = UIStackView()
    private var add: IconButton?
    private var addAction: (() -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        icon.tintColor = UIKitStyle.muted
        icon.contentMode = .center
        bell.tintColor = UIKitStyle.muted
        name.lineBreakMode = .byTruncatingTail
        name.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        count.font = UIKitStyle.font(10, .bold)
        count.textColor = UIKitStyle.text
        count.textAlignment = .center
        count.layer.cornerRadius = 9
        count.clipsToBounds = true
        dot.backgroundColor = UIKitStyle.terracottaBright
        dot.layer.cornerRadius = 4
        let spacer = UIView()
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        avatar.translatesAutoresizingMaskIntoConstraints = false
        avatarBox.addSubview(avatar)
        avatarBox.addSubview(groupAvatar)
        [icon, avatarBox, name, youTag, bell, spacer, count, dot].forEach(stack.addArrangedSubview)
        stack.spacing = 9
        stack.setCustomSpacing(6, after: name)
        stack.alignment = .center
        stack.isUserInteractionEnabled = false
        stack.translatesAutoresizingMaskIntoConstraints = false
        contentView.addSubview(stack)
        [icon, avatar, name, youTag, bell, count, dot].forEach { $0.isAccessibilityElement = false }
        leading = stack.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: 25)
        trailing = stack.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -25)
        NSLayoutConstraint.activate([
            icon.widthAnchor.constraint(equalToConstant: 24), icon.heightAnchor.constraint(equalToConstant: 24),
            avatarBox.widthAnchor.constraint(equalToConstant: 24), avatarBox.heightAnchor.constraint(equalToConstant: 20),
            avatar.leadingAnchor.constraint(equalTo: avatarBox.leadingAnchor),
            avatar.centerYAnchor.constraint(equalTo: avatarBox.centerYAnchor),
            groupAvatar.leadingAnchor.constraint(equalTo: avatarBox.leadingAnchor),
            groupAvatar.centerYAnchor.constraint(equalTo: avatarBox.centerYAnchor),
            leading, trailing,
            count.heightAnchor.constraint(greaterThanOrEqualToConstant: 18), count.widthAnchor.constraint(greaterThanOrEqualToConstant: 20),
            dot.widthAnchor.constraint(equalToConstant: 8), dot.heightAnchor.constraint(equalToConstant: 8),
            stack.topAnchor.constraint(equalTo: contentView.topAnchor),
            stack.bottomAnchor.constraint(equalTo: contentView.bottomAnchor),
            contentView.heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
        ])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    private var leading: NSLayoutConstraint!
    private var trailing: NSLayoutConstraint!

    private func reset() {
        [icon, avatarBox, youTag, bell, count, dot].forEach { $0.isHidden = true }
        leading.constant = 25
        trailing.constant = -25
        name.numberOfLines = 1
        name.isAccessibilityElement = false
        name.accessibilityTraits = []
        accessibilityIdentifier = nil
        add?.isHidden = true
        stack.isUserInteractionEnabled = false
        contentView.alpha = 1
        accessibilityHint = nil
        accessibilityValue = nil
        accessibilityElements = nil
        backgroundConfiguration = .clear()
    }

    /// "DIRECT MESSAGES" with its New direct message button.
    func heading(_ text: String, add action: @escaping () -> Void) {
        reset()
        addAction = action
        if add == nil {
            let button = IconButton(icon: "plus", label: "New direct message", size: 16, side: 36) { [weak self] in self?.addAction?() }
            button.tintColor = UIKitStyle.muted
            button.accessibilityIdentifier = "new-direct-message"
            stack.addArrangedSubview(button)
            add = button
        }
        add?.isHidden = false
        leading.constant = 16
        trailing.constant = -6
        stack.isUserInteractionEnabled = true
        name.text = text
        name.font = UIKitStyle.font(12, .bold)
        name.textColor = UIKitStyle.muted
        name.accessibilityTraits = .header
        name.isAccessibilityElement = true
        name.accessibilityLabel = "Direct messages"
        isAccessibilityElement = false
        accessibilityIdentifier = "direct-messages-heading"
        accessibilityElements = [name, add as Any]
    }

    /// `faces`: a group DM's members for its overlapping picture, instead of `avatar`'s one face.
    func show(icon name: String? = nil, avatar: (String, Int?, CaperPicture?)? = nil, faces: [DirectMessagePeer]? = nil, text: String, bold: Bool = false,
              highlighted: Bool = false, selected: Bool = false, tag: String? = nil, muted: Bool = false,
              unread: Int? = nil, count text2: String? = nil, countStyle: CountStyle = .unread) {
        reset()
        self.name.isAccessibilityElement = false
        if let name {
            icon.image = UIKitStyle.icon(name)?.resized(to: 16).withRenderingMode(.alwaysTemplate)
            icon.isHidden = false
        }
        if let avatar {
            self.avatar.show(name: avatar.0, avatarID: avatar.1, picture: avatar.2)
            avatarBox.isHidden = false
        }
        self.avatar.isHidden = faces != nil
        groupAvatar.isHidden = faces == nil
        if let faces { groupAvatar.show(faces) }
        self.name.text = text
        self.name.font = UIKitStyle.font(13, bold ? .bold : .medium)
        self.name.textColor = selected || highlighted ? UIKitStyle.text : UIKitStyle.muted
        youTag.text = tag
        youTag.isHidden = tag == nil
        bell.isHidden = !muted
        contentView.alpha = muted ? 0.55 : 1
        if let text2 {
            count.text = text2
            count.backgroundColor = UIKitStyle.raised
            count.layer.borderColor = UIKitStyle.border.cgColor
            count.layer.borderWidth = countStyle == .neutral ? 1 : 0
            count.isHidden = false
        } else if let unread {
            if unread > 0 {
                count.text = unread > 99 ? "99+" : String(unread)
                count.backgroundColor = UIKitStyle.terracotta
                count.layer.borderWidth = 0
                count.isHidden = false
            } else { dot.isHidden = false }
        }
        var background = UIBackgroundConfiguration.listPlainCell()
        background.backgroundColor = (selected && !SpaceGlowView.available) ? UIKitStyle.terracotta.withAlphaComponent(0.16) : .clear
        background.cornerRadius = CaperTheme.Radius.control
        background.backgroundInsets = NSDirectionalEdgeInsets(top: 1, leading: 16, bottom: 1, trailing: 16)
        backgroundConfiguration = background
    }

    /// A line of text in the list: Browse's empty search, or an error.
    func note(_ text: String, id: String, color: UIColor = UIKitStyle.muted, size: CGFloat = 12) {
        reset()
        leading.constant = 16
        trailing.constant = -16
        name.text = text
        name.numberOfLines = 0
        name.font = UIKitStyle.font(size)
        name.textColor = color
        isAccessibilityElement = true
        accessibilityLabel = text
        accessibilityTraits = .staticText
        accessibilityIdentifier = id
    }
}

/// SwiftUI's Channels header: a toggle whose chevron turns ("Channels" and
/// the count), with the owner's Create channel and Channel options.
final class ChannelsHeaderCell: UICollectionViewListCell {
    var toggled: (() -> Void)?
    var create: (() -> Void)?
    var menu: UIMenu? { didSet { options.menu = menu } }
    private let toggle = UIButton(type: .custom)
    private let chevron = UIImageView(image: UIKitStyle.icon("chevron-down")?.resized(to: 16).withRenderingMode(.alwaysTemplate))
    private let title = UIKitStyle.label("Channels", size: 12, weight: .bold, color: UIKitStyle.muted)
    private let count = UIKitStyle.label(size: 10, weight: .bold, color: UIKitStyle.muted)
    private lazy var add = IconButton(icon: "plus", label: "Create channel", size: 16, side: 44) { [weak self] in self?.create?() }
    private let options = UIButton(type: .system)

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundConfiguration = .clear()
        chevron.tintColor = UIKitStyle.muted
        let label = UIStackView(arrangedSubviews: [chevron, title, count])
        label.spacing = 6
        label.alignment = .center
        label.isUserInteractionEnabled = false
        label.translatesAutoresizingMaskIntoConstraints = false
        toggle.addSubview(label)
        toggle.translatesAutoresizingMaskIntoConstraints = false
        toggle.accessibilityIdentifier = "channels-toggle"
        toggle.addAction(UIAction { [weak self] _ in self?.toggled?() }, for: .primaryActionTriggered)
        add.tintColor = UIKitStyle.muted
        add.accessibilityIdentifier = "create-channel"
        options.setImage(UIKitStyle.icon("ellipsis")?.resized(to: 16), for: .normal)
        options.tintColor = UIKitStyle.muted
        options.showsMenuAsPrimaryAction = true
        options.accessibilityLabel = "Channel options"
        options.accessibilityIdentifier = "channel-options"
        options.translatesAutoresizingMaskIntoConstraints = false
        let row = UIStackView(arrangedSubviews: [toggle, UIView(), add, options])
        row.alignment = .center
        row.translatesAutoresizingMaskIntoConstraints = false
        contentView.addSubview(row)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: toggle.leadingAnchor),
            label.trailingAnchor.constraint(equalTo: toggle.trailingAnchor),
            label.centerYAnchor.constraint(equalTo: toggle.centerYAnchor),
            toggle.heightAnchor.constraint(equalToConstant: 44),
            options.widthAnchor.constraint(equalToConstant: 44), options.heightAnchor.constraint(equalToConstant: 44),
            row.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: 16),
            row.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -6),
            row.topAnchor.constraint(equalTo: contentView.topAnchor),
            row.bottomAnchor.constraint(equalTo: contentView.bottomAnchor),
        ])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func configure(count value: Int, expanded: Bool, owner: Bool, canCreate: Bool) {
        count.text = "\(value)"
        let turn = { self.chevron.transform = expanded ? .identity : CGAffineTransform(rotationAngle: -.pi / 2) }
        if UIKitStyle.reduceMotion || window == nil { turn() }
        else { UIView.animate(withDuration: 0.15, delay: 0, options: .curveEaseOut, animations: turn) }
        toggle.accessibilityLabel = "Channels, \(value)"
        toggle.accessibilityValue = expanded ? "Expanded" : "Collapsed"
        add.isHidden = !owner
        add.isEnabled = canCreate
        add.accessibilityHint = canCreate ? nil : "Channel limit reached."
        options.isHidden = !owner
    }
}

/// A category's header, as web's channel-category: a toggle whose chevron
/// turns (emoji, name truncated, count), with the owner's Create channel in …
/// and a menu holding it and Edit category.
final class CategoryHeaderCell: UICollectionViewListCell {
    var toggled: (() -> Void)?
    var create: (() -> Void)?
    var menu: UIMenu? { didSet { options.menu = menu } }
    private let toggle = UIButton(type: .custom)
    private let chevron = UIImageView(image: UIKitStyle.icon("chevron-down")?.resized(to: 16).withRenderingMode(.alwaysTemplate))
    private let emoji = UIImageView()
    private let title = UIKitStyle.label(size: 12, weight: .bold, color: UIKitStyle.muted)
    private let count = UIKitStyle.label(size: 10, weight: .bold, color: UIKitStyle.muted)
    private lazy var add = IconButton(icon: "plus", label: "Create channel", size: 16, side: 44) { [weak self] in self?.create?() }
    private let options = UIButton(type: .system)
    private var shownExpanded: Bool?

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundConfiguration = .clear()
        chevron.tintColor = UIKitStyle.muted
        emoji.contentMode = .scaleAspectFit
        title.numberOfLines = 1; title.lineBreakMode = .byTruncatingTail
        title.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        count.setContentCompressionResistancePriority(.required, for: .horizontal)
        let label = UIStackView(arrangedSubviews: [chevron, emoji, title, count])
        label.spacing = 6
        label.alignment = .center
        label.isUserInteractionEnabled = false
        label.translatesAutoresizingMaskIntoConstraints = false
        toggle.addSubview(label)
        toggle.translatesAutoresizingMaskIntoConstraints = false
        toggle.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        toggle.addAction(UIAction { [weak self] _ in self?.toggled?() }, for: .primaryActionTriggered)
        add.tintColor = UIKitStyle.muted
        options.setImage(UIKitStyle.icon("ellipsis")?.resized(to: 16), for: .normal)
        options.tintColor = UIKitStyle.muted
        options.showsMenuAsPrimaryAction = true
        options.translatesAutoresizingMaskIntoConstraints = false
        let row = UIStackView(arrangedSubviews: [toggle, UIView(), add, options])
        row.alignment = .center
        row.translatesAutoresizingMaskIntoConstraints = false
        contentView.addSubview(row)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: toggle.leadingAnchor),
            label.trailingAnchor.constraint(equalTo: toggle.trailingAnchor),
            label.centerYAnchor.constraint(equalTo: toggle.centerYAnchor),
            emoji.widthAnchor.constraint(equalToConstant: 16), emoji.heightAnchor.constraint(equalToConstant: 16),
            toggle.heightAnchor.constraint(equalToConstant: 44),
            options.widthAnchor.constraint(equalToConstant: 44), options.heightAnchor.constraint(equalToConstant: 44),
            row.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: 16),
            row.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -6),
            row.topAnchor.constraint(equalTo: contentView.topAnchor),
            row.bottomAnchor.constraint(equalTo: contentView.bottomAnchor),
        ])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func configure(_ category: ChannelCategory, count value: Int, expanded: Bool, owner: Bool, canCreate: Bool) {
        title.text = category.name
        count.text = "\(value)"
        let artwork = category.emoji.flatMap(UIKitReactions.artwork(_:))
        emoji.image = artwork.map { UIImage(cgImage: $0, scale: CGFloat($0.width) / 16, orientation: .up) }
        emoji.isHidden = artwork == nil
        let turn = { self.chevron.transform = expanded ? .identity : CGAffineTransform(rotationAngle: -.pi / 2) }
        // A reused cell or a first layout turns at once; only a toggle animates.
        if UIKitStyle.reduceMotion || window == nil || shownExpanded == nil { turn() }
        else if shownExpanded != expanded { UIView.animate(withDuration: 0.15, delay: 0, options: .curveEaseOut, animations: turn) }
        shownExpanded = expanded
        toggle.accessibilityLabel = "\(category.name), \(value)"
        toggle.accessibilityValue = expanded ? "Expanded" : "Collapsed"
        toggle.accessibilityIdentifier = "category-toggle-\(category.id)"
        add.isHidden = !owner
        add.isEnabled = canCreate
        add.accessibilityLabel = "Create channel in \(category.name)"
        add.accessibilityHint = canCreate ? nil : "Channel limit reached."
        add.accessibilityIdentifier = "category-create-channel-\(category.id)"
        options.isHidden = !owner
        options.accessibilityLabel = "Options for \(category.name)"
        options.accessibilityIdentifier = "category-options-\(category.id)"
    }
    override func prepareForReuse() { super.prepareForReuse(); shownExpanded = nil }
}

/// The rule between Channels and Direct messages: drag to resize, double-tap
/// to even them out; VoiceOver adjusts it like a slider.
final class SectionDivider: UIView {
    var step: ((_ down: Bool) -> Void)?
    override init(frame: CGRect) {
        super.init(frame: frame)
        let line = UIView()
        line.backgroundColor = UIKitStyle.border
        line.translatesAutoresizingMaskIntoConstraints = false
        addSubview(line)
        NSLayoutConstraint.activate([
            line.leadingAnchor.constraint(equalTo: leadingAnchor), line.trailingAnchor.constraint(equalTo: trailingAnchor),
            line.centerYAnchor.constraint(equalTo: centerYAnchor), line.heightAnchor.constraint(equalToConstant: 1),
        ])
        isAccessibilityElement = true
        accessibilityTraits = .adjustable
        accessibilityLabel = "Channels and direct messages divider"
        accessibilityHint = "Drag to resize the channel and direct message lists."
        accessibilityIdentifier = "sidebar-sections-resize"
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func accessibilityIncrement() { step?(true) }
    override func accessibilityDecrement() { step?(false) }
}

/// A 44x44 utility tile pinned to the bottom of the 60pt Space Rail
/// (Notifications and team-only Feedback), with a corner unread/waiting badge.
final class NativeRailUtilityTile: UIControl {
    private let tile = UIView()
    private let icon = UIImageView()
    private let badge = PaddedLabel()
    private let action: () -> Void
    private var hovered = false
    private var selectedTile = false
    private var mutedBadge = false

    init(icon image: UIImage?, label text: String, identifier: String, hint: String, action: @escaping () -> Void) {
        self.action = action
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        tile.translatesAutoresizingMaskIntoConstraints = false
        tile.layer.cornerRadius = NativeSpaceTile.corner
        tile.layer.cornerCurve = .continuous
        tile.isUserInteractionEnabled = false
        addSubview(tile)

        icon.image = image?.resized(to: 18).withRenderingMode(.alwaysTemplate)
        icon.tintColor = UIKitStyle.muted
        icon.contentMode = .center
        icon.translatesAutoresizingMaskIntoConstraints = false
        icon.isUserInteractionEnabled = false
        tile.addSubview(icon)

        badge.padding = 8
        badge.font = UIKitStyle.font(10, .bold, scaled: false)
        badge.textAlignment = .center
        badge.layer.cornerRadius = 9
        badge.layer.borderWidth = 2
        badge.layer.borderColor = UIKitStyle.blackout.cgColor
        badge.clipsToBounds = true
        badge.isHidden = true
        badge.isUserInteractionEnabled = false
        badge.translatesAutoresizingMaskIntoConstraints = false
        addSubview(badge)

        NSLayoutConstraint.activate([
            widthAnchor.constraint(equalToConstant: 44),
            heightAnchor.constraint(equalToConstant: 44),
            tile.centerXAnchor.constraint(equalTo: centerXAnchor),
            tile.centerYAnchor.constraint(equalTo: centerYAnchor),
            tile.widthAnchor.constraint(equalToConstant: 40),
            tile.heightAnchor.constraint(equalToConstant: 40),
            icon.centerXAnchor.constraint(equalTo: tile.centerXAnchor),
            icon.centerYAnchor.constraint(equalTo: tile.centerYAnchor),
            badge.heightAnchor.constraint(equalToConstant: 18),
            badge.widthAnchor.constraint(greaterThanOrEqualToConstant: 18),
            badge.topAnchor.constraint(equalTo: tile.topAnchor, constant: -4),
            badge.trailingAnchor.constraint(equalTo: tile.trailingAnchor, constant: 4),
        ])
        isAccessibilityElement = true
        accessibilityTraits = .button
        accessibilityLabel = text
        accessibilityHint = hint
        accessibilityIdentifier = identifier
        addAction(UIAction { [weak self] _ in self?.action() }, for: .touchUpInside)
        addGestureRecognizer(UIHoverGestureRecognizer(target: self, action: #selector(hover(_:))))
        refresh()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func update(icon image: UIImage?, count value: Int?, mutedBadge: Bool, selected: Bool, value accessibility: String) {
        icon.image = image?.resized(to: 18).withRenderingMode(.alwaysTemplate)
        selectedTile = selected
        self.mutedBadge = mutedBadge
        if let value, value > 0 {
            badge.text = value > 99 ? "99+" : String(value)
            badge.isHidden = false
        } else {
            badge.isHidden = true
        }
        accessibilityValue = [selected ? "Selected" : "", accessibility].filter { !$0.isEmpty }.joined(separator: ", ")
        refresh()
    }

    override var isHighlighted: Bool { didSet { refresh() } }
    @objc private func hover(_ recognizer: UIHoverGestureRecognizer) {
        switch recognizer.state {
        case .began, .changed: hovered = true
        default: hovered = false
        }
        refresh()
    }
    private func refresh() {
        tile.backgroundColor = selectedTile ? UIKitStyle.terracotta.withAlphaComponent(0.22)
            : isHighlighted || hovered ? UIKitStyle.raised : UIKitStyle.surface
        icon.tintColor = selectedTile || isHighlighted || hovered ? UIKitStyle.text : UIKitStyle.muted
        badge.backgroundColor = mutedBadge ? UIKitStyle.raised : UIKitStyle.terracotta
        badge.textColor = mutedBadge ? UIKitStyle.text : UIKitStyle.onAction
    }
}

/// A label with horizontal padding, for counts in capsules.
final class PaddedLabel: UILabel {
    var padding: CGFloat = 12
    override var intrinsicContentSize: CGSize {
        let size = super.intrinsicContentSize
        return CGSize(width: size.width + padding, height: size.height)
    }
}

/// Browse channels' search field.
final class SearchFieldCell: UICollectionViewListCell, UITextFieldDelegate {
    private let field = UISearchTextField()
    var changed: ((String) -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        field.placeholder = "Search channels"
        // Its name once text replaces the placeholder.
        field.accessibilityLabel = "Search channels"
        field.font = UIKitStyle.font(14)
        field.textColor = UIKitStyle.text
        field.backgroundColor = UIKitStyle.raised
        field.autocapitalizationType = .none
        field.autocorrectionType = .no
        field.returnKeyType = .done
        field.delegate = self
        field.accessibilityIdentifier = "browse-channels-search"
        field.translatesAutoresizingMaskIntoConstraints = false
        field.addAction(UIAction { [weak self] _ in self?.changed?(self?.field.text ?? "") }, for: .editingChanged)
        contentView.addSubview(field)
        NSLayoutConstraint.activate([
            field.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: 16),
            field.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -16),
            field.topAnchor.constraint(equalTo: contentView.topAnchor, constant: 6),
            field.bottomAnchor.constraint(equalTo: contentView.bottomAnchor, constant: -6),
            field.heightAnchor.constraint(greaterThanOrEqualToConstant: 40),
        ])
        backgroundConfiguration = .clear()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool { textField.resignFirstResponder(); return true }
}

/// A Browse channels result: icon and name, unread dot, Joined for a joined
/// channel, and Manage for owners.
final class BrowseResultCell: UICollectionViewListCell {
    private let icon = UIImageView()
    private let name = UIKitStyle.label(size: 15, weight: .medium, color: UIKitStyle.muted)
    private let dot = UIView()
    private let state = UIKitStyle.label(size: 10, color: UIKitStyle.muted)
    private lazy var manage = IconButton(icon: "settings", label: "Manage", size: 16, side: 44) { [weak self] in self?.manageAction?() }
    private var manageAction: (() -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        icon.tintColor = UIKitStyle.muted
        icon.contentMode = .center
        name.lineBreakMode = .byTruncatingTail
        name.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        dot.backgroundColor = UIKitStyle.text
        dot.layer.cornerRadius = 3
        manage.tintColor = UIKitStyle.muted
        let spacer = UIView()
        let row = UIStackView(arrangedSubviews: [icon, name, spacer, dot, state, manage])
        row.spacing = 8
        row.alignment = .center
        row.translatesAutoresizingMaskIntoConstraints = false
        contentView.addSubview(row)
        NSLayoutConstraint.activate([
            icon.widthAnchor.constraint(equalToConstant: 20),
            dot.widthAnchor.constraint(equalToConstant: 6), dot.heightAnchor.constraint(equalToConstant: 6),
            row.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: 25),
            row.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -12),
            row.topAnchor.constraint(equalTo: contentView.topAnchor),
            row.bottomAnchor.constraint(equalTo: contentView.bottomAnchor),
            contentView.heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
        ])
        backgroundConfiguration = .clear()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func show(_ channel: Channel, unread: Bool, owner: Bool, manage action: @escaping () -> Void) {
        icon.image = UIKitStyle.icon(channel.private ? "lock" : "hash")?.resized(to: 16)
        name.text = channel.name
        dot.isHidden = !unread
        state.text = channel.joined ? "Joined" : ""
        state.isHidden = !channel.joined
        manageAction = action
        manage.isHidden = !owner
        manage.accessibilityLabel = "Manage \(channel.name)"
        // VoiceOver: the row opens the channel; Manage is its own button.
        isAccessibilityElement = false
        contentView.accessibilityElements = owner ? [name, manage] : [name]
        // The lock is hidden from VoiceOver, so the name says it, as on web.
        name.accessibilityLabel = "\(channel.name)\(channel.private ? ", private" : ""), \(channel.joined ? "Joined" : "Not joined")"
        name.accessibilityValue = unread ? "Unread activity" : ""
        name.accessibilityTraits = .button
        accessibilityIdentifier = "browse-channel-\(channel.name)"
    }
}

extension BrowseViewController: UIGestureRecognizerDelegate {
    /// A space tile's hold runs alongside its menu's, so the hold that opens
    /// the menu also lifts the tile.
    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                           shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer) -> Bool { true }
}

/// Soft vertical fade above the pinned rail footer so scrolling tiles dissolve
/// cleanly before meeting the Notifications divider.
private final class RailBottomFadeView: UIView {
    override class var layerClass: AnyClass { CAGradientLayer.self }
    private var gradient: CAGradientLayer { layer as! CAGradientLayer }

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        accessibilityElementsHidden = true
        gradient.startPoint = CGPoint(x: 0.5, y: 0)
        gradient.endPoint = CGPoint(x: 0.5, y: 1)
        applyColors()
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (view: RailBottomFadeView, _: UITraitCollection) in
            view.applyColors()
        }
        NotificationCenter.default.addObserver(self, selector: #selector(themeChanged),
            name: CaperThemeStore.didChangeNotification, object: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    isolated deinit { NotificationCenter.default.removeObserver(self) }

    @objc private func themeChanged() { applyColors() }

    private func applyColors() {
        let base = UIKitStyle.blackout.resolvedColor(with: traitCollection)
        gradient.colors = [base.withAlphaComponent(0).cgColor, base.cgColor]
    }
}
