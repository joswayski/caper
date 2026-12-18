import CaperCore
import SwiftUI
import UIKit
import UIKit.UIGestureRecognizerSubclass

/// What every row reads from the chat, read once per render rather than
/// once per row (each observed read costs a registrar access).
struct RowContext {
    let unreadThreads: Set<String>
    let canInteract: Bool
    let reactionErrors: [String: String]
    let pinErrors: [String: String]
    let focusedAt: Date
    let dateFormat: CaperDateFormat
    let timeFormat: CaperTimeFormat
    let editingMessageID: String?

    @MainActor init(_ chat: ChatModel) {
        unreadThreads = chat.unreadThreadRoots
        canInteract = chat.canInteract
        reactionErrors = chat.reactionErrors
        pinErrors = chat.pinErrors
        focusedAt = chat.focusedAt
        dateFormat = CaperDateFormatStore.shared.format
        timeFormat = CaperDateFormatStore.shared.timeFormat
        editingMessageID = chat.composerEdit?.message.id
    }
}

/// One timeline row's display state. Built per snapshot from the model; cells
/// read it only when they are realized.
struct MessageRowState: Equatable {
    /// A send that is confirmed, fails or is retried changes the row's
    /// height in ways a reconfigured cell keeps; such rows reload instead.
    func remeasures(from previous: MessageRowState?) -> Bool {
        guard let previous else { return false }
        return previous.pending != pending || previous.pendingError != pendingError || previous.pendingRejected != pendingRejected
    }


    var id: String
    /// The server's id; pending rows have none.
    var messageID: String
    var authorName: String
    var avatarID: Int?
    var picture: CaperPicture?
    var createdAt: String
    var text: String
    var mentions: [MessageMention]
    var grouped: Bool
    var continued: Bool
    var mentionsViewer: Bool
    var edited: Bool
    /// The edit history's version count, read with "(edited)".
    var revision = 1
    var deleted: Bool
    /// Files, a GIF, link cards or a forward, drawn by CaperCore's native views.
    var extras: ChatMessage?
    /// Answered cards for the message links in its text (`MessageLinkCards`).
    var linkCards: [MessageLinkCards.Card] = []
    /// The optimistic row's files, GIF and link card.
    var pendingContent: PendingMessage?
    var reactions: [ReactionChipsView.Chip] = []
    var canInteract = false
    /// A failed reaction or pin, with Retry and Dismiss.
    var reactionError: String?
    var pinError: String?
    /// The message this one replies to, shown above it.
    var replyTo: MessageReply?
    /// Under a channel row: its thread's replies, or "Replied to a thread".
    var thread: ThreadLink?
    /// Opened from the thread view: no thread link of its own.
    var inThread = false
    var pending: Bool
    var pendingError: String?
    var pendingRejected: Bool
    /// A failed send's actions, as SwiftUI's PendingMessageRow: Retry (send),
    /// or for a rejected one Edit (with an empty draft) and Dismiss.
    var pendingUploadFailed = false
    var pendingCanEdit = true
    /// "you" or the pinner's name, on a pinned message.
    var pinnedBy: String?
    var pinMine = false
    /// When the jump to this row (a link or Go to message) started: terracotta,
    /// like web. Each jump, to the same row too, changes it, so the row
    /// reconfigures and its highlight restarts.
    var jumpAt: Date?
    /// A blocked author's message the reader chose to show.
    var revealedBlocked = false
    /// The avatar and name open the author's card; guests have none.
    var authorProfile = false
    /// Pins list rows: the full date, and the card paints the background.
    var inPins = false
    /// Someone else's reply to you: terracotta tint and bar, as SwiftUI.
    var repliesToViewer = false
    /// Currently being edited inline in the composer.
    var editing = false
    var admin = false
    var guest = false
    /// The reader's date format the time and pin date are shown in: another
    /// choice changes every row, so each reconfigures.
    var dateFormat = CaperDates.current
    /// The reader's clock, for the same reason.
    var timeFormat = CaperDates.timeFormat
    /// A DM call record's line: a compact system row, no avatar or actions.
    var call: CallRecord.Line?
    /// A "joined the space" announcement: quiet single line with normal message actions, reactions, pins and threads.
    var join = false

    @MainActor
    init(message: ChatMessage, grouped: Bool, continued: Bool, viewerID: String?, focused: Bool = false, inPins: Bool = false,
         context: RowContext? = nil, inThread: Bool = false) {
        id = message.clientMessageId
        messageID = message.id
        authorName = message.author.name
        authorProfile = !message.author.isGuest
        admin = message.author.isAdmin
        guest = message.author.isGuest
        repliesToViewer = !message.isDeleted && message.author.id != viewerID && viewerID != nil
            && message.replyTo?.author.id == viewerID
        editing = !message.isDeleted && !inPins && context?.editingMessageID == message.id
        avatarID = message.author.avatarId
        picture = message.author.avatarPicture
        createdAt = message.createdAt
        // Read once from RowContext when present, falling back to the store.
        dateFormat = context?.dateFormat ?? CaperDateFormatStore.shared.format
        timeFormat = context?.timeFormat ?? CaperDateFormatStore.shared.timeFormat
        text = message.isDeleted ? "" : message.content.text
        mentions = message.content.mentions
        self.grouped = grouped
        self.continued = continued
        let call = message.isDeleted ? nil : CallRecord.line(message, viewerID: viewerID)
        let join = !message.isDeleted && message.isJoin && call == nil
        self.call = call
        self.join = join
        mentionsViewer = !join && NativePresentation.mentionsViewer(message, viewerID: viewerID)
        edited = !join && message.forward == nil && !message.isDeleted && (message.revision ?? 1) > 1
        revision = message.revision ?? 1
        deleted = message.isDeleted
        extras = !join && UIKitNativeMessageExtras.shows(message) ? message : nil
        // Answers for its message links: passive read here; visible cells ask for updates.
        linkCards = join ? [] : MainActor.assumeIsolated { MessageLinkCards.shared.cachedCards(for: message).map { $0.card } }
        pendingContent = nil
        pending = false
        pendingError = nil
        pendingRejected = false
        if let pin = message.pin, !message.isDeleted {
            pinMine = pin.author.id == viewerID
            pinnedBy = pinMine ? "you" : pin.author.name
        }
        jumpAt = focused && !inPins ? context?.focusedAt : nil
        self.inPins = inPins
        if !message.isDeleted, call == nil {
            reactions = (message.reactions ?? []).map { reaction in
                .init(emoji: reaction.emoji, count: reaction.authorIds.count, own: viewerID.map(reaction.authorIds.contains) ?? false,
                      custom: reaction.custom)
            }
        }
        self.inThread = inThread
        replyTo = message.isDeleted || join ? nil : message.replyTo
        if !inThread && !inPins && call == nil {
            if message.threadRootId == nil, let summary = message.thread, summary.replyCount > 0 {
                thread = ThreadLink(rootID: message.id, replyCount: summary.replyCount,
                                    participants: summary.participants, unread: context?.unreadThreads.contains(message.id) ?? false)
            } else if let root = message.threadRootId {
                thread = ThreadLink(rootID: root, replyCount: 0, participants: [], unread: context?.unreadThreads.contains(root) ?? false)
            }
        }
        if let context {
            canInteract = context.canInteract
            reactionError = context.reactionErrors[message.id]
            pinError = message.isDeleted ? nil : context.pinErrors[message.id]
        }
    }

    init(pending: PendingMessage, author: ChatAuthor?, grouped: Bool, error: String?, rejected: Bool,
         uploadFailed: Bool = false, canEdit: Bool = true) {
        id = pending.id
        messageID = ""
        authorName = author?.name ?? "Guest"
        avatarID = author?.avatarId
        picture = author?.avatarPicture
        // The author's badges show before the server confirms, as in SwiftUI.
        admin = author?.isAdmin == true
        guest = author?.isGuest == true
        createdAt = pending.createdAt
        text = pending.text
        mentions = []
        self.grouped = grouped
        continued = false
        mentionsViewer = false
        edited = false
        deleted = false
        extras = nil
        pendingContent = pending
        replyTo = pending.replyTo
        self.pending = true
        pendingError = error
        pendingRejected = rejected
        pendingUploadFailed = uploadFailed
        pendingCanEdit = canEdit
    }
}

/// Selectable message text drawn by TextKit 2. It sizes to its text, so the
/// collection view measures a row only when the row is realized.
final class MessageTextView: UITextView, NSTextLayoutManagerDelegate, UITextViewDelegate {
    /// The message text without decorative link symbols, for copying and VoiceOver.
    var plainText: String { LinkPills.plain(text ?? "") }
    /// A tapped person pill: its user id.
    var openMention: ((String) -> Void)?
    /// A Caper message link opens its message in the app; false: not one.
    var openMessageLink: ((URL) -> Bool)?
    /// A tapped hidden spoiler: its group.
    var revealSpoiler: ((Int) -> Void)?
    private let spoilerTaps = SpoilerTapDelegate()
    static let mentionScheme = "caper-mention"

    /// The hidden spoiler group under `point`, if any.
    func hiddenSpoiler(at point: CGPoint) -> Int? {
        guard let text = attributedText, text.length > 0, let position = closestPosition(to: point) else { return nil }
        let offset = self.offset(from: beginningOfDocument, to: position)
        for index in [offset, offset - 1] where index >= 0 && index < text.length {
            guard let group = text.attribute(NativePresentation.hiddenSpoilerAttribute, at: index, effectiveRange: nil) as? Int,
                  let start = self.position(from: beginningOfDocument, offset: index),
                  let end = self.position(from: start, offset: 1),
                  let range = textRange(from: start, to: end) else { continue }
            if selectionRects(for: range).contains(where: { $0.rect.insetBy(dx: -2, dy: -2).contains(point) }) { return group }
        }
        return nil
    }

    @objc private func spoilerTapped(_ gesture: UITapGestureRecognizer) {
        guard gesture.state == .ended, let group = hiddenSpoiler(at: gesture.location(in: self)) else { return }
        revealSpoiler?(group)
    }

    static func mentionID(_ url: URL) -> String? {
        url.scheme == mentionScheme ? URLComponents(url: url, resolvingAgainstBaseURL: false)?.path : nil
    }

    func textView(_ textView: UITextView, primaryActionFor textItem: UITextItem, defaultAction: UIAction) -> UIAction? {
        guard case let .link(url) = textItem.content else { return defaultAction }
        guard let id = Self.mentionID(url) else {
            guard MessageLinkTarget(url) != nil, let open = openMessageLink else { return defaultAction }
            return UIAction { _ in if !open(url) { UIApplication.shared.open(url) } }
        }
        return UIAction { [weak self] _ in self?.openMention?(id) }
    }

    func textView(_ textView: UITextView, menuConfigurationFor textItem: UITextItem, defaultMenu: UIMenu) -> UITextItem.MenuConfiguration? {
        // A held pill opens message actions, like any held text.
        if case let .link(url) = textItem.content, Self.mentionID(url) != nil { return nil }
        return .init(menu: defaultMenu)
    }

    init() {
        super.init(frame: .zero, textContainer: nil)
        // TextKit 2; never touch layoutManager, which would fall back to TextKit 1.
        // Lines sit at ascent + descent without the font's line gap, as SwiftUI's Text sets them.
        textLayoutManager?.usesFontLeading = false
        textLayoutManager?.delegate = self
        isEditable = false
        isSelectable = true
        isScrollEnabled = false
        // Its drag would hold the row's hold back until the finger next moves or lifts.
        textDragInteraction?.isEnabled = false
        showsVerticalScrollIndicator = false
        showsHorizontalScrollIndicator = false
        backgroundColor = .clear
        textContainerInset = .zero
        textContainer.lineFragmentPadding = 0
        dataDetectorTypes = []
        adjustsFontForContentSizeCategory = false
        // Links carry their own colour, so person pills (links too) keep theirs.
        linkTextAttributes = [:]
        delegate = self
        translatesAutoresizingMaskIntoConstraints = false
        setContentCompressionResistancePriority(.required, for: .vertical)
        accessibilityTraits.insert(.staticText)
        // A tap on a hidden spoiler reveals it; anywhere else the text view's own gestures act.
        let reveal = UITapGestureRecognizer(target: self, action: #selector(spoilerTapped(_:)))
        reveal.delegate = spoilerTaps
        addGestureRecognizer(reveal)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func textLayoutManager(_ textLayoutManager: NSTextLayoutManager, textLayoutFragmentFor location: NSTextLocation,
                           in textElement: NSTextElement) -> NSTextLayoutFragment {
        let range = textElement.elementRange
        guard let paragraph = textElement as? NSTextParagraph,
              paragraph.attributedString.length > 0 else { return NSTextLayoutFragment(textElement: textElement, range: range) }
        return LinkPillFragment.decorates(paragraph.attributedString) ? LinkPillFragment(textElement: textElement, range: range) : NSTextLayoutFragment(textElement: textElement, range: range)
    }

    override func copy(_ sender: Any?) {
        guard let range = selectedTextRange, let selected = text(in: range) else { return super.copy(sender) }
        UIPasteboard.general.string = LinkPills.plain(selected)
    }
}

/// Begins a message text's spoiler tap only over a hidden spoiler, alongside
/// the text view's own gestures.
private final class SpoilerTapDelegate: NSObject, UIGestureRecognizerDelegate {
    func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
        guard let view = gestureRecognizer.view as? MessageTextView else { return false }
        return view.hiddenSpoiler(at: gestureRecognizer.location(in: view)) != nil
    }
    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                           shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
}

/// A row's link into its thread.
struct ThreadLink: Equatable {
    let rootID: String
    /// Zero on a reply sent to the channel too: "Replied to a thread".
    let replyCount: Int
    let participants: [ChatAuthor]
    let unread: Bool
}

/// What a row's hosted SwiftUI leaves need from the conversation.
struct RowHost {
    let chat: ChatModel
    let present: UIKitHosting.Present
    let openForward: (ChatMessage) -> Void
    /// The long-press sheet; `true` opens straight to the emoji picker.
    var actions: (_ messageID: String, _ picker: Bool) -> Void = { _, _ in }
    var reactors: (_ messageID: String, _ emoji: String) -> Void = { _, _ in }
    var openThread: (_ rootID: String) -> Void = { _ in }
    var prefetchThread: (_ rootID: String) -> Void = { _ in }
    /// A person pill or the author's avatar or name: their profile card.
    var openMention: (_ messageID: String, _ userID: String) -> Void = { _, _ in }
    var openAuthor: (_ messageID: String) -> Void = { _ in }
    /// "Pinned by …": the pinner's card.
    var openPinner: (_ messageID: String) -> Void = { _ in }
    /// "(edited)": the edit history.
    var history: (_ messageID: String) -> Void = { _ in }
    /// A Caper message link: opens its message; false when it is not one.
    var openMessageLink: (URL) -> Bool = { _ in false }
}

/// One message: avatar or grouped gutter, header, text and its notes. The
/// timeline's cells and the Pins cards host it.
final class MessageRowView: UIView, UIGestureRecognizerDelegate, UITextViewDelegate {
    private static let joinScheme = "caper-join"
    private let avatar = AvatarView(side: 34)
    /// Created lazily on "joined the space" rows so ordinary messages do not
    /// allocate an unused avatar, icon, stack and TextKit view.
    private var joinIcon: UIImageView?
    private var joinLine: UIStackView?
    private var joinFace: AvatarView?
    private var joinText: UITextView?
    private let gutter = UIView()
    private let name = UIKitStyle.label(size: 13, weight: .bold)
    private let time = UIKitStyle.label(size: 10, color: UIKitStyle.muted)
    private let edited = UIKitStyle.label("(edited)", size: 10, color: UIKitStyle.muted)
    private let adminBadge = MessageRowView.badge("ADMIN", color: UIKitStyle.pinGold, fill: UIKitStyle.pinGold.withAlphaComponent(0.1),
                                                  stroke: UIKitStyle.pinGold.withAlphaComponent(0.55), label: "Admin")
    private let guestBadge = MessageRowView.badge("GUEST", color: UIKitStyle.muted, fill: .clear, stroke: UIKitStyle.border, label: "Guest")
    private let header = UIStackView()
    private let body = MessageTextView()
    private let note = UIKitStyle.label(size: 12, color: UIKitStyle.muted)
    private let extras = HostedView()
    private var nativeExtras: UIKitNativeMessageExtras?
    private let chips = ReactionChipsView()
    /// A failed reaction or pin inline with Retry and Dismiss; a failed send
    /// as SwiftUI's PendingMessageRow, its actions under the message.
    private let errors = UIStackView()
    private let errorActions = UIStackView()
    private let errorText = UIKitStyle.label(size: 11, weight: .medium, color: UIKitStyle.error)
    private lazy var errorRetry = CaperButton("Retry", kind: .compact, size: 12) { [weak self] in self?.retryError() }
    private lazy var errorDismiss = CaperButton("Dismiss", kind: .compact, size: 12) { [weak self] in self?.dismissError() }
    private lazy var errorEdit = CaperButton("Edit", kind: .compact, size: 12) { [weak self] in
        _ = self?.host?.chat.discardRejected(edit: true)
    }
    /// The text column's width, for laying out reaction chips.
    var columnWidth: CGFloat = 0
    /// The model and a presenter for the hosted extras (media viewer, forwards).
    var host: RowHost?
    private let column = UIStackView()
    private let accent = UIView()
    private let tint = UIView()
    /// View original's highlight, over the row's own tint and bar while it fades (`JumpHighlight`).
    private let jumpTint = UIView()
    private let jumpAccent = UIView()
    private var jumpStart: Date?
    private var jumpFade: Task<Void, Never>?
    /// Pointer hover highlight on iPadOS/trackpad, layered over mention/pin tints.
    private let hover = UIView()
    /// SwiftUI's press highlight: a faint wash while a finger is down on the row.
    private let press = UIView()
    private let pinBadge = UIKitStyle.label(size: 10, weight: .medium, color: UIKitStyle.muted)
    private let replyContext = HostedView()
    private var nativeReply: UIKitNativeReplyContext?
    private let above = UIStackView()
    private let threadLink = ThreadLinkButton()
    private var tintTop: NSLayoutConstraint!
    private var top: NSLayoutConstraint!
    private var badgeTop: NSLayoutConstraint!
    private var columnUnderBadge: NSLayoutConstraint!
    private var bottom: NSLayoutConstraint!
    private var avatarWidth: NSLayoutConstraint!
    private var state: MessageRowState?
    /// Spoiler groups the reader revealed in this row's text (not persisted).
    private var revealedSpoilers = Set<Int>()
    private var authorTaps: [UITapGestureRecognizer] = []
    var retry: (() -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        tint.translatesAutoresizingMaskIntoConstraints = false
        accent.translatesAutoresizingMaskIntoConstraints = false
        accent.backgroundColor = UIKitStyle.terracotta
        self.addSubview(tint)
        for (view, color) in [(jumpTint, UIKitStyle.terracotta.withAlphaComponent(0.12)), (jumpAccent, UIKitStyle.terracotta)] {
            view.translatesAutoresizingMaskIntoConstraints = false
            view.backgroundColor = color
            view.isUserInteractionEnabled = false
            view.alpha = 0
        }
        self.addSubview(jumpTint)
        hover.translatesAutoresizingMaskIntoConstraints = false
        hover.backgroundColor = UIKitStyle.text.withAlphaComponent(0.06)
        hover.isUserInteractionEnabled = false
        hover.isHidden = true
        self.addSubview(hover)
        press.translatesAutoresizingMaskIntoConstraints = false
        press.backgroundColor = UIKitStyle.text.withAlphaComponent(0.08)
        press.isUserInteractionEnabled = false
        press.isHidden = true
        self.addSubview(press)
        self.addSubview(accent)
        self.addSubview(jumpAccent)

        header.axis = .horizontal
        header.alignment = .firstBaseline
        header.spacing = 7
        [name, adminBadge, guestBadge, time, edited].forEach(header.addArrangedSubview)
        adminBadge.layer.shadowColor = UIKitStyle.pinGold.cgColor
        adminBadge.layer.shadowOpacity = 0.45
        adminBadge.layer.shadowRadius = 4
        adminBadge.layer.shadowOffset = .zero
        name.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        name.lineBreakMode = .byTruncatingTail
        time.setContentHuggingPriority(.required, for: .horizontal)
        edited.setContentHuggingPriority(.required, for: .horizontal)
        header.addArrangedSubview(UIView())
        // VoiceOver reads the header as one element: who and when. Not a
        // heading, as in SwiftUI: the heading rotor steps through days.
        header.isAccessibilityElement = true

        note.numberOfLines = 0
        column.axis = .vertical
        column.spacing = 4
        column.alignment = .fill
        errorText.numberOfLines = 0
        [errorRetry, errorEdit, errorDismiss, UIView()].forEach(errorActions.addArrangedSubview)
        [errorText, errorActions].forEach(errors.addArrangedSubview)
        errorText.setContentHuggingPriority(.required, for: .horizontal)
        for button in [errorRetry, errorEdit, errorDismiss] { button.setContentHuggingPriority(.required, for: .horizontal) }
        errors.isHidden = true
        [header, body, extras, chips, errors, threadLink, note].forEach(column.addArrangedSubview)
        // Holding a row opens its actions, as on SwiftUI's iPhone layout.
        let hold = HoldRecognizer(target: self, action: #selector(held(_:)))
        hold.minimumPressDuration = 0.5
        hold.delegate = self
        // The wash is the hold's own: it shows only while the hold can still fire.
        hold.waiting = { [weak self, weak hold] waiting in
            guard let self, let hold else { return }
            self.press.isHidden = !(waiting && self.state.map { !$0.pending && !$0.messageID.isEmpty && $0.call == nil } == true
                && self.gestureRecognizerShouldBegin(hold))
        }
        addGestureRecognizer(hold)
        addGestureRecognizer(UIHoverGestureRecognizer(target: self, action: #selector(pointerHovered(_:))))
        // "(edited)" opens the history; "Pinned by" the pinner's card.
        for (view, action) in [(edited, #selector(openHistory)), (pinBadge, #selector(openPinner))] as [(UIView, Selector)] {
            view.addGestureRecognizer(UITapGestureRecognizer(target: self, action: action))
            view.isUserInteractionEnabled = true
        }
        pinBadge.accessibilityTraits = .button
        edited.isAccessibilityElement = true
        edited.accessibilityHint = "Opens message history"
        edited.accessibilityTraits = .button
        // The avatar and name open the author's card; pills open theirs.
        for view in [gutter, name] as [UIView] {
            let tap = UITapGestureRecognizer(target: self, action: #selector(openAuthor))
            view.addGestureRecognizer(tap)
            view.isUserInteractionEnabled = true
            authorTaps.append(tap)
        }
        body.openMention = { [weak self] id in
            guard let self, let messageID = self.state?.messageID, !messageID.isEmpty else { return }
            self.host?.openMention(messageID, id)
        }
        body.openMessageLink = { [weak self] url in self?.host?.openMessageLink(url) ?? false }
        body.revealSpoiler = { [weak self] group in self?.reveal([group]) }
        chips.toggle = { [weak self] emoji in self?.toggle(emoji) }
        chips.showReactors = { [weak self] emoji in
            guard let self, let id = self.state?.messageID, !id.isEmpty else { return }
            self.host?.reactors(id, emoji)
        }
        chips.addReaction = { [weak self] in
            guard let self, let id = self.state?.messageID, !id.isEmpty else { return }
            self.host?.actions(id, true)
        }
        column.translatesAutoresizingMaskIntoConstraints = false

        gutter.translatesAutoresizingMaskIntoConstraints = false
        gutter.addSubview(avatar)
        // The header names the author; the picture adds nothing for VoiceOver.
        gutter.accessibilityElementsHidden = true
        self.addSubview(gutter)
        self.addSubview(column)
        pinBadge.isHidden = true
        replyContext.isHidden = true
        above.axis = .vertical
        above.alignment = .leading
        above.spacing = 5
        above.translatesAutoresizingMaskIntoConstraints = false
        [pinBadge, replyContext].forEach(above.addArrangedSubview)
        replyContext.widthAnchor.constraint(equalTo: above.widthAnchor).isActive = true
        self.addSubview(above)
        threadLink.addAction(UIAction { [weak self] _ in
            guard let self, let link = self.state?.thread else { return }
            self.host?.prefetchThread(link.rootID)
        }, for: .touchDown)
        threadLink.addAction(UIAction { [weak self] _ in
            guard let self, let link = self.state?.thread else { return }
            self.host?.openThread(link.rootID)
        }, for: .touchUpInside)
        let threadHover = UIHoverGestureRecognizer(target: self, action: #selector(hoverThreadLink(_:)))
        threadLink.addGestureRecognizer(threadHover)

        tintTop = tint.topAnchor.constraint(equalTo: self.topAnchor, constant: 12)
        top = column.topAnchor.constraint(equalTo: tint.topAnchor, constant: 4)
        badgeTop = above.topAnchor.constraint(equalTo: tint.topAnchor, constant: 4)
        columnUnderBadge = column.topAnchor.constraint(equalTo: above.bottomAnchor, constant: 5)
        bottom = column.bottomAnchor.constraint(equalTo: self.bottomAnchor, constant: -4)
        bottom.priority = .init(999)
        avatarWidth = gutter.widthAnchor.constraint(equalToConstant: 34)
        NSLayoutConstraint.activate([
            tint.leadingAnchor.constraint(equalTo: self.leadingAnchor),
            tint.trailingAnchor.constraint(equalTo: self.trailingAnchor),
            tintTop,
            tint.bottomAnchor.constraint(equalTo: self.bottomAnchor),
            jumpTint.leadingAnchor.constraint(equalTo: tint.leadingAnchor),
            jumpTint.trailingAnchor.constraint(equalTo: tint.trailingAnchor),
            jumpTint.topAnchor.constraint(equalTo: tint.topAnchor),
            jumpTint.bottomAnchor.constraint(equalTo: tint.bottomAnchor),
            jumpAccent.leadingAnchor.constraint(equalTo: accent.leadingAnchor),
            jumpAccent.widthAnchor.constraint(equalTo: accent.widthAnchor),
            jumpAccent.topAnchor.constraint(equalTo: accent.topAnchor),
            jumpAccent.bottomAnchor.constraint(equalTo: accent.bottomAnchor),
            hover.leadingAnchor.constraint(equalTo: self.leadingAnchor),
            hover.trailingAnchor.constraint(equalTo: self.trailingAnchor),
            hover.topAnchor.constraint(equalTo: tint.topAnchor),
            hover.bottomAnchor.constraint(equalTo: self.bottomAnchor),
            press.leadingAnchor.constraint(equalTo: self.leadingAnchor),
            press.trailingAnchor.constraint(equalTo: self.trailingAnchor),
            press.topAnchor.constraint(equalTo: tint.topAnchor),
            press.bottomAnchor.constraint(equalTo: self.bottomAnchor),
            accent.leadingAnchor.constraint(equalTo: self.leadingAnchor),
            accent.widthAnchor.constraint(equalToConstant: 3),
            accent.topAnchor.constraint(equalTo: tint.topAnchor),
            accent.bottomAnchor.constraint(equalTo: self.bottomAnchor),
            gutter.leadingAnchor.constraint(equalTo: self.leadingAnchor, constant: 18),
            gutter.topAnchor.constraint(equalTo: column.topAnchor),
            avatarWidth,
            avatar.topAnchor.constraint(equalTo: gutter.topAnchor),
            avatar.leadingAnchor.constraint(equalTo: gutter.leadingAnchor),
            gutter.heightAnchor.constraint(greaterThanOrEqualToConstant: 1),
            column.leadingAnchor.constraint(equalTo: gutter.trailingAnchor, constant: 10),
            column.trailingAnchor.constraint(equalTo: self.trailingAnchor, constant: -18),
            above.leadingAnchor.constraint(equalTo: column.leadingAnchor),
            above.trailingAnchor.constraint(equalTo: column.trailingAnchor),
            badgeTop, top, bottom,
            self.bottomAnchor.constraint(greaterThanOrEqualTo: gutter.bottomAnchor, constant: 4),
        ])
        // The row contains its header and text as separate VoiceOver elements,
        // so readers can move into the text and select it.
        isAccessibilityElement = false
        accessibilityContainerType = .semanticGroup
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private func ensureJoinViews() -> (icon: UIImageView, line: UIStackView, face: AvatarView, text: UITextView) {
        if let icon = joinIcon, let line = joinLine, let face = joinFace, let text = joinText {
            return (icon, line, face, text)
        }
        let icon = UIImageView(image: UIImage(systemName: "person.badge.plus",
                                              withConfiguration: UIImage.SymbolConfiguration(pointSize: 13, weight: .semibold)))
        icon.tintColor = UIKitStyle.terracottaBright
        icon.contentMode = .center
        icon.isAccessibilityElement = false
        icon.isHidden = true
        icon.translatesAutoresizingMaskIntoConstraints = false
        gutter.addSubview(icon)
        NSLayoutConstraint.activate([
            icon.centerXAnchor.constraint(equalTo: gutter.centerXAnchor),
            icon.centerYAnchor.constraint(equalTo: gutter.topAnchor, constant: 11),
            icon.widthAnchor.constraint(equalToConstant: 20),
            icon.heightAnchor.constraint(equalToConstant: 20),
        ])
        let face = AvatarView(side: 22)
        face.isUserInteractionEnabled = false
        face.isAccessibilityElement = false
        face.accessibilityElementsHidden = true
        let text = UITextView()
        text.isEditable = false
        text.isScrollEnabled = false
        text.backgroundColor = .clear
        text.textContainerInset = .zero
        text.textContainer.lineFragmentPadding = 0
        text.textDragInteraction?.isEnabled = false
        text.adjustsFontForContentSizeCategory = true
        text.linkTextAttributes = [.foregroundColor: UIKitStyle.text]
        text.delegate = self
        let line = UIStackView()
        line.axis = .horizontal
        line.alignment = .center
        line.spacing = 10
        line.isHidden = true
        [face, text].forEach(line.addArrangedSubview)
        column.insertArrangedSubview(line, at: 0)
        joinIcon = icon
        joinLine = line
        joinFace = face
        joinText = text
        return (icon, line, face, text)
    }

    func configure(_ row: MessageRowState) {
        // Another message, or new text, hides its spoilers again.
        if state?.id != row.id || state?.text != row.text { revealedSpoilers = [] }
        if state?.id != row.id || row.pending { hover.isHidden = true }
        state = row
        authorTaps.forEach { $0.isEnabled = row.authorProfile && !row.pending && row.call == nil && !row.join }
        // Inter-group spacing stays outside the highlight/tint layers so every
        // row has symmetric vertical padding when hovered, pressed or tinted.
        tintTop.constant = (row.grouped || row.inPins || row.join) ? 0 : 12
        let verticalPadding: CGFloat = row.join ? 6 : row.grouped ? 3 : 4
        top.constant = verticalPadding
        badgeTop.constant = verticalPadding
        bottom.constant = -verticalPadding
        // "Pinned by …" heads the row, over the text column.
        pinBadge.isHidden = row.pinnedBy == nil
        if let host, let reply = row.replyTo {
            if let nativeReply { nativeReply.update(reference: reply, motionKey: row.id) }
            else { nativeReply = UIKitNativeReplyContext(reference: reply, motionKey: row.id, chat: host.chat) }
            replyContext.show(nativeReply)
            replyContext.isHidden = false
        } else {
            replyContext.show(nil as UIView?); nativeReply = nil
            replyContext.isHidden = true
        }
        let hasAbove = !pinBadge.isHidden || !replyContext.isHidden
        // Deactivate before activating, so the two never conflict for a frame.
        if hasAbove { top.isActive = false; columnUnderBadge.isActive = true }
        else { columnUnderBadge.isActive = false; top.isActive = true }
        if let pinnedBy = row.pinnedBy {
            pinBadge.attributedText = Self.pinBadge("Pinned by \(pinnedBy)")
            pinBadge.accessibilityLabel = "Pinned by \(pinnedBy)"
            pinBadge.accessibilityHint = "Opens their profile"
            pinBadge.accessibilityIdentifier = "pinned-by-\(row.messageID)"
        }
        // A call record or join announcement has no author/time header or 34pt avatar.
        header.isHidden = row.grouped || row.call != nil || row.join
        avatar.isHidden = row.grouped || row.call != nil || row.join
        if !row.join {
            joinIcon?.isHidden = true
            joinLine?.isHidden = true
        }
        if !avatar.isHidden { avatar.show(name: row.authorName, avatarID: row.avatarID, picture: row.picture) }
        name.text = row.authorName
        let timeText = row.inPins ? Self.fullDate(row.createdAt, format: row.dateFormat, timeFormat: row.timeFormat)
            : NativePresentation.time(row.createdAt, format: row.dateFormat, timeFormat: row.timeFormat)
        time.text = row.pending ? (row.pendingError == nil ? "Sending…" : "") : timeText
        edited.isHidden = !row.edited
        // SwiftUI reads "Message history, version N"; this also says it was edited.
        edited.accessibilityLabel = "Edited, version \(row.revision)"
        edited.accessibilityIdentifier = "message-edited-\(row.messageID)"
        adminBadge.isHidden = !row.admin
        guestBadge.isHidden = !row.guest
        header.accessibilityLabel = [row.authorName, row.admin ? "Admin" : "", row.guest ? "Guest" : "",
                                     row.pending ? "sending" : timeText]
            .filter { !$0.isEmpty }.joined(separator: ", ")

        tint.backgroundColor = Self.background(row)
        let isEditing = row.editing && !row.inPins
        let isPinned = row.pinnedBy != nil && !row.inPins
        let highlighted = !isPinned && (row.mentionsViewer || row.repliesToViewer)
        accent.isHidden = !(isEditing || isPinned || highlighted || row.revealedBlocked)
        accent.backgroundColor = isEditing ? UIKitStyle.terracotta : (isPinned ? UIKitStyle.pinGold : (highlighted ? UIKitStyle.terracotta : UIKitStyle.border))
        jumpStart = row.jumpAt
        paintJump()

        if let host, row.extras != nil || row.pendingContent.map(UIKitNativeMessageExtras.shows) == true {
            if nativeExtras == nil {
                nativeExtras = UIKitNativeMessageExtras(chat: host.chat, present: host.present, openForward: host.openForward)
            }
            if let message = row.extras { nativeExtras?.update(message) }
            else if let pending = row.pendingContent { nativeExtras?.update(pending) }
            extras.show(nativeExtras)
        } else {
            extras.show(nil as UIView?); nativeExtras = nil
        }
        extras.isHidden = row.extras == nil && !(row.pendingContent.map(UIKitNativeMessageExtras.shows) ?? false)
        chips.configure(row.reactions, messageID: row.messageID, canInteract: row.canInteract, width: max(columnWidth, 120))
        chipsWidth = columnWidth
        if let error = row.pendingError {
            errorText.text = row.pendingUploadFailed ? error : "\(row.pendingRejected ? "Not sent." : "May not have sent.") \(error)"
            errorRetry.setTitle(row.pendingUploadFailed ? "Retry" : "Retry send")
        } else {
            errorText.text = row.reactionError ?? row.pinError
            errorRetry.setTitle("Retry")
        }
        let rejected = row.pendingError != nil && row.pendingRejected
        errorRetry.isHidden = rejected
        // A GIF has no draft to return to.
        errorEdit.isHidden = !rejected || row.pendingContent?.gif != nil
        errorEdit.isEnabled = row.pendingCanEdit
        errorEdit.accessibilityHint = row.pendingCanEdit ? nil : "Clear your current draft to edit this message."
        errorDismiss.isHidden = row.pendingError != nil && !rejected
        let sending = row.pendingError != nil
        errors.axis = sending ? .vertical : .horizontal
        errors.alignment = sending ? .fill : .center
        errors.spacing = sending ? 5 : 8
        errorActions.spacing = sending ? 12 : 8
        threadLink.isHidden = row.thread == nil
        if let link = row.thread { threadLink.configure(link) }
        errors.isHidden = errorText.text == nil
        errorRetry.isEnabled = row.canInteract || row.pending

        if row.join {
            let join = ensureJoinViews()
            join.icon.isHidden = false
            join.line.isHidden = false
            join.face.show(name: row.authorName, avatarID: row.avatarID, picture: row.picture)
            let line = NSMutableAttributedString()
            var nameAttributes: [NSAttributedString.Key: Any] = [
                .font: UIKitStyle.font(13, .bold), .foregroundColor: UIKitStyle.text,
            ]
            if row.authorProfile {
                nameAttributes[.link] = URL(string: "\(Self.joinScheme):0")!
            }
            line.append(NSAttributedString(string: row.authorName, attributes: nameAttributes))
            line.append(NSAttributedString(string: JoinRuns.suffix, attributes: [.font: UIKitStyle.font(13), .foregroundColor: UIKitStyle.muted]))
            line.append(NSAttributedString(string: "  " + timeText, attributes: [.font: UIKitStyle.font(10), .foregroundColor: UIKitStyle.muted]))
            join.text.attributedText = line
            join.text.accessibilityLabel = "\(JoinRuns.sentence(row.authorName)), \(timeText)"
            join.text.accessibilityIdentifier = "join-line-\(row.messageID)"
            body.isHidden = true
            body.attributedText = nil
            note.isHidden = true
            note.text = nil
        } else if let call = row.call {
            joinFace?.cancel()
            joinText?.attributedText = nil
            body.isHidden = false
            body.attributedText = Self.callText(call, time: timeText)
            note.isHidden = true
            note.text = nil
        } else if row.deleted {
            joinFace?.cancel()
            joinText?.attributedText = nil
            body.isHidden = true
            // A reused cell's old text would otherwise lend this row its links' actions.
            body.attributedText = nil
            note.isHidden = false
            note.text = "This message was deleted."
        } else {
            joinFace?.cancel()
            joinText?.attributedText = nil
            body.isHidden = row.text.isEmpty
            body.attributedText = row.text.isEmpty ? nil : Self.render(row, revealed: revealedSpoilers)
            note.isHidden = true
            note.text = nil
            note.textColor = UIKitStyle.muted
        }
        self.alpha = row.pending && row.pendingError == nil ? 0.6 : 1
        body.accessibilityIdentifier = "message-text-\(row.id)"
        describeBody(row, timeText: timeText)
        // A grouped row without text has no header or body to name it; its
        // gutter reads "Author, time", like SwiftUI's.
        let gutterSpeaks = row.grouped && !row.join && body.isHidden
        gutter.isAccessibilityElement = gutterSpeaks
        gutter.accessibilityElementsHidden = !gutterSpeaks
        gutter.accessibilityLabel = gutterSpeaks ? "\(row.authorName), \(timeText)" : nil
    }

    /// The text's VoiceOver label ("Spoiler" for each hidden one) and the
    /// row's actions, which follow the links and spoilers it shows.
    private func describeBody(_ row: MessageRowState, timeText: String) {
        let assistive = UIAccessibility.isVoiceOverRunning || UIAccessibility.isSwitchControlRunning
        guard assistive else {
            body.accessibilityLabel = row.call.map { CallRecord.accessibilityLabel($0, time: timeText) }
                ?? (row.grouped ? "\(row.authorName), \(timeText): \(row.text)" : row.text)
            body.accessibilityValue = nil
            [header, body, note, gutter].forEach { $0.accessibilityCustomActions = nil }
            joinText?.accessibilityCustomActions = nil
            return
        }
        let shown = body.attributedText ?? NSAttributedString()
        let spoken = LinkPills.plain(NativePresentation.spokenText(shown))
        body.accessibilityLabel = row.call.map { CallRecord.accessibilityLabel($0, time: timeText) }
            ?? (row.grouped ? "\(row.authorName), \(timeText): \(spoken)" : spoken)
        // UITextView would otherwise read its whole text, hidden spoilers included.
        body.accessibilityValue = NativePresentation.hiddenSpoilers(in: shown).isEmpty ? nil : ""
        // "Message actions" and the rest belong to the whole row, as SwiftUI's:
        // every element that can stand for it carries them, so rows without
        // text (files, voice, GIFs, deleted) keep them too.
        // A call record offers none.
        let rowActions = row.call == nil ? actions(for: row) : []
        [header, body, note, gutter].forEach { $0.accessibilityCustomActions = rowActions }
        joinText?.accessibilityCustomActions = rowActions
    }

    /// Shows the spoiler groups, in place: the same glyphs, so the row keeps its height.
    private func reveal(_ groups: Set<Int>) {
        guard let state, !state.deleted, state.call == nil, !state.text.isEmpty, !groups.isSubset(of: revealedSpoilers) else { return }
        revealedSpoilers.formUnion(groups)
        body.attributedText = Self.render(state, revealed: revealedSpoilers)
        let timeText = state.inPins ? Self.fullDate(state.createdAt, format: state.dateFormat, timeFormat: state.timeFormat)
            : NativePresentation.time(state.createdAt, format: state.dateFormat, timeFormat: state.timeFormat)
        describeBody(state, timeText: timeText)
        UIAccessibility.post(notification: .layoutChanged, argument: body)
    }

    private var chipsWidth: CGFloat = 0

    /// Whether this row has width-dependent subviews (media, reply quote, or
    /// reaction chips) that need a pre-measure layout pass before fitting.
    var needsPreMeasureLayout: Bool { !extras.isHidden || !replyContext.isHidden || !chips.isHidden }

    /// Called by the cell before it measures itself at `width`, so the reply
    /// card wraps its quote at the column's width rather than at zero.
    func prepareFitting(width: CGFloat) {
        nativeReply?.fittingWidth = width - 18 - avatarWidth.constant - 10 - 18
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if !adminBadge.isHidden, adminBadge.bounds.width > 0, adminBadge.bounds.height > 0 {
            adminBadge.layer.shadowPath = UIBezierPath(roundedRect: adminBadge.bounds, cornerRadius: adminBadge.layer.cornerRadius).cgPath
        }
        // A rotation or a different card width rewraps the chips.
        let width = column.bounds.width
        if width > 0, abs(width - chipsWidth) > 0.5, let state {
            columnWidth = width
            chips.configure(state.reactions, messageID: state.messageID, canInteract: state.canInteract, width: width)
            chipsWidth = width
        }
    }

    /// A hold opens message actions rather than the text's loupe; double-tap
    /// still selects words, and the sheet offers Copy text.
    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                           shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
        other is UILongPressGestureRecognizer
            && (other.view?.isDescendant(of: body) == true || joinText.map { other.view?.isDescendant(of: $0) == true } == true)
    }

    func textView(_ textView: UITextView, primaryActionFor textItem: UITextItem, defaultAction: UIAction) -> UIAction? {
        guard let joinText, textView === joinText, case let .link(url) = textItem.content, url.scheme == Self.joinScheme else { return nil }
        return UIAction { [weak self] _ in self?.openAuthor() }
    }

    func textView(_ textView: UITextView, menuConfigurationFor textItem: UITextItem, defaultMenu: UIMenu) -> UITextItem.MenuConfiguration? { nil }

    override func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
        guard gestureRecognizer.view === self else { return super.gestureRecognizerShouldBegin(gestureRecognizer) }
        // Chips have their own hold (who reacted).
        let point = gestureRecognizer.location(in: chips)
        return chips.isHidden || !chips.bounds.contains(point)
    }

    @objc private func openHistory() {
        guard let state, state.edited, !state.messageID.isEmpty else { return }
        host?.history(state.messageID)
    }

    @objc private func openPinner() {
        guard let state, state.pinnedBy != nil, !state.messageID.isEmpty else { return }
        host?.openPinner(state.messageID)
    }

    /// SwiftUI's AdminBadge and guest marker: 9pt bold caps in a 4pt-cornered box.
    private static func badge(_ text: String, color: UIColor, fill: UIColor, stroke: UIColor, label: String) -> UILabel {
        let badge = PaddedLabel()
        badge.padding = 10
        badge.text = text
        badge.font = UIKitStyle.font(9, .bold)
        badge.textColor = color
        badge.backgroundColor = fill
        badge.layer.borderColor = stroke.cgColor
        badge.layer.borderWidth = 1
        badge.layer.cornerRadius = CaperTheme.Radius.small
        badge.textAlignment = .center
        badge.setContentHuggingPriority(.required, for: .horizontal)
        badge.setContentCompressionResistancePriority(.required, for: .horizontal)
        badge.isHidden = true
        badge.accessibilityLabel = label
        return badge
    }

    @objc private func openAuthor() {
        guard let state, state.authorProfile, !state.messageID.isEmpty else { return }
        host?.openAuthor(state.messageID)
    }

    @objc private func pointerHovered(_ gesture: UIHoverGestureRecognizer) {
        let canHighlight = state.map { !$0.pending && !$0.messageID.isEmpty && $0.call == nil } == true
        let active = canHighlight && (gesture.state == .began || gesture.state == .changed)
        hover.isHidden = !active
    }

    @objc private func held(_ gesture: UILongPressGestureRecognizer) {
        guard gesture.state == .began else { return }
        press.isHidden = true
        guard let state, !state.pending, !state.messageID.isEmpty, state.call == nil else { return }
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        host?.actions(state.messageID, false)
    }

    private func toggle(_ emoji: String) {
        guard let state, let chat = host?.chat, !state.messageID.isEmpty, state.canInteract else { return }
        let own = state.reactions.first { $0.emoji == emoji }?.own ?? false
        CaperHaptics.tap()
        Task { await chat.setReaction(messageID: state.messageID, emoji: emoji, active: !own) }
    }

    private func retryError() {
        guard let state, let chat = host?.chat else { return }
        if state.pending { retry?(); return }
        if state.reactionError != nil { Task { await chat.retryReaction(messageID: state.messageID) } }
        else if state.pinError != nil { Task { await chat.retryPin(messageID: state.messageID) } }
    }

    @objc private func hoverThreadLink(_ recognizer: UIHoverGestureRecognizer) {
        guard recognizer.state == .began, let link = state?.thread else { return }
        host?.prefetchThread(link.rootID)
    }

    private func dismissError() {
        guard let state, let chat = host?.chat else { return }
        if state.pending { _ = chat.discardRejected(); return }
        if state.reactionError != nil { chat.reactionErrors[state.messageID] = nil }
        else { chat.pinErrors[state.messageID] = nil }
    }

    /// Crossfades the jump highlight back to the row's own tint and bar, a frame at a time while it fades.
    @discardableResult private func paintJump() -> CGFloat {
        let strength = jumpStart.map { JumpHighlight.strength(since: $0) } ?? 0
        jumpTint.alpha = strength; jumpAccent.alpha = strength; tint.alpha = 1 - strength
        if strength > 0 {
            if jumpFade == nil {
                jumpFade = Task { [weak self] in
                    while true {
                        do { try await Task.sleep(for: .milliseconds(33)) } catch { return }
                        guard let self else { return }
                        if self.paintJump() == 0 { self.jumpFade = nil; return }
                    }
                }
            }
        } else {
            jumpFade?.cancel()
            jumpFade = nil
        }
        return strength
    }

    /// SwiftUI's rowBackground: pins, then mentions of you. The jump target's
    /// highlight fades over it (`paintJump`).
    private static func background(_ row: MessageRowState) -> UIColor {
        if row.inPins { return .clear }
        if row.editing { return UIKitStyle.terracotta.withAlphaComponent(0.13) }
        if row.pinnedBy != nil { return UIKitStyle.pinGold.withAlphaComponent(0.11) }
        if row.repliesToViewer { return UIKitStyle.terracotta.withAlphaComponent(0.12) }
        if row.mentionsViewer { return UIKitStyle.terracotta.withAlphaComponent(0.08) }
        if row.revealedBlocked { return UIKitStyle.surface }
        // Other replies get a faint wash.
        return row.replyTo != nil ? UIKitStyle.text.withAlphaComponent(0.03) : .clear
    }

    private static func pinBadge(_ text: String) -> NSAttributedString {
        let result = NSMutableAttributedString()
        if let icon = UIKitStyle.icon("pin")?.resized(to: 12).withTintColor(UIKitStyle.pinGold, renderingMode: .alwaysOriginal) {
            let attachment = NSTextAttachment(image: icon)
            attachment.bounds = CGRect(x: 0, y: -2, width: 12, height: 12)
            result.append(NSAttributedString(attachment: attachment))
            result.append(NSAttributedString(string: " "))
        }
        result.append(NSAttributedString(string: text))
        return result
    }

    /// A call record's one line: the call button's phone, the author's name
    /// in the name style, the rest muted, then the time as in headers.
    private static func callText(_ line: CallRecord.Line, time: String) -> NSAttributedString {
        let muted: [NSAttributedString.Key: Any] = [.font: UIKitStyle.font(13), .foregroundColor: UIKitStyle.muted]
        let tint: UIColor = switch line.tone {
        case .live: CaperTheme.UI.voiceSessionGreen
        case .neutral: UIKitStyle.muted
        case .missed: UIKitStyle.error
        }
        let result = NSMutableAttributedString()
        if let icon = UIKitStyle.icon("phone")?.resized(to: 14).withTintColor(tint, renderingMode: .alwaysOriginal) {
            let attachment = NSTextAttachment(image: icon)
            attachment.bounds = CGRect(x: 0, y: -2, width: 14, height: 14)
            result.append(NSAttributedString(attachment: attachment))
            result.append(NSAttributedString(string: "  ", attributes: muted))
        }
        result.append(NSAttributedString(string: line.lead, attributes: muted))
        result.append(NSAttributedString(string: line.name, attributes: [.font: UIKitStyle.font(13, .bold), .foregroundColor: UIKitStyle.text]))
        result.append(NSAttributedString(string: line.trail, attributes: muted))
        if !time.isEmpty {
            result.append(NSAttributedString(string: "  \(time)", attributes: [.font: UIKitStyle.font(10), .foregroundColor: UIKitStyle.muted]))
        }
        return result
    }

    /// Pins show when, not just the time: "Nov 5, 2026 at 2:14 AM", in the reader's date and time format.
    static func fullDate(_ value: String, format: CaperDateFormat = CaperDates.current,
                         timeFormat: CaperTimeFormat = CaperDates.timeFormat) -> String {
        guard let date = UIKitStyle.date(value) else { return NativePresentation.time(value, format: format, timeFormat: timeFormat) }
        return CaperDates.written(date, .abbreviated, time: true, format: format, timeFormat: timeFormat)
    }

    /// Plain runs in the body colour; pills and links keep their own. Spoilers
    /// not in `revealed` stay hidden, without links or pills.
    private static func render(_ row: MessageRowState, revealed: Set<Int>) -> NSAttributedString {
        // Inrond 14 at the reader's text size, as SwiftUI's custom fonts scale.
        let size = UIFontMetrics.default.scaledValue(for: 14)
        let key = DecoratedMessageBodyCache.shared.key(
            text: row.text,
            mentions: row.mentions,
            pending: row.pending,
            revealed: revealed,
            size: size
        )
        if let cached = DecoratedMessageBodyCache.shared.object(forKey: key) {
            return cached
        }
        let text = NSMutableAttributedString(attributedString: NativePresentation.messageText(row.text, size: size, mentions: row.mentions))
        text.enumerateAttribute(NativePresentation.mentionAttribute, in: NSRange(location: 0, length: text.length)) { value, range, _ in
            if value == nil { text.addAttribute(.foregroundColor, value: row.pending ? UIKitStyle.muted : UIKitStyle.body, range: range) }
        }
        text.enumerateAttribute(.link, in: NSRange(location: 0, length: text.length)) { value, range, _ in
            if value != nil { text.addAttribute(.foregroundColor, value: UIKitStyle.link, range: range) }
        }
        // Before the link symbols, so a hidden link gets none.
        NativePresentation.concealSpoilers(text, revealed: revealed)
        LinkPills.decorate(text, size: size)
        // Resolved people open their card; after the link pills, which they never get.
        if !row.pending {
            text.enumerateAttribute(NativePresentation.mentionAttribute, in: NSRange(location: 0, length: text.length)) { value, range, _ in
                guard let id = value as? String, !id.isEmpty else { return }
                var components = URLComponents()
                components.scheme = MessageTextView.mentionScheme
                components.path = id
                if let url = components.url { text.addAttribute(.link, value: url, range: range) }
            }
        }
        let immutable = NSAttributedString(attributedString: text)
        DecoratedMessageBodyCache.shared.setObject(immutable, forKey: key)
        return immutable
    }

    private func actions(for row: MessageRowState) -> [UIAccessibilityCustomAction] {
        var actions: [UIAccessibilityCustomAction] = []
        if !row.text.isEmpty {
            actions.append(UIAccessibilityCustomAction(name: "Copy text") { [weak self] _ in
                UIPasteboard.general.string = self?.body.plainText
                return true
            })
        }
        if row.authorProfile, !row.messageID.isEmpty {
            actions.append(UIAccessibilityCustomAction(name: "Open profile for \(row.authorName)") { [weak self] _ in
                self?.host?.openAuthor(row.messageID); return true
            })
        }
        let shown = body.attributedText ?? NSAttributedString()
        let hidden = NativePresentation.hiddenSpoilers(in: shown)
        if !hidden.isEmpty {
            actions.append(UIAccessibilityCustomAction(name: "Spoiler, reveal") { [weak self] _ in
                self?.reveal(hidden); return true
            })
        }
        shown.enumerateAttribute(.link, in: NSRange(location: 0, length: shown.length)) { value, range, _ in
            guard let url = value as? URL else { return }
            if let id = MessageTextView.mentionID(url) {
                let name = shown.attributedSubstring(from: range).string.trimmingCharacters(in: CharacterSet(charactersIn: "@ "))
                actions.append(UIAccessibilityCustomAction(name: "Open profile for \(name)") { [weak self] _ in
                    self?.host?.openMention(row.messageID, id); return true
                })
                return
            }
            actions.append(UIAccessibilityCustomAction(name: "Open \(url.host ?? url.absoluteString)") { [weak self] _ in
                if self?.host?.openMessageLink(url) != true { UIApplication.shared.open(url) }
                return true
            })
        }
        if row.pendingError != nil, !row.pendingRejected, let retry {
            actions.append(UIAccessibilityCustomAction(name: "Retry send") { _ in retry(); return true })
        }
        if row.edited, !row.messageID.isEmpty {
            actions.append(UIAccessibilityCustomAction(name: "Message history") { [weak self] _ in
                self?.host?.history(row.messageID); return true
            })
        }
        if let pinnedBy = row.pinnedBy, !row.messageID.isEmpty {
            actions.append(UIAccessibilityCustomAction(name: "Open profile for \(pinnedBy == "you" ? "you" : pinnedBy)") { [weak self] _ in
                self?.host?.openPinner(row.messageID); return true
            })
        }
        // As SwiftUI's "Message actions": the long-press sheet.
        if !row.pending, !row.messageID.isEmpty {
            actions.append(UIAccessibilityCustomAction(name: "Message actions") { [weak self] _ in
                self?.host?.actions(row.messageID, false); return true
            })
        }
        return actions
    }

    override var accessibilityElements: [Any]? {
        // "(edited)" is its own button after the header, as SwiftUI's.
        get { [gutter, pinBadge, replyContext, header, edited, body, extras, chips, errors, threadLink, note]
            .filter { !$0.isHidden && !($0 === edited && header.isHidden) && !($0 === gutter && !gutter.isAccessibilityElement) } }
        set {}
    }

    /// Messages that arrive while the reader watches the live end rise in;
    /// everything else, and everything with Reduce Motion, appears in place.
    func arrive() {
        guard !UIKitStyle.reduceMotion else { return }
        self.alpha = 0
        self.transform = CGAffineTransform(translationX: 0, y: 10)
        let target = state?.pending == true && state?.pendingError == nil ? 0.6 : 1
        let animator = UIViewPropertyAnimator(duration: 0.18, timingParameters: UIKitStyle.easeOut)
        animator.addAnimations { [weak self] in
            self?.alpha = target
            self?.transform = .identity
        }
        animator.startAnimation()
    }

    /// Scrolled into view or out of it, for the link cards' refresh.
    func setDisplayed(_ displayed: Bool) { nativeExtras?.setDisplayed(displayed) }

    func prepareForReuse() {
        press.isHidden = true
        self.layer.removeAllAnimations()
        self.transform = .identity
        avatar.cancel()
        joinFace?.cancel()
        nativeExtras?.clear()
        jumpFade?.cancel()
        jumpFade = nil
        jumpStart = nil
        retry = nil
    }
}

extension UICollectionViewCell {
    /// The cell's attributes at its content's height for `attributes`' width.
    ///
    /// GIFs, photos and videos size their height from their laid-out width,
    /// which a new or reused row hasn't had yet; measuring then sizes the row
    /// as if the media were nearly flat, and it spills over the rows below.
    /// So it lays out at the width being measured first.
    ///
    /// Then it measures up from no height. UIKit's own fitting starts from
    /// the row's current height, so a row that got shorter in place (an
    /// edit, a smaller attachment) kept its old height, its header
    /// stretching into the slack and leaving a gap under the avatar.
    func fitted(_ attributes: UICollectionViewLayoutAttributes, prelayout: Bool = true) -> UICollectionViewLayoutAttributes {
        if abs(bounds.width - attributes.size.width) > 0.5 { bounds.size.width = attributes.size.width }
        if prelayout { layoutIfNeeded() }
        let fitted = attributes.copy() as! UICollectionViewLayoutAttributes
        fitted.size.height = contentView.systemLayoutSizeFitting(
            CGSize(width: attributes.size.width, height: UIView.layoutFittingCompressedSize.height),
            withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel).height
        return fitted
    }
}

final class MessageCell: UICollectionViewCell {
    static let reuse = "message"
    let row = MessageRowView()
    var retry: (() -> Void)? {
        get { row.retry }
        set { row.retry = newValue }
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        row.translatesAutoresizingMaskIntoConstraints = false
        contentView.addSubview(row)
        NSLayoutConstraint.activate([
            row.topAnchor.constraint(equalTo: contentView.topAnchor),
            row.leadingAnchor.constraint(equalTo: contentView.leadingAnchor),
            row.trailingAnchor.constraint(equalTo: contentView.trailingAnchor),
            // Below required, so laying out at the estimated height doesn't conflict.
            row.bottomAnchor.constraint(equalTo: contentView.bottomAnchor).withPriority(.init(999)),
        ])
        isAccessibilityElement = false
        contentView.isAccessibilityElement = false
        NotificationCenter.default.addObserver(self, selector: #selector(motionChanged),
            name: UIAccessibility.reduceMotionStatusDidChangeNotification, object: nil)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func configure(_ state: MessageRowState) {
        row.configure(state)
        accessibilityIdentifier = state.pending ? "pending-message-\(state.id)" : "message-row-\(state.id)"
    }

    func arrive() { row.arrive() }
    func setDisplayed(_ displayed: Bool) { row.setDisplayed(displayed) }

    /// How far the row has receded under the typing row and composer
    /// (`MessageRecede`); 1 is its own look. The alpha goes on the content
    /// view, so the row's own (a pending send's 0.6, an arrival's fade) stays
    /// its own; the transform on the row, which Auto Layout places by centre
    /// and bounds, as `MessageRowView.arrive()` moves it. The cell itself
    /// keeps the layout's alpha and transform.
    func recede(_ progress: CGFloat) {
        let alpha = MessageRecede.alpha(progress)
        if contentView.alpha != alpha { contentView.alpha = alpha }
        let transform = MessageRecede.transform(progress, size: row.bounds.size, anchorPoint: row.layer.anchorPoint)
        if row.transform != transform { row.transform = transform }
    }

    /// A row the layout moves or resizes recedes from its new place.
    override func apply(_ layoutAttributes: UICollectionViewLayoutAttributes) {
        super.apply(layoutAttributes)
        if let list = superview as? UICollectionView { recede(list.recedeProgress(rowTop: layoutAttributes.frame.minY)) }
    }

    /// Turning Reduce Motion on returns the row to rest; off, it recedes again.
    @objc private func motionChanged() {
        guard let list = superview as? UICollectionView else { return }
        recede(list.recedeProgress(rowTop: frame.minY))
    }

    override func preferredLayoutAttributesFitting(_ attributes: UICollectionViewLayoutAttributes) -> UICollectionViewLayoutAttributes {
        row.prepareFitting(width: attributes.size.width)
        return fitted(attributes, prelayout: row.needsPreMeasureLayout)
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        row.prepareForReuse()
        contentView.alpha = 1
    }
}

extension UICollectionView {
    /// How far a message row whose top edge is at `rowTop` has receded
    /// (`MessageRecede`, web's `caper-recede`). The newest message rests above
    /// the viewport's bottom less the bottom inset the composer reserves
    /// (`layoutComposerOverlap`, the thread's `viewDidLayoutSubviews`), so at
    /// the live end none recedes. Reduce Motion keeps every row at rest.
    func recedeProgress(rowTop: CGFloat, still: Bool = UIKitStyle.reduceMotion) -> CGFloat {
        still ? 1 : MessageRecede.progress(rowTop: rowTop, restBottom: bounds.maxY - adjustedContentInset.bottom)
    }

    /// Recedes the visible message rows from where they sit now: after every
    /// scroll and layout pass, as the composer's inset changes.
    func recedeRows() {
        let still = UIKitStyle.reduceMotion
        for case let cell as MessageCell in visibleCells { cell.recede(recedeProgress(rowTop: cell.frame.minY, still: still)) }
    }
}


/// "Beginning of conversation", a history spinner, or a retry after a failed page.
final class TimelineEdgeCell: UICollectionViewCell {
    static let reuse = "edge"
    private let label = UIKitStyle.label(size: 11, weight: .medium, color: UIKitStyle.muted)
    private let button = CaperButton("Retry", kind: .plain, size: 11) {}
    private let skeleton = MessageSkeletonView(rows: 2, label: "Loading thread replies")
    private var stack: UIStackView!
    private var skeletonFit: [NSLayoutConstraint] = []
    var retry: (() -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        stack = UIStackView(arrangedSubviews: [label, button])
        stack.spacing = 6
        contentView.addSubview(skeleton)
        skeletonFit = [
            skeleton.topAnchor.constraint(equalTo: contentView.topAnchor),
            skeleton.leadingAnchor.constraint(equalTo: contentView.leadingAnchor),
            skeleton.trailingAnchor.constraint(equalTo: contentView.trailingAnchor),
            skeleton.bottomAnchor.constraint(equalTo: contentView.bottomAnchor),
        ]
        label.numberOfLines = 0
        stack.translatesAutoresizingMaskIntoConstraints = false
        contentView.addSubview(stack)
        button.addAction(UIAction { [weak self] _ in self?.retry?() }, for: .primaryActionTriggered)
        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: contentView.centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: contentView.centerYAnchor),
            stack.topAnchor.constraint(greaterThanOrEqualTo: contentView.topAnchor, constant: 6),
            stack.widthAnchor.constraint(lessThanOrEqualTo: contentView.widthAnchor, constant: -36),
            contentView.heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
            // 44pt, as SwiftUI's row, unless a long error wraps.
            contentView.heightAnchor.constraint(equalToConstant: 44).withPriority(.defaultLow),
        ])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    /// `error` is the load's own message when it has one, as a thread's.
    func configure(_ edge: TimelineEdge, error: String? = nil) {
        switch edge {
        case .beginning: label.text = "Beginning of conversation"
        case .loading: label.text = "Loading older messages…"
        case .failed: label.text = error ?? "Couldn’t load older messages."
        case .firstLoad: label.text = nil
        }
        skeleton.isHidden = edge != .firstLoad
        stack.isHidden = edge == .firstLoad
        if edge == .firstLoad { NSLayoutConstraint.activate(skeletonFit) } else { NSLayoutConstraint.deactivate(skeletonFit) }
        label.textColor = edge == .failed && error != nil ? UIKitStyle.error : UIKitStyle.muted
        button.isHidden = edge != .failed
        accessibilityIdentifier = "timeline-edge"
    }
}

/// `firstLoad`: a thread's replies before any arrive, as SwiftUI's two-row skeleton.
enum TimelineEdge: Hashable { case beginning, loading, failed, firstLoad }

/// "Load newer messages" (or replies) after the last row of a window detached
/// from the live end, with room below so the Jump to latest toast floating
/// over the timeline never covers it.
final class TimelineNewerCell: UICollectionViewCell {
    static let reuse = "newer"
    private let button = CaperButton("Load newer messages", kind: .secondary, size: 13) {}
    var load: (() -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        contentView.addSubview(button)
        button.addAction(UIAction { [weak self] _ in self?.load?() }, for: .primaryActionTriggered)
        NSLayoutConstraint.activate([
            button.centerXAnchor.constraint(equalTo: contentView.centerXAnchor),
            button.topAnchor.constraint(equalTo: contentView.topAnchor, constant: 8),
            button.bottomAnchor.constraint(equalTo: contentView.bottomAnchor, constant: -68).withPriority(.init(999)),
            button.heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
            button.widthAnchor.constraint(lessThanOrEqualTo: contentView.widthAnchor, constant: -36),
        ])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func configure(_ title: String, loading: Bool, identifier: String) {
        button.setTitle(loading ? "Loading…" : title)
        button.isEnabled = !loading
        button.accessibilityIdentifier = identifier
    }
}

/// A row's hold, which also says when to show the press wash: from 0.15s after
/// the finger lands (a finger that starts a scroll at once never shows it)
/// for as long as the hold can still fire. A scroll or a swipe taking the
/// touch, a move past the hold's own allowance, the hold firing and the lift
/// all end it at that moment.
private final class HoldRecognizer: UILongPressGestureRecognizer {
    var waiting: (Bool) -> Void = { _ in }
    private var delay: Timer?
    private var shown = false

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesBegan(touches, with: event)
        guard state == .possible, delay == nil, !shown else { return }
        delay = Timer.scheduledTimer(withTimeInterval: 0.15, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.delay = nil
                if self.state == .possible { self.shown = true; self.waiting(true) }
            }
        }
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesMoved(touches, with: event)
        if state != .possible { stop() }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesEnded(touches, with: event)
        stop()
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesCancelled(touches, with: event)
        stop()
    }

    /// Also when it fired, or another gesture (a scroll, a swipe) took the touch.
    override func reset() {
        super.reset()
        stop()
    }

    private func stop() {
        delay?.invalidate()
        delay = nil
        if shown { shown = false; waiting(false) }
    }
}

/// SwiftUI's MessageSkeleton: placeholder rows (an avatar and two bars) while
/// a conversation's first page loads. One VoiceOver element with its label.
final class MessageSkeletonView: UIView {
    init(rows: Int, label: String) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = true
        accessibilityLabel = label
        var previous: NSLayoutYAxisAnchor = topAnchor
        for index in 0..<rows {
            let avatar = Self.shape(width: 34, height: 34, radius: 17)
            let name = Self.shape(width: 96, height: 12, radius: CaperTheme.Radius.small)
            let line = Self.shape(width: index.isMultiple(of: 2) ? 180 : 128, height: 10, radius: CaperTheme.Radius.small)
            [avatar, name, line].forEach(addSubview)
            NSLayoutConstraint.activate([
                avatar.topAnchor.constraint(equalTo: previous, constant: 10),
                avatar.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 18),
                name.topAnchor.constraint(equalTo: avatar.topAnchor),
                name.leadingAnchor.constraint(equalTo: avatar.trailingAnchor, constant: 10),
                line.topAnchor.constraint(equalTo: name.bottomAnchor, constant: 12),
                line.leadingAnchor.constraint(equalTo: name.leadingAnchor),
            ])
            // Each row is 50pt tall plus 10pt above and below.
            let spacer = UILayoutGuide()
            addLayoutGuide(spacer)
            NSLayoutConstraint.activate([
                spacer.topAnchor.constraint(equalTo: avatar.topAnchor),
                spacer.heightAnchor.constraint(equalToConstant: 60),
            ])
            previous = spacer.bottomAnchor
        }
        bottomAnchor.constraint(equalTo: previous).isActive = true
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    private static func shape(width: CGFloat, height: CGFloat, radius: CGFloat) -> UIView {
        let view = UIView()
        view.translatesAutoresizingMaskIntoConstraints = false
        view.backgroundColor = UIKitStyle.border
        view.layer.cornerRadius = radius
        view.isAccessibilityElement = false
        NSLayoutConstraint.activate([view.widthAnchor.constraint(equalToConstant: width), view.heightAnchor.constraint(equalToConstant: height)])
        return view
    }
}

/// A full-date divider between days, as on every client.
/// What a blocked-run row shows; Equatable so unchanged runs aren't reconfigured.
struct BlockedRunState: Equatable {
    let key: String
    let label: String
    let revealed: Bool
    let ids: [String]

    init(entry: UIKitTimelineEntry) {
        key = "blocked-\(entry.messages.first?.id ?? "")"
        label = entry.label; revealed = entry.revealed; ids = entry.messages.map(\.id)
    }

    func toggling(_ revealed: Set<String>) -> Set<String> {
        self.revealed ? revealed.subtracting(ids) : revealed.union(ids)
    }
}

/// (Ban icon) "2 blocked messages — Show": a run of blocked authors' messages.
final class BlockedRunCell: UICollectionViewCell {
    static let reuse = "blocked-run"
    private let label = UIKitStyle.label(size: 12, color: UIKitStyle.muted)
    private let toggle = UIButton(type: .system)
    private var action: (() -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        let icon = UIImageView(image: UIKitStyle.icon("ban")?.resized(to: 16))
        icon.tintColor = UIKitStyle.muted
        icon.isAccessibilityElement = false
        label.isAccessibilityElement = false
        toggle.titleLabel?.font = UIKitStyle.font(12, .bold)
        toggle.setTitleColor(UIKitStyle.terracottaBright, for: .normal)
        toggle.accessibilityIdentifier = "blocked-run-toggle"
        toggle.addAction(UIAction { [weak self] _ in self?.action?() }, for: .primaryActionTriggered)
        let stack = UIStackView(arrangedSubviews: [icon, label, toggle, UIView()])
        stack.spacing = 6
        stack.alignment = .center
        stack.translatesAutoresizingMaskIntoConstraints = false
        contentView.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: 18),
            stack.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -18),
            stack.topAnchor.constraint(equalTo: contentView.topAnchor),
            stack.bottomAnchor.constraint(equalTo: contentView.bottomAnchor),
            toggle.heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
        ])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func configure(_ run: BlockedRunState, toggle action: @escaping () -> Void) {
        self.action = action
        label.text = "\(run.label) —"
        let title = run.revealed ? "Hide" : "Show"
        toggle.setTitle(title, for: .normal)
        toggle.accessibilityLabel = "\(title) \(run.label)"
        contentView.backgroundColor = run.revealed ? UIKitStyle.surface : .clear
        accessibilityIdentifier = run.key
    }
}

final class DayDividerCell: UICollectionViewCell {
    static let reuse = "day"
    private let label = UIKitStyle.label(size: 10, weight: .bold, color: UIKitStyle.muted)
    private var lines: [UIView] = []
    private var stackInsets: [NSLayoutConstraint] = []

    override init(frame: CGRect) {
        super.init(frame: frame)
        let left = UIView(), right = UIView()
        for line in [left, right] {
            line.backgroundColor = UIKitStyle.border
            line.translatesAutoresizingMaskIntoConstraints = false
            line.heightAnchor.constraint(equalToConstant: 1).isActive = true
        }
        label.setContentHuggingPriority(.required, for: .horizontal)
        label.setContentCompressionResistancePriority(.required, for: .horizontal)
        lines = [left, right]
        let stack = UIStackView(arrangedSubviews: [left, label, right])
        stack.spacing = 10
        stack.alignment = .center
        stack.translatesAutoresizingMaskIntoConstraints = false
        contentView.addSubview(stack)
        left.widthAnchor.constraint(equalTo: right.widthAnchor).isActive = true
        stackInsets = [
            stack.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: 18),
            stack.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -18),
        ]
        NSLayoutConstraint.activate(stackInsets + [
            stack.topAnchor.constraint(equalTo: contentView.topAnchor, constant: 8),
            stack.bottomAnchor.constraint(equalTo: contentView.bottomAnchor, constant: -8),
        ])
        isAccessibilityElement = true
        accessibilityTraits = .header
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    /// A day, or SwiftUI's terracotta "New messages" line above the first
    /// unread message.
    /// `plain`: a thread's reply count, as SwiftUI's: 11pt muted text, no rules.
    func configure(_ text: String, unread: Bool = false, plain: Bool = false) {
        label.text = text
        label.font = UIKitStyle.font(unread || plain ? 11 : 10, unread ? .medium : plain ? .regular : .bold)
        lines.forEach { $0.isHidden = plain }
        label.textAlignment = .center
        label.textColor = unread ? UIKitStyle.terracotta : UIKitStyle.muted
        lines.forEach { $0.backgroundColor = unread ? UIKitStyle.terracotta : UIKitStyle.border }
        stackInsets[0].constant = unread ? 16 : 18
        stackInsets[1].constant = unread ? -16 : -18
        accessibilityLabel = text
        accessibilityIdentifier = unread ? "channel-new-messages" : nil
        accessibilityTraits = plain ? .staticText : .header
    }
}

/// "3 replies · View thread" with the repliers' faces, or "Replied to a
/// thread · View thread" under a reply also sent to the channel.
final class ThreadLinkButton: UIControl {
    private let faces = UIStackView()
    private let label = UILabel()
    private var currentLink: ThreadLink?

    override init(frame: CGRect) {
        super.init(frame: frame)
        faces.spacing = 5
        faces.isUserInteractionEnabled = false
        label.isUserInteractionEnabled = false
        let row = UIStackView(arrangedSubviews: [faces, label, UIView()])
        row.spacing = 8
        row.alignment = .center
        row.isUserInteractionEnabled = false
        row.translatesAutoresizingMaskIntoConstraints = false
        addSubview(row)
        layer.cornerRadius = CaperTheme.Radius.control
        NSLayoutConstraint.activate([
            row.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 6),
            row.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -6),
            row.topAnchor.constraint(equalTo: topAnchor),
            row.bottomAnchor.constraint(equalTo: bottomAnchor),
            heightAnchor.constraint(greaterThanOrEqualToConstant: 32),
        ])
        isAccessibilityElement = true
        accessibilityTraits = .button
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    /// A bare UIControl has no default activation; VoiceOver taps fire like a touch.
    override func accessibilityActivate() -> Bool { sendActions(for: .touchUpInside); return true }

    func configure(_ link: ThreadLink) {
        guard link != currentLink else { return }
        currentLink = link
        faces.arrangedSubviews.forEach { $0.removeFromSuperview() }
        let text = NSMutableAttributedString()
        let medium = UIKitStyle.font(11, .medium)
        if link.replyCount > 0 {
            for person in link.participants {
                let face = AvatarView(side: 24)
                face.show(name: person.name, avatarID: person.avatarId, picture: person.avatarPicture)
                faces.addArrangedSubview(face)
            }
            text.append(NSAttributedString(string: "\(link.replyCount) \(link.replyCount == 1 ? "reply" : "replies")",
                                           attributes: [.font: UIKitStyle.font(11, .bold), .foregroundColor: UIKitStyle.terracottaBright]))
            if link.unread {
                text.append(NSAttributedString(string: "  ● Unread", attributes: [.font: medium, .foregroundColor: UIKitStyle.pinGold]))
            }
            text.append(NSAttributedString(string: "  View thread", attributes: [.font: medium, .foregroundColor: UIKitStyle.muted]))
        } else {
            if let icon = UIKitStyle.icon("thread")?.resized(to: 14).withTintColor(UIKitStyle.terracottaBright, renderingMode: .alwaysOriginal) {
                let attachment = NSTextAttachment(image: icon)
                attachment.bounds = CGRect(x: 0, y: -3, width: 14, height: 14)
                text.append(NSAttributedString(attachment: attachment))
                text.append(NSAttributedString(string: " "))
            }
            text.append(NSAttributedString(string: "Replied to a thread · View thread",
                                           attributes: [.font: medium, .foregroundColor: UIKitStyle.terracottaBright]))
        }
        faces.isHidden = faces.arrangedSubviews.isEmpty
        label.attributedText = text
        accessibilityLabel = link.unread ? "View thread, unread" : "View thread"
        accessibilityValue = link.replyCount > 0 ? "\(link.replyCount) \(link.replyCount == 1 ? "reply" : "replies")" : nil
        accessibilityIdentifier = "view-thread-\(link.rootID)"
    }

    override var isHighlighted: Bool { didSet { backgroundColor = isHighlighted ? UIKitStyle.text.withAlphaComponent(0.08) : .clear } }
}

@MainActor extension RowHost {
    /// Person pills and authors open their profile card over `controller`;
    /// Block on the card closes it, then `block` asks to confirm.
    mutating func openProfiles(model: AppModel, controller: UIViewController, messages: @escaping @MainActor () -> [ChatMessage],
                               block: @escaping (BlockTarget) -> Void) {
        openMessageLink = { url in MainActor.assumeIsolated { model.openMessageLink(url) } }
        openMention = { [weak controller] messageID, userID in MainActor.assumeIsolated {
            guard let controller, let message = messages().first(where: { $0.id == messageID }),
                  let card = UIKitHosting.profileCard(model: model, userID: userID, in: message, requestBlock: block) else { return }
            controller.view.endEditing(true)
            controller.present(card, animated: !UIKitStyle.reduceMotion)
        } }
        openAuthor = { [weak controller] messageID in MainActor.assumeIsolated {
            guard let controller, let message = messages().first(where: { $0.id == messageID }), !message.author.isGuest else { return }
            controller.view.endEditing(true)
            controller.present(UIKitHosting.profileCard(model: model, author: message.author, requestBlock: block),
                               animated: !UIKitStyle.reduceMotion)
        } }
        openPinner = { [weak controller] messageID in MainActor.assumeIsolated {
            guard let controller, let pin = messages().first(where: { $0.id == messageID })?.pin else { return }
            controller.view.endEditing(true)
            controller.present(UIKitHosting.profileCard(model: model, author: pin.author, requestBlock: block),
                               animated: !UIKitStyle.reduceMotion)
        } }
        history = { [weak controller] messageID in MainActor.assumeIsolated {
            guard let controller, controller.presentedViewController == nil,
                  let message = messages().first(where: { $0.id == messageID }) else { return }
            controller.view.endEditing(true)
            controller.present(UIKitHosting.messageHistory(chat: model.chat, message: message), animated: !UIKitStyle.reduceMotion)
        } }
    }
}

private final class DecoratedMessageBodyCacheKey: NSObject {
    let text: String
    let mentions: [MessageMention]
    let pending: Bool
    let revealed: Set<Int>
    let sizeTenths: Int
    let themeRevision: Int
    let isLight: Bool
    private let cachedHash: Int

    init(text: String, mentions: [MessageMention], pending: Bool, revealed: Set<Int>, sizeTenths: Int, themeRevision: Int, isLight: Bool) {
        self.text = text
        self.mentions = mentions
        self.pending = pending
        self.revealed = revealed
        self.sizeTenths = sizeTenths
        self.themeRevision = themeRevision
        self.isLight = isLight
        var hasher = Hasher()
        hasher.combine(text)
        hasher.combine(mentions)
        hasher.combine(pending)
        hasher.combine(revealed)
        hasher.combine(sizeTenths)
        hasher.combine(themeRevision)
        hasher.combine(isLight)
        self.cachedHash = hasher.finalize()
    }

    override var hash: Int { cachedHash }

    override func isEqual(_ object: Any?) -> Bool {
        guard let other = object as? DecoratedMessageBodyCacheKey else { return false }
        return cachedHash == other.cachedHash
            && pending == other.pending
            && sizeTenths == other.sizeTenths
            && themeRevision == other.themeRevision
            && isLight == other.isLight
            && text == other.text
            && mentions == other.mentions
            && revealed == other.revealed
    }
}

@MainActor private final class DecoratedMessageBodyCache {
    static let shared = DecoratedMessageBodyCache()
    private let cache = NSCache<DecoratedMessageBodyCacheKey, NSAttributedString>()
    private var themeRevision = 0
    private var observers: [NSObjectProtocol] = []

    private init() {
        cache.countLimit = 400
        let center = NotificationCenter.default
        observers = [
            center.addObserver(forName: CaperThemeStore.didChangeNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    guard let self else { return }
                    self.themeRevision &+= 1
                    self.cache.removeAllObjects()
                }
            },
            center.addObserver(forName: UIContentSizeCategory.didChangeNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.cache.removeAllObjects()
                }
            },
            center.addObserver(forName: BackgroundMemoryTrim.notification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.cache.removeAllObjects()
                }
            },
        ]
    }

    func key(text: String, mentions: [MessageMention], pending: Bool, revealed: Set<Int>, size: CGFloat) -> DecoratedMessageBodyCacheKey {
        DecoratedMessageBodyCacheKey(
            text: text,
            mentions: mentions,
            pending: pending,
            revealed: revealed,
            sizeTenths: Int((size * 10).rounded()),
            themeRevision: themeRevision,
            isLight: CaperThemeStore.isLightTheme
        )
    }

    func object(forKey key: DecoratedMessageBodyCacheKey) -> NSAttributedString? {
        cache.object(forKey: key)
    }

    func setObject(_ value: NSAttributedString, forKey key: DecoratedMessageBodyCacheKey) {
        cache.setObject(value, forKey: key)
    }
}
