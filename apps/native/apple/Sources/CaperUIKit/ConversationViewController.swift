import CaperCore
import SwiftUI
import UIKit

/// The open channel: header, timeline and composer. The timeline is a
/// UICollectionView with a diffable data source and self-sizing cells, so only
/// realized rows are measured; the rest keep estimates until scrolled to.
final class ConversationViewController: UIViewController, UICollectionViewDelegate {
    enum Item: Hashable {
        case edge
        case day(String)
        case row(String)
        /// "N blocked messages — Show", keyed by the run's first message.
        case blocked(String)
        /// "New messages", above the first unread message.
        case newMessages
        /// "Load newer messages", after the last row of a detached window.
        case newer

        var rowID: String? { if case let .row(id) = self { return id } else { return nil } }
        var isRow: Bool { rowID != nil }
    }

    private let model: AppModel
    /// The last session's conversation, shown until the live one is ready.
    var cached: StartupSnapshot? { didSet { if isViewLoaded { renderHeader(); render() } } }
    var browse: (() -> Void)?
    /// Slid aside for Browse on a phone, where the empty Caper is off screen: it holds still.
    var covered = false {
        didSet {
            guard covered != oldValue, isViewLoaded else { return }
            emptyCaper.isActive = !emptyCaper.isHidden && !covered
        }
    }
    /// Whether a swipe right may open Browse: not over Members or a sheet.
    var allowsBrowseSwipe: Bool { !members.isOpen && !presentations.presenting && presentedViewController == nil }

    private let header = UIView()
    private let channelTitle = UIKitStyle.label(size: 14, weight: .bold)
    /// A DM's peer, beside the name, as SwiftUI's header.
    private let peerAvatar = AvatarView(side: 28)
    /// A group DM's two faces, drawn over `peerAvatar`'s place.
    private let groupAvatar = UIKitGroupAvatar(side: 28, ring: UIKitStyle.conversation)
    private var titleAfterBack: NSLayoutConstraint!
    private var titleAfterAvatar: NSLayoutConstraint!
    private let subtitle = UIKitStyle.label(size: 11, color: UIKitStyle.muted)
    private lazy var back = IconButton(icon: "arrow-left", label: "Back to Browse", size: 20) { [weak self] in self?.browse?() }
    /// In place of an empty timeline: loading, a failed first load with Try
    /// again, or "No messages yet." with an interactive Squishy Caper.
    private lazy var emptyCaper: UIKitSquishyCaperView = {
        let view = UIKitSquishyCaperView()
        view.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            view.widthAnchor.constraint(equalToConstant: 140),
            view.heightAnchor.constraint(equalToConstant: 140),
        ])
        view.isActive = false
        view.isHidden = true
        view.onReportSquishes = { [weak model] squishes, flings in
            model?.reportSquishes(squishes: squishes, flings: flings)
        }
        return view
    }()
    private var shownEmptyCaperKey: String?
    private let status = UIKitStyle.label(size: 12, color: UIKitStyle.muted)
    private let statusTitle = UIKitStyle.label(size: 14, weight: .medium)
    private lazy var tryAgain: CaperButton = {
        let button = CaperButton("Try again", kind: .secondary, size: 13) { [weak self] in
            guard let chat = self?.model.chat else { return }
            Task { await chat.retryLoad() }
        }
        button.accessibilityIdentifier = "chat-try-again"
        return button
    }()
    private lazy var invitePeople: CaperButton = {
        let button = CaperButton("Invite people", kind: .primary, size: 13) { [weak self] in
            guard let self, let spaceID = self.model.detail?.space.id else { return }
            self.present(
                UIKitHosting.workspaceDialog(model: self.model, .invitePeople(spaceID: spaceID, channelID: self.model.chat.channelID)),
                animated: false
            )
        }
        button.accessibilityIdentifier = "chat-empty-invite"
        return button
    }()
    private lazy var statusStack = UIStackView(arrangedSubviews: [emptyCaper, statusTitle, status, tryAgain, invitePeople])
    private let skeleton = MessageSkeletonView(rows: 5, label: "Loading messages")
    private let typing = TypingIndicatorView()
    private let composer = ComposerView()
    /// Under the typing row and composer, which float over the timeline's end.
    private let backdrop = ComposerBackdropView()
    /// Under the typing row while someone types, so messages pass behind its label.
    private let typingBackdrop = TypingBackdropView()
    /// While the attach drawer is docked, the message box sits on its edge
    /// (`ComposerView.drawerMoved`): the keyboard guide doesn't follow it as it resizes.
    private lazy var drawerEdge = composer.bottomAnchor.constraint(equalTo: view.bottomAnchor).withPriority(.required - 1)
    private lazy var composerPreview = UIKitNativeComposerPreview(chat: model.chat)
    private lazy var composerAccessories = UIKitNativeComposerAccessories(chat: model.chat, present: presentHosted)
    private lazy var members = MembersPanel(model: model)
    /// SwiftUI's phone layout, or the wide one beside Browse.
    private var narrow = true
    /// The wide layout has room to tile the member list beside the conversation.
    private var membersTiled = false
    private var membersMaximum: CGFloat = 220
    /// Shown or hidden by the reader; until then a tiled list shows and others don't.
    private var membersPreference: Bool?
    private var membersWidth = WideLayout.stored(WideLayout.membersKey, default: WideLayout.defaultMembers)
    private var membersDrag: (start: CGFloat, width: CGFloat)?
    /// Content stops here: the safe area, or the tiled member list's edge.
    private let content = UILayoutGuide()
    private var contentTrailing: NSLayoutConstraint!
    private var membersTop: NSLayoutConstraint!
    private var membersUnderHeader: NSLayoutConstraint!
    private var timelineUnderStrip: NSLayoutConstraint!
    private var timelineUnderHeader: NSLayoutConstraint!
    private lazy var fileDrop = UIKitFileDrop(model: model)
    private var lastFocusRevision = 0
    private var capabilitiesKey: String?
    private var collection: UICollectionView!
    private var dataSource: UICollectionViewDiffableDataSource<Int, Item>!

    private var rows: [String: MessageRowState] = [:]
    private var days: [String: String] = [:]
    private var blockedRuns: [String: BlockedRunState] = [:]
    /// Blocked messages the reader chose to show, in memory only.
    private var revealedBlocked: Set<String> = []
    private var edge: TimelineEdge?
    private var lastEdge: TimelineEdge?
    private var lastNewerLoading = false
    /// The conversation whose rows are shown, and whether it is the live one.
    private var shownKey: String?
    /// The conversation whose whole loaded page is shown, not just its first window.
    private var completeKey: String?
    private static let firstWindow = 16
    private var live = false
    private var followingTail = true
    private var viewportAdjuster = TimelineViewportAdjuster()
    private var arriving: Set<String> = []
    private var tailScrollAnimator: UIViewPropertyAnimator?
    private var contentSizeObservation: NSKeyValueObservation?
    private let timelineObserver = ModelObserver()
    private let typingObserver = ModelObserver()
    private let headerObserver = ModelObserver()
    private let composerObserver = ModelObserver()
    /// "You’re viewing older messages", centered just above the composer while
    /// the reader is up in a live history (counting other people's new
    /// messages), or always in a window detached from the live end.
    private lazy var jump = JumpToLatestToast(identifier: "jump-to-latest") { [weak self] in self?.jumpToLatest() }
    /// Web's "3 unread messages" over the timeline's top (`UnreadBanner`).
    private lazy var unreadBanner = UnreadBannerView(
        jump: { [weak self] in self?.jumpToUnread() },
        read: { [weak self] in self?.markUnreadRead() })
    /// The divider's message and its index among the shown messages (nil
    /// while not loaded), and how many messages show.
    private var unreadDivider: (id: String, index: Int?)?
    private var shownMessageCount = 0
    /// The banner the reader dismissed in the shown conversation.
    private var unreadDismissed: String?
    /// The messages shown last, to count arrivals at the live end.
    private var shownMessageIDs: Set<String> = []

    init(model: AppModel) {
        self.model = model
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewDidLoad() {
        super.viewDidLoad()
        NotificationCenter.default.addObserver(self, selector: #selector(returnFocusToComposer), name: CaperFocus.presentationClosed, object: nil)
        view.backgroundColor = UIKitStyle.conversation
        view.addLayoutGuide(content)
        // The tiled member list's width comes off the safe area's trailing edge.
        contentTrailing = content.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor)
        NSLayoutConstraint.activate([
            content.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor),
            content.topAnchor.constraint(equalTo: view.topAnchor),
            content.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            contentTrailing,
        ])
        buildHeader()
        buildTimeline()
        buildComposer()
        view.addSubview(members)
        membersUnderHeader = members.topAnchor.constraint(equalTo: header.bottomAnchor)
        membersTop = members.topAnchor.constraint(equalTo: header.topAnchor)
        membersLeading = members.leadingAnchor.constraint(equalTo: view.leadingAnchor)
        membersTrailing = members.trailingAnchor.constraint(equalTo: view.trailingAnchor)
        membersSideTrailing = members.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor)
        membersSideWidth = members.widthAnchor.constraint(equalToConstant: WideLayout.defaultMembers)
        // The reader's own Close, tap outside or swipe; not a layout change.
        members.closed = { [weak self] in self?.membersPreference = false; self?.applyMembers(); self?.returnFocusToComposer() }
        members.searchClosed = { [weak self] in if self?.members.side == true { self?.returnFocusToComposer() } }
        // Rows open profiles in the overlay and in the wide layout's side panel.
        members.openProfile = { [weak self] member in
            guard let self else { return }
            self.present(UIKitHosting.profileCard(model: self.model, member: member) { [weak self] target in
                self?.presentations.block = target
            }, animated: !UIKitStyle.reduceMotion)
        }
        members.handle.dragged = { [weak self] travel in
            guard let self else { return }
            guard let travel else {
                if let drag = self.membersDrag { self.saveMembers(drag.width) }
                self.membersDrag = nil
                return
            }
            let start = self.membersDrag?.start ?? self.shownMembersWidth
            // The handle is on the list's leading edge: dragging left widens it.
            self.membersDrag = (start, min(self.membersMaximum, max(220, (start - travel).rounded())))
            self.applyMembers()
        }
        members.handle.reset = { [weak self] in self?.saveMembers(WideLayout.defaultMembers) }
        members.handle.step = { [weak self] direction in
            guard let self else { return }
            self.saveMembers(self.shownMembersWidth + 10 * direction)
        }
        NSLayoutConstraint.activate([
            membersUnderHeader, membersLeading, membersTrailing,
            members.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])
        // A swipe left on the timeline brings Members in under the finger, as SwiftUI's MembersSwipe.
        let membersSwipe = DirectionalSwipe(direction: -1)
        membersSwipe.allowed = { [weak self] in
            guard let self else { return false }
            return self.narrow && self.membersAvailable && !self.members.isOpen && !self.presentations.presenting
        }
        // The keyboard stays up while the finger drags, and goes only once Members opens.
        membersSwipe.moved = { [weak self] in self?.members.follow($0) }
        membersSwipe.ended = { [weak self] lift in
            guard let self, self.members.release(lift) else { return }
            self.membersPreference = true
            self.view.endEditing(true)
        }
        collection.addGestureRecognizer(membersSwipe)
        // Files dragged onto the conversation stage for its composer.
        view.addInteraction(fileDrop.interaction)
        lastFocusRevision = model.chat.focusRevision
        timelineObserver.start { [weak self] in self?.render() }
        // The header (connection, voice and member counts) observes on its own,
        // so presence and reconnect flicker never rebuild the timeline's rows.
        headerObserver.start { [weak self] in self?.renderHeader() }
        // Its own observation: a typing event never rebuilds the timeline's rows.
        typingObserver.start { [weak self] in
            guard let self else { return }
            let typing = self.isLive ? self.model.chat.typingIndicator : TypingIndicator(names: [], status: nil)
            self.typing.show(typing.label, emojis: typing.emojis)
            self.typingBackdrop.show(!typing.isEmpty)
        }
        registerForTraitChanges([UITraitPreferredContentSizeCategory.self]) { (self: Self, _) in
            // Message text is sized from the reader's text size; re-render every row.
            self.remeasureRows()
        }
        composerObserver.start { [weak self] in self?.renderComposer() }
        // Nothing is presented before the first frame, so its SwiftUI graph waits.
        CADisplayLink(target: FirstFrame { [weak self] in
            DispatchQueue.main.async { self?.addPresentationHost() }
        }, selector: #selector(FirstFrame.tick)).add(to: .main, forMode: .common)
    }

    /// The native owner serializes message sheets and their follow-up actions.
    private func addPresentationHost() {
        let host = UIKitNativePresentations(state: presentations, model: model)
        host.view.backgroundColor = .clear
        host.view.isUserInteractionEnabled = false
        host.view.translatesAutoresizingMaskIntoConstraints = false
        addChild(host)
        view.insertSubview(host.view, at: 0)
        NSLayoutConstraint.activate([
            host.view.widthAnchor.constraint(equalToConstant: 1), host.view.heightAnchor.constraint(equalToConstant: 1),
            host.view.topAnchor.constraint(equalTo: view.topAnchor), host.view.leadingAnchor.constraint(equalTo: view.leadingAnchor),
        ])
        host.didMove(toParent: self)
    }

    // MARK: Layout

    private func buildHeader() {
        header.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(header)
        back.tintColor = UIKitStyle.muted
        back.accessibilityIdentifier = "back-to-browse"

        // Phones: the name is the conversation's menu, as in Slack, holding Pins
        // and Members. It fills the header's width.
        chevron.tintColor = UIKitStyle.muted
        chevron.contentMode = .center
        chevron.setContentHuggingPriority(.required, for: .horizontal)
        channelTitle.lineBreakMode = .byTruncatingTail
        channelTitle.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let titleRow = UIStackView(arrangedSubviews: [channelTitle, chevron])
        titleRow.spacing = 4
        titleRow.alignment = .center
        let titles = UIStackView(arrangedSubviews: [titleRow, subtitle])
        titles.axis = .vertical
        titles.alignment = .leading
        titles.spacing = 1
        titles.isUserInteractionEnabled = false
        titles.translatesAutoresizingMaskIntoConstraints = false
        titleMenu.translatesAutoresizingMaskIntoConstraints = false
        titleMenu.showsMenuAsPrimaryAction = true
        titleMenu.accessibilityIdentifier = "channel-title-menu"
        titleMenu.addSubview(titles)
        titleMenu.menu = UIMenu(children: [UIDeferredMenuElement.uncached { [weak self] completion in
            guard let self else { completion([]); return }
            completion(self.narrow ? self.titleMenuItems() : self.peerMenuItems())
        }])
        connection.setContentHuggingPriority(.required, for: .horizontal)
        connection.setContentCompressionResistancePriority(.required, for: .horizontal)
        connection.accessibilityIdentifier = "chat-connection-status"
        connection.isHidden = true
        let rule = UIView()
        rule.backgroundColor = UIKitStyle.border
        rule.translatesAutoresizingMaskIntoConstraints = false
        // Wide layouts: Pins, Members, a DM's options and a visit's Close, as SwiftUI's header.
        headerActions.spacing = 4
        headerActions.alignment = .center
        headerActions.translatesAutoresizingMaskIntoConstraints = false
        headerActions.setContentHuggingPriority(.required, for: .horizontal)
        headerActions.setContentCompressionResistancePriority(.required, for: .horizontal)
        headerSearch.accessibilityIdentifier = "channel-search"
        headerPins.accessibilityIdentifier = "channel-pins"
        headerOptions.setImage(UIKitStyle.icon("ellipsis")?.resized(to: 20), for: .normal)
        headerOptions.accessibilityLabel = "Conversation options"
        headerOptions.accessibilityIdentifier = "dm-options"
        headerOptions.showsMenuAsPrimaryAction = true
        headerOptions.menu = UIMenu(children: [UIDeferredMenuElement.uncached { [weak self] completion in
            completion(self?.peerMenuItems() ?? [])
        }])
        headerOptions.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([headerOptions.widthAnchor.constraint(equalToConstant: 44), headerOptions.heightAnchor.constraint(equalToConstant: 44)])
        headerClose.accessibilityIdentifier = "feedback-visit-close"
        headerCall.accessibilityIdentifier = "dm-call"
        headerCall.addAction(UIAction { [weak self] _ in
            guard let model = self?.model, let channel = model.directCallChannel else { return }
            model.prepareVoiceJoin(channel: channel)
        }, for: .touchDown)
        [headerSearch, headerCall, headerPins, headerMembers, headerOptions, headerClose].forEach {
            $0.tintColor = UIKitStyle.muted
            headerActions.addArrangedSubview($0)
        }
        headerActions.isHidden = true
        headerActions.arrangedSubviews.forEach { $0.isHidden = true }
        [back, peerAvatar, groupAvatar, titleMenu, connection, headerActions, rule].forEach(header.addSubview)
        peerAvatar.isHidden = true
        peerAvatar.accessibilityElementsHidden = true
        groupAvatar.isHidden = true
        NSLayoutConstraint.activate([groupAvatar.centerXAnchor.constraint(equalTo: peerAvatar.centerXAnchor),
                                     groupAvatar.centerYAnchor.constraint(equalTo: peerAvatar.centerYAnchor)])
        avatarNarrow = peerAvatar.leadingAnchor.constraint(equalTo: back.trailingAnchor, constant: 5)
        titleAfterBack = titleMenu.leadingAnchor.constraint(equalTo: back.trailingAnchor, constant: 5)
        titleAfterAvatar = titleMenu.leadingAnchor.constraint(equalTo: peerAvatar.trailingAnchor, constant: 1)
        // The conversation's name for VoiceOver's heading rotor, beside its menu, as on web.
        heading.accessibilityTraits = .header
        heading.accessibilityIdentifier = "selected-channel-name"
        // Phones until the first wide layout (layoutHeader); the wide actions stay out.
        header.accessibilityElements = [back, heading, titleMenu, connection, headerSearch, headerCall]
        titleWide = titleMenu.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 12)
        avatarWide = peerAvatar.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 18)
        NSLayoutConstraint.activate([
            header.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            header.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            header.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            header.heightAnchor.constraint(equalToConstant: 50),
            back.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 13),
            back.centerYAnchor.constraint(equalTo: header.centerYAnchor),
            titleAfterBack,
            avatarNarrow,
            peerAvatar.centerYAnchor.constraint(equalTo: header.centerYAnchor),
            titleMenu.topAnchor.constraint(equalTo: header.topAnchor, constant: 3),
            titleMenu.bottomAnchor.constraint(equalTo: header.bottomAnchor, constant: -3),
            titles.leadingAnchor.constraint(equalTo: titleMenu.leadingAnchor, constant: 6),
            titles.trailingAnchor.constraint(lessThanOrEqualTo: titleMenu.trailingAnchor, constant: -6),
            titles.centerYAnchor.constraint(equalTo: titleMenu.centerYAnchor),
            connection.leadingAnchor.constraint(equalTo: titleMenu.trailingAnchor, constant: 5),
            connection.trailingAnchor.constraint(equalTo: headerActions.leadingAnchor, constant: -5),
            headerActions.trailingAnchor.constraint(equalTo: content.trailingAnchor, constant: -10),
            // A stack with every item hidden has no size of its own; it must not take the title's room.
            headerActions.widthAnchor.constraint(equalToConstant: 0).withPriority(.defaultHigh),
            headerActions.centerYAnchor.constraint(equalTo: header.centerYAnchor),
            connection.centerYAnchor.constraint(equalTo: header.centerYAnchor),
            rule.leadingAnchor.constraint(equalTo: header.leadingAnchor),
            rule.trailingAnchor.constraint(equalTo: header.trailingAnchor),
            rule.bottomAnchor.constraint(equalTo: header.bottomAnchor),
            rule.heightAnchor.constraint(equalToConstant: 1),
        ])
    }
    private let titleMenu = UIButton(type: .custom)
    private let headerActions = UIStackView()
    private lazy var headerSearch = IconButton(icon: "search", label: "Search") { [weak self] in self?.showSearch() }
    private lazy var headerPins = IconButton(icon: "pin", label: "Pins") { [weak self] in self?.showPins() }
    private lazy var headerMembers = IconButton(icon: "users", label: "Show member list") { [weak self] in self?.toggleMembers() }
    /// A DM's Call: joins its call (or the call already under way).
    private lazy var headerCall = IconButton(icon: "phone", label: "Start a call") { [weak self] in
        guard let model = self?.model, let channel = model.directCallChannel else { return }
        ChannelVoiceAction(model: model, channel: channel).join()
    }
    private let headerOptions = UIButton(type: .system)
    private lazy var headerClose = IconButton(icon: "x", label: "Close conversation") { [weak self] in
        guard let model = self?.model else { return }
        Task { await model.closeVisit() }
    }
    private var avatarNarrow: NSLayoutConstraint!
    private var avatarWide: NSLayoutConstraint!
    private var titleWide: NSLayoutConstraint!
    private let chevron = UIImageView(image: UIKitStyle.icon("chevron-down")?.resized(to: 14))
    private let connection = UIKitStyle.label(size: 11, weight: .bold, color: UIKitStyle.muted)
    private lazy var heading = UIAccessibilityElement(accessibilityContainer: header)
    private var connectionTimer: Timer?

    /// Search, Pins, then Members with the space's count.
    private func titleMenuItems() -> [UIMenuElement] {
        var items: [UIMenuElement] = [
            UIAction(title: "Search", image: UIKitStyle.icon("search")) { [weak self] _ in self?.showSearch() },
            UIAction(title: "Pins", image: UIKitStyle.icon("pin")) { [weak self] _ in self?.showPins() },
        ]
        if membersAvailable {
            let title = members.isOpen ? "Hide members" : "Members"
            items.append(UIAction(title: memberCount.map { "\(title) · \($0)" } ?? title, image: UIKitStyle.icon("users")) { [weak self] _ in
                self?.toggleMembers()
            })
        }
        return items + peerMenuItems()
    }

    /// A 1:1 DM: block or unblock the other person. A group: its settings, and Leave.
    private func peerMenuItems() -> [UIMenuElement] {
        var items: [UIMenuElement] = []
        if let conversation = groupConversation {
            let settings = UIAction(title: GroupDirect.settingsTitle, image: UIKitStyle.icon("users")) { [weak self] _ in
                self?.showWorkspaceDialog(.groupSettings(conversation.id))
            }
            settings.accessibilityIdentifier = "group-settings"
            let leave = UIAction(title: "Leave group", image: UIImage(systemName: "rectangle.portrait.and.arrow.right"), attributes: .destructive) { [weak self] _ in
                self?.showWorkspaceDialog(.leaveGroup(conversation.id))
            }
            leave.accessibilityIdentifier = "group-leave"
            items.append(UIMenu(options: .displayInline, children: [settings, leave]))
        } else if let conversation = peerConversation, let peer = conversation.peer {
            let blocked = conversation.blocked || model.blockedIDs.contains(peer.id)
            if !blocked {
                let open = model.detail.flatMap { detail in detail.members.contains { $0.id == peer.id } ? detail.space.id : nil }
                let spaces = model.spaces.filter { model.can(Permission.createInvites, in: $0) && $0.demo != true && $0.id != open }
                if !spaces.isEmpty {
                    let inviteActions = spaces.map { space in
                        UIAction(title: space.name) { [weak self] _ in
                            guard let self else { return }
                            Task {
                                do { try await self.model.addSpaceMember(username: peer.username, spaceID: space.id) }
                                catch { self.model.chat.showActionError(NativePresentation.errorMessage(error)) }
                            }
                        }
                    }
                    let inviteMenu = UIMenu(title: "Invite to space", image: UIImage(systemName: "person.badge.plus"), children: inviteActions)
                    items.append(inviteMenu)
                }
            }
            if blocked {
                let unblock = UIAction(title: "Unblock @\(peer.username)", image: UIImage(systemName: "nosign")) { [weak self] _ in
                    guard let model = self?.model else { return }
                    UIKitDirectBar.unblock(model: model, accountID: peer.id)
                }
                unblock.accessibilityIdentifier = "dm-unblock"
                items.append(UIMenu(options: .displayInline, children: [unblock]))
            } else if peer.canBlock {
                let block = UIAction(title: "Block @\(peer.username)…", image: UIImage(systemName: "nosign"), attributes: .destructive) { [weak self] _ in
                    self?.presentations.block = BlockTarget(peer: peer)
                }
                block.accessibilityIdentifier = "dm-block"
                items.append(UIMenu(options: .displayInline, children: [block]))
            }
        }
        return items
    }

    private func toggleMembers() {
        membersPreference = !members.isOpen
        if members.isOpen { members.close(report: false) } else {
            if narrow { view.endEditing(true) }
            members.open()
        }
        applyMembers()
    }

    // MARK: Wide layout

    private var membersLeading: NSLayoutConstraint!
    private var membersTrailing: NSLayoutConstraint!
    private var membersSideTrailing: NSLayoutConstraint!
    private var membersSideWidth: NSLayoutConstraint!
    private var shownMembersWidth: CGFloat { min(membersMaximum, max(220, membersDrag?.width ?? membersWidth)) }

    /// The workspace's geometry changed: a rotation, a split view or a resize.
    func setLayout(narrow: Bool, membersTiled: Bool, membersMaximum: CGFloat) {
        let switched = narrow != self.narrow
        let changed = switched || membersTiled != self.membersTiled
        self.narrow = narrow
        self.membersTiled = membersTiled
        self.membersMaximum = max(220, membersMaximum)
        composer.wide = !narrow
        guard isViewLoaded else { return }
        if changed { layoutHeader() }
        if switched {
            // A list from the other layout never carries over half-shown.
            if members.isOpen || !members.isHidden { members.close(report: false) }
            if narrow, membersPreference == true, membersAvailable { members.open() }
        }
        applyMembers()
    }

    private func saveMembers(_ width: CGFloat) {
        membersWidth = min(membersMaximum, max(220, width.rounded()))
        UserDefaults.standard.set(Double(membersWidth), forKey: WideLayout.membersKey)
        applyMembers()
    }

    /// SwiftUI's member list beside or over the conversation. Phones leave
    /// the panel to the reader; wide layouts show it while it is wanted:
    /// tiled by default when it fits, otherwise only once asked for.
    private func applyMembers() {
        guard isViewLoaded else { return }
        let wide = !narrow
        members.side = wide
        let tiled = wide && membersTiled
        // Deactivate before activating, and only on a change: render calls this often.
        let wanted: [(NSLayoutConstraint, Bool)] = [(membersLeading, !wide), (membersTrailing, !wide), (membersSideTrailing, wide),
                                                    (membersSideWidth, wide), (membersUnderHeader, !tiled), (membersTop, tiled)]
        for (constraint, on) in wanted where !on && constraint.isActive { constraint.isActive = false }
        for (constraint, on) in wanted where on && !constraint.isActive { constraint.isActive = true }
        let width = shownMembersWidth
        if membersSideWidth.constant != width { membersSideWidth.constant = width }
        members.handle.accessibilityValue = "\(Int(width)) points"
        // A phone list left open over a channel (Message from a member's
        // profile opens their DM) closes once the live conversation has none.
        if narrow, isLive, !membersAvailable, members.isOpen {
            membersPreference = false
            members.close(report: false)
        }
        var visible = members.isOpen
        if wide {
            visible = (membersPreference ?? membersTiled) && membersAvailable
            if visible && !members.isOpen { members.open() } else if !visible && members.isOpen { members.close(report: false) }
        }
        let inset = tiled && visible ? -width : 0
        if contentTrailing.constant != inset { contentTrailing.constant = inset }
        let label = visible ? "Hide member list" : "Show member list"
        headerMembers.accessibilityLabel = label
        statusMembers.accessibilityLabel = label
    }

    /// Phones: Back, the name as the conversation's menu, and the voice strip.
    /// Wide layouts: the plain name with Pins, Members, a DM's options and a
    /// visit's Close beside it, as SwiftUI's header.
    private func layoutHeader() {
        let peer = !peerAvatar.isHidden
        [titleAfterBack, titleAfterAvatar, titleWide, avatarNarrow, avatarWide].forEach { $0.isActive = false }
        (narrow ? avatarNarrow : avatarWide).isActive = true
        (peer ? titleAfterAvatar : narrow ? titleAfterBack : titleWide).isActive = true
        let peerDropdown = !narrow && peerConversation != nil && !peerMenuItems().isEmpty
        back.isHidden = !narrow
        chevron.isHidden = !narrow && !peerDropdown
        titleMenu.isUserInteractionEnabled = narrow || peerDropdown
        header.accessibilityElements = narrow ? [back, heading, titleMenu, connection, headerSearch, headerCall]
            : (peerDropdown ? [heading, titleMenu, connection, headerSearch, headerCall, headerPins, headerMembers, headerOptions, headerClose]
               : [heading, connection, headerSearch, headerCall, headerPins, headerMembers, headerOptions, headerClose])
        voiceStrip.view.isHidden = !narrow
        timelineUnderStrip.isActive = false; timelineUnderHeader.isActive = false
        (narrow ? timelineUnderStrip : timelineUnderHeader).isActive = true
        renderHeaderActions()
    }

    private func renderHeaderActions() {
        let insets = view.safeAreaInsets
        // A Duo's status column holds these instead (layoutStatusColumn).
        let hidden = narrow || insets.right > insets.left || !isLive
        // A DM's Call stays in the header on every width, until you are in (or joining) its call.
        let call = isLive ? model.directCallChannel : nil
        let action = call.map { ChannelVoiceAction(model: model, channel: $0) }
        let callHidden = action == nil || action?.here == true
        let searchHidden = !isLive || model.account == nil || model.visit != nil
        headerActions.isHidden = hidden && callHidden && searchHidden
        headerSearch.isHidden = searchHidden
        headerCall.isHidden = callHidden
        if let call, let action {
            let others = VoicePresentation.occupants(model, channelID: call.id).count
            headerCall.isEnabled = model.pendingVoiceChannelID == nil && model.voiceAvailable(in: call) != false
            headerCall.tintColor = others > 0 ? UIColor(CaperTheme.voiceSessionGreen) : UIKitStyle.muted
            headerCall.accessibilityLabel = others > 0 ? "Join the call, \(DirectCall.inCall(others))" : DirectCall.callTitle(call.name)
            headerCall.accessibilityHint = action.switches ? "Leaves your current call" : nil
        }
        // Hidden items too, so the hidden stack takes no width from the phone title.
        headerPins.isHidden = hidden
        headerMembers.isHidden = hidden || !membersAvailable
        headerOptions.isHidden = hidden || (peerConversation == nil && groupConversation == nil)
        headerClose.isHidden = hidden || model.visit == nil
    }

    /// Sheets, cards, dialogs, the member list and the thread hand focus back
    /// to the composer when they close (hardware keyboard only), as on web.
    private func showSearch() {
        let nav = UINavigationController(rootViewController: SearchViewController(model: model))
        present(nav, animated: !UIKitStyle.reduceMotion)
    }

    @objc private func returnFocusToComposer() {
        DispatchQueue.main.async { [weak self] in
            guard let self, !self.model.navigationOpen, self.members.side || !self.members.isOpen,
                  self.model.chat.composerFocusRequest(inThread: self.thread != nil) == nil else { return }
            if let thread = self.thread { thread.returnFocusToComposer() } else { self.composer.returnFocus() }
        }
    }

    /// Escape marks the open conversation read, as on web. Suggestions, the
    /// thread and the member list's search take it first.
    override var keyCommands: [UIKeyCommand]? {
        let escape = UIKeyCommand(input: UIKeyCommand.inputEscape, modifierFlags: [], action: #selector(markRead))
        escape.wantsPriorityOverSystemBehavior = true
        return [escape]
    }
    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        guard action == #selector(markRead) else { return super.canPerformAction(action, withSender: sender) }
        return thread == nil && presentedViewController == nil && !model.navigationOpen && (!members.isOpen || members.side)
    }
    @objc private func markRead() { model.markOpenConversationRead() }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if thread == nil, !members.isOpen || members.side, let text = ComposerView.typed(presses), composer.typeToCompose(text) { return }
        super.pressesBegan(presses, with: event)
    }

    private func showPins() {
        let pins = PinsViewController(model: model)
        pins.requestBlock = { [weak self] target in self?.presentations.block = target }
        // SwiftUI's default sheet: full height, no grabber.
        present(pins, animated: true)
    }

    /// The member list applies to a channel, not a preview.
    /// A feedback visit has no member list.
    private var membersAvailable: Bool { isLive && !direct && model.visit == nil && !model.previewingChannel && model.detail != nil }

    private func buildTimeline() {
        let size = NSCollectionLayoutSize(widthDimension: .fractionalWidth(1), heightDimension: .estimated(64))
        let section = NSCollectionLayoutSection(group: .vertical(layoutSize: size, subitems: [NSCollectionLayoutItem(layoutSize: size)]))
        section.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 0, bottom: ComposerBackdrop.typingAbove, trailing: 0)
        let layout = UICollectionViewCompositionalLayout(section: section)
        collection = UICollectionView(frame: .zero, collectionViewLayout: layout)
        collection.translatesAutoresizingMaskIntoConstraints = false
        collection.backgroundColor = .clear
        collection.alwaysBounceVertical = true
        collection.keyboardDismissMode = .interactive
        // It runs on under the composer, into the home indicator's area: its
        // bottom inset is what covers it (`layoutComposerOverlap`), not the safe area.
        collection.contentInsetAdjustmentBehavior = .never
        collection.automaticallyAdjustsScrollIndicatorInsets = false
        collection.delegate = self
        collection.accessibilityIdentifier = "message-timeline"
        collection.register(MessageCell.self, forCellWithReuseIdentifier: MessageCell.reuse)
        collection.register(DayDividerCell.self, forCellWithReuseIdentifier: DayDividerCell.reuse)
        collection.register(BlockedRunCell.self, forCellWithReuseIdentifier: BlockedRunCell.reuse)
        collection.register(TimelineEdgeCell.self, forCellWithReuseIdentifier: TimelineEdgeCell.reuse)
        collection.register(TimelineNewerCell.self, forCellWithReuseIdentifier: TimelineNewerCell.reuse)
        dataSource = UICollectionViewDiffableDataSource(collectionView: collection) { [weak self] collection, indexPath, item in
            guard let self else { return nil }
            switch item {
            case .edge:
                let cell = collection.dequeueReusableCell(withReuseIdentifier: TimelineEdgeCell.reuse, for: indexPath) as! TimelineEdgeCell
                cell.retry = { [weak self] in self?.loadOlder(force: true) }
                cell.configure(self.edge ?? .beginning)
                return cell
            case let .day(key):
                let cell = collection.dequeueReusableCell(withReuseIdentifier: DayDividerCell.reuse, for: indexPath) as! DayDividerCell
                cell.configure(self.days[key] ?? "")
                return cell
            case .newMessages:
                let cell = collection.dequeueReusableCell(withReuseIdentifier: DayDividerCell.reuse, for: indexPath) as! DayDividerCell
                cell.configure("New messages", unread: true)
                return cell
            case .newer:
                let cell = collection.dequeueReusableCell(withReuseIdentifier: TimelineNewerCell.reuse, for: indexPath) as! TimelineNewerCell
                let chat = self.model.chat
                cell.load = { Task { await chat.loadNewer() } }
                cell.configure("Load newer messages", loading: self.newerLoading, identifier: "load-newer-messages")
                return cell
            case let .blocked(key):
                let cell = collection.dequeueReusableCell(withReuseIdentifier: BlockedRunCell.reuse, for: indexPath) as! BlockedRunCell
                if let run = self.blockedRuns[key] {
                    cell.configure(run) { [weak self] in
                        guard let self else { return }
                        self.revealedBlocked = run.toggling(self.revealedBlocked)
                        self.render()
                    }
                }
                return cell
            case let .row(id):
                let cell = collection.dequeueReusableCell(withReuseIdentifier: MessageCell.reuse, for: indexPath) as! MessageCell
                cell.row.host = self.rowHost
                if let row = self.rows[id] {
                    cell.retry = row.pending ? { [weak self] in Task { await self?.model.chat.send(retryPending: true) } } : nil
                    cell.configure(row)
                }
                return cell
            }
        }
        // Self-sizing rows change the content height as they are realized; while
        // following the live end, stay pinned to it.
        contentSizeObservation = collection.observe(\.contentSize, options: [.old, .new]) { [weak self] _, change in
            MainActor.assumeIsolated {
                guard let self, change.oldValue?.height != change.newValue?.height else { return }
                self.pinTailIfFollowing()
                self.refreshJump()
            }
        }
        view.addSubview(collection)
        embed(voiceStrip)
        view.addSubview(screenShares)
        screenShares.present = { [weak self] controller in self?.present(controller, animated: !UIKitStyle.reduceMotion) }
        embed(notices)
        for label in [statusTitle, status] { label.textAlignment = .center; label.numberOfLines = 0 }
        statusStack.axis = .vertical
        statusStack.alignment = .center
        statusStack.spacing = 8
        statusStack.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(statusStack)
        skeleton.isHidden = true
        view.addSubview(skeleton)
        view.addSubview(typing)
        // Screen shares in your call sit between the header (or the phone's
        // voice strip) and the timeline, which starts under them.
        timelineUnderStrip = screenShares.topAnchor.constraint(equalTo: voiceStrip.view.bottomAnchor)
        timelineUnderHeader = screenShares.topAnchor.constraint(equalTo: header.bottomAnchor)
        NSLayoutConstraint.activate([
            // At the timeline's top, as SwiftUI's MessageSkeleton.
            skeleton.topAnchor.constraint(equalTo: collection.topAnchor),
            skeleton.leadingAnchor.constraint(equalTo: collection.leadingAnchor),
            skeleton.trailingAnchor.constraint(equalTo: collection.trailingAnchor),
            voiceStrip.view.topAnchor.constraint(equalTo: header.bottomAnchor),
            voiceStrip.view.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            voiceStrip.view.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            timelineUnderStrip,
            screenShares.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor),
            screenShares.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            collection.topAnchor.constraint(equalTo: screenShares.bottomAnchor),
            // Collapsed while no share shows; its rows set its height otherwise.
            screenShares.heightAnchor.constraint(equalToConstant: 0).withPriority(.defaultLow),
            notices.view.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor),
            notices.view.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            // The timeline runs on under its notices, the typing row and the
            // composer, which float over its end (`layoutComposerOverlap`),
            // down to the keyboard rather than behind it.
            collection.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),
            collection.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor),
            collection.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            statusStack.centerXAnchor.constraint(equalTo: collection.centerXAnchor),
            // As SwiftUI: 80pt under the 44pt "Beginning of conversation" row.
            statusStack.topAnchor.constraint(equalTo: collection.topAnchor, constant: 124).withPriority(.defaultLow),
            // An open scheduled list over a short timeline (keyboard up) lifts it
            // clear of the notices, but never over "Beginning of conversation";
            // below the notices' compression resistance, so it never squeezes them.
            statusStack.bottomAnchor.constraint(lessThanOrEqualTo: notices.view.topAnchor, constant: -12).withPriority(.defaultHigh - 10),
            statusStack.topAnchor.constraint(greaterThanOrEqualTo: collection.topAnchor, constant: 44),
            statusStack.widthAnchor.constraint(lessThanOrEqualTo: collection.widthAnchor, constant: -36),
            typing.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor, constant: 18),
            typing.trailingAnchor.constraint(lessThanOrEqualTo: content.trailingAnchor, constant: -18),
            typing.topAnchor.constraint(equalTo: notices.view.bottomAnchor),
        ])
        view.insertSubview(backdrop, aboveSubview: collection)
        // Over the composer's backdrop, behind the typing row's label.
        view.insertSubview(typingBackdrop, aboveSubview: backdrop)
    }

    private func buildComposer() {
        defer { buildJump() }
        view.addSubview(composer)
        composer.model = model
        composer.changed = { [weak self] text in
            guard let chat = self?.model.chat else { return }
            chat.draft = text
            chat.draftChanged(text)
        }
        composer.submitted = { [weak self] in self?.send() }
        // A hardware keyboard's Up in an empty composer edits your newest message here.
        composer.textView.canEditLast = { [weak self] in
            guard let self, self.presentedViewController == nil, !self.presentations.presenting,
                  !self.model.chat.isEditing(inThread: false),
                  self.model.chat.attachmentDrafts.isEmpty else { return false }
            return self.model.chat.lastEditableMessage(inThread: false) != nil
        }
        composer.textView.editLast = { [weak self] in
            guard let self, let message = self.model.chat.lastEditableMessage(inThread: false) else { return }
            self.model.chat.startEditing(message, inThread: false)
        }
        composer.attachTapped = { [weak self] in
            guard let self else { return }
            let composer = self.composer
            if composer.showsDrawer { composer.hideDrawer(keyboard: true); return }
            let scheduleAction: (@MainActor () -> Void)?
            if self.model.chat.showsSchedule {
                scheduleAction = { [weak composer] in
                    if let action = composer?.scheduleTapped { action() }
                }
            } else {
                scheduleAction = nil
            }
            // Docked below the message box, in the keyboard's place.
            guard let drawer = UIKitHosting.attachDrawer(chat: self.model.chat, presenter: { [weak self] in self },
                                                         dockInset: self.view.window?.safeAreaInsets.bottom ?? 0, dockHeight: composer.drawerHeight,
                                                         // Grown, it lifts the message box up to the top of the timeline.
                                                         dockRoom: { [weak self] in self.map { $0.notices.view.frame.minY - $0.collection.frame.minY } ?? 0 },
                                                         dockMoved: { [weak composer] in composer?.drawerDidMove($0) },
                                                         dockOverflow: { [weak composer] in composer?.drawerOverflow ?? 0 },
                                                         startVoiceNote: { [weak self] in self?.voice.startVoiceNote() },
                                                         schedule: scheduleAction,
                                                         canSchedule: { [weak self] in self?.model.chat.canSchedule ?? false },
                                                         close: { [weak composer] in composer?.hideDrawer(keyboard: false) }) else { return }
            composer.showDrawer(drawer)
        }
        composer.drawerMoved = { [weak self] top in
            // A grown attach drawer lifts the message box with it.
            guard let self else { return }
            let edge = top.flatMap { top in self.view.window.map { self.view.convert(CGPoint(x: 0, y: top), from: $0.screen.coordinateSpace).y - 8 } }
            if let edge { self.drawerEdge.constant = edge - self.view.bounds.height }
            self.drawerEdge.isActive = edge != nil
            self.view.layoutIfNeeded()
        }
        composer.emojiTapped = { [weak self] in
            guard let self else { return }
            let composer = self.composer
            self.present(UIKitHosting.expressionPicker(chat: self.model.chat) { composer.insert($0) }, animated: true)
        }
        // Who the conversation reaches by time zone loads before the picker opens.
        composer.scheduleTapped = { [weak self] in
            guard let chat = self?.model.chat else { return }
            Task { @MainActor in
                await chat.loadConversationTimeZones()
                guard let self, chat.canSchedule else { return }
                UIKitSchedule.presentCustomTime(chat: chat, from: self)
            }
        }
        composer.wide = !narrow
        NSLayoutConstraint.activate([
            composer.topAnchor.constraint(equalTo: typing.bottomAnchor),
            composer.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor),
            composer.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            // Below required: the docked attach drawer's edge (`drawerEdge`) wins over
            // it, and the timeline's top over both; the drawer then gives room back.
            composer.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor, constant: -8).withPriority(.required - 2),
            notices.view.topAnchor.constraint(greaterThanOrEqualTo: collection.topAnchor),
            // As short as its rows allow: nothing above pins its top now.
            notices.view.heightAnchor.constraint(equalToConstant: 0).withPriority(.defaultLow),
        ])
        // An incoming request or a blocked peer replaces the composer.
        view.addSubview(directBar)
        directBar.isHidden = true
        NSLayoutConstraint.activate([
            directBar.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor),
            directBar.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            directBar.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),
        ])
    }

    /// Over the timeline, just above the composer, its typing row and its
    /// notices (`JumpToLatestToast.attach`).
    private func buildJump() {
        jump.attach(over: collection, in: view, above: notices.view.topAnchor)
        unreadBanner.attach(over: collection, in: view)
    }

    // MARK: Rendering

    /// Your call, or Join for the open channel's voice.
    private lazy var voiceStrip = NativeVoiceStripController(model: model) { [weak self] in self?.browse?() }
    private lazy var screenShares = ScreenSharesView(model: model)
    /// A failed action or a voice error, above the composer.
    private lazy var notices = UIKitConversationNotices(model: model)
    /// A detached window's Jump to latest was pressed: once the reopened
    /// window is in, follow the tail.
    private var returningToLatest = false
    /// Load newer is under way, for its row.
    private var newerLoading = false

    private func embed(_ child: UIViewController) {
        addChild(child)
        view.addSubview(child.view)
        child.didMove(toParent: self)
    }

    private let directBar = HostedView()
    private lazy var directActions = UIKitNativeDirectBar(model: model) { [weak self] target in self?.presentations.block = target }
    private var directBarKey: String?
    private var directBarHeight: NSLayoutConstraint?

    /// The open conversation: a channel, or a DM.
    /// The open channel or DM, or the conversation a feedback visit reads.
    private var conversationID: String? { model.selectedChannelID ?? model.selectedDirectMessageID ?? model.visit?.channelID }
    private var direct: Bool { model.selectedDirectMessageID != nil }
    /// The open DM's peer, other than yourself.
    private var peerConversation: DirectMessageConversation? {
        model.selectedDirectMessage.flatMap { $0.peer == nil || $0.peer?.id == model.account?.id ? nil : $0 }
    }
    /// The open group DM.
    private var groupConversation: DirectMessageConversation? {
        model.selectedDirectMessage.flatMap { $0.group == nil ? nil : $0 }
    }

    /// Group settings or Leave group, over the conversation.
    private func showWorkspaceDialog(_ item: WorkspaceSheet) {
        guard presentedViewController == nil else { return }
        present(UIKitHosting.workspaceDialog(model: model, item), animated: false)
    }

    /// Live once the model has opened this conversation; until then, the cache.
    private var isLive: Bool {
        model.phase == .ready && !model.restoringWorkspace && conversationID != nil
            && !(model.chat.loading && model.chat.messages.isEmpty && cached?.messages.isEmpty == false)
    }

    private weak var thread: ThreadViewController?

    /// Opening a thread (View thread, Reply in thread, a jump) covers the conversation.
    private func presentThreadIfNeeded() {
        guard model.chat.threadRootID != nil, thread?.presentingViewController == nil, view.window != nil else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self, self.thread?.presentingViewController == nil, self.model.chat.threadRootID != nil else { return }
            let controller = ThreadViewController(model: self.model)
            self.thread = controller
            controller.closed = { [weak self] in self?.thread = nil; self?.returnFocusToComposer() }
            self.view.endEditing(true)
            let top = self.presentedViewController ?? self
            if top !== self { self.dismiss(animated: false) { self.present(controller, animated: !UIKitStyle.reduceMotion) } }
            else { self.present(controller, animated: !UIKitStyle.reduceMotion) }
        }
    }

    private func renderHeader() {
        let chat = model.chat
        presentThreadIfNeeded()
        layoutStatusColumn()
        let live = isLive
        let channelID = live ? conversationID : cached?.channelID
        let direct = live && self.direct
        let channelName = live ? (model.selectedChannel?.name ?? chat.channelName) : (cached?.channelName ?? "")
        let visit = live ? model.visit : nil
        // A DM reads as the person's name; a channel as "# name"; a visit as
        // "#plans · Studio" or "Alice & Bob", from the visited history.
        let title = visit.map { FeedbackInbox.title(channelName: chat.channelName, spaceName: chat.spaceName, direct: $0.direct) }
            ?? (channelName.isEmpty ? "" : direct ? channelName : "# \(channelName.lowercased())")
        channelTitle.text = title
        let conversation = visit == nil && direct ? model.selectedDirectMessage : nil
        let peer = conversation?.peer
        if let peer { peerAvatar.show(name: peer.displayName, avatarID: peer.avatarId, picture: peer.avatarPicture) }
        let group = conversation?.group != nil
        if let conversation, group { groupAvatar.show(conversation.pictured(accountID: model.account?.id)) }
        // The group's faces take the avatar's place, which keeps the title's spacing.
        groupAvatar.isHidden = !group
        peerAvatar.alpha = group ? 0 : 1
        let pictured = peer != nil || group
        if peerAvatar.isHidden != !pictured {
            peerAvatar.isHidden = !pictured
            layoutHeader()
        }
        renderHeaderActions()
        applyMembers()
        let inVoice = live ? NativeVoiceStripController.inVoice(model) : 0
        let voiceSummary = inVoice > 0 ? (direct ? DirectCall.inCall(inVoice) : "\(inVoice) in voice") : nil
        let parts = [visit == nil ? memberSummary(live: live, channelID: channelID) : nil, voiceSummary]
        subtitle.text = parts.compactMap { $0 }.isEmpty ? nil : parts.compactMap { $0 }.joined(separator: " · ")
        // Wide headers show the name alone, as SwiftUI's.
        subtitle.isHidden = subtitle.text == nil || !narrow
        heading.accessibilityLabel = visit != nil ? "Visiting \(title)" : direct ? "Direct message with \(channelName)" : title
        titleMenu.accessibilityLabel = visit != nil ? "\(title) options"
            : direct ? "\(channelName) options" : "#\(channelName.lowercased()) options"
        titleMenu.accessibilityValue = subtitle.text
        titleMenu.isEnabled = live
        renderConnection(live ? chat.liveState : .connected)
    }

    private func render() {
        let chat = model.chat
        presentThreadIfNeeded()
        let live = isLive
        let channelID = live ? conversationID : cached?.channelID
        var messages: [ChatMessage]
        var pending: PendingMessage?
        if live {
            messages = chat.displayedChannelMessages.filter { $0.channelId == channelID }
            pending = chat.pendingMessage.flatMap { $0.threadRootId == nil ? $0 : nil }
            edge = chat.olderError != nil ? .failed : chat.hasMore ? (chat.loadingOlder ? .loading : nil) : .beginning
            if chat.loading && messages.isEmpty { edge = nil }
        } else {
            messages = cached?.messages ?? []
            // A cached page may have older history; say nothing until the live page arrives.
            edge = nil
        }
        // A newly shown conversation paints only its newest rows in the first
        // frame; the rest of the page follows a turn later, above them.
        if channelID != completeKey {
            completeKey = channelID
            if messages.count > Self.firstWindow {
                messages = Array(messages.suffix(Self.firstWindow))
                edge = nil
                AfterFrame.run { [weak self] in self?.render() }
            }
        }
        let viewer = model.account?.id ?? cached?.accountID
        var emptyTitle: String?, note: String?, titleColor = UIKitStyle.text
        var showCaper = false
        var caperError = false
        var caperKey: String?
        if live, chat.loadFailed, let error = chat.error {
            note = error
            showCaper = true
            caperError = true
            caperKey = "error:\(channelID ?? "")"
        }
        else if live, let error = chat.error, messages.isEmpty {
            note = error
            showCaper = true
            caperError = true
            caperKey = "error:\(channelID ?? "")"
        }
        else if live, chat.loading && messages.isEmpty {}
        else if live, messages.isEmpty, pending == nil {
            showCaper = true
            caperKey = channelID ?? "empty"
            if let conversation = model.selectedDirectMessage, conversation.isSelf(accountID: model.account?.id) {
                emptyTitle = "You can message yourself here to keep notes, reminders, and ideas."
                titleColor = UIKitStyle.muted
            } else {
                emptyTitle = "No messages yet."
                note = model.selectedDirectMessageID == nil ? "Start the conversation in #\(chat.channelName.lowercased())."
                    : FeedbackInbox.emptyDirectNote(model.selectedDirectMessage, name: chat.channelName)
            }
        }
        if showCaper {
            if shownEmptyCaperKey != caperKey {
                shownEmptyCaperKey = caperKey
                emptyCaper.reset(error: caperError)
            } else {
                emptyCaper.setError(caperError)
            }
            emptyCaper.isHidden = false
            emptyCaper.isActive = !covered
        } else {
            emptyCaper.isActive = false
            emptyCaper.isHidden = true
        }
        statusTitle.text = emptyTitle
        statusTitle.textColor = titleColor
        statusTitle.isHidden = emptyTitle == nil
        status.text = note
        status.isHidden = note == nil
        tryAgain.isHidden = !(live && chat.loadFailed)
        invitePeople.isHidden = !(live && messages.isEmpty && pending == nil && !chat.loadFailed && chat.error == nil && model.soloSpaceCanInvite && model.detail?.space.id != nil)
        statusStack.isHidden = emptyTitle == nil && note == nil
        // The first page's skeleton, as SwiftUI's MessageSkeleton.
        skeleton.isHidden = !(live && chat.loading && messages.isEmpty && chat.error == nil)

        apply(messages: messages, pending: pending, author: chat.currentAuthor, viewerID: viewer,
              key: channelID, live: live, error: chat.error, rejected: chat.sendRejected,
              blocked: live ? chat.blockedAuthorIDs : [])
    }

    private func apply(messages: [ChatMessage], pending: PendingMessage?, author: ChatAuthor?, viewerID: String?,
                       key: String?, live: Bool, error: String?, rejected: Bool, blocked: Set<String>) {
        if key != shownKey { revealedBlocked = [] }
        // A jump (Go to message) replaces the window and centres its target,
        // revealing it first when its author is blocked, as SwiftUI does.
        // Do not consume focusRevision while the first-paint 16-row slice has
        // not yet revealed the jump target; AfterFrame renders the full window.
        let jump = live && model.chat.focusRevision != lastFocusRevision ? model.chat.focusedMessageID : nil
        let targetPresent = jump == nil || messages.contains(where: { $0.id == jump })
        if live && targetPresent { lastFocusRevision = model.chat.focusRevision }
        if let jump, messages.contains(where: { $0.id == jump }) { revealedBlocked.insert(jump) }
        let newMessagesID = live ? model.channelNewMessagesDividerID() : nil
        unreadDivider = newMessagesID.map { id in (id, messages.firstIndex { $0.id == id }) }
        shownMessageCount = messages.count
        if key != shownKey { unreadDismissed = nil }
        var built = TimelineRows.build(messages, pending: pending, author: author, viewerID: viewerID,
                                       focusedID: live ? model.chat.focusedMessageID : nil, chat: live ? model.chat : nil,
                                       error: error, rejected: rejected, blocked: blocked, revealed: revealedBlocked,
                                       newMessagesID: newMessagesID)
        if edge != nil { built.items.insert(.edge, at: 0) }
        // A detached window pages toward the live end from after its last row.
        newerLoading = live && model.chat.loadingNewer
        if live && model.chat.hasNewer { built.items.append(.newer) }
        let items = built.items, nextRows = built.rows, nextDays = built.days, nextRuns = built.runs

        let switched = key != shownKey
        // Uploads and GIFs are optional server configuration; recheck per conversation.
        if live, key != capabilitiesKey {
            capabilitiesKey = key
            let chat = model.chat
            Task {
                async let uploads: Void = chat.checkUploadAvailability()
                async let klipy: Void = chat.checkKlipyAvailability()
                _ = await (uploads, klipy)
            }
        }
        let oldItems = dataSource.snapshot().itemIdentifiers
        let oldFirstRow = oldItems.first(where: \.isRow)
        let anchor = switched ? nil : visibleAnchor()
        if returningToLatest, live, !model.chat.loading, !model.chat.hasNewer {
            returningToLatest = false
            followingTail = true
        }
        let atTail = switched || followingTail
        // Rows that are new at the live end while the reader watches it arrive with motion.
        let appended: Set<String> = !switched && live && self.live && atTail
            ? Set(items.compactMap(\.rowID).filter { rows[$0] == nil }) : []
        // Others' messages arriving at the live end: a faint tap, and counted while the reader is up in it.
        if !switched, live, self.live, !model.chat.hasNewer {
            let arrived = JumpToLatest.arrivals(messages, previousIDs: shownMessageIDs, viewerID: viewerID, blockedIDs: model.chat.blockedAuthorIDs)
            if arrived > 0 { CaperHaptics.arrival() }
            if !atTail { jumpCount += arrived }
        } else if switched { jumpCount = 0 }
        shownMessageIDs = Set(messages.map(\.id))
        let prepended = !switched && oldFirstRow != nil && items.first(where: \.isRow) != oldFirstRow

        var snapshot = NSDiffableDataSourceSnapshot<Int, Item>()
        snapshot.appendSections([0])
        snapshot.appendItems(items)
        let survivors = Set(oldItems)
        let changed = items.filter { item in
            guard survivors.contains(item) else { return false }
            switch item {
            case let .row(id): return rows[id] != nextRows[id]
            case let .day(day): return days[day] != nextDays[day]
            case let .blocked(run): return blockedRuns[run] != nextRuns[run]
            case .edge: return edge != lastEdge
            case .newer: return newerLoading != lastNewerLoading
            case .newMessages: return false
            }
        }
        let reload = changed.filter { if case let .row(id) = $0 { nextRows[id]?.remeasures(from: rows[id]) == true } else { false } }
        let reloadSet = Set(reload)
        snapshot.reloadItems(reload)
        snapshot.reconfigureItems(changed.filter { !reloadSet.contains($0) })
        rows = nextRows
        days = nextDays
        blockedRuns = nextRuns
        lastEdge = edge
        lastNewerLoading = newerLoading
        shownKey = key
        self.live = live
        arriving.formUnion(appended)

        let jumpItem = jump.flatMap { id in messages.first { $0.id == id } }.map { Item.row($0.clientMessageId) }
        if jumpItem != nil { followingTail = false }

        dataSource.apply(snapshot, animatingDifferences: false) { [weak self] in
            guard let self else { return }
            if let jumpItem, let path = self.dataSource.indexPath(for: jumpItem) {
                self.collection.layoutIfNeeded()
                self.collection.scrollToItem(at: path, at: .centeredVertically, animated: false)
            } else if atTail && jump == nil && !(prepended && anchor != nil) {
                self.scrollToTail(animated: !switched && !appended.isEmpty && !UIKitStyle.reduceMotion)
            } else if let anchor {
                self.restore(anchor)
            }
            self.refreshJump()
        }
    }

    // MARK: Jump to latest

    private var jumpCount = 0

    /// Shows from ten messages above the newest loaded one of a live history; closer hides it and clears its count. A window detached from
    /// the live end shows it wherever the reader is, without a count.
    private func refreshJump() {
        let detached = model.chat.hasNewer
        let shows = live && (detached || !followingTail
            && JumpToLatest.shows(below: collection.itemsBelowViewport, live: true))
        if !shows || detached { jumpCount = 0 }
        jump.update(shows: shows, count: jumpCount)
        refreshUnreadBanner()
    }

    // MARK: Unread banner

    /// The "New messages" divider's cell, while the timeline has one.
    private var newMessagesPath: IndexPath? { dataSource.indexPath(for: .newMessages) }

    private struct UnreadBannerInputs: Equatable {
        let live: Bool
        let hasNewer: Bool
        let loading: Bool
        let dividerID: String?
        let dividerIndex: Int?
        let rows: Int
        let above: Bool
        let snapshot: UnreadChannel?
        let hasMore: Bool
        let loadingOlder: Bool
        let dismissed: String?
    }
    private var lastUnreadBannerInputs: UnreadBannerInputs?

    /// Shown while the divider is wholly above the viewport, or the unread
    /// messages are still in older history; never in a detached window.
    private func refreshUnreadBanner() {
        let chat = model.chat
        guard live, !chat.hasNewer, !chat.loading else {
            lastUnreadBannerInputs = nil
            return unreadBanner.update(nil)
        }
        let snapshot = model.unreadBannerSnapshot
        if unreadDivider == nil, snapshot == nil {
            lastUnreadBannerInputs = nil
            return unreadBanner.update(nil)
        }
        let path = newMessagesPath
        let index = path == nil ? nil : unreadDivider?.index
        let top = collection.contentOffset.y + collection.adjustedContentInset.top
        let above = path
            .flatMap { collection.layoutAttributesForItem(at: $0) }
            .map { $0.frame.maxY <= top } ?? false
        let inputs = UnreadBannerInputs(
            live: live,
            hasNewer: chat.hasNewer,
            loading: chat.loading,
            dividerID: unreadDivider?.id,
            dividerIndex: index,
            rows: shownMessageCount,
            above: above,
            snapshot: snapshot,
            hasMore: chat.hasMore,
            loadingOlder: chat.loadingOlder,
            dismissed: unreadDismissed
        )
        guard inputs != lastUnreadBannerInputs else { return }
        lastUnreadBannerInputs = inputs
        unreadBanner.update(UnreadBanner.make(
            dividerID: unreadDivider?.id, dividerIndex: index, rows: shownMessageCount, above: above,
            snapshot: snapshot, hasMore: chat.hasMore, loadingOlder: chat.loadingOlder,
            dismissed: unreadDismissed))
    }

    /// "Jump to unread": the divider to the timeline's top, gliding there
    /// unless Reduce Motion is on or it is far away. "Load unread": the next
    /// older page, after which the banner offers the jump.
    private func jumpToUnread() {
        guard let banner = unreadBanner.banner else { return }
        guard banner.target != nil, let path = newMessagesPath else {
            if banner.enabled { loadOlder(force: true) }
            return
        }
        unreadDismissed = banner.key
        followingTail = false
        let distance = collection.layoutAttributesForItem(at: path).map { collection.contentOffset.y - $0.frame.minY } ?? .infinity
        let animated = JumpToLatest.animates(distanceFromEnd: distance, viewport: collection.bounds.height,
                                             reduceMotion: UIKitStyle.reduceMotion)
        collection.scrollToItem(at: path, at: .top, animated: animated)
        refreshJump()
    }

    /// "Mark as read": no divider, and the conversation read through its newest message.
    private func markUnreadRead() {
        guard let banner = unreadBanner.banner else { return }
        unreadDismissed = banner.key
        model.markOpenConversationRead()
        refreshUnreadBanner()
    }

    private func jumpToLatest() {
        // A detached window reloads the latest page and lands at its end.
        if model.chat.hasNewer {
            returningToLatest = true
            let chat = model.chat
            Task { await chat.retryLoad() }
            return
        }
        let animated = JumpToLatest.animates(distanceFromEnd: tailOffset - collection.contentOffset.y, viewport: collection.bounds.height,
                                             reduceMotion: UIKitStyle.reduceMotion)
        scrollToTail(animated: animated)
        refreshJump()
    }

    func scrollViewDidEndScrollingAnimation(_ scrollView: UIScrollView) {
        // Rows measured on the way down move the end; settle on it.
        pinTailIfFollowing()
    }

    // MARK: Scrolling

    private struct Anchor { let item: Item; let offset: CGFloat }

    /// The first visible message row and its distance from the top edge.
    private func visibleAnchor() -> Anchor? {
        let top = collection.contentOffset.y + collection.adjustedContentInset.top
        let visible = collection.indexPathsForVisibleItems.sorted()
        for path in visible {
            guard let item = dataSource.itemIdentifier(for: path), case .row = item,
                  let frame = collection.layoutAttributesForItem(at: path)?.frame, frame.maxY > top else { continue }
            return Anchor(item: item, offset: frame.minY - top)
        }
        return nil
    }

    /// History prepends keep the row under the reader's eye where it was.
    private func restore(_ anchor: Anchor) {
        guard let path = dataSource.indexPath(for: anchor.item) else { return }
        collection.layoutIfNeeded()
        guard let frame = collection.layoutAttributesForItem(at: path)?.frame else { return }
        let target = frame.minY - anchor.offset - collection.adjustedContentInset.top
        collection.contentOffset.y = max(-collection.adjustedContentInset.top, target)
    }

    private var tailOffset: CGFloat {
        max(-collection.adjustedContentInset.top,
            collection.contentSize.height + collection.adjustedContentInset.bottom - collection.bounds.height)
    }

    private func scrollToTail(animated: Bool) {
        followingTail = true
        tailScrollAnimator?.stopAnimation(true)
        tailScrollAnimator = nil
        collection.layoutIfNeeded()
        let target = tailOffset
        guard animated, abs(collection.contentOffset.y - target) > 0.5 else {
            collection.setContentOffset(CGPoint(x: 0, y: target), animated: false)
            return
        }
        let distance = abs(target - collection.contentOffset.y)
        if distance > collection.bounds.height * 1.5 {
            collection.setContentOffset(CGPoint(x: 0, y: target), animated: true)
            return
        }
        let animator = UIViewPropertyAnimator(duration: 0.18, timingParameters: UIKitStyle.easeOut)
        animator.addAnimations { [weak self] in
            self?.collection.contentOffset = CGPoint(x: 0, y: target)
        }
        animator.addCompletion { [weak self] _ in
            self?.tailScrollAnimator = nil
            self?.pinTailIfFollowing()
        }
        tailScrollAnimator = animator
        animator.startAnimation()
    }

    func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
        tailScrollAnimator?.stopAnimation(true)
        tailScrollAnimator = nil
    }

    private func pinTailIfFollowing() {
        guard followingTail, tailScrollAnimator == nil, !collection.isTracking, !collection.isDecelerating else { return }
        let target = tailOffset
        if abs(collection.contentOffset.y - target) > 0.5 { collection.contentOffset.y = target }
    }

    /// Every row measures again, as after a text size change.
    private func remeasureRows() {
        var snapshot = dataSource.snapshot()
        snapshot.reconfigureItems(snapshot.itemIdentifiers)
        dataSource.apply(snapshot, animatingDifferences: false)
    }
    private var timelineWidth: CGFloat = 0

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        // A rotation, split view or member list changes the width rows wrap to.
        let width = collection.bounds.width
        if timelineWidth > 0, abs(width - timelineWidth) > 0.5 {
            // Rows keep the height measured at the old width unless the layout asks again.
            remeasureRows()
            collection.collectionViewLayout.invalidateLayout()
        }
        timelineWidth = width
        // The heading has no view of its own; VoiceOver skips a zero-size element.
        heading.accessibilityFrameInContainerSpace = titleMenu.frame
        layoutComposerOverlap()
        pinTailIfFollowing()
        // The composer's inset moves where rows rest, even without a scroll.
        collection.recedeRows()
        layoutStatusColumn()
    }

    /// The notices, typing row and composer float over the timeline's end on
    /// the backdrop. The timeline reserves what they cover at its end, so its
    /// newest message keeps its distance from the input; when the keyboard or
    /// composer changes the visible height, messages push clear of it instead
    /// of being covered and slide back down when it shrinks.
    private func layoutComposerOverlap() {
        let top = notices.view.frame.minY
        // Solid from the input's midline, or from the notices' when they show.
        let solid = (notices.view.frame.height > 0 ? top : composer.frame.minY) + ComposerBackdrop.sink
        backdrop.frame = CGRect(x: collection.frame.minX, y: solid - ComposerBackdrop.fade, width: collection.frame.width,
                                height: max(0, view.bounds.maxY - solid + ComposerBackdrop.fade))
        // The typing row's own band, the timeline's width: eases in smoothly
        // above the typing row and runs continuously down into the composer's
        // solid backdrop so scrolled messages never peek through the gap.
        let typingTop = typing.frame.minY - ComposerBackdrop.typingAbove
        let typingBottom = max(typing.frame.maxY, solid)
        typingBackdrop.frame = CGRect(x: collection.frame.minX, y: typingTop,
                                      width: collection.frame.width, height: max(0, typingBottom - typingTop))
        // The newest message rests directly on `top`, which `MessageRecede` measures from.
        let covered = max(0, collection.frame.maxY - top)
        let insetChanged = abs(collection.contentInset.bottom - covered) > 0.5
        let adjustment = viewportAdjuster.adjust(
            width: collection.bounds.width,
            boundsHeight: collection.bounds.height,
            topInset: collection.adjustedContentInset.top,
            bottomInset: covered,
            contentHeight: collection.contentSize.height,
            currentOffset: collection.contentOffset.y,
            followingTail: followingTail,
            canFollowTail: live && !model.chat.hasNewer,
            interacting: collection.isTracking || collection.isDecelerating || tailScrollAnimator != nil
        )
        if insetChanged {
            collection.contentInset.bottom = covered
            collection.verticalScrollIndicatorInsets.bottom = covered
        }
        if let follow = adjustment.followTail { followingTail = follow }
        if let target = adjustment.targetOffset, abs(collection.contentOffset.y - target) > 0.5 {
            collection.contentOffset.y = target
        } else if insetChanged, !collection.isTracking, collection.contentOffset.y > tailOffset {
            // A shrinking composer leaves no room past the newest message.
            collection.contentOffset.y = tailOffset
        }
        if insetChanged || adjustment.targetOffset != nil || adjustment.followTail != nil {
            refreshJump()
        }
    }

    // MARK: Status column

    /// A folded iPhone Duo's trailing status column, as SwiftUI's
    /// statusColumnControls: Pins, Members and a DM's options in a capsule
    /// level with the composer.
    private lazy var statusColumn: UIStackView = {
        let pins = IconButton(icon: "pin", label: "Pins") { [weak self] in self?.showPins() }
        pins.accessibilityIdentifier = "channel-pins"
        let options = UIButton(type: .system)
        options.setImage(UIKitStyle.icon("ellipsis")?.resized(to: 20), for: .normal)
        options.accessibilityLabel = "Conversation options"
        options.accessibilityIdentifier = "dm-options"
        options.showsMenuAsPrimaryAction = true
        options.menu = UIMenu(children: [UIDeferredMenuElement.uncached { [weak self] completion in
            completion(self?.peerMenuItems() ?? [])
        }])
        options.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([options.widthAnchor.constraint(equalToConstant: 44), options.heightAnchor.constraint(equalToConstant: 44)])
        let stack = UIStackView(arrangedSubviews: [pins, statusMembers, options])
        stack.axis = .vertical
        stack.spacing = 4
        stack.alignment = .center
        stack.isLayoutMarginsRelativeArrangement = true
        // The capsule sits inside the safe-area column; insetting its margins by
        // that area would push the buttons out to its leading edge.
        stack.insetsLayoutMarginsFromSafeArea = false
        stack.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 4, leading: 4, bottom: 4, trailing: 4)
        stack.backgroundColor = UIKitStyle.composer
        stack.layer.borderWidth = 1
        stack.layer.borderColor = UIKitStyle.border.cgColor
        for case let button as UIButton in stack.arrangedSubviews { button.tintColor = UIKitStyle.muted }
        stack.isHidden = true
        view.addSubview(stack)
        return stack
    }()
    private lazy var statusMembers = IconButton(icon: "users", label: "Show member list") { [weak self] in self?.toggleMembers() }

    private func layoutStatusColumn() {
        let insets = view.safeAreaInsets
        let width = insets.right > insets.left ? insets.right : 0
        let shows = width > 0 && isLive && model.chat.threadRootID == nil
        guard shows || !statusColumn.isHidden else { return }
        statusColumn.isHidden = !shows
        guard shows else { return }
        statusMembers.isHidden = !membersAvailable
        statusMembers.accessibilityLabel = members.isOpen ? "Hide member list" : "Show member list"
        statusColumn.arrangedSubviews.last?.isHidden = peerConversation == nil && groupConversation == nil
        let size = statusColumn.systemLayoutSizeFitting(UIView.layoutFittingCompressedSize)
        let side = min(width, max(size.width, 52))
        let bottom = composer.convert(composer.bounds, to: view).maxY - 8
        statusColumn.frame = CGRect(x: view.bounds.width - width + (width - side) / 2, y: bottom - size.height, width: side, height: size.height)
        statusColumn.layer.cornerRadius = side / 2
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        let bottom = scrollView.contentSize.height + scrollView.adjustedContentInset.bottom - scrollView.bounds.height
        viewportAdjuster.recordOffset(scrollView.contentOffset.y, boundsHeight: scrollView.bounds.height, bottomInset: scrollView.contentInset.bottom)
        defer { refreshJump() }
        // Rows recede under the composer as they pass, tracking every scroll.
        collection.recedeRows()
        // Only the reader's own scrolling changes following or pages history.
        guard scrollView.isTracking || scrollView.isDecelerating else { return }
        // After a jump the window ends before the live end: page newer history instead of following it.
        let nearBottom = scrollView.contentOffset.y >= bottom - 48
        followingTail = nearBottom && !model.chat.hasNewer
        if scrollView.contentOffset.y + scrollView.adjustedContentInset.top < 800 { loadOlder(force: false) }
        if scrollView.contentOffset.y > bottom - 800, live, model.chat.hasNewer, !model.chat.loadingNewer {
            Task { await model.chat.loadNewer() }
        }
    }

    private func loadOlder(force: Bool) {
        let chat = model.chat
        guard live, chat.hasMore, !chat.loadingOlder, !chat.loading, force || chat.olderError == nil else { return }
        Task { await chat.loadOlder() }
    }

    func collectionView(_ collectionView: UICollectionView, willDisplay cell: UICollectionViewCell, forItemAt indexPath: IndexPath) {
        // A row scrolled into view starts from its receded look, not at rest.
        if let cell = cell as? MessageCell {
            cell.recede(collectionView.recedeProgress(rowTop: cell.frame.minY))
            cell.setDisplayed(true)
        }
        guard case let .row(id) = dataSource.itemIdentifier(for: indexPath), arriving.remove(id) != nil else { return }
        (cell as? MessageCell)?.arrive()
    }

    func collectionView(_ collectionView: UICollectionView, didEndDisplaying cell: UICollectionViewCell, forItemAt indexPath: IndexPath) {
        (cell as? MessageCell)?.setDisplayed(false)
    }

    // MARK: Composer

    private let presentations = UIKitPresentations()
    private lazy var rowHost: RowHost = {
        var host = RowHost(chat: model.chat, present: presentHosted) { [weak self] message in
            guard let chat = self?.model.chat else { return }
            Task { _ = await chat.onOpenForward?(message) }
        }
        host.actions = { [weak self] id, picker in self?.openActions(id, picker: picker) }
        host.reactors = { [weak self] id, emoji in self?.presentations.reactors = .init(messageID: id, emoji: emoji) }
        host.openThread = { [weak self] root in
            guard let chat = self?.model.chat else { return }
            Task { await chat.openThread(root) }
        }
        host.prefetchThread = { [weak self] root in
            self?.model.chat.prefetchThread(root)
        }
        let chat = model.chat
        host.openProfiles(model: model, controller: self, messages: { chat.displayedChannelMessages }) { [weak self] target in
            self?.presentations.block = target
        }
        return host
    }()

    /// The long-press sheet for a loaded message; `picker` opens its emoji grid.
    private func openActions(_ id: String, picker: Bool) {
        guard let message = model.chat.messages.first(where: { $0.id == id }), message.call == nil else { return }
        view.endEditing(true)
        if picker {
            let chat = model.chat
            guard chat.canAddReactions else { return }
            present(UIKitHosting.reactionPicker(spaceID: model.conversationSpaceID) { emoji in
                Task { await chat.setReaction(messageID: id, emoji: emoji, active: true) }
            }, animated: true)
        } else {
            presentations.actions = message
        }
    }
    private lazy var voice = UIKitVoiceComposer(chat: model.chat) { [weak self] words in
        self?.composer.insert(words, spaced: true) ?? false
    }
    private var presentHosted: UIKitHosting.Present {
        { [weak self] controller in self?.presentedViewController == nil ? self?.present(controller, animated: false) : nil }
    }

    private func renderComposer() {
        let chat = model.chat
        if isLive, !model.navigationOpen { composer.claimFocus(chat, inThread: false) }
        let name = model.selectedChannel?.name ?? cached?.channelName ?? chat.channelName
        // Without Send messages the composer becomes a muted line.
        let noSend = isLive && !model.previewingChannel && !chat.canSendMessages
        let ready = isLive && chat.canInteract && !model.previewingChannel && !noSend
        composer.showBlocked(noSend ? SpacePermissions.cannotSend(model.account) : nil)
        composer.setAttachAllowed(!isLive || chat.canAttachFiles)
        renderDirectBar()
        let editing = chat.isEditing(inThread: false)
        let editBlocksAttach = chat.editBlocksAttachments(inThread: false)
        let canAttachNow = chat.canAttach && !editBlocksAttach
        composer.configure(
            prompt: editing ? "Edit message" : isLive && (direct || model.visit?.direct == true) ? "Message \(chat.channelName)" : "Message #\(name.lowercased())",
            enabled: ready && !(chat.editingSession(inThread: false)?.saving ?? false),
            hasContent: ready && chat.composerHasContent(inThread: false),
            canSend: ready && chat.canPressSend(inThread: false),
            sending: chat.sending || (chat.editingSession(inThread: false)?.saving ?? false),
            canAttach: canAttachNow,
            attachReason: editBlocksAttach ? "GIF messages can’t include files." : chat.canAttach ? AttachCapacity.hint(chat.attachmentDrafts.count) : chat.attachUnavailableReason,
            canPickExpressions: ready && !(chat.editingSession(inThread: false)?.saving ?? false),
            editing: editing
        )
        composer.show(draft: ready ? chat.draft : "", conversation: chat.editingContext)
        composer.refreshContext()
        composer.textView.pasteAttachments = canAttachNow ? { [weak chat] in chat?.pasteAttachments() ?? false } : nil
        composer.showLinkPreview(ready && !editing ? composerPreview : nil)
        composer.showCount(ready ? chat.draft.unicodeScalars.count : 0)
        composer.showAccessories(ready && UIKitComposerAccessories.shows(chat: chat)
                                 ? composerAccessories : nil)
        composer.showVoice(button: ready && !editing ? voice.button : nil, bar: voice.bar, recording: ready && !editing && voice.showsBar)
        composer.showSchedule(ready && chat.showsSchedule, enabled: chat.canSchedule)
    }

    /// Accept, Decline or Block in a request; Unblock with a blocked peer.
    private func renderDirectBar() {
        let shows = isLive && UIKitDirectBar.shows(model: model)
        let key = shows ? "\(conversationID ?? "")|\(model.previewingChannel)|\(model.selectedDirectMessage?.status == .incoming)" : nil
        guard key != directBarKey else { return }
        directBarKey = key
        directBar.show(shows ? directActions : nil)
        directBar.isHidden = !shows
        composer.isHidden = shows
        composer.accessibilityElementsHidden = shows
        if shows { view.endEditing(true) }
    }

    private func send() {
        let chat = model.chat
        guard isLive, chat.canPressSend(inThread: false) else { return }
        followingTail = true
        CaperHaptics.tap()
        Task { await chat.send() }
    }

    // MARK: Text

    /// The space's member count, under a joined channel's name (SwiftUI's headerSubtitle).
    private func memberSummary(live: Bool, channelID: String?) -> String? {
        guard let detail = live ? model.detail : cached?.detail, detail.space.demo != true, let channelID,
              let channel = detail.channels.first(where: { $0.id == channelID }), channel.joined,
              !live || !model.previewingChannel else { return nil }
        let count = detail.members.count
        return count == 1 ? "1 member" : "\(count) members"
    }

    private var memberCount: Int? {
        guard membersAvailable, let detail = model.detail, detail.space.demo != true, model.selectedChannel?.joined == true else { return nil }
        return detail.members.count
    }

    /// "Offline" or "Connecting…" once the live connection has been down for a second.
    private func renderConnection(_ state: GatewayState) {
        guard state != .connected else {
            connectionTimer?.invalidate(); connectionTimer = nil
            connection.isHidden = true
            return
        }
        connection.text = state == .disconnected ? "Offline" : "Connecting…"
        guard connection.isHidden, connectionTimer == nil else { return }
        connectionTimer = Timer.scheduledTimer(withTimeInterval: 1, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.connectionTimer = nil
                self?.connection.isHidden = self?.model.chat.liveState == .connected
            }
        }
    }
}

/// Timeline items from messages: day dividers, grouping (the same person
/// within minutes reads as one block), and the optimistic pending row.
enum TimelineRows {
    struct Built {
        var items: [ConversationViewController.Item] = []
        var rows: [String: MessageRowState] = [:]
        var days: [String: String] = [:]
        var runs: [String: BlockedRunState] = [:]
    }

    @MainActor static func build(_ messages: [ChatMessage], pending: PendingMessage?, author: ChatAuthor?, viewerID: String?,
                                 focusedID: String?, chat: ChatModel?, error: String?, rejected: Bool, inThread: Bool = false,
                                 blocked: Set<String> = [], revealed: Set<String> = [], newMessagesID: String? = nil,
                                 above: ChatMessage? = nil) -> Built {
        var built = Built()
        var previous: ChatMessage?
        // Runs of blocked authors' messages collapse to one row; a revealed run
        // shows its messages after that row, marked as shown.
        var runStarts: [String: BlockedRunState] = [:]
        var hidden: Set<String> = []
        var shown: Set<String> = []
        for entry in UIKitTimelineEntry.entries(messages, blocked: blocked, viewerID: viewerID, revealed: revealed) where entry.blocked {
            guard let first = entry.messages.first else { continue }
            runStarts[first.id] = BlockedRunState(entry: entry)
            let ids = entry.messages.map(\.id)
            if entry.revealed { shown.formUnion(ids) } else { hidden.formUnion(ids) }
        }
        // A thread passes its shown root: the first reply gets a divider only on another day.
        var dayReference = above
        let context = chat.map { RowContext($0) }
        for (index, message) in messages.enumerated() {
            if dayReference.map({ !NativePresentation.sameDay($0.createdAt, message.createdAt) }) ?? true,
               let label = NativePresentation.dayLabel(message.createdAt) {
                let key = "day-\(message.clientMessageId)"
                built.days[key] = label
                built.items.append(.day(key))
                previous = nil
            }
            dayReference = message
            if let run = runStarts[message.id] {
                built.runs[run.key] = run
                built.items.append(.blocked(run.key))
                previous = nil
            }
            if hidden.contains(message.id) { continue }
            // As SwiftUI: the line breaks grouping on both sides.
            if message.id == newMessagesID {
                built.items.append(.newMessages)
                previous = nil
            }
            let next = index + 1 < messages.count ? messages[index + 1] : nil
            let grouped = NativePresentation.grouped(message, after: previous)
            let continued = next.map {
                runStarts[$0.id] == nil && !hidden.contains($0.id) && $0.id != newMessagesID
                    && NativePresentation.sameDay(message.createdAt, $0.createdAt) && NativePresentation.grouped($0, after: message)
            } ?? false
            built.rows[message.clientMessageId] = MessageRowState(message: message, grouped: grouped, continued: continued, viewerID: viewerID,
                                                                  focused: focusedID == message.id, context: context, inThread: inThread)
            if shown.contains(message.id) { built.rows[message.clientMessageId]?.revealedBlocked = true }
            built.items.append(.row(message.clientMessageId))
            previous = message
        }
        if let pending, built.rows[pending.id] == nil {
            if dayReference.map({ !NativePresentation.sameDay($0.createdAt, pending.createdAt) }) ?? true,
               let label = NativePresentation.dayLabel(pending.createdAt) {
                let key = "day-\(pending.id)"
                built.days[key] = label
                built.items.append(.day(key))
                previous = nil
            }
            let groupedPending = NativePresentation.grouped(pending, author: author, after: previous, inThread: inThread)
            if let last = previous, groupedPending { built.rows[last.clientMessageId]?.continued = true }
            // Read the draft only for a rejected send, so typing doesn't rebuild rows.
            let canEdit = !(rejected && error != nil) || chat.map {
                inThread ? $0.threadDraft.isEmpty && $0.threadAttachmentDrafts.isEmpty : $0.draft.isEmpty && $0.attachmentDrafts.isEmpty
            } ?? true
            built.rows[pending.id] = MessageRowState(pending: pending, author: author, grouped: groupedPending, error: error, rejected: rejected,
                                                     uploadFailed: error != nil && chat?.sendUploadFailed == true, canEdit: canEdit)
            built.items.append(.row(pending.id))
        }
        return built
    }
}
