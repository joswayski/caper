import AppKit
import CaperCore

/// Native navigation chrome; only a requested management dialog is hosted.
@MainActor final class NavigationSidebar: NativeView, NSSearchFieldDelegate {
    static let railWidth: CGFloat = 60
    private let model: AppModel
    var show: ((WorkspaceSheet) -> Void)?
    var showActivity: (() -> Void)?
    var showSettings: (() -> Void)?
    var showWhatsNew: (() -> Void)?
    var closeNavigation: (() -> Void)?
    var narrow = false { didSet { if oldValue != narrow { needsLayout = true } } }
    var leaveChannel: ((Channel) -> Void)?
    var block: ((BlockTarget) -> Void)?
    private let observation = NativeObservation()
    /// Your status dot reads every member's status: observed on its own so a
    /// presence change elsewhere in the space doesn't render the whole sidebar.
    private let presenceObservation = NativeObservation()
    /// Self speaking ring: observed on its own so voice level ticks never re-render the sidebar.
    private let speakingObservation = NativeObservation()
    private let rail = NativeView()
    private let railScroll = NSScrollView()
    private let railFooter = NativeView()
    private let railFooterRule = NativeView(NativeStyle.border)
    /// Soft bottom scroll-edge fade above the pinned rail footer when tiles extend beneath it.
    private let railFade = NativeRailBottomFade()
    private var railButtons: [String: NativeButton] = [:]
    private var railOrder: [NativeButton] = []
    /// The selected space's liquid plate, pinned behind the rail viewport so it never drifts from the sidebar.
    private let glow = SpaceGlowView()
    /// Rail tiles sit 10 points apart, as on web: 40-point faces on a 50-point pitch.
    private static let railPitch: CGFloat = 50
    /// The rail's space tiles, top to bottom, as last rendered: they lead `railOrder`.
    private var railSpaceIDs: [String] = []
    /// A space tile being dragged: its button, and the pointer's offset from its top.
    private struct RailDrag { weak var button: NativeButton?; let grab: CGFloat; var top: CGFloat }
    private var railDrag: RailDrag?
    private lazy var createSpace = NativeRailFace.button("Create space", face: .symbol("plus", NSColor(CaperTheme.terracottaBright))) { [weak self] in
        self?.show?(.createSpace)
    }
    // Joining by link never counts against owned spaces, as on Windows, Linux and Android.
    private lazy var joinInvite = NativeRailFace.button("Join with invite link", face: .symbol("link", NativeStyle.muted)) { [weak self] in
        self?.show?(.joinInvite(nil))
    }
    private let sidebar = NativeView(NativeStyle.sidebar)
    private let channels = NativeSidebarList("Channels", identifier: "sidebar-channels-scroll")
    private let directs = NativeSidebarList("Direct messages", identifier: "sidebar-direct-scroll")
    private var preferredChannelsShare = UserDefaults.standard.object(forKey: "caper.channelSidebarChannelsShare") as? Double ?? 0.5
    private var draggedChannelsShare: Double?
    private lazy var sectionsDivider = NativeSidebarDivider { [weak self] share, commit in
        guard let self else { return }
        if commit {
            self.preferredChannelsShare = share; self.draggedChannelsShare = nil
            UserDefaults.standard.set(share, forKey: "caper.channelSidebarChannelsShare")
        } else { self.draggedChannelsShare = share }
        self.needsLayout = true; self.layoutSubtreeIfNeeded()
    }
    private let search = NSSearchField()
    private let error = NativeStyle.label("", size: 11)
    private var expanded = true
    private var browsing = false
    private var spaceID: String?
    private var requestButtons: [String: NativeButton] = [:]
    private var directRows: [String: NativeDirectRow] = [:]
    private var channelCards: [String: NativeVoiceCard] = [:]
    /// Browse results, kept across renders like the joined rows: replacing a
    /// row mid-click or mid-hover drops the click and flickers its wash.
    private var browseRows: [String: NavigationRow] = [:]
    private var categoryHeadings: [String: NativeCategoryHeading] = [:]
    private var externalCards: [String: NativeVoiceCard] = [:]
    private lazy var voicePanels = NativeVoicePanels(model: model)
    /// D1 rail footer: Notifications and team-only Feedback sit pinned to the
    /// bottom of the 60pt Space Rail below a hairline.
    private lazy var activity = NativeRailUtilityButton(symbol: "bell", label: "Notifications", identifier: "activity-inbox") { [weak self] in
        self?.showActivity?()
    }
    private let panelDivider = NativeView(NativeStyle.border)
    private lazy var selfNotes = NativeDirectRow { [weak self] in
        guard let self else { return }; Task { await self.model.openSelfDirectMessage() }
    }
    private lazy var newMessage = NativeNewMessageRow { [weak self] in self?.show?(.newDirectMessage) }
    private lazy var directAdd = NativeButton.icon("New direct message", symbol: "plus") { [weak self] in self?.show?(.newDirectMessage) }
    // As on web: a chat bubble in the rows' avatar column, the text on their names' edge.
    private lazy var directHeading = NativeSidebarHeading(title: NativeStyle.label("Direct messages", size: 12, bold: true), actions: [directAdd],
                                                          hoverActions: true, symbol: "bubble.left")
    private var refreshingDirects = false
    private lazy var directFailure = NativeDirectFailure { [weak self] in
        guard let self, !self.refreshingDirects else { return }
        self.refreshingDirects = true; self.render()
        Task {
            await self.model.refreshDirectMessages()
            self.refreshingDirects = false; self.render()
        }
    }
    private lazy var requests = NativeButton("") { [weak self] in
        guard let self else { return }; self.model.showingMessageRequests.toggle()
    }
    // The feedback team's inbox: open a report to visit its conversation
    // without joining, archive or restore its thread. Toggled from the rail
    // footer; its list opens upward above the account panel in its own scrollport.
    private let feedbackList = NativeSidebarList("Feedback", identifier: "sidebar-feedback-scroll")
    private lazy var feedback = NativeRailUtilityButton(symbol: "lifepreserver", label: FeedbackInbox.title, identifier: "feedback-inbox") { [weak self] in
        guard let self else { return }
        self.model.showingFeedback.toggle()
        if self.model.showingFeedback { Task { await self.model.refreshFeedback() } }
    }
    private var feedbackRows: [String: NativeFeedbackRow] = [:]
    private var announcedFeedbackError: String?
    private let feedbackNote = NativeStyle.label("", size: 12)
    private lazy var feedbackMore = NativeButton("Show more") { [weak self] in
        guard let self else { return }; Task { await self.model.loadMoreFeedback() }
    }
    private lazy var feedbackArchived = NativeButton("") { [weak self] in
        guard let self else { return }; Task { await self.model.showArchivedFeedback(!self.model.showingArchivedFeedback) }
    }
    private lazy var feedbackFailure = NativeDirectFailure(retry: "Retry feedback", identifier: "feedback-retry",
                                                          messageIdentifier: "feedback-error") { [weak self] in
        guard let self, !self.model.feedbackLoading else { return }; Task { await self.model.refreshFeedback() }
    }
    private lazy var space = NativeButton("") { [weak self] in self?.openSpaceMenu() }
    private lazy var close = NativeButton.icon("Close navigation", symbol: "xmark") { [weak self] in self?.closeNavigation?() }
    private lazy var heading = NativeButton("") { [weak self] in
        guard let self else { return }; self.expanded.toggle(); self.render()
    }
    private lazy var create = NativeButton.icon("Create channel", symbol: "plus") { [weak self] in self?.show?(.createChannel) }
    private lazy var options: NativeButton = NativeButton.icon("Channel options", symbol: "ellipsis") { [weak self] in
        guard let self else { return }
        self.popup([NavigationMenuItem("Create channel", symbol: "plus", enabled: self.model.canCreateChannel) { [weak self] in self?.show?(.createChannel) },
            NavigationMenuItem("Create category", symbol: "folder.badge.plus", enabled: self.model.canCreateCategory) { [weak self] in self?.show?(.createCategory) },
            NavigationMenuItem(self.expanded ? "Collapse channels" : "Expand channels",
                               symbol: self.expanded ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right") { [weak self] in
                guard let self else { return }; self.expanded.toggle(); self.render()
            }], at: self.options)
    }
    private lazy var channelHeading = NativeSidebarHeading(title: heading, actions: [create, options], disclosure: true)
    /// Browse channels replaces the joined list with every channel and a
    /// search, as on Android; the x (or Escape) goes back to the joined list.
    private lazy var exitBrowse = NativeButton.icon("Done browsing", symbol: "xmark") { [weak self] in self?.setBrowsing(false) }
    private lazy var browseHeading = NativeSidebarHeading(title: NativeStyle.label("Browse channels", size: 13, bold: true), actions: [exitBrowse])
    /// Web's voice panel: the account row floats in its own bordered card,
    /// 42 points tall and 16 above the bottom like the message field beside it.
    /// An active voice call attaches directly inside the top of the card.
    private let accountPanel = NativeView(NativeStyle.raised)
    private lazy var voiceDrawer = NativeVoiceDrawer(model: model, panels: voicePanels)
    private let accountAvatar = NativeAvatar()
    private let accountSpeakingRing = CALayer()
    /// Own presence dot on the bottom-right corner of the account avatar, matching MemberRow.
    private let accountPresence = NativePresenceDotView()
    private let accountName = NativeStyle.label("", size: 13)
    private lazy var account = NativeButton("") { [weak self] in self?.openProfileMenu() }
    private lazy var mute: NativeButton = NativeButton.icon("Mute microphone", symbol: "mic") { [weak self] in
        guard let self else { return }; VoicePresentation.toggleMute(self.model.voice); self.mute.squashGlyph()
    }
    private lazy var deafen: NativeButton = NativeButton.icon("Deafen audio", symbol: "headphones") { [weak self] in
        guard let self else { return }; VoicePresentation.toggleDeafen(self.model.voice); self.deafen.squashGlyph()
    }
    private lazy var inputOptions: NativeButton = NativeButton.icon("Input options", symbol: "chevron.down") { [weak self] in
        guard let self else { return }; self.voicePanels.audio(input: true, from: self.inputOptions)
    }
    private lazy var outputOptions: NativeButton = NativeButton.icon("Output options", symbol: "chevron.down") { [weak self] in
        guard let self else { return }; self.voicePanels.audio(input: false, from: self.outputOptions)
    }
    /// The gear opens Settings, where every account preference lives.
    private lazy var settings = NativeButton.icon("Account settings", symbol: "gearshape") { [weak self] in self?.showSettings?() }
    /// Your status under your name, unless it is Online.
    private let accountStatus = NativeStyle.label("", size: 11)
    private let moonBadge = NSImageView()
    private var showsStatus = false
    /// The shipping app's updater, as SwiftUI's account bar shows it: "Update
    /// available" above the account row; "Check for updates" is in Settings.
    /// The development host leaves it nil.
    var updates: DesktopUpdateControls? {
        didSet {
            let hidden = updates?.review == nil
            if updateButton.isHidden != hidden { updateButton.isHidden = hidden; needsLayout = true }
        }
    }
    private lazy var updateButton = NativeButton("Update available") { [weak self] in self?.updates?.review?() }
    private lazy var updateShine = AppKitUpdateShine(button: updateButton)

    init(model: AppModel) {
        self.model = model
        super.init(NativeStyle.blackout)
        glow.wantsLayer = true
        glow.layer?.masksToBounds = true
        [glow, railScroll, railFade, railFooter, sidebar].forEach { addSubview($0) }
        railScroll.documentView = rail; railScroll.drawsBackground = false
        glow.sidebarColor = { NativeStyle.sidebar }
        railFade.isHidden = true
        [railFooterRule, activity, feedback].forEach { railFooter.addSubview($0) }
        railFooterRule.setAccessibilityElement(false)
        [voiceDrawer, panelDivider].forEach { accountPanel.addSubview($0) }
        sidebar.addSubview(glow.sidebarView)
        [space, close, channels, sectionsDivider, directs, feedbackList, updateButton, accountPanel,
         accountAvatar, accountName, accountStatus, account, mute, inputOptions, deafen, outputOptions, settings,
         accountPresence, moonBadge].forEach { sidebar.addSubview($0) }
        for clip in [railScroll.contentView, channels.contentView, directs.contentView] {
            clip.postsBoundsChangedNotifications = true
            NotificationCenter.default.addObserver(self, selector: #selector(sidebarScrolled),
                name: NSView.boundsDidChangeNotification, object: clip)
        }
        accountStatus.setAccessibilityElement(false)
        accountStatus.usesSingleLineMode = true
        accountStatus.isHidden = true
        moonBadge.image = NSImage(systemSymbolName: "moon.fill", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 7, weight: .bold))
        moonBadge.imageScaling = .scaleNone
        moonBadge.wantsLayer = true
        moonBadge.layer?.cornerRadius = 6
        moonBadge.setAccessibilityElement(false)
        moonBadge.isHidden = true
        accountPanel.layer?.cornerRadius = CaperTheme.Radius.composer
        accountPanel.layer?.cornerCurve = .continuous
        accountPanel.layer?.masksToBounds = true
        accountPanel.layer?.borderWidth = 1
        accountPanel.layer?.borderColor = NativeStyle.border.cgColor
        account.layer?.cornerRadius = CaperTheme.Radius.composer - 5
        account.layer?.cornerCurve = .continuous
        settings.layer?.cornerRadius = CaperTheme.Radius.composer - 5
        settings.layer?.cornerCurve = .continuous
        voiceDrawer.changed = { [weak self] in
            self?.updateAccountPanelBorder()
            self?.needsLayout = true
        }
        feedbackList.isHidden = true; feedback.isHidden = true
        panelDivider.setAccessibilityElement(false)
        updateButton.isHidden = true
        updateButton.setAccessibilityIdentifier("desktop-update-action")
        updateButton.toolTip = "Review the update before restarting Caper."
        updateButton.focusChanged = { [weak self] focused in self?.updateShine.focusChanged(focused) }
        accountSpeakingRing.borderWidth = 2
        accountSpeakingRing.borderColor = NativeStyle.voiceSessionGreen.cgColor
        accountSpeakingRing.backgroundColor = NSColor.clear.cgColor
        accountSpeakingRing.isHidden = true
        sidebar.layer?.addSublayer(accountSpeakingRing)
        accountPresence.layer?.cornerRadius = 5
        accountPresence.layer?.borderWidth = 2
        accountPresence.layer?.borderColor = NativeStyle.raised.cgColor
        accountPresence.layer?.zPosition = 2
        accountPresence.setAccessibilityElement(false)
        moonBadge.layer?.zPosition = 2
        accountName.setAccessibilityElement(false)
        accountName.usesSingleLineMode = true
        accountName.maximumNumberOfLines = 1
        accountName.alignment = .left
        directAdd.setAccessibilityIdentifier("new-direct-message")
        feedbackNote.textColor = NativeStyle.muted; feedbackNote.setAccessibilityIdentifier("feedback-empty")
        // The empty inbox's heading and its note wrap rather than cut off.
        feedbackNote.maximumNumberOfLines = 0; feedbackNote.lineBreakMode = .byWordWrapping; feedbackNote.cell?.wraps = true
        for (button, symbol, id) in [(feedbackMore, "chevron.down", "feedback-load-older"), (feedbackArchived, "archivebox", "feedback-show-archived")] {
            button.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
            button.imagePosition = .imageLeft; button.alignment = .left; button.contentInset(9)
            button.font = NativeStyle.font(12); button.profileFeedback = true
            button.contentTintColor = NativeStyle.muted
            button.layer?.backgroundColor = NSColor.clear.cgColor
            button.setAccessibilityIdentifier(id)
        }
        selfNotes.open.toolTip = "Your private notes"
        search.placeholderString = "Search channels"
        search.font = NativeStyle.font(13)
        search.delegate = self
        search.setAccessibilityIdentifier("browse-channels-search")
        search.setAccessibilityLabel("Search channels")
        search.sendsSearchStringImmediately = true
        exitBrowse.setAccessibilityIdentifier("exit-browse-channels")
        exitBrowse.toolTip = "Done browsing"
        space.setAccessibilityIdentifier("selected-space-name")
        close.setAccessibilityIdentifier("close-navigation")
        space.image = NSImage(systemSymbolName: "chevron.down", accessibilityDescription: nil)
        space.imagePosition = .imageRight
        space.alignment = .left; space.font = NativeStyle.font(15, bold: true)
        // The wash spans the list's column; the name starts on the rows' icons.
        space.contentInset(6, trailing: 4) // The chevron image brings 2 points of its own margin.
        heading.alignment = .left; heading.font = NativeStyle.font(12, bold: true)
        heading.setAccessibilityIdentifier("channels-toggle")
        [space, heading, account].forEach { $0.layer?.backgroundColor = NSColor.clear.cgColor }
        create.setAccessibilityIdentifier("create-channel")
        options.setAccessibilityIdentifier("channel-options")
        account.setAccessibilityIdentifier("account-profile")
        account.alignment = .left
        createSpace.setAccessibilityIdentifier("create-space")
        joinInvite.setAccessibilityIdentifier("rail-join-invite")
        mute.setAccessibilityIdentifier("microphone-toggle")
        deafen.setAccessibilityIdentifier("deafen-toggle")
        inputOptions.setAccessibilityIdentifier("microphone-options")
        outputOptions.setAccessibilityIdentifier("output-options")
        // Each device and its options chevron are one joined control.
        for (device, options) in [(mute, inputOptions), (deafen, outputOptions)] {
            device.splitPartner = options; device.splitLeading = true
            options.splitPartner = device; options.splitLeading = false
        }
        settings.setAccessibilityIdentifier("account-settings-menu")
        error.textColor = NativeStyle.error
        observation.start { [weak self] in self?.render() }
        presenceObservation.start(reading: { [model] in model.ownStatusDot }) { [weak self] in self?.renderPresence($0) }
        speakingObservation.start(reading: { [model] in model.voice.isSelfSpeaking }) { [weak self] in self?.renderSpeaking($0) }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func applyTheme() {
        super.applyTheme()
        updateAccountPanelBorder()
        accountSpeakingRing.borderColor = NativeStyle.voiceSessionGreen.cgColor
        accountPresence.layer?.borderColor = NativeStyle.raised.cgColor
        moonBadge.layer?.backgroundColor = NativeStyle.raised.cgColor
        render(); renderPresence(model.ownStatusDot); renderSpeaking(model.voice.isSelfSpeaking)
    }

    private func updateAccountPanelBorder() {
        // Pure neutral card edges in every call state; the dot and emerald timer carry state.
        accountPanel.layer?.borderColor = NativeStyle.border.cgColor
        panelDivider.layer?.backgroundColor = NativeStyle.border.cgColor
    }

    private func renderSpeaking(_ speaking: Bool) {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        accountSpeakingRing.isHidden = !speaking
        accountSpeakingRing.cornerRadius = model.account?.avatarPicture != nil
            ? ProfilePicturePolicy.cornerRadius(side: accountSpeakingRing.bounds.width)
            : accountSpeakingRing.bounds.width / 2
        CATransaction.commit()
    }

    /// `presence`: your chosen Idle or Invisible, else your live presence.
    private func renderPresence(_ presence: PresenceStatus?) {
        let resolved = presence ?? (model.account != nil ? .online : nil)
        account.setAccessibilityValue(model.accountStatus == .invisible ? AccountStatus.invisible.title
            : resolved == nil || resolved == .unknown ? "Status unavailable" : resolved!.rawValue.capitalized)
        accountPresence.layer?.backgroundColor = (resolved == .online ? NativeStyle.green : resolved == .idle
            ? NSColor(srgbRed: 0.72, green: 0.60, blue: 0.35, alpha: 1) : NativeStyle.muted).cgColor
        accountPresence.layer?.borderColor = NativeStyle.raised.cgColor
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { voicePanels.close() }
    }

    override func layout() {
        super.layout()
        let footerButtons: [NSView] = [activity, feedback].filter { !$0.isHidden }
        let footerHeight: CGFloat = footerButtons.isEmpty ? 0
            : 1 + 10 + CGFloat(footerButtons.count) * NativeRailUtilityButton.height
                + CGFloat(max(0, footerButtons.count - 1)) * 6 + 15
        railFooter.isHidden = footerButtons.isEmpty
        railScroll.frame = NSRect(x: 0, y: 0, width: Self.railWidth, height: max(0, bounds.height - footerHeight))
        glow.frame = NSRect(x: 0, y: 0, width: Self.railWidth, height: bounds.height)
        railFade.frame = NSRect(x: 0, y: max(0, railScroll.frame.maxY - 12), width: max(0, Self.railWidth - 10), height: min(12, railScroll.frame.height))
        railFooter.frame = NSRect(x: 0, y: railScroll.frame.maxY, width: Self.railWidth, height: footerHeight)
        railFooterRule.frame = NSRect(x: 12, y: 0, width: Self.railWidth - 24, height: 1)
        for (index, child) in footerButtons.enumerated() {
            child.frame = NSRect(x: 0, y: 11 + CGFloat(index) * (NativeRailUtilityButton.height + 6),
                                 width: Self.railWidth, height: NativeRailUtilityButton.height)
        }
        // Each button spans the rail so its unread dot and badges stay inside it;
        // the 40-point face starts 5 points down, dead-centred with the space header.
        rail.frame.size = NSSize(width: Self.railWidth, height: max(railScroll.bounds.height, CGFloat(railOrder.count) * Self.railPitch + 18))
        layoutRail(animated: false)
        sidebar.frame = NSRect(x: Self.railWidth, y: 0, width: bounds.width - Self.railWidth, height: bounds.height)
        glow.sidebarView.frame = sidebar.bounds
        let width = sidebar.bounds.width
        close.isHidden = !narrow
        close.frame = NSRect(x: width - 44, y: 8, width: 28, height: 34)
        space.frame = NSRect(x: 16, y: 8, width: width - (narrow ? 64 : 32), height: 34)
        // Bottom up: the account panel (with attached voice drawer above the 42pt
        // account row), the update button, then an open feedback list.
        let panelWidth = max(0, width - 24)
        let drawerHeight = voiceDrawer.isActive ? voiceDrawer.height(width: panelWidth) : 0
        let panelHeight = 42 + (drawerHeight > 0 ? drawerHeight + 1 : 0)
        let panelTop = bounds.height - 16 - panelHeight
        var stackTop = panelTop - 8
        if !updateButton.isHidden {
            updateButton.frame = NSRect(x: 12, y: stackTop - 36, width: panelWidth, height: 36)
            stackTop -= 44
        }
        if !feedbackList.isHidden {
            let feedbackHeight = min(feedbackList.contentHeight(width: width), max(0, (stackTop - 50) * 0.45)).rounded()
            feedbackList.frame = NSRect(x: 0, y: stackTop - feedbackHeight, width: width, height: feedbackHeight)
            feedbackList.layoutRows()
            stackTop -= feedbackHeight
        }
        let footer = max(50, stackTop)
        let available = max(0, footer - 50 - 12)
        // Split as though no call were open, so joining or leaving one covers the
        // bottom of Direct Messages instead of moving both lists.
        let splitSpace = available + (drawerHeight > 0 ? drawerHeight + 1 : 0)
        sectionsDivider.update(available: splitSpace, share: draggedChannelsShare ?? preferredChannelsShare)
        // Whole points: a fractional split makes NSScrollView snap its clip view
        // to the pixel grid and shift the lists' scroll origins to compensate.
        let channelHeight = min(available, (splitSpace * CGFloat(sectionsDivider.share)).rounded())
        channels.frame = NSRect(x: 0, y: 50, width: width, height: channelHeight)
        sectionsDivider.frame = NSRect(x: 0, y: channels.frame.maxY, width: width, height: 12)
        directs.frame = NSRect(x: 0, y: sectionsDivider.frame.maxY, width: width, height: max(0, available - channelHeight))
        channels.layoutRows(); directs.layoutRows()
        updateShine.layout()
        accountPanel.frame = NSRect(x: 12, y: panelTop, width: panelWidth, height: panelHeight)
        voiceDrawer.frame = NSRect(x: 0, y: 0, width: panelWidth, height: drawerHeight)
        panelDivider.isHidden = drawerHeight == 0
        panelDivider.frame = NSRect(x: 1, y: drawerHeight, width: max(0, panelWidth - 2), height: 1)
        // Controls sit 4 points inside the panel's 1-point border, as web's call-account.
        let row = accountPanel.frame.maxY - 42 + 5, right = accountPanel.frame.maxX - 5
        settings.frame = NSRect(x: right - 28, y: row, width: 28, height: 32)
        outputOptions.frame = NSRect(x: settings.frame.minX - 18, y: row, width: 16, height: 32)
        deafen.frame = NSRect(x: outputOptions.frame.minX - 28, y: row, width: 28, height: 32)
        inputOptions.frame = NSRect(x: deafen.frame.minX - 18, y: row, width: 16, height: 32)
        mute.frame = NSRect(x: inputOptions.frame.minX - 28, y: row, width: 28, height: 32)
        account.frame = NSRect(x: accountPanel.frame.minX + 5, y: row, width: max(0, mute.frame.minX - 4 - accountPanel.frame.minX - 5), height: 32)
        accountAvatar.frame = NSRect(x: account.frame.minX + 1, y: row + 1, width: 30, height: 30)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        accountSpeakingRing.frame = accountAvatar.frame.insetBy(dx: -2, dy: -2)
        accountSpeakingRing.cornerRadius = model.account?.avatarPicture != nil
            ? ProfilePicturePolicy.cornerRadius(side: accountSpeakingRing.bounds.width)
            : accountSpeakingRing.bounds.width / 2
        accountPresence.frame = NSRect(x: accountAvatar.frame.maxX - 9, y: accountAvatar.frame.maxY - 9, width: 10, height: 10)
        CATransaction.commit()
        moonBadge.frame = NSRect(x: accountAvatar.frame.maxX - 9, y: accountAvatar.frame.maxY - 9, width: 12, height: 12)
        let nameHeight = ceil(accountName.cell?.cellSize.height ?? 16)
        let statusHeight = showsStatus ? ceil(accountStatus.cell?.cellSize.height ?? 13) : 0
        let textWidth = max(0, account.frame.maxX - accountAvatar.frame.maxX - 12)
        accountName.frame = NSRect(
            x: accountAvatar.frame.maxX + 8,
            y: row + ((32 - nameHeight - statusHeight) / 2).rounded(),
            width: textWidth,
            height: nameHeight
        )
        accountStatus.frame = NSRect(x: accountName.frame.minX, y: accountName.frame.maxY, width: textWidth, height: statusHeight)
        accountName.isHidden = account.frame.width < 76
        accountStatus.isHidden = !showsStatus || accountName.isHidden
        updateGlow()
    }

    @objc private func sidebarScrolled() { updateGlow() }

    /// A rail button's top in slot `index`: 40-point faces from 5 points down, centred with the space header.
    private static func railTop(_ index: Int) -> CGFloat { 5 - NativeRailFace.inset + CGFloat(index) * railPitch }

    /// Each space tile's top: its slot, or while one is dragged, that one at
    /// the pointer and those between its place and its target stepped aside.
    private func railSpaceTops() -> [CGFloat] {
        let tops = railSpaceIDs.indices.map(Self.railTop)
        guard let drag = railDrag, let index = railOrder.prefix(tops.count).firstIndex(where: { $0 === drag.button }),
              let first = tops.first, let last = tops.last else { return tops }
        let top = min(max(drag.top, first), last)
        let target = SpaceOrder.target(tops: tops, index: index, delta: top - tops[index])
        return tops.indices.map { $0 == index ? top : tops[$0] + SpaceOrder.shift(tops: tops, index: index, target: target, slot: $0) }
    }

    /// Places the rail's buttons; `animated` glides tiles stepping aside (not
    /// the dragged one, which follows the pointer), unless Reduce Motion is on.
    private func layoutRail(animated: Bool) {
        let tops = railSpaceTops()
        let dragged = railDrag?.button
        var moves: [(NSView, NSRect)] = []
        for (index, child) in railOrder.enumerated() {
            let frame = NSRect(x: 0, y: index < tops.count ? tops[index] : Self.railTop(index),
                               width: Self.railWidth, height: NativeRailFace.height)
            guard child.frame != frame else { continue }
            if animated && child !== dragged && !CaperAccessibility.reduceMotion { moves.append((child, frame)) } else { child.frame = frame }
        }
        if !moves.isEmpty {
            NSAnimationContext.runAnimationGroup { context in
                // shared/design.css --motion-fast and --ease-out.
                context.duration = 0.14
                context.timingFunction = CAMediaTimingFunction(controlPoints: 0.2, 0.8, 0.2, 1)
                context.allowsImplicitAnimation = true
                for (child, frame) in moves { child.animator().frame = frame }
            }
        }
        updateGlow(tops: tops)
    }

    private var cachedSpacePictures: [String: CaperPicture] = [:]
    private var cachedDirectIDs: Set<String> = []
    private var cachedSelfDirectIDs: Set<String> = []
    private var cachedDirectPictures: [String: CaperPicture] = [:]

    /// Drives the unified rail + sidebar liquid navigation glow from current
    /// space tile slots and the active channel or DM row geometry.
    private func updateGlow(tops: [CGFloat]? = nil, selectedOverride: String? = nil) {
        let tops = tops ?? railSpaceTops()
        let stageHeight = max(bounds.height, sidebar.bounds.height)
        let railScrollOffset = rail.convert(NSPoint.zero, to: sidebar).y
        let railTopOffset = glow.convert(NSPoint.zero, to: sidebar).y
        let hasFooter = !railFooter.isHidden
        let railBottom = hasFooter ? railScroll.convert(NSPoint(x: 0, y: railScroll.bounds.height), to: sidebar).y : stageHeight
        let canScrollDown = railScroll.contentView.bounds.maxY < rail.bounds.height - 2
        railFade.isHidden = !(hasFooter && canScrollDown)
        let tiles = zip(railSpaceIDs, tops).map { id, top in
            SpaceGlowTile(
                id: id,
                center: railScrollOffset + top + NativeRailFace.inset + NativeRailFace.side / 2,
                picture: cachedSpacePictures[id]
            )
        }
        // A space opening from a DM holds the glow on its tile, not the DM still shown.
        let inDirect = selectedOverride == nil && model.openingSpaceID == nil && model.selectedDirectMessageID != nil
        let selectedSpace = inDirect ? nil : (selectedOverride ?? model.openingSpaceID ?? model.selectedSpaceID)

        var activeRow: SpaceGlowRow?
        var expectingRow = false
        var activeDirectPicture: CaperPicture?
        var directItems: [SpaceGlowDirectItem] = []

        if inDirect, let dmID = model.selectedDirectMessageID {
            if cachedDirectIDs.contains(dmID) {
                if cachedSelfDirectIDs.contains(dmID) {
                    expectingRow = true
                    activeDirectPicture = model.account?.avatarPicture
                    let rect = selfNotes.convert(selfNotes.bounds, to: sidebar)
                    if rect.width > 0 && rect.height > 0 {
                        activeRow = SpaceGlowRow(key: "dm:\(dmID)", rect: rect, radius: CaperTheme.Radius.control)
                    }
                } else {
                    activeDirectPicture = cachedDirectPictures[dmID]
                    let rowView: NSView? = (directRows[dmID] as NSView?) ?? requestButtons[dmID]
                    if let rowView {
                        expectingRow = true
                        let rect = rowView.convert(rowView.bounds, to: sidebar)
                        if rect.width > 0 && rect.height > 0 {
                            activeRow = SpaceGlowRow(key: "dm:\(dmID)", rect: rect, radius: CaperTheme.Radius.control)
                        }
                    }
                }
            }
            if let account = model.account {
                let rect = selfNotes.convert(selfNotes.bounds, to: sidebar)
                if rect.height > 0 {
                    directItems.append(SpaceGlowDirectItem(center: rect.midY, picture: account.avatarPicture))
                }
            }
            for (id, rowView) in directRows {
                let rect = rowView.convert(rowView.bounds, to: sidebar)
                guard rect.height > 0 else { continue }
                directItems.append(SpaceGlowDirectItem(center: rect.midY, picture: cachedDirectPictures[id]))
            }
            directItems.sort { $0.center < $1.center }
        } else if let chID = model.selectedChannelID {
            let rowView: NSView? = browsing ? browseRows[chID] : (channelCards[chID]?.heading ?? channelCards[chID])
            if let rowView {
                expectingRow = true
                let rect = rowView.convert(rowView.bounds, to: sidebar)
                if rect.width > 0 && rect.height > 0 {
                    activeRow = SpaceGlowRow(key: "ch:\(chID)", rect: rect, radius: CaperTheme.Radius.control)
                }
            }
        }

        // The row's glow stays inside its own list, never over the other one.
        let list = inDirect ? directs.frame : channels.frame
        glow.updateNav(
            railWidth: Self.railWidth,
            sidebarWidth: sidebar.bounds.width,
            stageHeight: stageHeight,
            headerHeight: list.minY,
            rowBottom: list.height > 0 ? list.maxY : nil,
            tileSide: NativeRailFace.side,
            tileRadius: NativeRailFace.corner,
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
    }

    /// A space tile's drag, as web's rail: it lifts and follows the pointer,
    /// the others step aside, and releasing drops it in the slot it is over.
    private func dragSpace(_ button: NativeButton, phase: NativeButton.DragPhase, event: NSEvent) {
        switch phase {
        case .began:
            guard model.account != nil, let index = railOrder.prefix(railSpaceIDs.count).firstIndex(where: { $0 === button }) else { return }
            let top = Self.railTop(index)
            railDrag = RailDrag(button: button, grab: rail.convert(event.locationInWindow, from: nil).y - top, top: top)
            button.layer?.zPosition = 1
        case .moved:
            guard var drag = railDrag else { return }
            // Past the rail's visible edge, a long rail scrolls toward the pointer.
            _ = rail.autoscroll(with: event)
            drag.top = rail.convert(event.locationInWindow, from: nil).y - drag.grab
            railDrag = drag
            layoutRail(animated: true)
        case .ended:
            guard railDrag != nil else { return }
            let tops = railSpaceTops(), ids = railSpaceIDs
            railDrag = nil
            button.layer?.zPosition = 0
            if let index = railOrder.prefix(ids.count).firstIndex(where: { $0 === button }) {
                let slots = ids.indices.map(Self.railTop)
                let target = SpaceOrder.target(tops: slots, index: index, delta: tops[index] - slots[index])
                if target != index {
                    model.reorderSpaces(SpaceOrder.moving(ids, from: index, to: target))
                    render()
                }
            }
            // The dropped tile glides from the pointer into its slot.
            layoutRail(animated: true)
        }
    }

    private func render() {
        if spaceID != model.selectedSpaceID { spaceID = model.selectedSpaceID; browsing = false; search.stringValue = "" }
        // Retain controls across model refreshes: detaching a pressed/focused
        // button cancels AppKit mouse tracking and keyboard focus.
        var next: [String: NativeButton] = [:]
        var nextSpacePictures: [String: CaperPicture] = [:]
        nextSpacePictures.reserveCapacity(model.spaces.count)
        railOrder = []
        railSpaceIDs = model.spaces.map(\.id)
        // The clicked tile lights at once while its space opens, as web's busy tile.
        let current = model.openingSpaceID ?? model.selectedSpaceID
        let voiceConnected = model.account != nil && model.voice.phase == .connected ? model.voice.context?.spaceID : nil
        for item in model.spaces {
            if nextSpacePictures[item.id] == nil, let pic = item.iconPicture {
                nextSpacePictures[item.id] = pic
            }
            let key = "space-\(item.id)"
            let button = railButtons[key] ?? NativeRailFace.button(item.name, face: .space, hover: { [weak self, id = item.id] hovering in
                // Hovering starts loading the space, as web's rail does, so a click has less to wait for.
                guard hovering, let self, let space = self.model.spaces.first(where: { $0.id == id }) else { return }
                self.model.prefetch(space: space)
            }) { [weak self, id = item.id] in
                guard let self, let space = self.model.spaces.first(where: { $0.id == id }) else { return }
                // Kick the glow synchronously on click without waiting for Task/observation hops.
                self.updateGlow(selectedOverride: id)
                Task { await self.model.select(space: space) }
            }
            // Right-click: the space name's menu, out from the tile.
            button.contextMenu = item.demo == true || model.account == nil ? nil : { [weak self, weak button, id = item.id] in
                guard let self, let button, let space = self.model.spaces.first(where: { $0.id == id }) else { return }
                self.openSpaceMenu(for: space, from: button)
            }
            // Drag, Option+Up/Down or the accessibility actions move the space.
            if item.demo != true && model.account != nil {
                button.verticalDrag = { [weak self, weak button] phase, event in
                    guard let self, let button else { return }
                    self.dragSpace(button, phase: phase, event: event)
                }
                button.optionArrow = { [weak self, id = item.id] step in _ = self?.model.moveSpace(id, by: step) }
                button.setAccessibilityCustomActions([
                    NSAccessibilityCustomAction(name: "Move up") { [weak self, id = item.id] in self?.model.moveSpace(id, by: -1) ?? false },
                    NSAccessibilityCustomAction(name: "Move down") { [weak self, id = item.id] in self?.model.moveSpace(id, by: 1) ?? false },
                ])
            } else {
                button.verticalDrag = nil; button.optionArrow = nil
                button.setAccessibilityCustomActions(nil)
            }
            let name = item.demo == true ? "Caper" : item.name
            let muted = item.demo != true && model.notificationsMuted(.space(item.id))
            let unread = model.unreadSpaces.first { $0.id == item.id }
            // The dot means anything new; the count is only mentions and replies to you.
            let mentions = unread?.channels.reduce(0) { $0 + ($1.mentionCount ?? 0) } ?? 0
            let connected = voiceConnected == item.id
            let voiceActive = model.account != nil && (connected || model.voiceActivitySpaceIDs.contains(item.id))
            NativeRailFace.of(button)?.update(name: name, picture: item.iconPicture, selected: item.id == current,
                unread: unread != nil, mentions: mentions, muted: muted, voice: connected ? .connected : voiceActive ? .active : nil,
                official: item.isOfficial)
            button.setAccessibilityIdentifier(key)
            button.setAccessibilityLabel(item.isOfficial ? "\(name), official" : name)
            button.toolTip = item.isOfficial ? "\(name) · \(OfficialSpace.badgeHelp)" : name
            button.setAccessibilityValue([model.openingSpaceID == item.id ? "Opening" : item.id == current ? "Selected" : "",
                unread != nil ? "Unread messages" : "", mentions > 0 ? "\(mentions) \(mentions == 1 ? "mention" : "mentions")" : "",
                muted ? "Muted" : "", connected ? "Connected to voice" : voiceActive ? "Voice active" : ""]
                .filter { !$0.isEmpty }.joined(separator: ", "))
            next[key] = button; railOrder.append(button)
        }
        for invitation in model.invitations {
            let key = "invitation-\(invitation.id)"
            let button = railButtons[key] ?? NativeRailFace.button("Invitation to \(invitation.name)", face: .invitation) { [weak self, id = invitation.id] in
                guard let self, let invitation = self.model.invitations.first(where: { $0.id == id }) else { return }
                self.show?(.invitation(invitation))
            }
            NativeRailFace.of(button)?.update(name: invitation.name, picture: invitation.iconPicture)
            button.setAccessibilityIdentifier(key)
            next[key] = button; railOrder.append(button)
        }
        railButtons = next
        railOrder.append(createSpace) // Enabled even at the space limit: its dialog also joins by invite link.
        railOrder.append(joinInvite)
        for child in rail.subviews where child !== glow && !railOrder.contains(where: { $0 === child }) { child.removeFromSuperview() }
        for child in railOrder where child.superview == nil { rail.addSubview(child) }
        let spaceTitle = model.detail?.space.name ?? "Browse"
        if model.detail?.space.isOfficial == true {
            // The official Caper space: a check seal in the botanical accent beside its name.
            let paragraph = NSMutableParagraphStyle(); paragraph.lineBreakMode = .byTruncatingTail
            let title = NSMutableAttributedString(string: spaceTitle + " ", attributes: [
                .font: NativeStyle.font(15, bold: true), .foregroundColor: NativeStyle.text, .paragraphStyle: paragraph,
            ])
            let mark = NSTextAttachment()
            mark.image = NSImage(systemSymbolName: OfficialSpace.symbol, accessibilityDescription: OfficialSpace.badge)?
                .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 12, weight: .bold)
                    .applying(NSImage.SymbolConfiguration(paletteColors: [NativeStyle.accentBright])))
            title.append(NSAttributedString(attachment: mark))
            space.attributedTitle = title
            space.setAccessibilityLabel("\(spaceTitle), official")
        } else {
            space.title = spaceTitle
            space.setAccessibilityLabel(spaceTitle)
        }
        space.isEnabled = model.detail != nil && model.detail?.space.demo != true
        let joined = model.detail?.channels.filter(\.joined) ?? []
        heading.title = "Channels  \(joined.count)"
        heading.setAccessibilityLabel("Channels, \(joined.count)")
        heading.setAccessibilityValue(expanded ? "Expanded" : "Collapsed")
        channelHeading.setExpanded(expanded)
        let managesChannels = model.can(Permission.manageChannels)
        if create.isHidden == managesChannels {
            // The heading lays out only visible actions; permissions often arrive after the first render.
            create.isHidden = !managesChannels; options.isHidden = !managesChannels
            channelHeading.needsLayout = true
        }
        create.isEnabled = model.canCreateChannel
        create.toolTip = model.canCreateChannel ? "Create channel" : "Channel limit reached (\(model.limits?.channelsPerSpace ?? 100))"
        channels.beginUpdates(); directs.beginUpdates()
        updateExternalVoice(joined: joined)
        if browsing {
            channels.append(browseHeading, height: 44)
            channels.append(search, height: 30)
            let query = String(search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines).drop(while: { $0 == "#" }))
                .trimmingCharacters(in: .whitespacesAndNewlines)
            let matches = (model.detail?.channels ?? []).filter { query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) }
            if matches.isEmpty { channels.append(NativeStyle.label(query.isEmpty ? "This space has no channels yet." : "No channels match your search.", size: 12)) }
            browseRows = browseRows.filter { id, _ in matches.contains { $0.id == id } }
            matches.forEach { addChannel($0, browsing: true) }
        } else {
            browseRows = [:]
            channels.append(channelHeading, height: 44)
            channelCards = channelCards.filter { id, _ in joined.contains { $0.id == id } }
            // Read every row's liveness even while expanded: collapsing renders
            // outside observation, so the tracked render must already depend on it.
            // The open channel stays too, so collapsing never hides where you are.
            let openID = model.selectedDirectMessageID == nil ? model.selectedChannelID : nil
            let kept = Set(joined.filter { VoicePresentation.isLive(model, $0) || $0.id == openID }.map(\.id))
            // Uncategorized channels under Channels, then each category under its
            // own heading; collapsing Channels or a category keeps live and open rows.
            let groups = model.channelGroups
            LiveNow.listed(groups.first?.channels ?? [], expanded: expanded) { kept.contains($0.id) }.forEach { addChannel($0) }
            var nextHeadings: [String: NativeCategoryHeading] = [:]
            for group in groups.dropFirst() {
                guard let category = group.category else { continue }
                let open = expanded && !model.collapsedCategoryIDs.contains(category.id)
                let heading = categoryHeadings[category.id] ?? NativeCategoryHeading(
                    toggle: { [weak self, id = category.id] in self?.toggleCategory(id) },
                    create: { [weak self, id = category.id] in self?.createChannel(inCategory: id) },
                    edit: { [weak self, id = category.id] in self?.editCategory(id) })
                if managesChannels {
                    // Right-click: Manage channels' category actions, as the hover buttons.
                    heading.toggle.contextMenu = { [weak self, weak heading, id = category.id] in
                        guard let self, let heading, let category = self.model.detail?.categories.first(where: { $0.id == id }) else { return }
                        self.popup([NavigationMenuItem("Create channel in \(category.name)", symbol: "plus", enabled: self.model.canCreateChannel) { [weak self] in
                            self?.show?(.createChannelIn(category))
                        }, NavigationMenuItem("Edit category", symbol: "pencil") { [weak self] in self?.show?(.editCategory(category)) }], at: heading.toggle)
                    }
                } else { heading.toggle.contextMenu = nil }
                heading.update(category, count: group.channels.count, expanded: open, owner: managesChannels, canCreate: model.canCreateChannel,
                               limit: model.limits?.channelsPerSpace ?? 100)
                nextHeadings[category.id] = heading
                channels.append(heading.view, height: 36)
                LiveNow.listed(group.channels, expanded: open) { kept.contains($0.id) }.forEach { addChannel($0) }
            }
            categoryHeadings = nextHeadings
        }
        if model.detail?.channelInvitations.isEmpty == false {
            channels.append(NativeStyle.label("Private invitations", size: 12, bold: true), height: 28)
        }
        for invitation in model.detail?.channelInvitations ?? [] {
            channels.append(NativeButton("#\(invitation.channel.name) · from @\(invitation.inviter.username)") { [weak self] in
                self?.show?(.channelInvitation(invitation))
            })
        }
        directs.append(directHeading, height: 28)
        let pause = model.account != nil ? model.doNotDisturb : nil
        let end = pause.map { DoNotDisturbLabels.endLabel($0) }
        let activityUnread = AppKitWorkspacePresenter.activityUnread(model)
        activity.update(
            symbol: pause != nil ? "bell.slash" : "bell",
            label: "Notifications",
            badge: activityUnread,
            mutedBadge: pause != nil,
            selected: false,
            value: pause != nil ? "\(activityUnread) unread, \(DoNotDisturbLabels.title)" : "\(activityUnread) unread",
            toolTip: end.map { "Notifications · \(DoNotDisturbLabels.title) (\($0))" }
                ?? (activityUnread > 0 ? "Notifications (\(activityUnread) unread)" : "Notifications")
        )
        if activity.isHidden != (model.account == nil) { activity.isHidden = model.account == nil }
        renderFeedback()
        var nextRequests: [String: NativeButton] = [:]
        if !model.messageRequests.isEmpty {
            requests.title = "\(model.showingMessageRequests ? "⌄" : "›")  Message requests  \(model.messageRequests.count)"
            requests.alignment = .left; requests.contentInset(NativeDirectRow.avatarX)
            requests.setAccessibilityIdentifier("message-requests")
            requests.setAccessibilityLabel("Message requests")
            requests.setAccessibilityValue("\(model.messageRequests.count) \(model.messageRequests.count == 1 ? "request" : "requests"), \(model.showingMessageRequests ? "Expanded" : "Collapsed")")
            directs.append(requests)
            if model.showingMessageRequests {
                for request in model.messageRequests {
                    let button = requestButtons[request.id] ?? NativeButton("") { [weak self, id = request.id] in
                        guard let self, let request = self.model.messageRequests.first(where: { $0.id == id }) else { return }
                        Task { await self.model.select(directMessage: request) }
                    }
                    // Requests are always two-person DMs; groups have none.
                    button.title = "\(request.title) · @\(request.peer?.username ?? "")"
                    button.setAccessibilityLabel(button.title)
                    button.alignment = .left; button.contentInset(NativeDirectRow.nameX)
                    button.setAccessibilityIdentifier("message-request-\(request.id)")
                    button.setAccessibilityValue(model.selectedDirectMessageID == request.id ? "Selected" : "")
                    button.layer?.backgroundColor = (model.selectedDirectMessageID == request.id && !SpaceGlowView.available) ? NativeStyle.accent.withAlphaComponent(0.16).cgColor : NSColor.clear.cgColor
                    nextRequests[request.id] = button
                    directs.append(button)
                }
            }
        }
        if let account = model.account {
            let conversation = model.directMessages.first { $0.isSelf(accountID: account.id) }
            selfNotes.update(name: account.displayName ?? account.username ?? "You", avatarID: account.avatarId, picture: account.avatarPicture,
                selected: conversation.map { model.selectedDirectMessageID == $0.id } == true, unread: conversation?.unread == true,
                count: conversation?.unreadCount, muted: false, isSelf: true, busy: model.busy)
            selfNotes.open.setAccessibilityIdentifier("dm-self")
            directs.append(selfNotes, height: NativeDirectRow.height)
        }
        var nextDirects: [String: NativeDirectRow] = [:]
        for conversation in model.visibleDirectMessages where !conversation.isSelf(accountID: model.account?.id) {
            let row = directRows[conversation.id] ?? NativeDirectRow { [weak self, id = conversation.id] in
                guard let self, let current = self.model.directMessages.first(where: { $0.id == id }) else { return }
                Task { await self.model.select(directMessage: current) }
            }
            let muted = model.notificationsMuted(.direct(conversation.id))
            let peer = conversation.peer
            // A group shows two of its other members, overlapping.
            row.update(name: conversation.title, avatarID: peer?.avatarId, picture: peer?.avatarPicture,
                faces: conversation.group == nil ? nil : conversation.pictured(accountID: model.account?.id),
                selected: model.selectedDirectMessageID == conversation.id,
                unread: conversation.unread && !muted && !(peer.map { model.chat.blockedAuthorIDs.contains($0.id) } ?? false),
                count: conversation.unreadCount, muted: muted, isSelf: false, busy: false)
            row.open.setAccessibilityIdentifier("dm-\(conversation.id)")
            row.options.setAccessibilityIdentifier("dm-options-\(conversation.id)")
            row.options.setAccessibilityLabel("Options for \(conversation.title)")
            row.openMenu = { [weak self, weak row] in
                guard let self, let row else { return }
                self.model.refreshNotificationSettingsIfStale()
                var items = NavigationMenus.direct(self.model, id: conversation.id)
                if conversation.group != nil {
                    // Groups have no Block; their row leaves them instead.
                    items += [.separator(), NavigationMenuItem("Leave group", symbol: "rectangle.portrait.and.arrow.right", role: .destructive) { [weak self] in
                        self?.show?(.leaveGroup(conversation.id))
                    }]
                } else if let peer = conversation.peer, conversation.blocked {
                    items += [.separator(), NavigationMenuItem("Unblock @\(peer.username)", symbol: "nosign") { [weak self] in
                        guard let self else { return }
                        Task {
                            do { try await self.model.unblock(accountID: peer.id) }
                            catch { self.model.chat.showActionError(NativePresentation.errorMessage(error)) }
                        }
                    }]
                } else if let peer = conversation.peer, peer.canBlock {
                    items += [.separator(), NavigationMenuItem("Block @\(peer.username)…", symbol: "nosign", role: .destructive) { [weak self] in
                        self?.block?(BlockTarget(peer: peer))
                    }]
                }
                self.popup(items, at: row.options)
            }
            nextDirects[conversation.id] = row
            directs.append(row, height: NativeDirectRow.height)
        }
        cachedSpacePictures = nextSpacePictures
        let viewerID = model.account?.id
        var nextDirectIDs = Set<String>()
        var nextSelfDirectIDs = Set<String>()
        var nextDirectPictures: [String: CaperPicture] = [:]
        for conversation in model.directMessages {
            guard nextDirectIDs.insert(conversation.id).inserted else { continue }
            if conversation.isSelf(accountID: viewerID) {
                nextSelfDirectIDs.insert(conversation.id)
            } else if let pic = conversation.peer?.avatarPicture ?? conversation.pictured(accountID: viewerID).first?.avatarPicture {
                nextDirectPictures[conversation.id] = pic
            }
        }
        cachedDirectIDs = nextDirectIDs
        cachedSelfDirectIDs = nextSelfDirectIDs
        cachedDirectPictures = nextDirectPictures
        directRows = nextDirects
        directs.append(newMessage, height: NativeDirectRow.height)
        if let failure = model.directMessagesError {
            directFailure.update(failure, pending: refreshingDirects)
            directs.append(directFailure)
        }
        requestButtons = nextRequests
        accountName.stringValue = model.account?.displayName ?? ""
        account.setAccessibilityLabel(model.account == nil
            ? "Sign in to edit your profile"
            : "Status and profile for \(model.account?.displayName ?? "your account")")
        if let current = model.account { accountAvatar.update(current) }
        // Any status but Online shows under your name; Do Not Disturb puts the
        // moon over the avatar and its end in the tooltip. Re-read when a
        // timed pause ends.
        let chosen = model.account != nil ? model.accountStatus : nil
        let statusLine = chosen == .online ? nil : chosen?.title
        if accountStatus.stringValue != (statusLine ?? "") { accountStatus.stringValue = statusLine ?? "" }
        if showsStatus != (statusLine != nil) { showsStatus = statusLine != nil; needsLayout = true }
        let dndEnd = chosen == .dnd ? end : nil
        accountStatus.textColor = NativeStyle.muted
        accountPresence.isHidden = chosen == .dnd || model.account == nil
        // `presenceObservation` owns `accountPresence` so other members' presence
        // events never trigger a full sidebar render.
        moonBadge.isHidden = chosen != .dnd
        moonBadge.contentTintColor = NativeStyle.muted
        moonBadge.layer?.backgroundColor = NativeStyle.raised.cgColor
        account.toolTip = dndEnd.map { "\(DoNotDisturbLabels.title) · \($0)" } ?? StatusLabels.accountHelp
        account.setAccessibilityHelp(dndEnd.map { "\(DoNotDisturbLabels.title), \($0)" })
        updateAccountPanelBorder()
        mute.image = NSImage(systemSymbolName: model.voice.muted ? "mic.slash" : "mic", accessibilityDescription: nil)
        mute.setAccessibilityLabel(model.voice.muted ? "Unmute microphone" : "Mute microphone")
        mute.setAccessibilityValue(model.voice.muted ? "Muted" : "On")
        mute.toolTip = model.voice.speakBlocked ? VoiceClient.speakBlockedHelp : model.voice.muted ? "Unmute" : "Mute"
        mute.splitAlert = model.voice.muted; inputOptions.splitAlert = model.voice.muted
        // Without Speak the call stays muted: unmuting is unavailable.
        mute.isEnabled = !model.voice.speakBlocked
        deafen.image = NSImage(systemSymbolName: model.voice.deafened ? "speaker.slash" : "headphones", accessibilityDescription: nil)
        deafen.setAccessibilityLabel(model.voice.deafened ? "Undeafen audio" : "Deafen audio")
        deafen.setAccessibilityValue(model.voice.deafened ? "Deafened" : "On")
        deafen.toolTip = model.voice.deafened ? "Undeafen" : "Deafen"
        deafen.splitAlert = model.voice.deafened; outputOptions.splitAlert = model.voice.deafened
        error.stringValue = model.voice.error ?? model.notificationError ?? model.error ?? ""
        if !error.stringValue.isEmpty { channels.append(error, height: 30) }
        channels.endUpdates(); directs.endUpdates()
        needsLayout = true
    }

    /// Web's category toggle: under a collapsed Channels it expands both.
    private func toggleCategory(_ id: String) {
        if !expanded { expanded = true; model.setCategory(id, collapsed: false) }
        else { model.setCategory(id, collapsed: !model.collapsedCategoryIDs.contains(id)) }
        render()
    }

    private func createChannel(inCategory id: String) {
        guard let category = model.detail?.categories.first(where: { $0.id == id }) else { return }
        show?(.createChannelIn(category))
    }

    private func editCategory(_ id: String) {
        guard let category = model.detail?.categories.first(where: { $0.id == id }) else { return }
        show?(.editCategory(category))
    }

    private func addChannel(_ channel: Channel, browsing: Bool = false) {
        let row = (browsing ? browseRows[channel.id] : channelCards[channel.id]?.heading as? NavigationRow) ?? NavigationRow(channel.name, symbol: channel.private ? "lock" : "number", selected: model.selectedChannelID == channel.id,
            unread: model.channelUnread(channel.id), muted: model.notificationsMuted(.channel(spaceID: channel.spaceId, channelID: channel.id)),
            open: { [weak self, id = channel.id] in
                guard let self, let channel = self.model.detail?.channels.first(where: { $0.id == id }) else { return }
                Task { await self.model.select(channel: channel) }
            })
        row.update(channel.name, symbol: channel.private ? "lock" : "number", selected: model.selectedChannelID == channel.id,
            unread: model.channelUnread(channel.id), muted: model.notificationsMuted(.channel(spaceID: channel.spaceId, channelID: channel.id)))
        row.open.setAccessibilityIdentifier("\(browsing ? "browse-channel" : "channel")-\(channel.id)")
        let accessibleName = channel.name + (channel.private ? ", private" : "")
        row.open.setAccessibilityLabel(accessibleName)
        if browsing {
            // Only joined channels are tagged; opening any other one previews it.
            row.detail.stringValue = channel.joined ? "Joined" : ""
            let state = channel.joined ? "Joined" : "Not joined"
            if channel.private { row.open.setAccessibilityLabel("\(accessibleName), \(state)") }
            row.open.setAccessibilityHelp(state)
        }
        row.options.setAccessibilityIdentifier("\(browsing ? "browse-options" : "channel-options")-\(channel.id)")
        row.options.setAccessibilityLabel("Channel options for \(channel.name)")
        row.openMenu = { [weak self, weak row] in
            guard let self, let row else { return }
            self.model.refreshNotificationSettingsIfStale()
            var items: [NSMenuItem] = []
            if !channel.private, self.model.can(Permission.createInvites) {
                items.append(NavigationMenuItem("Invite people…", symbol: "person.badge.plus") { [weak self] in self?.show?(.invitePeople(spaceID: channel.spaceId, channelID: channel.id)) })
            }
            if self.model.canOpenChannelSettings {
                items.append(NavigationMenuItem("Channel settings", symbol: "gearshape") { [weak self] in self?.show?(.manageChannel(channel)) })
            }
            if !items.isEmpty { items.append(.separator()) }
            items += NavigationMenus.channel(self.model, channel: channel)
            if channel.joined {
                items.append(.separator())
                items.append(NavigationMenuItem("Leave channel", symbol: "rectangle.portrait.and.arrow.right", role: .destructive) { [weak self] in self?.leaveChannel?(channel) })
            }
            self.popup(items, at: row.options)
        }
        if browsing { browseRows[channel.id] = row; channels.append(row) }
        else {
            let card = channelCards[channel.id] ?? NativeVoiceCard(model: model, channelID: channel.id, heading: row, panels: voicePanels) { [weak self, id = channel.id] in
                guard let self, let channel = self.model.detail?.channels.first(where: { $0.id == id }) else { return }
                Task { await self.model.select(channel: channel) }
            }
            card.changed = { [weak self] in self?.needsLayout = true }
            channelCards[channel.id] = card
            channels.append(card)
        }
    }

    private func updateExternalVoice(joined: [Channel]) {
        var next: [String: NativeVoiceCard] = [:]
        func add(id: String, title: String, open: @escaping () -> Void) {
            let button = externalCards[id]?.heading as? NativeButton ?? NativeButton(title, action: open)
            button.title = title; button.setAccessibilityLabel(title)
            button.setAccessibilityIdentifier("live-room-channel-\(id)")
            button.alignment = .left; button.font = NativeStyle.font(13, bold: true)
            button.layer?.backgroundColor = NSColor.clear.cgColor
            let card = externalCards[id] ?? NativeVoiceCard(model: model, channelID: id, heading: button, panels: voicePanels, openChat: open)
            card.changed = { [weak self] in self?.needsLayout = true }
            next[id] = card; channels.append(card)
        }
        // Your own active call lives in the attached voiceDrawer inside accountPanel;
        // only keep visited/DM live rooms here when others are in them and you are not.
        if let channel = model.visitChannel, VoicePresentation.isVisit(model, channel), !model.voice.isActive(channelID: channel.id),
           !VoicePresentation.occupants(model, channelID: channel.id).isEmpty {
            add(id: channel.id, title: "#\(channel.name) · \(model.visit?.spaceName ?? "")") { [weak self] in
                // The visited chat is already open; this matches its shipping card.
                self?.model.navigationOpen = false
            }
        }
        // The open DM's call while others are in it and you are not; its chat is open beside.
        if let channel = model.directCallChannel, !model.voice.isActive(channelID: channel.id), next[channel.id] == nil,
           !VoicePresentation.occupants(model, channelID: channel.id).isEmpty {
            add(id: channel.id, title: channel.name) { [weak self] in self?.model.navigationOpen = false }
        }
        for card in externalCards.values where !next.values.contains(where: { $0 === card }) { card.removeFromSuperview() }
        externalCards = next
    }

    /// Team only: pinned to the rail footer below Notifications; its open list
    /// sits directly above the account panel in its own scrollport.
    private func renderFeedback() {
        var next: [String: NativeFeedbackRow] = [:]
        feedbackList.beginUpdates()
        defer { feedbackRows = next; feedbackList.endUpdates() }
        let team = model.isFeedbackTeam && model.account != nil
        let archived = model.showingArchivedFeedback, expanded = team && model.showingFeedback
        if feedback.isHidden == team { feedback.isHidden = !team }
        if feedbackList.isHidden == expanded { feedbackList.isHidden = !expanded }
        guard team else { return }
        let title = archived ? FeedbackInbox.archivedTitle : FeedbackInbox.title
        let waiting = model.feedbackWaiting
        feedback.update(
            symbol: "lifepreserver",
            label: title,
            badge: waiting,
            mutedBadge: true,
            selected: expanded,
            value: [waiting > 0 ? FeedbackInbox.waitingLabel(waiting) : "", expanded ? "Expanded" : "Collapsed"]
                .filter { !$0.isEmpty }.joined(separator: ", "),
            toolTip: waiting > 0 ? "\(title) (\(waiting) waiting)" : title
        )
        guard expanded else { return }
        let now = Date()
        for report in model.feedbackReports {
            let row = feedbackRows[report.id] ?? NativeFeedbackRow()
            row.open = { [weak self] in guard let self else { return }; Task { await self.model.openFeedback(report) } }
            row.archive = { [weak self] in guard let self else { return }; Task { await self.model.setFeedbackArchived(report, archived: !archived) } }
            row.update(report, archived: archived, now: now,
                       selected: model.visit?.channelID == report.channel.id && model.visit?.reportID == report.messageId)
            next[report.id] = row; feedbackList.append(row, height: 44)
        }
        if model.feedbackReports.isEmpty, model.feedbackError == nil {
            feedbackNote.stringValue = model.feedbackLoaded
                ? (archived ? "\(FeedbackInbox.archivedEmpty)\n\(FeedbackInbox.archivedEmptyNote)" : "\(FeedbackInbox.empty)\n\(FeedbackInbox.emptyNote)")
                : model.feedbackLoading ? "Loading…" : ""
            if !feedbackNote.stringValue.isEmpty { feedbackList.append(feedbackNote, height: model.feedbackLoaded ? 64 : 24) }
        }
        if model.feedbackCursor != nil {
            feedbackMore.title = model.feedbackLoading ? "Loading…" : "Show more"
            feedbackMore.setAccessibilityLabel(model.feedbackLoading ? "Loading older feedback" : "Show older feedback")
            feedbackMore.isEnabled = !model.feedbackLoading
            feedbackList.append(feedbackMore, height: 28)
        }
        feedbackArchived.title = archived ? FeedbackInbox.backToFeedback : FeedbackInbox.showArchived
        feedbackArchived.image = NSImage(systemSymbolName: archived ? "tray" : "archivebox", accessibilityDescription: nil)
        feedbackArchived.setAccessibilityLabel(feedbackArchived.title)
        feedbackList.append(feedbackArchived, height: 28)
        if let error = model.feedbackError {
            feedbackFailure.update(error, pending: model.feedbackLoading)
            feedbackList.append(feedbackFailure)
            // Spoken once when it appears, as web's role="alert", without moving focus.
            if announcedFeedbackError != error {
                NSAccessibility.post(element: feedbackFailure, notification: .announcementRequested, userInfo: [
                    .announcement: error, .priority: NSAccessibilityPriorityLevel.high.rawValue,
                ])
            }
        }
        announcedFeedbackError = model.feedbackError
    }

    /// The space name's menu. A rail tile's right-click shows the same menu
    /// for its space, out from the rail; its Browse and dialog items open the
    /// space first.
    private func openSpaceMenu(for target: Space? = nil, from tile: NSView? = nil) {
        guard let space = target ?? model.detail?.space else { return }
        model.refreshNotificationSettingsIfStale()
        let run: (@escaping () -> Void) -> Void = { [weak self] action in
            guard let self else { return }
            guard self.model.detail?.space.id != space.id else { return action() }
            Task {
                await self.model.select(space: space)
                guard self.model.detail?.space.id == space.id else { return }
                self.render()
                action()
            }
        }
        var items: [NSMenuItem] = []
        if space.demo != true, model.account != nil, model.hasUnread(in: space.id) {
            items.append(NavigationMenuItem("Mark as read", symbol: "checkmark") { [weak self] in
                self?.model.markSpaceRead(space.id)
            })
        }
        items.append(NavigationMenuItem(browsing && target == nil ? "Exit Browse channels" : "Browse channels",
                                        symbol: browsing && target == nil ? "xmark" : "magnifyingglass") { [weak self] in
            run {
                guard let self else { return }; self.setBrowsing(target == nil ? !self.browsing : true)
            }
        })
        if space.demo != true, let account = model.account {
            items += [.separator()] + NavigationMenus.space(model, id: space.id) + [.separator()]
            if model.can(Permission.createInvites, in: space) {
                items.append(NavigationMenuItem("Invite people…", symbol: "person.badge.plus") { [weak self] in run { self?.show?(.invitePeople(spaceID: space.id, channelID: nil)) } })
            }
            if let icon = space.iconPicture {
                items.append(NavigationMenuItem("Copy space icon link", symbol: "link") {
                    NSPasteboard.general.clearContents(); NSPasteboard.general.setString(icon.url.absoluteString, forType: .string)
                })
            }
            if model.canOpenSpaceSettings(space) {
                items.append(NavigationMenuItem("Space settings", symbol: "gearshape") { [weak self] in run { self?.show?(.manageSpace) } })
            }
            // The owner can't leave their own space.
            if space.ownerId != account.id {
                items.append(NavigationMenuItem("Leave space", symbol: "rectangle.portrait.and.arrow.right", role: .destructive) { [weak self] in run { self?.show?(.leaveSpace) } })
            }
        }
        if let tile {
            let top = tile.isFlipped ? tile.bounds.minY : tile.bounds.maxY
            CaperMenu.show(NavigationMenus.menu(items), at: NSPoint(x: tile.bounds.maxX + 4, y: top), in: tile)
        } else { popup(items, at: self.space) }
    }

    /// Status menu: Online, Idle and Invisible, each with the mark others see
    /// on your avatar and the current one checked; separator, Do Not Disturb
    /// (its durations folded under it, like a space's Mute space); separator,
    /// Edit profile….
    private func openProfileMenu() {
        guard model.account != nil else { show?(.profile); return }
        let model = self.model
        model.refreshNotificationSettingsIfStale()
        let ready = model.notificationSettings != nil
        let current = model.accountStatus
        func mark(_ item: NSMenuItem, _ status: AccountStatus) {
            switch status {
            case .online: item.caperSymbol = "circle.fill"; item.caperSymbolTint = NativeStyle.green
            case .idle: item.caperSymbol = "circle.fill"; item.caperSymbolTint = NSColor(srgbRed: 0.72, green: 0.60, blue: 0.35, alpha: 1)
            case .dnd: item.caperSymbol = "moon.fill"; item.caperSymbolTint = NativeStyle.muted
            case .invisible: item.caperSymbol = "circle.fill"; item.caperSymbolTint = NativeStyle.muted
            }
        }
        func choice(_ status: AccountStatus, _ presence: ChosenPresence, detail: String? = nil) -> NSMenuItem {
            let item = NavigationMenuItem(status.title, enabled: ready, selected: current == status) {
                Task { await model.setStatus(presence) }
            }
            mark(item, status)
            item.caperDetail = detail
            item.setAccessibilityIdentifier("status-\(status.key)")
            return item
        }
        let presets: [NSMenuItem] = DoNotDisturbPreset.allCases.map { preset in
            let item = NavigationMenuItem(preset.title, enabled: ready) {
                Task { await model.setStatus(.online, pausedUntil: preset.until(from: Date())) }
            }
            item.setAccessibilityIdentifier("do-not-disturb-\(preset.key)")
            return item
        }
        // A submenu row has no check, so while it is current its line says until when.
        let doNotDisturb = NavigationMenus.submenu(AccountStatus.dnd.title, presets)
        mark(doNotDisturb, .dnd)
        doNotDisturb.caperDetail = (current == .dnd ? model.doNotDisturb : nil).map { DoNotDisturbLabels.endLabel($0) }
            ?? DoNotDisturbLabels.pause
        doNotDisturb.isEnabled = ready
        doNotDisturb.setAccessibilityIdentifier("status-\(AccountStatus.dnd.key)")
        let heading = NSMenuItem(title: StatusLabels.title, action: nil, keyEquivalent: "")
        heading.caperRole = .note
        var items: [NSMenuItem] = [heading, choice(.online, .online), choice(.idle, .idle),
                                   choice(.invisible, .invisible, detail: StatusLabels.appearOffline), .separator(), doNotDisturb]
        let editProfile = NavigationMenuItem("Edit profile…", symbol: "person.crop.circle") { [weak self] in
            self?.show?(.profile)
        }
        editProfile.setAccessibilityIdentifier("account-edit-profile")
        items += [.separator(), editProfile]
        popup(items, at: account)
    }

    private func popup(_ items: [NSMenuItem], at view: NSView) {
        CaperMenu.show(NavigationMenus.menu(items), below: view)
    }

    func controlTextDidChange(_ notification: Notification) { render() }

    /// Escape clears the search, then leaves Browse channels.
    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        guard control === search, selector == #selector(NSResponder.cancelOperation(_:)) else { return false }
        if search.stringValue.isEmpty { setBrowsing(false) } else { search.stringValue = ""; render() }
        return true
    }

    private func setBrowsing(_ value: Bool) {
        browsing = value; search.stringValue = ""; render()
        window?.makeFirstResponder(value ? search : nil)
    }
}

/// Stable children keep keyboard focus and each list's own native scroll origin.
private final class NativeSidebarList: NSScrollView {
    private let rows = NativeView()
    private var items: [(NSView, CGFloat)] = []
    init(_ label: String, identifier: String) {
        super.init(frame: .zero)
        documentView = rows
        drawsBackground = false; hasVerticalScroller = true; autohidesScrollers = true
        setAccessibilityLabel(label); setAccessibilityIdentifier(identifier)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    func beginUpdates() { items = [] }
    func append(_ view: NSView, height: CGFloat = 32) {
        items.append((view, height))
        if view.superview !== rows { rows.addSubview(view) }
    }
    func endUpdates() {
        for child in rows.subviews where !items.contains(where: { $0.0 === child }) { child.removeFromSuperview() }
        rows.setAccessibilityChildren(items.map { $0.0 })
        needsLayout = true
    }
    override func layout() { super.layout(); layoutRows() }
    /// The document height `layoutRows` produces for a list `width` points wide.
    func contentHeight(width: CGFloat) -> CGFloat {
        let rowWidth = max(0, width - 32)
        return items.reduce(CGFloat(6)) { y, item in
            y + ((item.0 as? NativeVoiceCard)?.height(width: rowWidth)
                ?? (item.0 as? NativeDirectFailure)?.height(width: rowWidth) ?? item.1) + 3
        } + 8
    }
    func layoutRows() {
        let origin = contentView.bounds.origin
        let width = max(0, contentSize.width - 32)
        var y: CGFloat = 6
        for (child, fallback) in items {
            let height = (child as? NativeVoiceCard)?.height(width: width)
                ?? (child as? NativeDirectFailure)?.height(width: width) ?? fallback
            child.frame = NSRect(x: 16, y: y, width: width, height: height)
            y += height + 3
        }
        let size = NSSize(width: contentSize.width, height: max(contentSize.height, y + 8))
        if rows.frame.size != size { rows.setFrameSize(size) }
        contentView.scroll(to: NSPoint(x: 0, y: min(max(0, origin.y), max(0, size.height - contentSize.height))))
        reflectScrolledClipView(contentView)
    }
}

/// Recovery belongs to the DM list and only reloads it; it never creates a
/// conversation, accepts a request or retries a message send.
private final class NativeDirectFailure: NativeView {
    private let message = NativeStyle.label("", size: 11)
    private let retry: NativeButton
    init(retry title: String = "Retry direct messages", identifier: String = "retry-direct-messages",
         messageIdentifier: String = "direct-messages-error", action: @escaping () -> Void) {
        retry = NativeButton(title, action: action)
        super.init()
        message.lineBreakMode = .byWordWrapping; message.maximumNumberOfLines = 0
        message.textColor = NSColor(CaperTheme.error)
        message.setAccessibilityIdentifier(messageIdentifier)
        retry.font = NativeStyle.font(11, bold: true)
        retry.setAccessibilityIdentifier(identifier)
        addSubview(message); addSubview(retry)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    func update(_ error: String, pending: Bool) {
        message.stringValue = error
        retry.isEnabled = !pending
        needsLayout = true
    }
    private func messageHeight(width: CGFloat) -> CGFloat {
        NativePresentation.textHeight(NSAttributedString(string: message.stringValue,
            attributes: [.font: NativeStyle.font(11)]), width: max(1, width - 4)) + 4
    }
    func height(width: CGFloat) -> CGFloat { messageHeight(width: width) + 36 }
    override func layout() {
        super.layout()
        let height = messageHeight(width: bounds.width)
        message.frame = NSRect(x: 0, y: 0, width: bounds.width, height: height)
        retry.frame = NSRect(x: 0, y: height + 4, width: bounds.width, height: 28)
    }
}

/// A single rotating chevron, not alternating text glyphs. Only its transform
/// animates, and Reduce Motion removes that animation.
private final class NativeSidebarHeading: NativeView {
    private let title: NSView
    private let actions: [NativeButton]
    private let hoverActions: Bool
    private let icon: NSImageView?
    private let chevron: CAShapeLayer?
    private var expanded = true
    private var focusedActions: Set<ObjectIdentifier> = []
    /// `symbol` sits in the DM rows' avatar column, with the title on their names' edge.
    init(title: NSView, actions: [NativeButton], disclosure: Bool = false, hoverActions: Bool = false, symbol: String? = nil) {
        self.title = title; self.actions = actions; self.hoverActions = hoverActions
        chevron = disclosure ? CAShapeLayer() : nil
        icon = symbol.map { name in
            let view = NSImageView()
            view.image = NSImage(systemSymbolName: name, accessibilityDescription: nil)?
                .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 13, weight: .medium))
            view.imageScaling = .scaleNone; view.contentTintColor = NativeStyle.muted
            view.setAccessibilityElement(false)
            return view
        }
        super.init()
        tracksHover = true
        addSubview(title)
        if let icon { addSubview(icon) }
        for action in actions {
            addSubview(action)
            action.focusChanged = { [weak self, weak action] focused in
                guard let self, let action else { return }
                if focused { self.focusedActions.insert(ObjectIdentifier(action)) }
                else { self.focusedActions.remove(ObjectIdentifier(action)) }
                self.updateActions()
            }
        }
        if chevron != nil, let toggle = title as? NativeButton {
            // As web's section toggle: one wash over the chevron and title,
            // 6 points of padding, and the chevron brightens on hover.
            toggle.contentInset(Self.toggleInset, trailing: 6)
            toggle.hoverChanged = { [weak self] hovering in self?.hoverToggle(hovering) }
        }
        if let chevron {
            chevron.fillColor = nil; chevron.strokeColor = NativeStyle.muted.cgColor
            chevron.lineWidth = 1.5; chevron.lineCap = .round; chevron.lineJoin = .round
            let path = CGMutablePath(); path.move(to: CGPoint(x: 2, y: 4)); path.addLine(to: CGPoint(x: 6, y: 8)); path.addLine(to: CGPoint(x: 10, y: 4))
            chevron.path = path; layer?.addSublayer(chevron)
        }
        updateActions()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func applyTheme() {
        super.applyTheme()
        icon?.contentTintColor = NativeStyle.muted
    }
    func setExpanded(_ value: Bool) {
        guard value != expanded else { return }
        let from = expanded ? 0.0 : -Double.pi / 2
        expanded = value
        let to = value ? 0.0 : -Double.pi / 2
        CATransaction.begin(); CATransaction.setDisableActions(true)
        chevron?.setAffineTransform(CGAffineTransform(rotationAngle: to))
        CATransaction.commit()
        if window != nil && !CaperAccessibility.reduceMotion {
            let animation = CABasicAnimation(keyPath: "transform.rotation.z")
            animation.fromValue = from; animation.toValue = to; animation.duration = 0.15
            animation.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
            chevron?.add(animation, forKey: "disclosure")
        }
    }
    override func layout() {
        super.layout()
        var right = bounds.width
        for action in actions.reversed() where !action.isHidden {
            right -= 28
            action.frame = NSRect(x: right, y: (bounds.height - 28) / 2, width: 28, height: 28)
            right -= 2
        }
        icon?.frame = NSRect(x: NativeDirectRow.avatarX, y: ((bounds.height - NativeDirectRow.avatarSide) / 2).rounded(),
                             width: NativeDirectRow.avatarSide, height: NativeDirectRow.avatarSide)
        if chevron != nil, title is NSButton {
            // The toggle's wash starts on the list's edge, as the rows' do,
            // and is as tall as the actions beside it.
            title.frame = NSRect(x: 0, y: ((bounds.height - 28) / 2).rounded(), width: max(0, right), height: 28)
        } else {
            let left: CGFloat = chevron != nil ? 20 : icon != nil ? NativeDirectRow.nameX : 0
            // A label is centered on its own line height, as the DM rows' names,
            // so "Direct messages" sits level with its icon and the plus; a
            // fixed 18-point frame drew its text high.
            let labelHeight = (title as? NSTextField).flatMap { $0.cell.map { ceil($0.cellSize.height) } } ?? 18
            title.frame = NSRect(x: left, y: title is NSButton ? 0 : ((bounds.height - labelHeight) / 2).rounded(),
                width: max(0, right - left), height: title is NSButton ? bounds.height : labelHeight)
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        chevron?.bounds = NSRect(x: 0, y: 0, width: 12, height: 12)
        chevron?.position = CGPoint(x: title is NSButton ? Self.toggleInset - 12 : 6, y: bounds.midY)
        CATransaction.commit()
    }
    /// The toggle's title starts after 6 points of padding, the 12-point chevron and a 6-point gap.
    static let toggleInset: CGFloat = 24
    private func hoverToggle(_ hovering: Bool) {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        chevron?.strokeColor = (hovering ? NativeStyle.text : NativeStyle.muted).cgColor
        CATransaction.commit()
    }
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard let hit = super.hitTest(point) else { return nil }
        if hit === self, title is NSButton { return title }
        if hoverActions, actions.contains(where: { $0 === hit }), !isHovered && window?.firstResponder !== hit { return self }
        return hit
    }
    override func hoverChanged() { updateActions() }
    private func updateActions() {
        for action in actions { action.layer?.opacity = !hoverActions || isHovered || focusedActions.contains(ObjectIdentifier(action)) ? 1 : 0 }
    }
}

/// A category's collapsible heading: chevron, emoji artwork, name and joined
/// count, with the owner's Create channel in … and Edit category on hover.
@MainActor private final class NativeCategoryHeading {
    let toggle: NativeButton
    let create: NativeButton
    let edit: NativeButton
    let view: NativeSidebarHeading
    private var shown: (category: ChannelCategory, count: Int)?
    init(toggle: @escaping () -> Void, create: @escaping () -> Void, edit: @escaping () -> Void) {
        self.toggle = NativeButton("", action: toggle)
        self.create = NativeButton.icon("Create channel", symbol: "plus", action: create)
        self.edit = NativeButton.icon("Edit category", symbol: "gearshape", action: edit)
        view = NativeSidebarHeading(title: self.toggle, actions: [self.create, self.edit], disclosure: true, hoverActions: true)
        self.toggle.alignment = .left; self.toggle.font = NativeStyle.font(12, bold: true)
        self.toggle.layer?.backgroundColor = NSColor.clear.cgColor
        self.toggle.imagePosition = .imageLeading; self.toggle.imageHugsTitle = true
        (self.toggle.cell as? NSButtonCell)?.lineBreakMode = .byTruncatingTail
    }
    func update(_ category: ChannelCategory, count: Int, expanded: Bool, owner: Bool, canCreate: Bool, limit: Int) {
        if shown?.category != category || shown?.count != count {
            shown = (category, count)
            // The name truncates; the count after it stays readable.
            let name = category.name.count > 24 ? String(category.name.prefix(23)) + "…" : category.name
            toggle.title = "\(name)  \(count)"
            toggle.image = category.emoji.flatMap(NativePresentation.emojiImage(_:)).map { NSImage(cgImage: $0, size: NSSize(width: 16, height: 16)) }
            toggle.toolTip = category.name
            toggle.setAccessibilityLabel("\(category.name), \(count)")
            toggle.setAccessibilityIdentifier("category-toggle-\(category.id)")
            create.setAccessibilityLabel("Create channel in \(category.name)")
            create.setAccessibilityIdentifier("category-create-channel-\(category.id)")
            edit.setAccessibilityLabel("Edit \(category.name)")
            edit.setAccessibilityIdentifier("category-edit-\(category.id)")
        }
        toggle.setAccessibilityValue(expanded ? "Expanded" : "Collapsed")
        view.setExpanded(expanded)
        if create.isHidden == owner {
            create.isHidden = !owner; edit.isHidden = !owner; view.needsLayout = true
        }
        create.isEnabled = canCreate
        create.toolTip = canCreate ? "Create channel in \(category.name)" : "Channel limit reached (\(limit))"
    }
}

/// Avatars, badges and the self marker are decorative; one native button owns
/// their hit target and accessible name. Options stay a separate focus stop.
private final class NativeDirectRow: NativeView {
    /// The leading column every DM-section row shares: the 20-point avatar (or
    /// New message's plus) inset as far from the row's left edge as from its
    /// top and bottom, so the hover and selected wash pads it evenly, and the
    /// name's frame 8 points after it.
    static let height: CGFloat = 30
    static let avatarSide: CGFloat = 20
    static let avatarX: CGFloat = (height - avatarSide) / 2
    static let nameX: CGFloat = avatarX + avatarSide + 8
    let open: NativeButton
    let options = NativeButton.icon("Options", symbol: "ellipsis") {}
    var openMenu: (() -> Void)?
    private let avatar = NativeAvatar()
    private let groupAvatar = AppKitGroupAvatar()
    private let name = NativeStyle.label("", size: 13)
    private let you = NativeStyle.label("you", size: 10, bold: true)
    private let badge = NativeStyle.label("", size: 10, bold: true)
    private let bell = NSImageView()
    private var selected = false
    private var optionsFocused = false

    init(action: @escaping () -> Void) {
        open = NativeButton("", action: action)
        super.init()
        tracksHover = true
        layer?.cornerRadius = CaperTheme.Radius.control
        open.layer?.backgroundColor = NSColor.clear.cgColor
        open.showsDefaultHover = false
        [open, avatar, groupAvatar, name, you, badge, bell, options].forEach { addSubview($0) }
        groupAvatar.isHidden = true
        [name, you, badge, bell].forEach { $0.setAccessibilityElement(false) }
        you.textColor = NativeStyle.muted
        badge.alignment = .center; badge.wantsLayer = true
        badge.layer?.backgroundColor = NativeStyle.accent.cgColor; badge.layer?.cornerRadius = 8
        bell.image = NSImage(systemSymbolName: "bell.slash", accessibilityDescription: nil)
        bell.contentTintColor = NativeStyle.muted
        options.target = self; options.action = #selector(showMenu)
        options.focusChanged = { [weak self] focused in self?.optionsFocused = focused; self?.updateHover() }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func applyTheme() {
        super.applyTheme()
        updateHover()
    }
    @objc private func showMenu() { openMenu?() }
    /// `faces`: a group DM's members for its overlapping picture, instead of one avatar.
    func update(name: String, avatarID: Int?, picture: CaperPicture?, faces: [DirectMessagePeer]? = nil, selected: Bool, unread: Bool,
                count: Int?, muted: Bool, isSelf: Bool, busy: Bool) {
        self.selected = selected
        open.showsHandCursor = !selected
        self.name.stringValue = name; self.name.font = NativeStyle.font(13, bold: unread)
        self.name.textColor = selected || unread ? NativeStyle.text : NativeStyle.muted
        avatar.update(name: name, avatarId: avatarID, picture: picture)
        avatar.isHidden = faces != nil; groupAvatar.isHidden = faces == nil
        if let faces { groupAvatar.show(faces, ring: NativeStyle.sidebar) }
        you.isHidden = !isSelf; options.isHidden = isSelf; bell.isHidden = !muted
        badge.isHidden = !unread
        let unreadCount = count ?? 0
        badge.stringValue = unreadCount > 0 ? (unreadCount > 99 ? "99+" : String(unreadCount)) : ""
        // Disabling a focused button hands focus to the window, and enabling it
        // again does not return it: keep keyboard focus on the row while busy.
        let focused = window?.firstResponder === open
        open.isEnabled = !busy
        if focused, window?.firstResponder !== open { window?.makeFirstResponder(open) }
        open.setAccessibilityLabel(name + (isSelf ? ", you" : ""))
        let unreadLabel = unread ? (unreadCount > 0 ? "\(unreadCount) unread messages" : "Unread activity") : ""
        open.setAccessibilityValue([selected ? "Selected" : "", unreadLabel, muted ? "Muted" : ""].filter { !$0.isEmpty }.joined(separator: ", "))
        alphaValue = muted ? 0.55 : 1
        updateHover(); needsLayout = true
    }
    override func layout() {
        super.layout()
        let end = bounds.width - (options.isHidden ? 6 : 32)
        open.frame = NSRect(x: 0, y: 0, width: max(0, end), height: bounds.height)
        avatar.frame = NSRect(x: Self.avatarX, y: ((bounds.height - Self.avatarSide) / 2).rounded(), width: Self.avatarSide, height: Self.avatarSide)
        groupAvatar.frame = avatar.frame
        let badgeWidth: CGFloat = badge.isHidden ? 0 : badge.stringValue.isEmpty ? 8 : (badge.cell?.cellSize.width ?? 0) + 12
        badge.frame = NSRect(x: end - badgeWidth, y: (bounds.height - (badge.stringValue.isEmpty ? 8 : 18)) / 2,
            width: badgeWidth, height: badge.stringValue.isEmpty ? 8 : 18)
        let youWidth: CGFloat = you.isHidden ? 0 : 23
        let bellWidth: CGFloat = bell.isHidden ? 0 : 18
        let textWidth = max(0, end - Self.nameX - 2 - badgeWidth - youWidth - bellWidth - 4)
        let nameHeight = ceil(name.cell?.cellSize.height ?? 18)
        name.frame = NSRect(x: Self.nameX, y: ((bounds.height - nameHeight) / 2).rounded(), width: min(textWidth, name.cell?.cellSize.width ?? 0), height: nameHeight)
        // On the name's baseline, not centered: the smaller text would ride high.
        let youHeight = ceil(you.cell?.cellSize.height ?? 14)
        let youTop = name.frame.minY + (name.font?.ascender ?? 0) - (you.font?.ascender ?? 0)
        you.frame = NSRect(x: name.frame.maxX + 4, y: youTop.rounded(), width: youWidth, height: youHeight)
        bell.frame = NSRect(x: name.frame.maxX + 4, y: (bounds.height - 14) / 2, width: bellWidth > 0 ? 14 : 0, height: 14)
        options.frame = NSRect(x: bounds.width - 28, y: 0, width: 28, height: bounds.height)
    }
    override func hitTest(_ point: NSPoint) -> NSView? {
        guard let hit = super.hitTest(point) else { return nil }
        return hit === options && (isHovered || window?.firstResponder === options) ? options : open
    }
    override func rightMouseDown(with event: NSEvent) { if !options.isHidden { openMenu?() } }
    override func hoverChanged() { updateHover() }
    private func updateHover() {
        layer?.backgroundColor = ((selected && !SpaceGlowView.available) ? NativeStyle.accent.withAlphaComponent(0.16) : isHovered ? NativeStyle.hoverWash : .clear).cgColor
        options.layer?.opacity = isHovered || optionsFocused ? 1 : 0
    }
}

/// "+ New message" under the DMs: the plus centered in the avatar column and
/// the label on the names' edge, with the same hover wash as a DM row.
private final class NativeNewMessageRow: NativeView {
    private let open: NativeButton
    private let plus = NSImageView()
    private let label = NativeStyle.label("New message", size: 13)

    init(action: @escaping () -> Void) {
        open = NativeButton("", action: action)
        super.init()
        tracksHover = true
        layer?.cornerRadius = CaperTheme.Radius.control
        open.layer?.backgroundColor = NSColor.clear.cgColor
        open.showsDefaultHover = false
        open.setAccessibilityLabel("New message")
        open.setAccessibilityIdentifier("new-message")
        plus.image = NSImage(systemSymbolName: "plus", accessibilityDescription: nil)?
            .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 13, weight: .medium))
        plus.imageScaling = .scaleNone
        [plus, label].forEach { $0.setAccessibilityElement(false) }
        [open, plus, label].forEach { addSubview($0) }
        updateHover()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func applyTheme() { super.applyTheme(); updateHover() }
    override func layout() {
        super.layout()
        open.frame = bounds
        let side = NativeDirectRow.avatarSide
        plus.frame = NSRect(x: NativeDirectRow.avatarX, y: ((bounds.height - side) / 2).rounded(), width: side, height: side)
        let height = ceil(label.cell?.cellSize.height ?? 18)
        label.frame = NSRect(x: NativeDirectRow.nameX, y: ((bounds.height - height) / 2).rounded(),
                             width: max(0, bounds.width - NativeDirectRow.nameX - 6), height: height)
    }
    override func hitTest(_ point: NSPoint) -> NSView? { super.hitTest(point) == nil ? nil : open }
    override func hoverChanged() { updateHover() }
    private func updateHover() {
        layer?.backgroundColor = (isHovered ? NativeStyle.hoverWash : .clear).cgColor
        let color = isHovered ? NativeStyle.text : NativeStyle.muted
        plus.contentTintColor = color; label.textColor = color
    }
}

/// A utility icon tile pinned to the bottom of the 60pt Space Rail
/// (Notifications and team-only Feedback), with its corner unread/waiting badge.
private final class NativeRailUtilityButton: NativeView {
    static let height: CGFloat = 44
    private static let side: CGFloat = 40
    private let open: NativeButton
    private let tile = NativeView(NativeStyle.surface)
    private let ring = CALayer()
    private let iconView = NSImageView()
    private let count = NativeStyle.label("", size: 10, bold: true)
    private var isSelected = false
    private var isMutedBadge = false
    private var hovered = false
    private var focused = false
    private var symbolName: String

    init(symbol: String, label: String, identifier: String, action: @escaping () -> Void) {
        symbolName = symbol
        open = NativeButton("", action: action)
        super.init()
        open.showsDefaultHover = false
        open.focusRingType = .none
        open.layer?.backgroundColor = NSColor.clear.cgColor
        open.setAccessibilityIdentifier(identifier)
        open.setAccessibilityLabel(label)
        open.toolTip = label
        open.hoverChanged = { [weak self] hovering in self?.hovered = hovering; self?.refreshAppearance() }
        open.focusChanged = { [weak self] focused in self?.focused = focused; self?.refreshAppearance() }
        layer?.addSublayer(ring)
        ring.backgroundColor = NSColor.clear.cgColor
        ring.cornerRadius = 15.5
        ring.cornerCurve = .continuous
        ring.borderWidth = 0
        ring.isHidden = true
        tile.layer?.cornerRadius = NativeRailFace.corner
        tile.layer?.cornerCurve = .continuous
        iconView.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)?
            .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 15, weight: .medium))
        iconView.contentTintColor = NativeStyle.muted
        iconView.imageScaling = .scaleNone
        count.alignment = .center
        count.wantsLayer = true
        count.layer?.cornerRadius = 8
        count.layer?.borderWidth = 1.5
        count.layer?.borderColor = NativeStyle.blackout.cgColor
        count.layer?.masksToBounds = true
        [tile, iconView, count].forEach { $0.setAccessibilityElement(false) }
        addSubview(open)
        addSubview(tile)
        tile.addSubview(iconView)
        addSubview(count)
        refreshAppearance()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func applyTheme() {
        super.applyTheme()
        count.layer?.borderColor = NativeStyle.blackout.cgColor
        refreshAppearance()
    }

    func update(symbol: String, label: String, badge: Int, mutedBadge: Bool, selected: Bool, value: String, toolTip: String) {
        if symbolName != symbol {
            symbolName = symbol
            iconView.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)?
                .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 15, weight: .medium))
        }
        isSelected = selected
        isMutedBadge = mutedBadge
        open.setAccessibilityLabel(label)
        open.setAccessibilityValue(value)
        open.toolTip = toolTip
        count.stringValue = badge > 0 ? (badge > 99 ? "99+" : String(badge)) : ""
        count.isHidden = badge == 0
        refreshAppearance()
        needsLayout = true
    }

    private func refreshAppearance() {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        if focused {
            ring.isHidden = false
            ring.borderWidth = 2
            ring.borderColor = NativeStyle.accentBright.cgColor
        } else if hovered && !isSelected {
            ring.isHidden = false
            ring.borderWidth = 1.5
            ring.borderColor = NativeStyle.text.withAlphaComponent(0.26).cgColor
        } else {
            ring.isHidden = true
            ring.borderWidth = 0
        }
        tile.layer?.backgroundColor = (isSelected ? NativeStyle.accent.withAlphaComponent(0.22)
            : hovered ? NativeStyle.raised : NativeStyle.surface).cgColor
        iconView.contentTintColor = (isSelected || hovered) ? NativeStyle.text : NativeStyle.muted
        count.textColor = isMutedBadge ? NativeStyle.text : NativeStyle.onAction
        count.layer?.backgroundColor = (isMutedBadge ? NativeStyle.raised : NativeStyle.accent).cgColor
        CATransaction.commit()
    }

    override func layout() {
        super.layout()
        open.frame = bounds
        let side = Self.side
        let x = ((bounds.width - side) / 2).rounded()
        let y = ((bounds.height - side) / 2).rounded()
        tile.frame = NSRect(x: x, y: y, width: side, height: side)
        iconView.frame = tile.bounds
        CATransaction.begin(); CATransaction.setDisableActions(true)
        ring.frame = tile.frame.insetBy(dx: -3, dy: -3)
        CATransaction.commit()
        let width: CGFloat = count.stringValue.isEmpty ? 0 : max(18, ceil(count.cell?.cellSize.width ?? 0) + 8)
        let badgeX = min(bounds.width - width - 2, x + side - width + 3)
        count.frame = NSRect(x: max(0, badgeX), y: max(0, y - 2), width: width, height: 16)
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        guard super.hitTest(point) != nil else { return nil }
        return open
    }
}

/// A channel or DM keeps its own options separate from opening the conversation.
final class NavigationRow: NativeView {
    let open: NativeButton
    let options = NativeButton.icon("Options", symbol: "ellipsis") {}
    let detail = NativeStyle.label("", size: 10)
    /// Room left of the options for a control its container draws over the
    /// row, such as a quiet channel's headphones or an active call's timer.
    var trailingReserve: CGFloat = 0 { didSet { if trailingReserve != oldValue { needsLayout = true } } }
    /// Inside an active call card, the card surface carries selection and a live dot leads the row.
    var inCallCard = false { didSet { if inCallCard != oldValue { updateHover(); needsLayout = true } } }
    private let bell = NSImageView()
    private var selected = false
    var openMenu: (() -> Void)?

    init(_ name: String, symbol: String, selected: Bool, unread: Bool, muted: Bool, open action: @escaping () -> Void) {
        open = NativeButton(name + (unread ? "  •" : ""), action: action)
        super.init(selected && !SpaceGlowView.available ? NativeStyle.accent.withAlphaComponent(0.16) : .clear)
        tracksHover = true
        layer?.cornerRadius = CaperTheme.Radius.control
        open.imagePosition = .imageLeft
        open.alignment = .left
        open.layer?.backgroundColor = NSColor.clear.cgColor
        open.showsDefaultHover = false
        bell.image = NSImage(systemSymbolName: "bell.slash", accessibilityDescription: nil)
        bell.contentTintColor = NativeStyle.muted
        bell.setAccessibilityElement(false)
        detail.textColor = NativeStyle.muted
        detail.setAccessibilityElement(false)
        options.target = self; options.action = #selector(showMenu)
        addSubview(open); addSubview(bell); addSubview(detail); addSubview(options)
        update(name, symbol: symbol, selected: selected, unread: unread, muted: muted)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func applyTheme() {
        super.applyTheme()
        updateHover()
    }
    @objc private func showMenu() { openMenu?() }
    func update(_ name: String, symbol: String, selected: Bool, unread: Bool, muted: Bool) {
        self.selected = selected
        open.showsHandCursor = !selected
        open.title = name + (unread ? "  •" : "")
        open.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
        open.font = NativeStyle.font(13, bold: unread || inCallCard)
        open.contentTintColor = selected || unread || inCallCard ? NativeStyle.text : NativeStyle.muted
        open.setAccessibilityLabel(name)
        open.setAccessibilityValue([selected ? "Selected" : "", unread ? "Unread activity" : "", muted ? "Muted" : ""].filter { !$0.isEmpty }.joined(separator: ", "))
        bell.isHidden = !muted
        updateHover()
        needsLayout = true
    }
    override func layout() {
        super.layout()
        let detailSize = detail.stringValue.isEmpty ? .zero : detail.cell?.cellSize ?? .zero
        let detailWidth = ceil(detailSize.width)
        // The tag ends 8 points before the options, clear of their hover wash.
        let trailing = bounds.width - 28 - (detailWidth > 0 ? 8 : 6) - trailingReserve - detailWidth
        let leading: CGFloat = inCallCard ? 20 : 6
        open.frame = NSRect(x: leading, y: 0, width: max(0, trailing - leading - (bell.isHidden ? 0 : 20)), height: bounds.height)
        bell.frame = NSRect(x: trailing - 14, y: (bounds.height - 14) / 2, width: 14, height: 14)
        // Centered on its own line height, level with the name and the options;
        // a taller fixed frame drew the text high.
        let detailHeight = ceil(detailSize.height)
        detail.frame = NSRect(x: trailing, y: ((bounds.height - detailHeight) / 2).rounded(), width: detailWidth, height: detailHeight)
        // Under the section heading's own options, so they line up down the list.
        options.frame = NSRect(x: bounds.width - 28, y: 0, width: 28, height: bounds.height)
    }
    override func hoverChanged() { updateHover() }
    private func updateHover() {
        if inCallCard {
            layer?.backgroundColor = NSColor.clear.cgColor
            return
        }
        layer?.backgroundColor = ((selected && !SpaceGlowView.available) ? NativeStyle.accent.withAlphaComponent(0.16) : isHovered ? NativeStyle.hoverWash : .clear).cgColor
    }
}

/// One report: opening visits its conversation; Archive (or Restore) is its
/// own focus stop, as on web, and also the row's context menu.
private final class NativeFeedbackRow: NativeView {
    var open: (() -> Void)?
    var archive: (() -> Void)?
    private lazy var button = NativeButton("") { [weak self] in self?.open?() }
    private lazy var archiveButton = NativeButton.icon("Archive", symbol: "archivebox") { [weak self] in self?.archive?() }
    private let avatar = NativeAvatar()
    private let name = NativeStyle.label("", size: 13, bold: true)
    private let status = NativeStyle.label("", size: 10, bold: true)
    private let detail = NativeStyle.label("", size: 11)
    private var selected = false

    init() {
        super.init()
        tracksHover = true
        layer?.cornerRadius = CaperTheme.Radius.control
        button.layer?.backgroundColor = NSColor.clear.cgColor
        // The row's own wash covers Archive too; the button's would stop short of it.
        button.showsDefaultHover = false
        [button, avatar, name, status, detail, archiveButton].forEach { addSubview($0) }
        [avatar, name, status, detail].forEach { $0.setAccessibilityElement(false) }
        name.lineBreakMode = .byTruncatingTail; detail.lineBreakMode = .byTruncatingTail
        detail.textColor = NativeStyle.muted
        archiveButton.contentTintColor = NativeStyle.muted
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private var archivedRow = false

    func update(_ report: FeedbackReport, archived: Bool, now: Date, selected: Bool) {
        self.selected = selected
        avatar.update(name: report.reporter.displayName, avatarId: report.reporter.avatarId, picture: report.reporter.avatarPicture)
        name.stringValue = report.reporter.displayName
        status.stringValue = archived ? "" : FeedbackInbox.status(report)
        status.textColor = report.answered ? NativeStyle.muted : NativeStyle.accent
        status.isHidden = archived
        detail.stringValue = "\(FeedbackInbox.location(report)) — \(FeedbackInbox.preview(report))"
        button.toolTip = "\(report.reporter.displayName) in \(FeedbackInbox.location(report))"
        button.setAccessibilityLabel(FeedbackInbox.accessibilityLabel(report, now: now, archived: archived))
        button.setAccessibilityValue(selected ? "Selected" : "")
        button.setAccessibilityIdentifier("feedback-report-\(report.id)")
        archivedRow = archived
        let label = archived ? FeedbackInbox.restore : FeedbackInbox.archiveLabel(report)
        archiveButton.image = NSImage(systemSymbolName: archived ? "tray.and.arrow.up" : "archivebox", accessibilityDescription: nil)
        archiveButton.setAccessibilityLabel(label)
        archiveButton.toolTip = archived ? FeedbackInbox.restore : "Archive"
        archiveButton.setAccessibilityIdentifier("feedback-archive-\(report.id)")
        updateHover(); needsLayout = true
    }
    override func layout() {
        super.layout()
        let end = bounds.width - 30
        button.frame = NSRect(x: 0, y: 0, width: max(0, end), height: bounds.height)
        avatar.frame = NSRect(x: 9, y: 6, width: 20, height: 20)
        let statusWidth = status.isHidden ? 0 : (status.cell?.cellSize.width ?? 0)
        name.frame = NSRect(x: 38, y: 4, width: max(0, end - 42 - statusWidth - 4), height: 18)
        status.frame = NSRect(x: end - statusWidth - 4, y: 6, width: statusWidth, height: 14)
        detail.frame = NSRect(x: 38, y: 22, width: max(0, end - 42), height: 16)
        archiveButton.frame = NSRect(x: bounds.width - 28, y: (bounds.height - 28) / 2, width: 28, height: 28)
    }
    override func rightMouseDown(with event: NSEvent) {
        let label = archiveButton.accessibilityLabel() ?? "Archive"
        CaperMenu.show([.action(label, symbol: archivedRow ? "tray.and.arrow.up" : "archivebox") { [weak self] in self?.archive?() }], at: convert(event.locationInWindow, from: nil), in: self)
    }
    override func hoverChanged() { updateHover() }
    private func updateHover() {
        layer?.backgroundColor = (selected ? NativeStyle.accent.withAlphaComponent(0.16) : isHovered ? NativeStyle.hoverWash : .clear).cgColor
    }
}

/// A rail tile, as on web: the space's icon over its initial, a lift and
/// brighter ring on hover, the unread dot in the rail margin, and the mention,
/// muted and voice badges. The selected space sits in the rail's SpaceGlowView
/// plate behind it; only where that can't draw does a thin accent ring mark it.
/// The NativeButton around it spans the rail, so the dot and badges stay inside its bounds.
@MainActor final class NativeRailFace: NativeView {
    enum Face { case space, invitation, symbol(String, NSColor) }
    enum Voice { case active, connected }
    static let side: CGFloat = 40
    /// Room above and below the face for its corner badges.
    static let inset: CGFloat = 5
    static var height: CGFloat { side + 2 * inset }
    static let corner: CGFloat = 13
    private let face: Face
    private let tile = NativeView(NativeStyle.surface)
    private let initial = NativeStyle.label("", size: 15, bold: true)
    private let icon = NativeAvatar(corner: 12)
    private let symbol = NSImageView()
    private let dash = CAShapeLayer()
    private let dot = CALayer()
    /// Offset outer ring around the tile: the keyboard focus ring, a subtle
    /// neutral halo on hover, or the selection where the glow can't draw.
    private let ring = CALayer()
    private let mentionBadge = NativeView(NativeStyle.accent)
    private let mentionText = NativeStyle.label("", size: 11, bold: true)
    private let mutedBadge = NSImageView()
    private let voiceBadge = NSImageView()
    /// The official Caper space's check seal, on the tile's bottom-left corner.
    private let officialBadge = NSImageView()
    private var selected: Bool?
    var hovered = false { didSet { refreshRing() } }
    var focused = false { didSet { refreshRing() } }

    init(_ face: Face) {
        self.face = face
        super.init()
        layer?.addSublayer(ring)
        addSubview(tile)
        [initial, icon, symbol].forEach { tile.addSubview($0) }
        [mutedBadge, voiceBadge, officialBadge, mentionBadge].forEach { addSubview($0) }
        mentionBadge.addSubview(mentionText)
        layer?.addSublayer(dot)
        tile.layer?.addSublayer(dash)
        tile.layer?.cornerRadius = Self.corner
        tile.layer?.cornerCurve = .continuous
        tile.layer?.shadowColor = NSColor.black.cgColor
        tile.layer?.shadowOffset = NSSize(width: 0, height: -4); tile.layer?.shadowRadius = 6; tile.layer?.shadowOpacity = 0
        ring.backgroundColor = NSColor.clear.cgColor
        ring.cornerRadius = 15.5
        ring.cornerCurve = .continuous
        ring.borderWidth = 0
        ring.isHidden = true
        // The icon covers the initial once it loads; until then the initial shows through.
        icon.layer?.backgroundColor = NSColor.clear.cgColor
        initial.alignment = .center; initial.textColor = NativeStyle.muted
        symbol.imageScaling = .scaleNone
        dash.fillColor = nil; dash.lineWidth = 1; dash.lineDashPattern = [4, 4]; dash.isHidden = true
        dot.backgroundColor = NativeStyle.text.cgColor; dot.cornerRadius = 2.5; dot.isHidden = true
        mentionBadge.layer?.cornerRadius = 9; mentionBadge.isHidden = true
        mentionBadge.layer?.borderWidth = 2; mentionBadge.layer?.borderColor = NativeStyle.blackout.cgColor
        mentionText.alignment = .center
        for (badge, name) in [(mutedBadge, "bell.slash.fill"), (voiceBadge, "speaker.wave.2.fill")] {
            badge.image = NSImage(systemSymbolName: name, accessibilityDescription: nil)?
                .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 8, weight: .bold))
            badge.contentTintColor = NativeStyle.text; badge.imageScaling = .scaleNone
            badge.wantsLayer = true; badge.layer?.backgroundColor = NativeStyle.blackout.cgColor
            badge.isHidden = true
        }
        officialBadge.image = NSImage(systemSymbolName: OfficialSpace.symbol, accessibilityDescription: nil)?
            .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 10, weight: .bold))
        officialBadge.contentTintColor = NativeStyle.accentBright; officialBadge.imageScaling = .scaleNone
        officialBadge.wantsLayer = true; officialBadge.layer?.backgroundColor = NativeStyle.blackout.cgColor
        officialBadge.isHidden = true
        switch face {
        case .space: break
        case .invitation:
            initial.textColor = NativeStyle.accentBright
            dash.strokeColor = NativeStyle.accentBright.cgColor; dash.isHidden = false
        case .symbol(let name, let color):
            symbol.image = NSImage(systemSymbolName: name, accessibilityDescription: nil)?
                .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 16, weight: .semibold))
            symbol.contentTintColor = color
            dash.strokeColor = NativeStyle.border.cgColor; dash.isHidden = false
        }
        // The button around the face is the accessible, clickable element.
        [self, tile, initial, icon, symbol, mutedBadge, voiceBadge, officialBadge, mentionBadge, mentionText].forEach { $0.setAccessibilityElement(false) }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func applyTheme() {
        super.applyTheme()
        dot.backgroundColor = NativeStyle.text.cgColor
        mentionBadge.layer?.borderColor = NativeStyle.blackout.cgColor
        mutedBadge.layer?.backgroundColor = NativeStyle.blackout.cgColor
        officialBadge.layer?.backgroundColor = NativeStyle.blackout.cgColor
        officialBadge.contentTintColor = NativeStyle.accentBright
        refreshRing()
    }

    static func button(_ label: String, face: Face, hover: ((Bool) -> Void)? = nil, action: @escaping () -> Void) -> NativeButton {
        let button = NativeButton("", action: action)
        button.showsDefaultHover = false
        let view = NativeRailFace(face)
        view.autoresizingMask = [.width, .height]
        button.addSubview(view)
        button.layer?.backgroundColor = NSColor.clear.cgColor
        button.focusRingType = .none
        button.setAccessibilityLabel(label); button.toolTip = label
        button.hoverChanged = { [weak view] hovering in view?.hovered = hovering; hover?(hovering) }
        button.focusChanged = { [weak view] focused in view?.focused = focused }
        return button
    }
    static func of(_ button: NSButton) -> NativeRailFace? { button.subviews.lazy.compactMap { $0 as? NativeRailFace }.first }

    func update(name: String, picture: CaperPicture?, selected: Bool = false, unread: Bool = false,
                mentions: Int = 0, muted: Bool = false, voice: Voice? = nil, official: Bool = false) {
        officialBadge.isHidden = !official
        initial.stringValue = String(name.prefix(1)).uppercased()
        icon.isHidden = picture == nil
        // No initial of its own: the tile's larger initial shows until the icon loads.
        icon.update(name: "", avatarId: nil, picture: picture)
        // A muted space's initial or icon steps back; its badges don't.
        initial.alphaValue = muted ? 0.5 : 1; icon.alphaValue = muted ? 0.5 : 1
        mutedBadge.isHidden = !muted
        voiceBadge.isHidden = voice == nil
        voiceBadge.layer?.backgroundColor = (voice == .connected ? NativeStyle.voiceSessionGreen : NativeStyle.blackout).cgColor
        mentionBadge.isHidden = mentions == 0
        mentionText.stringValue = mentions > 99 ? "99+" : "\(mentions)"
        let motion = window != nil && !CaperAccessibility.reduceMotion
        CATransaction.begin(); CATransaction.setDisableActions(true)
        if unread, dot.isHidden, motion {
            // New messages arrive: the dot fades in beside the tile.
            let fade = CABasicAnimation(keyPath: "opacity")
            fade.fromValue = 0; fade.toValue = 1; fade.duration = 0.2
            fade.timingFunction = CAMediaTimingFunction(name: .easeOut)
            dot.add(fade, forKey: "arrive")
        }
        dot.isHidden = !unread
        CATransaction.commit()
        self.selected = selected
        refreshRing()
        needsLayout = true
    }

    private func refreshRing() {
        guard let layer = tile.layer else { return }
        let selected = self.selected == true
        let isSpace: Bool
        if case .space = face { isSpace = true } else { isSpace = false }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        layer.borderWidth = 0
        if focused {
            ring.isHidden = false
            ring.borderWidth = 2
            ring.borderColor = NativeStyle.accentBright.cgColor
        } else if selected && !SpaceGlowView.available {
            ring.isHidden = false
            ring.borderWidth = 1.5
            ring.borderColor = NativeStyle.accentBright.cgColor
        } else if hovered && isSpace && !selected {
            ring.isHidden = false
            ring.borderWidth = 1.5
            ring.borderColor = NativeStyle.text.withAlphaComponent(0.26).cgColor
        } else {
            ring.isHidden = true
            ring.borderWidth = 0
        }
        layer.shadowOpacity = (selected || (hovered && isSpace)) ? 0.26 : 0
        // Every space tile lifts subtly on hover or selection, matching web.
        layer.backgroundColor = ((hovered || selected) ? NativeStyle.raised : NativeStyle.surface).cgColor
        if isSpace { initial.textColor = selected || hovered ? NativeStyle.text : NativeStyle.muted }
        if case .symbol = face { dash.strokeColor = (hovered ? NativeStyle.muted : NativeStyle.border).cgColor }
        CATransaction.commit()
    }

    override func layout() {
        super.layout()
        let side = Self.side, x = ((bounds.width - side) / 2).rounded(), y = Self.inset
        tile.frame = NSRect(x: x, y: y, width: side, height: side)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        ring.frame = tile.frame.insetBy(dx: -3.0, dy: -3.0)
        tile.layer?.shadowPath = CGPath(roundedRect: tile.bounds, cornerWidth: Self.corner, cornerHeight: Self.corner, transform: nil)
        dash.frame = tile.bounds
        dash.path = CGPath(roundedRect: tile.bounds.insetBy(dx: 0.5, dy: 0.5), cornerWidth: 12.5, cornerHeight: 12.5, transform: nil)
        dot.frame = NSRect(x: 1, y: y + side / 2 - 2.5, width: 5, height: 5)
        mutedBadge.layer?.cornerRadius = 8; voiceBadge.layer?.cornerRadius = 9; officialBadge.layer?.cornerRadius = 8.5
        CATransaction.commit()
        initial.frame = NSRect(x: 0, y: (side - 20) / 2, width: side, height: 20)
        icon.frame = tile.bounds
        symbol.frame = tile.bounds
        mutedBadge.frame = NSRect(x: x - 4, y: y - 4, width: 16, height: 16)
        voiceBadge.frame = NSRect(x: x + side - 15, y: y - 3, width: 18, height: 18)
        officialBadge.frame = NSRect(x: x - 4, y: y + side - 13, width: 17, height: 17)
        let width = max(18, mentionText.intrinsicContentSize.width + 8)
        mentionBadge.frame = NSRect(x: x + side - width + 3, y: y + side - 15, width: width, height: 18)
        mentionText.frame = NSRect(x: 0, y: 2, width: width, height: 14)
    }
}

/// Soft vertical fade above the pinned rail footer so scrolling tiles dissolve
/// cleanly before meeting the Notifications divider. Passes clicks and scrolling through.
@MainActor private final class NativeRailBottomFade: NSView {
    private let gradient = CAGradientLayer()

    override init(frame: NSRect) {
        super.init(frame: frame)
        // Unflipped: (0.5, 1) is top and (0.5, 0) is bottom.
        gradient.startPoint = CGPoint(x: 0.5, y: 1)
        gradient.endPoint = CGPoint(x: 0.5, y: 0)
        layer = gradient
        wantsLayer = true
        setAccessibilityElement(false)
        applyTheme()
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleThemeDidChange),
            name: CaperThemeStore.didChangeNotification,
            object: nil
        )
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    isolated deinit { NotificationCenter.default.removeObserver(self) }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    @objc private func handleThemeDidChange() { applyTheme() }

    private func applyTheme() {
        gradient.colors = [
            NativeStyle.blackout.withAlphaComponent(0).cgColor,
            NativeStyle.blackout.cgColor,
        ]
    }
}

/// Non-interactive presence dot view so AppKit composites it reliably above the
/// account avatar and button without blocking clicks.
private final class NativePresenceDotView: NSView {
    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}
