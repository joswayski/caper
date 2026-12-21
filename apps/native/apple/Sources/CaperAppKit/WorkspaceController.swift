import AppKit
import CaperCore
import QuartzCore

@MainActor final class WorkspaceController: NSViewController, NSTextViewDelegate {
    private let model: AppModel
    private let inThread: Bool
    var showSettings: (() -> Void)?
    var showWhatsNew: (() -> Void)?
    private var presentationParent: NSViewController { parent as? WorkspaceController ?? self }
    private var threadPane: WorkspaceController?
    /// Closing the thread with its button or Escape focuses the composer.
    private var focusAfterThreadClose = false
    private let threadObservation = NativeObservation()
    private var preferredThreadWidth = CGFloat(UserDefaults.standard.object(forKey: "caper.threadPanelWidth") as? Double ?? 400)
    private var threadDragWidth: CGFloat?
    private lazy var threadDivider = NativePanelResizeHandle("Thread width", identifier: "thread-panel-resize", defaultWidth: 400, minimum: 300, widensToLeft: true) { [weak self] width, commit in
        guard let self else { return }
        if commit {
            self.preferredThreadWidth = max(300, width); self.threadDragWidth = nil
            UserDefaults.standard.set(Double(self.preferredThreadWidth), forKey: "caper.threadPanelWidth")
        } else { self.threadDragWidth = width }
        self.view.needsLayout = true
        self.view.layoutSubtreeIfNeeded()
    }
    private var focusedRevision = -1
    private var focusedConversation: String?
    private var visibleReplyIDs: Set<String> = []
    private var composerIdentity: String?
    private let navigationObservation = NativeObservation()
    private let timelineObservation = NativeObservation()
    private let composerObservation = NativeObservation()
    private let statusObservation = NativeObservation()
    private let attachmentObservation = NativeObservation()
    private let forwardingObservation = NativeObservation()
    private let invitationObservation = NativeObservation()
    private let callObservation = NativeObservation()
    /// A ringing DM call, over the top of the stage.
    private lazy var incomingCall = NativeIncomingCallCard(model: model)
    /// Screen shares in your call, above its conversation (not in a thread pane).
    private lazy var screenShares = NativeScreenShares(model: model)
    private lazy var shareCheck = NativeShareCheckCard(model: model)
    private let updateObservation = NativeObservation()
    /// The shipping app's updater; nil in the development host and thread panes.
    var updater: AppUpdater?
    private lazy var navigation = NavigationSidebar(model: model)
    private var preferredSidebarWidth = CGFloat(UserDefaults.standard.object(forKey: "caper.channelSidebarWidth") as? Double ?? 280)
    private var sidebarDragWidth: CGFloat?
    private var sidebarMaximum: CGFloat { max(220, min(440, view.bounds.width - NavigationSidebar.railWidth - 320)) }
    private var navigationWidth: CGFloat { NavigationSidebar.railWidth + min(sidebarMaximum, max(220, sidebarDragWidth ?? preferredSidebarWidth)) }
    private lazy var sidebarResize = NativePanelResizeHandle("Channel sidebar width", identifier: "channel-sidebar-resize", defaultWidth: 280, widensToLeft: false) { [weak self] width, commit in
        guard let self else { return }
        if commit {
            self.preferredSidebarWidth = width; self.sidebarDragWidth = nil
            UserDefaults.standard.set(Double(width), forKey: "caper.channelSidebarWidth")
        } else { self.sidebarDragWidth = width }
        self.view.needsLayout = true
        self.view.layoutSubtreeIfNeeded()
    }
    private lazy var dialogs = AppKitWorkspacePresenter(model: model)
    private lazy var media = AppKitMediaPresenter(model: model, parent: presentationParent)
    private lazy var pins = AppKitPinsPresenter(model: model)
    private lazy var picker = AppKitComposerPicker(model: model, inThread: inThread)
    private lazy var voiceComposer = AppKitVoiceComposer(chat: model.chat, inThread: inThread, editor: composer) { [weak self] in self?.submit() }
    private var wasRecording = false
    private lazy var members = MemberPanel(model: model)
    private lazy var profiles = AppKitProfilePresenter(model: model)
    private lazy var reactionTooltip = AppKitReactionTooltipPresenter(model: model)
    private var membersPreference: Bool?
    /// A thread beside the conversation takes the member column's place: opening
    /// one hides the list, and closing it brings the list back unless the reader
    /// showed or hid it meanwhile. It never changes `membersPreference`.
    private var membersHiddenByThread = false
    private var preferredMembersWidth = CGFloat(UserDefaults.standard.object(forKey: "caper.membersWidth") as? Double ?? 220)
    private var membersDragWidth: CGFloat?
    private lazy var membersResize = NativePanelResizeHandle("Member list width", identifier: "members-panel-resize", defaultWidth: 220, widensToLeft: true) { [weak self] width, commit in
        guard let self else { return }
        if commit {
            self.preferredMembersWidth = width; self.membersDragWidth = nil
            UserDefaults.standard.set(Double(width), forKey: "caper.membersWidth")
        } else { self.membersDragWidth = width }
        self.view.needsLayout = true
        self.view.layoutSubtreeIfNeeded()
    }
    private let headerDivider = NativeView(NativeStyle.border)
    private lazy var searchShortcutBadge: NSTextField = {
        let kbd = PassthroughLabel(labelWithString: "⌘F")
        kbd.font = NativeStyle.font(11.5)
        kbd.textColor = NativeStyle.muted
        kbd.alignment = .center
        kbd.wantsLayer = true
        kbd.layer?.cornerRadius = CaperTheme.Radius.small
        kbd.layer?.backgroundColor = NativeStyle.raised.cgColor
        kbd.layer?.borderWidth = 1
        kbd.layer?.borderColor = NativeStyle.border.cgColor
        return kbd
    }()
    private lazy var searchButton: NativeButton = {
        let button = NativeButton("Search") { [weak self] in
            self?.toggleSearch()
        }
        button.image = NSImage(systemSymbolName: "magnifyingglass", accessibilityDescription: nil)
        button.imagePosition = .imageLeading
        button.alignment = .left
        button.font = NativeStyle.font(13.5)
        button.contentInset(12, trailing: 44)
        button.mutesAtRest = true
        button.contentTintColor = NativeStyle.muted
        button.setAccessibilityLabel("Search")
        button.layer?.cornerRadius = CaperTheme.Radius.control
        button.layer?.backgroundColor = NativeStyle.composer.cgColor
        button.layer?.borderWidth = 1
        button.layer?.borderColor = NativeStyle.border.cgColor
        button.addSubview(searchShortcutBadge)
        return button
    }()
    private var searchBackdrop: NSButton?
    private var searchController: SearchViewController?
    private lazy var pinsButton: NativeButton = NativeButton.icon("Pins", symbol: "pin") { [weak self] in
        guard let self else { return }
        self.picker.close(restoringFocus: false)
        self.pins.show(from: self.pinsButton, composer: self.composer) { close in
            PinsViewController(model: self.model, configure: { [weak self] in self?.configurePin($0) },
                react: { [weak self] id, emoji in
                    guard let self, let message = self.model.chat.displayedPins.first(where: { $0.id == id }) else { return }
                    self.messageAction(message, action: .reaction(emoji), anchor: self.pinsButton)
                }, close: close)
        }
    }
    private lazy var membersToggle = NativeButton.icon("Show members", symbol: "person.2") { [weak self] in
        guard let self else { return }
        self.membersPreference = self.members.isHidden
        self.membersHiddenByThread = false
        self.view.needsLayout = true
    }
    /// A group DM's settings (name, members, Leave group), where a channel's member toggle sits.
    private lazy var groupSettings = NativeButton.icon(GroupDirect.settingsTitle, symbol: "person.3") { [weak self] in
        guard let self, let conversation = self.model.selectedDirectMessage, conversation.group != nil else { return }
        self.dialogs.show(.groupSettings(conversation.id), in: self)
    }
    /// A DM's Call, left of Pins: "2 in call · Join" while others are in it.
    private lazy var callButton = NativeButton.icon("Start a call", symbol: "phone") { [weak self] in
        guard let self, let channel = self.model.directCallChannel else { return }
        ChannelVoiceAction(model: self.model, channel: channel).join()
    }
    /// A feedback visit's Close: back to the conversation shown before it.
    private lazy var closeVisit = NativeButton.icon("Close conversation", symbol: "xmark") { [weak self] in
        guard let self else { return }; Task { await self.model.closeVisit() }
    }
    private lazy var stage = AppKitFileDropView(model: model, inThread: inThread)
    private let timeline = MessageTimeline(frame: .zero)
    private let emptyState = NativeView(.clear)
    private lazy var emptyCaper: AppKitSquishyCaperView = {
        let view = AppKitSquishyCaperView()
        view.isActive = false
        view.isHidden = true
        view.onReportSquishes = { [weak model] squishes, flings in
            model?.reportSquishes(squishes: squishes, flings: flings)
        }
        return view
    }()
    private let emptyTitle = NativeStyle.label("", size: 16, bold: true)
    private let emptyNote = NativeStyle.label("", size: 12)
    /// Primary CTA on the empty stage or solo empty channel:
    /// Message <owner>, Create your first space, or Invite people.
    private lazy var emptyAction = NativeButton("", primary: true) { [weak self] in
        guard let self else { return }
        if self.model.chat.channelID == nil && self.model.selectedDirectMessageID == nil && self.model.visit == nil {
            if self.model.spaces.isEmpty {
                self.dialogs.show(.createSpace, in: self)
            } else {
                Task { await self.model.messageSpaceOwner() }
            }
        } else if self.model.soloSpaceCanInvite, let spaceID = self.model.detail?.space.id {
            self.dialogs.show(.invitePeople(spaceID: spaceID, channelID: self.model.chat.channelID), in: self)
        }
    }
    private var shownEmptyCaperKey: String?
    /// Under the status row and composer, which float over the timeline's end.
    private let backdrop = AppKitComposerBackdrop()
    /// Under the status row while someone types, so messages pass behind its label.
    private let typingBackdrop = AppKitTypingBackdrop()
    private let header = NativeStyle.label("", size: 16, bold: true)
    /// Clickable peer name dropdown in a 1:1 DM header (Invite to space / Block / Unblock).
    private lazy var headerMenuButton: NativeButton = {
        let button = NativeButton("") { [weak self] in self?.showDirectHeaderMenu() }
        button.font = NativeStyle.font(16, bold: true)
        button.image = NSImage(systemSymbolName: "chevron.down", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 11, weight: .semibold))
        button.imagePosition = .imageTrailing
        button.contentInset(8)
        button.isHidden = true
        button.setAccessibilityIdentifier("dm-header-menu")
        return button
    }()
    private let status = NativeStyle.label("", size: 12)
    /// Web's bouncing dots, leading the status row while someone types.
    private let typingDots = AppKitTypingDots()
    /// The status row's frame from layout; the label steps right of the dots.
    private var statusFrame = NSRect.zero
    private var announcedTyping = ""
    private let composer = ComposerTextView()
    /// The composer's own undo history, cleared whenever its text is replaced
    /// (another conversation's draft, a send): Undo never edits text it didn't type.
    private let composerUndo = UndoManager()
    private let composerScroll = NSScrollView()
    /// Web's message field: one top-lit box, without a border or ring, holding
    /// attach, the editor, and the GIF, emoji, microphone and send tools.
    private let composerField = AppKitComposerField()
    private var laidOutEditorHeight: CGFloat = 0
    private let attachmentScroll = NSScrollView()
    private var attachmentTray: AppKitAttachmentSurface?
    private var replyDraft: AppKitAttachmentSurface?
    private var linkPreview: AppKitAttachmentSurface?
    private lazy var back = NativeButton("Back to channel") { [weak self] in self?.closeThread() }
    private lazy var threadSubButton: NativeButton = NativeButton("") { [weak self] in
        self?.model.chat.toggleThreadSubscription()
    }
    private lazy var broadcast: NativeButton = NativeButton("") { [weak self] in
        guard let self else { return }; self.model.chat.threadBroadcast = self.broadcast.state == .on
    }
    /// At the end of a detached window's history, clear of the toast over it.
    private lazy var newer = NativeButton("Load newer messages") { [weak self] in
        guard let self else { return }
        Task {
            if self.inThread { await self.model.chat.loadThread(newer: true) }
            else { await self.model.chat.loadNewer() }
        }
    }
    /// A detached window's Jump to latest: reloads the latest page and lands at its end.
    private func returnToLatest() {
        let context = dialogs.messageContext, root = model.chat.threadRootID
        let conversation = dialogs.conversationContext
        Task {
            if self.inThread { await self.model.chat.loadThread() }
            else { await self.model.chat.retryLoad() }
            guard self.inThread ? self.dialogs.messageContext == context && self.model.chat.threadRootID == root
                : self.dialogs.conversationContext == conversation else { return }
            guard self.inThread ? self.model.chat.threadError == nil : !self.model.chat.loadFailed else { return }
            self.model.chat.focusedMessageID = nil
            self.timeline.showLatest()
        }
    }
    /// "You’re viewing older messages", centered over the history just above
    /// the composer while the reader is up in a live history (counting other
    /// people's new messages), or always in a detached window.
    private lazy var jumpToLatest = JumpToLatestToast { [weak self] in
        guard let self else { return }
        if self.timeline.live { self.timeline.jumpToLatest() } else { self.returnToLatest() }
        self.focusComposer()
    }
    /// Web's "3 unread messages" over the history's top (`UnreadBanner`),
    /// in the channel's history only.
    private lazy var unreadBanner = UnreadBannerStrip(
        jump: { [weak self] in self?.jumpToUnread() },
        read: { [weak self] in self?.markUnreadRead() })
    /// The divider's index among the shown messages (nil while not loaded),
    /// how many show, and the banner the reader dismissed in this conversation.
    private var unreadDividerIndex: Int?
    private var unreadRows = 0
    private var unreadDismissed: (conversation: String, key: String)?
    private var uploadConversationID: String?
    private var voicePreviewChecked = false
    private lazy var browse = NativeButton.icon("Browse channels", symbol: "sidebar.left") { [weak self] in
        self?.model.navigationOpen = true
    }
    private lazy var attach = NativeButton.icon("Attach files", symbol: "plus") { [weak self] in self?.showAttachMenu() }
    private lazy var emoji: NativeButton = NativeButton.icon("Insert emoji", symbol: "face.smiling") { [weak self] in
        guard let self else { return }; self.picker.emoji(from: self.emoji, composer: self.composer)
    }
    private lazy var gif: NativeButton = NativeButton("GIF") { [weak self] in
        guard let self else { return }; self.picker.gifs(from: self.gif, composer: self.composer)
    }
    private let counter = NativeStyle.label("", size: 10)
    private lazy var directBar = DirectConversationBar(model: model)
    private let suggestions = ComposerSuggestions()
    private var suggestionsDismissed = false
    private let formatToolbar = AppKitFormatToolbar()
    private var formatToolbarDismissed = false
    private var formattingDraft = false
    /// The text and mentions the draft was last highlighted for. Highlighting
    /// re-lays out the whole draft, and moving the caret (or the selection
    /// change that comes with each keystroke) changes neither. Any edit
    /// clears it, since replacing text resets its attributes even when the
    /// text comes out the same.
    private var highlighted: (text: String, source: MentionSource)?
    private struct SuggestionRefreshKey: Equatable {
        let text: String
        let selection: NSRange
        let mentions: MentionSource
        let editable: Bool
        let fieldHidden: Bool
        let focused: Bool
        let hasMarkedText: Bool
        let dismissed: Bool
        let formatDismissed: Bool
        let selectingDeletion: Bool
    }
    private var lastSuggestionRefreshKey: SuggestionRefreshKey?
    private var lastDraftSuggestionState: (text: String, selection: NSRange)?
    /// The style web carries between typed keys (shared/messages/composer.rs).
    private var typing = ComposerTyping()
    private lazy var send = NativeButton("Send") { [weak self] in self?.submit() }
    /// Schedule message, beside the composer's tools while there is something
    /// to send and no reply is set (the conversation's composer only).
    private lazy var schedule = NativeButton.icon("Schedule message", symbol: "clock") { [weak self] in self?.showSchedulePicker() }
    /// The conversation's pending and failed scheduled messages: shows and
    /// hides their list under it, open when the conversation opens.
    private lazy var scheduledBar = NativeButton("") { [weak self] in self?.toggleScheduledList() }
    private lazy var scheduledList = AppKitScheduledList(chat: model.chat)
    /// The bar's trailing chevron, pointing up while the list is open, as web's.
    private let scheduledChevron = NSImageView()
    private var scheduledListOpen = true
    private var scheduledListChannel: String?
    /// `ChatModel.scheduledFromComposer` last seen: a change opens the list.
    private var scheduledFromComposer = 0
    private var joiningChannelID: String?
    private lazy var join = NativeButton("Join channel", primary: true) { [weak self] in
        guard let self, self.joiningChannelID == nil, let channel = self.model.selectedChannel else { return }
        self.joiningChannelID = channel.id; self.updateComposer()
        Task {
            do { try await self.model.joinChannel(channel) }
            catch {
                if self.model.selectedChannelID == channel.id { self.model.navigationError = NativePresentation.errorMessage(error) }
            }
            self.joiningChannelID = nil; self.updateComposer()
        }
    }
    private lazy var retry = NativeButton("Retry") { [weak self] in
        guard let self else { return }
        Task {
            if self.inThread, self.model.chat.threadError != nil { await self.model.chat.loadThread() }
            else if self.model.chat.loadFailed { await self.model.chat.retryLoad() }
            else if self.model.chat.olderError != nil { await self.model.chat.loadOlder() }
            else if self.model.chat.sessionError != nil { await self.model.chat.retrySession() }
            else { await self.model.chat.send(inThread: self.inThread, retryPending: true) }
        }
    }
    private lazy var editRejected = NativeButton("Edit rejected message") { [weak self] in
        _ = self?.model.chat.discardRejected(edit: true)
    }

    init(model: AppModel, inThread: Bool = false) {
        self.model = model; self.inThread = inThread; super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func loadView() { view = AppKitWorkspaceContainer() }
    override func viewDidLoad() {
        super.viewDidLoad()
        if inThread { view.addSubview(stage) }
        else { [navigation, stage, members, threadDivider, membersResize, sidebarResize].forEach { view.addSubview($0) } }
        if inThread { view.setAccessibilityIdentifier("thread-pane") }
        [timeline, emptyState, backdrop, typingBackdrop, jumpToLatest, unreadBanner, headerDivider, header, headerMenuButton, browse, searchButton, callButton, pinsButton, membersToggle, closeVisit, groupSettings, back, threadSubButton, broadcast, typingDots, status, retry, editRejected, attachmentScroll, composerField, attach, composerScroll, emoji, gif, voiceComposer.button, voiceComposer.bar, send, counter, join, directBar, suggestions, formatToolbar].forEach { stage.addSubview($0) }
        stage.addSubview(schedule, positioned: .below, relativeTo: send)
        stage.addSubview(scheduledBar, positioned: .below, relativeTo: suggestions)
        stage.addSubview(scheduledList, positioned: .below, relativeTo: suggestions)
        scheduledList.isHidden = true
        schedule.isHidden = true
        schedule.setAccessibilityIdentifier("schedule-message")
        scheduledBar.isHidden = true
        scheduledBar.setAccessibilityIdentifier("scheduled-messages-bar")
        scheduledBar.font = NativeStyle.font(12)
        scheduledBar.image = NSImage(systemSymbolName: "clock", accessibilityDescription: nil)
        scheduledBar.imagePosition = .imageLeading
        scheduledBar.contentInset(10)
        scheduledChevron.symbolConfiguration = .init(pointSize: 10, weight: .semibold)
        scheduledChevron.contentTintColor = NativeStyle.muted
        scheduledChevron.isHidden = true
        scheduledBar.addSubview(scheduledChevron)
        emptyState.isHidden = true
        emptyState.setAccessibilityElement(false)
        voiceComposer.barHeightChanged = { [weak self] in self?.view.needsLayout = true }
        emptyTitle.alignment = .center
        emptyTitle.lineBreakMode = .byWordWrapping
        emptyTitle.maximumNumberOfLines = 0
        emptyNote.alignment = .center
        emptyNote.textColor = NativeStyle.muted
        emptyNote.lineBreakMode = .byWordWrapping
        emptyNote.maximumNumberOfLines = 0
        let canInvite = model.soloSpaceCanInvite && model.detail?.space.id != nil
        emptyAction.title = canInvite ? "Invite people" : ""
        emptyAction.setAccessibilityLabel(emptyAction.title)
        emptyAction.isHidden = !canInvite
        [emptyCaper, emptyTitle, emptyNote, emptyAction].forEach { emptyState.addSubview($0) }
        browse.setAccessibilityIdentifier("open-navigation")
        searchButton.setAccessibilityIdentifier("channel-search")
        searchButton.toolTip = "Search (⌘F)"
        searchButton.isHidden = inThread
        pinsButton.setAccessibilityIdentifier("channel-pins")
        pinsButton.isHidden = inThread
        callButton.setAccessibilityIdentifier("dm-call")
        callButton.font = NativeStyle.font(12, bold: true)
        callButton.isHidden = true
        timeline.inThread = inThread
        if inThread { timeline.setAccessibilityIdentifier("thread-timeline"); timeline.setAccessibilityLabel("Thread replies") }
        back.isHidden = !inThread; back.font = NativeStyle.font(11, bold: true)
        back.setAccessibilityIdentifier("close-thread")
        threadSubButton.isHidden = true
        threadSubButton.imagePosition = .imageOnly
        threadSubButton.setAccessibilityIdentifier("thread-subscription")
        broadcast.isHidden = !inThread; broadcast.setButtonType(.switch)
        broadcast.font = NativeStyle.font(11); broadcast.layer?.backgroundColor = NSColor.clear.cgColor
        broadcast.setAccessibilityIdentifier("thread-broadcast")
        newer.font = NativeStyle.font(11)
        jumpToLatest.setAccessibilityIdentifier(inThread ? "thread-jump-toast" : "jump-toast")
        jumpToLatest.button.setAccessibilityIdentifier(inThread ? "thread-jump-to-latest" : "jump-to-latest")
        timeline.jumpChanged = { [weak self] in self?.updateJumpToLatest() }
        timeline.dividerChanged = { [weak self] in self?.updateUnreadBanner() }
        newer.setAccessibilityIdentifier(inThread ? "load-newer-replies" : "load-newer-messages")
        attachmentScroll.drawsBackground = false
        attachmentScroll.hasVerticalScroller = true
        attachmentScroll.autohidesScrollers = true
        attachmentScroll.isHidden = true
        attach.setAccessibilityIdentifier("attach-files-button")
        emoji.setAccessibilityIdentifier("composer-emoji")
        gif.setAccessibilityIdentifier("composer-gif")
        gif.setAccessibilityLabel("Send a GIF"); gif.toolTip = "GIFs and stickers"
        gif.hoverChanged = { [weak self] hovered in if hovered { self?.picker.warmGifs() } }
        gif.title = ""
        gif.image = Self.gifBadgeImage()
        gif.imagePosition = .imageOnly
        gif.mutesAtRest = true
        gif.contentTintColor = NativeStyle.muted
        gif.layer?.backgroundColor = NSColor.clear.cgColor
        counter.setAccessibilityIdentifier("composer-counter")
        counter.alignment = .center
        join.setAccessibilityIdentifier("join-channel")
        if !inThread {
            navigation.closeNavigation = { [weak self] in self?.model.navigationOpen = false }
            navigation.show = { [weak self] item in
                guard let self else { return }; self.dialogs.show(item, in: self)
            }
            navigation.showSettings = { [weak self] in self?.showSettings?() }
            navigation.showWhatsNew = { [weak self] in self?.showWhatsNew?() }
            navigation.showActivity = { [weak self] in
                guard let self else { return }
                self.picker.close(restoringFocus: false)
                self.threadPane?.picker.close(restoringFocus: false)
                self.pins.close(restoringFocus: false)
                self.threadPane?.pins.close(restoringFocus: false)
                self.reactionTooltip.close()
                self.threadPane?.reactionTooltip.close()
                self.dialogs.activityInbox(in: self)
            }
            navigation.leaveChannel = { [weak self] channel in
                guard let self else { return }; self.dialogs.leaveChannel(channel, in: self)
            }
            navigation.block = { [weak self] target in self?.confirmBlock(target) }
            directBar.block = { [weak self] target in self?.confirmBlock(target) }
            directBar.changed = { [weak self] in self?.view.needsLayout = true }
            members.close = { [weak self] in
                self?.membersPreference = false
                self?.membersHiddenByThread = false
                self?.view.needsLayout = true
                self?.focusComposer()
            }
            members.focusComposer = { [weak self] in self?.focusComposer() }
            members.openProfile = { [weak self] member, view in
                self?.profiles.show(member: member, relativeTo: view.bounds, of: view)
            }
        }
        dialogs.focusComposer = { [weak self] in self?.focusComposer() }
        profiles.focusComposer = { [weak self] in self?.focusComposer() }
        timeline.typeToCompose = { [weak self] event in
            guard let self, self.focusComposer() else { return false }
            self.composer.keyDown(with: event); return true
        }
        profiles.requestBlock = { [weak self] target in self?.confirmBlock(target) }
        timeline.openAuthor = { [weak self] author, view in
            self?.profiles.show(author: author, relativeTo: view.bounds, of: view)
        }
        timeline.hoverAuthor = { [weak self] author, entered, view in
            self?.profiles.hover(author: author, entered: entered, relativeTo: view.bounds, of: view)
        }
        timeline.openMention = { [weak self] mention, view, rect in
            self?.profiles.show(mention: mention, relativeTo: rect, of: view)
        }
        timeline.openMessageLink = { [weak self] url in self?.model.openMessageLink(url) ?? false }
        membersToggle.setAccessibilityIdentifier("toggle-members")
        membersToggle.mutesAtRest = false
        closeVisit.setAccessibilityIdentifier("feedback-visit-close"); closeVisit.isHidden = true
        groupSettings.setAccessibilityIdentifier("group-settings"); groupSettings.isHidden = true
        status.textColor = NativeStyle.muted
        composer.textContainer?.replaceLayoutManager(DraftLinkLayoutManager())
        composer.layoutManager?.delegate = composer.composerGlyphs
        composer.font = NativeStyle.font(14)
        composer.textColor = NativeStyle.text
        composer.insertionPointColor = NativeStyle.text
        composer.drawsBackground = false
        composer.backgroundColor = .clear
        composer.isRichText = false
        composer.allowsUndo = true
        composer.attachmentDropDestination = stage
        stage.acceptedDrop = { [weak self] in
            guard let self, self.composer.isEditable else { return }
            self.view.window?.makeFirstResponder(self.composer)
        }
        composer.updateDragTypeRegistration()
        // One line sits centred in the field's 40-point inner row.
        composer.textContainerInset = NSSize(width: 0, height: max(4, floor((40 - draftLineHeight) / 2)))
        composer.composerGlyphs.fixedLine = draftLine
        composer.isHorizontallyResizable = false
        composer.isVerticallyResizable = true
        composer.autoresizingMask = [.width]
        composer.textContainer?.widthTracksTextView = true
        composer.setAccessibilityLabel(inThread ? "Reply to thread" : "Message")
        composer.setAccessibilityIdentifier(inThread ? "thread-composer" : "message-composer")
        composer.delegate = self
        composer.handleKey = { [weak self] in self?.handleComposerKey($0) == true }
        composer.formatSelection = { [weak self] in self?.formatDraft($0) }
        composer.pasteAttachments = { [weak self] in
            guard let self, self.composer.isEditable else { return false }
            return self.model.chat.pasteAttachments(inThread: self.inThread)
        }
        composer.focusChanged = { [weak self] focused in
            guard let self else { return }
            if focused { self.refreshSuggestions() } else { self.suggestions.update(nil); self.formatToolbar.dismiss() }
        }
        composer.setAccessibilityHelp("Return sends. Shift-Return adds a new line. Use arrows and Return or Tab to choose a suggestion; Escape dismisses.")
        suggestions.accept = { [weak self] in self?.acceptSuggestion($0) }
        formatToolbar.formatAction = { [weak self] in self?.formatDraft($0) }
        composerScroll.documentView = composer
        composerScroll.hasVerticalScroller = true
        composerScroll.autohidesScrollers = true
        composerScroll.drawsBackground = false
        applyComposerChrome()
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleThemeChange),
            name: CaperThemeStore.didChangeNotification,
            object: nil
        )
        send.setAccessibilityIdentifier(inThread ? "thread-send" : "send-message")
        // The paper plane's weight sits up and right of its box: nudge it to look centred.
        if let plane = NSImage(systemSymbolName: "paperplane.fill", accessibilityDescription: nil) {
            let nudged = NSImage(size: plane.size, flipped: false) { rect in
                plane.draw(in: rect.offsetBy(dx: -1, dy: -1)); return true
            }
            nudged.isTemplate = true
            send.image = nudged
        }
        send.imagePosition = .imageOnly
        send.layer?.cornerRadius = 16; send.layer?.masksToBounds = false
        retry.setAccessibilityIdentifier(inThread ? "thread-retry" : "conversation-retry")
        timeline.loadOlder = { [weak self] in
            guard let self else { return }
            Task {
                if self.inThread { await self.model.chat.loadThread(older: true) }
                else { await self.model.chat.loadOlder() }
            }
        }
        timeline.makeAttachments = { [weak self] message in self?.media.messageAttachments(message) }
        timeline.makeReply = { [weak self] message in self?.media.replyContext(message) }
        timeline.makePendingAttachments = { [weak self] pending in self?.media.pendingAttachments(pending) }
        timeline.makePendingReply = { [weak self] pending in self?.media.pendingReply(pending) }
        timeline.pendingAction = { [weak self] pending, action in
            guard let self, self.model.chat.pendingMessage?.id == pending.id else { return }
            switch action {
            case .retry:
                Task { await self.model.chat.send(inThread: pending.threadRootId != nil, retryPending: true) }
            case .edit:
                _ = self.model.chat.discardRejected(edit: true)
            case .dismiss:
                _ = self.model.chat.discardRejected()
            }
        }
        if inThread {
            timeline.visibleMessagesChanged = { [weak self] ids in
                guard let self, self.inThread, self.visibleReplyIDs != ids else { return }
                self.visibleReplyIDs = ids
                // Model observations never run inside the timeline's layout pass.
                DispatchQueue.main.async { [weak self] in self?.acknowledgeVisibleThread() }
            }
        }
        timeline.messageMenu = { [weak self] message, anchor in self?.messageMenu(message, anchor: anchor) }
        timeline.messageAction = { [weak self] message, action, anchor in self?.messageAction(message, action: action, anchor: anchor) }
        timeline.prefetchThread = { [weak self] message in
            self?.model.chat.prefetchThread(message.threadRootId ?? message.id)
        }
        timeline.hoverReaction = { [weak self] message, emoji, entered, anchor in
            guard let self else { return }
            self.reactionTooltip.hover(message, emoji: emoji, entered: entered, from: anchor, in: self.stage)
        }
        timeline.dismissHover = { [weak self] in
            self?.reactionTooltip.close()
            self?.profiles.dismissHover()
        }
        picker.onReactionTargetChanged = { [weak self] id in
            self?.timeline.setActiveMessageID(id)
        }
        timeline.react = { [weak self] id, emoji in
            guard let self,
                  let message = self.model.chat.displayedMessages.first(where: { $0.id == id }) else { return }
            self.messageAction(message, action: .reaction(emoji), anchor: self.timeline)
        }
        navigationObservation.start { [weak self] in
            guard let self else { return }
            self.browse.setAccessibilityValue(self.model.navigationOpen ? "Open" : "Closed")
            let chat = self.model.chat
            // A visit reads as "#plans · Studio" or "Alice & Bob", as on iPhone and web.
            self.header.stringValue = self.inThread ? "Thread"
                : self.model.visit.map { FeedbackInbox.title(channelName: chat.channelName, spaceName: chat.spaceName, direct: $0.direct) }
                ?? self.model.selectedDirectMessage?.title ?? "# \(chat.channelName)"
            self.header.setAccessibilityLabel(self.model.visit != nil && !self.inThread ? "Visiting \(self.header.stringValue)" : self.header.stringValue)
            let hasDirectMenu = !self.inThread && !self.directHeaderMenuItems().isEmpty
            self.header.isHidden = hasDirectMenu
            self.headerMenuButton.isHidden = !hasDirectMenu
            if hasDirectMenu {
                self.headerMenuButton.title = self.header.stringValue
                self.headerMenuButton.setAccessibilityLabel("\(self.header.stringValue) options")
            }
            self.back.title = self.model.selectedDirectMessageID == nil ? "Back to channel" : "Back to conversation"
            self.back.setAccessibilityLabel(self.back.title)
            if self.inThread, self.model.account != nil, let sub = chat.threadSubscription {
                let following = sub.isFollowing
                self.threadSubButton.isHidden = false
                self.threadSubButton.isEnabled = !chat.threadSubscriptionSaving
                self.threadSubButton.image = NSImage(systemSymbolName: following ? "bell" : "bell.slash", accessibilityDescription: nil)
                self.threadSubButton.toolTip = following ? "Mute thread" : "Follow thread"
                self.threadSubButton.setAccessibilityLabel(following ? "Mute thread" : "Follow thread")
            } else {
                self.threadSubButton.isHidden = true
            }
            if !self.inThread, !self.voicePreviewChecked, self.model.detail != nil {
                self.voicePreviewChecked = true
                // The runtime guard permits explicitly labelled loopback fixtures only.
                DispatchQueue.main.async { [weak self] in
                    guard let self else { return }; CaperRuntime.showVoiceRosterPreview(self.model)
                }
            }
            let conversationID = self.model.selectedDirectMessageID ?? self.model.selectedChannelID
            if self.uploadConversationID != conversationID {
                self.picker.close(restoringFocus: false)
                self.uploadConversationID = conversationID
                if !self.inThread { Task {
                    async let uploads: Void = self.model.chat.checkUploadAvailability()
                    async let klipy: Void = self.model.chat.checkKlipyAvailability()
                    _ = await (uploads, klipy)
                } }
            }
            self.view.needsLayout = true
        }
        timelineObservation.start { [weak self] in
            guard let self else { return }
            let chat = self.model.chat
            guard !self.inThread || chat.threadRootID != nil else { return }
            self.timeline.canLoadOlder = self.inThread ? chat.threadHasMore && !chat.threadLoading && chat.threadError == nil
                : chat.hasMore && !chat.loading && !chat.loadingOlder && chat.olderError == nil
            let root = self.inThread ? chat.threadRootID : nil
            let visible: [ChatMessage]
            if self.inThread {
                let ids = Set(chat.threadMessages.map(\.id))
                let projected = chat.displayedMessages
                visible = (root.flatMap { id in projected.first { $0.id == id }.map { [$0] } } ?? [])
                    + projected.filter { ids.contains($0.id) }
            } else {
                // Not displayedChannelMessages: that drops deleted rows, but the
                // Mac timeline keeps them as tombstones (c66f9d206), and a deleted
                // root keeps "View thread" to its replies (6b99a6a3f).
                let ids = Set(chat.channelMessages.map(\.id))
                visible = chat.displayedMessages.filter { ids.contains($0.id) }
            }
            let identity = [self.dialogs.conversationContext, root ?? "channel"].joined(separator: ":")
            let newMessagesID = self.inThread ? nil : self.model.channelNewMessagesDividerID()
            self.timeline.newMessagesID = newMessagesID
            self.unreadDividerIndex = newMessagesID.flatMap { id in visible.firstIndex { $0.id == id } }
            self.unreadRows = visible.count
            // A window detached from the live end (after a jump) always shows
            // the toast, whose Jump to latest reloads the latest page.
            self.timeline.live = !(self.inThread ? chat.threadHasNewer : chat.hasNewer)
            let pending = chat.pendingMessage.flatMap { $0.threadRootId == root ? $0 : nil }
            let pendingError = pending != nil ? chat.error : nil
            let sendRejected = pending != nil && chat.sendRejected
            let sendUploadFailed = pending != nil && chat.sendUploadFailed
            // Read the draft only for a rejected send, so typing does not rebuild rows.
            let canEditPending = !(sendRejected && pendingError != nil) || (self.inThread
                ? chat.threadDraft.isEmpty && chat.threadAttachmentDrafts.isEmpty
                : chat.draft.isEmpty && chat.attachmentDrafts.isEmpty)
            self.timeline.update(visible, conversationID: identity,
                viewerID: chat.viewerID, blocked: chat.blockedAuthorIDs,
                pending: pending, pendingAuthor: pending != nil ? chat.currentAuthor : nil,
                pendingError: pendingError, sendRejected: sendRejected,
                sendUploadFailed: sendUploadFailed, canEditPending: canEditPending,
                canInteract: chat.canInteract, reactionErrors: chat.reactionErrors, pinErrors: chat.pinErrors, pendingPins: chat.pendingPins,
                unreadThreads: chat.unreadThreadRoots,
                canReact: chat.canAddReactions, canReply: chat.canSendMessages)
            self.timeline.setEditingMessageID(chat.composerEdit?.message.id)
            self.updateUnreadBanner()
            self.updateEmptyState(visible: visible, pending: pending)
            if let id = chat.focusedMessageID, self.focusedRevision != chat.focusRevision || self.focusedConversation != identity,
               visible.contains(where: { $0.id == id }) {
                self.focusedRevision = chat.focusRevision; self.focusedConversation = identity
                self.timeline.focusMessage(id)
            }
            DispatchQueue.main.async { [weak self] in self?.acknowledgeVisibleThread() }
        }
        composerObservation.start { [weak self] in self?.updateComposer() }
        statusObservation.start { [weak self] in self?.updateStatus() }
        attachmentObservation.start(reading: { [weak self] in
            guard let self else { return false }
            let chat = self.model.chat
            return !self.model.previewingChannel && chat.canSendMessages && (self.model.selectedDirectMessage.map { $0.status != .incoming && !$0.blocked } ?? true)
                && !self.voiceComposer.isRecording
                && (self.voiceComposer.hasNotice || (self.inThread ? !chat.threadAttachmentDrafts.isEmpty || chat.threadAttachmentNotice != nil
                    : !chat.attachmentDrafts.isEmpty || chat.attachmentNotice != nil))
        }, update: { [weak self] visible in
            guard let self else { return }
            if visible, self.attachmentTray == nil {
                let tray = self.media.composerAttachments(inThread: self.inThread)
                tray.heightChanged = { [weak self] in self?.view.needsLayout = true }
                self.attachmentTray = tray
                self.attachmentScroll.documentView = tray
            } else if !visible {
                self.attachmentScroll.documentView = nil
                self.attachmentTray = nil
            }
            self.attachmentScroll.isHidden = !visible
            self.view.needsLayout = true
        })
        if !inThread {
            if let updater {
                updateObservation.start(reading: { updater.controls }) { [weak self] in self?.navigation.updates = $0 }
            }
            callObservation.start { [weak self] in self?.updateCallButton() }
            stage.addSubview(screenShares, positioned: .above, relativeTo: timeline)
            screenShares.changed = { [weak self] in self?.view.needsLayout = true }
            view.addSubview(incomingCall)
            view.addSubview(shareCheck)
            invitationObservation.start(reading: { [weak self] in
                (self?.model.notificationInvitation?.id, self?.model.notificationChannelInvitation?.id,
                 self?.model.deliverableInviteLink?.id, self?.model.officialSpaceOffer?.space?.id)
            }, update: { [weak self] _ in
                guard let self else { return }; self.dialogs.presentInvitations(in: self)
            })
            threadObservation.start(reading: { [weak self] in self?.model.chat.threadRootID }, update: { [weak self] root in
                self?.updateThreadPane(root)
            })
            forwardingObservation.start(reading: { [weak self] in
                (self?.model.chat.forwardTarget?.id, self?.model.chat.forwardConversationTarget?.id)
            }, update: { [weak self] targets in
                guard let self else { return }
                if targets.0 != nil || targets.1 != nil {
                    self.picker.close(restoringFocus: false)
                    self.threadPane?.picker.close(restoringFocus: false)
                    self.pins.close()
                    self.threadPane?.pins.close()
                }
                self.dialogs.presentForwarding(in: self)
            })
        }
    }

    override func viewDidDisappear() {
        super.viewDidDisappear()
        voiceComposer.synchronize(visible: false)
        picker.close(restoringFocus: false)
        pins.close(restoringFocus: false)
        reactionTooltip.close()
    }

    override func viewDidAppear() {
        super.viewDidAppear()
        updateComposer()
    }

    private func updateThreadPane(_ root: String?) {
        pins.close(restoringFocus: false)
        let requested = focusAfterThreadClose; focusAfterThreadClose = false
        if root != nil, threadPane == nil {
            // Above 760 the thread opens beside the conversation; folded layouts are unchanged.
            if view.bounds.width > 760, !members.isHidden { membersHiddenByThread = true }
            let pane = WorkspaceController(model: model, inThread: true)
            addChild(pane)
            view.addSubview(pane.view, positioned: .below, relativeTo: members)
            threadPane = pane
            if !CaperAccessibility.reduceMotion {
                let fade = CABasicAnimation(keyPath: "opacity")
                fade.fromValue = 0; fade.toValue = 1; fade.duration = 0.14
                fade.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
                pane.view.layer?.add(fade, forKey: "entrance")
            }
        } else if root == nil, let pane = threadPane {
            let returnFocus = (view.window?.firstResponder as? NSView).map { $0.isDescendant(of: pane.view) } == true
            pane.voiceComposer.synchronize(visible: false)
            pane.picker.close(restoringFocus: false)
            pane.view.removeFromSuperview(); pane.removeFromParent()
            threadPane = nil
            membersHiddenByThread = false
            stage.isHidden = false
            updateComposer()
            model.threadVisibilityChanged(rootID: nil, seq: nil)
            if returnFocus || requested { focusComposer() }
        }
        view.needsLayout = true
    }

    private func closeThread() {
        picker.close(restoringFocus: false)
        // The channel's controller removes the pane; it focuses its composer.
        (inThread ? parent as? WorkspaceController : self)?.focusAfterThreadClose = true
        model.chat.closeThread()
    }

    /// Returns keyboard focus to this pane's composer when something over the
    /// conversation closes, as on web. A narrow layout that shows only the
    /// thread hands off to the thread's composer.
    @discardableResult private func focusComposer() -> Bool {
        if stage.isHidden, let threadPane { return threadPane.focusComposer() }
        guard composer.isEditable, !stage.isHiddenOrHasHiddenAncestor, !dialogs.isPresenting,
              let window = view.window, window.isKeyWindow, window.attachedSheet == nil else { return false }
        return window.makeFirstResponder(composer)
    }

    private func acknowledgeVisibleThread() {
        guard inThread else { return }
        let chat = model.chat
        let reply = !chat.threadHasNewer && !chat.threadLoading && view.window != nil && !view.isHiddenOrHasHiddenAncestor
            ? chat.threadMessages.last(where: { visibleReplyIDs.contains($0.id) }) : nil
        if chat.visibleThreadReply?.rootID != reply?.threadRootId || chat.visibleThreadReply?.seq != reply?.seq {
            model.threadVisibilityChanged(rootID: reply?.threadRootId, seq: reply?.seq)
        }
    }

    private func focusComposerIfRequested() {
        let chat = model.chat
        guard composer.isEditable, !stage.isHiddenOrHasHiddenAncestor,
              let request = chat.composerFocusRequest(inThread: inThread), let window = view.window else { return }
        if window.makeFirstResponder(composer) { chat.consumeComposerFocus(request) }
    }

    override func viewDidLayout() {
        super.viewDidLayout()
        let previousStage = stage.frame
        let wasHidden = stage.isHidden
        let width = view.bounds.width, height = view.bounds.height
        let narrow = !inThread && width <= 760
        if !inThread, model.narrowLayout != narrow {
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                self.model.narrowLayout = self.view.bounds.width <= 760
            }
        }
        let browsing = narrow && model.navigationOpen
        let navigationWidth = narrow ? 0 : self.navigationWidth
        let docked = !narrow && width - navigationWidth >= 540
        let hasMembers = !inThread && model.selectedDirectMessageID == nil && model.visit == nil
        let visible = hasMembers && !browsing && !(narrow && model.previewingChannel) && !membersHiddenByThread && (membersPreference ?? docked)
        if !visible { membersDragWidth = nil }
        let maximum = min(440, max(220, width - navigationWidth - (docked ? 320 : 64)))
        // Clamping a small window never overwrites the user's saved width.
        let memberWidth = narrow ? min(280, width - 64) : min(maximum, max(220, membersDragWidth ?? preferredMembersWidth))
        if inThread { stage.frame = view.bounds }
        else {
            navigation.narrow = narrow
            let navigationWasHidden = navigation.isHidden
            navigation.isHidden = narrow && !browsing
            navigation.frame = NSRect(x: 0, y: 0, width: narrow ? width : navigationWidth, height: height)
            if browsing && navigationWasHidden && !CaperAccessibility.reduceMotion {
                let fade = CABasicAnimation(keyPath: "opacity")
                fade.fromValue = 0; fade.toValue = 1; fade.duration = 0.14
                fade.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
                navigation.layer?.add(fade, forKey: "entrance")
            }
            sidebarResize.isHidden = narrow
            sidebarResize.frame = NSRect(x: navigationWidth - 8, y: 0, width: 8, height: height)
            sidebarResize.update(width: navigationWidth - NavigationSidebar.railWidth, maximum: sidebarMaximum)
            // Like shipping SwiftUI, only the viewport breakpoint folds the
            // channel. The same controllers survive every width and retain drafts.
            let available = max(0, width - navigationWidth - (visible && docked ? memberWidth : 0))
            let split = !narrow
            if threadPane == nil || !split { threadDragWidth = nil }
            let maximumThreadWidth = min(600, available - min(300, available / 2))
            let minimumThreadWidth = min(300, maximumThreadWidth)
            let threadWidth: CGFloat = threadPane == nil ? 0 : split ? min(maximumThreadWidth, max(minimumThreadWidth, threadDragWidth ?? preferredThreadWidth)) : available
            stage.isHidden = browsing || (threadPane != nil && !split)
            stage.frame = NSRect(x: navigationWidth, y: 0, width: max(0, available - (split ? threadWidth : 0)), height: height)
            if let pane = threadPane {
                let wasCovered = pane.view.isHidden
                pane.view.isHidden = browsing
                pane.view.frame = NSRect(x: navigationWidth + available - threadWidth, y: 0, width: threadWidth, height: height)
                if wasCovered != browsing {
                    DispatchQueue.main.async { [weak pane] in pane?.updateComposer(); pane?.acknowledgeVisibleThread() }
                }
            }
            threadDivider.isHidden = threadPane == nil || !split
            threadDivider.frame = NSRect(x: navigationWidth + available - threadWidth, y: 0, width: 8, height: height)
            threadDivider.update(width: threadWidth, maximum: maximumThreadWidth, minimum: minimumThreadWidth)
            members.frame = NSRect(x: width - memberWidth, y: docked ? 0 : 50, width: memberWidth, height: height - (docked ? 0 : 50))
            members.setVisible(visible)
            membersResize.isHidden = !visible || narrow
            membersResize.frame = NSRect(x: members.frame.minX, y: members.frame.minY, width: 8, height: members.frame.height)
            membersResize.update(width: memberWidth, maximum: maximum)
        }
        if stage.isHidden != wasHidden {
            // Ending a recording publishes model state, never during layout.
            DispatchQueue.main.async { [weak self] in self?.updateComposer() }
        }
        if let focused = view.window?.firstResponder as? NSView, focused.isDescendant(of: view), focused.isHiddenOrHasHiddenAncestor {
            view.window?.makeFirstResponder(nil)
        }
        if stage.frame != previousStage || stage.isHidden { reactionTooltip.close() }
        let center = stage.bounds.width
        let compactBack = center < 300
        back.title = compactBack ? "" : (model.selectedDirectMessageID == nil ? "Back to channel" : "Back to conversation")
        back.image = compactBack ? NSImage(systemSymbolName: "chevron.left", accessibilityDescription: nil) : nil
        back.imagePosition = compactBack ? .imageOnly : .noImage
        back.frame = NSRect(x: center - (compactBack ? 48 : 170), y: 10, width: compactBack ? 28 : 150, height: 28)
        let subW: CGFloat = (inThread && !threadSubButton.isHidden) ? 32 : 0
        threadSubButton.frame = NSRect(x: back.frame.minX - 6 - subW, y: 10, width: subW, height: 28)
        browse.isHidden = !narrow || inThread
        browse.frame = NSRect(x: 12, y: 8, width: 32, height: 32)
        membersToggle.frame = NSRect(x: center - 48, y: 8, width: 32, height: 32)
        membersToggle.isHidden = !hasMembers
        // A visit has no member list; its Close takes that place.
        closeVisit.isHidden = inThread || model.visit == nil
        closeVisit.frame = membersToggle.frame
        groupSettings.isHidden = inThread || model.visit != nil || model.selectedDirectMessage?.group == nil
        groupSettings.frame = membersToggle.frame
        let trailingAction = !membersToggle.isHidden || !closeVisit.isHidden || !groupSettings.isHidden
        pinsButton.frame = NSRect(x: center - (trailingAction ? 88 : 48), y: 8, width: 32, height: 32)
        let callWidth: CGFloat = callButton.isHidden || inThread ? 0
            : callButton.imagePosition == .imageOnly ? 32 : ceil(callButton.fittingSize.width) + 16
        callButton.frame = NSRect(x: pinsButton.frame.minX - 8 - callWidth, y: 8, width: callWidth, height: 32)
        searchButton.isHidden = inThread || model.account == nil || model.visit != nil
        let searchAnchorX = callWidth > 0 ? callButton.frame.minX : pinsButton.frame.minX
        let headerLeft: CGFloat = browse.isHidden ? 20 : 52
        let trailingReserved: CGFloat = (inThread ? (compactBack ? 56 : 175) + (subW > 0 ? subW + 8 : 0) : trailingAction ? 100 : 60) + (callWidth > 0 ? callWidth + 8 : 0)
        let maxHeaderWithoutSearch = max(0, center - headerLeft - trailingReserved)
        let titleNatural: CGFloat = headerMenuButton.isHidden
            ? ceil(header.fittingSize.width)
            : ceil(headerMenuButton.fittingSize.width)
        let cappedTitle = min(max(60, titleNatural), max(60, maxHeaderWithoutSearch * 0.42))
        let wideAvail = (searchAnchorX - 10) - (headerLeft + cappedTitle + 16)
        let headerAvailable: CGFloat
        headerDivider.frame = NSRect(x: 0, y: 47, width: center, height: 1)
        let searchLabel: String = {
            if model.selectedDirectMessageID != nil { return "Search direct messages" }
            if let name = model.detail?.space.name, !name.isEmpty { return "Search \(name)" }
            return "Search"
        }()
        if searchButton.isHidden {
            headerAvailable = maxHeaderWithoutSearch
            searchButton.frame = .zero
            searchShortcutBadge.isHidden = true
        } else if wideAvail >= 140 {
            let searchLeft = headerLeft + cappedTitle + 16
            let searchWidth = max(140, (searchAnchorX - 10) - searchLeft)
            headerAvailable = cappedTitle
            let showBadge = searchWidth >= 210
            searchButton.title = searchWidth >= 200 ? searchLabel : "Search"
            searchButton.contentInset(12, trailing: showBadge ? 44 : 12)
            searchButton.imagePosition = .imageLeading
            searchButton.alignment = .left
            searchButton.layer?.backgroundColor = NativeStyle.composer.cgColor
            searchButton.layer?.borderWidth = 1
            searchButton.layer?.borderColor = NativeStyle.border.cgColor
            searchButton.frame = NSRect(x: searchLeft, y: 7, width: searchWidth, height: 34)
            searchShortcutBadge.isHidden = !showBadge
            if showBadge {
                let badgeW: CGFloat = 28
                let badgeH: CGFloat = 20
                searchShortcutBadge.frame = NSRect(x: searchWidth - badgeW - 8, y: (34 - badgeH) / 2, width: badgeW, height: badgeH)
                searchShortcutBadge.layer?.backgroundColor = NativeStyle.raised.cgColor
                searchShortcutBadge.layer?.borderColor = NativeStyle.border.cgColor
                searchShortcutBadge.textColor = NativeStyle.muted
            }
        } else {
            let searchWidth: CGFloat = 34
            headerAvailable = max(0, maxHeaderWithoutSearch - (searchWidth + 8))
            searchButton.title = ""
            searchButton.contentInset(0, trailing: 0)
            searchButton.imagePosition = .imageOnly
            searchButton.alignment = .center
            searchButton.layer?.backgroundColor = NSColor.clear.cgColor
            searchButton.layer?.borderWidth = 0
            searchButton.frame = NSRect(x: searchAnchorX - 8 - searchWidth, y: 7, width: searchWidth, height: 34)
            searchShortcutBadge.isHidden = true
        }
        searchButton.alphaValue = searchController == nil ? 1 : 0
        if let backdrop = searchBackdrop, let panel = searchController?.view {
            backdrop.frame = stage.bounds
            layoutSearchPanel(panel)
        }
        header.frame = NSRect(x: headerLeft, y: 14, width: headerAvailable, height: 26)
        let menuWidth = min(headerAvailable + 16, ceil(headerMenuButton.fittingSize.width))
        headerMenuButton.frame = NSRect(x: headerLeft - 8, y: 9, width: max(0, menuWidth), height: 32)
        membersToggle.setAccessibilityLabel(visible ? "Hide members" : "Show members")
        membersToggle.toolTip = visible ? "Hide members" : "Show members"
        membersToggle.contentTintColor = visible ? NativeStyle.accent : NativeStyle.muted
        let base = height - (broadcast.isHidden ? 0 : 28)
        let stackedActions = center < 250
        // Web's field: 16 above the panel's bottom, 42 tall for one line, the
        // tools inside its bottom edge. Keep the bottom inset fixed even when
        // the character counter appears so typing past 3,000 chars never shifts the input.
        let fieldBottom = base - 16
        let toolSide: CGFloat = 32, toolGap: CGFloat = 6, toolStep = toolSide + toolGap
        let fieldX: CGFloat = 20, fieldWidth = max(0, center - 40), fieldRight = fieldX + fieldWidth
        let toolRows: CGFloat = stackedActions ? 74 : 0
        var editorX = fieldX + 43, editorRight = fieldRight - 1
        // Only a thread has Send reply, and only with something to send; otherwise
        // the microphone takes its place and the editor its space.
        let rightEdge = fieldRight - 6 - toolSide
        let voiceX = send.isHidden ? rightEdge : rightEdge - toolStep
        if stackedActions {
            attach.frame.origin.x = fieldX + 6
            gif.frame.origin.x = fieldX + 6 + toolStep
            emoji.frame.origin.x = gif.isHidden ? fieldX + 6 + toolStep : fieldX + 6 + toolStep * 2
            send.frame.origin.x = rightEdge
            voiceComposer.button.frame.origin.x = voiceX
            schedule.frame.origin.x = voiceX - toolStep
            // The draft starts in line with the attach glyph below it.
            editorX = fieldX + 10; editorRight = fieldRight - 6
        } else {
            attach.frame.origin.x = fieldX + 5
            send.frame.origin.x = rightEdge
            voiceComposer.button.frame.origin.x = voiceX
            schedule.frame.origin.x = voiceComposer.button.frame.minX - toolStep
            emoji.frame.origin.x = (schedule.isHidden ? voiceComposer.button.frame.minX : schedule.frame.minX) - toolStep
            gif.frame.origin.x = emoji.frame.minX - toolStep
            editorRight = (gif.isHidden ? emoji.frame.minX : gif.frame.minX) - 8
        }
        composerScroll.frame = NSRect(x: editorX, y: composerScroll.frame.minY, width: max(0, editorRight - editorX), height: max(1, composerScroll.frame.height))
        composer.frame.size.width = composerScroll.contentSize.width
        laidOutEditorHeight = editorContentHeight()
        let editorHeight = min(laidOutEditorHeight, max(40, min(318, height * 0.4) - toolRows))
        let fieldHeight = max(42, editorHeight + 2 + toolRows)
        composerField.frame = NSRect(x: fieldX, y: fieldBottom - fieldHeight, width: fieldWidth, height: fieldHeight)
        // The 4 points the field's ring used to take still separate it from what stacks above.
        let fieldTop = composerField.frame.minY - 4
        composerScroll.frame = NSRect(x: editorX, y: composerField.frame.minY + 1, width: max(0, editorRight - editorX), height: fieldHeight - 2 - toolRows)
        composer.frame.size.width = composerScroll.contentSize.width
        composer.minSize = NSSize(width: 0, height: composerScroll.contentSize.height)
        // Centered in a one-line field; bottom-aligned once the draft wraps, so
        // they stay on its last line.
        let oneLine = editorHeight < draftLineHeight * 2 + composer.textContainerInset.height * 2
        let toolY = stackedActions || !oneLine ? fieldBottom - 37 : (fieldBottom - fieldHeight / 2 - toolSide / 2).rounded()
        let toolSize = NSSize(width: toolSide, height: toolSide)
        send.frame.origin.y = toolY; send.frame.size = toolSize
        schedule.frame.origin.y = toolY; schedule.frame.size = toolSize
        voiceComposer.button.frame.origin.y = toolY; voiceComposer.button.frame.size = toolSize
        if stackedActions {
            for tool in [attach, gif, emoji] { tool.frame.origin.y = toolY - 36; tool.frame.size = toolSize }
        } else {
            for tool in [attach, gif, emoji] { tool.frame.origin.y = toolY; tool.frame.size = toolSize }
        }
        // Live dictation's words sit above the controls.
        let recordingHeight: CGFloat = 42
        voiceComposer.bar.frame = NSRect(x: fieldX, y: fieldBottom - recordingHeight, width: fieldWidth, height: recordingHeight)
        let composerTop = composerField.isHidden && !voiceComposer.bar.isHidden ? voiceComposer.bar.frame.minY : fieldTop
        let attachmentHeight = attachmentTray?.height(for: max(1, center - 40)) ?? 0
        let trayHeight = min(attachmentHeight, max(80, height * 0.3))
        let quoteHeight = replyDraft?.height(for: max(1, center - 40)) ?? 0
        // The link card sits on the composer and ends with its own 8pt gap; the tray stacks above it.
        let linkHeight = linkPreview?.height(for: max(1, center - 40)) ?? 0
        linkPreview?.frame = NSRect(x: 20, y: composerTop - linkHeight, width: center - 40, height: linkHeight)
        let aboveLink = composerTop - linkHeight
        let trayGap: CGFloat = trayHeight > 0 ? 8 : 0
        attachmentScroll.frame = NSRect(x: 20, y: aboveLink - trayGap - trayHeight, width: center - 40, height: trayHeight)
        attachmentTray?.frame = NSRect(x: 0, y: 0, width: center - 40, height: attachmentHeight)
        let quoteBottom = trayHeight > 0 ? attachmentScroll.frame.minY - 8 : aboveLink
        replyDraft?.frame = NSRect(x: 20, y: quoteBottom - quoteHeight, width: center - 40, height: quoteHeight)
        let recoveryHeight: CGFloat = editRejected.isHidden ? 0 : 34
        // A channel's typing row sits snugly over the composer (16pt + 2pt breathing room);
        // a thread, or a row holding Retry, keeps a 22pt row.
        let roomyStatus = inThread || !retry.isHidden
        let statusHeight: CGFloat = roomyStatus ? 22 : 16
        // Directly over the field, the row takes the 4 points its ring used
        // to, as web's typing row sits 2 above the field: the field then has
        // as much room above it as below.
        // The scheduled bar sits on top of what stacks over the field, its open list under it.
        let barHeight: CGFloat = scheduledBar.isHidden ? 0 : 32
        let listHeight: CGFloat = scheduledList.isHidden ? 0 : scheduledList.height(for: max(1, center - 40))
        let listBlock: CGFloat = listHeight > 0 ? listHeight + 4 : 0
        let barY = quoteBottom - quoteHeight - recoveryHeight - listBlock - barHeight
        scheduledBar.frame = NSRect(x: 20, y: barY,
                                    width: min(max(0, center - 40), ceil(scheduledBar.fittingSize.width) + 20), height: 28)
        scheduledChevron.frame = NSRect(x: scheduledBar.bounds.width - 32, y: 8, width: 12, height: 12)
        scheduledList.frame = NSRect(x: 20, y: barY + barHeight, width: max(0, center - 40), height: listHeight)
        let stackTop = barY
        let ringOverlap: CGFloat = stackTop == fieldTop && !composerField.isHidden ? 4 : 0
        // A preview has no composer: Join channel takes the field's place on the
        // right, and the status row's explanation is centred on it, as web's bar.
        let previewJoin = !join.isHidden
        let joinWidth = min(max(124, ceil(join.fittingSize.width) + 28), max(0, center - 40))
        join.frame = NSRect(x: center - 20 - joinWidth, y: (composerField.frame.midY - 19).rounded(), width: joinWidth, height: 38)
        let statusY = previewJoin ? (join.frame.midY - statusHeight / 2).rounded()
            : directBar.isHidden ? stackTop + ringOverlap - (roomyStatus ? 24 : 18) : height - max(138, directBar.preferredHeight(width: center - 40) + 32) + 6
        let sharesHeight = inThread ? 0 : screenShares.height(width: center, available: height)
        if !inThread { screenShares.frame = NSRect(x: 0, y: 48, width: center, height: sharesHeight) }
        let top: CGFloat = 48 + sharesHeight
        // The timeline runs on to the pane's bottom, under the status row and
        // composer, and reserves what they cover at its end.
        timeline.frame = NSRect(x: 0, y: top, width: center, height: max(0, height - top))
        timeline.bottomReserve = max(0, height - max(top, previewJoin ? join.frame.minY - 8 : statusY))
        layoutEmptyState()
        // Solid from the input's midline (or the direct-message bar's), easing out above it.
        let solidTop = max(top, (directBar.isHidden ? stackTop : statusY + statusHeight) + ComposerBackdrop.sink)
        backdrop.frame = NSRect(x: 0, y: solidTop - ComposerBackdrop.fade, width: center, height: max(0, height - solidTop + ComposerBackdrop.fade))
        statusFrame = NSRect(x: 20, y: statusY, width: max(0, center - (retry.isHidden ? 40 : 116) - (previewJoin ? joinWidth + 12 : 0)), height: statusHeight)
        placeStatus()
        // The status row's own band, the timeline's width: eases in smoothly
        // above the row and runs continuously down into the composer's solid
        // zone so scrolled messages never peek through between them.
        let typingTop = max(top, statusY - ComposerBackdrop.typingAbove)
        let typingBottom = max(statusY + statusHeight, solidTop)
        typingBackdrop.frame = NSRect(x: 0, y: typingTop, width: center, height: max(0, typingBottom - typingTop))
        directBar.frame = NSRect(x: 20, y: status.frame.maxY, width: center - 40, height: max(0, height - status.frame.maxY - 8))
        counter.frame = NSRect(x: 20, y: fieldBottom, width: center - 40, height: 16)
        // A checkbox toggles only on its box and title, so its frame (and the
        // accessibility frame pointer clients aim at) must not run past them.
        broadcast.frame = NSRect(x: 20, y: height - 26, width: min(center - 40, broadcast.fittingSize.width), height: 22)
        layoutSuggestions()
        layoutFormatToolbar()
        retry.frame = NSRect(x: (previewJoin ? join.frame.minX - 12 : center - 20) - 64, y: previewJoin ? join.frame.midY - 12 : statusY, width: 64, height: 24)
        layoutJumpToLatest()
        layoutUnreadBanner()
        editRejected.frame = NSRect(x: 20, y: quoteBottom - quoteHeight - recoveryHeight, width: min(200, center - 40), height: 30)
        if !inThread {
            // A ringing DM call, centred near the top of the window, over the workspace (a dialog covers it).
            let size = NativeIncomingCallCard.size
            let cardWidth = min(size.width, max(0, view.bounds.width - 24))
            incomingCall.frame = NSRect(x: (view.bounds.width - cardWidth) / 2, y: 12, width: cardWidth, height: size.height)
            let checkSize = NativeShareCheckCard.size
            let checkWidth = min(checkSize.width, max(0, view.bounds.width - 24))
            shareCheck.frame = NSRect(x: (view.bounds.width - checkWidth) / 2, y: incomingCall.isHidden ? 12 : incomingCall.frame.maxY + 8,
                                      width: checkWidth, height: checkSize.height)
        }
        focusComposerIfRequested()
    }

    /// A callable DM's Call: an icon, or "2 in call · Join" while others are in
    /// its call and you are not; hidden while you are in (or joining) it.
    private func updateCallButton() {
        let channel = inThread ? nil : model.directCallChannel
        let action = channel.map { ChannelVoiceAction(model: model, channel: $0) }
        let hidden = action == nil || action?.here == true
        if callButton.isHidden != hidden { callButton.isHidden = hidden }
        if let channel, let action, !hidden {
            let others = VoicePresentation.occupants(model, channelID: channel.id).count
            let label = others > 0 ? "Join the call, \(DirectCall.inCall(others))" : DirectCall.callTitle(channel.name)
            callButton.title = others > 0 ? "\(DirectCall.inCall(others)) · Join" : ""
            callButton.imagePosition = others > 0 ? .imageLeading : .imageOnly
            callButton.mutesAtRest = others == 0
            callButton.contentTintColor = others > 0 ? NativeStyle.voiceSessionGreen : NativeStyle.muted
            callButton.isEnabled = model.pendingVoiceChannelID == nil && model.voiceAvailable(in: channel) != false
            callButton.setAccessibilityLabel(label)
            callButton.toolTip = action.switches ? "\(label) (leaves your current call)" : label
        }
        view.needsLayout = true
    }

    private func updateEmptyState(visible: [ChatMessage], pending: PendingMessage?) {
        let chat = model.chat
        guard !inThread else {
            emptyCaper.isActive = false
            emptyState.isHidden = true
            return
        }
        if chat.channelID == nil && model.selectedDirectMessageID == nil && model.visit == nil {
            let key = "space:\(model.selectedSpaceID ?? "none")"
            if shownEmptyCaperKey != key {
                shownEmptyCaperKey = key
                emptyCaper.reset(error: false)
            }
            emptyCaper.isHidden = false
            emptyCaper.isActive = true
            let noSpaces = model.spaces.isEmpty
            let manage = model.can(Permission.manageChannels)
            // A space with nothing to browse points people at whoever can add channels (web).
            let noChannels = model.spaceHasNoChannels
            let owner = noChannels && !manage ? model.spaceOwner : nil
            emptyTitle.stringValue = noSpaces ? "Start a conversation" : noChannels ? "No channels yet" : "No joined channels"
            emptyTitle.textColor = NativeStyle.text
            emptyTitle.isHidden = false
            emptyNote.stringValue = noSpaces
                ? "Create a space for your people, or start a direct message."
                : noChannels
                    ? (manage ? "Create a channel to start a conversation." : "Ask \(model.spaceOwner?.displayName ?? "the space owner") to create one.")
                    : (manage ? "Browse channels or create one to start a conversation." : "Browse channels to find a conversation, or accept a private channel invitation.")
            emptyNote.textColor = NativeStyle.muted
            emptyNote.isHidden = false
            emptyAction.title = noSpaces ? "Create your first space" : (owner.map { "Message \($0.displayName)" } ?? "")
            emptyAction.setAccessibilityLabel(emptyAction.title)
            emptyAction.isHidden = !noSpaces && owner == nil
            emptyState.isHidden = false
            layoutEmptyState()
            return
        }
        guard visible.isEmpty, pending == nil, !chat.loading, !chat.loadFailed, chat.error == nil,
              !chat.hasMore, !chat.hasNewer, let channelID = chat.channelID else {
            emptyCaper.isActive = false
            emptyState.isHidden = true
            return
        }
        if shownEmptyCaperKey != channelID {
            shownEmptyCaperKey = channelID
            emptyCaper.reset(error: false)
        }
        let canInvite = model.soloSpaceCanInvite && model.detail?.space.id != nil
        emptyAction.title = canInvite ? "Invite people" : ""
        emptyAction.setAccessibilityLabel(emptyAction.title)
        emptyAction.isHidden = !canInvite
        emptyCaper.isHidden = false
        emptyCaper.isActive = true
        if let conversation = model.selectedDirectMessage, conversation.isSelf(accountID: model.account?.id) {
            emptyTitle.stringValue = ""
            emptyTitle.isHidden = true
            emptyNote.stringValue = "You can message yourself here to keep notes, reminders, and ideas."
            emptyNote.isHidden = false
        } else {
            emptyTitle.stringValue = "No messages yet."
            emptyTitle.textColor = NativeStyle.text
            emptyTitle.isHidden = false
            emptyNote.stringValue = model.selectedDirectMessageID == nil
                ? "Start the conversation in #\(chat.channelName.lowercased())."
                : FeedbackInbox.emptyDirectNote(model.selectedDirectMessage, name: chat.channelName)
            emptyNote.textColor = NativeStyle.muted
            emptyNote.isHidden = false
        }
        emptyState.isHidden = false
        layoutEmptyState()
    }

    private func layoutEmptyState() {
        guard !emptyState.isHidden else { return }
        // Centred in the part of the history the composer leaves visible.
        var area = timeline.frame
        area.size.height = max(0, area.height - timeline.bottomReserve)
        let maxTextWidth = max(120, min(360, area.width - 48))
        let caperSide: CGFloat = emptyCaper.isHidden ? 0 : 140
        let titleHeight: CGFloat = emptyTitle.isHidden ? 0 : ceil(emptyTitle.sizeThatFits(NSSize(width: maxTextWidth, height: 200)).height)
        let noteHeight: CGFloat = emptyNote.isHidden ? 0 : ceil(emptyNote.sizeThatFits(NSSize(width: maxTextWidth, height: 200)).height)
        let caperGap: CGFloat = caperSide > 0 ? 4 : 0
        let titleGap: CGFloat = !emptyTitle.isHidden && !emptyNote.isHidden ? 6 : 0
        let actionSize = emptyAction.isHidden ? .zero : NSSize(width: min(maxTextWidth, ceil(emptyAction.intrinsicContentSize.width) + 24), height: 32)
        let actionGap: CGFloat = emptyAction.isHidden ? 0 : 14
        let totalHeight = caperSide + caperGap + titleHeight + titleGap + noteHeight + actionGap + actionSize.height
        let boxWidth = max(caperSide, maxTextWidth)
        let boxX = area.minX + floor((area.width - boxWidth) / 2)
        let boxY = area.minY + floor(max(0, (area.height - totalHeight) / 2))
        emptyState.frame = NSRect(x: boxX, y: boxY, width: boxWidth, height: totalHeight)
        var y: CGFloat = 0
        if !emptyCaper.isHidden {
            emptyCaper.frame = NSRect(x: floor((boxWidth - caperSide) / 2), y: y, width: caperSide, height: caperSide)
            y += caperSide + caperGap
        }
        if !emptyTitle.isHidden {
            emptyTitle.frame = NSRect(x: 0, y: y, width: boxWidth, height: titleHeight)
            y += titleHeight + titleGap
        }
        if !emptyNote.isHidden {
            emptyNote.frame = NSRect(x: 0, y: y, width: boxWidth, height: noteHeight)
            y += noteHeight
        }
        if !emptyAction.isHidden {
            emptyAction.frame = NSRect(x: floor((boxWidth - actionSize.width) / 2), y: y + actionGap, width: actionSize.width, height: actionSize.height)
        }
    }

    private func updateComposer() {
        let chat = model.chat
        if inThread { directBar.isHidden = true } else { directBar.update() }
        let root = inThread ? chat.threadRootID : nil
        let identity = [dialogs.messageContext, root ?? "channel"].joined(separator: ":")
        let sameComposer = composerIdentity == identity
        if composerIdentity != identity {
            picker.close(restoringFocus: false)
            pins.close(restoringFocus: false)
            composerIdentity = identity
            typing.end()
            composer.unmarkText()
            suggestionsDismissed = false
        }
        let draft = inThread ? chat.threadDraft : chat.draft
        if composer.string != draft, !composer.hasMarkedText() {
            typing.end()
            highlighted = nil
            lastSuggestionRefreshKey = nil
            lastDraftSuggestionState = nil
            composer.string = draft
            composerUndo.removeAllActions()
            composer.setSelectedRange(NSRange(location: composer.string.utf16.count, length: 0))
            composer.needsDisplay = true
            relayoutIfDraftResized()
        }
        composer.placeholder = inThread ? "Reply to thread…"
            : model.visit?.direct == true ? "Message \(chat.channelName)"
            : "Message \(model.selectedDirectMessage?.title ?? "#\(chat.channelName)")"
        // VoiceOver reads the drawn placeholder too, naming where a message goes.
        composer.setAccessibilityPlaceholderValue(composer.placeholder)
        let ready = !inThread || (root != nil && !chat.threadLoading)
        // Without Send messages the composer gives way to a muted line in the status row.
        let hidden = model.previewingChannel || !directBar.isHidden || !chat.canSendMessages
        voiceComposer.synchronize(visible: ready && !hidden && chat.canInteract && view.window != nil && !stage.isHiddenOrHasHiddenAncestor)
        let recording = voiceComposer.isRecording
        // Done's words stay in the bar until they reach the draft, which stays
        // editable (hidden) meanwhile: the bar and the draft swap once.
        let barShown = voiceComposer.showsBar
        let restoreFocus = wasRecording && !barShown && sameComposer
            && (view.window?.firstResponder as? NSView).map { $0 === voiceComposer.bar || $0.isDescendant(of: voiceComposer.bar) } == true
        let startedRecording = recording && !wasRecording
        wasRecording = barShown
        pinsButton.isEnabled = pins.isAvailable
        // Typing goes on while a message is in flight; Return queues the next one behind it.
        composer.isEditable = !recording && ready && directBar.isHidden && chat.canInteract && chat.canSendMessages && !chat.sendRejected
            && (chat.sending || chat.pendingMessage == nil)
            && !(chat.editingSession(inThread: inThread)?.saving ?? false)
        send.isEnabled = !recording && ready && directBar.isHidden && chat.canInteract && chat.canPressSend(inThread: inThread)
        let sendLabel = chat.sending ? "Sending…" : inThread ? "Send reply" : "Send"
        send.title = ""
        send.setAccessibilityLabel(sendLabel); send.toolTip = sendLabel
        // As web: a soft chalk glow when there is something to send, not a solid fill.
        let glow = NativeStyle.text
        send.layer?.backgroundColor = (send.isEnabled ? glow.withAlphaComponent(0.09) : .clear).cgColor
        send.layer?.borderWidth = send.isEnabled ? 1 : 0
        send.layer?.borderColor = glow.withAlphaComponent(0.24).cgColor
        send.layer?.shadowColor = glow.cgColor; send.layer?.shadowOffset = .zero; send.layer?.shadowRadius = 6
        send.layer?.shadowOpacity = send.isEnabled ? 0.3 : 0
        send.contentTintColor = send.isEnabled ? NativeStyle.text : NativeStyle.muted
        composerScroll.isHidden = hidden || barShown
        if composerField.isHidden != composerScroll.isHidden {
            composerField.isHidden = composerScroll.isHidden
            view.needsLayout = true
        }
        let editing = chat.isEditing(inThread: inThread)
        voiceComposer.button.isHidden = hidden || barShown
        if voiceComposer.bar.isHidden == barShown {
            voiceComposer.bar.isHidden = !barShown
        }
        // Return sends in the channel's composer, as on web, Windows and Linux,
        // so it has no Send button; a thread keeps Send reply, and editing
        // always shows Save changes so keyboard and pointer users have both.
        let hideSend = composerScroll.isHidden || (!inThread && !editing) || !chat.composerHasContent(inThread: inThread)
        if send.isHidden != hideSend {
            send.isHidden = hideSend
            view.needsLayout = true
            if !hideSend { SendArrival.play(send) }
        }
        if editing {
            send.setAccessibilityLabel("Save changes")
            send.toolTip = "Save changes"
            send.isEnabled = chat.canPressSend(inThread: inThread)
        } else {
            send.setAccessibilityLabel(inThread ? "Send reply" : "Send message")
            send.toolTip = inThread ? "Send reply" : "Send message"
        }
        // Schedule message now lives inside the `+` menu instead of a separate clock button.
        if !schedule.isHidden {
            schedule.isHidden = true
            view.needsLayout = true
        }
        // A scheduled forward's "Scheduled for …" shows on the bar for a
        // moment, then its summary; the composer's own show in the list.
        let barTitle = inThread || hidden ? nil
            : chat.scheduleNotice ?? ScheduleTime.barTitle(chat.scheduledHere, now: Date(), in: .current)
        if scheduledBar.isHidden != (barTitle == nil) { scheduledBar.isHidden = barTitle == nil; view.needsLayout = true }
        if let barTitle, scheduledBar.title != barTitle {
            scheduledBar.title = barTitle; scheduledBar.setAccessibilityLabel(barTitle); view.needsLayout = true
        }
        if !inThread {
            if chat.channelID != scheduledListChannel { scheduledListChannel = chat.channelID; scheduledListOpen = true }
            if chat.scheduledFromComposer != scheduledFromComposer { scheduledFromComposer = chat.scheduledFromComposer; scheduledListOpen = true }
            if scheduledList.update() { view.needsLayout = true }
            let hideList = scheduledBar.isHidden || !scheduledListOpen || chat.scheduledHere.isEmpty
            if scheduledList.isHidden != hideList { scheduledList.isHidden = hideList; view.needsLayout = true }
            scheduledBar.setAccessibilityExpanded(scheduledListOpen)
            // Only a bar with a list collapses it; "Scheduled for …" alone has no chevron.
            let collapsible = !chat.scheduledHere.isEmpty
            if scheduledChevron.isHidden == collapsible {
                scheduledChevron.isHidden = !collapsible
                scheduledBar.contentInset(10, trailing: collapsible ? 22 : 10); view.needsLayout = true
            }
            let chevron = scheduledListOpen ? "chevron.up" : "chevron.down"
            if scheduledChevron.identifier?.rawValue != chevron {
                scheduledChevron.identifier = NSUserInterfaceItemIdentifier(chevron)
                scheduledChevron.image = NSImage(systemSymbolName: chevron, accessibilityDescription: nil)
            }
        }
        let editBlocksAttach = chat.editBlocksAttachments(inThread: inThread)
        attach.isHidden = composerScroll.isHidden || (!chat.canAttachFiles && (inThread || !chat.showsSchedule))
        attach.isEnabled = ((chat.canAttach && !editBlocksAttach) || (!inThread && chat.showsSchedule)) && composer.isEditable
        attach.toolTip = editBlocksAttach ? "GIF messages can’t include files." : chat.canAttach ? "Attach files" : chat.attachUnavailableReason
        attach.setAccessibilityValue(editBlocksAttach ? "GIF messages can’t include files." : chat.canAttach ? "" : chat.attachUnavailableReason)
        emoji.isHidden = composerScroll.isHidden
        emoji.isEnabled = composer.isEditable
        let hideGif = composerScroll.isHidden || chat.klipy == nil || !chat.canAttachFiles
        if gif.isHidden != hideGif { gif.isHidden = hideGif; view.needsLayout = true }
        gif.isEnabled = composer.isEditable && chat.canSendGif(inThread: inThread)
        picker.closeIfUnavailable(composer: composer)
        let count = draft.unicodeScalars.count
        // The counter sits under the field, which moves up to make room.
        let hideCounter = composerScroll.isHidden || count < 3000
        if counter.isHidden != hideCounter { counter.isHidden = hideCounter; view.needsLayout = true }
        if !hideCounter {
            counter.stringValue = "\(count.formatted()) / 4,000"
            counter.textColor = AppKitComposerCounter.color(count)
        }
        let hideJoin = inThread || !model.previewingChannel
        if join.isHidden != hideJoin { join.isHidden = hideJoin; view.needsLayout = true }
        // Beside Join channel the explanation may take two lines.
        status.maximumNumberOfLines = hideJoin ? 1 : 2
        status.lineBreakMode = hideJoin ? .byTruncatingTail : .byWordWrapping
        status.cell?.truncatesLastVisibleLine = true
        join.isEnabled = joiningChannelID == nil
        join.title = joiningChannelID == model.selectedChannelID ? "Joining…" : "Join channel"
        let hideBroadcast = !inThread || hidden || editing
        if broadcast.isHidden != hideBroadcast { broadcast.isHidden = hideBroadcast; view.needsLayout = true }
        let broadcastTitle = "Also send to \(model.selectedDirectMessage?.title ?? "#\(chat.channelName)")"
        if broadcast.title != broadcastTitle { broadcast.title = broadcastTitle; view.needsLayout = true }
        broadcast.setAccessibilityLabel(broadcast.title)
        broadcast.state = chat.threadBroadcast ? .on : .off
        broadcast.isEnabled = !recording && ready && chat.canInteract && chat.pendingMessage == nil
        let hasQuote = !composerScroll.isHidden && (editing || chat.replyTargets[root ?? "channel"] != nil)
        if hasQuote, replyDraft == nil {
            let banner = media.replyDraft(inThread: inThread)
            banner.heightChanged = { [weak self] in self?.view.needsLayout = true }
            stage.addSubview(banner, positioned: .below, relativeTo: suggestions)
            replyDraft = banner
            view.needsLayout = true
        } else if !hasQuote, replyDraft != nil {
            replyDraft?.removeFromSuperview(); replyDraft = nil
            view.needsLayout = true
        }
        let hasLink = !composerScroll.isHidden && chat.draftPreviewLink(inThread: inThread) != nil
        if hasLink, linkPreview == nil {
            let card = media.composerLinkPreview(inThread: inThread)
            card.heightChanged = { [weak self] in self?.view.needsLayout = true }
            stage.addSubview(card, positioned: .below, relativeTo: suggestions)
            linkPreview = card
            view.needsLayout = true
        } else if !hasLink, linkPreview != nil {
            linkPreview?.removeFromSuperview(); linkPreview = nil
            view.needsLayout = true
        }
        let detached = inThread ? chat.threadHasNewer : chat.hasNewer
        let loadingNewer = inThread ? chat.threadLoading : chat.loadingNewer
        newer.title = loadingNewer ? "Loading…" : inThread ? "Load newer replies" : "Load newer messages"
        newer.setAccessibilityLabel(newer.title)
        newer.isEnabled = !loadingNewer
        timeline.footer = detached ? newer : nil
        // A detached window's Jump to latest reloads; not while a load is under way.
        jumpToLatest.button.isEnabled = !detached || (inThread ? !chat.threadLoading : !chat.loading && !chat.jumpingToMessage)
        // Keystrokes change only the composer, not timeline geometry.
        let pending = chat.pendingMessage.flatMap { $0.threadRootId == root ? $0 : nil }
        let historyError = inThread ? chat.threadError : chat.olderError
        let hideRetry = !(chat.loadFailed || historyError != nil || chat.sessionError != nil || (pending != nil && !chat.sending && !chat.sendRejected))
        if retry.isHidden != hideRetry { retry.isHidden = hideRetry; view.needsLayout = true }
        retry.isEnabled = inThread ? !chat.threadLoading : !chat.loadingOlder
        let hideEditRejected = !chat.sendRejected || pending == nil
        if editRejected.isHidden != hideEditRejected { editRejected.isHidden = hideEditRejected; view.needsLayout = true }
        // Layout consumes focus only once the requested pane is on screen.
        if chat.composerFocusRequest(inThread: inThread) != nil {
            view.needsLayout = true
        }
        let mentions = model.composerMentions
        let currentKey = SuggestionRefreshKey(
            text: composer.string,
            selection: composer.selectedRange(),
            mentions: mentions,
            editable: composer.isEditable,
            fieldHidden: composerField.isHidden,
            focused: composer.isEditable && composer.window?.firstResponder === composer,
            hasMarkedText: composer.hasMarkedText(),
            dismissed: suggestionsDismissed,
            formatDismissed: formatToolbarDismissed,
            selectingDeletion: composer.selectingDeletion
        )
        if lastSuggestionRefreshKey != currentKey {
            refreshSuggestions(mentions: mentions)
        }
        if startedRecording {
            typing.end()
            picker.close(restoringFocus: false)
            if !dialogs.isPresenting, let window = view.window, window.isKeyWindow, window.attachedSheet == nil {
                window.makeFirstResponder(voiceComposer.bar)
            }
        }
        if restoreFocus, composer.isEditable, !stage.isHiddenOrHasHiddenAncestor, !dialogs.isPresenting,
           let window = view.window, window.isKeyWindow, window.attachedSheet == nil {
            window.makeFirstResponder(composer)
        }
    }

    /// Shows, hides or recounts the toast.
    private func updateJumpToLatest() {
        let state = timeline.jump
        jumpToLatest.update(shows: state.shows, count: state.count)
        layoutJumpToLatest()
    }

    /// Centered 12 points above the part of the history the status row and
    /// composer cover, and at most the history's width less 24. Lower, it
    /// would overhang the status row, which is stacked above it and would
    /// take its clicks.
    private func layoutJumpToLatest() {
        guard !jumpToLatest.isHidden else { return }
        let maxWidth = max(0, timeline.frame.width - 24)
        let size = jumpToLatest.size(maxWidth: maxWidth)
        let width = min(size.width, maxWidth)
        jumpToLatest.frame = NSRect(x: timeline.frame.midX - width / 2, y: timeline.frame.maxY - timeline.bottomReserve - 12 - size.height,
                                    width: width, height: size.height)
    }

    /// Shown while the divider is wholly above the viewport, or the unread
    /// messages are still in older history; never in a thread or a window
    /// detached from the live end.
    private func updateUnreadBanner() {
        let chat = model.chat
        let conversation = model.selectedDirectMessageID ?? model.selectedChannelID ?? ""
        guard !inThread, timeline.live, !chat.loading else { unreadBanner.update(nil); return }
        let dismissed = unreadDismissed.flatMap { $0.conversation == conversation ? $0.key : nil }
        unreadBanner.update(UnreadBanner.make(
            dividerID: timeline.newMessagesID, dividerIndex: unreadDividerIndex, rows: unreadRows,
            above: timeline.dividerAbove, snapshot: model.unreadBannerSnapshot, hasMore: chat.hasMore,
            loadingOlder: chat.loadingOlder, dismissed: dismissed))
        layoutUnreadBanner()
    }

    /// Centered 10 points below the history's top, at most its width less 24.
    private func layoutUnreadBanner() {
        guard !unreadBanner.isHidden else { return }
        let size = unreadBanner.size(maxWidth: max(0, timeline.frame.width - 24))
        unreadBanner.frame = NSRect(x: timeline.frame.midX - size.width / 2, y: timeline.frame.minY + 10,
                                    width: size.width, height: size.height)
    }

    private func dismissUnreadBanner(_ key: String) {
        unreadDismissed = (model.selectedDirectMessageID ?? model.selectedChannelID ?? "", key)
    }

    /// "Jump to unread": the divider to the top. "Load unread": the next
    /// older page, after which the banner offers the jump.
    private func jumpToUnread() {
        guard let banner = unreadBanner.banner else { return }
        guard banner.target != nil else {
            if banner.enabled { Task { await model.chat.loadOlder() } }
            return
        }
        dismissUnreadBanner(banner.key)
        timeline.scrollToDivider()
        updateUnreadBanner()
        focusComposer()
    }

    /// "Mark as read": no divider, and the conversation read through its newest message.
    private func markUnreadRead() {
        guard let banner = unreadBanner.banner else { return }
        dismissUnreadBanner(banner.key)
        model.markOpenConversationRead()
        updateUnreadBanner()
        focusComposer()
    }

    /// The status row: an error, loading, or who is typing. Its own
    /// observation, so a typing event never reruns the composer or layout.
    private func updateStatus() {
        let chat = model.chat
        let root = inThread ? chat.threadRootID : nil
        let pending = chat.pendingMessage.flatMap { $0.threadRootId == root ? $0 : nil }
        let historyError = inThread ? chat.threadError : chat.olderError
        let error = (chat.pendingMessage == nil || pending != nil ? chat.error : nil) ?? historyError ?? chat.jumpError ?? chat.sessionError ?? model.navigationError
        let typing = chat.typingIndicator
        status.setAccessibilityIdentifier(inThread ? (error == nil ? "thread-status" : "thread-error") : (error == nil ? "conversation-status" : "conversation-error"))
        status.textColor = error == nil ? NativeStyle.muted : NSColor(CaperTheme.error)
        status.stringValue = error
            ?? (inThread ? (chat.threadLoading ? "" : !chat.canSendMessages ? SpacePermissions.cannotSend(model.account)
                    : chat.threadMessages.isEmpty ? "No replies yet. Start the thread." : "")
                : model.previewingChannel ? "Preview · Join #\(chat.channelName) to send messages."
                // Without Send messages the composer is replaced by this line.
                : !chat.canSendMessages ? SpacePermissions.cannotSend(model.account) : chat.loading ? "Loading messages…" : chat.loadingOlder ? "Loading older messages…" : typing.isEmpty ? (model.selectedDirectMessage?.status == .outgoing ? model.selectedDirectMessage.flatMap(NativePresentation.directMessageNotice) ?? "" : "")
                    : typing.label)
        // A short confirmation, such as joining the official space, shows here for a few seconds.
        if error == nil, !inThread, let notice = model.spaceNotice { status.stringValue = notice }
        // Who is typing is announced politely when it starts or changes, like
        // web's role="status", without moving VoiceOver's focus.
        let typingShown = !inThread && error == nil && !typing.isEmpty && status.stringValue == typing.label ? status.stringValue : ""
        if !typingShown.isEmpty, typingShown != announcedTyping {
            NSAccessibility.post(element: status, notification: .announcementRequested, userInfo: [
                .announcement: typingShown, .priority: NSAccessibilityPriorityLevel.medium.rawValue,
            ])
        }
        announcedTyping = typingShown
        typingBackdrop.show(!typingShown.isEmpty)
        // One typist's own emoji stand in for the dots.
        typingDots.setEmojis(typingShown.isEmpty ? [] : typing.emojis)
        typingDots.show(!typingShown.isEmpty)
        placeStatus()
    }

    /// The status label, stepped right of the typing dots (or a typing
    /// status's emoji) while they show (web's 18pt dots and 7pt gap), with
    /// them centred on its 16pt line.
    private func placeStatus() {
        let inset: CGFloat = typingDots.isHidden ? 0 : typingDots.width + 7
        if !join.isHidden, let font = status.font {
            // Up to two lines, centred on Join channel beside them.
            let text = NSAttributedString(string: status.stringValue, attributes: [.font: font])
            let height = min(NativePresentation.textHeight(text, width: max(1, statusFrame.width - 4)) + 2, 36)
            status.frame = NSRect(x: statusFrame.minX, y: (join.frame.midY - height / 2).rounded(), width: statusFrame.width, height: height)
            return
        }
        status.frame = NSRect(x: statusFrame.minX + inset, y: statusFrame.minY,
                              width: max(0, statusFrame.width - inset), height: statusFrame.height)
        typingDots.frame = typingDots.emojis.isEmpty
            ? NSRect(x: statusFrame.minX, y: statusFrame.minY + 3, width: 18, height: 10)
            : NSRect(x: statusFrame.minX, y: statusFrame.minY + 1, width: typingDots.width, height: 14)
    }

    private func showAttachMenu() {
        let menu = NSMenu()
        let editing = model.chat.isEditing(inThread: inThread)
        let editBlocksAttach = model.chat.editBlocksAttachments(inThread: inThread)
        let count = (inThread ? model.chat.threadAttachmentDrafts : model.chat.attachmentDrafts).count
        if model.chat.canAttachFiles {
            if count >= AttachmentPolicy.maxAttachments {
                menu.addItem(withTitle: "You can attach up to \(AttachmentPolicy.maxAttachments) files.", action: nil, keyEquivalent: "")
                    .caperSymbol = "info.circle"
            }
            let item = menu.addItem(withTitle: "Upload a file", action: #selector(pickFiles), keyEquivalent: "")
            item.target = self; item.caperSymbol = "arrow.up.doc"; item.isEnabled = !editBlocksAttach && count < AttachmentPolicy.maxAttachments
            let voiceItem = menu.addItem(withTitle: "Voice note", action: #selector(recordVoiceNote), keyEquivalent: "")
            voiceItem.target = self; voiceItem.caperSymbol = "waveform"; voiceItem.isEnabled = model.chat.canInteract && model.chat.canSendMessages
        }
        if !editing && !inThread && model.chat.showsSchedule {
            let scheduleItem = menu.addItem(withTitle: "Schedule message", action: #selector(scheduleFromMenu), keyEquivalent: "")
            scheduleItem.target = self; scheduleItem.caperSymbol = "clock"
            scheduleItem.isEnabled = composer.isEditable && model.chat.canSchedule
        }
        menu.autoenablesItems = false
        CaperMenu.show(menu, below: attach)
    }

    @objc private func pickFiles() { media.pickFiles(inThread: inThread) }
    @objc private func recordVoiceNote() { voiceComposer.startVoiceNote() }
    @objc private func scheduleFromMenu() { showSchedulePicker() }

    /// Schedule message opens the date and time picker; who the
    /// conversation reaches by time zone loads first.
    private func showSchedulePicker() {
        let chat = model.chat
        Task { [weak self] in
            await chat.loadConversationTimeZones()
            guard let self, !self.inThread, chat.showsSchedule, chat.canSchedule else { return }
            AppKitSchedule.presentCustomTime(chat: chat, in: self.view)
        }
    }

    /// The scheduled bar shows and hides the list under it.
    private func toggleScheduledList() {
        guard !model.chat.scheduledHere.isEmpty else { return }
        scheduledListOpen.toggle()
        updateComposer()
    }

    private func configurePin(_ row: MessageCell) {
        row.openAuthor = { [weak self] author, anchor in
            self?.profiles.show(author: author, relativeTo: anchor.bounds, of: anchor)
        }
        row.hoverAuthor = { [weak self] author, entered, anchor in
            self?.profiles.hover(author: author, entered: entered, relativeTo: anchor.bounds, of: anchor)
        }
        row.body.openMention = { [weak self] mention, anchor, rect in
            self?.profiles.show(mention: mention, relativeTo: rect, of: anchor)
        }
        row.body.openMessageLink = { [weak self] url in self?.model.openMessageLink(url) ?? false }
        row.makeAttachments = { [weak self] message in
            self?.media.messageAttachments(message, beforeViewing: { [weak self] in self?.pins.close() })
        }
        row.makeReply = { [weak self] message in self?.media.replyContext(message) }
        row.messageMenu = { [weak self] message, anchor in self?.messageMenu(message, anchor: anchor) }
        row.messageAction = { [weak self] message, action, anchor in self?.messageAction(message, action: action, anchor: anchor) }
        row.prefetchThread = { [weak self] message in
            self?.model.chat.prefetchThread(message.threadRootId ?? message.id)
        }
        row.hoverReaction = { [weak self] message, emoji, entered, anchor in
            guard let self, let container = anchor.window?.contentView else { return }
            self.reactionTooltip.hover(message, emoji: emoji, entered: entered, from: anchor, in: container)
        }
    }

    private func messageAction(_ message: ChatMessage, action: MessageAction, anchor: NSView) {
        let chat = model.chat
        guard let current = dialogs.currentMessage(message), current.call == nil else { return }
        if current.isDeleted { guard case .openThread = action else { return } }
        let context = dialogs.messageContext
        switch action {
        case .reply: chat.reply(to: current, inThread: inThread)
        case .replyInThread: chat.replyInThread(to: current)
        case .openThread:
            Task {
                guard dialogs.messageContext == context else { return }
                await chat.openThread(current.threadRootId ?? current.id)
            }
        case .history: dialogs.messageHistory(current, in: presentationParent)
        case .reactors(let emoji): dialogs.reactions(current, emoji: emoji, in: presentationParent)
        case .addReaction: picker.reaction(to: current, from: anchor, composer: composer)
        case .dismissReaction: chat.reactionErrors[current.id] = nil
        case .dismissPin: chat.pinErrors[current.id] = nil
        case .pin, .retryPin:
            Task {
                guard dialogs.messageContext == context, chat.canInteract,
                      let latest = dialogs.currentMessage(current), !latest.isDeleted,
                      !chat.pendingPins.contains(latest.id) else { return }
                if case .retryPin = action { await chat.retryPin(messageID: latest.id) }
                else { await chat.setPin(messageID: latest.id, active: latest.pin == nil) }
            }
        case .retryReaction:
            Task {
                guard dialogs.messageContext == context, chat.canInteract,
                      let latest = dialogs.currentMessage(current), !latest.isDeleted else { return }
                await chat.retryReaction(messageID: latest.id)
            }
        case .reaction(let emoji):
            Task {
                guard dialogs.messageContext == context, chat.canInteract,
                      let latest = dialogs.currentMessage(current), !latest.isDeleted else { return }
                let own = latest.reactions?.first(where: { $0.emoji == emoji })?.authorIds.contains(chat.viewerID ?? "") == true
                await chat.setReaction(messageID: latest.id, emoji: emoji, active: !own)
            }
        }
    }

    private func messageMenu(_ message: ChatMessage, anchor: NSView) -> NSMenu? {
        reactionTooltip.close()
        let chat = model.chat, context = dialogs.messageContext
        let root = chat.threadRootID
        // A DM call record offers no actions.
        guard message.call == nil, let current = dialogs.currentMessage(message) else { return nil }
        // A menu can outlive navigation or an incoming edit. Resolve again
        // on activation instead of applying the snapshot that opened it.
        func perform(_ action: @escaping (ChatMessage) -> Void) -> () -> Void {
            { [weak self] in
                guard let self, self.dialogs.messageContext == context,
                      !self.inThread || self.model.chat.threadRootID == root,
                      let latest = self.dialogs.currentMessage(current) else { return }
                action(latest)
            }
        }
        func copy(_ text: String) {
            NSPasteboard.general.clearContents(); NSPasteboard.general.setString(text, forType: .string)
        }
        let copyID = NavigationMenuItem("Copy link", symbol: "link", action: perform { copy(MessageLinkTarget.url(channelID: $0.channelId, messageID: $0.id)) })
        if current.isDeleted {
            var items: [NSMenuItem] = []
            if !inThread, current.threadRootId != nil || (current.thread?.replyCount ?? 0) > 0 {
                chat.prefetchThread(current.threadRootId ?? current.id)
                items.append(NavigationMenuItem("View thread", symbol: "bubble.left.and.bubble.right", action: perform { [weak self, weak anchor] in
                    guard let self, let anchor else { return }; self.messageAction($0, action: .openThread, anchor: anchor)
                }))
            }
            return NavigationMenus.menu(items + [copyID])
        }
        if !inThread { chat.prefetchThread(current.threadRootId ?? current.id) }
        // Add reaction and Pin need their bits in a space channel.
        var items: [NSMenuItem] = chat.canAddReactions ? [NavigationMenuItem("Add reaction…", symbol: "face.smiling", enabled: chat.canInteract, action: perform { [weak self, weak anchor] in
            guard let self, let anchor else { return }; self.messageAction($0, action: .addReaction, anchor: anchor)
        })] : []
        if let reaction = current.reactions?.first {
            items.append(NavigationMenuItem("View reactions", symbol: "person.2", action: perform { [weak self] in
                guard let self else { return }; self.dialogs.reactions($0, emoji: reaction.emoji, in: self.presentationParent)
            }))
        }
        if !items.isEmpty { items.append(.separator()) }
        for (title, symbol, action) in [("Reply", "arrowshape.turn.up.left", MessageAction.reply),
                                        ("Reply in thread", "bubble.left.and.bubble.right", MessageAction.replyInThread)] {
            items.append(NavigationMenuItem(title, symbol: symbol, enabled: chat.canInteract && chat.canSendMessages && chat.pendingMessage == nil, action: perform { [weak self, weak anchor] in
                guard let self, let anchor else { return }; self.messageAction($0, action: action, anchor: anchor)
            }))
        }
        if chat.canForward {
            items.append(NavigationMenuItem("Forward message", symbol: "arrowshape.turn.up.right", action: perform {
                guard chat.canForward, !$0.isDeleted else { return }; chat.forwardTarget = $0
            }))
        }
        items.append(.separator())
        if dialogs.canEdit(current) {
            items.append(NavigationMenuItem("Edit message", symbol: "pencil", action: perform { [weak self] in
                guard let self else { return }; self.model.chat.startEditing($0, inThread: self.inThread)
            }))
        }
        if current.forward == nil, (current.revision ?? 1) > 1 {
            items.append(NavigationMenuItem("Message history", symbol: "clock.arrow.circlepath", action: perform { [weak self] in
                guard let self else { return }; self.dialogs.messageHistory($0, in: self.presentationParent)
            }))
        }
        if chat.canPinMessages {
            items.append(NavigationMenuItem(current.pin == nil ? "Pin message" : "Unpin message", symbol: current.pin == nil ? "pin" : "pin.slash",
                enabled: chat.canInteract && !chat.pendingPins.contains(current.id), action: perform { [weak self, weak anchor] in
                    guard let self, let anchor else { return }; self.messageAction($0, action: .pin, anchor: anchor)
                }))
        }
        if !current.content.text.isEmpty {
            items.append(NavigationMenuItem("Copy text", symbol: "doc.on.doc", action: perform { if !$0.isDeleted { copy($0.content.text) } }))
        }
        let links = NativePresentation.links(in: current.content.text)
        for link in links {
            func linkAction(_ action: @escaping () -> Void) -> () -> Void {
                perform { latest in
                    guard !latest.isDeleted, NativePresentation.links(in: latest.content.text).contains(where: { $0.url == link.url }) else { return }
                    action()
                }
            }
            // "Copy link" copies the message's own link; these act on a link in its text.
            let actions = [NavigationMenuItem("Open link", symbol: "arrow.up.right.square", action: linkAction { [weak self] in
                    if self?.model.openMessageLink(link.url) != true { NSWorkspace.shared.open(link.url) }
                }),
                NavigationMenuItem("Copy link address", symbol: "doc.on.doc", action: linkAction { copy(link.url.absoluteString) })]
            if links.count == 1 { items += actions }
            else { items.append(NavigationMenus.submenu(link.text, symbol: "link", actions)) }
        }
        items.append(copyID)
        if model.canMarkUnread(current) {
            items.append(NavigationMenuItem("Mark unread", symbol: "envelope.badge", action: perform { [weak self] in self?.model.markUnread($0) }))
        }
        if dialogs.canDelete(current) {
            items += [.separator(), NavigationMenuItem("Delete message", symbol: "trash", role: .destructive, action: perform { [weak self] in
                guard let self else { return }; self.dialogs.deleteMessage($0, in: self.presentationParent)
            })]
        }
        if dialogs.canBlock(current.author) {
            items += [.separator(), NavigationMenuItem("Block \(current.author.name)…", symbol: "nosign", role: .destructive, action: perform { [weak self] in
                self?.confirmBlock(BlockTarget(author: $0.author))
            })]
        } else if dialogs.canUnblock(current.author) {
            items += [.separator(), NavigationMenuItem("Unblock \(current.author.name)", symbol: "nosign", action: perform { chat.unblock($0.author) })]
        }
        return NavigationMenus.menu(items)
    }

    private func confirmBlock(_ target: BlockTarget) {
        dialogs.confirmBlock(target, in: presentationParent)
    }

    private func directHeaderMenuItems() -> [CaperMenuItem] {
        guard model.visit == nil,
              let conversation = model.selectedDirectMessage,
              conversation.group == nil,
              let peer = conversation.peer,
              peer.id != model.account?.id else { return [] }
        let blocked = conversation.blocked || model.blockedIDs.contains(peer.id)
        var items: [CaperMenuItem] = []
        if !blocked {
            let open = model.detail.flatMap { detail in detail.members.contains { $0.id == peer.id } ? detail.space.id : nil }
            let spaces = model.spaces.filter { model.can(Permission.createInvites, in: $0) && $0.demo != true && $0.id != open }
            if !spaces.isEmpty {
                items.append(.submenu("Invite to space", symbol: "person.badge.plus", spaces.map { space in
                    .action(space.name) { [weak self] in
                        guard let self else { return }
                        Task {
                            do { try await self.model.addSpaceMember(username: peer.username, spaceID: space.id) }
                            catch { self.model.chat.showActionError(NativePresentation.errorMessage(error)) }
                        }
                    }
                }))
            }
        }
        if blocked {
            items.append(.action("Unblock", symbol: "nosign", identifier: "dm-unblock") { [weak self] in
                guard let self else { return }
                Task {
                    do { try await self.model.unblock(accountID: peer.id) }
                    catch { self.model.chat.showActionError(NativePresentation.errorMessage(error)) }
                }
            })
        } else if peer.canBlock {
            items.append(.action("Block", symbol: "nosign", destructive: true, identifier: "dm-block") { [weak self] in
                self?.confirmBlock(BlockTarget(peer: peer))
            })
        }
        return items
    }

    private func showDirectHeaderMenu() {
        let items = directHeaderMenuItems()
        guard !items.isEmpty else { return }
        CaperMenu.show(items, below: headerMenuButton)
    }

    func textView(_ view: NSTextView, shouldChangeTextIn affectedCharRange: NSRange, replacementString: String?) -> Bool {
        if view === composer { highlighted = nil }
        guard !formattingDraft, !view.hasMarkedText(), let replacement = replacementString,
              view.undoManager?.isUndoing != true, view.undoManager?.isRedoing != true else { return true }
        let proposed = (view.string as NSString).replacingCharacters(in: affectedCharRange, with: replacement)
        let result = typing.repairEdit(view.string, text: proposed,
            selection: NSRange(location: affectedCharRange.location + replacement.utf16.count, length: 0), replacing: affectedCharRange)
        guard result.text != proposed else { return true }
        formattingDraft = true
        view.insertText(result.text, replacementRange: NSRange(location: 0, length: view.string.utf16.count))
        view.setSelectedRange(result.selection)
        formattingDraft = false
        draftChanged()
        return false
    }

    func undoManager(for view: NSTextView) -> UndoManager? {
        view === composer ? composerUndo : view.window?.undoManager
    }

    func textDidChange(_ notification: Notification) {
        guard !formattingDraft else { return }
        draftChanged()
    }
    /// The draft's height at the editor's current width, insets included.
    /// One line of the draft as the editor lays it out, which can be a point
    /// taller than the font's nominal line height. The empty editor is sized
    /// with it, so the field (and the history resting on it) does not move
    /// when the first character arrives.
    private var draftLineHeight: CGFloat { draftLine.height }
    /// Its height and baseline; emoji lines keep both (ComposerGlyphs.fixedLine).
    private lazy var draftLine: (height: CGFloat, baseline: CGFloat) = {
        let font = NativeStyle.font(14)
        let storage = NSTextStorage(string: "M", attributes: [.font: font])
        let manager = DraftLinkLayoutManager()
        let container = NSTextContainer(size: NSSize(width: 1000, height: CGFloat.greatestFiniteMagnitude))
        manager.addTextContainer(container); storage.addLayoutManager(manager)
        manager.ensureLayout(for: container)
        let height = max(manager.defaultLineHeight(for: font), manager.usedRect(for: container).height)
        return (height, manager.location(forGlyphAt: 0).y)
    }()
    private func editorContentHeight() -> CGFloat {
        guard let manager = composer.layoutManager, let container = composer.textContainer else { return 40 }
        manager.ensureLayout(for: container)
        return ceil(max(draftLineHeight, manager.usedRect(for: container).height)) + composer.textContainerInset.height * 2
    }
    /// The field grows with its draft; keystrokes that keep its height lay nothing out.
    private func relayoutIfDraftResized() {
        if editorContentHeight() != laidOutEditorHeight { view.needsLayout = true }
    }
    private func draftChanged() {
        composer.needsDisplay = true
        relayoutIfDraftResized()
        let text = composer.string
        if inThread { model.chat.threadDraft = text }
        else { model.chat.draft = text; model.chat.draftChanged(text) }
        suggestionsDismissed = false
        refreshSuggestions()
        lastDraftSuggestionState = (composer.string, composer.selectedRange())
    }
    func textDidEndEditing(_ notification: Notification) {
        if notification.object as? NSTextView === composer {
            typing.end()
            lastSuggestionRefreshKey = nil
            lastDraftSuggestionState = nil
            formatToolbar.dismiss()
        }
    }

    func textViewDidChangeSelection(_ notification: Notification) {
        guard !formattingDraft else { return }
        let text = composer.string
        let selection = composer.selectedRange()
        typing.observe(text, selection: selection)
        if let last = lastDraftSuggestionState, last.text == text, last.selection == selection {
            lastDraftSuggestionState = nil
            return
        }
        lastDraftSuggestionState = nil
        suggestionsDismissed = false
        formatToolbarDismissed = false
        refreshSuggestions()
    }
    private func refreshSuggestions(mentions precomputedMentions: MentionSource? = nil) {
        guard !formattingDraft else { return }
        var mentionSource: MentionSource? = precomputedMentions
        if !composer.hasMarkedText(), let storage = composer.textStorage {
            formattingDraft = true
            let selection = MessageFormatting.normalizedSelection(composer.string, selection: composer.selectedRange())
            if selection != composer.selectedRange() {
                composer.setSelectedRange(selection, affinity: composer.selectionAffinity, stillSelecting: false)
            }
            let source = mentionSource ?? model.composerMentions
            mentionSource = source
            let text = composer.string
            if highlighted.map({ $0.text == text && $0.source == source }) != true {
                highlightDraft(storage, source: source)
                highlighted = (text, source)
            }
            // One assignment: each one makes the text view refresh the font
            // panel, and a dozen of them were a fifth of a keystroke's work.
            var attributes = composer.typingAttributes
            for key in [NSAttributedString.Key.composerDelimiter, .obliqueness, .backgroundColor, .toolTip, .draftLink, .kern] + composerFormattingAttributes {
                attributes.removeValue(forKey: key)
            }
            attributes[.font] = NativeStyle.font(14)
            attributes[.foregroundColor] = NativeStyle.text
            if !(attributes as NSDictionary).isEqual(to: composer.typingAttributes) { composer.typingAttributes = attributes }
            formattingDraft = false
        }
        let resolvedMentions = mentionSource ?? model.composerMentions
        let focused = composer.isEditable && composer.window?.firstResponder === composer
        let active = focused && !suggestionsDismissed
        let currentText = composer.string
        let range = composer.selectedRange()
        let hasMarkedText = composer.hasMarkedText()
        suggestions.update(active ? NativePresentation.autocomplete(text: currentText, selection: range,
            markedText: hasMarkedText, mentions: resolvedMentions) : nil)
        layoutSuggestions()
        let showFormat = focused && !composerField.isHidden && !hasMarkedText && range.length > 0 && !formatToolbarDismissed
            && !composer.selectingDeletion
        if showFormat {
            formatToolbar.update(text: currentText, selection: range)
            formatToolbar.present(frame: formatToolbarFrame())
        } else {
            formatToolbar.dismiss()
        }
        lastSuggestionRefreshKey = SuggestionRefreshKey(
            text: currentText,
            selection: range,
            mentions: resolvedMentions,
            editable: composer.isEditable,
            fieldHidden: composerField.isHidden,
            focused: focused,
            hasMarkedText: hasMarkedText,
            dismissed: suggestionsDismissed,
            formatDismissed: formatToolbarDismissed,
            selectingDeletion: composer.selectingDeletion
        )
    }
    private func layoutSuggestions() {
        let width = suggestions.match?.isMention == true ? composerField.frame.width : min(260, composerField.frame.width)
        suggestions.frame = NSRect(x: composerField.frame.minX, y: composerField.frame.minY - suggestions.height - 8,
            width: width, height: suggestions.height)
    }
    private func formatToolbarFrame() -> NSRect {
        let barSize = formatToolbar.preferredSize
        let range = composer.selectedRange()
        var targetX = composerField.frame.minX
        if range.length > 0, let layout = composer.layoutManager, let container = composer.textContainer {
            let glyphs = layout.glyphRange(forCharacterRange: range, actualCharacterRange: nil)
            if glyphs.length > 0 {
                let rect = layout.boundingRect(forGlyphRange: glyphs, in: container)
                let inComposer = NSRect(
                    x: rect.origin.x + composer.textContainerOrigin.x,
                    y: rect.origin.y + composer.textContainerOrigin.y,
                    width: rect.width,
                    height: rect.height
                )
                let inStage = stage.convert(inComposer, from: composer)
                targetX = inStage.midX - barSize.width / 2
            }
        }
        let minX = composerField.frame.minX - 4
        let maxX = max(minX, stage.bounds.width - barSize.width - 16)
        let x = min(max(targetX, minX), maxX)
        let y = max(52, composerField.frame.minY - 4 - barSize.height - 8)
        return NSRect(x: floor(x), y: floor(y), width: barSize.width, height: barSize.height)
    }
    private func layoutFormatToolbar() {
        guard formatToolbar.isShowing else { return }
        formatToolbar.frame = formatToolbarFrame()
    }
    private func formatDraft(_ style: MessageStyle) {
        guard composer.isEditable, !composer.hasMarkedText(),
              let result = MessageFormatting.toggle(composer.string, selection: composer.selectedRange(), style: style),
              result.text.unicodeScalars.count <= 4000, result.text != composer.string else { return }
        formattingDraft = true
        composer.breakUndoCoalescing()
        composer.insertText(result.text, replacementRange: NSRange(location: 0, length: composer.string.utf16.count))
        composer.setSelectedRange(result.selection)
        composer.breakUndoCoalescing()
        formattingDraft = false
        draftChanged()
    }
    private func handleComposerKey(_ event: NSEvent) -> Bool {
        guard !composer.hasMarkedText() else { return false }
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if flags == .command || flags == [.command, .shift],
           let key = event.charactersIgnoringModifiers,
           let item = MessageFormattingAction.shortcut(key, shift: flags.contains(.shift)) {
            formatDraft(item.style); return true
        }
        if handleSuggestionKey(event) { return true }
        if editLastMessage(event) { return true }
        if event.keyCode == 53, formatToolbar.isShowing {
            formatToolbarDismissed = true
            formatToolbar.dismiss()
            return true
        }
        if event.keyCode == 53, model.chat.isEditing(inThread: inThread) {
            model.chat.cancelEditing()
            return true
        }
        if event.keyCode == 53, model.chat.threadRootID != nil { closeThread(); return true }
        // Otherwise Escape marks the conversation read, as on every client.
        if event.keyCode == 53, event.modifierFlags.intersection([.shift, .option, .control, .command]).isEmpty,
           model.markOpenConversationRead() { return true }
        if (event.keyCode == 36 || event.keyCode == 76),
           !event.modifierFlags.contains(.shift),
           !MessageFormatting.inOpenCodeBlock(composer.string, selection: composer.selectedRange()) {
            submit(); return true
        }
        return false
    }
    // MARK: Go menu (CaperAppKitApp): quick switcher, conversation stepping, call keys

    func toggleQuickSwitcher() { dialogs.toggleQuickSwitcher(in: presentationParent) }
    func toggleSearch() {
        if searchController != nil {
            dismissSearch()
            return
        }
        let backdrop = NSButton(frame: stage.bounds)
        backdrop.title = ""
        backdrop.isBordered = false
        backdrop.wantsLayer = true
        backdrop.layer?.backgroundColor = NSColor.black.withAlphaComponent(0.32).cgColor
        backdrop.target = self
        backdrop.action = #selector(dismissSearchAction)
        stage.addSubview(backdrop)

        let controller = SearchViewController(model: model) { [weak self] in
            self?.dismissSearch()
        }
        addChild(controller)
        let panel = controller.view
        panel.wantsLayer = true
        panel.shadow = {
            let s = NSShadow()
            s.shadowBlurRadius = 28
            s.shadowOffset = NSSize(width: 0, height: -8)
            s.shadowColor = NSColor.black.withAlphaComponent(0.52)
            return s
        }()
        stage.addSubview(panel)
        searchBackdrop = backdrop
        searchController = controller
        layoutSearchPanel(panel)
        searchButton.alphaValue = 0

        if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
            let finalFrame = panel.frame
            panel.alphaValue = 0
            panel.frame = finalFrame.offsetBy(dx: 0, dy: -6)
            backdrop.alphaValue = 0
            NSAnimationContext.runAnimationGroup { ctx in
                ctx.duration = 0.18
                ctx.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
                panel.animator().alphaValue = 1
                panel.animator().frame = finalFrame
                backdrop.animator().alphaValue = 1
            }
        }
        controller.focusInput()
    }

    @objc private func dismissSearchAction() {
        dismissSearch()
    }

    private func dismissSearch() {
        searchController?.view.removeFromSuperview()
        searchController?.removeFromParent()
        searchController = nil
        searchBackdrop?.removeFromSuperview()
        searchBackdrop = nil
        searchButton.alphaValue = 1
    }

    private func layoutSearchPanel(_ panel: NSView) {
        let bounds = stage.bounds
        let pad: CGFloat = 12
        let anchor = searchButton.frame
        let width: CGFloat
        let x: CGFloat
        let y: CGFloat
        if anchor.width >= 120 {
            width = min(max(anchor.width + 24, 640), min(760, bounds.width - pad * 2))
            x = max(pad, min(anchor.minX - 12, bounds.width - width - pad))
            y = max(4, anchor.minY - 10)
        } else {
            width = min(720, bounds.width - pad * 2)
            x = max(pad, (bounds.width - width) / 2)
            y = 14
        }
        let maxH = max(320, min(bounds.height - y - 16, 760))
        panel.frame = NSRect(x: round(x), y: round(y), width: round(width), height: round(maxH))
    }
    func toggleShortcutHelp() { dialogs.toggleShortcutHelp(in: presentationParent) }
    var canStepConversations: Bool { !dialogs.isShowingDialog }
    func stepConversation(forward: Bool, unreadOnly: Bool) {
        guard canStepConversations else { return }
        Task { [model] in await model.stepConversation(forward: forward, unreadOnly: unreadOnly) }
    }

    /// A bare Up in a composer with no text and no files edits your newest
    /// message here, as in Discord and Slack (web `editLastKey`). Open
    /// suggestions took the arrows first.
    private func editLastMessage(_ event: NSEvent) -> Bool {
        let chat = model.chat
        guard !chat.isEditing(inThread: inThread),
              event.keyCode == 126, event.modifierFlags.intersection([.shift, .option, .control, .command]).isEmpty,
              !composer.hasMarkedText(), suggestions.match == nil, composer.string.isEmpty,
              (inThread ? chat.threadAttachmentDrafts : chat.attachmentDrafts).isEmpty,
              let message = chat.lastEditableMessage(inThread: inThread) else { return false }
        chat.startEditing(message, inThread: inThread)
        return true
    }
    private func handleSuggestionKey(_ event: NSEvent) -> Bool {
        guard !composer.hasMarkedText(), suggestions.match != nil else { return false }
        switch event.keyCode {
        case 125, 126:
            suggestions.move(down: event.keyCode == 125); return true
        case 36, 48:
            guard !event.modifierFlags.contains(.shift) else { return false }
            acceptSuggestion(suggestions.selected); return true
        case 53:
            suggestionsDismissed = true; lastSuggestionRefreshKey = nil; lastDraftSuggestionState = nil; suggestions.update(nil); return true
        default: return false
        }
    }
    private func acceptSuggestion(_ index: Int) {
        guard composer.isEditable, !composer.hasMarkedText(), let match = suggestions.match,
              match == NativePresentation.autocomplete(text: composer.string, selection: composer.selectedRange(), markedText: false, model: model),
              let result = NativePresentation.inserting(choice: index, in: composer.string, match: match) else { return }
        composer.window?.makeFirstResponder(composer)
        // insertText, rather than assigning string, preserves native undo.
        // Separate completion from the typed query and subsequent typing.
        composer.breakUndoCoalescing()
        composer.insertText(result.text, replacementRange: NSRange(location: 0, length: composer.string.utf16.count))
        composer.breakUndoCoalescing()
        composer.setSelectedRange(result.selection)
        suggestionsDismissed = true
        lastSuggestionRefreshKey = nil
        lastDraftSuggestionState = nil
        suggestions.update(nil)
    }
    private func applyComposerChrome() {
        composerField.applyTheme()
        backdrop.applyTheme()
        typingBackdrop.applyTheme()
        typingDots.applyTheme()
        formatToolbar.applyTheme()
        composer.drawsBackground = false
        composer.backgroundColor = .clear
        composer.textColor = NativeStyle.text
        composer.insertionPointColor = NativeStyle.text
    }

    @objc private func handleThemeChange() {
        highlighted = nil
        lastSuggestionRefreshKey = nil
        lastDraftSuggestionState = nil
        applyComposerChrome()
        emptyTitle.textColor = NativeStyle.text
        emptyNote.textColor = NativeStyle.muted
        updateComposer()
        view.needsLayout = true
    }

    private func submit() {
        guard send.isEnabled, !composer.hasMarkedText() else { return }
        timeline.showLatest()
        let context = dialogs.messageContext, root = model.chat.threadRootID
        Task {
            guard dialogs.messageContext == context, !inThread || model.chat.threadRootID == root else { return }
            await model.chat.send(inThread: inThread)
        }
    }

    /// The shared filled GIF badge, as wide as the `face.smiling` symbol
    /// beside it (14 pt): its 20-unit badge in a 17-point, 24-unit box.
    private static func gifBadgeImage() -> NSImage? {
        guard let image = NSImage(named: "caper-gif")?.copy() as? NSImage else { return nil }
        image.size = NSSize(width: 17, height: 17)
        image.isTemplate = true
        return image
    }
}

/// Web's message field: the composer fill, its 20-point radius and a soft top
/// sheen. No border, ring or focus color: it sits on `AppKitComposerBackdrop`.
private final class AppKitComposerField: NSView {
    private let sheen = CAGradientLayer()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.cornerRadius = CaperTheme.Radius.composer
        layer?.cornerCurve = .continuous
        layer?.masksToBounds = true
        // Unflipped: (0.5, 1) is top and (0.5, 0) is bottom.
        sheen.startPoint = CGPoint(x: 0.5, y: 1)
        sheen.endPoint = CGPoint(x: 0.5, y: 0)
        sheen.locations = [0, 0.28]
        layer?.addSublayer(sheen)
        setAccessibilityElement(false)
        applyTheme()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        sheen.frame = bounds
        CATransaction.commit()
    }

    func applyTheme() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer?.backgroundColor = NativeStyle.composer.cgColor
        let topSheen = NativeStyle.composerTopSheen
        sheen.colors = [topSheen.cgColor, topSheen.withAlphaComponent(0).cgColor]
        CATransaction.commit()
    }
}

/// The composer's backdrop (web's `.chat-composer::before`, `ComposerBackdrop`).
/// The timeline runs on under the status row and composer, and this covers
/// its end: solid conversation color from `ComposerBackdrop.fade` points below
/// its top edge (the composer's input midline) down, fading to clear over the
/// band above. No blur material: it tints the band lighter than the
/// conversation. The band passes clicks and scrolling through to the messages
/// under it; the solid part keeps them off rows hidden under the composer.
private final class AppKitComposerBackdrop: NSView {
    override var isFlipped: Bool { true }

    /// The conversation color at web's mask stops.
    private final class Tint: NSView {
        let gradient = CAGradientLayer()
        override init(frame: NSRect) {
            super.init(frame: frame)
            // Unflipped: (0.5, 1) is the band's top and (0.5, 0) its bottom.
            gradient.startPoint = CGPoint(x: 0.5, y: 1)
            gradient.endPoint = CGPoint(x: 0.5, y: 0)
            gradient.locations = ComposerBackdrop.stops.map { NSNumber(value: Double($0.offset / ComposerBackdrop.fade)) }
            layer = gradient
            wantsLayer = true
        }
        required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    }

    private let tint = Tint()
    private let solid = NSView()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        solid.wantsLayer = true
        [tint, solid].forEach { addSubview($0) }
        setAccessibilityElement(false)
        applyTheme()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func applyTheme() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let conversation = NativeStyle.conversation
        tint.gradient.colors = ComposerBackdrop.stops.map { conversation.withAlphaComponent($0.opacity).cgColor }
        solid.layer?.backgroundColor = conversation.cgColor
        CATransaction.commit()
    }

    override func resizeSubviews(withOldSize oldSize: NSSize) {
        super.resizeSubviews(withOldSize: oldSize)
        let fade = min(ComposerBackdrop.fade, bounds.height)
        tint.frame = NSRect(x: 0, y: 0, width: bounds.width, height: fade)
        solid.frame = NSRect(x: 0, y: fade, width: bounds.width, height: bounds.height - fade)
    }

    /// Only the solid part takes clicks.
    override func hitTest(_ point: NSPoint) -> NSView? {
        let local = convert(point, from: superview)
        return local.y >= ComposerBackdrop.fade && bounds.contains(local) ? self : nil
    }
}

/// While someone types, the status row sits on solid conversation color that
/// eases in linearly over the `ComposerBackdrop.typingFade` points above it
/// (web's `.chat-typing::before`), so messages scrolled up under it pass
/// behind its label instead of through it. Its owner sets its frame: the
/// timeline's width, from that band down to the row's bottom, behind the
/// label and short of the composer's field. It fades in briefly as typing
/// starts and goes at once when it stops; Reduce Motion shows it in place.
/// Clicks and scrolling pass through.
private final class AppKitTypingBackdrop: NSView {
    override var isFlipped: Bool { true }

    private final class Band: NSView {
        let gradient = CAGradientLayer()
        override init(frame: NSRect) {
            super.init(frame: frame)
            // Unflipped: (0.5, 1) is the band's top and (0.5, 0) its bottom.
            gradient.startPoint = CGPoint(x: 0.5, y: 1)
            gradient.endPoint = CGPoint(x: 0.5, y: 0)
            layer = gradient
            wantsLayer = true
        }
        required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    }

    private let band = Band()
    private let solid = NSView()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        solid.wantsLayer = true
        [band, solid].forEach { addSubview($0) }
        setAccessibilityElement(false)
        isHidden = true
        applyTheme()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func applyTheme() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let conversation = NativeStyle.conversation
        band.gradient.colors = ComposerBackdrop.stops.map { conversation.withAlphaComponent($0.opacity).cgColor }
        band.gradient.locations = ComposerBackdrop.stops.map { NSNumber(value: Double($0.offset / ComposerBackdrop.fade)) }
        solid.layer?.backgroundColor = conversation.cgColor
        CATransaction.commit()
    }

    override func resizeSubviews(withOldSize oldSize: NSSize) {
        super.resizeSubviews(withOldSize: oldSize)
        let fade = min(ComposerBackdrop.typingFade, bounds.height)
        band.frame = NSRect(x: 0, y: 0, width: bounds.width, height: fade)
        solid.frame = NSRect(x: 0, y: fade, width: bounds.width, height: bounds.height - fade)
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    func show(_ shows: Bool) {
        guard shows == isHidden else { return }
        layer?.removeAnimation(forKey: "typingFade")
        isHidden = !shows
        guard shows, window != nil, !CaperAccessibility.reduceMotion else { return }
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 0; fade.toValue = 1; fade.duration = 0.14
        fade.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
        layer?.add(fade, forKey: "typingFade")
    }
}

/// Web's three bouncing typing dots (chat.css `typing-bounce`): each rises
/// 3 points and brightens over the first 60% of a 1.2 s cycle, 0.15 s behind
/// the last. Core Animation runs it; Reduce Motion keeps the dots still.
/// One typist's typing status puts their emoji (up to three, 14pt) in place
/// of the dots, bouncing in turn the same way.
private final class AppKitTypingDots: NSView {
    override var isFlipped: Bool { true }
    private let dots = (0..<3).map { _ in CALayer() }
    private var emojiLayers: [CALayer] = []
    private(set) var emojis: [String] = []
    /// The dots' 18 points, or the emoji at 14 points with 2 between them.
    var width: CGFloat { emojis.isEmpty ? 18 : CGFloat(emojis.count) * 16 - 2 }
    private var bouncing: [CALayer] { emojiLayers.isEmpty ? dots : emojiLayers }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        for (index, dot) in dots.enumerated() {
            dot.frame = CGRect(x: CGFloat(index) * 7, y: 3, width: 4, height: 4)
            dot.cornerRadius = 2
            dot.opacity = 0.45
            layer?.addSublayer(dot)
        }
        setAccessibilityElement(false)
        isHidden = true
        applyTheme()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func applyTheme() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        dots.forEach { $0.backgroundColor = NativeStyle.muted.cgColor }
        CATransaction.commit()
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    func show(_ shows: Bool) {
        guard shows == isHidden else { return }
        isHidden = !shows
        shows ? animate() : stopBouncing()
    }

    /// Shows these emoji in place of the dots; empty brings the dots back.
    func setEmojis(_ next: [String]) {
        guard next != emojis else { return }
        stopBouncing()
        emojis = next
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        emojiLayers.forEach { $0.removeFromSuperlayer() }
        emojiLayers = next.enumerated().map { index, emoji in
            let art = CALayer()
            art.frame = CGRect(x: CGFloat(index) * 16, y: 0, width: 14, height: 14)
            art.contents = NativePresentation.emojiImage(emoji)
            art.contentsGravity = .resizeAspect
            layer?.addSublayer(art)
            return art
        }
        dots.forEach { $0.isHidden = !next.isEmpty }
        CATransaction.commit()
        if !isHidden { animate() }
    }

    private func stopBouncing() { (dots + emojiLayers).forEach { $0.removeAnimation(forKey: "bounce") } }

    /// The endless bounce runs only while the window shows the dots: a
    /// covered, minimized or hidden window, or a hidden stage, removes it.
    private lazy var visibility = AppKitWindowVisibility { [weak self] in self?.visibilityChanged() }

    private func visibilityChanged() {
        if visibility.visible, !isHiddenOrHasHiddenAncestor { animate() } else { stopBouncing() }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        visibility.track(window)
        if window != nil, !isHidden { animate() }
    }

    override func viewDidHide() { super.viewDidHide(); stopBouncing() }
    override func viewDidUnhide() { super.viewDidUnhide(); visibilityChanged() }

    private func animate() {
        let layers = bouncing
        guard !CaperAccessibility.reduceMotion, visibility.visible, !isHiddenOrHasHiddenAncestor,
              layers.first?.animation(forKey: "bounce") == nil else { return }
        let now = CACurrentMediaTime()
        let ease = CAMediaTimingFunction(name: .easeInEaseOut)
        for (index, dot) in layers.enumerated() {
            let lift = CAKeyframeAnimation(keyPath: "transform.translation.y")
            lift.values = [0, -3, 0, 0]
            let fade = CAKeyframeAnimation(keyPath: "opacity")
            fade.values = [0.45, 1, 0.45, 0.45]
            for animation in [lift, fade] {
                animation.keyTimes = [0, 0.3, 0.6, 1]
                animation.timingFunctions = [ease, ease, ease]
            }
            let group = CAAnimationGroup()
            group.animations = [lift, fade]
            group.duration = 1.2
            group.repeatCount = .infinity
            group.beginTime = now + Double(index) * 0.15
            group.fillMode = .backwards
            dot.add(group, forKey: "bounce")
        }
    }
}

/// Floating selection formatting bar anchored over the macOS AppKit composer,
/// drawn as Windows' and web's `.chat-format-toolbar` without stealing
/// composer focus.
///
/// It stays in the view tree: showing and hiding only set its alpha, and each
/// transition animates from what is on screen to that alpha, so no sequence of
/// selections can leave it shown but invisible, or hidden but drawn. The bar
/// owns hover for all of its buttons from one tracking area, so moving it
/// under a still pointer or hiding it never leaves a button lit.
@MainActor private final class AppKitFormatToolbar: NSView {
    override var isFlipped: Bool { true }
    var formatAction: ((MessageStyle) -> Void)?
    private(set) var isShowing = false
    private var buttons: [(button: AppKitFormatButton, item: MessageFormattingAction)] = []
    private var hovered: Int?
    private let buttonSize: CGFloat = 36
    private let dividerGap: CGFloat = 12

    var preferredSize: NSSize {
        let count = CGFloat(MessageFormattingAction.all.count)
        return NSSize(width: count * buttonSize + dividerGap, height: buttonSize)
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        isShowing ? super.hitTest(point) : nil
    }

    /// Scales and shifts about the toolbar's bottom centre (in flipped view
    /// coordinates) without altering AppKit's layer anchorPoint.
    private func pose(scale: CGFloat, dy: CGFloat) -> CATransform3D {
        let cx = bounds.width / 2
        let cy = bounds.height
        return CATransform3DTranslate(
            CATransform3DScale(CATransform3DMakeTranslation(cx, cy + dy, 0), scale, scale, 1),
            -cx, -cy, 0
        )
    }

    /// Animates from what is on screen to `opacity` and the resting pose. The
    /// layer's own opacity (the view's alpha) is already the target, and its
    /// transform never leaves identity, so the end state needs no completion.
    private func transition(to opacity: Float, from start: CATransform3D?, to end: CATransform3D?, duration: CFTimeInterval,
                            timing: CAMediaTimingFunction) {
        guard let layer else { return }
        let shown = layer.presentation()
        let startOpacity = shown?.opacity ?? (opacity == 1 ? 0 : 1)
        let startTransform = layer.animation(forKey: "visibility") != nil ? (shown?.transform ?? CATransform3DIdentity) : (start ?? CATransform3DIdentity)
        layer.removeAnimation(forKey: "visibility")
        guard !CaperAccessibility.reduceMotion else { return }
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = startOpacity; fade.toValue = opacity
        let move = CABasicAnimation(keyPath: "transform")
        move.fromValue = NSValue(caTransform3D: startTransform)
        move.toValue = NSValue(caTransform3D: end ?? CATransform3DIdentity)
        let group = CAAnimationGroup()
        group.animations = [fade, move]
        group.duration = duration
        group.timingFunction = timing
        layer.add(group, forKey: "visibility")
    }

    /// Shows or repositions the bar, blooming in on first appearance with a
    /// gentle rise and scale (shared/design.css --motion-base and --ease-spring).
    func present(frame: NSRect) {
        let opening = !isShowing
        isShowing = true
        if self.frame != frame { self.frame = frame }
        alphaValue = 1
        setVisibleToAccessibility(true)
        window?.invalidateCursorRects(for: self)
        syncHover()
        guard opening else { return }
        transition(to: 1, from: pose(scale: 0.95, dy: 6), to: nil, duration: 0.20,
                   timing: CAMediaTimingFunction(controlPoints: 0.22, 1, 0.36, 1))
    }

    /// Softly tucks and fades the bar away (shared/design.css --motion-fast
    /// and --ease-in-out); clicks pass straight through while it leaves.
    func dismiss() {
        guard isShowing else { return }
        isShowing = false
        setHovered(nil)
        alphaValue = 0
        setVisibleToAccessibility(false)
        window?.invalidateCursorRects(for: self)
        transition(to: 0, from: nil, to: pose(scale: 0.96, dy: 4), duration: 0.14,
                   timing: CAMediaTimingFunction(controlPoints: 0.45, 0, 0.2, 1))
    }

    private func setVisibleToAccessibility(_ visible: Bool) {
        setAccessibilityHidden(!visible)
        for (button, _) in buttons { button.setAccessibilityHidden(!visible) }
    }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.cornerRadius = CaperTheme.Radius.popover
        layer?.borderWidth = 1
        layer?.masksToBounds = false
        let shadow = NSShadow()
        shadow.shadowColor = NSColor.black.withAlphaComponent(0.32)
        shadow.shadowBlurRadius = 16
        shadow.shadowOffset = NSSize(width: 0, height: -4)
        self.shadow = shadow
        setAccessibilityElement(false)
        setAccessibilityIdentifier("format-toolbar")
        setAccessibilityLabel("Message formatting")
        alphaValue = 0

        var x: CGFloat = 0
        for item in MessageFormattingAction.all {
            // A gap, not a rule, before Quote, as on every client.
            if item.style == .quote { x += dividerGap }
            let button = AppKitFormatButton(item: item) { [weak self] in
                self?.formatAction?(item.style)
            }
            button.frame = NSRect(x: x, y: 0, width: buttonSize, height: buttonSize)
            addSubview(button)
            buttons.append((button, item))
            x += buttonSize
        }
        setVisibleToAccessibility(false)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .mouseMoved, .activeInKeyWindow, .inVisibleRect],
                                       owner: self, userInfo: nil))
        applyTheme()
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func update(text: String, selection: NSRange) {
        let pressed = MessageFormatting.selectionStyles(text, selection: selection)
        for (button, item) in buttons {
            let allowed = MessageFormatting.toggle(text, selection: selection, style: item.style) != nil
            button.isEnabled = allowed
            button.isActive = pressed.contains(item.style)
            button.toolTip = allowed
                ? (item.key.map { "\(item.title) (⌘\(item.shift ? "⇧" : "")\($0.uppercased()))" } ?? item.title)
                : "This selection cannot be formatted without changing its text or link"
            button.applyTheme()
        }
        window?.invalidateCursorRects(for: self)
    }

    func applyTheme() {
        layer?.backgroundColor = NativeStyle.surface.cgColor
        layer?.borderColor = NativeStyle.border.cgColor
        for (button, _) in buttons {
            button.applyTheme()
        }
    }

    override func resetCursorRects() {
        guard isShowing else { return }
        for (button, _) in buttons where button.isEnabled { addCursorRect(button.frame, cursor: .pointingHand) }
    }

    private func button(at windowPoint: NSPoint) -> Int? {
        let point = convert(windowPoint, from: nil)
        return buttons.firstIndex { $0.button.frame.contains(point) }
    }

    private func setHovered(_ index: Int?) {
        guard hovered != index else { return }
        hovered = index
        for (offset, entry) in buttons.enumerated() {
            entry.button.hovered = offset == index
            entry.button.applyTheme()
        }
    }

    /// The bar appears and moves under a still pointer, which sends no mouse
    /// event, so it reads the pointer whenever it is shown or placed.
    func syncHover() {
        guard isShowing, let window else { return setHovered(nil) }
        setHovered(button(at: window.mouseLocationOutsideOfEventStream))
    }

    override func mouseEntered(with event: NSEvent) { setHovered(isShowing ? button(at: event.locationInWindow) : nil) }
    override func mouseMoved(with event: NSEvent) { setHovered(isShowing ? button(at: event.locationInWindow) : nil) }
    override func mouseExited(with event: NSEvent) { setHovered(nil) }
}

/// One toolbar button, drawn as Windows' `format_button`: the icon muted until
/// hovered or pressed, over a rounded wash 2 points inside the button that is
/// the accent at 28% when pressed (38% hovered) and the border colour when
/// only hovered. Its toolbar decides when it is hovered.
@MainActor private final class AppKitFormatButton: NSButton {
    private let handler: () -> Void
    var hovered = false
    var isActive = false
    override var acceptsFirstResponder: Bool { false }

    init(item: MessageFormattingAction, action: @escaping () -> Void) {
        self.handler = action
        super.init(frame: .zero)
        isBordered = false
        title = ""
        image = item.image(size: 17)
        imagePosition = .imageOnly
        imageScaling = .scaleNone
        (cell as? NSButtonCell)?.highlightsBy = []
        focusRingType = .none
        setAccessibilityLabel(item.title)
        setAccessibilityIdentifier("format-\(item.title.lowercased().replacingOccurrences(of: " ", with: "-"))")
        target = self
        self.action = #selector(clicked)
        applyTheme()
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    @objc private func clicked() {
        guard isEnabled else { return }
        handler()
    }

    override func draw(_ dirtyRect: NSRect) {
        let fill: NSColor? = isActive && isEnabled
            ? NativeStyle.accent.withAlphaComponent(hovered ? 0.38 : 0.28)
            : hovered && isEnabled ? NativeStyle.border : nil
        if let fill {
            fill.setFill()
            NSBezierPath(roundedRect: bounds.insetBy(dx: 2, dy: 2), xRadius: CaperTheme.Radius.item, yRadius: CaperTheme.Radius.item).fill()
        }
        super.draw(dirtyRect)
    }

    func applyTheme() {
        alphaValue = isEnabled ? 1 : 0.35
        contentTintColor = isEnabled && (isActive || hovered) ? NativeStyle.text : NativeStyle.muted
        setAccessibilityValue(isActive ? 1 : 0)
        needsDisplay = true
    }
}

private final class PassthroughLabel: NSTextField {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}
