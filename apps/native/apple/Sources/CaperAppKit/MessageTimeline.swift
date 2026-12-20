import AppKit
import CaperCore
import CoreImage
import QuartzCore

enum MessageAction { case reaction(String), reactors(String), addReaction, retryReaction, dismissReaction, pin, retryPin, dismissPin, history, reply, replyInThread, openThread }
enum PendingAction { case retry, edit, dismiss }

/// A scroll document with only realized native text views. Unlike NSTableView,
/// it never manufactures an AX row for every message in the loaded history.
@MainActor final class MessageTimeline: NSScrollView {
    private let document = NativeView(NativeStyle.conversation)
    private var geometry = NativeTimelineLayout()
    private let arrivals = MessageArrivals()
    private var messages: [ChatMessage] = []
    private var entries: [TimelineEntry] = []
    private var pending: PendingMessage?
    private var pendingAuthor: ChatAuthor?
    private var pendingError: String?
    private var sendRejected = false
    private var sendUploadFailed = false
    private var canEditPending = true
    private var activePending: PendingMessage?
    private var rowIDs: [String] = []
    private var blocked: Set<String> = []
    private var revealed: Set<String> = []
    private var rows: [String: MessageCell] = [:]
    private var dirtyRows: Set<String> = []
    private var reusePool: [MessageCell] = []
    private static let maxReusePool = 12
    private var rendering = false
    private var conversationID: String?
    private var viewerID: String?
    private var canInteract = false
    private var canReact = true, canReply = true
    private var reactionErrors: [String: String] = [:]
    private var pinErrors: [String: String] = [:]
    private var pendingPins: Set<String> = []
    private var unreadThreads: Set<String> = []
    private var followEnd = true
    private var selection: [String: (text: String, range: NSRange)] = [:]
    private var focusedID: String?
    /// When the latest jump landed: its row's highlight fades from here (`JumpHighlight`).
    private var focusedAt = Date.distantPast
    private var pendingFocus: String?
    private var activeMessageID: String?
    private var editingMessageID: String?
    private weak var observedWindow: NSWindow?
    var inThread = false
    /// The first unread message of this visit: it wears the "New messages"
    /// line and starts a new author group, as on every other client. Set it
    /// before `update`.
    var newMessagesID: String?
    /// The divider the rows were last laid out with.
    private var shownNewMessagesID: String?
    /// The message link answers the rows were last built with.
    private var shownLinkCards = -1
    private var lastAccessibilityChildren: [ObjectIdentifier] = []
    var canLoadOlder = false
    /// The loaded history reaches the live end (no newer page after a jump).
    /// Set it before `update`.
    var live = true
    /// The "You’re viewing older messages" toast: whether it shows, and other
    /// people's messages that arrived at the live end while it did. A
    /// detached window (not `live`) shows it wherever the reader is, uncounted.
    private(set) var jump = (shows: false, count: 0)
    /// Below the last row, as Load newer in a detached window: 8 points above
    /// it and 68 below, so the toast floating over the history never covers it.
    var footer: NSView? {
        didSet {
            guard footer !== oldValue else { return }
            oldValue?.removeFromSuperview()
            if let footer { document.addSubview(footer) }
            realize(anchor: geometry.anchor(at: contentView.bounds.minY))
        }
    }
    private var footerHeight: CGFloat { footer == nil ? ComposerBackdrop.typingAbove : 8 + 28 + 68 }
    /// What the status row and composer floating over the history's end cover.
    /// The end reserves it, so the newest message keeps its distance from the
    /// input. A reader at (or within 80 points of) the newest message keeps it
    /// in view as the composer grows; one up in the history stays where they are.
    var bottomReserve: CGFloat = 0 {
        didSet {
            guard abs(bottomReserve - oldValue) > 0.5 else { return }
            // Against the old reserve: where the reader was before the composer moved.
            let distance = geometry.contentHeight + footerHeight + oldValue - contentView.bounds.maxY
            if live, distance <= 80 { followEnd = true }
            scrollerInsets.bottom = bottomReserve
            // Page Up and Down page by the part the composer leaves visible.
            verticalPageScroll = pageOverlap + bottomReserve
            realize(anchor: geometry.anchor(at: contentView.bounds.minY))
        }
    }
    /// AppKit's own overlap between pages, before the reserve.
    private var pageOverlap: CGFloat = 0
    /// The end of the scrollable content: the last row, the footer under it,
    /// and the part the composer covers.
    private var contentEnd: CGFloat { geometry.contentHeight + footerHeight + bottomReserve }
    var jumpChanged: (() -> Void)?
    /// The unread banner's divider (`newMessagesID`'s row) moved wholly
    /// above the viewport or back.
    private(set) var dividerAbove = false
    var dividerChanged: (() -> Void)?
    private var jumpAnimation: Timer?
    var loadOlder: (() -> Void)?
    var visibleMessagesChanged: ((Set<String>) -> Void)?
    var react: ((String, String) -> Void)?
    var openAuthor: ((ChatAuthor, NSView) -> Void)?
    var hoverAuthor: ((ChatAuthor?, Bool, NSView) -> Void)?
    var openMention: ((MessageMention, NSView, NSRect) -> Void)?
    var openMessageLink: ((URL) -> Bool)?
    /// Text typed after a click in the history goes to the composer.
    var typeToCompose: ((NSEvent) -> Bool)?
    var makeAttachments: ((ChatMessage) -> AppKitAttachmentSurface?)?
    var makeReply: ((ChatMessage) -> AppKitAttachmentSurface?)?
    var makePendingAttachments: ((PendingMessage) -> AppKitAttachmentSurface?)?
    var makePendingReply: ((PendingMessage) -> AppKitAttachmentSurface?)?
    var pendingAction: ((PendingMessage, PendingAction) -> Void)?
    var messageMenu: ((ChatMessage, NSView) -> NSMenu?)?
    var messageAction: ((ChatMessage, MessageAction, NSView) -> Void)?
    var prefetchThread: ((ChatMessage) -> Void)?
    var hoverReaction: ((ChatMessage, String, Bool, NSView) -> Void)?
    var dismissHover: (() -> Void)?

    override init(frame: NSRect) {
        super.init(frame: frame)
        documentView = document
        drawsBackground = true
        backgroundColor = NativeStyle.conversation
        hasVerticalScroller = true
        autohidesScrollers = true
        pageOverlap = verticalPageScroll
        contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(self, selector: #selector(scrolled),
            name: NSView.boundsDidChangeNotification, object: contentView)
        NotificationCenter.default.addObserver(self, selector: #selector(handleThemeChange),
            name: CaperThemeStore.didChangeNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(handleDateFormatChange),
            name: CaperDateFormatStore.didChangeNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(handleMemoryTrim),
            name: BackgroundMemoryTrim.notification, object: nil)
        NSWorkspace.shared.notificationCenter.addObserver(self, selector: #selector(recede),
            name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil)
        setAccessibilityIdentifier("message-timeline")
        setAccessibilityLabel("Messages")
        document.setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    deinit {
        jumpAnimation?.invalidate()
        NotificationCenter.default.removeObserver(self)
        NSWorkspace.shared.notificationCenter.removeObserver(self)
    }

    @objc private func handleMemoryTrim() {
        reusePool.removeAll(keepingCapacity: false)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let observedWindow {
            NotificationCenter.default.removeObserver(self, name: NSWindow.didBecomeKeyNotification, object: observedWindow)
            NotificationCenter.default.removeObserver(self, name: NSWindow.didResignKeyNotification, object: observedWindow)
        }
        observedWindow = window
        if let window {
            NotificationCenter.default.addObserver(self, selector: #selector(windowDidBecomeKey),
                name: NSWindow.didBecomeKeyNotification, object: window)
            NotificationCenter.default.addObserver(self, selector: #selector(windowDidResignKey),
                name: NSWindow.didResignKeyNotification, object: window)
        }
    }

    @objc private func windowDidBecomeKey() { refreshHover() }
    @objc private func windowDidResignKey() {
        hoveredRow?.clearHover()
        hoveredRow = nil
        frontmostAt = nil
    }

    /// Where the pointer was when the window server last said whether this
    /// window is frontmost under it.
    private var frontmostAt: (location: NSPoint, frontmost: Bool)?
    /// The single row currently hovered, so scroll and pointer updates touch at
    /// most two rows instead of scanning every realized cell.
    private weak var hoveredRow: MessageCell?

    /// `reusingFrontmost`, for scrolling and pointer moves: while the pointer
    /// has not moved, the last answer stands instead of asking the window
    /// server again on every frame.
    func refreshHover(reusingFrontmost: Bool = false) {
        guard let window, window.isKeyWindow else { return }
        let location = NSEvent.mouseLocation
        let isTopWindow: Bool
        if reusingFrontmost, let cached = frontmostAt, cached.location == location {
            isTopWindow = cached.frontmost
        } else {
            isTopWindow = NSWindow.windowNumber(at: location, belowWindowWithWindowNumber: 0) == window.windowNumber
            frontmostAt = (location, isTopWindow)
        }
        let previous = hoveredRow
        var next: MessageCell?
        if isTopWindow {
            let windowPoint = window.mouseLocationOutsideOfEventStream
            if let hit = window.contentView?.hitTest(windowPoint) {
                var cursor: NSView? = hit
                while let view = cursor {
                    if let cell = view as? MessageCell, cell.superview === document {
                        if cell.canHover(atWindowPoint: windowPoint) {
                            next = cell
                        }
                        break
                    }
                    cursor = view.superview
                }
            }
        }
        if previous !== next {
            previous?.setHovered(false)
            next?.setHovered(true)
            hoveredRow = next
        } else {
            next?.setHovered(true)
        }
    }

    /// Keeps a message row highlighted while an anchored reaction picker is open.
    func setActiveMessageID(_ id: String?) {
        guard activeMessageID != id else { return }
        let previous = activeMessageID
        activeMessageID = id
        // Rows are keyed by `key(_:)`, a sent message's clientMessageId.
        func row(_ id: String) -> MessageCell? {
            rows[messages.first { $0.id == id }.map { $0.clientMessageId.isEmpty ? $0.id : $0.clientMessageId } ?? id]
        }
        if let previous { row(previous)?.setActionActive(false) }
        if let id { row(id)?.setActionActive(true) }
        if id == nil {
            DispatchQueue.main.async { [weak self] in self?.refreshHover() }
        }
    }

    /// Keeps a message row highlighted while it is being edited inline.
    func setEditingMessageID(_ id: String?) {
        guard editingMessageID != id else { return }
        let previous = editingMessageID
        editingMessageID = id
        func row(_ id: String) -> MessageCell? {
            rows[messages.first { $0.id == id }.map { $0.clientMessageId.isEmpty ? $0.id : $0.clientMessageId } ?? id]
        }
        if let previous { row(previous)?.setEditing(false) }
        if let id { row(id)?.setEditing(true) }
    }

    @objc private func handleThemeChange() {
        backgroundColor = NativeStyle.conversation
        document.applyTheme()
        for row in rows.values {
            row.applyTheme()
            row.needsDisplay = true
        }
        for row in reusePool {
            row.applyTheme()
        }
        needsDisplay = true
    }

    /// Another date or time format: every row's time and divider are
    /// configured, and measured, again; the reader keeps their place.
    @objc private func handleDateFormatChange() {
        let anchor = geometry.anchor(at: contentView.bounds.minY)
        let ids = rowIDs
        dirtyRows.formUnion(ids)
        geometry.replace(ids: ids, width: contentSize.width, invalidating: Set(ids))
        realize(anchor: anchor)
    }

    func update(_ messages: [ChatMessage], conversationID: String?, viewerID: String? = nil, blocked: Set<String> = [],
                pending: PendingMessage? = nil, pendingAuthor: ChatAuthor? = nil, pendingError: String? = nil,
                sendRejected: Bool = false, sendUploadFailed: Bool = false, canEditPending: Bool = true,
                canInteract: Bool = false, reactionErrors: [String: String] = [:], pinErrors: [String: String] = [:], pendingPins: Set<String> = [],
                unreadThreads: Set<String> = [],
                canReact: Bool = true, canReply: Bool = true) {
        let changedConversation = self.conversationID != conversationID
        let anchor = geometry.anchor(at: contentView.bounds.minY)
        let anchorTextTop = anchor.flatMap { rows[$0.id]?.bodyTop }
        let motionEnabled = !changedConversation && live && followEnd && !CaperAccessibility.reduceMotion
        var previousVisualY: [String: CGFloat] = [:]
        if motionEnabled {
            let scrollY = contentView.bounds.minY
            for (id, row) in rows {
                let translationY = (row.layer?.presentation()?.value(forKeyPath: "transform.translation.y") as? NSNumber)
                    .map { CGFloat($0.doubleValue) } ?? 0
                previousVisualY[id] = row.frame.minY - scrollY + translationY
            }
        }
        if changedConversation { revealed = [] }
        let next = BlockedMessages.entries(messages, blocked: blocked, viewerID: viewerID, revealed: revealed).flatMap { entry -> [TimelineEntry] in
            if case let .blocked(run) = entry, run.revealed { return [entry] + run.messages.map(TimelineEntry.message) }
            return [entry]
        }
        let oldActivePending = activePending
        let oldPendingAuthor = self.pendingAuthor
        let oldEntriesEmpty = entries.isEmpty
        let nextActivePending: PendingMessage? = pending.flatMap { item in
            next.contains(where: { key($0) == item.id }) ? nil : item
        }
        // Other people's messages that arrive at the live end while the reader
        // is up in the history count on Jump to latest.
        let arrived = changedConversation || followEnd || !live ? 0
            : JumpToLatest.arrivals(messages, previousIDs: Set(self.messages.map(\.id)), viewerID: viewerID, blockedIDs: blocked)
        let previous = Dictionary(uniqueKeysWithValues: entries.enumerated().map { (key($0.element), $0.offset) })
        var invalid = Set<String>()
        for (index, entry) in next.enumerated() {
            let id = key(entry)
            guard let oldIndex = previous[id] else { invalid.insert(id); continue }
            let oldPredecessor = oldIndex > 0 ? entries[oldIndex - 1] : nil
            let predecessor = index > 0 ? next[index - 1] : nil
            let messageID: String? = if case .message(let m) = entry { m.id } else { nil }
            let errorsChanged = messageID.map {
                self.reactionErrors[$0] != reactionErrors[$0]
                    || self.pinErrors[$0] != pinErrors[$0]
                    || self.pendingPins.contains($0) != pendingPins.contains($0)
                    || self.unreadThreads.contains($0) != unreadThreads.contains($0)
            } ?? false
            // Deleting or inserting a predecessor (or changing its grouping/day
            // fields) can change this row's header/grouping even when this row
            // itself has not changed; ignore predecessor reactions/pins/edits.
            if entries[oldIndex] != entry || !samePredecessorGrouping(oldPredecessor, predecessor)
                || continues(at: oldIndex, in: entries, pending: oldActivePending, author: oldPendingAuthor)
                    != continues(at: index, in: next, pending: nextActivePending, author: pendingAuthor)
                || errorsChanged || self.canInteract != canInteract || self.viewerID != viewerID
                || self.canReact != canReact || self.canReply != canReply { invalid.insert(id) }
        }
        // A message link's card answered: rows quoting links rebuild theirs.
        let linkCards = MessageLinkCards.shared.revision
        if shownLinkCards != linkCards {
            shownLinkCards = linkCards
            for entry in next { if case .message(let m) = entry, MessageLinkCards.hasLinks(m) { invalid.insert(key(entry)) } }
        }
        if shownNewMessagesID != newMessagesID {
            // The divider's row gains or loses its line and header, and the row
            // above it its hairline of padding.
            for (id, list) in [(shownNewMessagesID, entries), (newMessagesID, next)] {
                guard let id, let index = list.firstIndex(where: { if case .message(let m) = $0 { return m.id == id }; return false }) else { continue }
                invalid.insert(key(list[index]))
                if index > 0 { invalid.insert(key(list[index - 1])) }
            }
            shownNewMessagesID = newMessagesID
        }
        if let nextActivePending,
           oldActivePending != nextActivePending || self.pendingAuthor != pendingAuthor
            || self.pendingError != pendingError || self.sendRejected != sendRejected
            || self.sendUploadFailed != sendUploadFailed || self.canEditPending != canEditPending
            || entries.last != next.last {
            invalid.insert(nextActivePending.id)
        }
        self.pending = pending
        self.activePending = nextActivePending
        self.pendingAuthor = pendingAuthor
        self.pendingError = pendingError
        self.sendRejected = sendRejected
        self.sendUploadFailed = sendUploadFailed
        self.canEditPending = canEditPending
        self.messages = messages
        entries = next
        rowIDs = next.map(key) + (nextActivePending.map { [$0.id] } ?? [])
        self.blocked = blocked
        self.conversationID = conversationID
        self.viewerID = viewerID
        self.canInteract = canInteract
        self.canReact = canReact; self.canReply = canReply
        self.reactionErrors = reactionErrors
        self.pinErrors = pinErrors
        self.pendingPins = pendingPins
        self.unreadThreads = unreadThreads
        if arrived > 0 { jump.count += arrived }
        if changedConversation {
            dismissHover?()
            stopJumpAnimation()
            jump.count = 0
            geometry = NativeTimelineLayout()
            followEnd = true
            focusedID = nil
            pendingFocus = nil
            selection.removeAll()
            dirtyRows.removeAll()
            hoveredRow = nil
            for row in rows.values { recycle(row) }
            rows.removeAll()
        } else {
            dirtyRows.formUnion(invalid)
        }
        let ids = rowIDs
        arrivals.observe("timeline", key: conversationID ?? "", ids: ids, live: live && followEnd)
        let targetWidth = max(1, contentSize.width)
        if !changedConversation,
           geometry.width == targetWidth,
           ids.count >= geometry.ids.count,
           ids.prefix(geometry.ids.count).elementsEqual(geometry.ids) {
            let existingCount = geometry.ids.count
            for id in invalid {
                geometry.invalidate(id)
            }
            for index in existingCount..<ids.count {
                geometry.append(id: ids[index])
            }
        } else {
            geometry.replace(ids: ids, width: contentSize.width, invalidating: invalid)
        }
        realize(anchor: changedConversation ? nil : anchor, anchorTextTop: anchorTextTop)
        if motionEnabled {
            var incoming = Set(rows.keys.filter { arrivals.claim($0) })
            if oldEntriesEmpty, let p = nextActivePending, oldActivePending?.id != p.id, rows[p.id] != nil {
                incoming.insert(p.id)
            }
            if !incoming.isEmpty {
                let scrollY = contentView.bounds.minY
                for id in incoming { rows[id]?.animateArrival() }
                for (id, row) in rows where !incoming.contains(id) {
                    guard let oldY = previousVisualY[id] else { continue }
                    let delta = oldY - (row.frame.minY - scrollY)
                    if abs(delta) > 0.5 { row.animateGlide(fromOffsetY: delta) }
                }
            }
        }
        if !selection.isEmpty {
            let currentIDs = Set(ids)
            selection = selection.filter { currentIDs.contains($0.key) }
        }
    }

    /// A jump measures only its destination viewport, not the intervening
    /// history. Revealing a blocked target follows the shipping quote behavior.
    @discardableResult func focusMessage(_ id: String) -> Bool {
        guard messages.contains(where: { $0.id == id }) else { return false }
        guard contentSize.width > 0, contentSize.height > 0 else { pendingFocus = id; return true }
        pendingFocus = nil
        followEnd = false
        if focusedID != nil { rows.values.forEach { $0.markJumpTarget(since: nil) } }
        focusedID = id
        focusedAt = Date()
        revealed.insert(id)
        update(messages, conversationID: conversationID, viewerID: viewerID, blocked: blocked,
            pending: pending, pendingAuthor: pendingAuthor, pendingError: pendingError,
            sendRejected: sendRejected, sendUploadFailed: sendUploadFailed, canEditPending: canEditPending,
            canInteract: canInteract, reactionErrors: reactionErrors, pinErrors: pinErrors, pendingPins: pendingPins,
            canReact: canReact, canReply: canReply)
        guard let index = entries.firstIndex(where: { if case .message(let m) = $0 { return m.id == id }; return false }) else { return false }
        dirtyRows.insert(key(entries[index]))
        realize(anchor: geometry.anchor(at: geometry.origin(of: index)))
        // Centred in the part the composer leaves visible; realize twice so newly
        // measured tall rows above the target cannot drift it off-center.
        for _ in 0..<2 {
            let offset = max(0, geometry.origin(of: index) - max(0, (contentSize.height - bottomReserve - geometry.height(at: index)) / 2))
            realize(anchor: geometry.anchor(at: offset))
        }
        return true
    }

    func showLatest() {
        stopJumpAnimation()
        if focusedID != nil { rows.values.forEach { $0.markJumpTarget(since: nil) } }
        focusedID = nil
        pendingFocus = nil
        followEnd = true
        realize(anchor: nil)
    }

    /// Jump to latest: scrolls to the newest message (instantly with Reduce
    /// Motion or from many screens away), then follows new ones again.
    func jumpToLatest() {
        rows.values.forEach { $0.cancelArrivalMotion() }
        let viewport = contentSize.height
        let start = contentView.bounds.minY
        guard JumpToLatest.animates(distanceFromEnd: contentEnd - contentView.bounds.maxY, viewport: viewport,
                                    reduceMotion: CaperAccessibility.reduceMotion) else { showLatest(); return }
        stopJumpAnimation()
        if focusedID != nil { rows.values.forEach { $0.markJumpTarget(since: nil) } }
        focusedID = nil
        pendingFocus = nil
        jump.count = 0
        let began = CACurrentMediaTime()
        // Rows measure as they come into view, so the end is read again each frame.
        let timer = Timer(timeInterval: 1.0 / 120, repeats: true) { [weak self] timer in
            MainActor.assumeIsolated {
                guard let self else { timer.invalidate(); return }
                let t = min(1, (CACurrentMediaTime() - began) / 0.26)
                let eased = 1 - pow(1 - t, 3)
                let end = max(0, self.contentEnd - self.contentSize.height)
                self.contentView.scroll(to: NSPoint(x: 0, y: start + (end - start) * eased))
                self.reflectScrolledClipView(self.contentView)
                if t >= 1 { self.showLatest() }
            }
        }
        jumpAnimation = timer
        RunLoop.main.add(timer, forMode: .common)
        refreshJump()
    }

    /// The divider's row index, while it is loaded.
    private var dividerIndex: Int? {
        guard let newMessagesID else { return nil }
        return entries.firstIndex { if case .message(let message) = $0 { message.id == newMessagesID } else { false } }
    }

    private func refreshDivider() {
        let above = dividerIndex.map { geometry.origin(of: $0) + geometry.height(at: $0) <= contentView.bounds.minY } ?? false
        guard above != dividerAbove else { return }
        dividerAbove = above
        dividerChanged?()
    }

    /// Jump to unread: brings the divider's row to the top, gliding there
    /// unless Reduce Motion is on or it is many screens away.
    func scrollToDivider() {
        guard let index = dividerIndex else { return }
        rows.values.forEach { $0.cancelArrivalMotion() }
        stopJumpAnimation()
        followEnd = false
        let start = contentView.bounds.minY
        let viewport = contentSize.height
        guard JumpToLatest.animates(distanceFromEnd: abs(start - geometry.origin(of: index)), viewport: viewport,
                                    reduceMotion: CaperAccessibility.reduceMotion) else {
            realize(anchor: geometry.anchor(at: geometry.origin(of: index)))
            return
        }
        let began = CACurrentMediaTime()
        // Rows measure as they come into view, so the target is read again each frame.
        let timer = Timer(timeInterval: 1.0 / 120, repeats: true) { [weak self] timer in
            MainActor.assumeIsolated {
                guard let self else { timer.invalidate(); return }
                guard let currentIndex = self.dividerIndex else { self.stopJumpAnimation(); return }
                let t = min(1, (CACurrentMediaTime() - began) / 0.26)
                let eased = 1 - pow(1 - t, 3)
                let end = self.geometry.origin(of: currentIndex)
                self.contentView.scroll(to: NSPoint(x: 0, y: start + (end - start) * eased))
                self.reflectScrolledClipView(self.contentView)
                if t >= 1 { self.stopJumpAnimation() }
            }
        }
        jumpAnimation = timer
        RunLoop.main.add(timer, forMode: .common)
    }

    private func stopJumpAnimation() {
        jumpAnimation?.invalidate()
        jumpAnimation = nil
    }

    /// Shows the toast from ten messages above the newest loaded one of a live
    /// history; anywhere closer hides it and clears its count. A
    /// detached window shows it wherever the reader is, without a count.
    private func refreshJump() {
        let shows = !live || (jumpAnimation == nil && !followEnd && JumpToLatest.shows(
            below: max(0, geometry.ids.count - 1 - geometry.index(at: contentView.bounds.maxY - bottomReserve)), live: true))
        let next = (shows: shows, count: shows && live ? jump.count : 0)
        guard next != jump else { return }
        jump = next
        jumpChanged?()
    }

    /// The row after `index` groups under it, so this row keeps only a
    /// hairline of padding below (web's `chat-message-continued`).
    private func continues(at index: Int, in list: [TimelineEntry], pending: PendingMessage?, author: ChatAuthor?) -> Bool {
        guard index < list.count, case .message(let message) = list[index] else { return false }
        let prior = inThread && message.threadRootId == nil ? nil : message
        if index + 1 < list.count {
            guard case .message(let next) = list[index + 1],
                  next.id != newMessagesID, !BlockedMessages.isHidden(next, blocked: blocked, viewerID: viewerID) else { return false }
            return NativePresentation.grouped(next, after: prior, inThread: inThread)
        }
        guard let pending, !BlockedMessages.isHidden(message, blocked: blocked, viewerID: viewerID) else { return false }
        return NativePresentation.grouped(pending, author: author, after: prior, inThread: inThread)
    }

    /// Stable row identity: clientMessageId keeps a pending send and its
    /// confirmed server message on the exact same cell, with zero layout shift.
    private func samePredecessorGrouping(_ lhs: TimelineEntry?, _ rhs: TimelineEntry?) -> Bool {
        switch (lhs, rhs) {
        case (nil, nil): return true
        case let (.message(a), .message(b)):
            return a.id == b.id && a.author.id == b.author.id && a.createdAt == b.createdAt
                && a.isJoin == b.isJoin && (a.call == nil) == (b.call == nil)
                && a.isDeleted == b.isDeleted && (a.forward == nil) == (b.forward == nil)
        case let (.blocked(a), .blocked(b)):
            return a.id == b.id && a.messages.last?.createdAt == b.messages.last?.createdAt
        default: return false
        }
    }

    private func key(_ entry: TimelineEntry) -> String {
        switch entry {
        case .message(let message): message.clientMessageId.isEmpty ? message.id : message.clientMessageId
        case .blocked(let run): run.id
        }
    }

    override func layout() {
        super.layout()
        guard !rendering else { return }
        let anchor = geometry.anchor(at: contentView.bounds.minY)
        if geometry.width != contentSize.width {
            geometry.replace(ids: rowIDs, width: contentSize.width)
        }
        if let pendingFocus { focusMessage(pendingFocus) }
        else { realize(anchor: anchor) }
    }

    @objc private func scrolled() {
        guard !rendering else { return }
        dismissHover?()
        // Only the live end is followed: Load newer, at the end of older
        // history, keeps the reader where its new page begins.
        followEnd = live && contentView.bounds.maxY >= contentEnd - 2
        realize(anchor: geometry.anchor(at: contentView.bounds.minY))
        if !followEnd { requestOlderIfNeeded() }
    }

    override func scrollWheel(with event: NSEvent) {
        // The reader's own scrolling takes over from any jump or arrival glide.
        if event.scrollingDeltaY != 0 {
            if jumpAnimation != nil { stopJumpAnimation() }
            rows.values.forEach { $0.cancelArrivalMotion() }
        }
        super.scrollWheel(with: event)
        // A short page may not move the clip view at all. An upward gesture
        // must still reach history, without fetching every page on first paint.
        if event.scrollingDeltaY > 0 {
            requestOlderIfNeeded()
        }
    }

    private func requestOlderIfNeeded() {
        guard canLoadOlder, !messages.isEmpty, contentView.bounds.minY < 128, let loadOlder else { return }
        // Disarm synchronously; the model observation rearms after the request.
        canLoadOlder = false
        followEnd = false
        loadOlder()
    }

    private func realize(anchor: NativeTimelineLayout.Anchor?, anchorTextTop: CGFloat? = nil) {
        guard !rendering, contentSize.width > 0, contentSize.height > 0 else { return }
        rendering = true
        defer { rendering = false }
        let viewport = contentSize.height
        let ids = rowIDs
        func offset() -> CGFloat {
            // Prepending can group the anchor under its new predecessor and
            // hide its header. Anchor the text, not just the row's outer box.
            let textShift = anchor.flatMap { rows[$0.id]?.bodyTop }.flatMap { top in anchorTextTop.map { top - $0 } } ?? 0
            let wanted = followEnd ? contentEnd - viewport : (anchor.flatMap { geometry.offset(for: $0) } ?? contentView.bounds.minY) + textShift
            return min(max(0, wanted), max(0, contentEnd - viewport))
        }
        // Measures and places the visible rows at one width, and returns them.
        func place() -> Range<Int> {
            let width = contentSize.width
            // Measuring changes the estimated visible interval. Converge by measuring
            // only newly exposed rows, never the rest of the history at startup.
            var needed = geometry.visibleRange(offset: offset(), height: viewport, overscan: 100)
            // A recreated cell still needs its text/container and leaf geometry,
            // even when the virtual timeline remembers its previous outer height.
            while needed.contains(where: { !geometry.isMeasured($0) || rows[ids[$0]] == nil }) {
                for index in needed where !geometry.isMeasured(index) || rows[ids[index]] == nil {
                    let row = cell(at: index)
                    geometry.measure(index, height: row.measuredHeight(width: width))
                }
                needed = geometry.visibleRange(offset: offset(), height: viewport, overscan: 100)
            }
            let retained = Set(needed.map { ids[$0] })
            for id in Array(rows.keys) where !retained.contains(id) {
                guard let row = rows.removeValue(forKey: id) else { continue }
                if row.body.selectedRange().length > 0 { selection[id] = (row.body.string, row.body.selectedRange()) }
                recycle(row)
            }
            document.setFrameSize(NSSize(width: width, height: max(viewport, contentEnd)))
            // A conversation shorter than the pane rests on the composer, as
            // on web, instead of hanging under the header.
            let lead = max(0, viewport - contentEnd)
            for index in needed {
                let row = cell(at: index)
                let nextFrame = NSRect(x: 0, y: lead + geometry.origin(of: index), width: width, height: geometry.height(at: index))
                if row.frame != nextFrame {
                    row.frame = nextFrame
                    // NSTextView resizing can scroll its selection into view. Finish
                    // that layout before restoring the reader's anchor, not after it.
                    row.layoutSubtreeIfNeeded()
                } else if row.needsLayout {
                    row.layoutSubtreeIfNeeded()
                }
            }
            if let footer {
                let footerWidth = min(180, max(0, width - 40))
                footer.frame = NSRect(x: (width - footerWidth) / 2, y: lead + geometry.contentHeight + 8, width: footerWidth, height: 28)
            }
            let nextY = offset()
            if abs(contentView.bounds.origin.y - nextY) > 0.5 {
                contentView.scroll(to: NSPoint(x: 0, y: nextY))
            }
            reflectScrolledClipView(contentView)
            return needed
        }
        var needed = place()
        // A scroll bar that takes room (a mouse, or "Show scroll bars: Always")
        // narrows the rows when it appears and widens them when it hides, and
        // placing rows can cause either. Rows measured at the earlier width
        // would keep its wrapping and heights, so place them again.
        var passes = 0
        while geometry.width != max(1, contentSize.width), passes < 3 {
            geometry.replace(ids: ids, width: contentSize.width)
            needed = place()
            passes += 1
        }
        refreshHover(reusingFrontmost: true)
        // These are real, selectable NSTextViews/buttons, not label-only mirrors.
        var children: [NSView] = needed.compactMap { rows[ids[$0]] }
        if let footer { children.append(footer) }
        let childIDs = children.map(ObjectIdentifier.init)
        if childIDs != lastAccessibilityChildren {
            lastAccessibilityChildren = childIDs
            document.setAccessibilityChildren(children)
        }
        if let visibleMessagesChanged {
            let visible = Set(needed.compactMap { index -> String? in
                guard index < entries.count, case .message(let message) = entries[index] else { return nil }
                let bottom = geometry.origin(of: index) + geometry.height(at: index)
                return bottom > contentView.bounds.minY && bottom <= contentView.bounds.maxY - bottomReserve + 1 ? message.id : nil
            })
            visibleMessagesChanged(visible)
        }
        refreshJump()
        refreshDivider()
        recede()
    }

    /// Rows sliding under the status row and composer recede (`MessageRecede`,
    /// web's `caper-recede`) from where they sit now, on every scroll and
    /// layout pass. The newest message rests `footerHeight` above the
    /// viewport's bottom less `bottomReserve`, so at the live end none
    /// recedes. Reduce Motion, or turning it on, keeps every row at rest.
    @objc private func recede() {
        let still = CaperAccessibility.reduceMotion
        let restBottom = contentView.bounds.maxY - bottomReserve
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for row in rows.values {
            row.recede(still ? 1 : MessageRecede.progress(rowTop: row.frame.minY, restBottom: restBottom))
        }
        CATransaction.commit()
    }

    private func recycle(_ row: MessageCell) {
        if hoveredRow === row { hoveredRow = nil }
        row.prepareForReuse()
        row.removeFromSuperview()
        if reusePool.count < Self.maxReusePool {
            reusePool.append(row)
        }
    }

    private func cell(at index: Int) -> MessageCell {
        let id = rowIDs[index]
        let row: MessageCell
        if let existing = rows[id] {
            guard dirtyRows.remove(id) != nil else { return existing }
            row = existing
        } else {
            dirtyRows.remove(id)
            if let recycled = reusePool.popLast() {
                row = recycled
            } else {
                row = MessageCell()
                row.openAuthor = { [weak self] author, view in self?.openAuthor?(author, view) }
                row.hoverAuthor = { [weak self] author, entered, view in self?.hoverAuthor?(author, entered, view) }
                row.body.openMention = { [weak self] mention, view, rect in self?.openMention?(mention, view, rect) }
                row.body.openMessageLink = { [weak self] url in self?.openMessageLink?(url) ?? false }
                row.body.typeToCompose = { [weak self] event in self?.typeToCompose?(event) ?? false }
                row.makeAttachments = { [weak self] in self?.makeAttachments?($0) }
                row.makeReply = { [weak self] in self?.makeReply?($0) }
                row.makePendingAttachments = { [weak self] in self?.makePendingAttachments?($0) }
                row.makePendingReply = { [weak self] in self?.makePendingReply?($0) }
                row.pendingAction = { [weak self] pending, action in self?.pendingAction?(pending, action) }
                row.messageMenu = { [weak self] message, view in self?.messageMenu?(message, view) }
                row.messageAction = { [weak self] message, action, view in self?.messageAction?(message, action, view) }
                row.prefetchThread = { [weak self] message in self?.prefetchThread?(message) }
                row.hoverReaction = { [weak self] message, emoji, entered, view in self?.hoverReaction?(message, emoji, entered, view) }
                row.menuClosed = { [weak self] in self?.refreshHover() }
                row.hoverChanged = { [weak self] in self?.refreshHover(reusingFrontmost: true) }
            }
            row.heightChanged = { [weak self, weak row] in
                guard let self, let row, self.rows[id] === row else { return }
                let anchor = self.geometry.anchor(at: self.contentView.bounds.minY)
                self.geometry.replace(ids: self.rowIDs, width: self.contentSize.width, invalidating: [id])
                self.realize(anchor: anchor)
            }
            rows[id] = row
            document.addSubview(row)
        }
        if index == entries.count, let pending = activePending {
            let previous = entries.last
            let day = previous.map { NativePresentation.sameDay($0.lastCreatedAt, pending.createdAt) } == true
                ? nil : NativePresentation.dayLabel(pending.createdAt)
            let predecessor: ChatMessage? = if case .message(let prior) = previous { prior } else { nil }
            let prior = inThread && predecessor?.threadRootId == nil ? nil : predecessor
            let grouped = NativePresentation.grouped(pending, author: pendingAuthor, after: prior, inThread: inThread)
            row.configure(pending, author: pendingAuthor, grouped: grouped, day: day, error: pendingError,
                rejected: sendRejected, uploadFailed: sendUploadFailed, canEdit: canEditPending)
            return row
        }
        let entry = entries[index]
        let previous = index > 0 ? entries[index - 1] : nil
        // The divider belongs to this realized row, so prepending can remove
        // it using the same text anchor as an author-header grouping change.
        let day = previous.map { NativePresentation.sameDay($0.lastCreatedAt, entry.firstCreatedAt) } == true
            ? nil : NativePresentation.dayLabel(entry.firstCreatedAt)
        var focused = false
        switch entry {
        case .message(let message):
            let predecessor: ChatMessage? = if case .message(let prior) = previous { prior } else { nil }
            let revealedBlocked = BlockedMessages.isHidden(message, blocked: blocked, viewerID: viewerID)
            // The root is not a predecessor of its first reply.
            let prior = inThread && predecessor?.threadRootId == nil ? nil : predecessor
            let newMessages = message.id == newMessagesID && !revealedBlocked
            focused = focusedID != nil && message.id == focusedID
            row.configure(message, grouped: !newMessages && NativePresentation.grouped(message, after: prior, inThread: inThread),
                continued: continues(at: index, in: entries, pending: activePending, author: pendingAuthor), day: revealedBlocked ? nil : day, newMessages: newMessages,
                viewerID: viewerID, revealedBlocked: revealedBlocked, canInteract: canInteract, inThread: inThread,
                reactionError: reactionErrors[message.id], pinError: pinErrors[message.id], pinPending: pendingPins.contains(message.id),
                threadUnread: unreadThreads.contains(message.threadRootId ?? message.id),
                canReact: canReact, canReply: canReply, react: react)
            row.setActionActive(message.id == activeMessageID)
            row.setEditing(message.id == editingMessageID)
        case .blocked(let run):
            row.configure(run, day: day) { [weak self] in
                guard let self else { return }
                self.revealed = BlockedMessages.toggling(run, in: self.revealed)
                self.followEnd = false
                self.update(self.messages, conversationID: self.conversationID, viewerID: self.viewerID, blocked: self.blocked,
                    pending: self.pending, pendingAuthor: self.pendingAuthor, pendingError: self.pendingError,
                    sendRejected: self.sendRejected, sendUploadFailed: self.sendUploadFailed, canEditPending: self.canEditPending,
                    canInteract: self.canInteract, reactionErrors: self.reactionErrors,
                    pinErrors: self.pinErrors, pendingPins: self.pendingPins, canReact: self.canReact, canReply: self.canReply)
            }
        }
        row.markJumpTarget(since: focused ? focusedAt : nil)
        if let saved = selection.removeValue(forKey: id), saved.text == row.body.string,
           NSMaxRange(saved.range) <= row.body.string.utf16.count {
            row.body.setSelectedRange(saved.range)
        }
        return row
    }
}

@MainActor private final class MessageBadge: NativeView {
    private let label: NSTextField
    private let isAdmin: Bool

    init(_ text: String, admin: Bool, accessibilityLabel: String) {
        self.isAdmin = admin
        self.label = NativeStyle.label(text, size: 9, bold: true)
        super.init()
        layer?.cornerRadius = CaperTheme.Radius.small
        layer?.borderWidth = 1
        label.alignment = .center
        label.setAccessibilityElement(false)
        addSubview(label)
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
        setAccessibilityLabel(accessibilityLabel)
        setAccessibilityValue(accessibilityLabel)
        applyTheme()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    var preferredWidth: CGFloat { ceil(label.cell?.cellSize.width ?? 32) + 10 }

    override func applyTheme() {
        super.applyTheme()
        if isAdmin {
            label.textColor = NativeStyle.pinGold
            layer?.backgroundColor = NativeStyle.pinGold.withAlphaComponent(0.1).cgColor
            layer?.borderColor = NativeStyle.pinGold.withAlphaComponent(0.55).cgColor
        } else {
            label.textColor = NativeStyle.muted
            layer?.backgroundColor = NSColor.clear.cgColor
            layer?.borderColor = NativeStyle.border.cgColor
        }
    }

    override func layout() {
        super.layout()
        // The label draws its caps high (room for descenders); this offset centres them in the box.
        label.frame = NSRect(x: 0, y: 1.75, width: bounds.width, height: max(0, bounds.height - 2))
    }
}

@MainActor final class MessageCell: NativeView {
    let body = MessageTextView()
    /// The message link cards its extras were built with.
    private var linkCards: [MessageLinkCards.Card] = []
    private let author = NativeStyle.label("", size: 13, bold: true)
    private let adminBadge = MessageBadge("ADMIN", admin: true, accessibilityLabel: "Admin")
    private let guestBadge = MessageBadge("GUEST", admin: false, accessibilityLabel: "Guest")
    private let timestamp = NativeStyle.label("", size: 10)
    private let avatar = NativeAvatar()
    private var showsAdmin = false
    private var showsGuest = false
    private var arrivalGeneration = 0
    var openAuthor: ((ChatAuthor, NSView) -> Void)?
    var hoverAuthor: ((ChatAuthor?, Bool, NSView) -> Void)?
    var messageMenu: ((ChatMessage, NSView) -> NSMenu?)?
    var messageAction: ((ChatMessage, MessageAction, NSView) -> Void)?
    var prefetchThread: ((ChatMessage) -> Void)?
    var pendingAction: ((PendingMessage, PendingAction) -> Void)?
    var hoverReaction: ((ChatMessage, String, Bool, NSView) -> Void)?
    var menuClosed: (() -> Void)?
    var hoverChanged: (() -> Void)?
    private let controls = MessageActionBar()
    private var tracking: NSTrackingArea?
    private var trackingRect: NSRect?
    private var hovered = false
    private var menuOpen = false
    private var actionActive = false
    private weak var activeMenu: CaperMenu?
    private var canInteract = false
    private var canReact = true, canReply = true
    private var editedButton: NativeButton?
    private let reactionFailure = NativeStyle.label("", size: 11)
    private var retryReactionButton: NativeButton?
    private var dismissReactionButton: NativeButton?
    private var pinnedByButton: NativeButton?
    private var pinHeight: CGFloat { pinnedByButton?.isHidden == false ? 22 : 0 }
    private let pinFailure = NativeStyle.label("", size: 11)
    private var retryPinButton: NativeButton?
    private var dismissPinButton: NativeButton?
    private let pendingFailure = NativeStyle.label("", size: 11)
    private var retrySendButton: NativeButton?
    private var editPendingButton: NativeButton?
    private var dismissPendingButton: NativeButton?
    private var pinPending = false
    private var threadUnread = false
    private var layoutWidth: CGFloat = 0
    private var compact: Bool { layoutWidth < 260 }
    private var textInset: CGFloat { compact ? 20 : 68 }
    private var stackedRecovery: Bool { layoutWidth - textInset - 20 < 132 }
    private var reactionFailureHeight: CGFloat { reactionFailure.isHidden ? 0 : stackedRecovery ? 94 : 66 }
    private var pinFailureHeight: CGFloat { pinFailure.isHidden ? 0 : stackedRecovery ? 94 : 66 }
    private var pendingFailureHeight: CGFloat { pendingFailure.isHidden ? 0 : stackedRecovery ? 94 : 66 }
    private var failureHeight: CGFloat { reactionFailureHeight + pinFailureHeight + pendingFailureHeight }
    private lazy var authorAction: NativeButton = NativeButton("") { [weak self] in
        guard let self, let message = self.message, !message.author.isGuest else { return }
        self.openAuthor?(message.author, self.authorAction)
    }
    private lazy var avatarAction: NativeButton = NativeButton("") { [weak self] in
        guard let self, let message = self.message, !message.author.isGuest else { return }
        self.openAuthor?(message.author, self.avatarAction)
    }
    private var attachments: AppKitAttachmentSurface?
    var makeAttachments: ((ChatMessage) -> AppKitAttachmentSurface?)?
    var makePendingAttachments: ((PendingMessage) -> AppKitAttachmentSurface?)?
    private var quote: AppKitAttachmentSurface?
    var makeReply: ((ChatMessage) -> AppKitAttachmentSurface?)?
    var makePendingReply: ((PendingMessage) -> AppKitAttachmentSurface?)?
    private var quoteHeight: CGFloat = 0
    private var threadButton: NativeButton?
    private var threadHeight: CGFloat { threadButton?.isHidden == false ? 32 : 0 }
    var heightChanged: (() -> Void)?
    private var attachmentHeight: CGFloat = 0
    private let day = NativeStyle.label("", size: 10, bold: true)
    private let dayLeading = CALayer()
    private let dayTrailing = CALayer()
    /// "New messages": a terracotta line above the first unread message,
    /// under its date divider when it has one.
    private let unread = NativeStyle.label("New messages", size: 11)
    private let unreadLeading = CALayer()
    private let unreadTrailing = CALayer()
    private let mentionTint = CALayer()
    let hoverTint = CALayer()
    private let mentionBar = CALayer()
    /// View original's highlight, over the row's own tint and bar while it fades.
    private let jumpTint = CALayer()
    private let jumpBar = CALayer()
    private var jumpStart: Date?
    private var jumpFade: Task<Void, Never>?
    private let blockedBar = CALayer()
    /// A "joined the space" announcement (`JoinRuns`): rendered as one quiet
    /// line with normal hover tools, reactions, replies, pins and threads.
    private var isJoin = false
    private var joinInPins = false
    private let joinIcon = NSImageView()
    private var blockedRun: BlockedRun?
    private var revealedBlocked = false
    private var toggleBlocked: (() -> Void)?
    private var blockedToggleButton: NativeButton?
    private var reactions: [NativeButton] = []
    /// Copy buttons placed at the top-right of each fenced code block in `body`.
    private var codeCopyButtons: [(blockIndex: Int, code: String, button: NativeButton)] = []
    private var message: ChatMessage?
    /// Spoiler groups the reader revealed in this row (not persisted).
    private var revealedSpoilers = Set<Int>()
    private var pending: PendingMessage?
    private var pendingAuthor: ChatAuthor?
    private var pendingErrorText: String?
    private var pendingRejected = false
    private var pendingUploadFailed = false
    private var pendingCanEdit = true
    private var grouped = false
    /// A DM call record's line: a compact system row, no header or actions.
    private var callLine: CallRecord.Line?
    /// "Message actions" for VoiceOver; call records have none.
    private lazy var messageActions: NSAccessibilityCustomAction = NSAccessibilityCustomAction(name: "Message actions") { [weak self] in
        guard let self, self.message != nil, self.callLine == nil else { return false }
        self.controls.showMenu(); return true
    }
    /// The next row groups under this one.
    private var continued = false
    private var viewerID: String?
    private var dayHeight: CGFloat { day.isHidden ? 0 : ceil(day.cell?.cellSize.height ?? 14) + 16 }
    private var unreadHeight: CGFloat { unread.isHidden ? 0 : ceil(unread.cell?.cellSize.height ?? 15) + 16 }
    /// The dividers above the message: its day, then the unread line.
    private var dividerHeight: CGFloat { dayHeight + unreadHeight }
    /// Inter-group breathing room sits outside `messageBounds` so hover, mention,
    /// reply and pin highlights stay vertically symmetric on every row.
    private var groupGap: CGFloat { ((grouped && callLine == nil) || blockedRun != nil || isJoin || dividerHeight > 0) ? 0 : 12 }
    private var topInset: CGFloat { dividerHeight + groupGap }
    private var messageBounds: NSRect {
        NSRect(x: 0, y: topInset, width: bounds.width, height: max(0, bounds.height - topInset))
    }
    var textTop: CGFloat {
        if isJoin { return topInset + pinHeight + quoteHeight + 6 }
        // Symmetric vertical padding inside the highlight box: 3pt on grouped
        // rows, 4pt above the avatar/header on group starts (20pt header + 2pt gap).
        return topInset + pinHeight + quoteHeight + (grouped ? 3 : compact ? 46 : 26)
    }
    /// Where the text view actually starts: a grouped line sits lifted above
    /// `textTop`. Scroll anchoring keeps this steady, so a row that becomes
    /// grouped keeps its text still, lift included.
    var bodyTop: CGFloat { textTop - groupedLineLift }
    /// Symmetric bottom padding inside the row highlight box.
    private var bottomPadding: CGFloat { isJoin ? 6 : grouped ? 3 : 4 }
    /// The hover bar's top: the highlight's top, at the right. A reply keeps it
    /// beside its header line, below the quote, with the same top alignment.
    private var controlsTop: CGFloat { quoteHeight > 0 ? topInset + pinHeight + quoteHeight : topInset }
    /// The body's 20-point lines put their extra height above the glyphs, so
    /// a grouped line sat low in its highlight. This lifts the text until its
    /// ascent and descent are centred in the line, as web's half-leading does.
    private var groupedLineLift: CGFloat {
        guard grouped, !isJoin, let layoutManager = body.layoutManager, let storage = body.textStorage,
              storage.length > 0, layoutManager.numberOfGlyphs > 0 else { return 0 }
        let font = storage.attribute(.font, at: 0, effectiveRange: nil) as? NSFont ?? NativeStyle.font(13)
        let line = layoutManager.lineFragmentRect(forGlyphAt: 0, effectiveRange: nil)
        let baseline = layoutManager.location(forGlyphAt: 0).y
        let above = baseline - font.ascender
        let below = line.height - baseline + font.descender
        // Half-point steps; never above the highlight's 3-point top padding.
        return min(3, max(0, (above - below).rounded() / 2))
    }

    init() {
        super.init()
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        day.textColor = NativeStyle.muted
        day.isHidden = true
        day.alignment = .center
        dayLeading.backgroundColor = NativeStyle.border.cgColor
        dayTrailing.backgroundColor = NativeStyle.border.cgColor
        unread.font = NSFont(name: "Figtree-Medium", size: 11) ?? NativeStyle.font(11)
        unread.textColor = NativeStyle.accent
        unread.isHidden = true
        unread.alignment = .center
        unread.setAccessibilityIdentifier("channel-new-messages")
        unreadLeading.backgroundColor = NativeStyle.accent.cgColor
        unreadTrailing.backgroundColor = NativeStyle.accent.cgColor
        mentionTint.backgroundColor = NativeStyle.accent.withAlphaComponent(0.08).cgColor
        hoverTint.backgroundColor = NativeStyle.hoverWash.cgColor
        hoverTint.isHidden = true
        mentionBar.backgroundColor = NativeStyle.accent.cgColor
        jumpTint.backgroundColor = NativeStyle.accent.withAlphaComponent(0.12).cgColor
        jumpBar.backgroundColor = NativeStyle.accent.cgColor
        jumpTint.opacity = 0; jumpBar.opacity = 0
        blockedBar.backgroundColor = NativeStyle.border.cgColor
        blockedBar.isHidden = true
        [blockedBar, mentionTint, jumpTint, hoverTint, mentionBar, jumpBar, dayLeading, dayTrailing, unreadLeading, unreadTrailing].forEach { layer?.addSublayer($0) }
        body.isEditable = false; body.isSelectable = true
        body.isRichText = true; body.drawsBackground = false
        body.textContainerInset = .zero
        body.textContainer?.lineFragmentPadding = 0
        // Draws spoiler fills and quote bars, as in the composer.
        body.textContainer?.replaceLayoutManager(DraftLinkLayoutManager())
        body.isHorizontallyResizable = false
        body.isVerticallyResizable = false
        body.layoutManager?.usesFontLeading = false
        body.linkTextAttributes = [.foregroundColor: NativeStyle.link, .cursor: NSCursor.pointingHand]
        adminBadge.isHidden = true
        guestBadge.isHidden = true
        timestamp.textColor = NativeStyle.muted
        authorAction.layer?.backgroundColor = NSColor.clear.cgColor
        avatarAction.layer?.backgroundColor = NSColor.clear.cgColor
        authorAction.profileFeedback = true; avatarAction.profileFeedback = true
        // As web, the name underlines under the pointer so it reads as a link to the profile.
        authorAction.hoverChanged = { [weak self] entered in self?.underlineAuthor(entered) }
        reactionFailure.textColor = NativeStyle.error
        reactionFailure.maximumNumberOfLines = 2; reactionFailure.lineBreakMode = .byWordWrapping
        reactionFailure.isHidden = true
        pinFailure.textColor = NativeStyle.error
        pinFailure.maximumNumberOfLines = 2; pinFailure.lineBreakMode = .byWordWrapping
        pinFailure.isHidden = true
        pendingFailure.textColor = NativeStyle.error
        pendingFailure.maximumNumberOfLines = 2; pendingFailure.lineBreakMode = .byWordWrapping
        pendingFailure.isHidden = true
        joinIcon.image = NSImage(systemSymbolName: "person.badge.plus", accessibilityDescription: nil)?
            .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 13, weight: .semibold))
        for entry in codeCopyButtons {
            entry.button.contentTintColor = NativeStyle.muted
            entry.button.layer?.backgroundColor = NativeStyle.surface.cgColor
            entry.button.layer?.borderColor = NativeStyle.border.cgColor
        }
        joinIcon.contentTintColor = NativeStyle.accentBright; joinIcon.imageScaling = .scaleNone
        joinIcon.setAccessibilityElement(false); joinIcon.isHidden = true
        body.openJoinPerson = { [weak self] _ in
            guard let self, self.isJoin, let message = self.message, !message.author.isGuest else { return }
            self.openAuthor?(message.author, self.body)
        }
        [body, author, adminBadge, guestBadge, timestamp, avatar, day, unread, authorAction, avatarAction, controls, joinIcon,
            reactionFailure, pinFailure, pendingFailure].forEach { addSubview($0) }
        controls.action = { [weak self] action, anchor in
            guard let self, let message = self.message else { return }
            self.messageAction?(message, action, anchor)
        }
        controls.hoverThread = { [weak self] in
            guard let self, let message = self.message else { return }
            self.prefetchThread?(message)
        }
        controls.messageMenu = { [weak self] anchor in
            guard let self, let message = self.message else { return nil }
            return self.messageMenu?(message, anchor)
        }
        controls.menuOpened = { [weak self] menu in self?.trackMenu(menu) }
        controls.focusChanged = { [weak self] in self?.updateControlsVisibility() }
        body.messageMenu = { [weak self] in
            guard let self, let message = self.message, self.callLine == nil else { return nil }
            return self.messageMenu?(message, self)
        }
        body.menuOpened = { [weak self] menu in self?.trackMenu(menu) }
        body.revealSpoilers = { [weak self] in self?.revealSpoilers($0) }
        setAccessibilityCustomActions([messageActions])
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit {
        jumpFade?.cancel()
    }

    private func ensureEdited() -> NativeButton {
        if let editedButton { return editedButton }
        let button = NativeButton("(edited)") { [weak self] in
            guard let self, let message = self.message else { return }
            self.messageAction?(message, .history, self)
        }
        button.layer?.backgroundColor = NSColor.clear.cgColor
        button.font = NativeStyle.font(10)
        button.contentTintColor = NativeStyle.muted
        button.isHidden = true
        addSubview(button, positioned: .below, relativeTo: controls)
        editedButton = button
        return button
    }

    private func ensurePinnedBy() -> NativeButton {
        if let pinnedByButton { return pinnedByButton }
        let button = NativeButton("") { [weak self] in
            guard let self, let message = self.message, !message.isDeleted, let pin = message.pin, let anchor = self.pinnedByButton else { return }
            self.openAuthor?(pin.author, anchor)
        }
        button.isHidden = true; button.alignment = .left; button.contentInset(6)
        button.font = NativeStyle.font(10); button.contentTintColor = NativeStyle.pinGold
        button.layer?.backgroundColor = NSColor.clear.cgColor
        button.image = NSImage(systemSymbolName: "pin.fill", accessibilityDescription: nil)
        button.imagePosition = .imageLeading
        button.hoverChanged = { [weak self] entered in
            guard let self, let anchor = self.pinnedByButton else { return }
            if !entered { self.hoverAuthor?(nil, false, anchor); return }
            guard let message = self.message, !message.isDeleted, let pin = message.pin else { return }
            self.hoverAuthor?(pin.author, true, anchor)
        }
        addSubview(button, positioned: .below, relativeTo: controls)
        pinnedByButton = button
        return button
    }

    private func ensureThread() -> NativeButton {
        if let threadButton { return threadButton }
        let button = NativeButton("") { [weak self] in
            guard let self, let message = self.message else { return }
            self.messageAction?(message, .openThread, self)
        }
        button.hoverChanged = { [weak self] entered in
            guard entered, let self, let message = self.message else { return }
            self.prefetchThread?(message)
        }
        button.isHidden = true; button.alignment = .left; button.contentInset(6)
        button.font = NativeStyle.font(11, bold: true); button.contentTintColor = NativeStyle.accent
        button.layer?.backgroundColor = NSColor.clear.cgColor
        addSubview(button, positioned: .below, relativeTo: controls)
        threadButton = button
        return button
    }

    private func ensureBlockedToggle() -> NativeButton {
        if let blockedToggleButton { return blockedToggleButton }
        let button = NativeButton("") { [weak self] in self?.toggleBlocked?() }
        button.alignment = .left; button.font = NativeStyle.font(12, bold: true)
        button.contentInset(10)
        button.contentTintColor = NativeStyle.accent
        button.layer?.backgroundColor = NSColor.clear.cgColor
        button.setAccessibilityIdentifier("blocked-run-toggle")
        button.isHidden = true
        addSubview(button, positioned: .below, relativeTo: controls)
        blockedToggleButton = button
        return button
    }

    private func ensureReactionFailureControls() -> (retry: NativeButton, dismiss: NativeButton) {
        if let retry = retryReactionButton, let dismiss = dismissReactionButton { return (retry, dismiss) }
        let retry = NativeButton("Retry") { [weak self] in
            guard let self, let message = self.message else { return }
            self.messageAction?(message, .retryReaction, self)
        }
        let dismiss = NativeButton("Dismiss") { [weak self] in
            guard let self, let message = self.message else { return }
            self.messageAction?(message, .dismissReaction, self)
        }
        retry.isHidden = true; dismiss.isHidden = true
        addSubview(retry, positioned: .below, relativeTo: controls)
        addSubview(dismiss, positioned: .below, relativeTo: controls)
        retryReactionButton = retry; dismissReactionButton = dismiss
        return (retry, dismiss)
    }

    private func ensurePinFailureControls() -> (retry: NativeButton, dismiss: NativeButton) {
        if let retry = retryPinButton, let dismiss = dismissPinButton { return (retry, dismiss) }
        let retry = NativeButton("Retry") { [weak self] in
            guard let self, let message = self.message else { return }
            self.messageAction?(message, .retryPin, self)
        }
        let dismiss = NativeButton("Dismiss") { [weak self] in
            guard let self, let message = self.message else { return }
            self.messageAction?(message, .dismissPin, self)
        }
        retry.isHidden = true; dismiss.isHidden = true
        addSubview(retry, positioned: .below, relativeTo: controls)
        addSubview(dismiss, positioned: .below, relativeTo: controls)
        retryPinButton = retry; dismissPinButton = dismiss
        return (retry, dismiss)
    }

    private func ensurePendingFailureControls() -> (retry: NativeButton, edit: NativeButton, dismiss: NativeButton) {
        if let retry = retrySendButton, let edit = editPendingButton, let dismiss = dismissPendingButton { return (retry, edit, dismiss) }
        let retry = NativeButton("Retry send") { [weak self] in
            guard let self, let pending = self.pending else { return }
            self.pendingAction?(pending, .retry)
        }
        let edit = NativeButton("Edit") { [weak self] in
            guard let self, let pending = self.pending else { return }
            self.pendingAction?(pending, .edit)
        }
        let dismiss = NativeButton("Dismiss") { [weak self] in
            guard let self, let pending = self.pending else { return }
            self.pendingAction?(pending, .dismiss)
        }
        retry.isHidden = true; edit.isHidden = true; dismiss.isHidden = true
        addSubview(retry, positioned: .below, relativeTo: controls)
        addSubview(edit, positioned: .below, relativeTo: controls)
        addSubview(dismiss, positioned: .below, relativeTo: controls)
        retrySendButton = retry; editPendingButton = edit; dismissPendingButton = dismiss
        return (retry, edit, dismiss)
    }

    /// Resets every piece of row state before returning to the timeline reuse pool.
    private var editingRow = false

    func setEditing(_ active: Bool) {
        guard editingRow != active else { return }
        editingRow = active
        applyRowHighlight()
    }

    private func applyRowHighlight() {
        guard let message else { return }
        let isJoin = !message.isDeleted && message.isJoin && callLine == nil
        let mentionsViewer = !message.isDeleted && !isJoin && NativePresentation.mentionsViewer(message, viewerID: viewerID)
        let pin = message.isDeleted ? nil : message.pin
        CATransaction.begin(); CATransaction.setDisableActions(true)
        if editingRow {
            mentionTint.isHidden = false
            mentionTint.backgroundColor = NativeStyle.accent.withAlphaComponent(0.13).cgColor
            mentionBar.isHidden = false
            mentionBar.backgroundColor = NativeStyle.accentBright.cgColor
        } else {
            mentionTint.isHidden = !mentionsViewer && pin == nil
            mentionTint.backgroundColor = (pin != nil
                ? NativeStyle.pinGold.withAlphaComponent(0.11)
                : NativeStyle.accent.withAlphaComponent(0.08)).cgColor
            mentionBar.isHidden = !mentionsViewer && pin == nil
            mentionBar.backgroundColor = (pin != nil ? NativeStyle.pinGold : NativeStyle.accent).cgColor
        }
        CATransaction.commit()
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        cancelArrivalMotion()
        alphaValue = 1
        layer?.setAffineTransform(.identity)
        markJumpTarget(since: nil)
        leaveJoin()
        heightChanged = nil
        // Off screen: its link cards stop refreshing until a row shows them again.
        MessageLinkCards.shared.hide(in: self)
        message = nil; linkCards = []; revealedSpoilers = []
        pending = nil; pendingAuthor = nil; pendingErrorText = nil
        pendingRejected = false; pendingUploadFailed = false; pendingCanEdit = true
        blockedRun = nil; revealedBlocked = false; toggleBlocked = nil
        callLine = nil; grouped = false; continued = false; viewerID = nil
        showsAdmin = false; showsGuest = false; pinPending = false; threadUnread = false
        canInteract = false; canReact = true; canReply = true
        layoutWidth = 0; trackingRect = nil
        hovered = false; menuOpen = false; actionActive = false; activeMenu = nil
        controls.isHidden = true
        controls.setMenuOpen(false); controls.setReactionPickerOpen(false)
        controls.alphaValue = 0
        body.isHidden = false
        body.textStorage?.setAttributedString(NSAttributedString())
        body.setSelectedRange(NSRange(location: 0, length: 0))
        body.configureMentions([])
        body.linkTextAttributes = [.foregroundColor: NativeStyle.link, .cursor: NSCursor.pointingHand]
        body.setAccessibilityCustomActions([])
        body.setAccessibilityIdentifier("")
        author.stringValue = ""; author.isHidden = false
        timestamp.stringValue = ""; timestamp.toolTip = nil; timestamp.isHidden = false
        adminBadge.isHidden = true; guestBadge.isHidden = true
        authorAction.isHidden = true; avatarAction.isHidden = true
        avatar.update(name: "", avatarId: nil, picture: nil); avatar.isHidden = false
        day.stringValue = ""; day.isHidden = true
        unread.isHidden = true
        joinIcon.isHidden = true
        editedButton?.isHidden = true
        pinnedByButton?.isHidden = true
        threadButton?.isHidden = true
        blockedToggleButton?.isHidden = true
        reactionFailure.stringValue = ""; reactionFailure.isHidden = true
        retryReactionButton?.isHidden = true; dismissReactionButton?.isHidden = true
        pinFailure.stringValue = ""; pinFailure.isHidden = true
        retryPinButton?.isHidden = true; dismissPinButton?.isHidden = true
        pendingFailure.stringValue = ""; pendingFailure.isHidden = true
        retrySendButton?.isHidden = true; editPendingButton?.isHidden = true; dismissPendingButton?.isHidden = true
        reactions.forEach { $0.removeFromSuperview() }; reactions = []
        clearCodeCopyButtons()
        attachments?.removeFromSuperview(); attachments = nil; attachmentHeight = 0
        quote?.removeFromSuperview(); quote = nil; quoteHeight = 0
        setAccessibilityLabel(nil)
        setAccessibilityHelp(nil)
        setAccessibilityIdentifier("")
        setAccessibilityCustomActions([messageActions])
        CATransaction.begin(); CATransaction.setDisableActions(true)
        layer?.backgroundColor = NSColor.clear.cgColor
        blockedBar.isHidden = true; mentionTint.isHidden = true; hoverTint.isHidden = true; mentionBar.isHidden = true
        dayLeading.isHidden = true; dayTrailing.isHidden = true
        unreadLeading.isHidden = true; unreadTrailing.isHidden = true
        CATransaction.commit()
        needsLayout = true
    }

    /// A newly sent or received row fades in and rises smoothly from below,
    /// easing out quickly with GPU-composited opacity and translation only.
    func animateArrival() {
        guard !CaperAccessibility.reduceMotion, let layer else { return }
        arrivalGeneration += 1
        let duration: CFTimeInterval = 0.18
        let timing = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)

        layer.removeAnimation(forKey: "caperArrivalOpacity")
        layer.removeAnimation(forKey: "caperArrivalRise")

        CATransaction.begin()

        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 0.0
        fade.toValue = 1.0
        fade.duration = duration
        fade.timingFunction = timing
        layer.add(fade, forKey: "caperArrivalOpacity")

        let rise = CABasicAnimation(keyPath: "transform.translation.y")
        rise.fromValue = 12.0
        rise.toValue = 0.0
        rise.duration = duration
        rise.timingFunction = timing
        layer.add(rise, forKey: "caperArrivalRise")

        CATransaction.commit()
    }

    /// Carries an existing row smoothly up from its previous on-screen position
    /// as a new message arrives beneath it.
    func animateGlide(fromOffsetY delta: CGFloat) {
        guard !CaperAccessibility.reduceMotion, let layer else { return }
        let glide = CABasicAnimation(keyPath: "transform.translation.y")
        glide.fromValue = delta
        glide.toValue = 0.0
        glide.duration = 0.18
        glide.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
        layer.add(glide, forKey: "caperArrivalRise")
    }

    /// How far the row has receded under the status row and composer
    /// (`MessageRecede`); 1 is its own look. Its layer's model transform, so
    /// the arrival and glide animations still play over it. The timeline sets
    /// it again after every pass that places rows.
    func recede(_ progress: CGFloat) {
        let alpha = MessageRecede.alpha(progress)
        if alphaValue != alpha { alphaValue = alpha }
        guard let layer else { return }
        let transform = MessageRecede.transform(progress, size: bounds.size, anchorPoint: layer.anchorPoint)
        if layer.affineTransform() != transform { layer.setAffineTransform(transform) }
    }

    func cancelArrivalMotion() {
        arrivalGeneration += 1
        layer?.removeAnimation(forKey: "caperArrivalOpacity")
        layer?.removeAnimation(forKey: "caperArrivalRise")
        layer?.removeAnimation(forKey: "caperArrivalBlur")
        layer?.filters = nil
        layerUsesCoreImageFilters = false
    }

    override func applyTheme() {
        super.applyTheme()
        dayLeading.backgroundColor = NativeStyle.border.cgColor
        dayTrailing.backgroundColor = NativeStyle.border.cgColor
        unreadLeading.backgroundColor = NativeStyle.accent.cgColor
        unreadTrailing.backgroundColor = NativeStyle.accent.cgColor
        hoverTint.backgroundColor = NativeStyle.hoverWash.cgColor
        mentionBar.backgroundColor = NativeStyle.accent.cgColor
        jumpTint.backgroundColor = NativeStyle.accent.withAlphaComponent(0.12).cgColor
        jumpBar.backgroundColor = NativeStyle.accent.cgColor
        blockedBar.backgroundColor = NativeStyle.border.cgColor
        adminBadge.applyTheme()
        guestBadge.applyTheme()
        body.linkTextAttributes = isJoin ? Self.joinLinkAttributes : [.foregroundColor: NativeStyle.link, .cursor: NSCursor.pointingHand]
        if let message {
            body.textStorage?.setAttributedString(isJoin ? joinText(message, includingDate: joinInPins) : bodyText(message))
            layer?.backgroundColor = revealedBlocked ? NativeStyle.surface.cgColor : NSColor.clear.cgColor
            for button in reactions {
                let selected = button.state == .on
                button.layer?.backgroundColor = (selected ? NativeStyle.accent.withAlphaComponent(0.16) : NativeStyle.surface).cgColor
                button.layer?.borderColor = (selected ? NativeStyle.accent : NativeStyle.border).cgColor
            }
        } else if let pending {
            body.textStorage?.setAttributedString(bodyText(pending))
            layer?.backgroundColor = NSColor.clear.cgColor
        } else if let blockedRun {
            layer?.backgroundColor = blockedRun.revealed ? NativeStyle.surface.cgColor : NSColor.clear.cgColor
        }
        for entry in codeCopyButtons {
            entry.button.contentTintColor = NativeStyle.muted
            entry.button.layer?.backgroundColor = NativeStyle.surface.cgColor
            entry.button.layer?.borderColor = NativeStyle.border.cgColor
        }
        joinIcon.contentTintColor = NativeStyle.accentBright
        body.needsDisplay = true
    }

    func configure(_ pending: PendingMessage, author: ChatAuthor?, grouped: Bool, day: String?, error: String?, rejected: Bool, uploadFailed: Bool, canEdit: Bool) {
        guard self.pending != pending || self.pendingAuthor != author || self.grouped != grouped
            || self.day.stringValue != (day ?? "") || self.pendingErrorText != error
            || self.pendingRejected != rejected || self.pendingUploadFailed != uploadFailed
            || self.pendingCanEdit != canEdit || self.message != nil || self.blockedRun != nil || isJoin else { return }
        leaveJoin()
        if self.pending?.replyTo != pending.replyTo || self.message != nil {
            quote?.removeFromSuperview()
            quote = makePendingReply?(pending)
            if let quote {
                quote.heightChanged = { [weak self] in self?.heightChanged?() }
                addSubview(quote, positioned: .below, relativeTo: controls)
            }
        }
        if self.pending?.attachments != pending.attachments || self.pending?.gif != pending.gif
            || self.pending?.embeds != pending.embeds || self.message != nil {
            attachments?.removeFromSuperview()
            attachments = makePendingAttachments?(pending)
            if let attachments {
                attachments.heightChanged = { [weak self] in self?.heightChanged?() }
                addSubview(attachments, positioned: .below, relativeTo: controls)
            }
        }
        self.pending = pending
        self.pendingAuthor = author
        self.pendingErrorText = error
        self.pendingRejected = rejected
        self.pendingUploadFailed = uploadFailed
        self.pendingCanEdit = canEdit
        self.message = nil
        self.callLine = nil
        setAccessibilityLabel(nil)
        setAccessibilityCustomActions([messageActions])
        self.blockedRun = nil
        self.revealedBlocked = false
        self.grouped = grouped
        self.continued = false
        self.showsAdmin = author?.isAdmin == true
        self.showsGuest = author?.isGuest == true
        blockedToggleButton?.isHidden = true
        body.isHidden = false
        controls.isHidden = true
        hovered = false; menuOpen = false; actionActive = false; activeMenu = nil
        controls.setMenuOpen(false); controls.setReactionPickerOpen(false)
        editedButton?.isHidden = true
        threadButton?.isHidden = true
        pinnedByButton?.isHidden = true
        reactionFailure.isHidden = true; retryReactionButton?.isHidden = true; dismissReactionButton?.isHidden = true
        pinFailure.isHidden = true; retryPinButton?.isHidden = true; dismissPinButton?.isHidden = true
        reactions.forEach { $0.removeFromSuperview() }; reactions = []
        clearCodeCopyButtons()
        self.day.stringValue = day ?? ""
        self.day.isHidden = day == nil
        self.day.setAccessibilityIdentifier("date-\(pending.id)")
        unread.isHidden = true
        setAccessibilityIdentifier("pending-message-\(pending.id)")
        setAccessibilityHelp(nil)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        layer?.backgroundColor = NSColor.clear.cgColor
        blockedBar.isHidden = true
        mentionTint.isHidden = true
        hoverTint.isHidden = true
        mentionBar.isHidden = true
        CATransaction.commit()
        markJumpTarget(since: nil)
        self.author.stringValue = author?.name ?? "Guest"
        self.author.setAccessibilityElement(true)
        authorAction.isHidden = true
        avatarAction.isHidden = true
        adminBadge.isHidden = grouped || !showsAdmin
        guestBadge.isHidden = grouped || !showsGuest
        timestamp.stringValue = error == nil ? "Sending…" : ""
        timestamp.toolTip = nil
        body.textStorage?.setAttributedString(bodyText(pending))
        body.configureMentions([])
        body.setAccessibilityIdentifier("pending-text-\(pending.id)")
        avatar.update(
            name: author?.name ?? "Guest",
            avatarId: author?.avatarId,
            picture: grouped ? nil : author?.avatarPicture
        )
        pendingFailure.isHidden = error == nil
        pendingFailure.stringValue = error.map { uploadFailed ? $0 : "\(rejected ? "Not sent." : "May not have sent.") \($0)" } ?? ""
        if error != nil {
            let (retrySend, editPending, dismissPending) = ensurePendingFailureControls()
            retrySend.title = uploadFailed ? "Retry" : "Retry send"
            retrySend.isHidden = rejected
            editPending.isHidden = !rejected || pending.gif != nil
            editPending.isEnabled = canEdit
            editPending.toolTip = canEdit ? nil : "Clear your current draft to edit this message."
            dismissPending.isHidden = !rejected
        } else {
            retrySendButton?.isHidden = true
            editPendingButton?.isHidden = true
            dismissPendingButton?.isHidden = true
        }
        needsLayout = true
    }

    func configure(_ message: ChatMessage, grouped: Bool, continued: Bool = false, day: String?, newMessages: Bool = false, viewerID: String?, revealedBlocked: Bool, canInteract: Bool, inThread: Bool, inPins: Bool = false, reactionError: String?, pinError: String?, pinPending: Bool, threadUnread: Bool = false, canReact: Bool = true, canReply: Bool = true, react: ((String, String) -> Void)?) {
        let wasPending = self.pending != nil
        // A call record or join announcement has no author/time header of its own.
        let callLine = message.isDeleted ? nil : CallRecord.line(message, viewerID: viewerID)
        let isJoin = !message.isDeleted && message.isJoin && callLine == nil
        let grouped = grouped || callLine != nil || isJoin
        let showsLinks = !message.isDeleted && !isJoin && message.content.text.contains("/m/")
        let linkCards: [MessageLinkCards.Card] = showsLinks ? MessageLinkCards.shared.cards(for: message, in: self).map { $0.card } : []
        if !showsLinks { MessageLinkCards.shared.hide(in: self) }
        let wasJoin = self.isJoin
        guard wasPending || wasJoin != isJoin || self.message != message || self.linkCards != linkCards || self.grouped != grouped || self.continued != continued || self.day.stringValue != (day ?? "") || unread.isHidden == newMessages || self.viewerID != viewerID || self.revealedBlocked != revealedBlocked || self.canInteract != canInteract || self.canReact != canReact || self.canReply != canReply || reactionFailure.stringValue != (reactionError ?? "") || pinFailure.stringValue != (pinError ?? "") || self.pinPending != pinPending || self.threadUnread != threadUnread || self.joinInPins != inPins else { return }
        if !isJoin { leaveJoin() }
        let range = body.selectedRange()
        // Another message, or edited text, hides its spoilers again.
        if self.message?.id != message.id || self.message?.content.text != message.content.text { revealedSpoilers = [] }
        if wasPending || wasJoin != isJoin || self.message?.replyTo != message.replyTo || self.message?.isDeleted != message.isDeleted {
            quote?.removeFromSuperview()
            quote = isJoin ? nil : makeReply?(message)
            if let quote {
                quote.heightChanged = { [weak self] in self?.heightChanged?() }
                addSubview(quote, positioned: .below, relativeTo: controls)
            }
        }
        if wasPending || wasJoin != isJoin || self.message?.content.attachments != message.content.attachments || self.message?.content.gif != message.content.gif
            || self.message?.content.embeds != message.content.embeds || self.message?.forward != message.forward || self.message?.isDeleted != message.isDeleted
            || self.linkCards != linkCards {
            attachments?.removeFromSuperview()
            attachments = isJoin ? nil : makeAttachments?(message)
            if let attachments {
                attachments.heightChanged = { [weak self] in self?.heightChanged?() }
                addSubview(attachments, positioned: .below, relativeTo: controls)
            }
        }
        self.pending = nil
        self.pendingAuthor = nil
        self.pendingErrorText = nil
        self.pendingRejected = false
        self.pendingUploadFailed = false
        self.pendingCanEdit = true
        pendingFailure.isHidden = true
        retrySendButton?.isHidden = true; editPendingButton?.isHidden = true; dismissPendingButton?.isHidden = true
        self.message = message; self.grouped = grouped; self.continued = continued; self.viewerID = viewerID
        self.callLine = callLine
        self.isJoin = isJoin
        self.joinInPins = inPins
        self.linkCards = linkCards
        self.canInteract = canInteract
        self.canReact = canReact; self.canReply = canReply
        self.pinPending = pinPending
        self.threadUnread = threadUnread
        self.showsAdmin = message.author.isAdmin
        self.showsGuest = message.author.isGuest
        blockedRun = nil; self.revealedBlocked = revealedBlocked
        blockedToggleButton?.isHidden = true; body.isHidden = false
        setAccessibilityIdentifier("message-row-\(message.id)")
        // No hover toolbar, menu or actions on a call record.
        controls.isHidden = callLine != nil
        setAccessibilityCustomActions(callLine == nil ? [messageActions] : [])
        setAccessibilityLabel(callLine.map { CallRecord.accessibilityLabel($0, time: NativePresentation.time(message.createdAt, includingDate: inPins)) }
            ?? (isJoin ? JoinRuns.sentence(message.author.name) : nil))
        if callLine != nil { hovered = false; menuOpen = false; actionActive = false; activeMenu = nil }
        controls.configure(message, canInteract: canInteract, viewerID: viewerID, canReact: canReact, canReply: canReply, inThread: inThread)
        updateControlsVisibility()
        let showsThread = !(inThread || callLine != nil || (message.threadRootId == nil && (message.thread?.replyCount ?? 0) == 0))
        if showsThread {
            let thread = ensureThread()
            let count = message.thread?.replyCount ?? 0
            thread.isHidden = false
            let base = message.threadRootId != nil ? "View thread" : "\(count) \(count == 1 ? "reply" : "replies")"
            thread.title = threadUnread ? "\(base) · ● Unread" : base
            thread.setAccessibilityLabel(threadUnread ? "\(base), unread" : base)
            thread.setAccessibilityIdentifier("thread-summary-\(message.id)")
        } else {
            threadButton?.isHidden = true
        }
        if !isJoin && Self.showsEdited(message) {
            let edited = ensureEdited()
            edited.isHidden = false
            edited.setAccessibilityLabel("Message history")
            edited.setAccessibilityIdentifier("message-history-\(message.id)")
        } else {
            editedButton?.isHidden = true
        }
        reactionFailure.stringValue = reactionError ?? ""
        let showsReactionFailure = !message.isDeleted && reactionError != nil
        reactionFailure.isHidden = !showsReactionFailure
        if showsReactionFailure {
            let (retryReaction, dismissReaction) = ensureReactionFailureControls()
            retryReaction.isHidden = false; dismissReaction.isHidden = false
            retryReaction.isEnabled = canInteract
            retryReaction.setAccessibilityIdentifier("reaction-retry-\(message.id)")
            dismissReaction.setAccessibilityIdentifier("reaction-dismiss-\(message.id)")
        } else {
            retryReactionButton?.isHidden = true; dismissReactionButton?.isHidden = true
        }
        if !message.isDeleted, let pin = message.pin {
            let pinnedBy = ensurePinnedBy()
            pinnedBy.isHidden = false
            pinnedBy.title = "Pinned by \(pin.author.id == viewerID ? "you" : pin.author.name)"
            pinnedBy.setAccessibilityLabel("Open profile for \(pin.author.name)")
            pinnedBy.toolTip = pinnedBy.title
            pinnedBy.setAccessibilityIdentifier("pinned-by-\(message.id)")
        } else {
            pinnedByButton?.isHidden = true
        }
        pinFailure.stringValue = pinError ?? ""
        pinFailure.setAccessibilityIdentifier("pin-error-\(message.id)")
        let showsPinFailure = !message.isDeleted && pinError != nil
        pinFailure.isHidden = !showsPinFailure
        if showsPinFailure {
            let (retryPin, dismissPin) = ensurePinFailureControls()
            retryPin.isHidden = false; dismissPin.isHidden = false
            retryPin.isEnabled = canInteract && !pinPending
            retryPin.setAccessibilityIdentifier("pin-retry-\(message.id)")
            dismissPin.setAccessibilityIdentifier("pin-dismiss-\(message.id)")
        } else {
            retryPinButton?.isHidden = true; dismissPinButton?.isHidden = true
        }
        self.day.stringValue = day ?? ""
        self.day.isHidden = day == nil
        self.day.setAccessibilityIdentifier("date-\(message.id)")
        unread.isHidden = !newMessages
        let mentionsViewer = !message.isDeleted && !isJoin && NativePresentation.mentionsViewer(message, viewerID: viewerID)
        setAccessibilityHelp(mentionsViewer ? "Mentions you" : nil)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        layer?.backgroundColor = revealedBlocked ? NativeStyle.surface.cgColor : NSColor.clear.cgColor
        blockedBar.isHidden = !revealedBlocked
        let pin = message.isDeleted ? nil : message.pin
        editingRow = false
        mentionTint.isHidden = !mentionsViewer && pin == nil
        mentionTint.backgroundColor = (pin != nil
            ? NativeStyle.pinGold.withAlphaComponent(0.11)
            : NativeStyle.accent.withAlphaComponent(0.08)).cgColor
        mentionBar.isHidden = !mentionsViewer && pin == nil
        mentionBar.backgroundColor = (pin != nil ? NativeStyle.pinGold : NativeStyle.accent).cgColor
        CATransaction.commit()
        author.stringValue = message.author.name
        underlineAuthor(false)
        author.setAccessibilityElement(message.author.isGuest)
        authorAction.setAccessibilityLabel("Open profile for \(message.author.name)")
        authorAction.setAccessibilityIdentifier("profile-author-\(message.id)")
        authorAction.isHidden = grouped || message.author.isGuest
        avatarAction.setAccessibilityLabel("Open profile for \(message.author.name)")
        avatarAction.setAccessibilityIdentifier("profile-avatar-\(message.id)")
        // A join line keeps the newcomer's picture, which opens their card.
        avatarAction.isHidden = (grouped && !isJoin) || message.author.isGuest
        adminBadge.isHidden = grouped || !showsAdmin
        guestBadge.isHidden = grouped || !showsGuest
        if grouped && callLine == nil {
            timestamp.stringValue = ""
            timestamp.toolTip = nil
        } else {
            timestamp.stringValue = NativePresentation.time(message.createdAt, includingDate: inPins)
            timestamp.toolTip = NativePresentation.fullTime(message.createdAt)
        }
        joinIcon.isHidden = !isJoin
        if isJoin {
            body.linkTextAttributes = Self.joinLinkAttributes
            body.textStorage?.setAttributedString(joinText(message, includingDate: inPins))
            body.configureMentions([])
            clearCodeCopyButtons()
            body.setAccessibilityCustomActions(message.author.isGuest ? [] : [
                NSAccessibilityCustomAction(name: "Open profile for \(message.author.name)") { [weak self] in
                    guard let self else { return false }
                    self.openAuthor?(message.author, self.body); return true
                },
            ])
        } else {
            body.linkTextAttributes = [.foregroundColor: NativeStyle.link, .cursor: NSCursor.pointingHand]
            body.textStorage?.setAttributedString(bodyText(message))
            body.configureMentions(message.isDeleted || callLine != nil ? [] : message.content.mentions)
            syncCodeCopyButtons(message.isDeleted || callLine != nil ? "" : message.content.text)
            body.setAccessibilityCustomActions([])
        }
        body.setAccessibilityIdentifier("message-\(message.id)")
        if NSMaxRange(range) <= body.string.utf16.count { body.setSelectedRange(range) }
        avatar.update(
            name: message.author.name,
            avatarId: message.author.avatarId,
            picture: grouped && !isJoin ? nil : message.author.avatarPicture
        )
        let previousReactions = reactions
        reactions = (message.isDeleted || callLine != nil ? [] : message.reactions ?? []).map { reaction in
            let id = "reaction-\(message.id)-\(reaction.emoji)"
            let button = previousReactions.first { $0.accessibilityIdentifier() == id }
                ?? NativeButton("") { react?(message.id, reaction.emoji) }
            let selected = viewerID.map { reaction.authorIds.contains($0) } ?? false
            // Web's chip: the same Twemoji artwork as the hover bubble and
            // picker, then a bold count; terracotta when it includes you.
            let count = "\(reaction.authorIds.count)"
            let label = CustomEmojiRules.label(reaction.emoji, custom: reaction.custom)
            if CustomEmojiRules.isCustom(reaction.emoji) {
                // A space's custom emoji: its picture (`:name:` until it loads) before the count.
                let art = button.subviews.compactMap { $0 as? AppKitReactionEmoji }.first ?? { () -> AppKitReactionEmoji in
                    let art = AppKitReactionEmoji(side: CustomEmojiRules.chipSide, textSize: 11)
                    art.translatesAutoresizingMaskIntoConstraints = false
                    button.addSubview(art)
                    NSLayoutConstraint.activate([art.leadingAnchor.constraint(equalTo: button.leadingAnchor, constant: 8),
                                                 art.centerYAnchor.constraint(equalTo: button.centerYAnchor)])
                    return art
                }()
                art.show(reaction.emoji, custom: reaction.custom)
                button.image = nil
                button.contentInset(art.intrinsicContentSize.width + 8, trailing: 0)
                art.changed = { [weak self, weak button, weak art] in
                    guard let button, let art else { return }
                    button.contentInset(art.intrinsicContentSize.width + 8, trailing: 0)
                    self?.needsLayout = true; self?.heightChanged?()
                }
            } else if let art = NativePresentation.emojiImage(reaction.emoji) {
                button.image = NSImage(cgImage: art, size: NSSize(width: 18, height: 18))
                button.imagePosition = .imageLeading
                button.imageHugsTitle = true
            }
            let custom = CustomEmojiRules.isCustom(reaction.emoji)
            button.attributedTitle = NSAttributedString(string: button.image == nil && !custom ? "\(reaction.emoji) \(count)" : " \(count)", attributes: [
                .font: NativeStyle.font(12, bold: true),
                .foregroundColor: selected ? NativeStyle.accentBright : NativeStyle.muted,
            ])
            button.setAccessibilityLabel("\(label) \(count)")
            // Without Add reactions only your own chips stay clickable (to take them back).
            button.isEnabled = canInteract && (selected || canReact)
            button.setAccessibilityIdentifier(id)
            button.hoverChanged = { [weak self, weak button] entered in
                guard let self, let button, let message = self.message else { return }
                self.hoverReaction?(message, reaction.emoji, entered, button)
            }
            let showPeople = { [weak self, weak button] in
                guard let self, let button, let message = self.message else { return }
                self.messageAction?(message, .reactors(reaction.emoji), button)
            }
            button.menu = NavigationMenus.menu([NavigationMenuItem("Show who reacted", symbol: "person.2", action: showPeople)])
            button.setAccessibilityCustomActions([NSAccessibilityCustomAction(name: "Show who reacted") { showPeople(); return true }])
            button.state = selected ? .on : .off
            button.layer?.backgroundColor = (selected ? NativeStyle.accent.withAlphaComponent(0.16) : NativeStyle.surface).cgColor
            button.layer?.borderWidth = 1
            button.layer?.borderColor = (selected ? NativeStyle.accent : NativeStyle.border).cgColor
            return button
        }
        for button in previousReactions where !reactions.contains(where: { $0 === button }) { button.removeFromSuperview() }
        for button in reactions where button.superview == nil { addSubview(button) }
        needsLayout = true
    }

    private func underlineAuthor(_ on: Bool) {
        author.attributedStringValue = NSAttributedString(string: author.stringValue, attributes: [
            .font: author.font ?? NativeStyle.font(13, bold: true),
            .foregroundColor: author.textColor ?? NativeStyle.text,
            .underlineStyle: on ? NSUnderlineStyle.single.rawValue : 0,
        ])
    }

    private static func showsEdited(_ message: ChatMessage) -> Bool {
        !message.isDeleted && message.forward == nil && (message.revision ?? 1) > 1 && !message.content.text.isEmpty
    }

    /// Pending text uses the exact same 20pt pitch and formatting metrics as
    /// confirmed messages so server confirmation causes zero vertical shift.
    private func bodyText(_ pending: PendingMessage) -> NSAttributedString {
        let text = NSMutableAttributedString(attributedString: NativePresentation.messageText(pending.text, mentions: []))
        text.addAttribute(.foregroundColor, value: NativeStyle.muted, range: NSRange(location: 0, length: text.length))
        var styles: [(NSRange, NSParagraphStyle?)] = []
        text.enumerateAttribute(.paragraphStyle, in: NSRange(location: 0, length: text.length)) { value, range, _ in
            styles.append((range, value as? NSParagraphStyle))
        }
        for (range, style) in styles {
            let paragraph = (style?.mutableCopy() as? NSMutableParagraphStyle) ?? NSMutableParagraphStyle()
            paragraph.minimumLineHeight = 20; paragraph.maximumLineHeight = 20
            text.addAttribute(.paragraphStyle, value: paragraph, range: range)
        }
        return text
    }

    /// The message's text: spoilers the reader has not revealed stay hidden.
    private func bodyText(_ message: ChatMessage) -> NSAttributedString {
        if let callLine { return Self.callText(callLine, time: timestamp.stringValue) }
        let rawText = message.isDeleted ? MessageDeletion.placeholder : message.content.text
        let mentions = message.isDeleted ? [] : message.content.mentions
        let key = MessageBodyTextCache.shared.key(
            text: rawText,
            mentions: mentions,
            isDeleted: message.isDeleted,
            revealedSpoilers: revealedSpoilers
        )
        if let cached = MessageBodyTextCache.shared.object(forKey: key) {
            return cached
        }
        let text = NSMutableAttributedString(attributedString: NativePresentation.messageText(rawText, mentions: mentions))
        if message.isDeleted {
            text.addAttribute(.foregroundColor, value: NativeStyle.muted, range: NSRange(location: 0, length: text.length))
        } else {
            NativePresentation.concealSpoilers(text, revealed: revealedSpoilers)
        }
        // Emoji fallback fonts have larger metrics than Inrond. Use the same
        // 20-point pitch for measurement and TextKit drawing, not per-glyph height.
        // Quoted lines keep their indent.
        var styles: [(NSRange, NSParagraphStyle?)] = []
        text.enumerateAttribute(.paragraphStyle, in: NSRange(location: 0, length: text.length)) { value, range, _ in
            styles.append((range, value as? NSParagraphStyle))
        }
        for (range, style) in styles {
            let paragraph = (style?.mutableCopy() as? NSMutableParagraphStyle) ?? NSMutableParagraphStyle()
            paragraph.minimumLineHeight = 20; paragraph.maximumLineHeight = 20
            text.addAttribute(.paragraphStyle, value: paragraph, range: range)
        }
        let immutable = NSAttributedString(attributedString: text)
        MessageBodyTextCache.shared.setObject(immutable, forKey: key)
        return immutable
    }

    /// A call record's one line: the DM call button's phone, the author's
    /// name in the name style, the rest muted, then the time as in headers.
    private static func callText(_ line: CallRecord.Line, time: String) -> NSAttributedString {
        let paragraph = NSMutableParagraphStyle()
        paragraph.minimumLineHeight = 20; paragraph.maximumLineHeight = 20
        let muted: [NSAttributedString.Key: Any] = [.font: NativeStyle.font(13), .foregroundColor: NativeStyle.muted]
        let text = NSMutableAttributedString()
        let tint = switch line.tone {
        case .live: NativeStyle.voiceSessionGreen
        case .neutral: NativeStyle.muted
        case .missed: NativeStyle.error
        }
        let configuration = NSImage.SymbolConfiguration(pointSize: 12, weight: .semibold)
            .applying(NSImage.SymbolConfiguration(paletteColors: [tint]))
        if let glyph = NSImage(systemSymbolName: "phone", accessibilityDescription: nil)?.withSymbolConfiguration(configuration) {
            let attachment = NSTextAttachment()
            attachment.image = glyph
            attachment.bounds = NSRect(x: 0, y: -2, width: glyph.size.width, height: glyph.size.height)
            text.append(NSAttributedString(attachment: attachment))
            text.append(NSAttributedString(string: "  ", attributes: muted))
        }
        text.append(NSAttributedString(string: line.lead, attributes: muted))
        text.append(NSAttributedString(string: line.name, attributes: [.font: NativeStyle.font(13, bold: true), .foregroundColor: NativeStyle.text]))
        text.append(NSAttributedString(string: line.trail, attributes: muted))
        if !time.isEmpty {
            text.append(NSAttributedString(string: "  \(time)", attributes: [.font: NativeStyle.font(10), .foregroundColor: NativeStyle.muted]))
        }
        text.addAttribute(.paragraphStyle, value: paragraph, range: NSRange(location: 0, length: text.length))
        return text
    }

    /// Shows the spoiler groups in place: the same glyphs, so the row keeps its height.
    private func revealSpoilers(_ groups: Set<Int>) {
        guard let message, !message.isDeleted, callLine == nil, !groups.isSubset(of: revealedSpoilers) else { return }
        revealedSpoilers.formUnion(groups)
        let range = body.selectedRange()
        body.textStorage?.setAttributedString(bodyText(message))
        body.configureMentions(message.content.mentions)
        if NSMaxRange(range) <= body.string.utf16.count { body.setSelectedRange(range) }
        NSAccessibility.post(element: body, notification: .valueChanged)
    }

    func configure(_ run: BlockedRun, day: String?, toggle: @escaping () -> Void) {
        toggleBlocked = toggle
        guard blockedRun != run || self.day.stringValue != (day ?? "") || pending != nil || isJoin else { return }
        leaveJoin()
        blockedRun = run; message = nil; callLine = nil; pending = nil; pendingAuthor = nil; pendingErrorText = nil
        setAccessibilityLabel(nil)
        grouped = true; continued = false; showsAdmin = false; showsGuest = false
        self.day.stringValue = day ?? ""; self.day.isHidden = day == nil
        self.day.setAccessibilityIdentifier("date-\(run.id)")
        unread.isHidden = true
        setAccessibilityIdentifier(run.id)
        setAccessibilityHelp(nil)
        body.isHidden = true; body.string = ""
        authorAction.isHidden = true; avatarAction.isHidden = true
        adminBadge.isHidden = true; guestBadge.isHidden = true
        avatar.update(name: "", avatarId: nil, picture: nil)
        controls.isHidden = true; editedButton?.isHidden = true
        hovered = false; menuOpen = false; actionActive = false; activeMenu = nil
        controls.setMenuOpen(false); controls.setReactionPickerOpen(false)
        reactionFailure.isHidden = true; retryReactionButton?.isHidden = true; dismissReactionButton?.isHidden = true
        pinnedByButton?.isHidden = true; pinFailure.isHidden = true; retryPinButton?.isHidden = true; dismissPinButton?.isHidden = true
        pendingFailure.isHidden = true; retrySendButton?.isHidden = true; editPendingButton?.isHidden = true; dismissPendingButton?.isHidden = true
        reactions.forEach { $0.removeFromSuperview() }; reactions = []
        clearCodeCopyButtons()
        attachments?.removeFromSuperview(); attachments = nil; attachmentHeight = 0
        quote?.removeFromSuperview(); quote = nil; quoteHeight = 0
        threadButton?.isHidden = true
        let blockedToggle = ensureBlockedToggle()
        blockedToggle.isHidden = false
        blockedToggle.title = "\(run.label) — \(run.revealed ? "Hide" : "Show")"
        blockedToggle.setAccessibilityLabel("\(run.revealed ? "Hide" : "Show") \(run.label)")
        CATransaction.begin(); CATransaction.setDisableActions(true)
        layer?.backgroundColor = run.revealed ? NativeStyle.surface.cgColor : NSColor.clear.cgColor
        blockedBar.isHidden = !run.revealed
        mentionTint.isHidden = true; hoverTint.isHidden = true; mentionBar.isHidden = true
        CATransaction.commit()
        needsLayout = true
    }

    /// Back from a join line to an ordinary row: the next configure fills it in.
    private func leaveJoin() {
        guard isJoin else { return }
        isJoin = false; joinInPins = false; joinIcon.isHidden = true
        body.linkTextAttributes = [.foregroundColor: NativeStyle.link, .cursor: NSCursor.pointingHand]
        body.setAccessibilityCustomActions([])
    }

    /// The newcomer's name is a link the text view opens as their profile card;
    /// it keeps the text colour, emphasized, rather than link blue.
    private static var joinLinkAttributes: [NSAttributedString.Key: Any] {
        [.foregroundColor: NativeStyle.text, .cursor: NSCursor.pointingHand]
    }
    /// The newcomer's picture sits in the avatar column; the user-plus starts
    /// where message text does (after the picture when compact), the sentence
    /// 8 after it.
    private var joinIconX: CGFloat { compact ? 64 : textInset }
    private var joinTextX: CGFloat { joinIconX + 18 + 8 }
    private var joinTextWidth: CGFloat { max(40, layoutWidth - joinTextX - 20) }

    private func joinText(_ message: ChatMessage, includingDate: Bool) -> NSAttributedString {
        let text = NSMutableAttributedString()
        var nameAttributes: [NSAttributedString.Key: Any] = [
            .font: NativeStyle.font(13, bold: true), .foregroundColor: NativeStyle.text,
        ]
        if !message.author.isGuest {
            nameAttributes[.link] = MessageTextView.joinLink(0)
        }
        text.append(NSAttributedString(string: message.author.name, attributes: nameAttributes))
        text.append(NSAttributedString(string: JoinRuns.suffix, attributes: [.font: NativeStyle.font(13), .foregroundColor: NativeStyle.muted]))
        text.append(NSAttributedString(string: "  " + NativePresentation.time(message.createdAt, includingDate: includingDate),
                                       attributes: [.font: NativeStyle.font(10), .foregroundColor: NativeStyle.muted]))
        return text
    }

    func measuredHeight(width: CGFloat) -> CGFloat {
        layoutWidth = width
        if blockedRun != nil { return dayHeight + 48 }
        let textWidth = isJoin ? joinTextWidth : max(40, width - textInset - 20)
        attachmentHeight = attachments?.height(for: textWidth) ?? 0
        quoteHeight = quote?.height(for: max(40, width - 40)) ?? 0
        let textHeight: CGFloat
        if body.string.isEmpty && attachments != nil {
            textHeight = 0
        } else {
            let measured: CGFloat
            if let layoutManager = body.layoutManager, let container = body.textContainer {
                container.containerSize = NSSize(width: textWidth, height: .greatestFiniteMagnitude)
                layoutManager.ensureLayout(for: container)
                measured = ceil(layoutManager.usedRect(for: container).height)
            } else {
                measured = NativePresentation.textHeight(body.attributedString(), width: textWidth)
            }
            textHeight = max(isJoin ? 36 : 20, measured) + (!isJoin && editedFrame(width: textWidth)?.ownLine == true ? 18 : 0)
        }
        let avatarMinHeight = grouped ? 0 : topInset + pinHeight + quoteHeight + 4 + 36 + bottomPadding
        let height = max(avatarMinHeight, textTop + textHeight + attachmentHeight + reactionHeight + failureHeight + threadHeight + bottomPadding)
        guard pending == nil, callLine == nil else { return height }
        let controlsWidth = min(controls.preferredWidth, max(30, width - 30))
        // The hover bar stays inside the highlight. A one-row bar already fits
        // every row (a one-line grouped row is exactly its 26 points); only a
        // wrapped bar grows the row, so it can't steal the next row's hit area.
        return max(height, controlsTop + controls.height(for: controlsWidth))
    }

    private var reactionFrames: [NSRect] {
        let available = max(40, layoutWidth - textInset - 20)
        var x: CGFloat = 0, y: CGFloat = 0
        return reactions.map { reaction in
            let width = min(available, max(54, reaction.intrinsicContentSize.width + 12))
            if x > 0, x + width > available { x = 0; y += 32 }
            defer { x += width + 6 }
            return NSRect(x: x, y: y, width: width, height: 28)
        }
    }
    private var reactionHeight: CGFloat { reactionFrames.last.map { $0.maxY + 4 } ?? 0 }

    override func layout() {
        super.layout()
        let dayInset = dayHeight, inset = dividerHeight, contentInset = topInset
        let dayWidth = min(ceil(day.cell?.cellSize.width ?? 0), max(0, bounds.width - 36))
        day.frame = NSRect(x: (bounds.width - dayWidth) / 2, y: 8, width: dayWidth, height: max(0, dayInset - 16))
        let unreadWidth = min(ceil(unread.cell?.cellSize.width ?? 0), max(0, bounds.width - 32))
        unread.frame = NSRect(x: (bounds.width - unreadWidth) / 2, y: dayInset + 8, width: unreadWidth, height: max(0, inset - dayInset - 16))
        CATransaction.begin(); CATransaction.setDisableActions(true)
        dayLeading.isHidden = day.isHidden; dayTrailing.isHidden = day.isHidden
        dayLeading.frame = NSRect(x: 18, y: floor(dayInset / 2), width: max(0, day.frame.minX - 28), height: 1)
        dayTrailing.frame = NSRect(x: day.frame.maxX + 10, y: floor(dayInset / 2), width: max(0, bounds.width - day.frame.maxX - 28), height: 1)
        unreadLeading.isHidden = unread.isHidden; unreadTrailing.isHidden = unread.isHidden
        let unreadLine = dayInset + floor((inset - dayInset) / 2)
        unreadLeading.frame = NSRect(x: 16, y: unreadLine, width: max(0, unread.frame.minX - 24), height: 1)
        unreadTrailing.frame = NSRect(x: unread.frame.maxX + 8, y: unreadLine, width: max(0, bounds.width - unread.frame.maxX - 24), height: 1)
        // Date dividers and inter-group gaps remain neutral when hovered or tinted.
        let messageRect = messageBounds
        mentionTint.frame = messageRect
        jumpTint.frame = messageRect
        hoverTint.frame = messageRect
        mentionBar.frame = NSRect(x: 0, y: messageRect.minY, width: 3, height: messageRect.height)
        jumpBar.frame = mentionBar.frame
        blockedBar.frame = NSRect(x: 0, y: messageRect.minY, width: 2, height: messageRect.height)
        CATransaction.commit()
        if trackingRect != messageRect { updateTrackingAreas() }
        avatar.isHidden = grouped && !isJoin; author.isHidden = grouped; timestamp.isHidden = grouped
        adminBadge.isHidden = grouped || !showsAdmin
        guestBadge.isHidden = grouped || !showsGuest
        if blockedRun != nil {
            // The label stays 18 points in, padded 10 inside its hover wash.
            blockedToggleButton?.frame = NSRect(x: 8, y: inset + 4, width: bounds.width - 26, height: 36)
            return
        }
        let textWidth = max(40, bounds.width - textInset - 20)
        // "Pinned by" and the reply count keep their text on the message's
        // edge; their hover washes fit the text and pad it 6 points each side.
        if let pinnedByButton, !pinnedByButton.isHidden {
            pinnedByButton.frame = NSRect(x: textInset - 6, y: contentInset, width: min(textWidth + 6, ceil(pinnedByButton.cell?.cellSize.width ?? 0)), height: pinHeight)
        }
        quote?.frame = NSRect(x: 20, y: contentInset + pinHeight, width: max(40, bounds.width - 40), height: quoteHeight)
        let messageTop = contentInset + pinHeight + quoteHeight
        avatar.frame = NSRect(x: 20, y: messageTop + 4, width: 36, height: 36)
        // Intrinsic size describes the alignment rect, excluding NSTextField's
        // cell insets. Manual frames need cellSize or even short names truncate.
        // Badges and time stay beside the name at every width, as on web and
        // the desktop clients; a long name gives way and ends in "…".
        let timeWidth = timestamp.stringValue.isEmpty ? 0
            : min(ceil(timestamp.cell?.cellSize.width ?? timestamp.intrinsicContentSize.width), max(0, bounds.width - 95))
        let adminWidth: CGFloat = adminBadge.isHidden ? 0 : adminBadge.preferredWidth + 6
        let guestWidth: CGFloat = guestBadge.isHidden ? 0 : guestBadge.preferredWidth + 6
        let trailingWidth = adminWidth + guestWidth + (timeWidth > 0 ? timeWidth + 7 : 0)
        let authorWidth = min(ceil(author.cell?.cellSize.width ?? author.intrinsicContentSize.width), max(0, bounds.width - 88 - trailingWidth))
        // A label's cell draws its text 2 points in; the body has no inset.
        // Start the name 2 points early so it lines up with the message.
        author.frame = NSRect(x: 66, y: messageTop + 4, width: authorWidth, height: 20)
        // Badges, time and the name's hover wash share the name's cap midline.
        var headerX = author.frame.maxX
        if !adminBadge.isHidden {
            adminBadge.frame = NSRect(x: headerX + 6, y: messageTop + 4, width: adminBadge.preferredWidth, height: 15)
            headerX = adminBadge.frame.maxX
        }
        if !guestBadge.isHidden {
            guestBadge.frame = NSRect(x: headerX + 6, y: messageTop + 4, width: guestBadge.preferredWidth, height: 15)
            headerX = guestBadge.frame.maxX
        }
        timestamp.frame = NSRect(x: headerX + 7, y: messageTop + 6, width: timeWidth, height: 17)
        // The hover wash and focus ring get room around the name, which
        // otherwise touches their left edge. The label draws its text high in
        // its frame (room for descenders), so the wash rises 2 points to pad
        // the name evenly above and below.
        authorAction.frame = author.frame.insetBy(dx: -4, dy: -1).offsetBy(dx: 0, dy: -2)
        avatarAction.frame = avatar.frame
        let controlsWidth = min(controls.preferredWidth, max(30, bounds.width - 30))
        controls.frame = NSRect(x: max(0, bounds.width - controlsWidth - 15), y: controlsTop,
            width: controlsWidth, height: controls.height(for: controlsWidth))
        let rFrames = reactionFrames
        let rHeight = rFrames.last.map { $0.maxY + 4 } ?? 0
        let footer = attachmentHeight + rHeight + failureHeight + threadHeight
        let top = textTop
        if isJoin {
            let lineWidth = max(40, bounds.width - joinTextX - 20)
            let bodyHeight = max(36, bounds.height - top - footer - bottomPadding)
            let lineHeight = ceil(body.layoutManager?.defaultLineHeight(for: NativeStyle.font(13, bold: true)) ?? 20)
            let textOffset = max(0, floor((36 - lineHeight) / 2))
            body.frame = NSRect(x: joinTextX, y: top + textOffset, width: lineWidth, height: max(0, bodyHeight - textOffset))
            let center = top + max(36, lineHeight) / 2
            joinIcon.frame = NSRect(x: joinIconX, y: center - 9, width: 18, height: 18)
            avatar.frame = NSRect(x: 20, y: center - 18, width: 36, height: 36)
            avatarAction.frame = avatar.frame
        } else {
            // The lift moves only the text up; the body still ends where it
            // did, so attachments, reactions and the row height stay put.
            let lift = groupedLineLift
            body.frame = NSRect(x: textInset, y: top - lift, width: textWidth,
                                height: max(0, bounds.height - top - footer - bottomPadding) + lift)
        }
        if let editedButton, !editedButton.isHidden {
            editedButton.frame = editedFrame(width: textWidth).map { $0.frame.offsetBy(dx: body.frame.minX, dy: body.frame.minY) } ?? .zero
        }
        layoutCodeCopyButtons()
        attachments?.frame = NSRect(x: textInset, y: body.frame.maxY, width: textWidth, height: attachmentHeight)
        let reactionsY = bounds.height - failureHeight - threadHeight - rHeight - bottomPadding + 4
        for (reaction, frame) in zip(reactions, rFrames) {
            reaction.frame = frame.offsetBy(dx: textInset, dy: reactionsY)
            // Web's reaction chip is a pill.
            reaction.layer?.cornerRadius = frame.height / 2
        }
        if let threadButton, !threadButton.isHidden {
            threadButton.frame = NSRect(x: textInset - 6, y: bounds.height - threadHeight - bottomPadding + 4,
                                        width: min(textWidth + 6, ceil(threadButton.cell?.cellSize.width ?? 0)), height: 28)
        }
        reactionFailure.frame = NSRect(x: textInset, y: bounds.height - failureHeight - threadHeight - bottomPadding + 4, width: textWidth, height: 30)
        if let retryReactionButton, let dismissReactionButton, !reactionFailure.isHidden {
            retryReactionButton.frame = NSRect(x: textInset, y: reactionFailure.frame.maxY + 4, width: 58, height: 24)
            dismissReactionButton.frame = NSRect(x: stackedRecovery ? textInset : textInset + 64, y: retryReactionButton.frame.minY + (stackedRecovery ? 28 : 0), width: 68, height: 24)
        }
        pinFailure.frame = NSRect(x: textInset, y: reactionFailure.frame.minY + reactionFailureHeight, width: textWidth, height: 30)
        if let retryPinButton, let dismissPinButton, !pinFailure.isHidden {
            retryPinButton.frame = NSRect(x: textInset, y: pinFailure.frame.maxY + 4, width: 58, height: 24)
            dismissPinButton.frame = NSRect(x: stackedRecovery ? textInset : textInset + 64, y: retryPinButton.frame.minY + (stackedRecovery ? 28 : 0), width: 68, height: 24)
        }
        pendingFailure.frame = NSRect(x: textInset, y: pinFailure.frame.minY + pinFailureHeight, width: textWidth, height: 30)
        if let retrySendButton, let editPendingButton, let dismissPendingButton, !pendingFailure.isHidden {
            let retryWidth = max(58, ceil(retrySendButton.cell?.cellSize.width ?? 76) + 12)
            retrySendButton.frame = NSRect(x: textInset, y: pendingFailure.frame.maxY + 4, width: retryWidth, height: 24)
            let editOriginX = retrySendButton.isHidden ? textInset : (stackedRecovery ? textInset : retrySendButton.frame.maxX + 6)
            let editOriginY = retrySendButton.isHidden ? pendingFailure.frame.maxY + 4 : retrySendButton.frame.minY + (stackedRecovery ? 28 : 0)
            editPendingButton.frame = NSRect(x: editOriginX, y: editOriginY, width: 54, height: 24)
            let dismissOriginX = editPendingButton.isHidden ? textInset : (stackedRecovery ? textInset : editPendingButton.frame.maxX + 6)
            let dismissOriginY = editPendingButton.isHidden ? editOriginY : editPendingButton.frame.minY + (stackedRecovery ? 28 : 0)
            dismissPendingButton.frame = NSRect(x: dismissOriginX, y: dismissOriginY, width: 68, height: 24)
        }
    }

    /// The (edited) button follows the last word as on web, in body
    /// coordinates, or starts its own line when the last line is full.
    private func clearCodeCopyButtons() {
        for entry in codeCopyButtons { entry.button.removeFromSuperview() }
        codeCopyButtons = []
    }

    private func syncCodeCopyButtons(_ text: String) {
        let blocks = text.contains("```") ? MessageFormatting.codeBlocks(text) : []
        var items: [(Int, String)] = []
        for (index, block) in blocks.enumerated() {
            if case let .code(codeText, _, _) = block {
                items.append((index + 1, codeText))
            }
        }
        if codeCopyButtons.count == items.count
            && zip(codeCopyButtons, items).allSatisfy({ $0.0.blockIndex == $0.1.0 && $0.0.code == $0.1.1 }) {
            return
        }
        clearCodeCopyButtons()
        for (blockID, codeText) in items {
            weak var buttonRef: NativeButton?
            let button = NativeButton("Copy") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(codeText, forType: .string)
                guard let btn = buttonRef else { return }
                btn.title = "Copied"
                Task { @MainActor [weak btn] in
                    try? await Task.sleep(for: .seconds(1.5))
                    btn?.title = "Copy"
                }
            }
            buttonRef = button
            button.font = NativeStyle.font(11, bold: true)
            button.contentTintColor = NativeStyle.muted
            button.layer?.backgroundColor = NativeStyle.surface.cgColor
            button.layer?.borderWidth = 1
            button.layer?.borderColor = NativeStyle.border.cgColor
            button.layer?.cornerRadius = CaperTheme.Radius.small
            button.setAccessibilityLabel("Copy code")
            button.setAccessibilityIdentifier("code-copy-\(blockID)")
            addSubview(button, positioned: .below, relativeTo: controls)
            codeCopyButtons.append((blockID, codeText, button))
        }
    }

    private func layoutCodeCopyButtons() {
        guard !codeCopyButtons.isEmpty, let layoutManager = body.layoutManager, let storage = body.textStorage else { return }
        var rects: [Int: CGRect] = [:]
        storage.enumerateAttribute(.codeBlockFill, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
            guard let blockID = value as? Int else { return }
            let glyphs = layoutManager.glyphRange(forCharacterRange: range, actualCharacterRange: nil)
            guard glyphs.length > 0 else { return }
            var union: CGRect?
            layoutManager.enumerateLineFragments(forGlyphRange: glyphs) { line, _, container, _, _ in
                let full = CGRect(
                    x: line.minX + container.lineFragmentPadding,
                    y: line.minY,
                    width: max(line.width - container.lineFragmentPadding * 2, 0),
                    height: line.height
                )
                union = union.map { $0.union(full) } ?? full
            }
            if let rect = union { rects[blockID] = rect }
        }
        for entry in codeCopyButtons {
            guard let rect = rects[entry.blockIndex], rect.width > 64 else {
                entry.button.isHidden = true
                continue
            }
            entry.button.isHidden = false
            let w: CGFloat = 54, h: CGFloat = 20
            entry.button.frame = NSRect(
                x: body.frame.minX + rect.maxX - w - 6,
                y: body.frame.minY + rect.minY,
                width: w,
                height: h
            )
        }
    }

    private func editedFrame(width: CGFloat) -> (frame: NSRect, ownLine: Bool)? {
        guard let editedButton, !editedButton.isHidden, let layoutManager = body.layoutManager, layoutManager.numberOfGlyphs > 0 else { return nil }
        let size = NSSize(width: ceil(editedButton.cell?.cellSize.width ?? 44), height: 16)
        let last = layoutManager.extraLineFragmentTextContainer != nil ? layoutManager.extraLineFragmentUsedRect
            : layoutManager.lineFragmentUsedRect(forGlyphAt: layoutManager.numberOfGlyphs - 1, effectiveRange: nil)
        // Lowered 4 points so the 10-point label sits on the 14-point text's baseline.
        if last.maxX + 2 + size.width <= width { return (NSRect(origin: NSPoint(x: last.maxX + 2, y: last.minY + 4), size: size), false) }
        return (NSRect(origin: NSPoint(x: -2, y: last.maxY), size: size), true)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let rect = messageBounds
        trackingRect = rect
        let hasTopInset = topInset > 0
        // Moves too: the pointer can pass between this row and something
        // covering it (see `isFrontmost`) without leaving the tracking rect.
        let options: NSTrackingArea.Options = hasTopInset
            ? [.mouseEnteredAndExited, .mouseMoved, .activeInKeyWindow]
            : [.inVisibleRect, .mouseEnteredAndExited, .mouseMoved, .activeInKeyWindow]
        let tracking = NSTrackingArea(rect: hasTopInset ? rect : .zero, options: options, owner: self, userInfo: nil)
        self.tracking = tracking; addTrackingArea(tracking)
    }
    override func mouseEntered(with event: NSEvent) {
        if let hoverChanged { hoverChanged() } else { refreshHover() }
    }
    override func mouseMoved(with event: NSEvent) {
        if let hoverChanged { hoverChanged() } else { refreshHover() }
    }
    override func mouseExited(with event: NSEvent) {
        if let window, window.isKeyWindow {
            if let hoverChanged { hoverChanged() } else { refreshHover() }
        } else {
            clearHover()
        }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil {
            jumpFade?.cancel(); jumpFade = nil
            hovered = false; menuOpen = false; actionActive = false; activeMenu = nil
            controls.setMenuOpen(false); controls.setReactionPickerOpen(false)
            updateControlsVisibility()
        }
    }
    /// The message a link, quote or search opened: a selection, as on web —
    /// a 12% accent wash and 3pt edge under its date divider, never an outline.
    /// It holds a second, then crossfades back to the row's own look over four
    /// (`JumpHighlight`). Nil clears it from a reused row.
    func markJumpTarget(since start: Date?) {
        jumpStart = start
        if start == nil { jumpFade?.cancel(); jumpFade = nil }
        paintJump()
    }
    @discardableResult private func paintJump() -> Float {
        let strength = Float(jumpStart.map { JumpHighlight.strength(since: $0) } ?? 0)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        jumpTint.opacity = strength; jumpBar.opacity = strength; mentionTint.opacity = 1 - strength
        CATransaction.commit()
        if strength > 0 {
            if jumpFade == nil {
                jumpFade = Task { [weak self] in
                    while !Task.isCancelled {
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
    func clearHover() {
        guard hovered else { return }
        hovered = false; updateControlsVisibility()
    }
    func setHovered(_ value: Bool) {
        guard hovered != value else { return }
        hovered = value; updateControlsVisibility()
    }
    func canHover(atWindowPoint windowPoint: NSPoint) -> Bool {
        guard message != nil, callLine == nil else { return false }
        let point = convert(windowPoint, from: nil)
        return messageBounds.intersection(visibleRect).contains(point)
            || (hovered && !controls.isHidden && controls.frame.contains(point))
    }
    func setActionActive(_ active: Bool) {
        guard actionActive != active else { return }
        actionActive = active
        controls.setReactionPickerOpen(active)
        updateControlsVisibility()
    }
    /// Keeps the row highlighted while a context or options menu is open over it.
    private func trackMenu(_ menu: CaperMenu) {
        activeMenu = menu
        menuOpen = true
        controls.setMenuOpen(true)
        updateControlsVisibility()
        let previous = menu.onClose
        menu.onClose = { [weak self, weak menu] in
            previous?()
            guard let self else { return }
            if self.activeMenu === menu || self.activeMenu == nil {
                self.activeMenu = nil
                self.menuOpen = false
                self.controls.setMenuOpen(false)
                self.updateControlsVisibility()
                if let menuClosed = self.menuClosed { menuClosed() } else { self.refreshHover() }
            }
        }
    }
    /// AppKit sends no mouseExited when scrolling moves a row out from under a
    /// still pointer, so its scroll view re-reads the pointer after each move.
    func refreshHover(windowIsFrontmost: Bool? = nil) {
        guard let window, window.isKeyWindow else { return }
        guard message != nil, callLine == nil else { clearHover(); return }
        // A row's visibleRect can be the whole visible history (views need
        // not clip to their bounds), so keep to the message area itself.
        let location = window.mouseLocationOutsideOfEventStream
        let point = convert(location, from: nil)
        let inside = (messageBounds.intersection(visibleRect).contains(point)
            || (hovered && !controls.isHidden && controls.frame.contains(point)))
            && isFrontmost(at: location, in: window, windowIsFrontmost: windowIsFrontmost)
        guard inside != hovered else { return }
        hovered = inside; updateControlsVisibility()
    }
    /// Tracking areas ignore whatever covers the row: a popover such as the
    /// GIF picker (its own window), the formatting bar, the composer's
    /// backdrop. As web's :hover, the row counts only where a click would reach it.
    private func isFrontmost(at location: NSPoint, in window: NSWindow, windowIsFrontmost: Bool? = nil) -> Bool {
        let isTopWindow = windowIsFrontmost
            ?? (NSWindow.windowNumber(at: NSEvent.mouseLocation, belowWindowWithWindowNumber: 0) == window.windowNumber)
        return isTopWindow && window.contentView?.hitTest(location)?.isDescendant(of: self) == true
    }
    /// Exposed for view tests; true when hover, focus, menu or reaction picker marks this row.
    var isRowHighlighted: Bool { message != nil && (hovered || controls.hasFocus || menuOpen || actionActive) }
    private func updateControlsVisibility() {
        let lit = isRowHighlighted
        if lit, controls.alphaValue == 0 { controls.refreshQuick() }
        controls.alphaValue = lit ? 1 : 0
        CATransaction.begin(); CATransaction.setDisableActions(true)
        hoverTint.isHidden = !lit
        CATransaction.commit()
    }
    override func rightMouseDown(with event: NSEvent) {
        guard let message, callLine == nil, let menu = messageMenu?(message, self) else { super.rightMouseDown(with: event); return }
        if let shown = CaperMenu.show(menu, at: convert(event.locationInWindow, from: nil), in: self) {
            trackMenu(shown)
        }
    }
}

/// TextKit still owns selection, including drags starting on a mention. Only a
/// single stationary click on an actual resolved-person glyph opens a card.
@MainActor final class MessageTextView: NSTextView {
    var openMention: ((MessageMention, NSView, NSRect) -> Void)?
    /// A Caper message link opens its message in the app; false: not one.
    var openMessageLink: ((URL) -> Bool)?
    var messageMenu: (() -> NSMenu?)?
    var menuOpened: ((CaperMenu) -> Void)?
    var typeToCompose: ((NSEvent) -> Bool)?
    /// Reveals hidden spoiler groups (a click, or VoiceOver's "Spoiler, reveal").
    var revealSpoilers: ((Set<Int>) -> Void)?
    /// A name on a "joined the space" line: its index among the line's named people.
    var openJoinPerson: ((Int) -> Void)?
    static let joinScheme = "caper-join"
    static func joinLink(_ index: Int) -> URL { URL(string: "\(joinScheme):\(index)")! }
    private var people: [String: MessageMention] = [:]
    private var hasHiddenSpoilers = false

    // Read-only message bodies are drag sources, never destinations. Let the
    // conversation receive files even when a drag also offers plain text.
    override var acceptableDragTypes: [NSPasteboard.PasteboardType] { [] }

    override func rightMouseDown(with event: NSEvent) {
        guard let actions = messageMenu?() else { super.rightMouseDown(with: event); return }
        // Copy for a selection comes first, then the message menu (its own
        // Copy text, links and actions), all in one Caper menu.
        var items: [CaperMenuItem] = []
        let selected = selectedRanges.map(\.rangeValue).filter { $0.length > 0 }
            .map { (string as NSString).substring(with: $0) }.joined(separator: "\n")
        if !selected.isEmpty {
            items += [.action("Copy", symbol: "doc.on.doc") {
                NSPasteboard.general.clearContents(); NSPasteboard.general.setString(selected, forType: .string)
            }, .separator]
        }
        if let shown = CaperMenu.show(items + CaperMenuItem.items(from: actions), at: convert(event.locationInWindow, from: nil), in: self) {
            menuOpened?(shown)
        }
    }

    func configureMentions(_ mentions: [MessageMention]) {
        let hadCustomCursors = !people.isEmpty || hasHiddenSpoilers
        people.removeAll()
        var actions: [NSAccessibilityCustomAction] = []
        let text = attributedString()
        text.enumerateAttribute(NativePresentation.mentionAttribute, in: NSRange(location: 0, length: text.length)) { value, _, _ in
            guard let id = value as? String, !id.isEmpty, self.people[id] == nil,
                  let mention = mentions.first(where: { if case let .user(personID, _) = $0 { return personID == id }; return false }),
                  case let .user(_, username) = mention else { return }
            self.people[id] = mention
            actions.append(NSAccessibilityCustomAction(name: "Open profile for @\(username)") { [weak self] in
                guard let self, let openMention = self.openMention else { return false }
                openMention(mention, self, self.bounds)
                return true
            })
        }
        var hasLinks = false
        text.enumerateAttribute(.link, in: NSRange(location: 0, length: text.length)) { value, _, stop in
            if value != nil {
                hasLinks = true
                stop.pointee = true
            }
        }
        if hasHoverableLinks != hasLinks {
            hasHoverableLinks = hasLinks
            syncLinkHoverArea()
        }
        if !hasLinks { setHoveredLink(nil) }
        let hidden = NativePresentation.hiddenSpoilers(in: text)
        hasHiddenSpoilers = !hidden.isEmpty
        if !hidden.isEmpty {
            actions.insert(NSAccessibilityCustomAction(name: "Spoiler, reveal") { [weak self] in
                guard let self, let reveal = self.revealSpoilers else { return false }
                reveal(hidden)
                return true
            }, at: 0)
        }
        setAccessibilityCustomActions(actions)
        let hasCustomCursors = !people.isEmpty || hasHiddenSpoilers
        if hadCustomCursors || hasCustomCursors {
            window?.invalidateCursorRects(for: self)
        }
    }

    /// VoiceOver reads "Spoiler" in place of each hidden spoiler.
    override func accessibilityValue() -> String? {
        guard let text = textStorage, !NativePresentation.hiddenSpoilers(in: text).isEmpty else { return super.accessibilityValue() }
        return NativePresentation.spokenText(text)
    }

    /// A printable key on selected message text types into the composer;
    /// ⌘/⌃ shortcuts and navigation keys stay with the selection.
    override func keyDown(with event: NSEvent) {
        if Self.composes(event), typeToCompose?(event) == true { return }
        super.keyDown(with: event)
    }
    /// Read-only text otherwise drops focus on Tab; move on as the composer does.
    override func insertTab(_ sender: Any?) { KeyboardTabOrder.step(in: window, forward: true, from: self) }
    override func insertBacktab(_ sender: Any?) { KeyboardTabOrder.step(in: window, forward: false, from: self) }

    static func composes(_ event: NSEvent) -> Bool {
        guard event.modifierFlags.intersection([.command, .control, .function]).isEmpty,
              let characters = event.characters, !characters.isEmpty else { return false }
        // Control characters (Escape, Tab, Return, Delete) and the private-use
        // function-key range (arrows, Page Up) are not text.
        return characters.unicodeScalars.allSatisfy { !CharacterSet.controlCharacters.contains($0) && !(0xF700...0xF8FF).contains($0.value) }
    }

    override func clicked(onLink link: Any, at charIndex: Int) {
        let url = (link as? URL) ?? (link as? String).flatMap(URL.init(string:))
        if let url, url.scheme == Self.joinScheme {
            if let index = URLComponents(url: url, resolvingAgainstBaseURL: false).flatMap({ Int($0.path) }) { openJoinPerson?(index) }
            return
        }
        if let url, openMessageLink?(url) == true { return }
        super.clicked(onLink: link, at: charIndex)
    }

    override func mouseDown(with event: NSEvent) {
        let start = convert(event.locationInWindow, from: nil)
        // A click on a hidden spoiler reveals its whole group, and nothing else.
        if event.clickCount == 1, let group = hiddenSpoiler(at: start) { revealSpoilers?([group]); return }
        let hit = person(at: start)
        super.mouseDown(with: event)
        guard event.clickCount == 1, selectedRange().length == 0, let hit, let window else { return }
        let end = convert(window.mouseLocationOutsideOfEventStream, from: nil)
        guard hypot(end.x - start.x, end.y - start.y) < 3 else { return }
        openMention?(hit.0, self, hit.1)
    }

    // A link under the pointer takes the theme's hover colour, as on web.
    private var linkHoverArea: NSTrackingArea?
    private var hasHoverableLinks = false
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        syncLinkHoverArea()
    }
    private func syncLinkHoverArea() {
        if hasHoverableLinks {
            if linkHoverArea == nil {
                let area = NSTrackingArea(rect: .zero, options: [.inVisibleRect, .mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow], owner: self)
                addTrackingArea(area); linkHoverArea = area
            }
        } else if let linkHoverArea {
            removeTrackingArea(linkHoverArea)
            self.linkHoverArea = nil
        }
    }
    override func mouseMoved(with event: NSEvent) {
        super.mouseMoved(with: event)
        guard hasHoverableLinks else { return }
        let link = caperLink(at: convert(event.locationInWindow, from: nil))
        // "Joined the space" names are links styled as names, not web links.
        let url = (link?.value as? URL) ?? (link?.value as? String).flatMap(URL.init(string:))
        setHoveredLink(url?.scheme == Self.joinScheme ? nil : link?.range)
    }
    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        setHoveredLink(nil)
    }

    private func person(at point: NSPoint) -> (MessageMention, NSRect)? {
        guard let layoutManager, let textContainer, !string.isEmpty else { return nil }
        let origin = textContainerOrigin
        let local = NSPoint(x: point.x - origin.x, y: point.y - origin.y)
        let glyph = layoutManager.glyphIndex(for: local, in: textContainer)
        guard glyph < layoutManager.numberOfGlyphs else { return nil }
        let rect = layoutManager.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: textContainer)
        guard rect.contains(local) else { return nil }
        let index = layoutManager.characterIndexForGlyph(at: glyph)
        guard let id = textStorage?.attribute(NativePresentation.mentionAttribute, at: index, effectiveRange: nil) as? String,
              let mention = people[id] else { return nil }
        return (mention, rect.offsetBy(dx: origin.x, dy: origin.y))
    }

    private func hiddenSpoiler(at point: NSPoint) -> Int? {
        guard let layoutManager, let textContainer, !string.isEmpty else { return nil }
        let origin = textContainerOrigin
        let local = NSPoint(x: point.x - origin.x, y: point.y - origin.y)
        let glyph = layoutManager.glyphIndex(for: local, in: textContainer)
        guard glyph < layoutManager.numberOfGlyphs,
              layoutManager.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: textContainer).insetBy(dx: -2, dy: -1).contains(local) else { return nil }
        return textStorage?.attribute(NativePresentation.hiddenSpoilerAttribute, at: layoutManager.characterIndexForGlyph(at: glyph), effectiveRange: nil) as? Int
    }

    override func resetCursorRects() {
        super.resetCursorRects()
        guard hasHiddenSpoilers || !people.isEmpty, let layoutManager, let textContainer else { return }
        attributedString().enumerateAttribute(NativePresentation.hiddenSpoilerAttribute, in: NSRange(location: 0, length: string.utf16.count)) { value, range, _ in
            guard value != nil else { return }
            let glyphs = layoutManager.glyphRange(forCharacterRange: range, actualCharacterRange: nil)
            layoutManager.enumerateEnclosingRects(forGlyphRange: glyphs, withinSelectedGlyphRange: NSRange(location: NSNotFound, length: 0), in: textContainer) { rect, _ in
                self.addCursorRect(rect.offsetBy(dx: self.textContainerOrigin.x, dy: self.textContainerOrigin.y), cursor: .pointingHand)
            }
        }
        attributedString().enumerateAttribute(NativePresentation.mentionAttribute, in: NSRange(location: 0, length: string.utf16.count)) { value, range, _ in
            guard let id = value as? String, self.people[id] != nil else { return }
            let glyphs = layoutManager.glyphRange(forCharacterRange: range, actualCharacterRange: nil)
            layoutManager.enumerateEnclosingRects(forGlyphRange: glyphs, withinSelectedGlyphRange: NSRange(location: NSNotFound, length: 0), in: textContainer) { rect, _ in
                self.addCursorRect(rect.offsetBy(dx: self.textContainerOrigin.x, dy: self.textContainerOrigin.y), cursor: .pointingHand)
            }
        }
    }
}

/// Native controls remain in the keyboard/AX order when the pointer leaves.
/// Only their visual shell fades; no hover event rebuilds the row or its text.
@MainActor private final class MessageActionBar: NativeView {
    var action: ((MessageAction, NSView) -> Void)?
    var hoverThread: (() -> Void)?
    var messageMenu: ((NSView) -> NSMenu?)?
    var menuOpened: ((CaperMenu) -> Void)?
    var focusChanged: (() -> Void)?
    private var menuOpen = false
    private var reactionPickerOpen = false
    private var quick: [NativeButton] = []
    /// The account's quick reactions the buttons show (`NativePresentation.quickReactions`).
    private var quickEmoji: [String] = []
    private lazy var thread: NativeButton = {
        let button = NativeButton.icon("Reply in thread", symbol: "bubble.left.and.bubble.right") { [weak self] in
            guard let self else { return }
            let action: MessageAction = self.configured?.message.isDeleted == true ? .openThread : .replyInThread
            self.action?(action, self.thread)
        }
        button.hoverChanged = { [weak self] entered in if entered { self?.hoverThread?() } }
        return button
    }()
    private lazy var add: NativeButton = NativeButton.icon("Add reaction", symbol: "face.smiling") { [weak self] in
        guard let self else { return }; self.action?(.addReaction, self.add)
    }
    private lazy var reply: NativeButton = NativeButton.icon("Reply", symbol: "arrowshape.turn.up.left") { [weak self] in
        guard let self else { return }; self.action?(.reply, self.reply)
    }
    private lazy var more: NativeButton = {
        let button = NativeButton.icon("Message options", symbol: "ellipsis") { [weak self] in self?.showMenu() }
        button.toolTip = "More"
        return button
    }()
    var hasFocus: Bool { subviews.contains { $0 === window?.firstResponder } }
    // 22-point buttons, 1 point apart, 1 point inside the 1-point border: one
    // row is 26 points, no taller than a one-line grouped row's highlight.
    // NSButton would add a bezel outset to its AX/hit region; NativeButton
    // reports its bounds instead, so the 1-point gap keeps neighbours' hit
    // regions apart, not only their artwork.
    private let buttonSize: CGFloat = 22
    private let buttonPitch: CGFloat = 23
    /// Border plus inner padding on every side.
    private let edge: CGFloat = 2
    var preferredWidth: CGFloat { CGFloat(subviews.filter { !$0.isHidden }.count - 1) * buttonPitch + buttonSize + edge * 2 }
    private func columns(for width: CGFloat) -> Int { max(1, Int((width - buttonSize - edge * 2) / buttonPitch) + 1) }
    func height(for width: CGFloat) -> CGFloat {
        let columns = columns(for: width), count = subviews.filter { !$0.isHidden }.count
        return CGFloat(max(0, (count - 1) / columns)) * buttonPitch + buttonSize + edge * 2
    }

    init() {
        super.init(NativeStyle.surface)
        layer?.cornerRadius = CaperTheme.Radius.control; layer?.borderWidth = 1; layer?.borderColor = NativeStyle.border.cgColor
        quick = (0..<3).map { index in
            NativeButton("") { [weak self] in
                guard let self, self.quickEmoji.indices.contains(index) else { return }
                self.action?(.reaction(self.quickEmoji[index]), self)
            }
        }
        showQuick(NativePresentation.quickReactions)
        // 13-point symbols draw about 15–16 points, sized for the 22-point buttons.
        let glyphSize = NSImage.SymbolConfiguration(pointSize: 13, weight: .regular)
        for button in [thread, add, reply, more] { button.image = button.image?.withSymbolConfiguration(glyphSize) }
        for button in quick + [thread, add, reply, more] {
            button.layer?.backgroundColor = NSColor.clear.cgColor
            // Concentric with the bar's control radius, 2 points in (as web).
            button.layer?.cornerRadius = CaperTheme.Radius.item
            button.focusChanged = { [weak self] _ in
                // AppKit changes firstResponder after resignFirstResponder returns.
                DispatchQueue.main.async { [weak self] in self?.focusChanged?() }
            }
            addSubview(button)
        }
        alphaValue = 0
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func applyTheme() {
        super.applyTheme()
        layer?.borderColor = NativeStyle.border.cgColor
        applyTriggerStates()
    }

    func setMenuOpen(_ open: Bool) {
        guard menuOpen != open else { return }
        menuOpen = open
        applyTriggerStates()
    }

    func setReactionPickerOpen(_ open: Bool) {
        guard reactionPickerOpen != open else { return }
        reactionPickerOpen = open
        applyTriggerStates()
    }

    private func applyTriggerStates() {
        for (button, active) in [(more, menuOpen), (add, reactionPickerOpen)] {
            button.layer?.backgroundColor = (active ? NativeStyle.accent.withAlphaComponent(0.16) : .clear).cgColor
            button.layer?.borderWidth = active ? 1 : 0
            button.layer?.borderColor = (active ? NativeStyle.accent : .clear).cgColor
            button.contentTintColor = active ? NativeStyle.text : NativeStyle.muted
        }
    }

    /// Dresses the quick-reaction buttons for `emoji` (the account's most used).
    private func showQuick(_ emoji: [String]) {
        quickEmoji = emoji
        for (emoji, button) in zip(emoji, quick) {
            let artwork = NativePresentation.emojiImage(emoji)
            button.title = artwork == nil ? emoji : ""
            button.image = artwork.map { NSImage(cgImage: $0, size: NSSize(width: 18, height: 18)) }
            button.imagePosition = artwork == nil ? .noImage : .imageOnly
            button.setAccessibilityLabel("React with \(emoji)"); button.toolTip = "React with \(emoji)"
        }
    }

    private var configured: (message: ChatMessage, canInteract: Bool, viewerID: String?, canReact: Bool, canReply: Bool, inThread: Bool)?

    /// As the bar appears: a newer quick-reaction list (never while it shows,
    /// so a button can't change under the pointer).
    func refreshQuick() {
        guard quickEmoji != NativePresentation.quickReactions, let configured else { return }
        showQuick(NativePresentation.quickReactions)
        configure(configured.message, canInteract: configured.canInteract, viewerID: configured.viewerID,
                  canReact: configured.canReact, canReply: configured.canReply, inThread: configured.inThread)
    }

    /// `canReact`/`canReply`: the channel's Add reactions and Send messages bits.
    func configure(_ message: ChatMessage, canInteract: Bool, viewerID: String?, canReact: Bool = true, canReply: Bool = true, inThread: Bool = false) {
        configured = (message, canInteract, viewerID, canReact, canReply, inThread)
        if alphaValue == 0, quickEmoji != NativePresentation.quickReactions { showQuick(NativePresentation.quickReactions) }
        for (emoji, button) in zip(quickEmoji, quick) {
            button.isHidden = !canInteract || !canReact || message.isDeleted
            button.isEnabled = canInteract && canReact
            button.setAccessibilityIdentifier("quick-reaction-\(message.id)-\(emoji)")
            let selected = viewerID.map { id in message.reactions?.first(where: { $0.emoji == emoji })?.authorIds.contains(id) == true } ?? false
            // Only for VoiceOver: the reaction chip shows that it's yours, and an
            // outline here would read as focus left behind by the click.
            button.state = selected ? .on : .off
        }
        let hasThread = message.threadRootId != nil || (message.thread?.replyCount ?? 0) > 0
        thread.isHidden = inThread || (message.isDeleted && !hasThread)
        thread.isEnabled = message.isDeleted ? hasThread : (canInteract && canReply) || hasThread
        thread.setAccessibilityIdentifier("reply-in-thread-\(message.id)")
        add.isHidden = message.isDeleted || !canReact; add.isEnabled = canInteract && canReact
        add.setAccessibilityIdentifier("add-reaction-\(message.id)")
        reply.isHidden = message.isDeleted || !canReply; reply.isEnabled = canInteract && canReply
        reply.setAccessibilityIdentifier("reply-message-\(message.id)")
        more.setAccessibilityIdentifier("message-options-\(message.id)")
        needsLayout = true
    }
    func showMenu() {
        guard let menu = messageMenu?(more), let shown = CaperMenu.show(menu, below: more) else { return }
        menuOpened?(shown)
    }
    override func layout() {
        super.layout()
        let columns = columns(for: bounds.width)
        for (index, button) in subviews.filter({ !$0.isHidden }).enumerated() {
            button.frame = NSRect(x: edge + CGFloat(index % columns) * buttonPitch, y: edge + CGFloat(index / columns) * buttonPitch,
                                  width: buttonSize, height: buttonSize)
        }
    }
    override func hitTest(_ point: NSPoint) -> NSView? { alphaValue == 0 ? nil : super.hitTest(point) }
}

private final class MessageBodyTextCacheKey: NSObject {
    let text: String
    let mentions: [MessageMention]
    let isDeleted: Bool
    let revealedSpoilers: Set<Int>
    let themeRevision: Int
    let isLight: Bool
    private let cachedHash: Int

    init(text: String, mentions: [MessageMention], isDeleted: Bool, revealedSpoilers: Set<Int>, themeRevision: Int, isLight: Bool) {
        self.text = text
        self.mentions = mentions
        self.isDeleted = isDeleted
        self.revealedSpoilers = revealedSpoilers
        self.themeRevision = themeRevision
        self.isLight = isLight
        var hasher = Hasher()
        hasher.combine(text)
        hasher.combine(mentions)
        hasher.combine(isDeleted)
        hasher.combine(revealedSpoilers)
        hasher.combine(themeRevision)
        hasher.combine(isLight)
        self.cachedHash = hasher.finalize()
    }

    override var hash: Int { cachedHash }

    override func isEqual(_ object: Any?) -> Bool {
        guard let other = object as? MessageBodyTextCacheKey else { return false }
        return cachedHash == other.cachedHash
            && isDeleted == other.isDeleted
            && themeRevision == other.themeRevision
            && isLight == other.isLight
            && text == other.text
            && mentions == other.mentions
            && revealedSpoilers == other.revealedSpoilers
    }
}

@MainActor private final class MessageBodyTextCache {
    static let shared = MessageBodyTextCache()
    private let cache = NSCache<MessageBodyTextCacheKey, NSAttributedString>()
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
            center.addObserver(forName: BackgroundMemoryTrim.notification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.cache.removeAllObjects()
                }
            },
        ]
    }

    func key(text: String, mentions: [MessageMention], isDeleted: Bool, revealedSpoilers: Set<Int>) -> MessageBodyTextCacheKey {
        MessageBodyTextCacheKey(
            text: text,
            mentions: mentions,
            isDeleted: isDeleted,
            revealedSpoilers: revealedSpoilers,
            themeRevision: themeRevision,
            isLight: CaperThemeStore.isLightTheme
        )
    }

    func object(forKey key: MessageBodyTextCacheKey) -> NSAttributedString? {
        cache.object(forKey: key)
    }

    func setObject(_ value: NSAttributedString, forKey key: MessageBodyTextCacheKey) {
        cache.setObject(value, forKey: key)
    }
}
