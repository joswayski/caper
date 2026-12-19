import CaperCore
import SwiftUI
import UIKit

/// A thread on iPhone (SwiftUI's NativeThreadView in its full-screen cover):
/// back, "Thread in #channel", the root message, its replies and a reply
/// composer with "Also send to #channel". Closing ends the thread in the model.
final class ThreadViewController: UIViewController, UICollectionViewDelegate {
    typealias Item = ConversationViewController.Item

    private let model: AppModel
    private var chat: ChatModel { model.chat }
    /// The replies' first page is loading: the edge row shows the skeleton.
    private var firstLoad = false
    private let subtitle = UIKitStyle.label(size: 11, color: UIKitStyle.muted)
    private lazy var subscriptionButton = IconButton(icon: "bell", label: "Follow thread", size: 18) { [weak self] in
        self?.chat.toggleThreadSubscription()
    }
    private let status = UIKitStyle.label(size: 12, color: UIKitStyle.muted)
    private let composer = ComposerView()
    /// While the attach drawer is docked, the message box sits on its edge
    /// (`ComposerView.drawerMoved`): the keyboard guide doesn't follow it as it resizes.
    private lazy var drawerEdge = composer.bottomAnchor.constraint(equalTo: view.bottomAnchor).withPriority(.required - 1)
    private lazy var composerPreview = UIKitNativeComposerPreview(chat: model.chat, inThread: true)
    private lazy var composerAccessories = UIKitNativeComposerAccessories(chat: model.chat, inThread: true) { [weak self] in
        if self?.presentedViewController == nil { self?.present($0, animated: false) }
    }
    private let broadcast = UIButton(type: .custom)
    private var collection: UICollectionView!
    private var dataSource: UICollectionViewDiffableDataSource<Int, Item>!
    private var rows: [String: MessageRowState] = [:]
    private var days: [String: String] = [:]
    private var runs: [String: BlockedRunState] = [:]
    private var revealed: Set<String> = []
    private var shownRoot: String?
    private var followingTail = true
    private var viewportAdjuster = TimelineViewportAdjuster()
    private var arriving: Set<String> = []
    private var tailScrollAnimator: UIViewPropertyAnimator?
    /// Nil until the first render, so a thread opened on a focused reply centres it.
    private var lastFocusRevision: Int?
    private let observer = ModelObserver()
    private let composerObserver = ModelObserver()
    private let presentations = UIKitPresentations()
    private var closing = false
    private var lastVisible: String?
    private var broadcastRow: UIView?
    /// Notices, the broadcast toggle and the composer, floating over the
    /// replies' end on the backdrop.
    private var composerStack: UIStackView!
    private let backdrop = ComposerBackdropView()
    private lazy var fileDrop = UIKitFileDrop(model: model, inThread: true)
    /// The preview note, a failed action, Reconnect and the pending note.
    private lazy var notices = UIKitConversationNotices(model: model, inThread: true)
    var closed: (() -> Void)?
    /// "You’re viewing older messages", while the reader is up in the replies
    /// of a live thread, or always in a window detached from its newest replies.
    private lazy var jump = JumpToLatestToast(identifier: "thread-jump-to-latest") { [weak self] in self?.jumpToLatest() }
    private var jumpCount = 0
    private var shownReplyIDs: Set<String> = []
    /// Delays the initial loading row slightly so prefetched or fast thread loads
    /// never flash a placeholder row before replies arrive.
    private var loadingEdgeRoot: String?
    private var loadingEdgePendingRoot: String?
    private var loadingEdgeTask: Task<Void, Never>?
    private var previousEdge: (kind: TimelineEdge, error: String?)?
    private var previousNewerLoading = false

    init(model: AppModel) {
        self.model = model
        super.init(nibName: nil, bundle: nil)
        modalPresentationStyle = .fullScreen
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private lazy var rowHost: RowHost = {
        var host = RowHost(chat: model.chat, present: { [weak self] in
            if self?.presentedViewController == nil { self?.present($0, animated: false) }
        }) { [weak self] message in
            guard let chat = self?.model.chat else { return }
            Task { _ = await chat.onOpenForward?(message) }
        }
        host.actions = { [weak self] id, picker in self?.openActions(id, picker: picker) }
        host.reactors = { [weak self] id, emoji in self?.presentations.reactors = .init(messageID: id, emoji: emoji) }
        let chat = model.chat
        host.openProfiles(model: model, controller: self, messages: { chat.displayedMessages + chat.displayedThreadMessages }) { [weak self] target in
            self?.presentations.block = target
        }
        return host
    }()

    private lazy var voice = UIKitVoiceComposer(chat: model.chat, inThread: true) { [weak self] words in
        self?.composer.insert(words, spaced: true) ?? false
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIKitStyle.conversation
        view.accessibilityIdentifier = "thread-view"

        let header = UIView()
        header.translatesAutoresizingMaskIntoConstraints = false
        let back = IconButton(icon: "arrow-left", label: direct ? "Back to conversation" : "Back to channel", size: 20) { [weak self] in self?.close() }
        back.tintColor = UIKitStyle.muted
        back.accessibilityIdentifier = "thread-back"
        let title = UIKitStyle.label("Thread", size: 15, weight: .bold)
        title.accessibilityTraits = .header
        subtitle.lineBreakMode = .byTruncatingTail
        let titles = UIStackView(arrangedSubviews: [title, subtitle])
        titles.axis = .vertical
        titles.spacing = 3
        titles.translatesAutoresizingMaskIntoConstraints = false
        let rule = UIView()
        rule.backgroundColor = UIKitStyle.border
        rule.translatesAutoresizingMaskIntoConstraints = false
        subscriptionButton.tintColor = UIKitStyle.muted
        subscriptionButton.isHidden = true
        subscriptionButton.accessibilityIdentifier = "thread-subscription"
        [back, titles, subscriptionButton, rule].forEach(header.addSubview)
        view.addSubview(header)

        let size = NSCollectionLayoutSize(widthDimension: .fractionalWidth(1), heightDimension: .estimated(64))
        let section = NSCollectionLayoutSection(group: .vertical(layoutSize: size, subitems: [NSCollectionLayoutItem(layoutSize: size)]))
        section.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 0, bottom: 8, trailing: 0)
        collection = UICollectionView(frame: .zero, collectionViewLayout: UICollectionViewCompositionalLayout(section: section))
        collection.translatesAutoresizingMaskIntoConstraints = false
        collection.backgroundColor = .clear
        collection.alwaysBounceVertical = true
        collection.showsVerticalScrollIndicator = false
        collection.keyboardDismissMode = .interactive
        // It runs on under the composer, into the home indicator's area: its
        // bottom inset is what covers it (`viewDidLayoutSubviews`), not the safe area.
        collection.contentInsetAdjustmentBehavior = .never
        collection.delegate = self
        collection.accessibilityIdentifier = "thread-timeline"
        collection.register(MessageCell.self, forCellWithReuseIdentifier: MessageCell.reuse)
        collection.register(DayDividerCell.self, forCellWithReuseIdentifier: DayDividerCell.reuse)
        collection.register(BlockedRunCell.self, forCellWithReuseIdentifier: BlockedRunCell.reuse)
        collection.register(TimelineEdgeCell.self, forCellWithReuseIdentifier: TimelineEdgeCell.reuse)
        collection.register(TimelineNewerCell.self, forCellWithReuseIdentifier: TimelineNewerCell.reuse)
        dataSource = UICollectionViewDiffableDataSource(collectionView: collection) { [weak self] collection, path, item in
            guard let self else { return nil }
            switch item {
            case .edge:
                let cell = collection.dequeueReusableCell(withReuseIdentifier: TimelineEdgeCell.reuse, for: path) as! TimelineEdgeCell
                cell.retry = { [weak self] in
                    guard let self else { return }
                    let older = self.chat.threadHasMore
                        && self.chat.displayedThreadMessages.contains { $0.id != self.chat.threadRootID }
                    Task { await self.chat.loadThread(older: older) }
                }
                let chat = self.chat
                cell.configure(chat.threadError != nil ? .failed : self.firstLoad ? .firstLoad : .loading,
                               error: chat.threadError)
                return cell
            case let .day(key):
                let cell = collection.dequeueReusableCell(withReuseIdentifier: DayDividerCell.reuse, for: path) as! DayDividerCell
                cell.configure(self.days[key] ?? "", plain: key == "replies")
                return cell
            case .newMessages:
                // Channels only; threads have no unread line.
                return collection.dequeueReusableCell(withReuseIdentifier: DayDividerCell.reuse, for: path)
            case .newer:
                let cell = collection.dequeueReusableCell(withReuseIdentifier: TimelineNewerCell.reuse, for: path) as! TimelineNewerCell
                let chat = self.chat
                cell.load = { Task { await chat.loadThread(newer: true) } }
                cell.configure("Load newer replies", loading: chat.threadLoading, identifier: "load-newer-replies")
                return cell
            case let .blocked(key):
                let cell = collection.dequeueReusableCell(withReuseIdentifier: BlockedRunCell.reuse, for: path) as! BlockedRunCell
                if let run = self.runs[key] {
                    cell.configure(run) { [weak self] in
                        guard let self else { return }
                        self.revealed = run.toggling(self.revealed)
                        self.render()
                    }
                }
                return cell
            case let .row(id):
                let cell = collection.dequeueReusableCell(withReuseIdentifier: MessageCell.reuse, for: path) as! MessageCell
                cell.row.host = self.rowHost
                if let row = self.rows[id] {
                    cell.retry = row.pending ? { [weak self] in Task { await self?.chat.send(inThread: true, retryPending: true) } } : nil
                    cell.configure(row)
                }
                return cell
            }
        }
        view.addSubview(collection)
        status.numberOfLines = 0
        status.textAlignment = .center
        view.addSubview(status)

        // "Also send to #channel": a checkbox that reads as a switch to VoiceOver.
        var configuration = UIButton.Configuration.plain()
        configuration.imagePadding = 8
        configuration.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 0)
        broadcast.configuration = configuration
        broadcast.contentHorizontalAlignment = .leading
        broadcast.translatesAutoresizingMaskIntoConstraints = false
        broadcast.accessibilityIdentifier = "thread-broadcast"
        broadcast.addAction(UIAction { [weak self] _ in
            guard let chat = self?.chat else { return }
            chat.threadBroadcast.toggle()
        }, for: .primaryActionTriggered)
        let broadcastRow = UIView()
        broadcastRow.addSubview(broadcast)
        // Notices, the broadcast toggle and the composer stack, so the preview
        // note takes the composer's place instead of leaving its space.
        let bottom = UIStackView(arrangedSubviews: [notices.view, broadcastRow, composer])
        bottom.axis = .vertical
        bottom.spacing = 4
        bottom.setCustomSpacing(-8, after: broadcastRow)
        bottom.translatesAutoresizingMaskIntoConstraints = false
        addChild(notices)
        view.insertSubview(backdrop, aboveSubview: collection)
        view.addSubview(bottom)
        notices.didMove(toParent: self)
        self.broadcastRow = broadcastRow
        composerStack = bottom
        composer.textView.accessibilityIdentifier = "thread-composer"
        composer.model = model
        composer.changed = { [weak self] text in self?.chat.threadDraft = text }
        composer.submitted = { [weak self] in self?.send() }
        // A hardware keyboard's Up in an empty reply edits your newest message in this thread.
        composer.textView.canEditLast = { [weak self] in
            guard let self, self.presentedViewController == nil, !self.presentations.presenting,
                  !self.chat.isEditing(inThread: true),
                  self.chat.threadAttachmentDrafts.isEmpty else { return false }
            return self.chat.lastEditableMessage(inThread: true) != nil
        }
        composer.textView.editLast = { [weak self] in
            guard let self, let message = self.chat.lastEditableMessage(inThread: true) else { return }
            self.chat.startEditing(message, inThread: true)
        }
        composer.attachTapped = { [weak self] in
            guard let self else { return }
            let composer = self.composer
            if composer.showsDrawer { composer.hideDrawer(keyboard: true); return }
            // Docked below the message box, in the keyboard's place.
            guard let drawer = UIKitHosting.attachDrawer(chat: self.chat, inThread: true, presenter: { [weak self] in self },
                                                         dockInset: self.view.window?.safeAreaInsets.bottom ?? 0, dockHeight: composer.drawerHeight,
                                                         // Grown, it lifts the message box up to the top of the timeline.
                                                         dockRoom: { [weak self] in self.map { $0.composerStack.frame.minY - $0.collection.frame.minY } ?? 0 },
                                                         dockMoved: { [weak composer] in composer?.drawerDidMove($0) },
                                                         dockOverflow: { [weak composer] in composer?.drawerOverflow ?? 0 },
                                                         startVoiceNote: { [weak self] in self?.voice.startVoiceNote() },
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
            self.present(UIKitHosting.expressionPicker(chat: self.chat, inThread: true) { composer.insert($0) }, animated: true)
        }

        let host = UIKitNativePresentations(state: presentations, model: model, inThread: true)
        host.view.backgroundColor = .clear
        host.view.isUserInteractionEnabled = false
        host.view.translatesAutoresizingMaskIntoConstraints = false
        addChild(host)
        view.insertSubview(host.view, at: 0)
        host.didMove(toParent: self)
        let visible = UILayoutGuide()
        view.addLayoutGuide(visible)

        NSLayoutConstraint.activate([
            host.view.widthAnchor.constraint(equalToConstant: 1), host.view.heightAnchor.constraint(equalToConstant: 1),
            host.view.topAnchor.constraint(equalTo: view.topAnchor), host.view.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            header.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            header.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            header.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            header.heightAnchor.constraint(equalToConstant: 50),
            back.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor, constant: 13),
            back.centerYAnchor.constraint(equalTo: header.centerYAnchor),
            titles.leadingAnchor.constraint(equalTo: back.trailingAnchor, constant: 5),
            titles.trailingAnchor.constraint(lessThanOrEqualTo: subscriptionButton.leadingAnchor, constant: -8),
            titles.centerYAnchor.constraint(equalTo: header.centerYAnchor),
            subscriptionButton.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor, constant: -10),
            subscriptionButton.centerYAnchor.constraint(equalTo: header.centerYAnchor),
            rule.leadingAnchor.constraint(equalTo: header.leadingAnchor),
            rule.trailingAnchor.constraint(equalTo: header.trailingAnchor),
            rule.bottomAnchor.constraint(equalTo: header.bottomAnchor),
            rule.heightAnchor.constraint(equalToConstant: 1),
            collection.topAnchor.constraint(equalTo: header.bottomAnchor),
            collection.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor),
            collection.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor),
            status.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            // Centred in the part of the timeline the composer leaves visible.
            visible.topAnchor.constraint(equalTo: collection.topAnchor),
            visible.bottomAnchor.constraint(equalTo: bottom.topAnchor),
            visible.leadingAnchor.constraint(equalTo: collection.leadingAnchor),
            visible.trailingAnchor.constraint(equalTo: collection.trailingAnchor),
            status.centerYAnchor.constraint(equalTo: visible.centerYAnchor),
            status.widthAnchor.constraint(lessThanOrEqualTo: view.widthAnchor, constant: -48),
            // The replies run on under the composer, which floats over their
            // end, down to the keyboard rather than behind it.
            collection.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),
            bottom.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor),
            bottom.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor),
            // Below required: the docked attach drawer's edge (`drawerEdge`) wins over
            // it, and the timeline's top over both; the drawer then gives room back.
            bottom.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor, constant: -8).withPriority(.required - 2),
            bottom.topAnchor.constraint(greaterThanOrEqualTo: collection.topAnchor),
            // As short as its contents allow: the timeline takes the slack.
            bottom.heightAnchor.constraint(equalToConstant: 0).withPriority(.defaultLow),
            broadcast.topAnchor.constraint(equalTo: broadcastRow.topAnchor),
            broadcast.bottomAnchor.constraint(equalTo: broadcastRow.bottomAnchor),
            broadcast.leadingAnchor.constraint(equalTo: broadcastRow.leadingAnchor, constant: 18),
            broadcast.trailingAnchor.constraint(equalTo: broadcastRow.trailingAnchor, constant: -18),
            broadcast.heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
        ])
        // Just above the reply box (and its broadcast toggle and notices).
        jump.attach(over: collection, in: view, above: bottom.topAnchor)
        // As SwiftUI's ThreadBackSwipe: a swipe right from anywhere follows
        // the finger back to the channel.
        let swipeBack = DirectionalSwipe(direction: 1)
        swipeBack.allowed = { [weak self] in self.map { !$0.closing && $0.presentedViewController == nil } ?? false }
        swipeBack.moved = { [weak self] distance in
            self?.view.endEditing(true)
            self?.view.transform = CGAffineTransform(translationX: max(0, distance), y: 0)
        }
        swipeBack.ended = { [weak self] lift in
            guard let self else { return }
            // As SwiftUI's ThreadBackSwipe: where the finger lifts decides, so
            // a drag out and back stays.
            guard let lift, lift.reach >= 72 else {
                UIView.animate(withDuration: UIKitStyle.reduceMotion ? 0 : UIKitStyle.motionFast) { self.view.transform = .identity }
                return
            }
            self.close(slid: true)
        }
        view.addGestureRecognizer(swipeBack)
        view.addInteraction(fileDrop.interaction)

        observer.start { [weak self] in self?.render() }
        composerObserver.start { [weak self] in self?.renderComposer() }
    }


    override func accessibilityPerformEscape() -> Bool { close(); return true }
    /// Escape in the reply box closes the thread, as on web; open suggestions
    /// take Escape first because the text view's own command wins.
    override var keyCommands: [UIKeyCommand]? {
        // The reply box would otherwise take Escape as a system key.
        let escape = UIKeyCommand(input: UIKeyCommand.inputEscape, modifierFlags: [], action: #selector(escapeThread))
        escape.wantsPriorityOverSystemBehavior = true
        return [escape]
    }
    @objc private func escapeThread() { close() }
    func returnFocusToComposer() { composer.returnFocus() }
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if let text = ComposerView.typed(presses), composer.typeToCompose(text) { return }
        super.pressesBegan(presses, with: event)
    }

    /// `slid`: a swipe already moved the thread aside; it leaves without the
    /// modal's slide down.
    private func close(slid: Bool = false) {
        guard !closing else { return }
        closing = true
        model.threadVisibilityChanged(rootID: nil, seq: nil)
        chat.closeThread()
        dismiss(animated: !slid && !UIKitStyle.reduceMotion) { [weak self] in self?.closed?() }
    }

    // MARK: Rendering

    private var direct: Bool { model.selectedDirectMessageID != nil }

    private func render() {
        guard let rootID = chat.threadRootID else {
            // The model closed it (another conversation, a denied thread).
            if !closing { closing = true; dismiss(animated: false) { [weak self] in self?.closed?() } }
            return
        }
        subtitle.text = direct ? "with \(chat.channelName)" : "in #\(chat.channelName)"
        if model.account != nil, let sub = chat.threadSubscription {
            let following = sub.isFollowing
            subscriptionButton.isHidden = false
            subscriptionButton.isEnabled = !chat.threadSubscriptionSaving
            subscriptionButton.setImage(UIKitStyle.icon(following ? "bell" : "bell-off")?.resized(to: 18), for: .normal)
            subscriptionButton.accessibilityLabel = following ? "Mute thread" : "Follow thread"
            subscriptionButton.tip = subscriptionButton.accessibilityLabel
        } else {
            subscriptionButton.isHidden = true
        }
        let viewer = chat.currentAuthor?.id ?? model.account?.id
        let root = chat.displayedMessages.first { $0.id == rootID }
        let replies = chat.displayedThreadMessages.filter { $0.id != rootID }
        let pending = chat.pendingMessage.flatMap { $0.threadRootId == rootID ? $0 : nil }

        var items: [Item] = []
        var nextRows: [String: MessageRowState] = [:]
        var nextDays: [String: String] = [:]
        // Date dividers as in the channel: above the root, then wherever a reply's
        // day differs from the row above it (the first reply's, without a shown root).
        let shownRootMessage = root.flatMap { $0.isDeleted ? nil : $0 }
        if let root = shownRootMessage {
            if let label = NativePresentation.dayLabel(root.createdAt) {
                let key = "day-\(root.clientMessageId)"
                nextDays[key] = label
                items.append(.day(key))
            }
            nextRows[root.clientMessageId] = MessageRowState(message: root, grouped: false, continued: false, viewerID: viewer,
                                                             focused: chat.focusedMessageID == root.id, context: RowContext(chat), inThread: true)
            items.append(.row(root.clientMessageId))
            if let count = root.thread?.replyCount, count > 0 {
                nextDays["replies"] = "\(count) \(count == 1 ? "reply" : "replies")"
                items.append(.day("replies"))
            }
        }
        firstLoad = chat.threadLoading && replies.isEmpty
        let expectsReplies = shownRootMessage.map { ($0.thread?.replyCount ?? 0) > 0 } ?? true
        if firstLoad && expectsReplies {
            if loadingEdgeRoot != rootID && loadingEdgePendingRoot != rootID {
                loadingEdgeTask?.cancel()
                loadingEdgeRoot = nil
                loadingEdgePendingRoot = rootID
                let pendingRoot = rootID
                loadingEdgeTask = Task { @MainActor [weak self] in
                    do { try await Task.sleep(for: .milliseconds(150)) } catch { return }
                    guard let self, self.chat.threadRootID == pendingRoot, self.chat.threadLoading else { return }
                    self.loadingEdgeRoot = pendingRoot
                    self.loadingEdgePendingRoot = nil
                    self.loadingEdgeTask = nil
                    self.render()
                }
            }
        } else {
            loadingEdgeTask?.cancel()
            loadingEdgeTask = nil
            loadingEdgePendingRoot = nil
            loadingEdgeRoot = nil
        }
        // Go to message on a reply, as SwiftUI's thread: reveal it if its author
        // is blocked, stop following the newest replies, and centre it.
        let focusChanged = chat.focusRevision != lastFocusRevision
        let target = focusChanged ? chat.focusedMessageID.flatMap { id in replies.first { $0.id == id } } : nil
        // A reply still loading keeps the jump pending until it arrives.
        if target != nil || !chat.threadLoading { lastFocusRevision = chat.focusRevision }
        if let target { revealed.insert(target.id) }
        let showInitialEdge = firstLoad && expectsReplies && loadingEdgeRoot == rootID
        if showInitialEdge || chat.threadError != nil || chat.threadHasMore { items.append(.edge) }
        let built = TimelineRows.build(replies, pending: pending, author: chat.currentAuthor, viewerID: viewer,
                                       focusedID: chat.focusedMessageID, chat: chat, error: chat.error,
                                       rejected: chat.sendRejected, inThread: true,
                                       blocked: chat.blockedAuthorIDs, revealed: revealed, above: shownRootMessage)
        items += built.items
        // A detached window pages toward the newest replies from after its last one.
        if chat.threadHasNewer && !firstLoad { items.append(.newer) }
        nextRows.merge(built.rows) { _, new in new }
        nextDays.merge(built.days) { _, new in new }

        if replies.isEmpty && !chat.threadLoading && chat.threadError == nil {
            status.text = chat.isPreview ? "No replies yet." : "No replies yet. Start the thread."
        } else { status.text = nil }
        status.isHidden = status.text == nil

        let switched = rootID != shownRoot
        let nextEdgeKind: TimelineEdge = chat.threadError != nil ? .failed : firstLoad ? .firstLoad : .loading
        let nextEdgeError = chat.threadError
        let nextNewerLoading = chat.threadLoading
        let survivors = Set(dataSource.snapshot().itemIdentifiers)
        var snapshot = NSDiffableDataSourceSnapshot<Int, Item>()
        snapshot.appendSections([0])
        snapshot.appendItems(items)
        let changed = items.filter { item in
            guard survivors.contains(item) else { return false }
            switch item {
            case let .row(id): return rows[id] != nextRows[id]
            case let .day(key): return days[key] != nextDays[key]
            case let .blocked(key): return runs[key] != built.runs[key]
            case .edge: return previousEdge?.kind != nextEdgeKind || previousEdge?.error != nextEdgeError
            case .newer: return previousNewerLoading != nextNewerLoading
            case .newMessages: return false
            }
        }
        let reload = changed.filter { if case let .row(id) = $0 { nextRows[id]?.remeasures(from: rows[id]) == true } else { false } }
        snapshot.reloadItems(reload)
        snapshot.reconfigureItems(changed.filter { !reload.contains($0) })
        let appended: Set<String> = !switched && followingTail && !chat.threadHasNewer && !firstLoad
            ? Set(items.compactMap(\.rowID).filter { rows[$0] == nil }) : []
        rows = nextRows
        days = nextDays
        runs = built.runs
        previousEdge = (nextEdgeKind, nextEdgeError)
        previousNewerLoading = nextNewerLoading
        shownRoot = rootID
        if switched { followingTail = true; jumpCount = 0; arriving.removeAll() }
        else if !chat.threadHasNewer {
            // Others' replies: a faint tap, and counted while the reader is up in the thread.
            let arrived = JumpToLatest.arrivals(replies, previousIDs: shownReplyIDs, viewerID: viewer, blockedIDs: chat.blockedAuthorIDs)
            if arrived > 0 { CaperHaptics.arrival() }
            if !followingTail { jumpCount += arrived }
        }
        arriving.formUnion(appended)
        shownReplyIDs = Set(replies.map(\.id))
        if target != nil { followingTail = false }
        let follow = followingTail
        let animateTail = !switched && !appended.isEmpty && !UIKitStyle.reduceMotion
        let targetItem = target.map { Item.row($0.clientMessageId) }
        dataSource.apply(snapshot, animatingDifferences: false) { [weak self] in
            guard let self else { return }
            if let targetItem, let path = self.dataSource.indexPath(for: targetItem) {
                self.collection.layoutIfNeeded()
                self.collection.scrollToItem(at: path, at: .centeredVertically, animated: false)
                self.refreshJump()
                return
            }
            defer { self.refreshJump() }
            guard follow else { return }
            self.tailScrollAnimator?.stopAnimation(true)
            self.tailScrollAnimator = nil
            self.collection.layoutIfNeeded()
            let bottom = self.tailOffset
            guard animateTail, abs(self.collection.contentOffset.y - bottom) > 0.5 else {
                self.collection.setContentOffset(CGPoint(x: 0, y: bottom), animated: false)
                return
            }
            let animator = UIViewPropertyAnimator(duration: 0.18, timingParameters: UIKitStyle.easeOut)
            animator.addAnimations { [weak self] in
                self?.collection.contentOffset = CGPoint(x: 0, y: bottom)
            }
            animator.addCompletion { [weak self] _ in
                self?.tailScrollAnimator = nil
            }
            self.tailScrollAnimator = animator
            animator.startAnimation()
        }
        // Marks the thread read; only when what's visible changes, never per render.
        let visible = "\(rootID):\(replies.last?.seq ?? "")"
        if visible != lastVisible {
            lastVisible = visible
            let model = model, seq = replies.last?.seq
            DispatchQueue.main.async { model.threadVisibilityChanged(rootID: rootID, seq: seq) }
        }
    }

    private func renderComposer() {
        // Reply in thread, or Reply while the thread is open, raises the keyboard.
        composer.claimFocus(chat, inThread: true)
        // Without Send messages the composer becomes a muted line.
        let noSend = !chat.isPreview && !chat.canSendMessages
        let ready = chat.threadRootID != nil && chat.canInteract && !chat.isPreview && !noSend
        composer.showBlocked(noSend ? SpacePermissions.cannotSend(model.account) : nil)
        composer.setAttachAllowed(chat.canAttachFiles)
        let editing = chat.isEditing(inThread: true)
        let editBlocksAttach = chat.editBlocksAttachments(inThread: true)
        let canAttachNow = chat.canAttach && !editBlocksAttach
        composer.configure(
            prompt: editing ? "Edit message" : "Reply to thread…",
            enabled: ready && !(chat.editingSession(inThread: true)?.saving ?? false),
            hasContent: chat.composerHasContent(inThread: true),
            canSend: chat.canPressSend(inThread: true),
            sending: chat.sending || (chat.editingSession(inThread: true)?.saving ?? false),
            canAttach: canAttachNow,
            attachReason: editBlocksAttach ? "GIF messages can’t include files." : chat.canAttach ? AttachCapacity.hint(chat.threadAttachmentDrafts.count) : chat.attachUnavailableReason,
            canPickExpressions: ready && !(chat.editingSession(inThread: true)?.saving ?? false),
            editing: editing
        )
        composer.show(draft: chat.threadDraft, conversation: "\(chat.editingContext):\(chat.threadRootID ?? "")")
        composer.refreshContext()
        composer.textView.pasteAttachments = canAttachNow ? { [weak chat] in chat?.pasteAttachments(inThread: true) ?? false } : nil
        composer.showLinkPreview(ready && !editing ? composerPreview : nil)
        composer.showAccessories(ready && UIKitComposerAccessories.shows(chat: chat, inThread: true)
                                 ? composerAccessories : nil)
        composer.showVoice(button: ready && !editing ? voice.button : nil, bar: voice.bar, recording: ready && !editing && voice.showsBar)
        broadcast.isHidden = editing

        let on = chat.threadBroadcast
        let target = direct ? chat.channelName : "#\(chat.channelName)"
        let text = NSMutableAttributedString(string: "Also send to ", attributes: [.font: UIKitStyle.font(11), .foregroundColor: UIKitStyle.muted])
        text.append(NSAttributedString(string: target, attributes: [.font: UIKitStyle.font(11, .bold), .foregroundColor: UIKitStyle.muted]))
        broadcast.configuration?.attributedTitle = AttributedString(text)
        broadcast.configuration?.image = UIImage(systemName: on ? "checkmark.square.fill" : "square",
                                                withConfiguration: UIImage.SymbolConfiguration(pointSize: 18))
        broadcast.configuration?.baseForegroundColor = on ? UIKitStyle.terracottaBright : UIKitStyle.muted
        broadcastRow?.isHidden = !ready
        // A preview shows its note instead of a composer, as SwiftUI.
        composer.isHidden = chat.isPreview
        broadcast.isEnabled = chat.pendingMessage == nil
        broadcast.accessibilityLabel = "Also send to \(target)"
        broadcast.accessibilityValue = on ? "1" : "0"
        // A toggle, as SwiftUI's; set traits replace UIKit's automatic disabled state.
        broadcast.accessibilityTraits = broadcast.isEnabled ? [.button, .toggleButton] : [.button, .toggleButton, .notEnabled]
    }

    private func send() {
        guard chat.canPressSend(inThread: true) else { return }
        followingTail = true
        CaperHaptics.tap()
        let chat = chat
        Task { await chat.send(inThread: true) }
    }

    private func openActions(_ id: String, picker: Bool) {
        guard let message = chat.messages.first(where: { $0.id == id }), message.call == nil else { return }
        view.endEditing(true)
        if picker {
            let chat = chat
            guard chat.canAddReactions else { return }
            present(UIKitHosting.reactionPicker(spaceID: model.conversationSpaceID) { emoji in
                Task { await chat.setReaction(messageID: id, emoji: emoji, active: true) }
            }, animated: true)
        } else {
            presentations.actions = message
        }
    }

    // MARK: Scrolling

    /// The notices, broadcast toggle and composer float over the replies' end
    /// on the backdrop. The replies reserve what they cover at their end, so
    /// the newest keeps its distance from the input; when the keyboard or
    /// composer changes the visible height, replies push clear of it instead of
    /// being covered and slide back down when it shrinks.
    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        // The composer's inset moves where replies rest, even without a scroll.
        defer { collection.recedeRows() }
        let top = composerStack.frame.minY
        let solid = top + ComposerBackdrop.sink
        backdrop.frame = CGRect(x: collection.frame.minX, y: solid - ComposerBackdrop.fade, width: collection.frame.width,
                                height: max(0, view.bounds.maxY - solid + ComposerBackdrop.fade))
        // Leave 8 points above the composer stack (plus the section's 8pt bottom inset = 16pt total).
        let covered = max(0, collection.frame.maxY - top + 8)
        let insetChanged = abs(collection.contentInset.bottom - covered) > 0.5
        let adjustment = viewportAdjuster.adjust(
            width: collection.bounds.width,
            boundsHeight: collection.bounds.height,
            topInset: collection.adjustedContentInset.top,
            bottomInset: covered,
            contentHeight: collection.contentSize.height,
            currentOffset: collection.contentOffset.y,
            followingTail: followingTail,
            canFollowTail: !chat.threadHasNewer,
            interacting: collection.isTracking || collection.isDecelerating || tailScrollAnimator != nil
        )
        if insetChanged {
            collection.contentInset.bottom = covered
        }
        if let follow = adjustment.followTail { followingTail = follow }
        if let target = adjustment.targetOffset, abs(collection.contentOffset.y - target) > 0.5 {
            collection.contentOffset.y = target
        } else if followingTail, tailScrollAnimator == nil, !collection.isTracking, !collection.isDecelerating,
                  abs(collection.contentOffset.y - tailOffset) > 0.5 {
            collection.contentOffset.y = tailOffset
        } else if insetChanged, !collection.isTracking, collection.contentOffset.y > tailOffset {
            // A shrinking composer leaves no room past the newest reply.
            collection.contentOffset.y = tailOffset
        }
        if insetChanged || adjustment.targetOffset != nil || adjustment.followTail != nil {
            refreshJump()
        }
    }

    private var tailOffset: CGFloat {
        max(-collection.adjustedContentInset.top,
            collection.contentSize.height + collection.adjustedContentInset.bottom - collection.bounds.height)
    }

    /// Shows from ten replies above the newest loaded one of a live thread; closer hides it and clears its count. A window detached from
    /// the newest replies shows it wherever the reader is, without a count.
    private func refreshJump() {
        let detached = chat.threadHasNewer
        let shows = detached || !followingTail && JumpToLatest.shows(below: collection.itemsBelowViewport, live: true)
        if !shows || detached { jumpCount = 0 }
        jump.update(shows: shows, count: jumpCount)
    }

    private func jumpToLatest() {
        // A detached window reloads the newest replies and lands at their end.
        if chat.threadHasNewer {
            followingTail = true
            let chat = chat
            Task { await chat.loadThread() }
            return
        }
        let animated = JumpToLatest.animates(distanceFromEnd: tailOffset - collection.contentOffset.y, viewport: collection.bounds.height,
                                             reduceMotion: UIKitStyle.reduceMotion)
        followingTail = true
        collection.layoutIfNeeded()
        collection.setContentOffset(CGPoint(x: 0, y: tailOffset), animated: animated)
        refreshJump()
    }

    func scrollViewDidEndScrollingAnimation(_ scrollView: UIScrollView) {
        // Rows measured on the way down move the end; settle on it.
        guard followingTail else { return }
        collection.setContentOffset(CGPoint(x: 0, y: tailOffset), animated: false)
    }

    func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
        tailScrollAnimator?.stopAnimation(true)
        tailScrollAnimator = nil
    }

    func collectionView(_ collectionView: UICollectionView, willDisplay cell: UICollectionViewCell, forItemAt indexPath: IndexPath) {
        // A reply scrolled into view starts from its receded look, not at rest.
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

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        viewportAdjuster.recordOffset(scrollView.contentOffset.y, boundsHeight: scrollView.bounds.height, bottomInset: scrollView.contentInset.bottom)
        defer { refreshJump() }
        // Replies recede under the composer as they pass, tracking every scroll.
        collection.recedeRows()
        guard scrollView.isTracking || scrollView.isDecelerating else { return }
        let bottom = scrollView.contentSize.height + scrollView.adjustedContentInset.bottom - scrollView.bounds.height
        followingTail = !chat.threadHasNewer && scrollView.contentOffset.y >= bottom - 48
        if scrollView.contentOffset.y + scrollView.adjustedContentInset.top < 400, chat.threadHasMore, !chat.threadLoading {
            let chat = chat
            Task { await chat.loadThread(older: true) }
        }
        if scrollView.contentOffset.y > bottom - 400, chat.threadHasNewer, !chat.threadLoading {
            let chat = chat
            Task { await chat.loadThread(newer: true) }
        }
    }
}
