import Foundation
import Observation
#if canImport(UserNotifications)
import UserNotifications
#endif
#if os(macOS)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif

@MainActor @Observable
public final class AppModel {
    public enum Phase { case loading, signedOut, onboarding, ready }
    public var phase: Phase = .loading
    public var account: Account? {
        didSet {
            MessageQuickReactions.emoji = account?.quickReactionList ?? Account.defaultQuickReactions
            if account == nil || (oldValue != nil && oldValue?.id != account?.id) { updateApplicationBadge(0) }
            if oldValue?.id != account?.id {
                profileConnection = .disconnected
                presence.setOwnAccountID(account?.id)
                // Custom emoji belong to the account's spaces.
                CustomEmojiCatalog.shared.reset(api: account == nil ? nil : api)
            }
        }
    }
    private(set) var desiredBadgeCount = 0
    private var badgeUpdateRunning = false
    @ObservationIgnored private var quickReactionRefresh: Task<Void, Never>?

    /// A reaction can change your most used: reread the account's quick
    /// reactions once a burst of reactions settles.
    func refreshQuickReactions() {
        quickReactionRefresh?.cancel()
        quickReactionRefresh = Task { [weak self] in
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled, let self, let id = self.account?.id,
                  let fresh = try? await self.api.account(), fresh.id == id, self.account?.id == id else { return }
            self.account?.quickReactions = fresh.quickReactions
        }
    }

    /// Reports batched Caper squishes and dizzy flings to `/api/squishes`.
    public func reportSquishes(squishes: Int, flings: Int) {
        guard squishes > 0 || flings > 0 else { return }
        #if os(macOS)
        let client = "macos"
        #else
        let client = "ios"
        #endif
        Task { [api] in await api.reportSquishes(squishes: squishes, flings: flings, client: client) }
    }

    /// One writer drains the newest desired value; logout cannot race an older setter.
    private func updateApplicationBadge(_ count: Int) {
        desiredBadgeCount = max(0, count)
        #if os(macOS)
        // Each set redraws the Dock tile; an unchanged count leaves it alone.
        let label = desiredBadgeCount == 0 ? nil : String(desiredBadgeCount)
        if let tile = NSApp?.dockTile, tile.badgeLabel != label { tile.badgeLabel = label }
        #elseif canImport(UserNotifications)
        guard Bundle.main.bundleURL.pathExtension == "app" else { return }
        guard !badgeUpdateRunning else { return }
        badgeUpdateRunning = true
        Task { @MainActor in
            while true {
                let count = desiredBadgeCount
                try? await UNUserNotificationCenter.current().setBadgeCount(count)
                if desiredBadgeCount == count { break }
            }
            badgeUpdateRunning = false
        }
        #endif
    }
    public var spaces: [Space] = []
    public private(set) var voiceActivitySpaceIDs: Set<String> = []
    private var voiceActivityRefreshing = false
    private var voiceLeaves = 0
    public var invitations: [Space] = []
    public var notificationInvitation: Space?
    /// The one-time offer to join the official Caper space, waiting to be
    /// shown. The workspace presents it (and clears this) like an invitation.
    /// Closing it without Join space or Not now answers nothing, so it shows
    /// again next launch.
    public var officialSpaceOffer: OfficialSpaceOffer?
    /// A short confirmation, such as "You joined Caper. Find it in your
    /// spaces.", shown by the conversation's status; it clears itself.
    public private(set) var spaceNotice: String?
    @ObservationIgnored private var spaceNoticeClear: Task<Void, Never>?
    /// The account generation the offer was last asked for: once per sign-in.
    @ObservationIgnored private var officialOfferGeneration: Int?
    public var notificationChannelInvitation: ChannelInvitation?
    var activityItems: [ActivityItem] = []
    var activityFilter: ActivityFilter = .all { didSet { if activityFilter != oldValue { activityLoaded = false } } }
    var activityUnreadOnly = true { didSet { if activityUnreadOnly != oldValue { activityLoaded = false } } }
    var activityUnread = 0
    var activityCursor: String?
    /// The empty inbox's title and line under it, as web says them.
    var activityEmptyTitle: String { activityUnreadOnly ? "You’re all caught up" : "No notifications here yet" }
    var activityEmptyDetail: String {
        activityUnreadOnly ? "No unread notifications in this view."
            : "Messages, mentions, replies, reactions, and invitations will appear here."
    }
    var activityLoading = false
    /// The current filter and unread choice have answered at least once
    /// (rows, none or an error). `activityLoading` also covers background
    /// refreshes, so views decide between loading and empty on this instead:
    /// keying the empty note on `activityLoading` made it blink on every poll.
    var activityLoaded = false
    var activityError: String? { didSet { activityErrorFromLoad = false } }
    /// Whether `activityError` came from loading the list. A background refresh
    /// replaces only that one: a failed read, reaction or open stays visible
    /// until the person acts again, even though the refresh it triggers succeeds.
    @ObservationIgnored private var activityErrorFromLoad = false
    /// The row being opened; only it is disabled meanwhile.
    var activityOpening: String?
    /// After a filter change the previous rows stay, dimmed and inert, until the
    /// new page arrives: emptying the list first collapsed it and reset the scroll.
    var activityStale = false
    /// Mark-reads in flight; automatic refreshes wait for them.
    private var activityReads = 0
    /// Once the inbox hides, rows an open kept in place (read) leave Unread only,
    /// so it never shows them again while its next refresh loads.
    var activityShown = false { didSet { if !activityShown && activityUnreadOnly { activityItems.removeAll { !$0.unread } } } }
    private var activityRequest = 0
    private var activityReactionRequest = 0
    var activityExpanded: [String: ActivityItem] = [:]
    var activityVisibleItems: [ActivityItem] {
        (activityItems + activityExpanded.values.filter { expanded in !activityItems.contains { $0.id == expanded.id } })
            .sorted { $0.createdAt > $1.createdAt }
    }
    /// One row per run of related notifications; see `ActivityGroup`.
    var activityVisibleGroups: [ActivityGroup] { ActivityGroup.grouping(activityVisibleItems) }
    /// Reply and React act on the group's newest item, except that a reply
    /// already open stays on the item it started on as newer ones join the group.
    func activityReplyTarget(_ group: ActivityGroup) -> ActivityItem {
        group.items.first { activityExpanded[$0.id] != nil } ?? group.newest
    }

    func canReplyToActivity(_ item: ActivityItem) -> Bool {
        guard item.canReply else { return false }
        if let id = item.conversationId, let direct = directMessages.first(where: { $0.id == id }) {
            return direct.status != .incoming && !direct.blocked && !(direct.peer.map { blockedIDs.contains($0.id) } ?? false)
        }
        return true // The server checks membership again before every upload/write.
    }

    private func activityDestination(_ item: ActivityItem) async throws -> String {
        let attempt = generation
        guard account != nil, item.canReply, let channel = item.conversationId ?? item.channelId else { throw CancellationError() }
        if let id = item.conversationId {
            let directs = try await api.directMessages()
            guard generation == attempt else { throw CancellationError() }
            guard let direct = directs.first(where: { $0.id == id }), direct.status != .incoming,
                  !direct.blocked, !(direct.peer.map { blockedIDs.contains($0.id) } ?? false) else {
                throw UserFacingError(message: "This conversation is not available for replies. Open it to review access or requests.")
            }
        }
        return channel
    }

    func activityDraft(_ item: ActivityItem) -> ProfileMessageDraft {
        let draft = profileMessageDraft(personID: item.draftKey)
        draft.prepareUploads = { [weak self, weak draft] in
            guard let self, let draft else { throw CancellationError() }
            let channel = try await self.activityDestination(item)
            try draft.checkActive()
            _ = try await draft.upload(channelID: channel, api: self.api)
        }
        return draft
    }

    /// The same independent draft/upload/retry model as profile cards, without DM
    /// creation or navigation. Reading history here does not acknowledge messages.
    func sendActivityReply(_ item: ActivityItem, gif: ChatGif? = nil, query: String = "") async -> Bool {
        let draft = activityDraft(item)
        guard let account, item.canReply, (gif == nil ? draft.canSend : draft.editable) else { return false }
        let attempt = generation
        draft.sending = true; draft.error = nil
        var attemptedSend = false
        defer { draft.sending = false; draft.progress = nil }
        do {
            try await draft.awaitUploads()
            let channel = try await activityDestination(item)
            let session = try await api.chatSession(name: account.displayName ?? "")
            try draft.checkActive()
            guard generation == attempt, session.author.id == account.id, !session.author.isGuest else { throw CancellationError() }
            if draft.pending == nil {
                let quote: MessageReply?
                if item.threadRootId == nil {
                    let page = try await api.history(channelID: channel, around: item.messageId)
                    guard let original = page.messages.first(where: { $0.id == item.messageId }), !original.isDeleted else {
                        throw UserFacingError(message: "The original message is no longer available.")
                    }
                    quote = MessageReply(message: original)
                } else { quote = nil }
                var attachments: [ChatAttachment] = []
                if gif == nil { attachments = try await draft.upload(channelID: channel, api: api) }
                try draft.checkActive()
                guard generation == attempt else { throw CancellationError() }
                draft.pending = PendingMessage(id: UUID().uuidString.lowercased(), text: gif == nil ? draft.text : "",
                    attachments: attachments, threadRootId: item.threadRootId, replyTo: quote, gif: gif)
            }
            let command = draft.pending!
            draft.progress = "Sending…"; attemptedSend = true
            let message = try await api.send(channelID: channel, sessionToken: session.token, clientMessageID: command.id,
                text: command.text, attachmentIDs: command.attachmentIDs, spoilerAttachmentIDs: command.attachments.filter(\.spoiler).map(\.id),
                threadRootId: command.threadRootId, replyToId: command.replyTo?.id, gif: command.gif)
            try draft.checkActive()
            guard generation == attempt else { throw CancellationError() }
            guard MessageValidation.acceptsResponse(message, channelID: channel, command: command, authorID: account.id),
                  (message.content.attachments ?? []).map(\.id) == command.attachmentIDs else {
                throw APIError(status: 502, message: "Retry to make sure it arrives.")
            }
            if let media = command.gif {
                draft.pending = nil
                if let klipy = chat.klipy { KlipyShare.send(media, query: query, configuration: klipy) }
            } else { draft.clear() }
            // Gateway delivery updates timelines; no navigation or read acknowledgement.
            return true
        } catch {
            guard generation == attempt, !draft.discarded else { return false }
            if attemptedSend, let refusal = error as? APIError, [400, 401, 403, 404, 409, 413, 422].contains(refusal.status) { draft.pending = nil }
            draft.error = draft.pending == nil ? FriendlyError.message(for: error)
                : "Your message may not have sent. \(FriendlyError.message(for: error))"
            return false
        }
    }

    func reactToActivity(_ item: ActivityItem, emoji: String) async {
        guard let account, item.canReply, let message = item.messageId else { return }
        let attempt = generation
        activityReactionRequest += 1
        let request = activityReactionRequest
        activityError = nil
        do {
            let channel = try await activityDestination(item)
            let session = try await api.chatSession(name: account.displayName ?? "")
            guard generation == attempt, session.author.id == account.id else { return }
            _ = try await api.setReaction(channelID: channel, messageID: message, sessionToken: session.token, emoji: emoji, active: true)
        } catch { if generation == attempt && request == activityReactionRequest { activityError = FriendlyError.message(for: error) } }
    }

    func loadActivity(reset: Bool, poll: Bool = false) async {
        if poll && activityLoading { return }
        if poll && activityReads > 0 { return }
        guard account != nil, reset || (!activityLoading && activityCursor != nil) else { return }
        let attempt = generation
        activityRequest += 1
        let request = activityRequest
        let filter = activityFilter; let unread = activityUnreadOnly
        let cursor = reset ? nil : activityCursor
        let oldest = poll ? activityItems.last : nil
        activityLoading = true
        if !poll || activityErrorFromLoad { activityError = nil }
        if reset && !poll { activityStale = !activityItems.isEmpty }
        defer { if generation == attempt && request == activityRequest { activityLoading = false; activityStale = false } }
        do {
            var page = try await api.activityInbox(filter: filter, unread: unread, cursor: cursor)
            var rows = page.items
            // Refresh through the oldest loaded row, including displaced pages.
            while let oldest, let next = page.nextCursor, let last = rows.last,
                  !rows.contains(where: { $0.id == oldest.id }),
                  let lastDate = FeedbackInbox.parseDate(last.createdAt), let oldestDate = FeedbackInbox.parseDate(oldest.createdAt),
                  lastDate >= oldestDate {
                guard generation == attempt, request == activityRequest, !Task.isCancelled else { return }
                page = try await api.activityInbox(filter: filter, unread: unread, cursor: next)
                rows += page.items
            }
            guard generation == attempt, request == activityRequest, filter == activityFilter, unread == activityUnreadOnly else { return }
            var ids = Set<String>()
            activityItems = ((reset ? [] : activityItems) + rows).filter { ids.insert($0.id).inserted }
            activityCursor = page.nextCursor
            activityUnread = page.unreadCount
            activityLoaded = true
            updateApplicationBadge(page.unreadCount)
        } catch {
            guard generation == attempt && request == activityRequest else { return }
            // Rows kept from the previous filter must not stand in for this one.
            if reset && !poll { activityItems = []; activityCursor = nil }
            activityError = FriendlyError.message(for: error)
            activityErrorFromLoad = true
            if filter == activityFilter && unread == activityUnreadOnly { activityLoaded = true }
        }
    }

    /// Optimistic: the row and count change at once and go back if the save fails,
    /// so the rest of the inbox never waits on (or disables for) the request.
    /// A group is marked read with one request carrying all of its IDs. An open
    /// (`keepRows`) leaves its rows in place, read, for the inbox to close over.
    func readActivity(_ group: ActivityGroup, keepRows: Bool = false) async -> Bool {
        guard account != nil else { return false }
        let attempt = generation
        // An open clears the error itself: its read may start after the open already failed.
        if !keepRows { activityError = nil }
        activityRequest += 1; activityLoading = false; unreadRevision += 1
        activityReads += 1
        defer { if generation == attempt { activityReads -= 1 } }
        let before = activityItems
        var indexes: [String: Int] = [:]
        for (index, row) in before.enumerated() where indexes[row.id] == nil { indexes[row.id] = index }
        // The current rows decide what is unread; a pinned row not loaded keeps its own flag.
        let reading = group.items.filter { item in indexes[item.id].map { before[$0].unread } ?? item.unread }
        let ids = Set(reading.map(\.id))
        if !reading.isEmpty {
            for index in activityItems.indices where ids.contains(activityItems[index].id) { activityItems[index].unread = false }
            for id in ids { activityExpanded[id]?.unread = false }
            if activityUnreadOnly && (!keepRows || !activityShown) { activityItems.removeAll { ids.contains($0.id) } }
            activityUnread = max(0, activityUnread - reading.count); updateApplicationBadge(activityUnread)
        }
        do {
            let result = try await api.readActivity(ids: group.ids)
            guard generation == attempt else { return false }
            unreadRevision += 1
            // With several reads in flight, only the last reply's count includes them all.
            if activityReads == 1 { activityUnread = result.unreadCount; updateApplicationBadge(result.unreadCount) }
            return true
        } catch {
            guard generation == attempt else { return false }
            if !reading.isEmpty {
                for index in activityItems.indices where ids.contains(activityItems[index].id) { activityItems[index].unread = true }
                // Removed rows go back where they were, in their original order.
                for index in reading.compactMap({ indexes[$0.id] }).sorted() where !activityItems.contains(where: { $0.id == before[index].id }) {
                    var restored = before[index]; restored.unread = true
                    activityItems.insert(restored, at: min(index, activityItems.count))
                }
                for id in ids { activityExpanded[id]?.unread = true }
                activityUnread += reading.count; updateApplicationBadge(activityUnread)
            }
            activityError = FriendlyError.message(for: error)
            return false
        }
    }

    /// Marks the whole group read and opens its oldest item, so the
    /// conversation lands where the run starts. The read runs alongside the
    /// open rather than before it, and the row stays put until the inbox closes.
    func openActivity(_ group: ActivityGroup) async -> Bool {
        let item = group.oldest
        guard let route = item.route else { activityError = "This notification is no longer available."; return false }
        guard activityOpening == nil else { return false }
        let attempt = generation
        activityOpening = group.id
        defer { if generation == attempt { activityOpening = nil } }
        activityError = nil
        Task { _ = await readActivity(group, keepRows: true) }
        error = nil; navigationError = nil
        await open(route)
        guard generation == attempt else { return false }
        if let failure = error ?? navigationError { activityError = failure; return false }
        if !item.kind.hasSuffix("invitation"), let channel = item.conversationId ?? item.channelId, chat.channelID != channel {
            activityError = "This conversation is no longer available."; return false
        }
        if !item.kind.hasSuffix("invitation"), let id = item.messageId, let channel = item.conversationId ?? item.channelId {
            let root = item.threadRootId == id ? nil : item.threadRootId
            guard chat.channelID == channel, await chat.goToMessage(id: id, channelID: channel, threadRootID: root) else {
                activityError = chat.jumpError ?? "Couldn’t open this message. Try again."; return false
            }
        }
        return true
    }
    /// Other people's newest names and pictures from the live `profiles`
    /// feed, applied over every retained copy of them (your own come from `account`).
    public private(set) var profileUpdates = ProfileDirectory()
    private var pendingMemberSnapshots: [Member] = []
    public var pendingMembers: [Member] {
        get { pendingMemberSnapshots.map { profiled($0) } }
        set { pendingMemberSnapshots = newValue }
    }
    private var detailSnapshot: SpaceDetail? { didSet { detailSnapshotRev &+= 1 } }
    @ObservationIgnored private var detailSnapshotRev = 0
    @ObservationIgnored private var detailCache: (snapRev: Int, profileEpoch: UUID, profileRev: Int, account: Account?, result: SpaceDetail?)?
    public var detail: SpaceDetail? {
        get {
            let profiles = profileUpdates
            let own = account
            _ = detailSnapshot
            let snapRev = detailSnapshotRev
            if let cache = detailCache, cache.snapRev == snapRev,
               cache.profileEpoch == profiles.epoch, cache.profileRev == profiles.revision,
               cache.account == own {
                return cache.result
            }
            let result = detailSnapshot.map { profiles.apply($0) }?.withProfile(own)
            detailCache = (snapRev, profiles.epoch, profiles.revision, own, result)
            return result
        }
        // A payload without bits (an older server, a partial rebuild) keeps the ones it had.
        set { detailSnapshot = newValue?.keepingPermissions(of: detailSnapshot) }
    }
    public var selectedSpaceID: String?
    /// The space the open conversation is in; a direct message has none.
    public var conversationSpaceID: String? { selectedDirectMessageID == nil ? selectedSpaceID : nil }
    public var selectedChannelID: String? { didSet { if selectedChannelID != oldValue {
        clearMarkedUnread()
        removeShownNotifications()
        beginChannelUnreadVisit()
    } } }
    private var unreadVisitToken = UUID()
    private var unreadVisitReady = false
    private var unreadVisit: UnreadChannel?
    /// The entry snapshot navigate started beside the channel's history.
    private var openingUnreadSnapshot: (channelID: String, task: Task<UnreadSpacesResponse?, Never>)?

    /// Resolve the entry snapshot before any automatic acknowledgement can advance it.
    private func beginChannelUnreadVisit() {
        let token = UUID(), attempt = generation
        unreadVisitToken = token
        unreadVisitReady = false
        unreadVisit = nil
        let started = openingUnreadSnapshot
        openingUnreadSnapshot = nil
        guard let id = selectedChannelID, account != nil else { started?.task.cancel(); return }
        let request: Task<UnreadSpacesResponse?, Never>
        if let started, started.channelID == id { request = started.task }
        else {
            started?.task.cancel()
            let api = api
            request = Task { try? await api.unreadSpaces() }
        }
        Task { [weak self] in
            guard let self else { return }
            let snapshot = await request.value
            guard generation == attempt, unreadVisitToken == token, selectedChannelID == id else { return }
            unreadVisit = snapshot?.spaces.flatMap(\.channels).first { $0.id == id }
            // A failed/old-server snapshot deliberately yields no divider, not a guessed boundary.
            unreadVisitReady = true
            markSelectedChannelRead()
        }
    }

    /// The visit's unread snapshot, for the unread banner while the unread
    /// messages are still in older history: the open channel's, never a DM's
    /// or a feedback visit's (those have no snapshot divider).
    public var unreadBannerSnapshot: UnreadChannel? {
        guard selectedDirectMessageID == nil, visit == nil, selectedChannelID == chat.channelID,
              let unreadVisit, unreadVisit.unreadCount != 0 else { return nil }
        if let marked = markedUnread, marked.rootID == nil, marked.channelID == chat.channelID { return nil }
        if let readSeq = unreadVisit.readSeq, let read = UInt64(readSeq),
           let oldestSeq = chat.oldestChannelSeq, let oldest = UInt64(oldestSeq),
           oldest <= (read == UInt64.max ? read : read + 1) { return nil }
        return unreadVisit
    }

    public func channelNewMessagesDividerID() -> String? {
        // Mark unread puts it above the message you chose, DMs included.
        if let marked = markedUnread, marked.rootID == nil, visit == nil, chat.channelID == marked.channelID,
           (selectedDirectMessageID ?? selectedChannelID) == marked.channelID {
            return marked.messageID
        }
        guard selectedDirectMessageID == nil, visit == nil, selectedChannelID == chat.channelID,
              let unreadVisit, let boundary = unreadVisit.readSeq else { return nil }
        return ChannelUnreadDivider.messageID(messages: chat.channelMessages, readSeq: boundary,
            lastSeq: unreadVisit.lastSeq, hasMore: chat.hasMore, viewerID: account?.id,
            blocked: chat.blockedAuthorIDs)
    }
    /// Mark unread this visit: the conversation, the thread root (for a
    /// reply) and the message "New messages" goes above. Reads there pause
    /// until you leave the conversation.
    public struct MarkedUnread: Equatable, Sendable {
        public let channelID: String
        public let rootID: String?
        public let messageID: String
    }
    public private(set) var markedUnread: MarkedUnread?
    /// You marked the open conversation (not a thread in it) unread.
    private var markedHere: Bool {
        guard let markedUnread, markedUnread.rootID == nil else { return false }
        return (selectedDirectMessageID ?? selectedChannelID) == markedUnread.channelID
    }
    private func clearMarkedUnread() {
        markedUnread = nil
        chat.heldUnreadThread = nil
    }

    /// Mark unread is offered for a channel or DM message, and in a thread
    /// only to people who started or replied in it (only they have thread
    /// read state). A request stays unread anyway, and a feedback visit has
    /// no read position.
    public func canMarkUnread(_ message: ChatMessage) -> Bool {
        guard let account, !message.isDeleted, !message.isJoin, !message.id.isEmpty, visit == nil,
              !chat.isPreview,
              message.channelId == chat.channelID,
              selectedDirectMessage?.status != .incoming else { return false }
        if let root = message.threadRootId {
            return chat.messages.contains { ($0.id == root || $0.threadRootId == root) && $0.author.id == account.id }
        }
        if let direct = selectedDirectMessageID { return direct == message.channelId }
        return detail?.space.id.isEmpty == false && selectedChannelID == message.channelId
    }

    /// Mark unread: moves the read position to just before `message`, synced
    /// through the server, so the conversation (or thread) shows as unread
    /// again everywhere with "New messages" above it.
    public func markUnread(_ message: ChatMessage) {
        guard canMarkUnread(message), let channel = chat.channelID,
              let seq = UInt64(message.seq).map({ String($0 > 0 ? $0 - 1 : 0) }) else { return }
        let root = message.threadRootId
        let previous = markedUnread
        markedUnread = MarkedUnread(channelID: channel, rootID: root, messageID: message.id)
        if let root { chat.heldUnreadThread = root }
        let attempt = generation, api = api
        let spaceID = detail?.space.id, direct = selectedDirectMessageID
        // A read still waiting to go out would move the position forward again.
        if root == nil, direct == nil { delayedChannelReads[channel] = nil }
        Task {
            do {
                if let root { try await api.markThreadRead(channelID: channel, rootID: root, seq: seq, markUnread: true) }
                else if let direct { try await api.markDirectMessageRead(id: direct, seq: seq, markUnread: true) }
                else if let spaceID { try await api.markChannelRead(spaceID: spaceID, channelID: channel, seq: seq, markUnread: true) }
                guard generation == attempt else { return }
                // Unread counts, thread dots, the DM list, the inbox and the badge follow the server.
                if root == nil, direct == nil { channelReads[channel] = seq }
                unreadRevision += 1
                if root != nil { await chat.refreshUnreadThreads() }
                if direct != nil { await refreshDirectMessages() }
                await refreshUnreadSpaces()
            } catch {
                guard generation == attempt, markedUnread?.messageID == message.id else { return }
                markedUnread = previous
                if root != nil { chat.heldUnreadThread = previous?.rootID }
                navigationError = "Couldn’t mark unread. Try again."
            }
        }
    }

    // MARK: Message links

    /// A message link waiting for the workspace (signed in, spaces loaded).
    @ObservationIgnored private var pendingMessageLink: MessageLinkTarget?
    @ObservationIgnored private var lastOpenedMessageLink: (link: MessageLinkTarget, at: Date)?

    /// Opens a message link's message where it lives, as a notification
    /// does (a reply in its thread). Returns false for any other URL. Signed
    /// out, the link waits for sign-in.
    @discardableResult
    public func openMessageLink(_ url: URL) -> Bool {
        guard let link = MessageLinkTarget(url) else { return false }
        // One universal link can arrive both as a URL and as a browsing activity.
        let now = Date()
        if let last = lastOpenedMessageLink, last.link == link, now.timeIntervalSince(last.at) < 1 { return true }
        lastOpenedMessageLink = (link, now)
        pendingMessageLink = link
        Task { await openPendingMessageLink() }
        return true
    }

    func openPendingMessageLink() async {
        guard phase == .ready, account != nil, spacesLoaded, !restoringWorkspace, let link = pendingMessageLink else { return }
        pendingMessageLink = nil
        let attempt = generation, navigation = navigationGeneration
        do {
            guard let source = try await api.messageLink(link) else {
                if generation == attempt { navigationError = "You can’t view that message." }
                return
            }
            guard generation == attempt, navigationGeneration == navigation else { return }
            if source.message.isDeleted { navigationError = ChatModel.jumpDeleted; return }
            guard try await openConversation(of: source, attempt: attempt, navigation: navigation),
                  await chat.goToMessage(source.message) else {
                if generation == attempt, let failure = chat.jumpError { navigationError = failure }
                return
            }
        } catch is CancellationError {}
        catch {
            if generation == attempt { navigationError = "Couldn’t open that message. Try again." }
        }
    }

    private var directMessageSnapshots: [DirectMessageConversation] = [] {
        // Accepting, blocking or leaving changes whether the open DM has a call.
        didSet {
            directMessageSnapshotsRev &+= 1
            watchDirectCall()
        }
    }
    @ObservationIgnored private var directMessageSnapshotsRev = 0
    @ObservationIgnored private var directMessagesCache: (snapRev: Int, profileEpoch: UUID, profileRev: Int, account: Account?, result: [DirectMessageConversation])?
    public var directMessages: [DirectMessageConversation] {
        get {
            let profiles = profileUpdates
            let own = account
            _ = directMessageSnapshots.count
            let snapRev = directMessageSnapshotsRev
            if let cache = directMessagesCache, cache.snapRev == snapRev,
               cache.profileEpoch == profiles.epoch, cache.profileRev == profiles.revision,
               cache.account == own {
                return cache.result
            }
            let result = directMessageSnapshots.map { snapshot -> DirectMessageConversation in
                let conversation = profiles.apply(snapshot)
                guard let own, let username = own.username, let name = own.displayName else { return conversation }
                if let group = conversation.group {
                    // Your own row in a group's member list follows your account too.
                    guard let index = group.members.firstIndex(where: { $0.id == own.id }) else { return conversation }
                    let selfMember = group.members[index]
                    let picture = own.ownPicture(asset: selfMember.avatarAsset, url: selfMember.avatarUrl)
                    var members = group.members
                    members[index] = Person(admin: selfMember.admin, id: selfMember.id, username: username, displayName: name, avatarId: own.avatarId ?? selfMember.avatarId,
                                            avatarAsset: picture.asset, avatarUrl: picture.url)
                    return conversation.with(peer: nil, group: group.with(members: members))
                }
                guard let peer = conversation.peer, peer.id == own.id else { return conversation }
                let picture = own.ownPicture(asset: peer.avatarAsset, url: peer.avatarUrl)
                return conversation.with(peer: DirectMessagePeer(admin: peer.admin, id: peer.id, username: username, displayName: name, avatarId: own.avatarId ?? peer.avatarId, team: peer.team,
                                                                 avatarAsset: picture.asset, avatarUrl: picture.url), group: nil)
            }
            directMessagesCache = (snapRev, profiles.epoch, profiles.revision, own, result)
            return result
        }
        set { directMessageSnapshots = newValue }
    }
    public private(set) var directMessagesError: String?
    public var selectedDirectMessageID: String? {
        didSet { if selectedDirectMessageID != oldValue { clearMarkedUnread(); removeShownNotifications(); watchDirectCall() } }
    }
    /// `GET /api/people` for `@` suggestions in DMs; nil until the first load
    /// succeeds. A refresh keeps the previous list until it completes.
    public private(set) var people: [Person]? {
        get {
            let profiles = profileUpdates
            _ = peopleSnapshot?.count
            let snapRev = peopleSnapshotRev
            if let cache = peopleCache, cache.snapRev == snapRev,
               cache.profileEpoch == profiles.epoch, cache.profileRev == profiles.revision {
                return cache.result
            }
            let result = peopleSnapshot.map { list in list.map { profiles.apply($0) } }
            peopleCache = (snapRev, profiles.epoch, profiles.revision, result)
            return result
        }
        set { peopleSnapshot = newValue }
    }
    private var peopleSnapshot: [Person]? { didSet { peopleSnapshotRev &+= 1 } }
    @ObservationIgnored private var peopleSnapshotRev = 0
    @ObservationIgnored private var peopleCache: (snapRev: Int, profileEpoch: UUID, profileRev: Int, result: [Person]?)?
    @ObservationIgnored private var composerMentionsCache: (viewerID: String?, visit: FeedbackVisit?, selectedDMID: String?, sourceRev: Int, peopleRev: Int, profileEpoch: UUID, profileRev: Int, account: Account?, result: MentionSource)?
    /// Single context source for SwiftUI, AppKit and UIKit composers. The
    /// viewer is excluded; channel specials never leak into DMs or visits.
    public var composerMentions: MentionSource {
        let viewerID = chat.currentAuthor?.id ?? account?.id
        let profiles = profileUpdates
        let own = account
        if let visit {
            let messages = chat.messages
            let currentPeople = people
            let snapRev = chat.messagesRevision
            let pRev = peopleSnapshotRev
            if let cache = composerMentionsCache,
               cache.viewerID == viewerID,
               cache.visit == visit,
               cache.selectedDMID == nil,
               cache.sourceRev == snapRev,
               cache.peopleRev == pRev,
               cache.profileEpoch == profiles.epoch,
               cache.profileRev == profiles.revision,
               cache.account == own {
                return cache.result
            }
            let result = MentionSource.visit(reporter: visit.reporter, messages: messages, people: currentPeople, accountID: viewerID)
            composerMentionsCache = (viewerID, visit, nil, snapRev, pRev, profiles.epoch, profiles.revision, own, result)
            return result
        }
        if let selectedDirectMessageID {
            let dms = directMessages
            let dmRev = directMessageSnapshotsRev
            let currentPeople = people
            let pRev = peopleSnapshotRev
            if let cache = composerMentionsCache,
               cache.viewerID == viewerID,
               cache.visit == nil,
               cache.selectedDMID == selectedDirectMessageID,
               cache.sourceRev == dmRev,
               cache.peopleRev == pRev,
               cache.profileEpoch == profiles.epoch,
               cache.profileRev == profiles.revision,
               cache.account == own {
                return cache.result
            }
            let conversation = dms.first { $0.id == selectedDirectMessageID }
            let result: MentionSource
            if let group = conversation?.group { result = .group(group, accountID: viewerID) }
            else { result = .direct(peer: conversation?.peer, people: currentPeople, accountID: viewerID) }
            composerMentionsCache = (viewerID, nil, selectedDirectMessageID, dmRev, pRev, profiles.epoch, profiles.revision, own, result)
            return result
        }
        let currentDetail = detail
        let dRev = detailSnapshotRev
        if let cache = composerMentionsCache,
           cache.viewerID == viewerID,
           cache.visit == nil,
           cache.selectedDMID == nil,
           cache.sourceRev == dRev,
           cache.peopleRev == 0,
           cache.profileEpoch == profiles.epoch,
           cache.profileRev == profiles.revision,
           cache.account == own {
            return cache.result
        }
        let result = MentionSource.space(members: currentDetail?.members ?? [], excluding: viewerID)
        composerMentionsCache = (viewerID, nil, nil, dRev, 0, profiles.epoch, profiles.revision, own, result)
        return result
    }
    /// Other spaces' details for the open quick switcher, read again each time
    /// it opens (as on web); see `loadSwitcherSpaces()`.
    public internal(set) var switcherSpaces: [SpaceDetail] = []
    /// The account `switcherSpaces` was loaded for, so a late reply after
    /// sign-out or switching accounts is dropped.
    var switcherGeneration: Int { generation }
    /// The main "Direct messages" list: accepted and outgoing conversations.
    public var visibleDirectMessages: [DirectMessageConversation] { MessageRequests.visible(directMessages) }
    /// Incoming message requests. They never count as unread or chime.
    public var messageRequests: [DirectMessageConversation] { MessageRequests.incoming(directMessages) }
    public var selectedDirectMessage: DirectMessageConversation? {
        selectedDirectMessageID.flatMap { id in directMessages.first { $0.id == id } }
    }
    /// The person's own open/closed choice for the requests list; nil until they
    /// toggle it. Web's `requestsOpen`.
    public var messageRequestsOpen: Bool?
    /// The requests list is open: a pushed page on narrow layouts, an expanded
    /// sidebar section otherwise. As on web, it follows the view (open while an
    /// incoming request is shown) until the person toggles it; their choice wins.
    public var showingMessageRequests: Bool {
        get { messageRequestsOpen ?? (selectedDirectMessage?.status == .incoming) }
        set { messageRequestsOpen = newValue }
    }
    /// Accounts you blocked, newest first, and their ids for every timeline.
    public private(set) var blockedAccounts: [BlockedAccount] {
        get { blockedAccountSnapshots.map { profileUpdates.apply($0) } }
        set { blockedAccountSnapshots = newValue }
    }
    private var blockedAccountSnapshots: [BlockedAccount] = []
    public private(set) var blockedIDs: Set<String> = []
    public private(set) var blocksLoaded = false
    public var blocksError: String?
    /// "Who can start a DM with you"; nil until loaded.
    public private(set) var directMessagePrivacy: DirectMessagePrivacy?
    public var privacyError: String?
    /// Settings' "Typing status" as saved; nil until loaded.
    public private(set) var typingStatus: TypingStatus?
    /// Why the typing status didn't load or save.
    public var typingStatusError: String?
    public private(set) var typingStatusSaving = false
    public var pushAvailable = false
    public var pushEnabled = false
    @ObservationIgnored public var setPushEnabled: ((Bool) async -> Void)?
    @ObservationIgnored public var disablePushLocally: (() -> Void)?
    /// Removes a conversation's delivered pushes, by its channel or DM id (the
    /// APNs `thread-id`), once it is on screen in the foreground.
    @ObservationIgnored public var removeDeliveredNotifications: ((String) -> Void)?
    /// Removes the notification shown for a deleted message (`messageId`),
    /// from the `profiles` feed's `notification.retracted`.
    @ObservationIgnored public var retractNotification: ((String) -> Void)?
    /// `GET /api/notifications/settings`; nil until the first load, so menus
    /// never show a guessed level.
    public private(set) var notificationSettings: NotificationSettings?
    /// A failed notification change, shown inline until dismissed or the next change.
    public var notificationError: String?
    /// The settings could not load; shown in Notifications settings.
    public private(set) var notificationsLoadError: String?
    public private(set) var accountNotificationsSaving: Set<String> = []
    /// The latest change made to each field while it was saving.
    private var queuedAccountNotifications: [String: (NotificationAccountChange, String)] = [:]
    public private(set) var notificationScopesSaving: Set<NotificationScope> = []
    /// Bumped when a timed mute ends, so muted rows redraw.
    public private(set) var muteExpiryTick = 0
    @ObservationIgnored private var notificationsLoadedAt: Date?
    @ObservationIgnored private var notificationRequest = 0
    @ObservationIgnored private var notificationChangesInFlight = 0
    @ObservationIgnored private var accountNotificationRevisions: [String: Int] = [:]
    @ObservationIgnored private var overrideRevisions: [NotificationScope: Int] = [:]
    @ObservationIgnored private var muteExpiryTask: Task<Void, Never>?
    /// A tapped push that arrived before spaces loaded; opened in their place.
    @ObservationIgnored private var pendingNotificationRoute: NotificationRoute?
    /// The feedback team's inbox (`GET /api/feedback`), newest first.
    public private(set) var feedbackReports: [FeedbackReport] {
        get { feedbackReportSnapshots.map { profileUpdates.apply($0) } }
        set { feedbackReportSnapshots = newValue }
    }
    private var feedbackReportSnapshots: [FeedbackReport] = []
    /// `?before=` for the next page; nil when everything is listed.
    public private(set) var feedbackCursor: String?
    public private(set) var feedbackLoading = false
    public private(set) var feedbackLoaded = false
    public private(set) var feedbackError: String?
    @ObservationIgnored private var feedbackRequest = 0
    /// The inbox is open: a pushed page in Browse on narrow layouts, an
    /// expanded sidebar section otherwise.
    public var showingFeedback = false
    /// The inbox lists archived threads instead ("Show archived").
    public private(set) var showingArchivedFeedback = false
    /// A conversation the feedback team is visiting without joining it. It is
    /// open while no channel or DM is selected, and any other navigation ends it.
    public private(set) var visit: FeedbackVisit? {
        didSet {
            guard visit?.channelID != oldValue?.channelID else { return }
            removeShownNotifications()
            watchVisitVoice()
            watchDirectCall()
        }
    }
    /// Who is in voice in a visited space channel, which the space's own
    /// rosters don't cover.
    public let visitVoicePresence: VoicePresenceModel
    /// Who is in the open DM's call (see `directCallChannel`).
    public let directCallPresence: VoicePresenceModel
    @ObservationIgnored private var watchedDirectCallID: String?
    /// A DM call ringing you, until you answer, decline, join it another way
    /// or it rings out (`DirectCall.ringSeconds`).
    public private(set) var incomingCall: IncomingCall?
    @ObservationIgnored private var incomingCallTimeout: Task<Void, Never>?
    @ObservationIgnored private let incomingSounds = VoiceSounds()
    /// Calls that already rang here, by notification id: the gateway event and
    /// the push for one call ring once.
    @ObservationIgnored private var rungCalls: [String] = []
    /// What closing the visit returns to on wider layouts.
    @ObservationIgnored private var visitReturn: (spaceID: String?, channelID: String?, directMessageID: String?)?
    /// Shows the Feedback inbox and opens feedback notifications as visits.
    public var isFeedbackTeam: Bool { account?.isFeedbackTeam == true }
    /// An invite link the system opened the app with, until the join dialog
    /// takes it (see `openInviteLink`). Persisted briefly so switching to Mail
    /// for a sign-in code does not lose it if the OS terminates the app.
    public private(set) var openedInviteLink: OpenedInviteLink?
    private static let pendingInviteKey = "caper.pendingInvite"
    private static let pendingInviteTTL: TimeInterval = 1800
    @ObservationIgnored private var lastOpenedInvite: (code: String, at: Date)?
    @ObservationIgnored private var placingShare = false
    @ObservationIgnored private var shareRecentsAt: Date?
    @ObservationIgnored private var notificationRouteRevision = 0
    public var previewingChannel: Bool { selectedChannel?.joined == false }
    public var selectedChannel: Channel? { detail?.channels.first { $0.id == selectedChannelID } }
    public var error: String?
    public var busy = false
    public var challengeID: String? {
        didSet {
            if challengeID != oldValue { loginAttemptsRemaining = nil }
            // "Use a different email" (or signing out) starts local UI state over;
            // the server still enforces cooldown and window limits per email.
            if challengeID == nil {
                codesSent = 0
                codeSentAt = nil
                resendsRemaining = CodeResend.maximumResends
                resendAvailableAt = nil
                codeNotice = nil
            }
        }
    }
    /// Remaining code attempts reported by the last rejected verification, as on web.
    public var loginAttemptsRemaining: Int?
    /// Codes emailed for the current email entry: the first plus up to
    /// `CodeResend.maximumResends` resends (see `CodeResend`).
    public private(set) var codesSent = 0
    /// When the latest code was emailed; Resend code waits a minute after each.
    public private(set) var codeSentAt: Date?
    /// Additional codes allowed in the current window (from the server, or client fallback).
    public private(set) var resendsRemaining = CodeResend.maximumResends
    /// When Resend code becomes available again (from the server's cooldown).
    public private(set) var resendAvailableAt: Date?
    /// Status notice for a resent or reused code, shown while there is no error.
    public private(set) var codeNotice: String?
    public var limits: SpaceLimits?
    /// The account's space list has loaded at least once. With no spaces,
    /// the workspace shows web's "Name your space" first-space form.
    public var spacesLoaded = false
    /// True from launch or sign-in until the first space and its conversation
    /// are ready (or fail). The loading screen stays up meanwhile, so launch
    /// goes straight to the restored conversation instead of flashing Browse
    /// and an empty stage. Capped by `restoreLimit` so a slow network never
    /// hides the workspace.
    public private(set) var restoringWorkspace = false
    static let restoreLimit: Duration = .seconds(5)
    public var spacesError: String?
    public var navigationOpen = false {
        didSet { if !navigationOpen { markSelectedDirectRead() } }
    }
    /// Phone-width windows slide Browse over the conversation; wider ones show
    /// both, so an open Browse only hides the conversation on narrow layouts.
    public var narrowLayout = false {
        didSet { if narrowLayout != oldValue { markSelectedDirectRead() } }
    }
    private var browseCoversConversation: Bool { activityShown || (narrowLayout && navigationOpen) }
    public private(set) var unreadSpaces: [UnreadSpace] = []
    public private(set) var feedbackWaiting: Int = 0
    public func channelUnread(_ id: String) -> Bool { unreadSpaces.contains { $0.channels.contains { $0.id == id } } }
    @ObservationIgnored private var unreadRevision = 0
    @ObservationIgnored private var unreadRefreshScheduled = false
    /// Whether the scheduled unread refresh also refetches the DM list.
    @ObservationIgnored private var unreadRefreshDirect = false
    @ObservationIgnored private var channelReads: [String: String] = [:]
    /// The read cursor being sent for each conversation, so overlapping
    /// events don't send the same one twice.
    @ObservationIgnored private var sendingReads: [String: String] = [:]
    /// When each channel's read was last sent. A busy open channel
    /// acknowledges at most once a second, as on the web.
    @ObservationIgnored private var channelReadSentAt: [String: ContinuousClock.Instant] = [:]
    /// The newest read position waiting out that second, by channel.
    @ObservationIgnored private var delayedChannelReads: [String: (spaceID: String, cursor: String)] = [:]
    public var openingSpaceID: String?
    public var openingChannelID: String?
    /// Voice availability by media root ("general" or a channel id); nil while unchecked.
    public private(set) var voiceAvailability: [String: Bool] = [:]
    public private(set) var pendingVoiceChannelID: String?
    public private(set) var pendingVoiceStartedAt: Int64 = 0
    public var navigationError: String?
    public let api: APIClient
    public let whatsNew: WhatsNewModel
    public let chat: ChatModel
    public let voice: VoiceClient
    public let presence: PresenceModel
    public let voicePresence: VoicePresenceModel
    private let preferredInitialSpaceID: String?
    private var generation = 0
    public var accountEpoch: Int { generation }
    private var navigationGeneration = 0
    private var openingForward = false
    private var profileMessageDrafts: [String: ProfileMessageDraft] = [:]
    private var voiceJoinGeneration = 0
    private var peopleRequest = 0
    private var navigationCacheEpoch = 0
    private var spaceCacheEpoch: [String: Int] = [:]
    private var navigationTarget: (space: Space, channelID: String?)?
    private var openingDirectID: String?
    private var directHistoryTask: Task<PreparedNavigation, Error>?
    private struct PreparedNavigation {
        let detail: SpaceDetail?
        let channelID: String?
        let history: ChatHistory?
    }
    private struct PrefetchEntry {
        let id: UUID
        let expires: Date
        let generation: Int
        let task: Task<PreparedNavigation, Error>
    }
    private var prefetches: [String: PrefetchEntry] = [:]
    private var prefetchOrder: [String] = []
    private var visited: [String: PreparedNavigation] = [:]
    private var visitedOrder: [String] = []
    private var lastChannelBySpace: [String: String] = [:]
    /// The live `profiles` (and notifications) feed's socket, open while signed in.
    @ObservationIgnored lazy var profileGateway = Gateway(baseURL: api.baseURL, token: { [api] in await api.authorizationToken() }) { [weak self] state, _ in
        self?.receiveProfileConnection(state)
    }
    private var profileConnection: GatewayState = .disconnected
    /// The account stays connected while a conversation's subscription is replaced.
    /// Only live space presence overrides that connection's local online status.
    public var ownPresence: PresenceStatus? {
        guard account != nil else { return nil }
        // Your own Do Not Disturb shows from your settings (the moon), at once.
        if presence.online, let status = presence.ownStatus, status != .unknown { return status == .dnd ? .online : status }
        return profileConnection == .connected || chat.liveState == .connected ? .online : nil
    }
    /// Keeps opening and closing the feed in order across sign-in and logout.
    @ObservationIgnored private var profileFeedTask: Task<Void, Never>?
    private var directMessageRefreshTask: Task<Void, Never>?
    /// The IANA zone this device last reported for the signed-in account
    /// (docs/media.md, "Scheduled messages"), and the system zone's observer.
    @ObservationIgnored private var reportedTimeZone: String?
    @ObservationIgnored private var timeZoneObserver: NSObjectProtocol?
    @ObservationIgnored private var memoryTrimObserver: NSObjectProtocol?
    /// The account's gateway notifications feed is live: its events refresh
    /// unread state about a second after they happen, so the shell polls
    /// only as a backstop (`shellPollInterval`).
    @ObservationIgnored private(set) var notificationFeedLive = false
    /// Set to cut the poll loop's current wait short.
    @ObservationIgnored private var pollSoon = false
    /// The poll loop's current wait; cancelling it makes the loop look again
    /// (`pollSoon`, a changed interval) instead of waking four times a second.
    @ObservationIgnored private var shellPollWait: Task<Void, Never>?
    /// Periodic shell polling pauses when backgrounded or the Mac window closes;
    /// live desktop notifications still refresh unread state via `scheduleUnreadRefresh`.
    @ObservationIgnored private var shellPollingPaused = false
    @ObservationIgnored private var shellPollingStarted = false
    @ObservationIgnored var shellPollInterval: (live: Duration, offline: Duration) = (.seconds(60), .seconds(15))
    #if os(iOS)
    /// iPhone's notifications feed rides the profiles socket (the Mac's has its own).
    @ObservationIgnored private var notificationFeedID: String?
    @ObservationIgnored private var notificationFeedRefused = false
    #endif
    /// Active with the conversation on screen: the Mac app's window may be
    /// closed while Caper stays active (CaperAppKitApp).
    private(set) var foreground = false
    #if os(macOS)
    @ObservationIgnored private lazy var desktopNotifications = DesktopNotifications(model: self)
    #endif
    @ObservationIgnored private lazy var inputActivity = InputActivity { [weak self] in self?.reportInput() }
    /// Web's membershipRevision: a background reconcile never applies a
    /// snapshot taken while a space or channel change here was running.
    @ObservationIgnored private var membershipChanges = 0
    @ObservationIgnored private var membershipRevision = 0
    @ObservationIgnored private var membershipRefreshing = false
    /// Web's orderRevision: bumped when the rail is rearranged here and again
    /// when its save settles, so a space list fetched across either keeps the
    /// local order instead of the server's older one.
    @ObservationIgnored private var spaceOrderRevision = 0

    /// Where the last opened space/channel is kept across launches.
    @ObservationIgnored private let landingDefaults: UserDefaults

    public init(api: APIClient = APIClient(), preferredInitialSpaceID: String? = nil, landingDefaults: UserDefaults = .standard) {
        self.api = api
        whatsNew = WhatsNewModel(api: api)
        self.preferredInitialSpaceID = preferredInitialSpaceID
        self.landingDefaults = landingDefaults
        if let saved = landingDefaults.dictionary(forKey: Self.pendingInviteKey),
           let link = saved["link"] as? String,
           let savedAt = saved["savedAt"] as? TimeInterval,
           Date().timeIntervalSince1970 - savedAt < Self.pendingInviteTTL,
           let url = URL(string: link),
           InviteLinks.code(opening: url) != nil {
            openedInviteLink = OpenedInviteLink(link: link)
        } else {
            landingDefaults.removeObject(forKey: Self.pendingInviteKey)
        }
        let chatModel = ChatModel(api: api)
        let voiceClient = VoiceClient(api: api)
        chat = chatModel
        voice = voiceClient
        // Share the conversation gateway across member presence and voice
        // rosters (at most 1 chat + 5 presence + 24 voice + 1 visit/DM = 31,
        // under the gateway's 32-subscription limit).
        presence = PresenceModel(api: api, gateway: chatModel.gateway)
        voicePresence = VoicePresenceModel(api: api, gateway: chatModel.gateway)
        visitVoicePresence = VoicePresenceModel(api: api, gateway: chatModel.gateway)
        directCallPresence = VoicePresenceModel(api: api, gateway: chatModel.gateway)
        // Every sequenced event in the open conversation. A read it sends
        // refreshes unread state once acknowledged; an event nobody reads
        // (in the background) leaves that to its notification and the polls.
        chatModel.onReadCursor = { [weak self] in
            self?.markSelectedDirectRead()
        }
        chatModel.onThreadRead = { [weak self] in
            guard let self else { return }
            self.unreadRevision += 1
            self.scheduleUnreadRefresh()
        }
        // A reply from the team can answer a report: refresh the inbox's status.
        chatModel.onMessageSent = { [weak self] in
            guard let self, self.isFeedbackTeam, self.visit != nil || self.feedbackLoaded else { return }
            Task { await self.refreshFeedback() }
            Task { await self.refreshUnreadSpaces() }
        }
        chatModel.viewerAccountID = { [weak self] in self?.account?.id }
        chatModel.spacePermissionBits = { [weak self] id in self?.spaceChannelPermissions(channelID: id) }
        chatModel.draftDefaults = landingDefaults
        chatModel.viewerProfile = { [weak self] in self?.account }
        chatModel.reactionAdded = { [weak self] in self?.refreshQuickReactions() }
        chatModel.profileDirectory = { [weak self] in self?.profileUpdates ?? ProfileDirectory() }
        chatModel.onOpenForward = { [weak self] message in await self?.openForwardedConversation(message) ?? false }
        // A device that moves zones reports its new one.
        timeZoneObserver = NotificationCenter.default.addObserver(forName: .NSSystemTimeZoneDidChange, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                NSTimeZone.resetSystemTimeZone()
                self?.reportTimeZone()
            }
        }
        #if os(macOS) || os(iOS)
        memoryTrimObserver = NotificationCenter.default.addObserver(forName: BackgroundMemoryTrim.notification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.visited.removeAll()
                self.visitedOrder.removeAll()
                for entry in self.prefetches.values { entry.task.cancel() }
                self.prefetches.removeAll()
                self.prefetchOrder.removeAll()
                self.detailCache = nil
                self.directMessagesCache = nil
                self.peopleCache = nil
                self.composerMentionsCache = nil
                self.chat.trimIdleThreads()
            }
        }
        #endif
        // Message link cards ask this account's API and jump like an opened link.
        let cards = MessageLinkCards.shared
        cards.resolve = { [api] target in try await api.messageLink(target) }
        cards.open = { [weak self] url in self?.openMessageLink(url) ?? false }
        chatModel.blockAccount = { [weak self] target in try await self?.block(target) }
        chatModel.unblockAccount = { [weak self] accountID in try await self?.unblock(accountID: accountID) }
        chatModel.onDirectMessageBlocked = { [weak self] in
            let refresh = Task { await self?.refreshBlocks(); await self?.refreshDirectMessages() }
            _ = refresh
        }
        voiceClient.onLeftSpace = { [weak self] spaceID in self?.leftVoice(spaceID: spaceID) }
        chatModel.onAccessRevoked = { [weak self, weak voiceClient] channelID in
            if let channelID, voiceClient?.isActive(channelID: channelID) == true { voiceClient?.leaveImmediately() }
            if let channelID { self?.voicePresence.revoke(channelID: channelID); self?.directCallPresence.revoke(channelID: channelID) }
            if let channelID { self?.invalidateNavigation(spaceID: nil, channelID: channelID) }
            else { self?.clearNavigationCache() }
            // Move off a channel deleted or closed to you now, not at the next membership check.
            self?.refreshMembership()
        }
    }

    isolated deinit {
        if let timeZoneObserver { NotificationCenter.default.removeObserver(timeZoneObserver) }
        if let memoryTrimObserver { NotificationCenter.default.removeObserver(memoryTrimObserver) }
    }

    #if os(macOS)
    /// At launch: notification clicks, including a push that launched Caper,
    /// reach the app from here on.
    public func installNotificationHandling() { desktopNotifications.install() }

    /// The APNs device token, from the app delegate.
    public func registeredForRemoteNotifications(deviceToken: Data) {
        desktopNotifications.registered(deviceToken: deviceToken)
    }
    #endif

    /// Input anywhere in the app: this device was used just now (see `InputActivity`).
    private func reportInput() {
        Task {
            await self.chat.reportActivity()
            await self.profileGateway.reportActivity()
            await self.presence.reportActivity()
            await self.voicePresence.reportActivity()
            await self.visitVoicePresence.reportActivity()
            await self.directCallPresence.reportActivity()
            await self.voice.reportActivity()
        }
    }

    public func start() async {
        inputActivity.start()
        generation += 1
        voiceJoinGeneration += 1
        pendingVoiceChannelID = nil
        voiceAvailability.removeAll()
        await voicePresence.stop()
        clearNavigationCache(); lastChannelBySpace = [:]
        let attempt = generation
        // The space and DM lists need only the stored session: they are asked
        // for beside the account, and used only once it is known and ready.
        let prefetch = await api.isSignedIn ? prefetchWorkspace() : nil
        do {
            let account = try await api.account()
            guard generation == attempt else { prefetch?.cancel(); return }
            self.account = account
            let next: Phase = account == nil ? .signedOut : needsProfile ? .onboarding : .ready
            if next == .ready { restoringWorkspace = true }
            phase = next
            // A push tapped while signed out never opens for whoever signs in next.
            if account == nil { pendingNotificationRoute = nil }
            if phase == .ready { await openWorkspace(generation: attempt, prefetch: prefetch) }
            else { prefetch?.cancel() }
        } catch {
            prefetch?.cancel()
            guard generation == attempt else { return }
            self.error = FriendlyError.message(for: error); phase = .signedOut
        }
    }

    public func requestCode(email: String) async {
        let attempt = generation
        let wasResend = self.challengeID != nil
        await work(generation: attempt, keepError: true) {
            let challenge: EmailChallenge
            do { challenge = try await self.api.requestCode(email: email) }
            catch let api as APIError where api.status == 429 {
                // Limited: no code was created, so the step stays as it is. On
                // the code step, Resend code waits out the server's wait.
                if self.generation == attempt, wasResend, self.challengeID != nil,
                   let seconds = api.retryAfterSeconds, seconds > 0 {
                    self.resendsRemaining = 0
                    self.resendAvailableAt = Date().addingTimeInterval(TimeInterval(seconds))
                    self.codeNotice = nil
                }
                throw UserFacingError(message: CodeResend.limitedMessage(retryAfterSeconds: api.retryAfterSeconds))
            }
            catch { throw Self.loginFailure(error) }
            guard self.generation == attempt else { return }
            self.error = nil
            let now = Date()
            let cooldown = TimeInterval(max(0, challenge.resendAfterSeconds ?? Int(CodeResend.wait)))
            let remaining = max(0, challenge.resendsRemaining ?? (wasResend ? self.resendsRemaining - 1 : CodeResend.maximumResends))
            let reused = challenge.reused == true
            self.challengeID = challenge.challengeId
            self.loginAttemptsRemaining = nil
            if !reused { self.codesSent += 1 }
            self.codeSentAt = now
            self.resendAvailableAt = cooldown > 0 ? now.addingTimeInterval(cooldown) : nil
            self.resendsRemaining = remaining
            self.codeNotice = CodeResend.notice(reused: reused, wasResend: wasResend, resendsRemaining: remaining, cooldown: cooldown)
        }
    }

    public func verify(code: String) async {
        guard let challengeID else { return }
        generation += 1
        voiceJoinGeneration += 1
        pendingVoiceChannelID = nil
        voiceAvailability.removeAll()
        await voicePresence.stop()
        clearNavigationCache(); lastChannelBySpace = [:]
        let attempt = generation
        await work(generation: attempt, keepError: true) {
            let account: Account
            do { account = try await self.api.verify(challengeId: challengeID, code: code) }
            catch {
                if self.generation == attempt, let api = error as? APIError, api.status == 401 {
                    self.loginAttemptsRemaining = api.attemptsRemaining
                }
                throw Self.loginFailure(error)
            }
            guard self.generation == attempt else { return }
            self.error = nil
            self.account = account
            let next: Phase = self.needsProfile ? .onboarding : .ready
            if next == .ready { self.restoringWorkspace = true }
            self.phase = next
            if self.phase == .ready { await self.openWorkspace(generation: attempt) }
        }
    }

    public func saveProfile(username: String, displayName: String) async {
        guard !busy else { return }
        if let validation = ProfileValidation.error(username: username, displayName: displayName, saved: account?.displayName) {
            error = validation
            return
        }
        let onboarding = phase != .ready
        if onboarding {
            generation += 1
            clearNavigationCache(); lastChannelBySpace = [:]
        }
        let attempt = generation
        await work(generation: attempt) {
            let account: Account
            do { account = try await self.api.updateProfile(username: username, displayName: displayName) }
            catch {
                let status = (error as? APIError)?.status
                throw UserFacingError(message: status == 409 ? "That username is already taken."
                    : status == 400 ? "Check the username and display name requirements."
                    : "Your profile could not be saved. Please try again.")
            }
            guard self.generation == attempt else { return }
            self.account = account
            self.phase = .ready
            if onboarding { await self.loadSpaces(); self.startDirectMessageRefresh() }
            else { self.refreshOwnIdentity(account) }
        }
    }

    /// The editor publishes names and its private avatar together. Failed saves
    /// leave both the draft and the current global account untouched.
    public func saveProfile(draft: ProfileEditDraft) async throws {
        guard !busy, account?.id == draft.baseline.id else { throw CancellationError() }
        let attempt = generation
        busy = true
        defer { busy = false }
        let updated = try await draft.save(api: api) {
            guard self.generation == attempt, self.account?.id == draft.baseline.id else { throw CancellationError() }
        }
        guard generation == attempt, account?.id == draft.baseline.id, updated.id == draft.baseline.id else { throw CancellationError() }
        account = updated
        refreshOwnIdentity(updated)
    }

    /// Own profile refresh (docs/media.md): retained self identities read
    /// `account` (members, invitations, self-DMs, authors, pins, threads,
    /// forwards, replies, reactions, profile cards, the voice roster); the
    /// open conversation's session author and self-DM title follow it here
    /// without reopening chat or touching drafts.
    private func refreshOwnIdentity(_ account: Account) {
        chat.updateAuthor(account: account)
        if selectedDirectMessage?.peer?.id == account.id {
            chat.channelName = account.displayName ?? chat.channelName
        }
    }

    /// Uploads a prepared picture as the account's profile picture. The
    /// server applies it on completion; the returned account then replaces
    /// the signed-in identity everywhere in this client.
    public func changeAvatar(_ picture: PreparedPicture) async throws {
        guard let current = account else { return }
        let attempt = generation
        let updated = try await ProfilePictureUploader.uploadAvatar(picture, api: api)
        guard generation == attempt, account?.id == current.id, updated.id == current.id else { throw CancellationError() }
        account = updated
        refreshOwnIdentity(updated)
    }

    /// A retained member as currently known: someone's live profile update,
    /// then your own account for your own row.
    public func profiled(_ member: Member) -> Member { profileUpdates.apply(member).withProfile(account) }

    /// A request whose result lists people's current profiles. They become
    /// the newest known state for those IDs, repairing any missed
    /// `profile.updated`, unless an event for someone arrived meanwhile.
    private func fetchingProfiles<T>(since started: ProfileDirectory.Mark? = nil, _ request: () async throws -> T,
                                     people: (T) -> [Person]) async throws -> T {
        let mark = started ?? profileUpdates.mark
        let value = try await request()
        var next = profileUpdates
        next.recordFetched(people(value), since: mark)
        if next != profileUpdates {
            profileUpdates = next
            refreshDirectTitle()
        }
        return value
    }

    /// An open DM is titled with the other person's name: a repaired profile
    /// (a missed `profile.updated`) renames its header too, not only its row.
    /// A group keeps the title the server gave it (its name or members' names).
    private func refreshDirectTitle() {
        guard let conversation = selectedDirectMessage, chat.channelID == conversation.id,
              chat.channelName != conversation.title, !conversation.title.isEmpty else { return }
        chat.channelName = conversation.title
    }

    /// Opens (or reopens after sign-in) the live `profiles` feed. An older
    /// gateway without it leaves things as they were: changes then show on
    /// the next load, as before.
    private func startProfileUpdates() {
        let gateway = profileGateway, previous = profileFeedTask
        let handler: Gateway.Handler = { [weak self] event in self?.receiveProfileFeed(event) }
        #if os(iOS)
        let notifications: Gateway.Handler = { [weak self] event in self?.receiveNotificationFeed(event) }
        #endif
        profileFeedTask = Task { [weak self] in
            await previous?.value
            await gateway.subscribeProfiles(handler: handler)
            #if os(iOS)
            let id = await gateway.subscribeNotifications(handler: notifications)
            self?.notificationFeedID = id
            #endif
        }
    }

    #if os(iOS)
    /// Only unread state: alerts come from APNs.
    private func receiveNotificationFeed(_ event: [String: Any]) {
        guard account != nil else { return }
        switch event["type"] as? String {
        case "notification.created":
            scheduleUnreadRefresh()
            // A DM call ringing you: the in-app incoming-call card (its push may follow).
            receiveIncomingCall(event)
        // A reaction, a held-back message or a read elsewhere: counts only.
        case "inbox.changed": scheduleUnreadRefresh()
        case "subscription.error": notificationFeedRefused = true; notificationFeedChanged(live: false)
        case "ready": notificationFeedRefused = false; notificationFeedChanged(live: profileConnection == .connected)
        default: break
        }
    }
    #endif

    private func stopProfileUpdates() {
        profileConnection = .disconnected
        profileUpdates = ProfileDirectory()
        notificationFeedChanged(live: false)
        let gateway = profileGateway, previous = profileFeedTask
        #if os(iOS)
        let notifications = notificationFeedID; notificationFeedID = nil
        #endif
        profileFeedTask = Task {
            await previous?.value
            await gateway.unsubscribe(Gateway.profilesSubscriptionID)
            #if os(iOS)
            if let notifications { await gateway.unsubscribe(notifications) }
            #endif
        }
    }

    /// Reports this device's IANA zone once the profiles feed is live and whenever it changes, so
    /// people scheduling a message for this account see their time. A device
    /// without an IANA zone sends nothing; a failed report goes again next time.
    func reportTimeZone() {
        guard let account, let zone = ScheduleTime.reportableZone(TimeZone.current.identifier), zone != reportedTimeZone else { return }
        reportedTimeZone = zone
        let api = self.api, accountID = account.id
        Task { [weak self] in
            do { try await api.setTimeZone(zone) }
            catch { if let self, self.account?.id == accountID, self.reportedTimeZone == zone { self.reportedTimeZone = nil } }
        }
    }

    func receiveProfileConnection(_ state: GatewayState) {
        guard account != nil else { return }
        profileConnection = state
        #if os(iOS)
        if state != .connected { notificationFeedRefused = false }
        notificationFeedChanged(live: state == .connected && notificationFeedID != nil && !notificationFeedRefused)
        #endif
    }

    /// The shell poll loop's next wait, or nil once it should poll: its
    /// interval is over, `pollSoon` cut it short, or the session changed.
    /// One sleep for the rest of the interval, which
    /// `notificationFeedChanged` cancels to have it look again.
    private func nextShellPollWait(attempt: Int, since started: ContinuousClock.Instant) -> Task<Void, Never>? {
        guard generation == attempt, !pollSoon, !shellPollingPaused else { return nil }
        let interval = notificationFeedLive ? shellPollInterval.live : shellPollInterval.offline
        let left = interval - (ContinuousClock.now - started)
        guard left > .zero else { return nil }
        let wait = Task { _ = try? await Task.sleep(for: left) }
        shellPollWait = wait
        return wait
    }

    /// The notifications feed went live or dropped. Coming back refreshes the
    /// shell once, for whatever happened while it was down.
    func notificationFeedChanged(live: Bool) {
        guard live != notificationFeedLive else { return }
        notificationFeedLive = live
        if live, account != nil { pollSoon = true }
        // Dropping shortens the backstop's interval; coming back polls now.
        shellPollWait?.cancel()
    }

    func receiveProfileFeed(_ raw: [String: Any]) {
        guard account != nil, let event = ProfileFeedEvent.parse(raw) else { return }
        switch event {
        case .person(let person): applyProfileUpdate(person)
        case .space(let space): applySpaceUpdate(space)
        case .spacePermissions(let spaceID): applySpacePermissions(spaceID)
        case .directUpdated:
            Task { await refreshDirectMessages() }
        case .readUpdated(let spaceID, _, let threadRootID):
            Task {
                if spaceID == nil && threadRootID == nil { await refreshDirectMessages() }
                await refreshUnreadSpaces()
                if threadRootID != nil { await chat.refreshUnreadThreads() }
            }
        case .notificationRetracted(let messageID): retractNotification?(messageID)
        case .notificationsUpdated(let settings): applyNotificationsUpdate(settings)
        case .draftUpdated(let draft): chat.receiveServerDraft(draft)
        case .scheduledUpdated(let scheduled): chat.receiveScheduled(scheduled)
        case .ready:
            // Startup and every reconnect: a report that failed goes again.
            reportTimeZone()
            Task { await chat.reloadServerDrafts() }
            Task { await chat.reloadScheduledMessages() }
        }
    }

    /// `profile.updated`: your own account (changed on another device) runs
    /// the own-profile refresh; anyone else's newest name, username and
    /// picture overlay every retained copy of them. Text and cursors stay.
    func applyProfileUpdate(_ person: Person) {
        guard let current = account else { return }
        if person.id == current.id {
            let updated = current.applying(person)
            guard updated != current else { return }
            account = updated
            refreshOwnIdentity(updated)
            return
        }
        profileUpdates.record(person)
        // An open DM is titled with the other person's name.
        if selectedDirectMessage?.peer?.id == person.id { chat.channelName = person.displayName }
    }

    /// `space.updated`: the space's name and icon in the rail, invitations,
    /// the open space and remembered navigation, and its name on a feedback
    /// visit and inbox rows. Spaces you don't have are ignored.
    func applySpaceUpdate(_ update: Space) {
        guard spaces.contains(where: { $0.id == update.id }) || invitations.contains(where: { $0.id == update.id })
                || detailSnapshot?.space.id == update.id || notificationInvitation?.id == update.id
                || visit?.spaceID == update.id || feedbackReportSnapshots.contains(where: { $0.space?.id == update.id }) else { return }
        visit = visit?.applying(update)
        feedbackReportSnapshots = feedbackReportSnapshots.map { $0.applying(update) }
        spaces = spaces.map { $0.applying(update) }
        invitations = invitations.map { $0.applying(update) }
        notificationInvitation = notificationInvitation?.applying(update)
        detailSnapshot = detailSnapshot?.applying(update)
        visited = visited.mapValues { PreparedNavigation(detail: $0.detail?.applying(update), channelID: $0.channelID, history: $0.history) }
        chat.renameSpace(id: update.id, name: update.name)
    }

    /// `space.permissions`: roles, member roles, overwrites or grants changed
    /// in a space you have. Reload the spaces list and the open space for
    /// fresh bits; a channel you can no longer see closes as on any refresh.
    func applySpacePermissions(_ spaceID: String) {
        guard spaces.contains(where: { $0.id == spaceID }) || detailSnapshot?.space.id == spaceID else { return }
        invalidateNavigation(spaceID: spaceID)
        if detailSnapshot?.space.id == spaceID { viewerRoleIDs = nil }
        Task { await reconcileMembership() }
    }

    /// Back to the same saved mascot everywhere.
    public func removeAvatar() async throws {
        guard let current = account else { return }
        let attempt = generation
        let updated = try await api.removeAvatar()
        guard generation == attempt, account?.id == current.id, updated.id == current.id else { throw CancellationError() }
        account = updated
        refreshOwnIdentity(updated)
    }

    public func regenerateAvatar() async throws {
        guard let current = account, current.avatarAsset == nil else { throw CancellationError() }
        let attempt = generation
        let updated: Account
        do { updated = try await api.regenerateAvatar() }
        catch let failure as APIError where failure.status == 409 {
            if let refreshed = try? await api.account(), generation == attempt,
               account?.id == current.id, refreshed.id == current.id {
                account = refreshed
                refreshOwnIdentity(refreshed)
            }
            throw failure
        }
        guard generation == attempt, account?.id == current.id, updated.id == current.id else { throw CancellationError() }
        account = updated
        refreshOwnIdentity(updated)
    }

    public func avatarHistory(cursor: String?) async throws -> AvatarHistory {
        let attempt = generation
        let result = try await api.avatarHistory(cursor: cursor)
        guard generation == attempt, account != nil else { throw CancellationError() }
        return result
    }

    public func selectAvatar(_ asset: String, expected: String?) async throws {
        guard let current = account else { throw CancellationError() }
        let attempt = generation
        let updated: Account
        do { updated = try await api.selectAvatar(avatarAsset: asset, expectedAvatarAsset: expected) }
        catch let failure as APIError where failure.status == 409 {
            if let refreshed = try? await api.account(), generation == attempt,
               account?.id == current.id, refreshed.id == current.id {
                account = refreshed
                refreshOwnIdentity(refreshed)
            }
            throw failure
        }
        guard generation == attempt, account?.id == current.id, updated.id == current.id else { throw CancellationError() }
        account = updated
        refreshOwnIdentity(updated)
    }

    public func logout() async {
        // Opt out synchronously. Session revocation handles server cleanup;
        // optional provider/network work must never hold the signed-in UI open.
        disablePushLocally?()
        pushEnabled = false; pushAvailable = false
        generation += 1
        voiceJoinGeneration += 1
        pendingVoiceChannelID = nil
        voiceAvailability.removeAll()
        clearNavigationCache(); lastChannelBySpace = [:]
        voice.leaveImmediately()
        directMessageRefreshTask?.cancel(); directMessageRefreshTask = nil
        shellPollWait?.cancel(); shellPollWait = nil
        shellPollingStarted = false
        profileMessageDrafts.values.forEach { $0.discard() }
        profileMessageDrafts = [:]
        activityExpanded = [:]
        stopProfileUpdates()
        reportedTimeZone = nil
        account = nil; spaces = []; invitations = []; pendingMembers = []; detail = nil
        notificationInvitation = nil; notificationChannelInvitation = nil
        officialSpaceOffer = nil; spaceNoticeClear?.cancel(); spaceNoticeClear = nil; spaceNotice = nil
        directMessages = []; directMessagesError = nil; selectedDirectMessageID = nil; people = nil; messageRequestsOpen = nil
        blockedAccounts = []; blockedIDs = []; blocksLoaded = false; blocksError = nil
        directMessagePrivacy = nil; privacyError = nil; chat.setBlockedAuthors([])
        typingStatus = nil; typingStatusError = nil; typingStatusSaving = false
        clearFeedbackState()
        clearNotificationState()
        spacesLoaded = false; spacesError = nil
        selectedSpaceID = nil; selectedChannelID = nil; challengeID = nil
        navigationGeneration += 1
        navigationTarget = nil; navigationError = nil
        openingSpaceID = nil; openingChannelID = nil
        limits = nil; navigationOpen = false; restoringWorkspace = false
        openedInviteLink = nil; lastOpenedInvite = nil
        landingDefaults.removeObject(forKey: Self.pendingInviteKey)
        dismissIncomingCall(); rungCalls = []
        MessageLinkCards.shared.clear()
        ShareInbox.saveRecents(nil); shareRecentsAt = nil
        busy = false; phase = .signedOut
        async let revoke: Void = api.logout()
        await chat.stop(discardingDrafts: true)
        await presence.stop()
        await voicePresence.stop()
        do { try await revoke } catch { self.error = FriendlyError.message(for: error) }
    }

    /// The launch's space and DM list requests, started together.
    struct WorkspacePrefetch: Sendable {
        let spaces: Task<SpacesResponse, Error>
        let directMessages: Task<[DirectMessageConversation], Error>
        /// Profiles known when the DM list was requested.
        let mark: ProfileDirectory.Mark
        func cancel() { spaces.cancel(); directMessages.cancel() }
    }

    private func prefetchWorkspace() -> WorkspacePrefetch {
        let api = api
        return WorkspacePrefetch(spaces: Task { try await api.spaces() },
                                 directMessages: Task { try await api.directMessages() },
                                 mark: profileUpdates.mark)
    }

    /// The first space list, its landing conversation, drafts, scheduled
    /// messages, capabilities and recent thumbnails, behind the loading screen.
    private func openWorkspace(generation attempt: Int, prefetch: WorkspacePrefetch? = nil) async {
        let requests = prefetch ?? prefetchWorkspace()
        let limit = Task { [weak self] in
            try? await Task.sleep(for: Self.restoreLimit)
            guard !Task.isCancelled, let self, self.generation == attempt else { return }
            self.restoringWorkspace = false
        }
        let chatSessionName = account?.displayName ?? "Guest"
        let sessionTask = Task { [api] in _ = try? await api.chatSession(name: chatSessionName) }
        let draftsTask = Task { await chat.reloadServerDrafts() }
        let scheduledTask = Task { await chat.reloadScheduledMessages() }
        let uploadsTask = Task { await chat.checkUploadAvailability() }
        let klipyTask = Task { await chat.checkKlipyAvailability() }
        await loadSpaces(prefetched: requests.spaces)
        guard generation == attempt, account != nil else {
            limit.cancel()
            requests.cancel()
            sessionTask.cancel()
            draftsTask.cancel()
            scheduledTask.cancel()
            uploadsTask.cancel()
            klipyTask.cancel()
            return
        }
        await draftsTask.value
        await scheduledTask.value
        await uploadsTask.value
        await klipyTask.value
        guard generation == attempt, account != nil else { limit.cancel(); requests.cancel(); return }
        if restoringWorkspace {
            await preloadLandingConversation(generation: attempt)
        }
        limit.cancel()
        guard generation == attempt, account != nil else { requests.cancel(); return }
        restoringWorkspace = false
        startDirectMessageRefresh(prefetched: requests)
        refreshShareRecents(force: true)
        receiveShares()
        await openPendingMessageLink()
    }

    /// Preloads the landing conversation's visible thumbnails, link-embed images,
    /// author pictures, message link cards and restored draft link preview so
    /// the first revealed frame has zero layout or image pop-in.
    private func preloadLandingConversation(generation attempt: Int) async {
        let recent = Array(chat.displayedChannelMessages.suffix(12))
        let chatModel = chat
        #if os(macOS)
        let scale = NSScreen.main?.backingScaleFactor ?? 2
        #elseif canImport(UIKit)
        let scale = UIScreen.main.scale
        #else
        let scale: CGFloat = 2
        #endif
        let avatarPixels = ProfilePicturePolicy.displayPixelSize(points: 34, scale: scale)

        var embedURLs: [URL] = []
        var seenEmbedURLs: Set<String> = []
        var avatars: [CaperPicture] = []
        var seenAvatars: Set<String> = []
        var attachments: [ChatAttachment] = []
        var seenAttachments: Set<String> = []

        func addEmbedURL(_ raw: String?) {
            guard let url = LinkEmbeds.openableURL(raw), seenEmbedURLs.insert(url.absoluteString).inserted else { return }
            embedURLs.append(url)
        }

        for message in recent where !message.isDeleted {
            if let picture = message.author.avatarPicture, seenAvatars.insert(picture.asset).inserted {
                avatars.append(picture)
            }
            for attachment in message.content.attachments ?? []
            where !attachment.unavailable && !attachment.spoiler && attachment.status != .failed
                  && (attachment.kind == .image || attachment.kind == .video)
                  && seenAttachments.insert(attachment.id).inserted {
                attachments.append(attachment)
            }
            for embed in message.content.embeds ?? [] {
                if let thumb = embed.thumbnail { addEmbedURL(thumb.url) }
                for block in embed.blocks {
                    switch block {
                    case .author(let author): addEmbedURL(author.icon)
                    case .images(let images):
                        for item in images.items { addEmbedURL(item.url) }
                    case .video(let video): addEmbedURL(video.poster)
                    case .player(let player): addEmbedURL(player.poster)
                    case .title, .text, .footer: break
                    }
                }
            }
        }

        let work = Task { [weak self] in
            await withTaskGroup(of: Void.self) { group in
                for attachment in attachments.prefix(8) {
                    group.addTask { _ = await loadAttachmentImage(attachment, preview: true, chat: chatModel) }
                }
                for url in embedURLs.prefix(12) {
                    let key = "embed:1200:\(url.absoluteString)"
                    group.addTask { _ = try? await AttachmentImageLoader.shared.load(key: key, url: url, maxPixelSize: 1200) }
                }
                for picture in avatars.prefix(12) {
                    group.addTask { _ = await ProfilePictureLoader.shared.load(asset: picture.asset, url: picture.url, pixelSize: avatarPixels) }
                }
                if !recent.isEmpty {
                    group.addTask { await MessageLinkCards.shared.preload(messages: recent) }
                }
                group.addTask {
                    await chatModel.loadComposerLinkPreview(inThread: false, immediate: true)
                    if let raw = await MainActor.run(body: { chatModel.draftLinkPreview(inThread: false)?.compactImage }),
                       let url = LinkEmbeds.openableURL(raw) {
                        let key = "embed:168:\(url.absoluteString)"
                        _ = try? await AttachmentImageLoader.shared.load(key: key, url: url, maxPixelSize: 168)
                    }
                }
                await group.waitForAll()
            }
            _ = self
        }
        let budget = Task {
            try? await Task.sleep(for: .milliseconds(1500))
            work.cancel()
        }
        await work.value
        budget.cancel()
        guard generation == attempt else { return }
    }

    public func loadSpaces() async { await loadSpaces(prefetched: nil) }

    /// Rearranges the rail to `ids` (every space, top to bottom) at once, then
    /// saves the order for the account; a failed save keeps the local order
    /// and says so.
    public func reorderSpaces(_ ids: [String]) {
        guard account != nil else { return }
        let byID = Dictionary(spaces.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let next = ids.compactMap { byID[$0] }
        guard next.count == spaces.count, Set(next.map(\.id)).count == next.count, next != spaces else { return }
        spaceOrderRevision += 1
        spaces = next
        let attempt = generation
        let saved = next.filter { $0.demo != true }.map(\.id)
        Task { [weak self] in
            guard let self else { return }
            do { try await self.api.orderSpaces(saved) } catch {
                if self.generation == attempt { self.error = "Couldn't save the new order of your spaces." }
            }
            if self.generation == attempt { self.spaceOrderRevision += 1 }
        }
    }

    /// Moves a space one place up (-1) or down (+1), as Option+Arrow and the
    /// accessibility actions do; false when it can't move that way.
    @discardableResult
    public func moveSpace(_ id: String, by step: Int) -> Bool {
        guard account != nil, let index = spaces.firstIndex(where: { $0.id == id }), spaces[index].demo != true,
              spaces.indices.contains(index + step), spaces[index + step].demo != true else { return false }
        reorderSpaces(SpaceOrder.moving(spaces.map(\.id), from: index, to: index + step))
        return true
    }

    /// A fetched space list, unless the rail was rearranged here since
    /// `order` was read: then the fetched spaces in the local order.
    private func fetchedSpaces(_ fetched: [Space], order: Int) -> [Space] {
        order == spaceOrderRevision ? fetched : SpaceOrder.keeping(fetched, orderOf: spaces.map(\.id))
    }

    private func loadSpaces(prefetched: Task<SpacesResponse, Error>?) async {
        guard account != nil else { prefetched?.cancel(); return }
        let attempt = generation
        let order = spaceOrderRevision
        spacesError = nil
        await work(generation: attempt) {
            let response: SpacesResponse
            do {
                if let prefetched { response = try await prefetched.value }
                else { response = try await self.api.spaces() }
            } catch {
                if self.generation == attempt { self.spacesError = FriendlyError.message(for: error) }
                throw error
            }
            guard self.generation == attempt else { return }
            self.limits = response.limits
            self.spaces = self.fetchedSpaces(response.spaces, order: order)
            self.invitations = response.invitations
            self.spacesLoaded = true
            self.checkOfficialSpaceOffer(generation: attempt)
            // A tapped push opens its channel instead of the usual space.
            let route = self.pendingNotificationRoute
            self.pendingNotificationRoute = nil
            if case let .channel(spaceID, channelID)? = route,
               let space = self.spaces.first(where: { $0.id == spaceID }) {
                await self.navigate(space: space, channelID: channelID)
                return
            }
            // Launch reopens the last space and channel, as web does, instead of
            // the first joined channel (iOS often relaunches a closed app).
            let saved = self.selectedSpaceID == nil ? self.account.flatMap { SpaceLanding.load(accountID: $0.id, defaults: self.landingDefaults) } : nil
            if let id = SpaceLanding.initialSpaceID(spaceIDs: self.spaces.map(\.id), selected: self.selectedSpaceID,
                                                    preferred: self.preferredInitialSpaceID, saved: saved),
               let selected = self.spaces.first(where: { $0.id == id }) {
                if let saved, saved.spaceID == id, let channelID = saved.channelID, self.lastChannelBySpace[id] == nil {
                    // Only a still-joined channel is reopened; navigate checks that.
                    self.lastChannelBySpace[id] = channelID
                }
                await self.navigate(space: selected, channelID: nil)
            }
            if case let .direct(conversationID)? = route, self.generation == attempt {
                await self.openDirectMessage(id: conversationID)
            }
            if case let .feedback(target)? = route, self.generation == attempt {
                await self.openFeedback(target)
            }
            if case .invitation? = route, let route, self.generation == attempt {
                await self.open(route)
            }
        }
    }

    public func select(space: Space) async {
        // Choosing the space already shown keeps it, as Android and web do:
        // reopening it would refetch and redraw the whole workspace.
        if selectedSpaceID == space.id, detail?.space.id == space.id, selectedDirectMessageID == nil,
           visit == nil, !chat.isPreview, !chat.loadFailed {
            if navigationTarget != nil || openingDirectID != nil {
                navigationGeneration += 1
                navigationTarget = nil
                directHistoryTask?.cancel(); directHistoryTask = nil; openingDirectID = nil
                openingSpaceID = nil; openingChannelID = nil
                navigationError = nil
            }
            if !narrowLayout { navigationOpen = false }
            return
        }
        await navigate(space: space, channelID: nil)
    }

    public func select(channel: Channel) async {
        guard let space = detail?.space else { return }
        // Chat that closed under it (deleted, or access removed) opens it again.
        if selectedSpaceID == space.id, selectedChannelID == channel.id, chat.channelID == channel.id,
           selectedDirectMessageID == nil, chat.isPreview == !channel.joined {
            // The displayed conversation remains usable while another target
            // opens. Clicking it cancels that transition, not the live chat.
            // Notes creation keeps the current chat visible while `busy`.
            if navigationTarget != nil || openingDirectID != nil || busy {
                navigationGeneration += 1
                navigationTarget = nil
                directHistoryTask?.cancel(); directHistoryTask = nil; openingDirectID = nil
                openingSpaceID = nil; openingChannelID = nil
                navigationError = nil
            }
            navigationOpen = false
            return
        }
        if openingSpaceID == space.id, openingChannelID == channel.id { return }
        await navigate(space: space, channelID: channel.id)
    }

    public func refreshDirectMessages() async { await refreshDirectMessages(prefetched: nil) }

    private func refreshDirectMessages(prefetched: WorkspacePrefetch?) async {
        guard account != nil else { return }
        let attempt = generation
        do {
            let conversations = try await fetchingProfiles(since: prefetched?.mark, { () async throws -> [DirectMessageConversation] in
                if let prefetched { return try await prefetched.directMessages.value }
                return try await api.directMessages()
            }, people: { $0.flatMap(\.profiles) })
            guard generation == attempt, account != nil else { return }
            let wasRequest = selectedDirectMessage?.status == .incoming
            if directMessages != conversations { directMessages = conversations }
            if directMessagesError != nil { directMessagesError = nil }
            // Accepted elsewhere (or by sending from an older client): reopen it
            // with a chat session so the composer works.
            if wasRequest, let selected = selectedDirectMessage, selected.status != .incoming {
                await select(directMessage: selected)
            }
        } catch is CancellationError {} catch {
            guard generation == attempt else { return }
            directMessagesError = FriendlyError.message(for: error)
        }
    }

    /// Refreshes DM `@` candidates. Failure is silent: suggestions keep the
    /// last list, or fall back to the DM peer when none has loaded.
    public func refreshPeople() async {
        guard account != nil else { return }
        let attempt = generation
        peopleRequest += 1
        let request = peopleRequest
        do {
            let loaded = try await fetchingProfiles({ try await api.people() }, people: { $0 })
            guard generation == attempt, peopleRequest == request, account != nil else { return }
            people = loaded
        } catch {}
    }

    public func lookupDirectPerson(username: String) async throws -> Person? {
        guard account != nil else { return nil }
        let attempt = generation
        do {
            let person = try await api.lookupDirectPerson(username: username)
            guard generation == attempt, account != nil else { return nil }
            return person
        } catch {
            guard generation == attempt else { return nil }
            throw error
        }
    }

    public func createDirectMessage(username: String) async throws -> Bool {
        let exact = username.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !exact.isEmpty, account != nil, !busy else { return false }
        let attempt = generation
        navigationGeneration += 1
        let navigation = navigationGeneration
        busy = true
        defer { if generation == attempt { busy = false } }
        do {
            let conversation = try await api.createDirectMessage(username: exact)
            guard generation == attempt else { return false }
            if let index = directMessages.firstIndex(where: { $0.id == conversation.id }) { directMessages[index] = conversation }
            else { directMessages.append(conversation) }
            if navigationGeneration == navigation { await select(directMessage: conversation) }
            return generation == attempt
        } catch {
            guard generation == attempt else { return false }
            throw error
        }
    }

    // MARK: Group DMs (docs/media.md, "Group DMs")

    /// The group you're in whose members are exactly you and `accountIDs`, so
    /// New message can offer it before starting another.
    public func existingGroup(with accountIDs: [String]) -> DirectMessageConversation? {
        guard let account else { return nil }
        let wanted = Set(accountIDs + [account.id])
        return directMessages.first { conversation in
            conversation.group.map { Set($0.members.map(\.id)) == wanted } ?? false
        }
    }

    /// Starts a group with two or more other people and opens it, or reopens
    /// one with exactly them unless `separate`.
    public func createGroupDirectMessage(usernames: [String], separate: Bool = false) async throws -> Bool {
        guard usernames.count >= 2, account != nil, !busy else { return false }
        let attempt = generation
        navigationGeneration += 1
        let navigation = navigationGeneration
        busy = true
        defer { if generation == attempt { busy = false } }
        do {
            let conversation = try await fetchingProfiles({ try await api.createGroupDirectMessage(usernames: usernames, separate: separate) },
                                                          people: { $0.profiles })
            guard generation == attempt else { return false }
            replaceDirectMessage(conversation)
            if navigationGeneration == navigation { await select(directMessage: conversation) }
            return generation == attempt
        } catch {
            guard generation == attempt else { return false }
            throw error
        }
    }

    /// Any member renames a group; an empty name shows the members' names again.
    public func renameGroup(id: String, name: String) async throws {
        let attempt = generation
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let updated = try await api.renameGroup(id: id, name: trimmed.isEmpty ? nil : trimmed)
        guard generation == attempt else { throw CancellationError() }
        replaceGroup(updated)
    }

    /// Any member adds people they have an accepted DM with.
    public func addGroupMembers(id: String, usernames: [String]) async throws {
        let attempt = generation
        let updated = try await fetchingProfiles({ try await api.addGroupMembers(id: id, usernames: usernames) }, people: { $0.profiles })
        guard generation == attempt else { throw CancellationError() }
        replaceGroup(updated)
    }

    /// The owner removes someone else (the server refuses anyone else's request).
    public func removeGroupMember(id: String, accountID: String) async throws {
        guard let account, accountID != account.id else { return }
        let attempt = generation
        try await api.removeGroupMember(id: id, accountID: accountID)
        guard generation == attempt else { throw CancellationError() }
        guard let current = directMessages.first(where: { $0.id == id }), let group = current.group else { return }
        replaceGroup(current.with(peer: nil, group: group.with(members: group.members.filter { $0.id != accountID })))
    }

    /// Leaves a group: it leaves the list and, when open, the view. Your
    /// messages stay, and anyone in it can add you back.
    public func leaveGroup(id: String) async throws {
        guard let account else { return }
        let attempt = generation
        try await api.removeGroupMember(id: id, accountID: account.id)
        guard generation == attempt else { throw CancellationError() }
        invalidateNavigation(channelID: id)
        directMessages.removeAll { $0.id == id }
        guard selectedDirectMessageID == id else { return }
        selectedDirectMessageID = nil
        if let space = detail?.space, detail?.channels.contains(where: \.joined) == true {
            await navigate(space: space, channelID: nil)
        } else {
            await chat.stop()
        }
        navigationOpen = true
    }

    /// A group's new name or members; the open group's header follows.
    private func replaceGroup(_ conversation: DirectMessageConversation) {
        replaceDirectMessage(conversation)
        if selectedDirectMessageID == conversation.id, chat.channelID == conversation.id, !conversation.title.isEmpty {
            chat.channelName = conversation.title
        }
    }

    func profileMessageDraft(personID: String) -> ProfileMessageDraft {
        if let draft = profileMessageDrafts[personID] { return draft }
        let draft = ProfileMessageDraft()
        profileMessageDrafts[personID] = draft
        return draft
    }

    func profileMessageDraft(person: MentionCardPerson) -> ProfileMessageDraft {
        let draft = profileMessageDraft(personID: person.id)
        draft.prepareUploads = { [weak self, weak draft] in
            guard let self, let draft else { throw CancellationError() }
            let conversation = try await self.profileDestination(person: person, draft: draft)
            _ = try await draft.upload(channelID: conversation.id, api: self.api)
        }
        return draft
    }

    private func profileDestination(person: MentionCardPerson, draft: ProfileMessageDraft) async throws -> DirectMessageConversation {
        let attempt = generation
        guard account != nil, !person.isSelf, let username = person.username else { throw CancellationError() }
        guard !blockedIDs.contains(person.id) else { throw APIError(status: 403, message: "This person is blocked.", code: "dm_blocked") }
        let conversation: DirectMessageConversation
        if let known = directMessages.first(where: { $0.peer?.id == person.id }) ?? draft.conversation { conversation = known }
        else {
            let conversations = try await fetchingProfiles({ try await api.directMessages() }, people: { $0.flatMap(\.profiles) })
            try draft.checkActive()
            guard generation == attempt, !blockedIDs.contains(person.id) else { throw CancellationError() }
            directMessages = conversations
            if let known = conversations.first(where: { $0.peer?.id == person.id }) { conversation = known }
            else { conversation = try await api.createDirectMessage(username: username) }
        }
        try draft.checkActive()
        guard generation == attempt, !blockedIDs.contains(person.id) else { throw CancellationError() }
        guard conversation.peer?.id == person.id else {
            throw UserFacingError(message: "This username no longer belongs to this person. Reopen their profile and try again.")
        }
        if conversation.blocked { throw APIError(status: 403, message: "This person is blocked.", code: "dm_blocked") }
        if conversation.status == .incoming { throw UserFacingError(message: "Open conversation and accept this message request before sending.") }
        draft.conversation = conversation
        return conversation
    }

    /// Only explicit Send posts a message. Incoming requests stay read-only.
    /// Nothing touches the active
    /// ChatModel's composer or navigation until the message is confirmed.
    func sendProfileMessage(to person: MentionCardPerson) async -> Bool {
        let draft = profileMessageDraft(personID: person.id)
        guard let account, !person.isSelf, person.username != nil, draft.canSend else { return false }
        guard !blockedIDs.contains(person.id) else {
            draft.error = DirectMessageErrors.message(code: "dm_blocked")
            return false
        }
        let attempt = generation
        draft.sending = true; draft.error = nil
        var attemptedSend = false
        defer { draft.sending = false; draft.progress = nil }
        do {
            try await draft.awaitUploads()
            let conversation = try await profileDestination(person: person, draft: draft)
            replaceDirectMessage(conversation)
            let session = try await api.chatSession(name: account.displayName ?? "")
            try draft.checkActive()
            guard generation == attempt, session.author.id == account.id, !session.author.isGuest else { throw CancellationError() }
            if draft.pending == nil {
                let attachments = try await draft.upload(channelID: conversation.id, api: api)
                try draft.checkActive()
                draft.pending = PendingMessage(id: UUID().uuidString.lowercased(), text: draft.text, attachments: attachments)
            }
            let command = draft.pending!
            draft.progress = "Sending…"
            attemptedSend = true
            let message = try await api.send(channelID: conversation.id, sessionToken: session.token, clientMessageID: command.id,
                                             text: command.text, attachmentIDs: command.attachmentIDs,
                                             spoilerAttachmentIDs: command.attachments.filter(\.spoiler).map(\.id))
            try draft.checkActive()
            guard generation == attempt else { throw CancellationError() }
            guard MessageValidation.acceptsResponse(message, channelID: conversation.id, command: command, authorID: account.id),
                  (message.content.attachments ?? []).map(\.id) == command.attachmentIDs else {
                throw APIError(status: 502, message: "Retry to make sure it arrives.")
            }
            draft.clear()
            chat.receiveProfileMessage(message)
            invalidateNavigation(channelID: conversation.id)
            await select(directMessage: conversation)
            return generation == attempt
        } catch {
            guard generation == attempt, !draft.discarded else { return false }
            let refusal = error as? APIError
            if attemptedSend, let refusal, [400, 401, 403, 404, 409, 413, 422].contains(refusal.status) {
                draft.pending = nil
                draft.error = FriendlyError.message(for: refusal)
            } else if draft.pending != nil {
                draft.error = "Your message may not have sent. \(FriendlyError.message(for: error))"
            } else { draft.error = FriendlyError.message(for: error) }
            if refusal?.code == "dm_blocked" { Task { await refreshBlocks(); await refreshDirectMessages() } }
            return false
        }
    }

    /// Sends a KLIPY GIF to `person` as its own message, like Send in their
    /// card: the typed draft and files stay. Opens the conversation once confirmed.
    func sendProfileGif(to person: MentionCardPerson, gif: ChatGif, query: String) async -> Bool {
        let draft = profileMessageDraft(personID: person.id)
        guard let account, let klipy = chat.klipy, gif.isValid, !person.isSelf, person.username != nil,
              draft.editable else { return false }
        guard !blockedIDs.contains(person.id) else {
            draft.error = DirectMessageErrors.message(code: "dm_blocked")
            return false
        }
        let attempt = generation
        draft.sending = true; draft.error = nil
        defer { draft.sending = false; draft.progress = nil }
        do {
            let conversation = try await profileDestination(person: person, draft: draft)
            replaceDirectMessage(conversation)
            let session = try await api.chatSession(name: account.displayName ?? "")
            try draft.checkActive()
            guard generation == attempt, session.author.id == account.id, !session.author.isGuest else { throw CancellationError() }
            let command = PendingMessage(id: UUID().uuidString.lowercased(), text: "", gif: gif)
            draft.progress = "Sending…"
            let message = try await api.send(channelID: conversation.id, sessionToken: session.token, clientMessageID: command.id,
                                             text: command.text, gif: gif)
            try draft.checkActive()
            guard generation == attempt else { throw CancellationError() }
            guard MessageValidation.acceptsResponse(message, channelID: conversation.id, command: command, authorID: account.id) else {
                throw APIError(status: 502, message: "Your message may not have sent. Check the conversation before sending again.")
            }
            KlipyShare.send(gif, query: query, configuration: klipy)
            chat.receiveProfileMessage(message)
            invalidateNavigation(channelID: conversation.id)
            await select(directMessage: conversation)
            return generation == attempt
        } catch {
            guard generation == attempt, !draft.discarded else { return false }
            draft.error = FriendlyError.message(for: error)
            if (error as? APIError)?.code == "dm_blocked" { Task { await refreshBlocks(); await refreshDirectMessages() } }
            return false
        }
    }

    /// Sends a voice message recorded in a profile card to that person's DM,
    /// on its own: the card's typed text and files stay in its draft. Like
    /// `sendProfileMessage`, success opens the DM (the card then closes).
    /// `recording` is nil to retry the voice message kept by a failed attempt,
    /// which reuses its upload and, once a POST may have reached the server,
    /// the same client message id.
    func sendProfileVoice(_ recording: VoiceRecording?, to person: MentionCardPerson, activity: ActivityItem? = nil) async -> Bool {
        let draft = activity.map { activityDraft($0) } ?? profileMessageDraft(personID: person.id)
        if let recording {
            guard draft.canRecordVoice, let prepared = PreparedAttachment.voice(recording) else {
                AttachmentStaging.remove(recording.fileURL)
                return false
            }
            guard draft.stageVoice(prepared) else { return false }
        }
        guard let account, !person.isSelf, person.username != nil, draft.voice != nil, !draft.sending, !draft.discarded else { return false }
        guard activity != nil || !blockedIDs.contains(person.id) else {
            draft.error = DirectMessageErrors.message(code: "dm_blocked")
            return false
        }
        let attempt = generation
        draft.sending = true; draft.error = nil; draft.progress = "Sending voice message…"
        var attemptedSend = false
        defer { draft.sending = false; draft.progress = nil }
        do {
            let conversation: DirectMessageConversation?
            let channel: String
            if let activity { conversation = nil; channel = try await activityDestination(activity) }
            else {
                let direct = try await profileDestination(person: person, draft: draft)
                replaceDirectMessage(direct); conversation = direct; channel = direct.id
            }
            let session = try await api.chatSession(name: account.displayName ?? "")
            try draft.checkActive()
            guard generation == attempt, session.author.id == account.id, !session.author.isGuest, let voice = draft.voice else { throw CancellationError() }
            if voice.command == nil {
                var quote: MessageReply?
                if let activity, activity.threadRootId == nil {
                    let page = try await api.history(channelID: channel, around: activity.messageId)
                    guard let original = page.messages.first(where: { $0.id == activity.messageId }), !original.isDeleted else {
                        throw UserFacingError(message: "The original message is no longer available.")
                    }
                    quote = MessageReply(message: original)
                }
                try draft.checkActive()
                var attachment = voice.attachment
                // Renew an upload older than the unsent-asset cleanup, as text sends do.
                if let old = attachment, voice.uploadedAt.map({ Date().timeIntervalSince($0) >= 23 * 60 * 60 }) ?? true {
                    await api.cancelAsset(id: old.id)
                    attachment = nil
                }
                if attachment == nil {
                    let uploaded = try await AttachmentUploader.upload(voice.prepared, channelID: channel, api: api) { _ in }
                    guard !draft.discarded, draft.voice != nil else {
                        await api.cancelAsset(id: uploaded.id)
                        throw CancellationError()
                    }
                    draft.updateVoice({ $0.attachment = uploaded; $0.uploadedAt = Date() }, api: api)
                    attachment = uploaded
                }
                try draft.checkActive()
                guard let attachment else { throw CancellationError() }
                draft.updateVoice({ $0.command = PendingMessage(id: UUID().uuidString.lowercased(), text: "", attachments: [attachment],
                    threadRootId: activity?.threadRootId, replyTo: quote) }, api: api)
            }
            guard let command = draft.voice?.command else { throw CancellationError() }
            attemptedSend = true
            let message = try await api.send(channelID: channel, sessionToken: session.token, clientMessageID: command.id,
                                             text: command.text, attachmentIDs: command.attachmentIDs,
                                             threadRootId: command.threadRootId, replyToId: command.replyTo?.id)
            try draft.checkActive()
            guard generation == attempt else { throw CancellationError() }
            guard MessageValidation.acceptsResponse(message, channelID: channel, command: command, authorID: account.id),
                  (message.content.attachments ?? []).map(\.id) == command.attachmentIDs else {
                throw APIError(status: 502, message: "Retry to make sure it arrives.")
            }
            draft.finishVoice()
            if let conversation {
                chat.receiveProfileMessage(message)
                invalidateNavigation(channelID: conversation.id)
                await select(directMessage: conversation)
            }
            return generation == attempt
        } catch {
            guard generation == attempt, !draft.discarded else { return false }
            let refusal = error as? APIError
            if VoiceMessage.keepsForRetry(attemptedSend: attemptedSend, status: refusal?.status) {
                // Retry stays available: the card shows `VoiceMessage.retryNotice` with Retry and Discard.
                draft.error = FriendlyError.message(for: error)
            } else {
                draft.discardVoice()
                draft.error = FriendlyError.message(for: error)
            }
            if refusal?.code == "dm_blocked" { Task { await refreshBlocks(); await refreshDirectMessages() } }
            return false
        }
    }

    /// Whether `sendUpdateReport` can post: signed in with a username.
    public var canSendUpdateReport: Bool { account?.username != nil }

    /// Posts a failed update's error as `@feedback` in the account's notes, where
    /// the Caper team can read it and reply. Never navigates. Returns a message
    /// to show on failure, or nil once the message is sent.
    public func sendUpdateReport(error report: String, installed: String, target: String) async -> String? {
        guard let account, let username = account.username else { return "Sign in to send this to the Caper team." }
        do {
            let conversation: DirectMessageConversation
            if let known = directMessages.first(where: { $0.peer?.id == account.id }) { conversation = known }
            else { conversation = try await api.createDirectMessage(username: username) }
            guard conversation.peer?.id == account.id else { return "Couldn’t open your notes. Try again." }
            replaceDirectMessage(conversation)
            let session = try await api.chatSession(name: account.displayName ?? "")
            let text = "@feedback My Caper update didn’t finish.\n\n\(report)\n\n\(installed) → Caper \(target) on macOS"
            let message = try await api.send(channelID: conversation.id, sessionToken: session.token,
                                             clientMessageID: UUID().uuidString.lowercased(), text: text)
            chat.receiveProfileMessage(message)
            return nil
        } catch {
            return FriendlyError.message(for: error)
        }
    }

    /// Opens the account's notes conversation, creating it through the normal DM
    /// endpoint only when the server has not returned one yet.
    public func openSelfDirectMessage() async {
        guard let account, let username = account.username else { return }
        if let conversation = directMessages.first(where: { $0.peer?.id == account.id }) {
            await select(directMessage: conversation)
        } else {
            error = nil
            do { _ = try await createDirectMessage(username: username) }
            catch { self.error = FriendlyError.message(for: error) }
        }
    }

    public func select(directMessage conversation: DirectMessageConversation, contextHistory: ChatHistory? = nil) async {
        if openingDirectID == conversation.id { return }
        directHistoryTask?.cancel(); directHistoryTask = nil; openingDirectID = nil
        if contextHistory == nil, selectedDirectMessageID == conversation.id, !chat.loadFailed,
           chat.isPreview == (conversation.status == .incoming) {
            navigationGeneration += 1
            navigationTarget = nil; navigationError = nil
            openingSpaceID = nil; openingChannelID = nil
            navigationOpen = false
            return
        }
        rememberCurrentNavigation()
        let attempt = generation
        navigationGeneration += 1
        let navigation = navigationGeneration
        let epoch = navigationCacheEpoch
        openingDirectID = conversation.id
        navigationTarget = nil; navigationError = nil
        openingSpaceID = nil; openingChannelID = nil
        defer {
            if navigationGeneration == navigation { openingDirectID = nil; directHistoryTask = nil }
        }
        do {
            let key = navigationKey(spaceID: "", channelID: conversation.id)
            let prepared: PreparedNavigation
            if let contextHistory { prepared = PreparedNavigation(detail: nil, channelID: conversation.id, history: contextHistory) }
            else if let retained = visited[key] { prepared = retained }
            else {
                prefetch(directMessage: conversation)
                let entry = prefetches[key]!
                removePrefetch(key)
                directHistoryTask = entry.task
                prepared = try await entry.task.value
            }
            guard generation == attempt, navigationGeneration == navigation, navigationCacheEpoch == epoch else { return }
            guard let history = prepared.history,
                  history.space?.id == "", history.channel?.id == conversation.id,
                  history.channel?.direct == true else {
                throw APIError(status: 502, message: "Couldn’t open this conversation.")
            }
            rememberCurrentNavigation()
            remember(prepared)
            await presence.stop(); await voicePresence.stop()
            guard generation == attempt, navigationGeneration == navigation, navigationCacheEpoch == epoch else { return }
            selectedDirectMessageID = conversation.id; selectedChannelID = nil
            visit = nil; visitReturn = nil
            navigationOpen = false
            Task { [weak self] in await self?.refreshPeople() }
            // An incoming request opens read-only: no chat session, no composer,
            // no read cursor and no chimes. Opening it never accepts it.
            let current = directMessages.first { $0.id == conversation.id } ?? conversation
            // A group has no single peer whose block makes it read-only.
            chat.directPeerID = current.peer?.id == account?.id ? nil : current.peer?.id
            if current.status == .incoming { await chat.preview(history: history) }
            else { await chat.open(history: history, displayName: account?.displayName ?? "") }
            guard generation == attempt, navigationGeneration == navigation else { return }
            markSelectedDirectRead()
        } catch is CancellationError {} catch {
            guard generation == attempt, navigationGeneration == navigation else { return }
            if let error = error as? APIError, [401, 403, 404].contains(error.status) { invalidateNavigation(channelID: conversation.id) }
            navigationError = FriendlyError.message(for: error)
        }
    }

    public func openForwardedConversation(_ wrapper: ChatMessage) async -> Bool {
        guard !openingForward else { return false }
        openingForward = true
        defer { openingForward = false }
        let attempt = generation; let navigation = navigationGeneration
        do {
            let conversation = try await chat.forwardedConversation(message: wrapper)
            guard generation == attempt, navigationGeneration == navigation else { return false }
            guard let source = conversation.source else {
                chat.forwardConversationTarget = wrapper
                return false
            }
            guard source.message.id == conversation.root?.id, source.message.channelId == conversation.root?.channelId else {
                throw APIError(status: 502, message: "Couldn’t open this conversation.")
            }
            guard try await openConversation(of: source, attempt: attempt, navigation: navigation) else { return false }
            guard await chat.goToMessage(source.message) else { return false }
            if source.message.threadRootId == nil { await chat.openThread(source.message.id) }
            return true
        } catch is CancellationError { return false }
        catch {
            if generation == attempt, navigationGeneration == navigation { navigationError = "Couldn’t open the conversation. Try again." }
            return false
        }
    }

    /// Moves to the space channel or DM `source` is in, unless it is open.
    private func openConversation(of source: ForwardSource, attempt: Int, navigation: Int) async throws -> Bool {
        if chat.channelID != source.message.channelId {
            if let spaceID = source.spaceId {
                // navigate(space:) rechecks membership itself; fetch only a space this list lacks.
                let space: Space
                if let known = spaces.first(where: { $0.id == spaceID }) { space = known } else {
                    space = try await api.space(spaceID).space
                    guard generation == attempt, navigationGeneration == navigation else { return false }
                }
                await navigate(space: space, channelID: source.message.channelId)
            } else {
                let conversations = try await fetchingProfiles({ try await api.directMessages() }, people: { $0.flatMap(\.profiles) })
                guard generation == attempt, navigationGeneration == navigation else { return false }
                guard let direct = conversations.first(where: { $0.id == source.message.channelId }) else {
                    throw APIError(status: 404, message: "Conversation is unavailable.")
                }
                directMessages = conversations
                await select(directMessage: direct)
            }
            guard generation == attempt, navigationGeneration == navigation + 1 else { return false }
        }
        return chat.channelID == source.message.channelId
    }

    public func openDirectMessage(id: String) async {
        await refreshDirectMessages()
        guard let conversation = directMessages.first(where: { $0.id == id }) else { return }
        await select(directMessage: conversation)
    }

    /// Opens a channel by id, as a tapped push does. A space this client has
    /// not loaded yet refreshes the space list first.
    public func openChannel(spaceID: String, channelID: String) async {
        guard account != nil else { return }
        if let space = spaces.first(where: { $0.id == spaceID }) {
            await navigate(space: space, channelID: channelID)
        } else {
            pendingNotificationRoute = .channel(spaceID: spaceID, channelID: channelID)
            await loadSpaces()
        }
    }

    // MARK: Message requests, blocking and DM privacy

    /// Accepts the request: it joins the main list and, when open, gains a composer.
    public func acceptRequest(_ conversation: DirectMessageConversation) async throws {
        let attempt = generation
        let accepted = try await api.acceptDirectMessage(id: conversation.id)
        guard generation == attempt else { return }
        replaceDirectMessage(accepted)
        // Closed with none left; the next request opened follows the view again.
        if messageRequests.isEmpty { messageRequestsOpen = nil }
        if selectedDirectMessageID == conversation.id { await select(directMessage: accepted) }
    }

    /// Declines the request for you only, then returns to the requests (or DM) list.
    public func declineRequest(_ conversation: DirectMessageConversation) async throws {
        let attempt = generation
        try await api.declineDirectMessage(id: conversation.id)
        guard generation == attempt else { return }
        invalidateNavigation(channelID: conversation.id)
        directMessages.removeAll { $0.id == conversation.id }
        if selectedDirectMessageID == conversation.id { await leaveRequest() }
    }

    /// Blocks an account everywhere you share. A pending request from them is
    /// declined server-side, so it leaves the requests list too.
    public func block(_ target: BlockTarget) async throws {
        guard let account else { return }
        guard target.canBlock else { throw UserFacingError(message: "Caper admins and the Caper team can't be blocked.") }
        guard target.id != account.id else { throw UserFacingError(message: "You can't block yourself.") }
        let attempt = generation
        try await api.block(accountID: target.id)
        guard generation == attempt else { return }
        let leavingRequest = selectedDirectMessage.map { $0.peer?.id == target.id && $0.status == .incoming } ?? false
        for request in directMessages where request.peer?.id == target.id && request.status == .incoming {
            invalidateNavigation(channelID: request.id)
        }
        if !blockedIDs.contains(target.id) {
            blockedAccounts.insert(BlockedAccount(id: target.id, username: target.username ?? "", displayName: target.displayName,
                                                  avatarId: target.avatarId, avatarAsset: target.avatarAsset, avatarUrl: target.avatarUrl), at: 0)
        }
        blockedIDs.insert(target.id); chat.setBlockedAuthors(blockedIDs)
        directMessages = MessageRequests.applying(blocked: true, peerID: target.id, to: directMessages)
        if leavingRequest { await leaveRequest() }
        // The server's list carries the username a message author lacks.
        Task { [weak self] in await self?.refreshBlocks() }
    }

    public func unblock(accountID: String) async throws {
        guard account != nil else { return }
        let attempt = generation
        try await api.unblock(accountID: accountID)
        guard generation == attempt else { return }
        blockedAccounts.removeAll { $0.id == accountID }
        blockedIDs.remove(accountID); chat.setBlockedAuthors(blockedIDs)
        directMessages = MessageRequests.applying(blocked: false, peerID: accountID, to: directMessages)
    }

    public func refreshBlocks() async {
        guard account != nil else { return }
        let attempt = generation
        do {
            let blocks = try await fetchingProfiles({ try await api.blocks() }, people: { $0.map(\.profile) })
            guard generation == attempt, account != nil else { return }
            blockedAccounts = blocks; blockedIDs = Set(blocks.map(\.id)); blocksLoaded = true; blocksError = nil
            chat.setBlockedAuthors(blockedIDs)
        } catch is CancellationError {} catch {
            if generation == attempt { blocksError = FriendlyError.message(for: error) }
        }
    }

    public func loadPrivacy() async {
        guard account != nil else { return }
        let attempt = generation
        do {
            let settings = try await api.privacy()
            guard generation == attempt else { return }
            directMessagePrivacy = settings.directMessages; privacyError = nil
        } catch is CancellationError {} catch {
            if generation == attempt { privacyError = FriendlyError.message(for: error) }
        }
    }

    /// Saves immediately; a failed save reverts the choice and shows why.
    public func setDirectMessagePrivacy(_ value: DirectMessagePrivacy) async {
        guard account != nil, value != directMessagePrivacy else { return }
        let attempt = generation
        let previous = directMessagePrivacy
        directMessagePrivacy = value; privacyError = nil
        do {
            let settings = try await api.updatePrivacy(value)
            guard generation == attempt else { return }
            directMessagePrivacy = settings.directMessages
        } catch {
            guard generation == attempt else { return }
            directMessagePrivacy = previous; privacyError = FriendlyError.message(for: error)
        }
    }

    /// Settings' typing status: shown at once from `/api/account/me`, then
    /// read fresh.
    public func loadTypingStatus() async {
        guard let account else { return }
        if typingStatus == nil, let known = account.typingStatus { typingStatus = known }
        let attempt = generation
        do {
            let status = try await api.typingStatus()
            guard generation == attempt else { return }
            typingStatus = status; typingStatusError = nil
            self.account?.typingStatus = status
        } catch is CancellationError {} catch {
            if generation == attempt { typingStatusError = FriendlyError.message(for: error) }
        }
    }

    /// Saves the typing status; true once the server has it. A failure keeps
    /// the saved one and shows why (a 400 names the invalid emoji or word).
    @discardableResult
    public func saveTypingStatus(_ status: TypingStatus) async -> Bool {
        guard account != nil, !typingStatusSaving else { return false }
        let attempt = generation
        typingStatusSaving = true; typingStatusError = nil
        do {
            let saved = try await api.updateTypingStatus(status)
            guard generation == attempt else { return false }
            typingStatusSaving = false
            typingStatus = saved
            account?.typingStatus = saved
            return true
        } catch {
            guard generation == attempt else { return false }
            typingStatusSaving = false
            typingStatusError = FriendlyError.message(for: error)
            return false
        }
    }

    private func replaceDirectMessage(_ conversation: DirectMessageConversation) {
        if let index = directMessages.firstIndex(where: { $0.id == conversation.id }) { directMessages[index] = conversation }
        else { directMessages.append(conversation) }
    }

    /// After declining or blocking the open request: back to the remaining
    /// requests, or to the DM list when none are left.
    private func leaveRequest() async {
        selectedDirectMessageID = nil
        messageRequestsOpen = messageRequests.isEmpty ? nil : true
        if let space = detail?.space, detail?.channels.contains(where: \.joined) == true {
            await navigate(space: space, channelID: nil)
        } else {
            await chat.stop()
        }
        navigationOpen = true
    }

    public func applicationActivityChanged(active: Bool) {
        foreground = active
        shellPollingPaused = !active
        MessageLinkCards.shared.setPaused(!active)
        if active {
            receiveShares()
        } else {
            directMessageRefreshTask?.cancel()
            directMessageRefreshTask = nil
            shellPollWait?.cancel()
            shellPollWait = nil
            refreshShareRecents()
            chat.flushDraftSaves()
        }
        if active, account != nil {
            chat.refreshDraftUploads()
            markSelectedDirectRead()
            removeShownNotifications()
            Task { await refreshVoiceActivity(); await refreshDirectMessages(); await refreshUnreadSpaces() }
            refreshNotificationSettingsIfStale()
            refreshMembership()
            if shellPollingStarted, directMessageRefreshTask == nil {
                pollSoon = false
                startShellPollLoop(immediate: false)
            }
        }
    }

    /// Android clears the open conversation's notifications; so does iOS.
    private func removeShownNotifications() {
        guard foreground, account != nil, let id = selectedDirectMessageID ?? selectedChannelID ?? visit?.channelID else { return }
        removeDeliveredNotifications?(id)
    }

    private func markSelectedDirectRead() {
        markSelectedChannelRead()
        guard foreground, !browseCoversConversation, account != nil, let id = selectedDirectMessageID, !markedHere,
              selectedDirectMessage?.status != .incoming,
              let history = chat.currentSnapshot(), history.channel?.id == id, history.hasNewer != true,
              let index = directMessages.firstIndex(where: { $0.id == id }),
              advances(history.cursor, past: directMessages[index].readSeq, of: id) else { return }
        let attempt = generation
        sendingReads[id] = history.cursor
        Task {
            defer { if sendingReads[id] == history.cursor { sendingReads[id] = nil } }
            do {
                try await api.markDirectMessageRead(id: id, seq: history.cursor)
                guard generation == attempt, let current = directMessages.firstIndex(where: { $0.id == id }) else { return }
                let old = directMessages[current]
                let seq = (try? Sequence.compare(history.cursor, old.readSeq)) == .orderedDescending ? history.cursor : old.readSeq
                directMessages[current] = old.with(readSeq: seq)
                unreadRevision += 1
                scheduleUnreadRefresh()
            } catch { /* A later foreground refresh retries the read cursor. */ }
        }
    }

    /// Whether `cursor` is past both `read` and a read of `id` still being sent.
    private func advances(_ cursor: String, past read: String, of id: String) -> Bool {
        [read, sendingReads[id]].compactMap { $0 }.allSatisfy {
            (try? Sequence.compare(cursor, $0)) == .orderedDescending
        }
    }

    /// Live notifications and reads refresh unread state between polls; a
    /// burst of them coalesces into one request about a second after the
    /// first. A channel read changes no DM row, so it passes
    /// `directMessages: false` and leaves the DM list out.
    public func scheduleUnreadRefresh(directMessages: Bool = true) {
        guard account != nil else { return }
        unreadRefreshDirect = unreadRefreshDirect || directMessages
        guard !unreadRefreshScheduled else { return }
        unreadRefreshScheduled = true
        let attempt = generation
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(1))
            guard let self else { return }
            let direct = unreadRefreshDirect
            unreadRefreshScheduled = false
            unreadRefreshDirect = false
            guard generation == attempt else { return }
            // DM rows carry their own unread state: refresh them with the
            // badge, so a new DM's row doesn't wait for the 15-second poll.
            if direct { await refreshDirectMessages() }
            await refreshUnreadSpaces()
        }
    }

    private func refreshVoiceActivity() async {
        guard account != nil, !voiceActivityRefreshing else { return }
        voiceActivityRefreshing = true
        defer { voiceActivityRefreshing = false }
        let attempt = generation, leaves = voiceLeaves
        do {
            let snapshot = try await api.spaceVoiceActivity()
            // A read from before you left voice would bring its badge back.
            guard generation == attempt, voiceLeaves == leaves, account != nil, !Task.isCancelled else { return }
            let nextActivity = Set(snapshot.spaceIds)
            if voiceActivitySpaceIDs != nextActivity { voiceActivitySpaceIDs = nextActivity }
        } catch {
            guard generation == attempt else { return }
            if !voiceActivitySpaceIDs.isEmpty { voiceActivitySpaceIDs = [] }
        }
    }

    /// The rail stops showing voice in a space you just left at once, not at the
    /// next poll; a read once your leave has landed restores it if others remain.
    private func leftVoice(spaceID: String) {
        voiceLeaves += 1
        voiceActivitySpaceIDs.remove(spaceID)
        let attempt = generation
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(2))
            guard let self, self.generation == attempt else { return }
            await self.refreshVoiceActivity()
        }
    }

    public func refreshUnreadSpaces() async {
        guard phase != .signedOut, let accountID = account?.id else { return }
        let accountGeneration = generation
        await chat.refreshUnreadThreads()
        guard generation == accountGeneration, account != nil else { return }
        acknowledgeVisibleThread()
        unreadRevision += 1
        let attempt = generation, revision = unreadRevision
        let snapshot: UnreadSpacesResponse
        do { snapshot = try await api.unreadSpaces() }
        catch {
            if generation == attempt, unreadRevision == revision, account?.id == accountID,
               let failure = error as? APIError, failure.status == 401 {
                unreadRevision += 1
                updateApplicationBadge(0)
            }
            return
        }
        guard generation == attempt, unreadRevision == revision, account?.id == accountID, phase != .signedOut else { return }
        if unreadSpaces != snapshot.spaces { unreadSpaces = snapshot.spaces }
        if feedbackWaiting != snapshot.feedbackWaiting { feedbackWaiting = snapshot.feedbackWaiting }
        let previousUnread = activityUnread
        if let count = snapshot.badgeCount {
            updateApplicationBadge(count)
            if activityUnread != count { activityUnread = count }
        }
        // A closed inbox loads ahead until it has answered and whenever its
        // count changes, so opening it shows its rows (or its empty note) at
        // once instead of a loading state.
        if activityShown || activityUnread != previousUnread || !activityLoaded { await loadActivity(reset: true, poll: true) }
        markSelectedChannelRead()
    }

    public func threadVisibilityChanged(rootID: String?, seq: String?) {
        chat.visibleThreadReply = rootID.flatMap { root in seq.map { (root, $0) } }
        acknowledgeVisibleThread()
    }

    private func acknowledgeVisibleThread() {
        guard foreground, !browseCoversConversation, account != nil else { return }
        chat.acknowledgeVisibleThread()
    }

    private func markSelectedChannelRead() {
        guard unreadVisitReady, foreground, !browseCoversConversation, account != nil, selectedDirectMessageID == nil, !markedHere,
              let spaceID = detail?.space.id, !spaceID.isEmpty, let id = selectedChannelID,
              let history = chat.currentSnapshot(), history.channel?.id == id, history.hasNewer != true,
              advances(history.cursor, past: channelReads[id] ?? "0", of: id) else { return }
        if let last = channelReadSentAt[id], ContinuousClock.now - last < .seconds(1) {
            let waiting = delayedChannelReads[id] != nil
            delayedChannelReads[id] = (spaceID, history.cursor)
            guard !waiting else { return }
            let attempt = generation
            Task { [weak self] in
                try? await Task.sleep(until: last + .seconds(1), clock: .continuous)
                guard let self, generation == attempt, let read = delayedChannelReads.removeValue(forKey: id),
                      advances(read.cursor, past: channelReads[id] ?? "0", of: id) else { return }
                sendChannelRead(spaceID: read.spaceID, id: id, cursor: read.cursor)
            }
            return
        }
        sendChannelRead(spaceID: spaceID, id: id, cursor: history.cursor)
    }

    private func sendChannelRead(spaceID: String, id: String, cursor: String) {
        let attempt = generation
        channelReadSentAt[id] = .now
        sendingReads[id] = cursor
        Task {
            defer { if sendingReads[id] == cursor { sendingReads[id] = nil } }
            do {
                try await api.markChannelRead(spaceID: spaceID, channelID: id, seq: cursor)
                guard generation == attempt else { return }
                unreadRevision += 1
                if (try? Sequence.compare(cursor, channelReads[id] ?? "0")) == .orderedDescending { channelReads[id] = cursor }
                unreadSpaces = unreadSpaces.compactMap { space in
                    var next = space
                    if space.id == spaceID {
                        next.channels.removeAll { $0.id == id && (try? Sequence.compare($0.lastSeq, cursor)) != .orderedDescending }
                    }
                    return next.channels.isEmpty ? nil : next
                }
                scheduleUnreadRefresh(directMessages: false)
            } catch { /* Retry on the next foreground poll or committed cursor. */ }
        }
    }

    /// Escape in a conversation (every client): marks it read through its
    /// newest message, even while reading further back. Whether there was
    /// anything to mark.
    @discardableResult public func markOpenConversationRead() -> Bool {
        guard account != nil, visit == nil else { return false }
        let attempt = generation
        if let id = selectedDirectMessageID {
            let hadMarked = markedHere
            let index = directMessages.firstIndex(where: { $0.id == id })
            guard hadMarked || (index.map { directMessages[$0].unread } ?? false) else { return false }
            clearMarkedUnread()
            if let index {
                let seq = directMessages[index].lastSeq
                directMessages[index] = directMessages[index].with(readSeq: seq)
                unreadRevision += 1
                Task {
                    try? await api.markDirectMessageRead(id: id, seq: seq)
                    if generation == attempt { scheduleUnreadRefresh() }
                }
            }
            return true
        }
        guard let spaceID = detail?.space.id, !spaceID.isEmpty, let id = selectedChannelID else { return false }
        let entry = unreadSpaces.first(where: { $0.id == spaceID })?.channels.first(where: { $0.id == id })
        guard markedHere || entry != nil || unreadVisit != nil else { return false }
        clearMarkedUnread()
        unreadVisit = nil
        if let entry {
            let seq = entry.lastSeq
            if (try? Sequence.compare(seq, channelReads[id] ?? "0")) == .orderedDescending { channelReads[id] = seq }
            unreadRevision += 1
            unreadSpaces = unreadSpaces.compactMap { space in
                var next = space
                if space.id == spaceID { next.channels.removeAll { $0.id == id } }
                return next.channels.isEmpty ? nil : next
            }
            Task {
                try? await api.markChannelRead(spaceID: spaceID, channelID: id, seq: seq)
                if generation == attempt { scheduleUnreadRefresh(directMessages: false) }
            }
        }
        return true
    }

    public func hasUnread(in spaceID: String) -> Bool {
        unreadSpaces.contains { $0.id == spaceID && !$0.channels.isEmpty }
    }

    public func markSpaceRead(_ spaceID: String) {
        guard account != nil, !spaceID.isEmpty else { return }
        let attempt = generation
        unreadRevision += 1
        unreadSpaces.removeAll { $0.id == spaceID }
        Task {
            if let channels = try? await api.markSpaceRead(spaceID: spaceID), generation == attempt {
                for ch in channels {
                    if (try? Sequence.compare(ch.seq, channelReads[ch.id] ?? "0")) == .orderedDescending {
                        channelReads[ch.id] = ch.seq
                    }
                }
                scheduleUnreadRefresh(directMessages: false)
            }
        }
    }

    public func configurePush(available: Bool, enabled: Bool) {
        pushAvailable = available; pushEnabled = available && enabled
    }

    public func changePushEnabled(_ enabled: Bool) async {
        guard pushAvailable else { return }
        await setPushEnabled?(enabled)
    }

    func startDirectMessageRefresh(prefetched: WorkspacePrefetch? = nil) {
        #if os(macOS)
        desktopNotifications.start()
        #endif
        startProfileUpdates()
        shellPollingStarted = true
        Task { [weak self] in await self?.refreshBlocks() }
        // After sign-in (every path starts here), like the block list.
        Task { [weak self] in await self?.loadNotificationSettings() }
        if isFeedbackTeam { Task { [weak self] in await self?.refreshFeedback() } }
        startShellPollLoop(prefetched: prefetched, immediate: true)
    }

    private func startShellPollLoop(prefetched: WorkspacePrefetch? = nil, immediate: Bool) {
        directMessageRefreshTask?.cancel()
        shellPollWait?.cancel(); shellPollWait = nil
        if shellPollingPaused && prefetched == nil {
            directMessageRefreshTask = nil
            return
        }
        let attempt = generation
        directMessageRefreshTask = Task { [weak self] in
            // Sign-in has just loaded the spaces; membership waits for the next pass.
            var reconcile = !immediate
            // The open space a pass last fetched, and whether the next pass
            // fetches it: while the feed stays live, `space.permissions`
            // reports every change to it, so only the list is polled.
            var checkedSpaceID: String? = immediate ? nil : self?.detail?.space.id
            var withDetail = true
            var launch = prefetched
            var runNow = immediate
            while !Task.isCancelled {
                if runNow {
                    // The launch's DM list is already in flight: show it first.
                    if let first = launch {
                        launch = nil
                        await self?.refreshDirectMessages(prefetched: first)
                        await self?.refreshVoiceActivity()
                    } else {
                        await self?.refreshVoiceActivity()
                        await self?.refreshDirectMessages()
                    }
                    await self?.refreshUnreadSpaces()
                    if reconcile {
                        withDetail = withDetail || self?.detail?.space.id != checkedSpaceID
                        if withDetail { checkedSpaceID = self?.detail?.space.id }
                        self?.refreshMembership(withDetail: withDetail)
                    }
                    reconcile = true
                }
                runNow = true
                guard let self, self.generation == attempt, !self.shellPollingPaused else {
                    if let self, self.generation == attempt, self.shellPollingPaused {
                        self.directMessageRefreshTask = nil
                    }
                    return
                }
                // Every 60 seconds while the notifications feed is live, else 15;
                // the feed coming back cuts the wait short.
                let started = ContinuousClock.now
                while !Task.isCancelled, let wait = self.nextShellPollWait(attempt: attempt, since: started) {
                    await withTaskCancellationHandler { await wait.value } onCancel: { wait.cancel() }
                }
                // Coming back (`pollSoon`) fetches it for what the gap missed.
                withDetail = self.pollSoon || !self.notificationFeedLive
                self.pollSoon = false
                guard self.generation == attempt, !self.shellPollingPaused else {
                    if self.generation == attempt, self.shellPollingPaused {
                        self.directMessageRefreshTask = nil
                    }
                    return
                }
            }
        }
    }

    /// Web's membership reconcile, every 15 seconds and on returning to the
    /// app: invitations, and spaces or channels changed elsewhere, appear
    /// without a restart. Runs outside the refresh loop, which removing the
    /// open space restarts.
    private func refreshMembership(withDetail: Bool = true) {
        guard account != nil, spacesLoaded, !busy, !membershipRefreshing, membershipChanges == 0 else { return }
        membershipRefreshing = true
        Task { [weak self] in
            await self?.reconcileMembership(withDetail: withDetail)
            self?.membershipRefreshing = false
        }
    }

    /// A change made here meanwhile wins over the older snapshot, and a failed
    /// read keeps what is shown: an outage is not revocation.
    private func reconcileMembership(withDetail: Bool = true) async {
        let attempt = generation
        let revision = membershipRevision
        let order = spaceOrderRevision
        let knownSpaces = spaces, knownInvitations = invitations
        guard let response = try? await api.spaces(), generation == attempt, account != nil,
              membershipChanges == 0, membershipRevision == revision,
              spaces == knownSpaces, invitations == knownInvitations else { return }
        let available = Set(response.spaces.map(\.id))
        for space in spaces where !available.contains(space.id) { invalidateNavigation(spaceID: space.id) }
        if limits != response.limits { limits = response.limits }
        let nextSpaces = fetchedSpaces(response.spaces, order: order)
        if spaces != nextSpaces { spaces = nextSpaces }
        if invitations != response.invitations { invitations = response.invitations }
        guard let current = detail, openingSpaceID == nil else { return }
        guard available.contains(current.space.id) else {
            // Removed from the open space elsewhere (or it was deleted).
            if voice.isActive(spaceID: current.space.id) { voice.leaveImmediately() }
            await removeCurrentSpace(id: current.space.id)
            showSpaceNotice(Self.spaceGone)
            return
        }
        guard withDetail, selectedDirectMessageID == nil else { return }
        let navigation = navigationGeneration
        guard let refreshed = try? await fetchingProfiles({ try await api.space(current.space.id) }, people: { $0.profiles }),
              refreshed.space.id == current.space.id,
              generation == attempt, navigationGeneration == navigation, openingSpaceID == nil,
              membershipChanges == 0, membershipRevision == revision,
              detail?.space.id == current.space.id, selectedDirectMessageID == nil else { return }
        replace(detail: refreshed)
        guard let channelID = selectedChannelID else { return }
        if let channel = refreshed.channels.first(where: { $0.id == channelID }) {
            // Joined or left elsewhere: reopen with or without the composer.
            if chat.isPreview == channel.joined { await select(channel: channel) }
        } else {
            // Deleted, or private access removed, elsewhere: as deleteChannel does.
            if voice.isActive(channelID: channelID) { voice.leaveImmediately() }
            invalidateNavigation(channelID: channelID)
            if let first = refreshed.channels.first(where: \.joined) { await select(channel: first) }
            else { selectedChannelID = nil; await chat.stop() }
        }
    }

    /// DM hover/focus reads share the channel cache's bounds and account lifetime.
    public func prefetch(directMessage conversation: DirectMessageConversation) {
        let key = navigationKey(spaceID: "", channelID: conversation.id)
        if visited[key] != nil { return }
        if let entry = prefetches[key], entry.expires > Date(), entry.generation == generation { return }
        prefetches[key]?.task.cancel()
        let api = self.api
        let cacheGeneration = generation
        let task = Task<PreparedNavigation, Error> {
            let history = try await api.history(channelID: conversation.id)
            guard history.space?.id == "", history.channel?.id == conversation.id, history.channel?.direct == true else {
                throw APIError(status: 502, message: "Couldn’t open this conversation.")
            }
            return PreparedNavigation(detail: nil, channelID: conversation.id, history: history)
        }
        let entryID = UUID()
        prefetches[key] = PrefetchEntry(id: entryID, expires: Date().addingTimeInterval(5), generation: cacheGeneration, task: task)
        prefetchOrder.removeAll { $0 == key }; prefetchOrder.append(key)
        while prefetchOrder.count > 4 { prefetches.removeValue(forKey: prefetchOrder.removeFirst())?.task.cancel() }
        Task { [weak self] in
            do { _ = try await task.value }
            catch {
                guard let self, self.generation == cacheGeneration, self.prefetches[key]?.id == entryID else { return }
                self.removePrefetch(key)
                if let failure = error as? APIError, [401, 403, 404].contains(failure.status) { self.invalidateNavigation(channelID: conversation.id) }
            }
        }
    }

    /// Performs read-only speculative work. It never opens chat, starts a socket, or creates a chat session.
    public func prefetch(space: Space, channelID: String? = nil) {
        if selectedSpaceID == space.id, selectedDirectMessageID == nil,
           channelID == nil || channelID == selectedChannelID { return }
        let key = navigationKey(spaceID: space.id, channelID: channelID)
        if let entry = prefetches[key], entry.expires > Date(), entry.generation == generation { return }
        prefetches[key]?.task.cancel()
        let cacheGeneration = generation
        let previous = visitedNavigation(spaceID: space.id, channelID: channelID)
        // The channel you last had open here, after its history left the cache.
        let remembered = channelID == nil ? lastChannelBySpace[space.id] : nil
        let api = self.api
        let task = Task<PreparedNavigation, Error> {
            let detail = try await api.space(space.id)
            guard detail.space.id == space.id else { throw APIError(status: 502, message: "Couldn’t open this space.") }
            if let previousID = previous?.channelID, !detail.channels.contains(where: { $0.id == previousID }) {
                throw APIError(status: 404, message: "This channel is no longer accessible.")
            }
            let wanted = channelID ?? previous?.channelID ?? remembered
            let matched = wanted.flatMap { id in detail.channels.first { $0.id == id } }
            let channel = channelID == nil
                ? (matched?.joined == true ? matched : detail.channels.first { $0.joined })
                : matched
            if channelID != nil, channel?.id != channelID { throw APIError(status: 404, message: "This channel is no longer accessible.") }
            let history: ChatHistory?
            if let retained = previous?.history { history = retained }
            else if let channel { history = try await api.history(channelID: channel.id) }
            else { history = nil }
            if let history, history.space?.id != space.id || history.channel?.id != channel?.id {
                throw APIError(status: 502, message: "Couldn’t open this conversation.")
            }
            return PreparedNavigation(detail: detail, channelID: channel?.id, history: history)
        }
        let entryID = UUID()
        prefetches[key] = PrefetchEntry(id: entryID, expires: Date().addingTimeInterval(5), generation: cacheGeneration, task: task)
        prefetchOrder.removeAll { $0 == key }; prefetchOrder.append(key)
        while prefetchOrder.count > 4 {
            let removed = prefetchOrder.removeFirst()
            prefetches.removeValue(forKey: removed)?.task.cancel()
        }
        Task { [weak self] in
            do { _ = try await task.value }
            catch {
                guard let self, self.generation == cacheGeneration, self.prefetches[key]?.id == entryID else { return }
                self.removePrefetch(key)
                if let failure = error as? APIError, [401, 403, 404].contains(failure.status) { self.invalidateNavigation(spaceID: space.id) }
            }
        }
    }

    public func retryNavigation() async {
        guard let target = navigationTarget else { return }
        await navigate(space: target.space, channelID: target.channelID)
    }

    /// `reveal` opens the landing conversation on a phone even when no channel
    /// was named, as accepting an invitation or joining by link does.
    private func navigate(space: Space, channelID: String?, contextHistory: ChatHistory? = nil, reveal: Bool = false) async {
        directHistoryTask?.cancel(); directHistoryTask = nil; openingDirectID = nil
        rememberCurrentNavigation()
        navigationGeneration += 1
        let navigation = navigationGeneration
        let attempt = generation
        let cacheEpoch = navigationCacheEpoch
        let spaceEpoch = spaceCacheEpoch[space.id, default: 0]
        let cacheValid = {
            self.navigationCacheEpoch == cacheEpoch && self.spaceCacheEpoch[space.id, default: 0] == spaceEpoch
        }
        navigationTarget = (space, channelID)
        navigationError = nil
        openingSpaceID = space.id; openingChannelID = channelID
        var spaceVerified = false
        defer {
            if navigationGeneration == navigation {
                openingSpaceID = nil; openingChannelID = nil
            }
        }
        // A hover is not authorization for a later click: membership is always
        // rechecked, but beside the history request rather than before it.
        let client = api
        let profileMark = profileUpdates.mark
        let detailRequest = Task { try await client.space(space.id) }
        var historyGuess: (channelID: String, task: Task<ChatHistory, Error>)?
        defer { detailRequest.cancel(); historyGuess?.task.cancel() }
        do {
            let key = navigationKey(spaceID: space.id, channelID: channelID)
            let prepared: PreparedNavigation?
            if contextHistory == nil, let entry = prefetches[key], entry.expires > Date(), entry.generation == generation {
                removePrefetch(key)
                prepared = try? await entry.task.value
                guard navigationGeneration == navigation, generation == attempt, cacheValid() else { return }
            } else {
                removePrefetch(key)
                prepared = nil
            }
            // The channel this space will most likely open; its history is used
            // only if the rechecked space opens that channel.
            if contextHistory == nil, let guess = channelID ?? prepared?.channelID ?? lastChannelBySpace[space.id],
               prepared?.channelID != guess, visitedNavigation(spaceID: space.id, channelID: guess)?.history == nil {
                historyGuess = (guess, Task { try await client.history(channelID: guess) })
            }
            let detail: SpaceDetail
            detail = try await self.fetchingProfiles(since: profileMark, { try await detailRequest.value }, people: { $0.profiles })
            guard navigationGeneration == navigation, generation == attempt, cacheValid() else { return }
            guard detail.space.id == space.id else { throw APIError(status: 502, message: "Couldn’t open this space.") }
            spaceVerified = true
            let restoredChannelID = channelID ?? prepared?.channelID ?? lastChannelBySpace[space.id]
            let restoredChannel = restoredChannelID.flatMap { id in detail.channels.first { $0.id == id } }
            let channel = channelID == nil ? (restoredChannel?.joined == true ? restoredChannel : detail.channels.first { $0.joined }) : restoredChannel
            if channelID != nil && channel == nil { throw APIError(status: 404, message: "This channel is no longer accessible.") }
            // Opening another channel needs its unread entry snapshot: ask for
            // it beside the history. It still resolves before any read is
            // acknowledged (unreadVisitReady), and is never taken after one.
            var unreadSnapshot: (channelID: String, task: Task<UnreadSpacesResponse?, Never>)?
            if let channel, channel.id != selectedChannelID, account != nil {
                let api = api
                unreadSnapshot = (channel.id, Task { try? await api.unreadSpaces() })
            }
            defer { unreadSnapshot?.task.cancel() }
            let history: ChatHistory?
            if let channel {
                if let contextHistory { history = contextHistory }
                else if let retained = visitedNavigation(spaceID: space.id, channelID: channel.id)?.history { history = retained }
                else if prepared?.channelID == channel.id { history = prepared?.history }
                else if let historyGuess, historyGuess.channelID == channel.id { history = try await historyGuess.task.value }
                else { history = try await api.history(channelID: channel.id) }
                guard navigationGeneration == navigation, generation == attempt, cacheValid() else { return }
                guard history?.space?.id == space.id, history?.channel?.id == channel.id else {
                    throw APIError(status: 502, message: "Couldn’t open this conversation.")
                }
            } else { history = nil }
            guard navigationGeneration == navigation, generation == attempt, cacheValid() else { return }
            // Keep the current conversation, draft and selection until the target is ready.
            if selectedSpaceID != space.id {
                await voicePresence.stop()
                guard navigationGeneration == navigation, generation == attempt, cacheValid() else { return }
            }
            selectedSpaceID = space.id
            selectedDirectMessageID = nil
            // The didSet's unread visit takes the snapshot; one it didn't take is dropped.
            openingUnreadSnapshot = unreadSnapshot
            unreadSnapshot = nil
            selectedChannelID = channel?.id
            openingUnreadSnapshot?.task.cancel(); openingUnreadSnapshot = nil
            visit = nil; visitReturn = nil
            self.detail = detail
            lastChannelBySpace[space.id] = channel?.id
            if let accountID = account?.id, channel?.joined != false {
                SpaceLanding.save(SpaceLanding(spaceID: space.id, channelID: channel?.id), accountID: accountID, defaults: landingDefaults)
            }
            // A space tile changes the channels shown in Browse. Only an
            // explicit channel selection, or joining the space, reveals chat on a phone.
            if channelID != nil || (reveal && channel != nil) || !narrowLayout { navigationOpen = false }
            navigationTarget = nil
            if let history {
                remember(PreparedNavigation(detail: detail, channelID: channel?.id, history: history))
                chat.directPeerID = nil
                if channel?.joined == true { await chat.open(history: history, displayName: account?.displayName ?? "Guest") }
                else { await chat.preview(history: history) }
            }
            else { await chat.stop() }
            guard navigationGeneration == navigation, generation == attempt, cacheValid() else {
                if navigationGeneration == navigation {
                    selectedSpaceID = nil; selectedChannelID = nil; self.detail = nil
                    await chat.stop()
                }
                return
            }
            if detail.space.demo == true { await self.presence.stop() }
            // A private channel's readers lead the member list.
            // A large space's payload lists only its first page; the rest load as the list scrolls.
            else {
                await self.presence.watch(spaceID: detail.space.id, members: detail.memberOrder(channelID: selectedChannelID),
                                          memberCount: detail.membersPaged ? detail.memberCount : nil, after: detail.members.last?.username)
            }
            guard navigationGeneration == navigation, generation == attempt, cacheValid() else { return }
            await voicePresence.watch(spaceID: detail.space.id, channels: detail.channels.filter(\.joined), demo: detail.space.demo == true)
            guard navigationGeneration == navigation, generation == attempt, cacheValid() else { return }
        } catch {
            guard navigationGeneration == navigation, generation == attempt, cacheValid() else { return }
            let missingSpace = (error as? APIError)?.status == 404 && !spaceVerified
            if missingSpace {
                // A passing notice, as web's: the space shown meanwhile may be
                // another one that works, and there is nothing to retry.
                navigationTarget = nil
                showSpaceNotice(Self.spaceGone)
                spaces.removeAll { $0.id == space.id }
                invitations.removeAll { $0.id == space.id }
                invalidateNavigation(spaceID: space.id)
            } else {
                navigationError = FriendlyError.message(for: error)
            }
            if let apiError = error as? APIError, [401, 403, 404].contains(apiError.status),
               selectedSpaceID == space.id, !spaceVerified || channelID == nil || selectedChannelID == channelID {
                if !spaceVerified { detail = nil; selectedSpaceID = nil }
                selectedChannelID = nil
                if visit != nil { visit = nil; visitReturn = nil }
                if voice.isActive(spaceID: space.id), !spaceVerified || channelID.map({ voice.isActive(channelID: $0) }) ?? true { voice.leaveImmediately() }
                await chat.stop()
                if !spaceVerified { await presence.stop(); await voicePresence.stop() }
            }
            if let apiError = error as? APIError, [401, 403, 404].contains(apiError.status) {
                invalidateNavigation(spaceID: space.id)
            }
        }
    }

    private func navigationKey(spaceID: String, channelID: String?) -> String { "\(spaceID):\(channelID ?? "")" }
    private func removePrefetch(_ key: String) {
        prefetches.removeValue(forKey: key)
        prefetchOrder.removeAll { $0 == key }
    }
    private func visitedNavigation(spaceID: String, channelID: String?) -> PreparedNavigation? {
        if let channelID { return visited[navigationKey(spaceID: spaceID, channelID: channelID)] }
        if let last = lastChannelBySpace[spaceID] { return visited[navigationKey(spaceID: spaceID, channelID: last)] }
        return visitedOrder.reversed().compactMap { visited[$0] }.first { $0.detail?.space.id == spaceID }
    }
    private func remember(_ value: PreparedNavigation) {
        let key = navigationKey(spaceID: value.detail?.space.id ?? "", channelID: value.channelID)
        visited[key] = value; visitedOrder.removeAll { $0 == key }; visitedOrder.append(key)
        while visitedOrder.count > 20 { visited.removeValue(forKey: visitedOrder.removeFirst()) }
    }
    private func rememberCurrentNavigation() {
        // A visited conversation is never a space's or the DM list's to restore.
        guard visit == nil, let snapshot = chat.currentSnapshot(), snapshot.hasNewer != true else { return }
        if let id = selectedDirectMessageID, snapshot.channel?.id == id, snapshot.space?.id == "" {
            guard directMessages.contains(where: { $0.id == id }) else { return }
            remember(PreparedNavigation(detail: nil, channelID: id, history: snapshot))
            return
        }
        guard let detail, snapshot.space?.id == detail.space.id else { return }
        lastChannelBySpace[detail.space.id] = snapshot.channel?.id
        remember(PreparedNavigation(detail: detail, channelID: snapshot.channel?.id, history: snapshot))
    }
    /// Drops cached spaces and histories. Each space's last channel stays (as
    /// web's does) until the account changes: it is only an ID, and opening
    /// the space reopens it only while you are still in it.
    private func clearNavigationCache() {
        navigationCacheEpoch += 1
        spaceCacheEpoch.removeAll()
        directHistoryTask?.cancel(); directHistoryTask = nil; openingDirectID = nil
        prefetches.values.forEach { $0.task.cancel() }
        prefetches.removeAll(); prefetchOrder.removeAll(); visited.removeAll(); visitedOrder.removeAll()
    }
    private func invalidateNavigation(spaceID: String? = nil, channelID: String? = nil) {
        if let spaceID, channelID == nil {
            spaceCacheEpoch[spaceID, default: 0] += 1
        } else {
            navigationCacheEpoch += 1
        }
        if let channelID { voicePresence.revoke(channelID: channelID) }
        let keys = Set(prefetches.keys).union(visited.keys).filter { key in
            if let spaceID, !key.hasPrefix("\(spaceID):") { return false }
            // A space-only prefetch may have selected this channel; drop these
            // speculative aliases too, rather than reintroducing revoked data.
            if let channelID, !key.hasSuffix(":\(channelID)"), !key.hasSuffix(":") { return false }
            return true
        }
        for key in keys { prefetches.removeValue(forKey: key)?.task.cancel(); visited.removeValue(forKey: key) }
        prefetchOrder.removeAll { keys.contains($0) }; visitedOrder.removeAll { keys.contains($0) }
        if let spaceID, channelID == nil { lastChannelBySpace.removeValue(forKey: spaceID) }
        if let channelID { lastChannelBySpace = lastChannelBySpace.filter { $0.value != channelID } }
    }
    var navigationCacheCounts: (prefetches: Int, visited: Int) { (prefetches.count, visited.count) }

    /// The owner as a person: the Owner badge, deleting the space, and the one
    /// member who can't leave or be removed. Capabilities use `can(_:)`.
    public var isOwner: Bool { account?.id == detail?.space.ownerId }
    public var canCreateSpace: Bool {
        guard account != nil, let limits else { return false }
        return spaces.filter { $0.ownerId == account?.id }.count < limits.ownedSpaces
            && spaces.filter { $0.demo != true }.count < limits.totalSpaces
    }
    public var canCreateChannel: Bool {
        guard can(Permission.manageChannels), let limits, let detail else { return false }
        return detail.channels.count < limits.channelsPerSpace
    }
    /// Manage channels adds categories up to the server's limit.
    public var canCreateCategory: Bool {
        guard can(Permission.manageChannels), let detail else { return false }
        return detail.categories.count < ChannelCategories.limit
    }
    /// The sidebar's channel groups: channel managers also see empty categories to fill.
    /// With the space's "Hide muted channels" on, channels muted on their own
    /// leave the list (the open one and your voice channel stay), and a
    /// member's category they empty goes with them.
    public var channelGroups: [ChannelGroup] {
        guard let detail else { return [] }
        let manager = can(Permission.manageChannels)
        let groups = detail.channelGroups(includeEmpty: manager)
        _ = muteExpiryTick
        guard let settings = notificationSettings, settings.hidesMutedChannels(spaceID: detail.space.id) else { return groups }
        var kept = Set(detail.channels.filter { voice.isActive(channelID: $0.id) }.map(\.id))
        if let selectedChannelID { kept.insert(selectedChannelID) }
        return groups.compactMap { group in
            let shown = settings.visibleChannels(group.channels, spaceID: detail.space.id, keeping: kept, now: Date(), id: \.id)
            if group.category != nil, shown.isEmpty, !group.channels.isEmpty, !manager { return nil }
            return ChannelGroup(category: group.category, channels: shown)
        }
    }
    /// The space's "Hide muted channels" toggle, for its menu.
    public func hidesMutedChannels(spaceID: String) -> Bool {
        notificationSettings?.hidesMutedChannels(spaceID: spaceID) ?? false
    }
    /// Turns a space's "Hide muted channels" on, or resets it (off). Saved
    /// like the space's voice override: optimistic, reverting on failure.
    public func setHideMutedChannels(_ hide: Bool, spaceID: String) async {
        var change = NotificationOverrideChange()
        change.hideMutedChannels = .some(hide ? true : nil)
        await saveOverride(change, for: .space(spaceID))
    }

    // MARK: Space permissions

    /// The viewer's bits in `space`, as the server sent them. Before it sends
    /// any (an older server), the owner holds every bit and anyone else the
    /// `@everyone` default, so nothing regresses.
    public func permissions(in space: Space?) -> Int64 {
        guard let space else { return 0 }
        return SpacePermissions.parse(space.permissions) ?? SpacePermissions.fallback(owner: account != nil && account?.id == space.ownerId)
    }
    /// The viewer's bits in the open space.
    public var spacePermissions: Int64 { permissions(in: detailSnapshot?.space) }
    /// Whether the viewer holds `permission` in the open space.
    // Permission reads use the raw snapshot: bits don't depend on profile overlays, and these run per row.
    public func can(_ permission: Int64) -> Bool { detailSnapshot != nil && SpacePermissions.has(spacePermissions, permission) }
    /// The open space has nothing to browse or accept, so the empty stage points at whoever can add channels.
    public var spaceHasNoChannels: Bool {
        guard let detail = detailSnapshot, !spaces.isEmpty else { return false }
        return detail.channels.isEmpty && detail.channelInvitations.isEmpty
    }
    /// The open space's owner, unless that's you (the API lists the owner first).
    public var spaceOwner: Member? { detail?.members.first { $0.owner && $0.id != account?.id } }
    /// The empty stage's Message button: opens your DM with the owner, previewing (never accepting) a request.
    public func messageSpaceOwner() async {
        guard let owner = spaceOwner else { return }
        await refreshDirectMessages()
        if let conversation = directMessages.first(where: { $0.group == nil && $0.peer?.id == owner.id }) {
            return await select(directMessage: conversation)
        }
        do { _ = try await createDirectMessage(username: owner.username) }
        catch { self.error = FriendlyError.message(for: error) }
    }
    /// Whether the viewer holds `permission` in `space` (a rail menu's space, open or not).
    public func can(_ permission: Int64, in space: Space) -> Bool {
        let listed = spaces.first(where: { $0.id == space.id }) ?? space
        let source: Space? = detailSnapshot?.space.id == space.id ? detailSnapshot?.space : listed
        return SpacePermissions.has(permissions(in: source), permission)
    }
    /// Any bit that opens Space settings.
    public static let spaceSettingsPermissions: [Int64] = [
        Permission.manageSpace, Permission.manageRoles, Permission.manageChannels, Permission.viewSettings,
        Permission.viewAuditLog, Permission.createInvites, Permission.manageInvites, Permission.removeMembers,
    ]
    /// Space settings opens for anyone with a bit it shows.
    public var canOpenSpaceSettings: Bool { Self.spaceSettingsPermissions.contains { can($0) } }
    public func canOpenSpaceSettings(_ space: Space) -> Bool { Self.spaceSettingsPermissions.contains { can($0, in: space) } }
    /// Channel settings: renaming, privacy and deleting need Manage channels;
    /// Permissions opens with View settings or Manage roles.
    public var canOpenChannelSettings: Bool {
        can(Permission.manageChannels) || can(Permission.manageRoles) || can(Permission.viewSettings)
    }

    /// The viewer's bits in `channel`, as the server sent them, or the same
    /// fallback as the space's before it sends any.
    public func channelPermissions(_ channel: Channel) -> Int64 {
        if let bits = SpacePermissions.parse(channel.permissions) { return bits }
        guard let detail = detailSnapshot, detail.space.id == channel.spaceId else { return SpacePermissions.all }
        return SpacePermissions.fallback(owner: account != nil && account?.id == detail.space.ownerId)
    }
    /// Bits in a conversation by id: the open space's channel, or every bit
    /// for DMs and anything outside it (the server still checks).
    public func channelPermissions(channelID: String?) -> Int64 {
        guard let channelID, let channel = detailSnapshot?.channels.first(where: { $0.id == channelID }) else { return SpacePermissions.all }
        return channelPermissions(channel)
    }
    /// Bits in a channel of the open space; nil for DMs and anything else.
    public func spaceChannelPermissions(channelID: String) -> Int64? {
        guard let detail = detailSnapshot, detail.space.demo != true, let channel = detail.channels.first(where: { $0.id == channelID }) else { return nil }
        return channelPermissions(channel)
    }
    public func can(_ permission: Int64, inChannel channelID: String?) -> Bool {
        SpacePermissions.has(channelPermissions(channelID: channelID), permission)
    }

    /// The viewer's roles in the open space: their row in the member list, or
    /// the one `loadViewerRoles` found in a large space.
    @ObservationIgnored private var viewerRoleIDs: (spaceID: String, ids: [String])?
    public var viewerRoles: [String]? {
        guard let detail = detailSnapshot, let account else { return nil }
        if let row = detail.members.first(where: { $0.id == account.id }), let ids = row.roleIds { return ids }
        return viewerRoleIDs.flatMap { $0.spaceID == detail.space.id ? $0.ids : nil }
    }
    /// Your rank: your highest role's position; the owner outranks everyone.
    public var viewerRank: Int {
        guard let detail = detailSnapshot else { return 0 }
        return account?.id == detail.space.ownerId ? Int.max : detail.rank(roleIds: viewerRoles)
    }
    /// Finds your roles when a large space's first page doesn't list you.
    public func loadViewerRoles() async {
        guard let detail, let account, let username = account.username,
              !detail.members.contains(where: { $0.id == account.id }) else { return }
        let attempt = generation
        guard let page = try? await api.spaceMemberPage(spaceID: detail.space.id, query: username), generation == attempt,
              let row = page.members.first(where: { $0.id == account.id }) else { return }
        viewerRoleIDs = (detail.space.id, row.roleIds ?? [])
        rolesRevision += 1
    }
    /// Bumped when roles or your roles load, so role views re-render.
    public private(set) var rolesRevision = 0
    /// Manage roles edits `@everyone` and roles below your rank (the owner: all).
    public func canEdit(role: SpaceRole) -> Bool {
        _ = rolesRevision
        guard can(Permission.manageRoles) else { return false }
        return isOwner || role.everyone || role.position < viewerRank
    }
    /// Roles you can give or take away: below your rank, never `@everyone`.
    public var assignableRoles: [SpaceRole] {
        (detail?.orderedRoles ?? []).filter { !$0.everyone && canEdit(role: $0) }
    }
    /// Bits you may grant: only those you hold.
    public func canGrant(_ permission: Int64) -> Bool { SpacePermissions.has(spacePermissions, permission) }
    /// Remove members needs a rank above theirs; nobody removes the owner.
    public func canRemove(_ member: Member) -> Bool {
        guard can(Permission.removeMembers), !member.owner, member.id != account?.id, let detail else { return false }
        _ = rolesRevision
        return isOwner || detail.rank(roleIds: member.roleIds) < viewerRank
    }

    /// After a role change here: the open space again for its roles and bits.
    private func reloadPermissions(spaceID: String) async {
        invalidateNavigation(spaceID: spaceID)
        await reconcileMembership()
    }

    public func createRole(name: String, color: Int?, permissions: Int64?, template: String?) async throws -> SpaceRole {
        guard let id = detail?.space.id, can(Permission.manageRoles) else { throw CancellationError() }
        let attempt = generation
        let role = try await api.createRole(spaceID: id, name: name, color: color, permissions: permissions, template: template)
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        if var current = detailSnapshot, current.space.id == id {
            current.roles = (current.roles.filter { $0.id != role.id } + [role]).sorted { $0.everyone != $1.everyone ? !$0.everyone : $0.position > $1.position }
            detailSnapshot = current
        }
        await reloadPermissions(spaceID: id)
        return role
    }

    /// `color` nil leaves it, `.some(nil)` clears it.
    public func updateRole(_ role: SpaceRole, name: String?, color: Int??, permissions: Int64?) async throws -> SpaceRole {
        guard let id = detail?.space.id, can(Permission.manageRoles) else { throw CancellationError() }
        let attempt = generation
        let updated = try await api.updateRole(spaceID: id, roleID: role.id, name: role.everyone ? nil : name, color: color, permissions: permissions)
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        if var current = detailSnapshot, current.space.id == id {
            current.roles = current.roles.map { $0.id == updated.id ? updated : $0 }
            detailSnapshot = current
        }
        await reloadPermissions(spaceID: id)
        return updated
    }

    public func deleteRole(_ role: SpaceRole) async throws {
        guard let id = detail?.space.id, can(Permission.manageRoles), !role.everyone else { throw CancellationError() }
        let attempt = generation
        try await api.deleteRole(spaceID: id, roleID: role.id)
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        if var current = detailSnapshot, current.space.id == id {
            current.roles.removeAll { $0.id == role.id }
            detailSnapshot = current.with(members: current.members.map { member in
                var member = member; member.roleIds = member.roleIds?.filter { $0 != role.id }; return member
            })
        }
        await reloadPermissions(spaceID: id)
    }

    /// `ids`: every role but `@everyone`, highest first.
    public func reorderRoles(_ ids: [String]) async throws {
        guard let id = detail?.space.id, can(Permission.manageRoles) else { throw CancellationError() }
        let attempt = generation
        if var current = detailSnapshot, current.space.id == id {
            // Show the new order at once; positions count down to 1 above @everyone.
            let byID = Dictionary(current.roles.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            var ordered = ids.compactMap { byID[$0] }
            for index in ordered.indices { ordered[index].position = ordered.count - index }
            current.roles = ordered + current.roles.filter(\.everyone)
            detailSnapshot = current
        }
        do { try await api.reorderRoles(spaceID: id, roleIDs: ids) } catch {
            if generation == attempt { await reloadPermissions(spaceID: id) }
            throw error
        }
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        await reloadPermissions(spaceID: id)
    }

    /// Sets `member`'s roles; roles at or above your rank stay as they were.
    @discardableResult
    public func setMemberRoles(_ member: Member, roleIds: [String]) async throws -> [String] {
        guard let id = detail?.space.id, can(Permission.manageRoles) else { throw CancellationError() }
        let attempt = generation
        let saved = try await api.setMemberRoles(spaceID: id, userID: member.id, roleIDs: roleIds)
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        if let current = detailSnapshot, current.space.id == id {
            detailSnapshot = current.with(members: current.members.map { row in
                guard row.id == member.id else { return row }
                var row = row; row.roleIds = saved; return row
            })
        }
        if member.id == account?.id { await reloadPermissions(spaceID: id) }
        return saved
    }

    public func channelOverwrites(_ channel: Channel) async throws -> [ChannelOverwrite] {
        guard let id = detail?.space.id, can(Permission.viewSettings) || can(Permission.manageRoles) else { throw CancellationError() }
        let attempt = generation
        let overwrites = try await api.channelOverwrites(spaceID: id, channelID: channel.id)
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        return overwrites
    }

    /// Saves one overwrite; both lists empty removes it (nil).
    public func setChannelOverwrite(_ channel: Channel, _ overwrite: ChannelOverwrite) async throws -> ChannelOverwrite? {
        guard let id = detail?.space.id, can(Permission.manageRoles) else { throw CancellationError() }
        let attempt = generation
        let saved: ChannelOverwrite?
        if overwrite.allowBits == 0 && overwrite.denyBits == 0 {
            do { try await api.deleteChannelOverwrite(spaceID: id, channelID: channel.id, kind: overwrite.type, targetID: overwrite.targetId) }
            catch let error as APIError where error.status == 404 {}
            saved = nil
        } else {
            saved = try await api.setChannelOverwrite(spaceID: id, channelID: channel.id, overwrite: overwrite)
        }
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        await reloadPermissions(spaceID: id)
        return saved
    }

    public func deleteChannelOverwrite(_ channel: Channel, _ overwrite: ChannelOverwrite) async throws {
        guard let id = detail?.space.id, can(Permission.manageRoles) else { throw CancellationError() }
        let attempt = generation
        do { try await api.deleteChannelOverwrite(spaceID: id, channelID: channel.id, kind: overwrite.type, targetID: overwrite.targetId) }
        catch let error as APIError where error.status == 404 {}
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        await reloadPermissions(spaceID: id)
    }

    /// One page of the open space's audit log, newest first.
    public func auditLog(before: String? = nil, action: String? = nil, channelID: String? = nil) async throws -> AuditLogPage {
        guard let id = detail?.space.id, can(Permission.viewAuditLog) else { throw CancellationError() }
        let attempt = generation
        let page = try await api.auditLog(spaceID: id, before: before, action: action, channelID: channelID)
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        return page
    }
    /// Category ids this device keeps collapsed, across spaces and launches.
    public private(set) var collapsedCategoryIDs: Set<String> = ChannelCategories.savedCollapsed()
    public func setCategory(_ id: String, collapsed: Bool) {
        guard collapsedCategoryIDs.contains(id) != collapsed else { return }
        if collapsed { collapsedCategoryIDs.insert(id) } else { collapsedCategoryIDs.remove(id) }
        ChannelCategories.saveCollapsed(collapsedCategoryIDs)
    }

    public func createSpace(name: String) async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        clearNavigationCache()
        let attempt = generation
        if let error = WorkspaceValidation.spaceNameError(name) { throw APIError(status: 400, message: error) }
        let created = try await api.createSpace(name: name)
        guard generation == attempt, account != nil else { throw CancellationError() }
        spaces.append(created)
        await select(space: created)
    }

    public func renameSpace(_ name: String) async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        guard let detail else { return }
        clearNavigationCache()
        let attempt = generation
        if let error = WorkspaceValidation.spaceNameError(name) { throw APIError(status: 400, message: error) }
        let updated = try await api.updateSpace(id: detail.space.id, name: name)
        guard generation == attempt, self.detail?.space.id == detail.space.id else { throw CancellationError() }
        replace(detail: detail.with(space: updated))
    }

    /// Owner only: uploads a prepared picture as the open space's icon,
    /// then shows it in the rail, list and header.
    public func changeSpaceIcon(_ picture: PreparedPicture) async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        guard let detail else { return }
        clearNavigationCache()
        let attempt = generation
        let updated = try await ProfilePictureUploader.uploadSpaceIcon(picture, spaceID: detail.space.id, api: api)
        applySpaceIcon(updated, to: detail, attempt: attempt)
    }

    /// Owner only: back to the space's initial.
    public func removeSpaceIcon() async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        guard let detail else { return }
        clearNavigationCache()
        let attempt = generation
        let updated = try await api.removeSpaceIcon(spaceID: detail.space.id)
        applySpaceIcon(updated, to: detail, attempt: attempt)
    }

    /// The changed space everywhere it shows, even if another space is open by now.
    private func applySpaceIcon(_ updated: Space, to detail: SpaceDetail, attempt: Int) {
        guard generation == attempt, updated.id == detail.space.id else { return }
        // The completion's space may omit fields the list carries (`demo`, `inviter`).
        func merged(_ space: Space) -> Space {
            var space = space
            space.iconAsset = updated.iconAsset
            space.iconUrl = updated.iconUrl
            return space
        }
        if let current = self.detail, current.space.id == updated.id {
            replace(detail: current.with(space: merged(current.space)))
        } else {
            spaces = spaces.map { $0.id == updated.id ? merged($0) : $0 }
        }
    }

    public func deleteCurrentSpace() async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        guard let id = detail?.space.id else { return }
        clearNavigationCache()
        let attempt = generation
        try await api.deleteSpace(id: id)
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        if voice.isActive(spaceID: id) { voice.leaveImmediately() }
        await removeCurrentSpace(id: id)
    }

    public func leaveCurrentSpace() async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        guard let account, let id = detail?.space.id else { return }
        clearNavigationCache()
        let attempt = generation
        try await api.removeSpaceMember(spaceID: id, memberID: account.id)
        guard generation == attempt, self.account?.id == account.id, detail?.space.id == id else { throw CancellationError() }
        if voice.isActive(spaceID: id) { voice.leaveImmediately() }
        await removeCurrentSpace(id: id)
    }

    public func addSpaceMember(username: String, spaceID: String? = nil) async throws {
        guard let spaceID = spaceID ?? detail?.space.id else { return }
        if let error = WorkspaceValidation.usernameError(username) { throw APIError(status: 400, message: error) }
        let attempt = generation
        let member = try await api.addSpaceMember(spaceID: spaceID, username: username)
        guard generation == attempt else { throw CancellationError() }
        if self.detail?.space.id == spaceID {
            pendingMembers.removeAll { $0.id == member.id }
            pendingMembers.append(member)
        }
    }

    public func loadSpaceInvitations() async throws {
        guard let id = detail?.space.id, canSeeInvitations else { pendingMembers = []; return }
        let attempt = generation
        let members = try await fetchingProfiles({ try await api.spaceInvitations(spaceID: id) }, people: { $0.map(\.profile) })
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        pendingMembers = members
    }

    public func cancelSpaceInvitation(_ member: Member) async throws {
        guard let id = detail?.space.id else { return }
        let attempt = generation
        try await api.cancelSpaceInvitation(spaceID: id, userID: member.id)
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        pendingMembers.removeAll { $0.id == member.id }
    }

    public func acceptInvitation(_ invitation: Space) async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        let attempt = generation
        let accepted = try await api.acceptSpaceInvitation(spaceID: invitation.id)
        guard generation == attempt else { throw CancellationError() }
        invitations.removeAll { $0.id == invitation.id }
        spaces.removeAll { $0.id == accepted.id }; spaces.append(accepted)
        await navigate(space: accepted, channelID: nil, reveal: true)
    }

    // MARK: Invite links

    /// The shareable URL for a link code, on the configured server's origin.
    public func inviteLinkURL(_ code: String) -> String { InviteLinks.url(code: code, baseURL: api.baseURL) }

    /// Opens "Join with invite link" for a link from another app
    /// (`caper://invite/<code>`, or `https://caper.chat/invite/<code>` on iPhone)
    /// with its preview loading. Signed out or before the profile is finished,
    /// the link waits for sign-in and onboarding. A newer link replaces a
    /// waiting one; anything that is not an invite link is ignored.
    public func openInviteLink(_ url: URL) {
        // caper://share: the Share extension handed something over.
        if url.scheme?.lowercased() == ShareInbox.urlScheme, url.host?.lowercased() == ShareInbox.urlHost { receiveShares(); return }
        // Message links share every entry point invite links have.
        if openMessageLink(url) { return }
        guard let code = InviteLinks.code(opening: url) else { return }
        // One universal link can arrive both as a URL and as a browsing activity.
        let now = Date()
        if let last = lastOpenedInvite, last.code == code, now.timeIntervalSince(last.at) < 1 { return }
        lastOpenedInvite = (code, now)
        openedInviteLink = OpenedInviteLink(link: url.absoluteString)
        landingDefaults.set(
            ["link": url.absoluteString, "savedAt": now.timeIntervalSince1970],
            forKey: Self.pendingInviteKey
        )
    }

    /// Whether the open view is a solo non-demo space where the viewer can invite people.
    public var soloSpaceCanInvite: Bool {
        guard selectedDirectMessageID == nil, visit == nil, let detail, detail.space.demo != true else { return false }
        let count = detail.memberCount ?? detail.members.count
        return count <= 1 && can(Permission.createInvites)
    }

    /// The opened link, once the workspace (signed in, profile finished,
    /// spaces loaded) can show its dialog.
    public var deliverableInviteLink: OpenedInviteLink? {
        guard phase == .ready, account != nil, spacesLoaded, !restoringWorkspace else { return nil }
        return openedInviteLink
    }

    /// Hands the opened link to the dialog that shows it, exactly once.
    public func takeInviteLink() -> OpenedInviteLink? {
        guard let link = deliverableInviteLink else { return nil }
        openedInviteLink = nil
        landingDefaults.removeObject(forKey: Self.pendingInviteKey)
        return link
    }

    // MARK: Sharing into Caper

    /// Opens the conversation the newest share from the Share extension picked
    /// (ShareInbox), with its files staged in the composer, where the attachment
    /// editor works as for picked files, and its text after the draft. Nothing
    /// is sent until you press Send. Runs on `caper://share`, when the app
    /// becomes active and once the workspace is ready; a share for another
    /// account is dropped.
    public func receiveShares() {
        guard phase == .ready, let account, spacesLoaded, !restoringWorkspace, !placingShare,
              let share = ShareInbox.takeNewest() else { return }
        guard share.items.accountId == account.id else { ShareInbox.remove(share.folder); return }
        placingShare = true
        Task { [weak self] in
            await self?.place(share.items, from: share.folder)
            ShareInbox.remove(share.folder)
            self?.placingShare = false
        }
    }

    private func place(_ items: SharedItems, from folder: URL) async {
        let attempt = generation
        let destination = items.destination
        if destination.direct { await openDirectMessage(id: destination.id) }
        else if let spaceID = destination.spaceId { await openChannel(spaceID: spaceID, channelID: destination.id) }
        guard generation == attempt else { return }
        guard chat.channelID == destination.id else {
            error = "That conversation isn’t available anymore, so nothing was shared."
            return
        }
        if !items.text.isEmpty {
            chat.draft = chat.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? items.text : chat.draft.replacingOccurrences(
                of: "\\s+$", with: "", options: .regularExpression) + "\n" + items.text
        }
        guard !items.files.isEmpty else { return }
        // The conversation's upload check answers just after it opens.
        for _ in 0..<60 where !chat.uploadsChecked { try? await Task.sleep(for: .milliseconds(250)) }
        guard generation == attempt, chat.channelID == destination.id else { return }
        guard chat.canAttach else {
            error = "File uploads are unavailable right now, so the shared files weren’t attached."
            return
        }
        chat.addAttachments(items.files.compactMap { try? AttachmentStaging.stage(copying: folder.appendingPathComponent($0)) })
    }

    /// Writes your channels and DMs, most recent first, where the Share
    /// extension lists them (it never holds your session). Refreshed when the
    /// workspace opens and when you leave the app, at most once a minute.
    func refreshShareRecents(force: Bool = false) {
        guard ShareInbox.root != nil, let accountID = account?.id else { return }
        if !force, let at = shareRecentsAt, Date().timeIntervalSince(at) < 60 { return }
        shareRecentsAt = Date()
        let attempt = generation
        Task { [weak self] in
            guard let self, let destinations = try? await self.api.forwardDestinations(),
                  self.generation == attempt, self.account?.id == accountID else { return }
            ShareInbox.saveRecents(ShareRecents(accountId: accountID, destinations: destinations.map {
                ShareDestination(id: $0.id, name: $0.name, spaceName: $0.spaceName, spaceId: $0.spaceId, direct: $0.direct)
            }))
        }
    }

    public func invitePreview(code: String) async throws -> InvitePreview {
        let attempt = generation
        let preview = try await api.invitePreview(code: code)
        guard generation == attempt else { throw CancellationError() }
        return preview
    }

    /// Joins by link (or finds the space already joined), refreshes the space
    /// list and opens the link's channel, or the space's default one.
    public func joinInvite(code: String) async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        clearNavigationCache()
        let attempt = generation
        let order = spaceOrderRevision
        let result = try await api.joinInvite(code: code)
        guard generation == attempt, account != nil else { throw CancellationError() }
        // A failed refresh still opens the joined space; the periodic reconcile catches up.
        if let response = try? await api.spaces(), generation == attempt {
            limits = response.limits
            spaces = fetchedSpaces(response.spaces, order: order)
            invitations = response.invitations
            spacesLoaded = true
        }
        guard generation == attempt, account != nil else { throw CancellationError() }
        invitations.removeAll { $0.id == result.space.id }
        let space = spaces.first { $0.id == result.space.id } ?? result.space
        if !spaces.contains(where: { $0.id == space.id }) { spaces.append(space) }
        await navigate(space: space, channelID: result.channelId, reveal: true)
    }

    /// Invite links and pending invitations: View settings, Create invites or Manage invites.
    public var canSeeInvitations: Bool { can(Permission.viewSettings) || can(Permission.createInvites) || can(Permission.manageInvites) }

    /// The open space's live links, newest first.
    public func loadInviteLinks() async throws -> [InviteLink] {
        guard let id = detail?.space.id, canSeeInvitations else { return [] }
        let attempt = generation
        let links = try await api.inviteLinks(spaceID: id)
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        return links
    }

    public func defaultInviteLink(channelID: String? = nil) async throws -> InviteLink {
        guard let id = detail?.space.id, can(Permission.createInvites) else { throw CancellationError() }
        let attempt = generation
        let link = try await api.defaultInviteLink(spaceID: id, channelID: channelID)
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        return link
    }

    public func createInviteLink(channelID: String?, maxAge: Int?, maxUses: Int?) async throws -> InviteLink {
        guard let id = detail?.space.id, can(Permission.createInvites) else { throw CancellationError() }
        let attempt = generation
        let link = try await api.createInviteLink(spaceID: id, channelID: channelID, maxAge: maxAge, maxUses: maxUses)
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        return link
    }

    public func regenerateInviteLink(_ current: InviteLink) async throws -> InviteLink {
        guard let id = detail?.space.id, can(Permission.manageInvites) else { throw CancellationError() }
        let attempt = generation
        let link = try await api.regenerateInviteLink(spaceID: id, code: current.code)
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        return link
    }

    public func revokeInviteLink(_ link: InviteLink) async throws {
        guard let id = detail?.space.id, can(Permission.manageInvites) else { throw CancellationError() }
        let attempt = generation
        try await api.revokeInviteLink(spaceID: id, code: link.code)
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
    }

    /// The open space's vanity link: `change` nil loads it, `.some(nil)` turns
    /// it off, and `.some(name)` claims `name`. Returns the name in effect.
    public func vanityLink(change: String?? = nil) async throws -> String? {
        guard let id = detail?.space.id, change == nil ? can(Permission.viewSettings) || can(Permission.manageInvites) : can(Permission.manageInvites)
        else { throw CancellationError() }
        let attempt = generation
        let code: String?
        switch change {
        case .none: code = try await api.vanityLink(spaceID: id)
        case .some(.none): try await api.removeVanityLink(spaceID: id); code = nil
        case .some(.some(let name)): code = try await api.setVanityLink(spaceID: id, code: name)
        }
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        return code
    }

    /// Where the open space's "joined the space" messages go (Manage space): a
    /// public channel's id, or nil for Off. The space's detail keeps the
    /// channel the server saved.
    public func setJoinChannel(_ channelID: String?) async throws {
        guard let id = detail?.space.id, can(Permission.manageSpace) else { throw CancellationError() }
        let attempt = generation
        let saved = try await api.setJoinChannel(spaceID: id, channelID: channelID)
        guard generation == attempt, detail?.space.id == id else { throw CancellationError() }
        detailSnapshot?.joinChannelId = saved
    }

    // MARK: The official Caper space

    /// After the space list loads (right after onboarding, or on the next
    /// launch for older accounts): asks once whether to offer the official
    /// space. Best effort; a failure shows nothing.
    private func checkOfficialSpaceOffer(generation attempt: Int) {
        guard officialOfferGeneration != attempt else { return }
        officialOfferGeneration = attempt
        let api = api
        Task { [weak self] in
            guard let offer = try? await api.officialSpace(), let self, self.generation == attempt, self.account != nil,
                  offer.shows, let space = offer.space, !self.spaces.contains(where: { $0.id == space.id }) else { return }
            self.officialSpaceOffer = offer
        }
    }

    /// Join space on the offer, which also answers it. The space joins the
    /// rail; an account with no other space opens it at its landing channel,
    /// and anyone else stays where they are with a short notice.
    public func joinOfficialSpace() async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        let attempt = generation
        let result = try await api.joinOfficialSpace()
        guard generation == attempt, account != nil else { throw CancellationError() }
        let first = spaces.allSatisfy { $0.demo == true }
        invitations.removeAll { $0.id == result.space.id }
        if let index = spaces.firstIndex(where: { $0.id == result.space.id }) { spaces[index] = result.space }
        else { spaces.append(result.space) }
        spacesLoaded = true
        if first { await navigate(space: result.space, channelID: result.channelId) }
        else { showSpaceNotice(OfficialSpace.joinedNotice(result.space)) }
    }

    /// Not now: the offer doesn't come back on any device.
    public func dismissOfficialSpace() async throws {
        let attempt = generation
        try await api.dismissOfficialSpace()
        guard generation == attempt else { throw CancellationError() }
    }

    static let spaceGone = "This space is no longer available."

    func showSpaceNotice(_ text: String) {
        spaceNotice = text
        spaceNoticeClear?.cancel()
        spaceNoticeClear = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(8)) } catch { return }
            self?.spaceNotice = nil
        }
    }

    public func dismissSpaceNotice() {
        spaceNoticeClear?.cancel(); spaceNoticeClear = nil; spaceNotice = nil
    }

    public func declineInvitation(_ invitation: Space) async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        let attempt = generation
        try await api.declineSpaceInvitation(spaceID: invitation.id)
        guard generation == attempt else { throw CancellationError() }
        invitations.removeAll { $0.id == invitation.id }
    }

    public func removeSpaceMember(_ member: Member) async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        guard var detail else { return }
        clearNavigationCache()
        let attempt = generation
        try await api.removeSpaceMember(spaceID: detail.space.id, memberID: member.id)
        guard generation == attempt, self.detail?.space.id == detail.space.id else { throw CancellationError() }
        detail = detail.with(members: detail.members.filter { $0.id != member.id })
        // A removal can't make a small space look paged.
        if let count = detail.memberCount { detail.memberCount = max(0, count - 1) }
        replace(detail: detail)
    }

    @discardableResult
    public func createChannel(name: String, privateChannel: Bool, categoryID: String? = nil) async throws -> Channel? {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        guard var detail else { return nil }
        clearNavigationCache()
        let attempt = generation
        let clean = name.hasSuffix("-") ? String(name.dropLast()) : name
        if let error = WorkspaceValidation.channelNameError(clean) { throw APIError(status: 400, message: error) }
        let category = categoryID.flatMap { id in detail.categories.contains { $0.id == id } ? id : nil }
        let created = try await api.createChannel(spaceID: detail.space.id, name: clean, privateChannel: privateChannel, categoryID: category)
        // Older servers ignore the category and leave it out of the reply.
        let channel = created.categoryId == nil && category != nil ? created.inCategory(category) : created
        guard generation == attempt, self.detail?.space.id == detail.space.id else { throw CancellationError() }
        detail = detail.with(channels: detail.channels + [channel])
        replace(detail: detail)
        await select(channel: channel)
        return channel
    }

    public func updateChannel(_ channel: Channel, name: String, privateChannel: Bool) async throws -> Channel {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        guard var detail else { return channel }
        clearNavigationCache()
        let attempt = generation
        let clean = name.hasSuffix("-") ? String(name.dropLast()) : name
        if let error = WorkspaceValidation.channelNameError(clean) { throw APIError(status: 400, message: error) }
        let updated = try await api.updateChannel(spaceID: detail.space.id, channelID: channel.id, name: clean, privateChannel: privateChannel)
        guard generation == attempt, self.detail?.space.id == detail.space.id else { throw CancellationError() }
        detail = detail.with(channels: detail.channels.map { $0.id == updated.id ? updated : $0 })
        replace(detail: detail)
        return updated
    }

    /// Lists `channel` under a category, or under none (owner only).
    @discardableResult
    public func setChannelCategory(_ channel: Channel, categoryID: String?) async throws -> Channel {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        guard var detail else { return channel }
        clearNavigationCache()
        let attempt = generation
        try await api.setChannelCategory(spaceID: detail.space.id, channelID: channel.id, categoryID: categoryID)
        guard generation == attempt, self.detail?.space.id == detail.space.id else { throw CancellationError() }
        let moved = (detail.channels.first { $0.id == channel.id } ?? channel).inCategory(categoryID)
        detail = detail.with(channels: detail.channels.map { $0.id == moved.id ? moved : $0 })
        replace(detail: detail)
        return moved
    }

    @discardableResult
    public func createCategory(name: String, emoji: String?) async throws -> ChannelCategory? {
        guard var detail else { return nil }
        let clean = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if let error = ChannelCategories.nameError(clean) { throw APIError(status: 400, message: error) }
        let attempt = generation
        let category = try await api.createCategory(spaceID: detail.space.id, name: clean, emoji: emoji)
        guard generation == attempt, self.detail?.space.id == detail.space.id else { throw CancellationError() }
        detail = self.detail ?? detail
        detail = detail.with(categories: detail.categories.filter { $0.id != category.id } + [category])
        replace(detail: detail)
        return category
    }

    @discardableResult
    public func updateCategory(_ category: ChannelCategory, name: String, emoji: String?) async throws -> ChannelCategory {
        guard var detail else { return category }
        let clean = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if let error = ChannelCategories.nameError(clean) { throw APIError(status: 400, message: error) }
        let attempt = generation
        let updated = try await api.updateCategory(spaceID: detail.space.id, categoryID: category.id, name: clean, emoji: emoji)
        guard generation == attempt, self.detail?.space.id == detail.space.id else { throw CancellationError() }
        detail = self.detail ?? detail
        detail = detail.with(categories: detail.categories.map { $0.id == updated.id ? updated : $0 })
        replace(detail: detail)
        return updated
    }

    /// Its channels stay, listed without a category.
    public func deleteCategory(_ category: ChannelCategory) async throws {
        guard var detail else { return }
        let attempt = generation
        try await api.deleteCategory(spaceID: detail.space.id, categoryID: category.id)
        guard generation == attempt, self.detail?.space.id == detail.space.id else { throw CancellationError() }
        detail = self.detail ?? detail
        detail = detail.with(channels: detail.channels.map { $0.categoryId == category.id ? $0.inCategory(nil) : $0 },
                             categories: detail.categories.filter { $0.id != category.id })
        replace(detail: detail)
        setCategory(category.id, collapsed: false)
    }

    public func deleteChannel(_ channel: Channel) async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        guard var detail else { return }
        clearNavigationCache()
        let attempt = generation
        try await api.deleteChannel(spaceID: detail.space.id, channelID: channel.id)
        guard generation == attempt, self.detail?.space.id == detail.space.id else { throw CancellationError() }
        if voice.isActive(channelID: channel.id) { voice.leaveImmediately() }
        voicePresence.revoke(channelID: channel.id)
        detail = detail.with(channels: detail.channels.filter { $0.id != channel.id })
        replace(detail: detail)
        if selectedChannelID == channel.id {
            if let first = detail.channels.first(where: \.joined) { await select(channel: first) }
            else { selectedChannelID = nil; await chat.stop() }
        }
    }

    public func channelMembers(_ channel: Channel) async throws -> [Member] {
        guard let spaceID = detail?.space.id else { return [] }
        let attempt = generation
        let members = try await fetchingProfiles({ try await api.channelMembers(spaceID: spaceID, channelID: channel.id) }, people: { $0.map(\.profile) })
        guard generation == attempt, detail?.space.id == spaceID else { throw CancellationError() }
        return members.map { profiled($0) }
    }

    public func channelInvitations(_ channel: Channel) async throws -> [Member] {
        guard let spaceID = detail?.space.id else { return [] }
        let attempt = generation
        let invitations = try await fetchingProfiles({ try await api.channelInvitations(spaceID: spaceID, channelID: channel.id) }, people: { $0.map(\.profile) })
        guard generation == attempt, detail?.space.id == spaceID else { throw CancellationError() }
        return invitations.map { profiled($0) }
    }

    public func addChannelMember(_ channel: Channel, username: String) async throws -> Member {
        guard let spaceID = detail?.space.id else { throw APIError(status: 400, message: "No space is selected.") }
        if let error = WorkspaceValidation.usernameError(username) { throw APIError(status: 400, message: error) }
        clearNavigationCache()
        let attempt = generation
        let member = try await api.addChannelMember(spaceID: spaceID, channelID: channel.id, username: username)
        guard generation == attempt, detail?.space.id == spaceID else { throw CancellationError() }
        return member
    }

    public func removeChannelMember(_ channel: Channel, member: Member) async throws {
        guard let spaceID = detail?.space.id else { return }
        clearNavigationCache()
        let attempt = generation
        try await api.removeChannelMember(spaceID: spaceID, channelID: channel.id, memberID: member.id)
        guard generation == attempt, detail?.space.id == spaceID else { throw CancellationError() }
    }

    public func joinChannel(_ channel: Channel) async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        guard let spaceID = detail?.space.id else { return }
        let attempt = generation
        clearNavigationCache()
        _ = try await api.joinChannel(spaceID: spaceID, channelID: channel.id)
        guard generation == attempt, detail?.space.id == spaceID else { throw CancellationError() }
        try await refreshDetail(spaceID: spaceID, selecting: channel.id)
    }

    public func leaveChannel(_ channel: Channel) async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        guard let spaceID = detail?.space.id else { return }
        let attempt = generation
        let navigation = navigationGeneration
        clearNavigationCache()
        try await api.leaveChannel(spaceID: spaceID, channelID: channel.id)
        guard generation == attempt, detail?.space.id == spaceID else { throw CancellationError() }
        if voice.isActive(channelID: channel.id) { voice.leaveImmediately() }
        voicePresence.revoke(channelID: channel.id)
        let selecting = selectedChannelID == channel.id ? nil : selectedChannelID
        if let current = detail {
            let channels = current.channels.compactMap { item -> Channel? in
                guard item.id == channel.id else { return item }
                // Only Administrator (the owner holds it) keeps seeing a private channel it left.
                if item.private && !can(Permission.administrator) { return nil }
                return Channel(id: item.id, spaceId: item.spaceId, name: item.name, private: item.private, joined: false, categoryId: item.categoryId,
                               permissions: item.permissions)
            }
            replace(detail: current.with(channels: channels))
        }
        if selectedChannelID == channel.id { selectedChannelID = nil; await chat.stop() }
        guard generation == attempt, navigationGeneration == navigation, detail?.space.id == spaceID else { throw CancellationError() }
        try await refreshDetail(spaceID: spaceID, selecting: selecting)
    }

    public func acceptChannelInvitation(_ invitation: ChannelInvitation) async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        guard let spaceID = detail?.space.id else { return }
        let attempt = generation
        clearNavigationCache()
        _ = try await api.acceptChannelInvitation(spaceID: spaceID, channelID: invitation.channel.id)
        guard generation == attempt, detail?.space.id == spaceID else { throw CancellationError() }
        try await refreshDetail(spaceID: spaceID, selecting: invitation.channel.id)
    }

    public func declineChannelInvitation(_ invitation: ChannelInvitation) async throws {
        membershipChanges += 1; defer { membershipChanges -= 1; membershipRevision += 1 }
        guard let spaceID = detail?.space.id else { return }
        let attempt = generation
        clearNavigationCache()
        try await api.declineChannelInvitation(spaceID: spaceID, channelID: invitation.channel.id)
        guard generation == attempt, detail?.space.id == spaceID else { throw CancellationError() }
        try await refreshDetail(spaceID: spaceID, selecting: selectedChannelID)
    }

    private func refreshDetail(spaceID: String, selecting channelID: String?) async throws {
        let attempt = generation
        let navigation = navigationGeneration
        let refreshed = try await fetchingProfiles({ try await api.space(spaceID) }, people: { $0.profiles })
        guard generation == attempt, navigationGeneration == navigation, detail?.space.id == spaceID else { throw CancellationError() }
        replace(detail: refreshed)
        let retained = channelID.flatMap { id in refreshed.channels.first { $0.id == id } }
        if let retained { await select(channel: retained) }
        else if let first = refreshed.channels.first(where: \.joined) { await select(channel: first) }
        else { selectedChannelID = nil; await chat.stop() }
    }

    private func replace(detail: SpaceDetail) {
        let previous = self.detail
        let joinedChannels = detail.channels.filter(\.joined)
        let watchChanged = previous?.space.id != detail.space.id
            || previous?.space.demo != detail.space.demo
            || previous?.channels.filter(\.joined).map(\.id) != joinedChannels.map(\.id)
        if previous != detail { self.detail = detail }
        let nextSpaces = spaces.map { $0.id == detail.space.id ? detail.space.keepingPermissions(of: $0) : $0 }
        if spaces != nextSpaces { spaces = nextSpaces }
        // A call here follows the channel's Speak and Stream bits as they change.
        if detail.space.demo != true, let callID = voice.context?.channelID, voice.context?.spaceID == detail.space.id,
           let channel = self.detail?.channels.first(where: { $0.id == callID }) {
            let bits = channelPermissions(channel)
            let speak = SpacePermissions.has(bits, Permission.speak)
            if speak != voice.speakAllowed { Task { await voice.setSpeakAllowed(speak) } }
            voice.setStreamAllowed(SpacePermissions.has(bits, Permission.stream))
        }
        guard watchChanged else { return }
        let attempt = generation
        Task { [weak self] in
            guard let self, self.generation == attempt, self.detail?.space.id == detail.space.id else { return }
            await self.voicePresence.watch(spaceID: detail.space.id, channels: joinedChannels, demo: detail.space.demo == true)
        }
    }

    private func removeCurrentSpace(id: String) async {
        // A DM or a feedback visit stays open when the space behind it goes.
        let directMessageOpen = selectedDirectMessageID != nil || visit != nil
        generation += 1
        voiceJoinGeneration += 1
        pendingVoiceChannelID = nil
        navigationGeneration += 1
        navigationTarget = nil; navigationError = nil
        openingSpaceID = nil; openingChannelID = nil
        spaces.removeAll { $0.id == id }
        detail = nil; selectedSpaceID = nil; selectedChannelID = nil
        if !directMessageOpen { await chat.stop() }
        await presence.stop()
        await voicePresence.stop()
        startDirectMessageRefresh()
        if !directMessageOpen, let first = spaces.first { await select(space: first) }
    }

    public func openVoiceContext() async {
        if let context = voice.context, context.direct {
            if selectedDirectMessageID == context.channelID { navigationOpen = false; return }
            if let conversation = directMessages.first(where: { $0.id == context.channelID }) { await select(directMessage: conversation) }
            else { await openDirectMessage(id: context.channelID) }
            return
        }
        guard let context = voice.context,
              let space = spaces.first(where: { $0.id == context.spaceID }) else { return }
        if selectedSpaceID != space.id { await select(space: space) }
        guard let channel = detail?.channels.first(where: { $0.id == context.channelID }) else { return }
        if selectedChannelID != channel.id { await select(channel: channel) }
    }

    public func leaveVoice() {
        let leavingChannelID = voice.context?.channelID ?? pendingVoiceChannelID
        let selfIDs = [account?.id, voice.currentSelfID].compactMap { $0 }.filter { !$0.isEmpty }
        if let leavingChannelID, !selfIDs.isEmpty {
            voicePresence.optimisticallyRemove(channelID: leavingChannelID, ids: selfIDs)
            visitVoicePresence.optimisticallyRemove(channelID: leavingChannelID, ids: selfIDs)
            directCallPresence.optimisticallyRemove(channelID: leavingChannelID, ids: selfIDs)
        }
        voiceJoinGeneration += 1
        pendingVoiceChannelID = nil
        voice.leaveImmediately()
    }

    /// The media root voice uses for the viewed channel, as web keys its availability.
    public var viewedVoiceRoot: String? {
        guard let detail, let channelID = selectedChannelID, selectedChannel?.joined == true else { return nil }
        return detail.space.demo == true ? "general" : channelID
    }

    public var voiceAvailable: Bool? { viewedVoiceRoot.flatMap { voiceAvailability[$0] } }

    public func voiceAvailable(in channel: Channel) -> Bool? {
        if directCall(id: channel.id) != nil {
            if directCallPresence.unavailableChannels.contains(channel.id) { return false }
            return voiceAvailability[channel.id]
        }
        if isVisitVoice(channel) {
            if visitVoicePresence.unavailableChannels.contains(channel.id) { return false }
            return voiceAvailability[channel.id]
        }
        guard let detail, let current = detail.channels.first(where: { $0.id == channel.id }) else { return nil }
        if voicePresence.unavailableChannels.contains(channel.id) { return false }
        // Joining voice needs Connect in the channel.
        if detail.space.demo != true, !SpacePermissions.has(channelPermissions(current), Permission.connect) { return false }
        return voiceAvailability[detail.space.demo == true ? "general" : channel.id]
    }

    public func refreshVoiceAvailability(channel: Channel? = nil) async {
        if let channel, directCall(id: channel.id) != nil {
            // A DM's call answers on its own media root; one it may not hold is a 404.
            let accountGeneration = generation
            let enabled = (try? await api.mediaStatus(channelID: channel.id)) ?? false
            guard !Task.isCancelled, generation == accountGeneration else { return }
            if voiceAvailability[channel.id] != enabled { voiceAvailability[channel.id] = enabled }
            return
        }
        if let channel, isVisitVoice(channel) {
            let accountGeneration = generation
            let enabled = (try? await api.mediaStatus(channelID: channel.id)) ?? false
            guard !Task.isCancelled, generation == accountGeneration, visit?.channelID == channel.id else { return }
            // An unchanged answer writes nothing: every voice card asks, and
            // each write would render every observer of the map again.
            if voiceAvailability[channel.id] != enabled { voiceAvailability[channel.id] = enabled }
            return
        }
        guard let detail,
              let channel = channel ?? detail.channels.first(where: { $0.id == selectedChannelID }) else { return }
        let root = detail.space.demo == true ? "general" : channel.id
        let accountGeneration = generation
        let enabled = (try? await api.mediaStatus(channelID: root == "general" ? nil : root)) ?? false
        guard !Task.isCancelled, generation == accountGeneration, self.detail?.space.id == detail.space.id,
              self.detail?.channels.contains(where: { $0.id == channel.id }) == true else { return }
        if voiceAvailability[root] != enabled { voiceAvailability[root] = enabled }
    }

    private var preparedVoice: [String: ContinuousClock.Instant] = [:]

    /// Web's `media.prepare` when a signed-in member approaches Join: the API
    /// keeps the session 8 s, so reissue at most every 4 s. The public demo
    /// creates on join; failures only mean an ordinary join.
    public func prepareVoiceJoin(channel: Channel) {
        let direct = directCall(id: channel.id) != nil
        guard account != nil, channel.joined, voiceAvailable(in: channel) == true,
              direct || (detail.map { space in space.space.demo != true && space.channels.contains(where: { $0.id == channel.id && $0.joined }) } ?? false),
              voice.context?.channelID != channel.id || voice.phase == .idle || voice.phase == .failed else { return }
        let now = ContinuousClock.now
        if let sent = preparedVoice[channel.id], sent.duration(to: now) < .seconds(4) { return }
        preparedVoice[channel.id] = now
        Task { try? await api.media(channelID: channel.id, operation: "prepare", body: [String: String]()) }
    }

    static let rejoinKey = "rejoin-call-v1"
    /// A rejoin older than this is a restart that never reopened.
    static let rejoinFor: TimeInterval = 10 * 60

    /// Restart to update: the reopened Caper joins this call again.
    public func saveRejoin() {
        guard voice.phase != .idle, voice.phase != .failed, let context = voice.context else { return }
        landingDefaults.set(["channel": context.channelID, "space": context.direct ? "" : context.spaceID,
                             "savedAt": Date().timeIntervalSince1970], forKey: Self.rejoinKey)
    }

    /// After a restart to update, joins the call it left once you are signed
    /// in and its channel or DM has loaded, opening its space first when
    /// another one is open. Anything else you join first wins.
    public func rejoinAfterUpdate() async {
        guard let saved = landingDefaults.dictionary(forKey: Self.rejoinKey) else { return }
        landingDefaults.removeObject(forKey: Self.rejoinKey)
        guard let channelID = saved["channel"] as? String, let spaceID = saved["space"] as? String,
              let savedAt = saved["savedAt"] as? TimeInterval else { return }
        var opened = false
        while Date().timeIntervalSince1970 - savedAt < Self.rejoinFor {
            try? await Task.sleep(for: .milliseconds(500))
            guard voice.phase == .idle, pendingVoiceChannelID == nil else { return }
            guard account != nil else { continue }
            if spaceID.isEmpty {
                if let call = directCall(id: channelID) { await joinDirectCall(call); return }
            } else if let detail, detail.space.id == spaceID {
                if let channel = detail.channels.first(where: { $0.id == channelID && $0.joined }) {
                    // Only the channels on screen ask for their media status.
                    if voiceAvailable(in: channel) == nil { await refreshVoiceAvailability(channel: channel) }
                    switch voiceAvailable(in: channel) {
                    case true?: await joinVoice(channel: channel); return
                    case false?: return
                    case nil: continue
                    }
                }
            } else if !opened, detail != nil {
                opened = true
                await openChannel(spaceID: spaceID, channelID: channelID)
            }
        }
    }

    /// Verify at click time; a denied switch must not evict a healthy call.
    public func joinVoice(channel: Channel) async {
        if let call = directCall(id: channel.id) { await joinDirectCall(call); return }
        if isVisitVoice(channel), let visit { await joinVisitVoice(visit); return }
        guard pendingVoiceChannelID == nil, voice.phase != .joining, voice.phase != .reconnecting,
              voice.phase != .leaving, let detail, channel.joined, detail.channels.contains(where: { $0.id == channel.id && $0.joined }),
              detail.space.demo == true || can(Permission.connect, inChannel: channel.id),
              voice.context?.channelID != channel.id || voice.phase == .idle || voice.phase == .failed else { return }
        voiceJoinGeneration += 1
        let joinAttempt = voiceJoinGeneration
        let clicked = Int64(Date().timeIntervalSince1970 * 1_000)
        pendingVoiceStartedAt = clicked
        pendingVoiceChannelID = channel.id
        defer { if voiceJoinGeneration == joinAttempt { pendingVoiceChannelID = nil } }
        let accountGeneration = generation
        let space = detail.space
        let ownerID = account?.id
        do {
            if space.demo != true {
                let verified = try await api.space(space.id)
                guard voiceJoinGeneration == joinAttempt, generation == accountGeneration else { return }
                guard verified.space.id == space.id, verified.channels.contains(where: { $0.id == channel.id && $0.joined }) else {
                    voicePresence.revoke(channelID: channel.id)
                    return
                }
                let history = try await api.history(channelID: channel.id)
                guard voiceJoinGeneration == joinAttempt, generation == accountGeneration else { return }
                guard history.space?.id == space.id, history.channel?.id == channel.id else {
                    voicePresence.revoke(channelID: channel.id)
                    return
                }
            }
            guard voiceJoinGeneration == joinAttempt, generation == accountGeneration,
                  account?.id == ownerID, self.detail?.space.id == space.id,
                  self.detail?.channels.contains(where: { $0.id == channel.id && $0.joined }) == true else { return }
            if voice.phase != .idle && voice.phase != .failed { voice.leaveImmediately() }
            // Without Speak you join muted and stay muted; without Stream Share screen hides.
            await voice.setSpeakAllowed(space.demo == true || can(Permission.speak, inChannel: channel.id))
            voice.setStreamAllowed(space.demo == true || can(Permission.stream, inChannel: channel.id))
            await voice.join(channelID: space.demo == true ? nil : channel.id,
                             context: VoiceContext(channelID: channel.id, channelName: channel.name,
                                                   spaceID: space.id, spaceName: space.name),
                             name: account?.displayName ?? "Guest", joinStartedAt: clicked,
                             sessionStartedAt: voicePresence.sessionStartedAt(for: channel.id))
        } catch {
            guard voiceJoinGeneration == joinAttempt, generation == accountGeneration else { return }
            voicePresence.revoke(channelID: channel.id)
            navigationError = FriendlyError.message(for: error)
        }
    }

    /// Web's sign-in copy; raw server messages are not shown.
    nonisolated static func loginFailure(_ error: Error) -> UserFacingError {
        guard let api = error as? APIError else { return UserFacingError(message: "Something went wrong. Please try again.") }
        switch api.status {
        case 401 where api.attemptsRemaining == 0: return UserFacingError(message: "That code can no longer be used. Request a new one.")
        case 401: return UserFacingError(message: "That code is incorrect or expired. Request a new one if needed.")
        case 400: return UserFacingError(message: "Enter a valid email address.")
        case 503: return UserFacingError(message: "Sign-in is temporarily unavailable. Please try again later.")
        default: return UserFacingError(message: "Something went wrong. Please try again.")
        }
    }

    private var needsProfile: Bool { account?.username == nil || account?.displayName == nil }
    /// `keepError` leaves the current error on screen until the operation's
    /// result replaces it, so sign-in never hides and re-shows it mid-request.
    private func work(generation expectedGeneration: Int? = nil, keepError: Bool = false,
                      _ operation: () async throws -> Void) async {
        busy = true
        if !keepError { error = nil }
        do { try await operation() }
        catch {
            guard expectedGeneration == nil || generation == expectedGeneration else { return }
            self.error = FriendlyError.message(for: error)
        }
        if expectedGeneration == nil || generation == expectedGeneration { busy = false }
    }
}

/// "Resend code" on the sign-in code step, as on web.
enum CodeResend {
    /// Each code, the first included, starts a one-minute wait.
    static let wait: TimeInterval = 60
    /// Three codes per email entry, matching the server's three codes per 15
    /// minutes (and 24 per day). Past its limit the server refuses with 429,
    /// and a challenge with no resends left carries the wait until the next code.
    static let maximumResends = 2

    /// Whole seconds until Resend code is available, rounded up; 0 when it is.
    static func secondsRemaining(sentAt: Date?, now: Date) -> Int {
        guard let sentAt else { return 0 }
        return secondsRemaining(availableAt: sentAt.addingTimeInterval(wait), now: now)
    }

    /// Whole seconds until `availableAt`, rounded up; 0 once it has passed.
    static func secondsRemaining(availableAt: Date?, now: Date) -> Int {
        guard let availableAt else { return 0 }
        return max(0, Int(availableAt.timeIntervalSince(now).rounded(.up)))
    }

    /// The wait as m:ss, e.g. "0:42".
    static func countdown(_ seconds: Int) -> String {
        let seconds = max(0, seconds)
        return "\(seconds / 60):" + (seconds % 60 < 10 ? "0" : "") + "\(seconds % 60)"
    }

    /// A wait in sign-in copy: m:ss under an hour ("12:34"), otherwise hours
    /// and minutes rounded up to the minute ("4h 12m", or "4h" on the hour).
    static func waitText(_ seconds: Int) -> String {
        let seconds = max(0, seconds)
        guard seconds >= 3600 else { return countdown(seconds) }
        let minutes = (seconds + 59) / 60
        let hours = minutes / 60, rest = minutes % 60
        return rest == 0 ? "\(hours)h" : "\(hours)h \(rest)m"
    }

    /// The button's label while waiting, then "Resend code".
    static func label(secondsRemaining: Int) -> String {
        secondsRemaining > 0 ? "Resend code in \(countdown(secondsRemaining))" : "Resend code"
    }

    /// Whether Resend code (and Email me a new code) is offered: while resends
    /// remain, or once the wait after the last one ends, when the server decides.
    static func allowed(resendsRemaining: Int, secondsRemaining: Int) -> Bool {
        resendsRemaining > 0 || secondsRemaining == 0
    }

    /// In place of Resend code while no more codes can be requested yet.
    static func limitNote(resendsRemaining: Int, secondsRemaining: Int) -> String? {
        guard !allowed(resendsRemaining: resendsRemaining, secondsRemaining: secondsRemaining) else { return nil }
        return "Still didn’t get it? Check your spam folder. You can request a new code in \(waitText(secondsRemaining))."
    }

    /// The server's 429 for code requests: no code was created or sent.
    static func limitedMessage(retryAfterSeconds: Int?) -> String {
        guard let seconds = retryAfterSeconds, seconds > 0 else { return "Too many codes requested. Try again later." }
        return "Too many codes requested. Try again in \(waitText(seconds))."
    }

    /// Status line under the code field when a code was resent or reused.
    static func notice(reused: Bool, wasResend: Bool, resendsRemaining: Int, cooldown: TimeInterval) -> String? {
        if reused {
            return resendsRemaining > 0 && cooldown > 0
                ? "We already sent a code to this email. Enter it below, or wait a moment to request a new one."
                : "We already sent a code to this email. Enter it below."
        }
        return wasResend ? "New code sent. Previous codes are no longer valid." : nil
    }
}

// MARK: Notifications

extension AppModel {
    /// Loads after sign-in, on returning to the app, and when settings or a
    /// menu opens. A change made meanwhile wins over the older snapshot.
    public func loadNotificationSettings() async {
        guard account != nil else { return }
        let attempt = generation
        notificationRequest += 1
        let request = notificationRequest
        notificationsLoadedAt = Date()
        do {
            let settings = try await api.notificationSettings()
            guard generation == attempt, notificationRequest == request, notificationChangesInFlight == 0, account != nil else { return }
            notificationSettings = settings
            notificationsLoadError = nil
            scheduleMuteExpiry()
        } catch is CancellationError {} catch {
            guard generation == attempt, notificationRequest == request else { return }
            notificationsLoadError = NotificationLabels.loadFailed
        }
    }

    /// For menus: reloads unless the settings loaded in the last 30 seconds.
    public func refreshNotificationSettingsIfStale() {
        guard account != nil else { return }
        if let loadedAt = notificationsLoadedAt, Date().timeIntervalSince(loadedAt) < 30 { return }
        Task { [weak self] in await self?.loadNotificationSettings() }
    }

    /// Do Not Disturb while it lasts (`forever` or a future time), else nil.
    /// Redraws by itself when a timed pause ends.
    public var doNotDisturb: MuteUntil? {
        _ = muteExpiryTick
        return notificationSettings?.activePause(at: Date())
    }

    /// Pauses notifications until a time or `forever`; nil turns Do Not
    /// Disturb off. Optimistic; a failure reverts and shows why.
    public func setDoNotDisturb(_ until: MuteUntil?) async {
        guard notificationSettings != nil else { return }
        await saveAccountNotifications(.pause(until), field: "pausedUntil", failure: DoNotDisturbLabels.saveFailed)
    }

    /// Your status for the account bar and its menu; nil until settings load.
    /// Redraws by itself when a timed Do Not Disturb ends.
    public var accountStatus: AccountStatus? {
        _ = muteExpiryTick
        return notificationSettings?.status(at: Date())
    }

    /// Your own avatar's dot: Invisible shows offline and Idle shows idle;
    /// otherwise your live presence. Do Not Disturb shows its moon instead.
    public var ownStatusDot: PresenceStatus? {
        switch accountStatus {
        case .invisible?: return .offline
        case .idle?: return .idle
        case .online?, .dnd?, nil: return ownPresence
        }
    }

    /// A member's status as member lists draw it. Your own row follows the
    /// status you chose the moment you choose it, as the account bar does,
    /// before the server's next snapshot: Invisible is offline, Do Not
    /// Disturb its moon, Idle idle, and Online your live status. Everyone
    /// else's, and yours until your settings load, is their live presence.
    public func memberStatus(for member: Member) -> PresenceStatus {
        let live = presence.status(for: member)
        guard member.id == account?.id, let chosen = accountStatus else { return live }
        switch chosen {
        case .invisible: return .offline
        case .dnd: return .dnd
        case .idle: return .idle
        // A snapshot from before Do Not Disturb ended still carries its moon.
        case .online: return live == .dnd ? .online : live
        }
    }

    /// The status menu's choice: the presence and Do Not Disturb in one save
    /// (Online, Idle and Invisible end Do Not Disturb). Optimistic; a failure
    /// reverts and shows why. It shares Do Not Disturb's save, so the two
    /// never race.
    public func setStatus(_ presence: ChosenPresence, pausedUntil: MuteUntil? = nil) async {
        guard notificationSettings != nil else { return }
        await saveAccountNotifications(.status(presence, pausedUntil: pausedUntil), field: "pausedUntil",
                                       failure: StatusLabels.saveFailed)
    }

    /// `notifications.updated` from the `profiles` feed: a change saved on
    /// any of your devices. A field with a change still in flight keeps it.
    func applyNotificationsUpdate(_ settings: NotificationSettings) {
        guard account != nil else { return }
        guard let current = notificationSettings else {
            Task { [weak self] in await self?.loadNotificationSettings() }
            return
        }
        notificationSettings = current.applyingAccount(settings, skipping: accountNotificationsSaving)
        scheduleMuteExpiry()
    }

    /// Muted itself or, for a channel, through its space.
    public func notificationsMuted(_ scope: NotificationScope) -> Bool {
        _ = muteExpiryTick
        return notificationSettings?.isMuted(scope, now: Date()) ?? false
    }

    /// The scope's own active mute, for "Unmute …" and "Muted until …".
    public func notificationMute(_ scope: NotificationScope) -> MuteUntil? {
        _ = muteExpiryTick
        return notificationSettings?.ownMute(for: scope, now: Date())
    }

    public func notificationsMutedWithSpace(_ scope: NotificationScope) -> Bool {
        _ = muteExpiryTick
        return notificationSettings?.isMutedWithSpace(scope, now: Date()) ?? false
    }

    /// "Notify me about". Optimistic; a failure reverts and shows why.
    public func setAccountNotificationLevel(_ level: NotificationLevel) async {
        guard let current = notificationSettings, current.level != level else { return }
        await saveAccountNotifications(NotificationAccountChange(level: level), field: "level")
    }

    /// "Send to this phone". Optimistic; a failure reverts and shows why.
    public func setMobilePushPolicy(_ mobile: MobilePushPolicy) async {
        guard let current = notificationSettings, current.mobile != mobile else { return }
        await saveAccountNotifications(NotificationAccountChange(mobile: mobile), field: "mobile")
    }

    public func setVoiceStartedNotifications(_ enabled: Bool) async {
        var change = NotificationAccountChange()
        change.voiceStarted = enabled
        await saveAccountNotifications(change, field: "voiceStarted")
    }

    public func setVoiceStartedOverride(_ enabled: Bool?, spaceID: String) async {
        var change = NotificationOverrideChange()
        change.voiceStarted = .some(enabled)
        await saveOverride(change, for: .space(spaceID))
    }

    /// A space or channel level (nil is Default), or a DM's on/off (`nothing` or nil).
    public func setNotificationLevel(_ level: NotificationLevel?, for scope: NotificationScope) async {
        guard let current = notificationSettings, current.overrideLevel(for: scope) != level else { return }
        await saveOverride(.level(level), for: scope)
    }

    /// Mutes until a time or `forever`; nil unmutes.
    public func setMute(_ until: MuteUntil?, for scope: NotificationScope) async {
        guard notificationSettings != nil else { return }
        await saveOverride(.mute(until), for: scope)
    }

    /// Whether a push's conversation is the one open now.
    public func isShowing(_ route: NotificationRoute) -> Bool {
        route.isOpen(spaceID: selectedSpaceID, channelID: selectedChannelID, directMessageID: selectedDirectMessageID,
                     visitChannelID: visit?.channelID)
    }

    /// Opens a tapped push's channel or DM. Before spaces load, it waits and
    /// opens in place of the usual first space.
    public func open(_ route: NotificationRoute) async {
        guard phase != .signedOut else { return }
        notificationRouteRevision += 1
        let routeRevision = notificationRouteRevision
        notificationInvitation = nil; notificationChannelInvitation = nil
        guard account != nil, spacesLoaded else {
            pendingNotificationRoute = route
            return
        }
        switch route {
        case let .direct(conversationID): await openDirectMessage(id: conversationID)
        case let .channel(spaceID, channelID): await openChannel(spaceID: spaceID, channelID: channelID)
        case let .feedback(target): await openFeedback(target)
        case let .invitation(spaceID, channelID):
            let attempt = generation
            let navigation = navigationGeneration
            let order = spaceOrderRevision
            do {
                let response = try await api.spaces()
                guard generation == attempt, notificationRouteRevision == routeRevision, navigationGeneration == navigation else { return }
                spaces = fetchedSpaces(response.spaces, order: order); invitations = response.invitations; limits = response.limits
                if let channelID {
                    guard let space = spaces.first(where: { $0.id == spaceID }) else {
                        error = "This invitation is no longer available."; return
                    }
                    let detail = try await api.space(spaceID)
                    guard generation == attempt, notificationRouteRevision == routeRevision, navigationGeneration == navigation else { return }
                    guard let invite = detail.channelInvitations.first(where: { $0.channel.id == channelID }) else {
                        error = "This invitation is no longer available."; return
                    }
                    await navigate(space: space, channelID: nil)
                    guard generation == attempt, notificationRouteRevision == routeRevision,
                          navigationGeneration == navigation + 1, selectedSpaceID == spaceID else { return }
                    notificationChannelInvitation = invite
                } else {
                    notificationInvitation = invitations.first(where: { $0.id == spaceID })
                    if notificationInvitation == nil { error = "This invitation is no longer available." }
                }
            } catch {
                if generation == attempt, notificationRouteRevision == routeRevision, navigationGeneration == navigation {
                    self.error = FriendlyError.message(for: error)
                }
            }
        }
    }

    /// Saves one account field. A change to a field still saving shows at
    /// once and is sent when that save settles, so a quick toggle and back
    /// lands as the last choice instead of being dropped.
    private func saveAccountNotifications(_ change: NotificationAccountChange, field: String,
                                          failure: String = NotificationLabels.saveFailed) async {
        var next: (NotificationAccountChange, String)? = (change, failure)
        while case let (change, failure)? = next {
            next = await saveAccountNotification(change, field: field, failure: failure)
        }
    }

    /// Sends `change`, or queues it behind the field's save in flight;
    /// returns the change that waited behind this one, to send next.
    private func saveAccountNotification(_ change: NotificationAccountChange, field: String,
                                         failure: String) async -> (NotificationAccountChange, String)? {
        guard account != nil, let current = notificationSettings else { return nil }
        if accountNotificationsSaving.contains(field) {
            notificationSettings = current.applying(change)
            notificationError = nil
            queuedAccountNotifications[field] = (change, failure)
            scheduleMuteExpiry()
            return nil
        }
        let attempt = generation
        accountNotificationsSaving.insert(field)
        defer { if generation == attempt { accountNotificationsSaving.remove(field) } }
        let revision = (accountNotificationRevisions[field] ?? 0) + 1
        accountNotificationRevisions[field] = revision
        notificationRequest += 1
        notificationChangesInFlight += 1
        notificationSettings = current.applying(change)
        notificationError = nil
        var restore = NotificationAccountChange(level: change.level == nil ? nil : current.level,
                                                mobile: change.mobile == nil ? nil : current.mobile)
        restore.voiceStarted = change.voiceStarted == nil ? nil : current.voiceStarted
        restore.pausedUntil = change.pausedUntil == nil ? .none : .some(current.pausedUntil)
        restore.presence = change.presence == nil ? nil : current.presence
        scheduleMuteExpiry()
        defer { scheduleMuteExpiry() }
        do {
            let saved = try await api.updateNotificationSettings(change)
            guard generation == attempt else { return nil }
            notificationChangesInFlight -= 1
            guard accountNotificationRevisions[field] == revision else { return nil }
            // Only this change's field: other fields may have changes in flight.
            var confirmed = NotificationAccountChange(level: change.level == nil ? nil : saved.level,
                                                      mobile: change.mobile == nil ? nil : saved.mobile)
            confirmed.voiceStarted = change.voiceStarted == nil ? nil : saved.voiceStarted
            confirmed.pausedUntil = change.pausedUntil == nil ? .none : .some(saved.pausedUntil)
            confirmed.presence = change.presence == nil ? nil : saved.presence
            notificationSettings = notificationSettings?.applying(confirmed)
            // The next send applies the waiting change again over the
            // server's answer, before anything redraws.
            return queuedAccountNotifications.removeValue(forKey: field)
        } catch {
            guard generation == attempt else { return nil }
            notificationChangesInFlight -= 1
            guard accountNotificationRevisions[field] == revision else { return nil }
            // A failure reverts the change waiting behind it too.
            queuedAccountNotifications[field] = nil
            notificationSettings = notificationSettings?.applying(restore)
            notificationError = failure
            return nil
        }
    }

    private func saveOverride(_ change: NotificationOverrideChange, for scope: NotificationScope) async {
        guard account != nil, let current = notificationSettings, !notificationScopesSaving.contains(scope) else { return }
        let attempt = generation
        notificationScopesSaving.insert(scope)
        defer { if generation == attempt { notificationScopesSaving.remove(scope) } }
        let revision = (overrideRevisions[scope] ?? 0) + 1
        overrideRevisions[scope] = revision
        notificationRequest += 1
        notificationChangesInFlight += 1
        let previous = current.override(for: scope)
        notificationSettings = current.applying(change, to: scope)
        notificationError = nil
        scheduleMuteExpiry()
        do {
            let saved = try await api.updateNotificationOverride(scope, change: change)
            guard generation == attempt else { return }
            notificationChangesInFlight -= 1
            guard overrideRevisions[scope] == revision else { return }
            notificationSettings = notificationSettings?.replacing(saved, for: scope)
        } catch {
            guard generation == attempt else { return }
            notificationChangesInFlight -= 1
            guard overrideRevisions[scope] == revision else { return }
            notificationSettings = notificationSettings?.replacing(previous, for: scope)
            notificationError = NotificationLabels.saveFailed
        }
        scheduleMuteExpiry()
    }

    /// Redraws muted rows, and Do Not Disturb, when the next timed mute or pause ends.
    private func scheduleMuteExpiry() {
        muteExpiryTask?.cancel()
        muteExpiryTask = nil
        let now = Date()
        var pauseEnd: Date?
        if case let .date(date)? = notificationSettings?.activePause(at: now) { pauseEnd = date }
        let mutes = notificationSettings?.nextMuteExpiry(after: now)
        guard let next = [mutes, pauseEnd].compactMap({ $0 }).min() else { return }
        let delay: TimeInterval = max(0, next.timeIntervalSinceNow) + 1
        let attempt = generation
        muteExpiryTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(delay))
            guard !Task.isCancelled, let self, self.generation == attempt else { return }
            self.muteExpiryTick += 1
            self.scheduleMuteExpiry()
        }
    }

    private func clearNotificationState() {
        activityRequest += 1; activityItems = []; activityCursor = nil; activityUnread = 0
        activityLoading = false; activityOpening = nil; activityStale = false; activityReads = 0; activityError = nil
        activityShown = false
        activityFilter = .all; activityUnreadOnly = true; activityLoaded = false
        voiceActivitySpaceIDs = []
        unreadSpaces = []; feedbackWaiting = 0; channelReads = [:]; unreadRevision += 1
        unreadVisitToken = UUID(); unreadVisit = nil; unreadVisitReady = false
        #if os(macOS)
        desktopNotifications.stop()
        #endif
        muteExpiryTask?.cancel(); muteExpiryTask = nil
        notificationSettings = nil; notificationError = nil; notificationsLoadError = nil
        notificationsLoadedAt = nil; notificationChangesInFlight = 0
        accountNotificationRevisions = [:]; overrideRevisions = [:]
        accountNotificationsSaving = []; notificationScopesSaving = []; queuedAccountNotifications = [:]
        pendingNotificationRoute = nil
    }
}

// MARK: Feedback

extension AppModel {
    /// The inbox's first page, replacing what is listed. On open, on pull to
    /// refresh, after a team reply and when a `feedback` notification arrives.
    public func refreshFeedback() async {
        guard account != nil, isFeedbackTeam else { return }
        await loadFeedback(before: nil)
    }

    /// The next 50 older reports.
    public func loadMoreFeedback() async {
        guard account != nil, isFeedbackTeam, !feedbackLoading, let cursor = feedbackCursor else { return }
        await loadFeedback(before: cursor)
    }

    /// A live `feedback` notification: a new report is waiting.
    public func feedbackNotificationArrived() {
        guard isFeedbackTeam else { return }
        Task { [weak self] in await self?.refreshFeedback() }
    }

    private func loadFeedback(before: String?, archived switching: Bool? = nil) async {
        let archived = switching ?? showingArchivedFeedback
        let attempt = generation
        feedbackRequest += 1
        let request = feedbackRequest
        feedbackLoading = true
        defer { if generation == attempt, feedbackRequest == request { feedbackLoading = false } }
        do {
            let page = try await api.feedbackReports(before: before, archived: archived)
            guard generation == attempt, feedbackRequest == request, account != nil else { return }
            showingArchivedFeedback = archived
            feedbackReports = before == nil ? page.reports : FeedbackInbox.merging(feedbackReports, page.reports)
            feedbackCursor = page.cursor
            feedbackLoaded = true; feedbackError = nil
        } catch is CancellationError {} catch {
            guard generation == attempt, feedbackRequest == request else { return }
            if (error as? APIError)?.status == 404 {
                // No longer on the team: the inbox goes away.
                account?.feedbackTeam = nil
                feedbackReports = []; feedbackCursor = nil; feedbackLoaded = false; feedbackError = nil
                showingFeedback = false; showingArchivedFeedback = false
                return
            }
            if let switching { showingArchivedFeedback = switching; feedbackReports = []; feedbackCursor = nil; feedbackLoaded = false }
            feedbackError = FeedbackInbox.loadFailed
        }
    }

    /// "Show archived" / "Back to feedback": switches the list and reloads it.
    /// The current list stays until the other one arrives, then both swap at
    /// once, so the page never flashes "Loading…" or the wrong title between them.
    public func showArchivedFeedback(_ archived: Bool) async {
        guard archived != showingArchivedFeedback, account != nil, isFeedbackTeam else { return }
        await loadFeedback(before: nil, archived: archived)
    }

    /// Archives (or restores) a report's whole thread for the team. It leaves
    /// the list at once; only a failure reloads it and shows the error.
    public func setFeedbackArchived(_ report: FeedbackReport, archived: Bool) async {
        guard account != nil, isFeedbackTeam else { return }
        let attempt = generation
        feedbackRequest += 1
        feedbackLoading = false
        feedbackReports.removeAll { $0.sharesThread(with: report) }
        feedbackError = nil
        do {
            try await api.setFeedbackArchived(channelID: report.channel.id, threadRootID: report.threadRootId, archived: archived)
        } catch is CancellationError {} catch {
            guard generation == attempt else { return }
            await refreshFeedback()
            guard generation == attempt else { return }
            feedbackError = archived ? FeedbackInbox.archiveFailed : FeedbackInbox.restoreFailed
        }
    }

    /// Opens an inbox row's conversation.
    public func openFeedback(_ report: FeedbackReport) async {
        await openFeedback(report.target)
    }

    /// Opens a reported conversation around the reported message, opening a
    /// thread only for a reported reply. A conversation you
    /// belong to (no `visitor` flag) that your lists hold opens the normal
    /// way; anything else opens as a visit, without joining.
    public func openFeedback(_ target: FeedbackTarget) async {
        guard account != nil else { return }
        directHistoryTask?.cancel(); directHistoryTask = nil; openingDirectID = nil
        rememberCurrentNavigation()
        let attempt = generation
        navigationGeneration += 1
        let navigation = navigationGeneration
        navigationTarget = nil; navigationError = nil
        openingSpaceID = nil; openingChannelID = nil
        do {
            // The thread root is in the timeline; a reply is not.
            let history = try await api.history(channelID: target.channelID, around: target.rootID)
            guard generation == attempt, navigationGeneration == navigation else { return }
            guard history.channel?.id == target.channelID else {
                throw APIError(status: 502, message: "Couldn’t open this conversation.")
            }
            let direct = history.channel?.direct == true || history.space?.id == ""
            if !history.visitor {
                if direct, let conversation = directMessages.first(where: { $0.id == target.channelID }) {
                    await select(directMessage: conversation, contextHistory: history)
                    guard generation == attempt, selectedDirectMessageID == target.channelID, chat.channelID == target.channelID else { return }
                    await focusFeedback(target)
                    return
                }
                if !direct, let spaceID = history.space?.id, let space = spaces.first(where: { $0.id == spaceID }) {
                    await navigate(space: space, channelID: target.channelID, contextHistory: history)
                    guard generation == attempt, selectedChannelID == target.channelID, chat.channelID == target.channelID else { return }
                    await focusFeedback(target)
                    return
                }
            }
            // Presence stays with the space shown in Browse; a visit has no
            // member list or read markers. Its inbox row holds voice.
            if visit == nil {
                visitReturn = (selectedSpaceID, selectedChannelID, selectedDirectMessageID)
            }
            visit = FeedbackVisit(channelID: target.channelID, spaceID: direct ? "" : history.space?.id ?? "",
                                  spaceName: history.space?.name ?? "", channelName: history.channel?.name ?? "",
                                  direct: direct, reportID: target.messageID, reporter: target.reporter)
            selectedDirectMessageID = nil; selectedChannelID = nil
            navigationOpen = false
            // Back (phones) returns to the inbox.
            if isFeedbackTeam { showingFeedback = true }
            Task { [weak self] in await self?.refreshPeople() }
            chat.directPeerID = nil
            await chat.open(history: history, displayName: account?.displayName ?? "")
            guard generation == attempt, navigationGeneration == navigation, visit?.channelID == target.channelID,
                  chat.channelID == target.channelID else { return }
            await focusFeedback(target)
        } catch is CancellationError {} catch {
            guard generation == attempt, navigationGeneration == navigation else { return }
            navigationError = FriendlyError.message(for: error)
        }
    }

    /// Root reports stay in the loaded timeline; replies open their existing thread.
    private func focusFeedback(_ target: FeedbackTarget) async {
        if target.isReply { await chat.openThread(target.rootID, around: target.messageID) }
        else { chat.closeThread() }
        guard chat.channelID == target.channelID else { return }
        chat.focusedMessageID = target.messageID
        chat.focusRevision += 1; chat.focusedAt = Date()
    }

    /// Closes the visit on wider layouts, back to the conversation shown before it.
    public func closeVisit() async {
        guard visit != nil else { return }
        let back = visitReturn
        if let id = back?.directMessageID, let conversation = directMessages.first(where: { $0.id == id }) {
            await select(directMessage: conversation)
            if selectedDirectMessageID == id { return }
        } else if let spaceID = back?.spaceID ?? selectedSpaceID, let space = spaces.first(where: { $0.id == spaceID }) {
            await navigate(space: space, channelID: back?.channelID)
            if visit == nil { return }
        }
        // Nothing to return to (or it failed to open): an empty stage.
        guard visit != nil else { return }
        navigationGeneration += 1
        visit = nil; visitReturn = nil
        await chat.stop()
    }

    /// A visited space channel, for its voice slot. DMs have no voice.
    public var visitChannel: Channel? {
        guard let visit, !visit.direct, !visit.spaceID.isEmpty else { return nil }
        return Channel(id: visit.channelID, spaceId: visit.spaceID, name: visit.channelName, private: false, joined: true)
    }

    /// Who is in voice in a channel: the open space's rosters, or the visit's.
    public func voiceRoster(for channelID: String) -> [VoiceSpectator] {
        if directCallChannel?.id == channelID { return directCallPresence.roster(for: channelID) }
        if let channel = visitChannel, channel.id == channelID, isVisitVoice(channel) {
            return visitVoicePresence.roster(for: channelID)
        }
        return voicePresence.roster(for: channelID)
    }

    /// The visited space channel, when the open space doesn't list it itself.
    func isVisitVoice(_ channel: Channel) -> Bool {
        guard let visitChannel, visitChannel.id == channel.id else { return false }
        return detail?.channels.contains(where: { $0.id == channel.id }) != true
    }

    /// Watches the visited space channel's voice roster while the visit is open.
    private func watchVisitVoice() {
        let channel = visitChannel
        let presence = visitVoicePresence
        Task {
            if let channel { await presence.watch(spaceID: channel.spaceId, channels: [channel], demo: false) }
            else { await presence.stop() }
        }
    }

    /// Joins voice in the visited space channel, like any channel: access is
    /// rechecked at click time and a denied switch keeps the current call.
    private func joinVisitVoice(_ visit: FeedbackVisit) async {
        guard pendingVoiceChannelID == nil, voice.phase != .joining, voice.phase != .reconnecting, voice.phase != .leaving,
              voice.context?.channelID != visit.channelID || voice.phase == .idle || voice.phase == .failed else { return }
        voiceJoinGeneration += 1
        let joinAttempt = voiceJoinGeneration
        let clicked = Int64(Date().timeIntervalSince1970 * 1_000)
        pendingVoiceStartedAt = clicked
        pendingVoiceChannelID = visit.channelID
        defer { if voiceJoinGeneration == joinAttempt { pendingVoiceChannelID = nil } }
        let accountGeneration = generation
        do {
            let history = try await api.history(channelID: visit.channelID)
            guard voiceJoinGeneration == joinAttempt, generation == accountGeneration else { return }
            guard history.channel?.id == visit.channelID, self.visit?.channelID == visit.channelID else {
                visitVoicePresence.revoke(channelID: visit.channelID)
                return
            }
            if voice.phase != .idle && voice.phase != .failed { voice.leaveImmediately() }
            await voice.setSpeakAllowed(true); voice.setStreamAllowed(true)
            await voice.join(channelID: visit.channelID,
                             context: VoiceContext(channelID: visit.channelID, channelName: visit.channelName,
                                                   spaceID: visit.spaceID, spaceName: visit.spaceName),
                             name: account?.displayName ?? "Guest", joinStartedAt: clicked,
                             sessionStartedAt: visitVoicePresence.sessionStartedAt(for: visit.channelID))
        } catch {
            guard voiceJoinGeneration == joinAttempt, generation == accountGeneration else { return }
            visitVoicePresence.revoke(channelID: visit.channelID)
            navigationError = FriendlyError.message(for: error)
        }
    }

    // MARK: Calls in DMs

    /// The open DM as a voice room, when it may hold a call (`DirectCall.callable`).
    public var directCallChannel: Channel? {
        guard visit == nil, let conversation = selectedDirectMessage,
              DirectCall.callable(conversation, accountID: account?.id) else { return nil }
        return DirectCall.channel(conversation)
    }

    /// A DM you may call, by its conversation id.
    func directCall(id: String) -> DirectMessageConversation? {
        guard let conversation = directMessages.first(where: { $0.id == id }),
              DirectCall.callable(conversation, accountID: account?.id) else { return nil }
        return conversation
    }

    /// Watches who is in the open DM's call while it is open.
    private func watchDirectCall() {
        let channel = directCallChannel
        guard channel?.id != watchedDirectCallID else { return }
        watchedDirectCallID = channel?.id
        let presence = directCallPresence
        Task { [weak self] in
            if let channel {
                await presence.watch(spaceID: channel.id, channels: [channel], demo: false)
                // The Call button and Join need the DM's media status.
                await self?.refreshVoiceAvailability(channel: channel)
            } else { await presence.stop() }
        }
    }

    /// Joins a DM's call, rechecking access at click time like a visit's; a
    /// denied switch keeps the current call.
    private func joinDirectCall(_ conversation: DirectMessageConversation) async {
        let id = conversation.id
        guard pendingVoiceChannelID == nil, voice.phase != .joining, voice.phase != .reconnecting, voice.phase != .leaving,
              voice.context?.channelID != id || voice.phase == .idle || voice.phase == .failed else { return }
        if incomingCall?.conversationID == id { dismissIncomingCall() }
        voiceJoinGeneration += 1
        let joinAttempt = voiceJoinGeneration
        let clicked = Int64(Date().timeIntervalSince1970 * 1_000)
        pendingVoiceStartedAt = clicked
        pendingVoiceChannelID = id
        defer { if voiceJoinGeneration == joinAttempt { pendingVoiceChannelID = nil } }
        let accountGeneration = generation
        do {
            let history = try await api.history(channelID: id)
            guard voiceJoinGeneration == joinAttempt, generation == accountGeneration else { return }
            guard history.channel?.id == id, let current = directCall(id: id) else {
                directCallPresence.revoke(channelID: id)
                return
            }
            if voice.phase != .idle && voice.phase != .failed { voice.leaveImmediately() }
            await voice.setSpeakAllowed(true); voice.setStreamAllowed(true)
            await voice.join(channelID: id,
                             context: VoiceContext(channelID: id, channelName: current.title, spaceID: "", spaceName: "", direct: true),
                             name: account?.displayName ?? "Guest", joinStartedAt: clicked,
                             sessionStartedAt: directCallPresence.sessionStartedAt(for: id))
        } catch {
            guard voiceJoinGeneration == joinAttempt, generation == accountGeneration else { return }
            directCallPresence.revoke(channelID: id)
            navigationError = FriendlyError.message(for: error)
        }
    }

    /// A live `notification.created` event or a push: a DM call ringing you
    /// shows its incoming-call card, once per call and not while you are in
    /// (or joining) that call or have Do Not Disturb on. Space voice is not a call.
    public func receiveIncomingCall(_ userInfo: [AnyHashable: Any]) {
        guard let account, doNotDisturb == nil, let call = IncomingCall(userInfo: userInfo),
              call.callerID != account.id, !rungCalls.contains(call.notificationID),
              let remaining = call.remaining() else { return }
        rungCalls = Array((rungCalls + [call.notificationID]).suffix(50))
        guard !voice.isActive(channelID: call.conversationID), pendingVoiceChannelID != call.conversationID else { return }
        incomingCall = call
        incomingCallTimeout?.cancel()
        incomingSounds.startRing(.ringtone, initialDelay: 0, interval: 3.0) { [weak self] in
            self?.voice.outputGain ?? 100
        }
        let id = call.notificationID
        incomingCallTimeout = Task { [weak self] in
            try? await Task.sleep(for: .seconds(remaining))
            guard !Task.isCancelled, let self, self.incomingCall?.notificationID == id else { return }
            self.incomingSounds.stopRing()
            self.incomingCall = nil
        }
    }

    /// Decline, a timeout or joining: the card goes. Nobody else is told.
    public func dismissIncomingCall() {
        incomingCallTimeout?.cancel(); incomingCallTimeout = nil
        incomingSounds.stopRing()
        // The call's push, if one arrived, goes too, so its own ringtone stops with the card's.
        if let notificationID = incomingCall?.notificationID, Bundle.main.bundleURL.pathExtension == "app" {
            Task { await NotificationRetraction.remove(callNotificationID: notificationID) }
        }
        incomingCall = nil
    }

    /// Accept: opens the DM and joins its call.
    public func acceptIncomingCall() async {
        guard let call = incomingCall else { return }
        dismissIncomingCall()
        CaperHaptics.tap()
        if let conversation = directMessages.first(where: { $0.id == call.conversationID }) { await select(directMessage: conversation) }
        else { await openDirectMessage(id: call.conversationID) }
        guard selectedDirectMessageID == call.conversationID, let conversation = directCall(id: call.conversationID) else { return }
        await joinDirectCall(conversation)
    }

    private func clearFeedbackState() {
        feedbackRequest += 1
        feedbackReports = []; feedbackCursor = nil; feedbackLoading = false; feedbackLoaded = false; feedbackError = nil
        showingFeedback = false; showingArchivedFeedback = false
        visit = nil; visitReturn = nil
    }
}

struct UserFacingError: LocalizedError, Equatable {
    let message: String
    var errorDescription: String? { message }
}

/// Who reacted with one emoji: names once loaded, otherwise the chip's
/// count-only summary (with Retry in the sheet after a failure).
public enum ReactorsState: Equatable, Sendable {
    case loading
    case loaded([ReactorPerson])
    case failed
}

@MainActor @Observable
public final class ChatModel {
    private static let eventDecoder = JSONDecoder()
    private var messageSnapshots: [ChatMessage] = [] { didSet { snapshotsRevision &+= 1 } }
    @ObservationIgnored private var snapshotsRevision = 0
    var messagesRevision: Int { snapshotsRevision }
    /// Authors (and their nested copies) show other people's live profile
    /// updates and your own saved profile.
    public var messages: [ChatMessage] {
        get {
            // Reads stay observed; the mapped list is reused until the
            // snapshots, the profile directory or your own profile change.
            let profiles = profileDirectory(), own = profileAuthor
            _ = messageSnapshots.count
            let snapRev = snapshotsRevision
            if let cache = profiledCache, cache.snapshotsRev == snapRev,
               cache.profileEpoch == profiles.epoch, cache.profileRev == profiles.revision,
               cache.own == own {
                return cache.result
            }
            let result = messageSnapshots.map { profiles.apply($0).withProfile(own) }
            profiledCache = (snapRev, profiles.epoch, profiles.revision, own, result)
            return result
        }
        set { messageSnapshots = newValue }
    }
    @ObservationIgnored private var profiledCache: (snapshotsRev: Int, profileEpoch: UUID, profileRev: Int, own: ChatAuthor?, result: [ChatMessage])?
    @ObservationIgnored private var displayedCache: (snapshotsRev: Int, profileEpoch: UUID, profileRev: Int, mutations: Int, own: ChatAuthor?, result: [ChatMessage])?
    @ObservationIgnored private var channelMessagesCache: (snapshotsRev: Int, profileEpoch: UUID, profileRev: Int, own: ChatAuthor?, threadOnlyRev: Int, start: String?, end: String?, result: [ChatMessage])?
    @ObservationIgnored private var displayedChannelCache: (snapshotsRev: Int, profileEpoch: UUID, profileRev: Int, mutations: Int, own: ChatAuthor?, threadOnlyRev: Int, start: String?, end: String?, result: [ChatMessage])?
    @ObservationIgnored private var mutationsRevision = 0
    private var pinnedMessageSnapshots: [ChatMessage] = []
    public var pinnedMessages: [ChatMessage] {
        get { profiled(pinnedMessageSnapshots) }
        set { pinnedMessageSnapshots = newValue }
    }
    private func profiled(_ messages: [ChatMessage]) -> [ChatMessage] {
        let profiles = profileDirectory(), own = profileAuthor
        return messages.map { profiles.apply($0).withProfile(own) }
    }
    private var mutations = MessageMutations() { didSet { mutationsRevision += 1 } }
    private func project(_ message: ChatMessage) -> ChatMessage { mutations.project(message).withProfile(profileAuthor) }
    /// Projects a list with your profile read once, not once per message.
    private func projected(_ list: [ChatMessage]) -> [ChatMessage] {
        let own = profileAuthor
        return list.map { mutations.project($0).withProfile(own) }
    }
    public var displayedMessages: [ChatMessage] {
        let source = messages, profiles = profileDirectory(), own = profileAuthor
        _ = mutations.edits.count // Observed, like `project`.
        let snapRev = snapshotsRevision
        if let cache = displayedCache, cache.snapshotsRev == snapRev,
           cache.profileEpoch == profiles.epoch, cache.profileRev == profiles.revision,
           cache.mutations == mutationsRevision, cache.own == own {
            return cache.result
        }
        let result = projected(source)
        displayedCache = (snapRev, profiles.epoch, profiles.revision, mutationsRevision, own, result)
        return result
    }
    public var displayedPins: [ChatMessage] { profiled(mutations.pinned(messages: messages, confirmed: pinnedMessages)) }
    public var channelName = "general"
    public var spaceName = "Caper"
    public struct ComposerEditSession: Equatable {
        public var message: ChatMessage
        public var targetKey: String
        public var stashedDraft: String
        public var stashedReply: MessageReply?
        public var gif: ChatGif?
        public var gifQuery: String?
        public var saving: Bool = false
        public var waitingUploads: Bool = false
        public var error: String?
    }

    public var composerEdit: ComposerEditSession?
    private var stashedEditFiles: [AttachmentDraft] = []
    private var stashedEditTarget: AttachmentTarget?

    public func editingSession(inThread: Bool) -> ComposerEditSession? {
        guard let edit = composerEdit else { return nil }
        let key = inThread ? threadRootID : "channel"
        return key != nil && edit.targetKey == key ? edit : nil
    }

    public func isEditing(inThread: Bool) -> Bool { editingSession(inThread: inThread) != nil }

    public func editBlocksAttachments(inThread: Bool) -> Bool { false }

    public func removeComposerEditGif(inThread: Bool) {
        guard editingSession(inThread: inThread) != nil else { return }
        composerEdit?.gif = nil
        composerEdit?.gifQuery = nil
        composerRevision += 1
    }

    public var draft = "" {
        didSet {
            if oldValue != draft {
                composerRevision += 1
                if !syncingDraft && !isEditing(inThread: false) {
                    if let draftChannelID { draftEdited(DraftKey(channelID: draftChannelID, threadRootID: nil), persist: false) }
                    saveDrafts(immediate: draft.isEmpty)
                }
            }
            // A sent or cleared draft starts over: the next link gets its card again.
            if draft.isEmpty { removedPreviewLink = nil }
        }
    }
    private var composerRevision = 0
    private var uploadSubmission: UUID?
    private var uploadSubmissionInThread = false
    /// Send or save was pressed in this composer and waits for staged files to upload.
    public func uploadWaiting(inThread: Bool) -> Bool {
        (uploadSubmission != nil && uploadSubmissionInThread == inThread)
            || editingSession(inThread: inThread)?.waitingUploads == true
    }
    public var loading = false
    public var loadingOlder = false
    public var olderError: String?
    public var sending = false
    public var liveState: GatewayState = .disconnected
    public var error: String?
    public var hasMore = false
    public var hasNewer = false
    public var loadingNewer = false
    public var threadSubscription: APIClient.ThreadSubscription?
    public var threadSubscriptionSaving = false
    public var focusedMessageID: String?
    public var focusRevision = 0
    /// When the latest jump landed: its highlight fades from here (`JumpHighlight`).
    public var focusedAt = Date.distantPast
    public var jumpingToMessage = false
    public var jumpError: String?
    private var historyAnchorRequest = 0
    private var windowStart: String?
    private var windowEnd: String?
    /// Who is typing here now, each with any typing status their event carried.
    public private(set) var typingAuthors: [ChatAuthor] = []
    public var typingNames: [String] { typingAuthors.map(\.name) }
    /// The typing row's wording and, for one typist with a status, their emoji.
    public var typingIndicator: TypingIndicator { TypingIndicator(typingAuthors) }
    public var reactionErrors: [String: String] = [:]
    /// `GET /api/assets/usage` succeeded; otherwise the attach control stays disabled.
    public private(set) var uploadsEnabled = false
    /// A usage check has answered, so a disabled control is unavailable rather than still checking.
    public private(set) var uploadsChecked = false
    /// Client compression settings served with usage.
    public private(set) var attachmentCompression = AttachmentCompression()
    /// `GET /api/klipy` for the signed-in account; nil hides the GIF button.
    public private(set) var klipy: KlipyConfiguration?
    /// Which account token `klipy` answers for, and when.
    @ObservationIgnored private var klipyAnswer: (token: String, at: Date)?
    public var attachmentDrafts: [AttachmentDraft] { attachmentFiles() }
    public var threadAttachmentDrafts: [AttachmentDraft] { attachmentFiles(inThread: true) }
    public private(set) var sendUploadFailed = false
    /// The pending message's upload failed for a network reason: it goes again when the connection returns.
    @ObservationIgnored private var sendUploadNetworkFailure = false
    /// Staged files whose upload failed for a network reason; they upload again when the connection returns.
    @ObservationIgnored private var networkFailedUploads: Set<String> = []
    /// Send was pressed while an earlier message was in flight. Each queued
    /// composer (channel and/or thread) goes in FIFO order once the earlier one settles.
    @ObservationIgnored private var queuedSends: [(inThread: Bool, channelID: String, threadRootID: String?, generation: Int)] = []
    /// An unconfirmed send retries by itself after each delay while connected,
    /// always as the same command; then it waits for Retry.
    @ObservationIgnored var autoRetryDelays: [Duration] = [.seconds(3), .seconds(10), .seconds(30)]
    @ObservationIgnored private var autoRetry: (id: String, attempts: Int)?
    @ObservationIgnored private var autoRetryTask: Task<Void, Never>?
    private var preparedUploads: [String: PreparedAttachment] = [:]
    private var pendingDrafts: [AttachmentDraft] = []
    private var pendingNeedsUpload = false
    /// Latest ephemeral `attachment.progress` percent per processing attachment id.
    public private(set) var attachmentProgress: [String: Int] = [:]
    /// Composer-level attachment message, such as the 10-file limit.
    public var attachmentNotice: String? {
        get { composerTarget().flatMap { attachmentNotices[$0] } }
        set { if let target = composerTarget() { attachmentNotices[target] = newValue } }
    }
    public var threadAttachmentNotice: String? {
        get { composerTarget(inThread: true).flatMap { attachmentNotices[$0] } }
        set { if let target = composerTarget(inThread: true) { attachmentNotices[target] = newValue } }
    }
    public var canAttach: Bool { uploadsEnabled && !isPreview && session != nil && channelID != nil && !loadFailed && canAttachFiles }
    /// Every client's wording for a disabled attach control: checking while
    /// usage or the conversation loads, otherwise unavailable.
    public var attachUnavailableReason: String {
        !canAttachFiles ? "You don't have permission to attach files here" :
        (uploadsChecked && !uploadsEnabled) || isPreview || channelID == nil || loadFailed ? "File uploads are unavailable" : "Checking file uploads…"
    }
    /// Failed files may be retried by Send; initial uploads must settle first.
    public var canSubmit: Bool { canSubmit(inThread: false) }
    public func canSubmit(inThread: Bool) -> Bool {
        canPressSend(inThread: inThread)
            && (delivery.pending != nil || attachmentFiles(inThread: inThread).allSatisfy { $0.attachment != nil || $0.error != nil })
    }
    /// Whether Send can be pressed now. Unlike `canSubmit`, files may still be
    /// preparing or uploading: `send` waits for them, as web and Android do.
    public func canPressSend(inThread: Bool) -> Bool {
        if let edit = editingSession(inThread: inThread) {
            guard !edit.saving, canSendMessages else { return false }
            let files = attachmentFiles(inThread: inThread)
            if files.contains(where: { $0.error != nil }) { return false }
            let count = files.count + (edit.gif != nil ? 1 : 0)
            return MessageValidation.error(for: inThread ? threadDraft : draft, attachmentCount: count, hasGif: edit.gif != nil) == nil
        }
        if uploadSubmission != nil || delivery.rejected || !canSendMessages { return false }
        let root = inThread ? threadRootID : nil
        if inThread && root == nil { return false }
        // While an earlier message is in flight, a new draft queues behind it (channel and thread independently).
        if sending { return !queuedSends.contains(where: { $0.inThread == inThread }) && hasSendableDraft(inThread: inThread) }
        if let pending = delivery.pending { return pending.threadRootId == root }
        let files = attachmentFiles(inThread: inThread)
        return MessageValidation.error(for: inThread ? threadDraft : draft, attachmentCount: files.count) == nil
    }
    private func hasSendableDraft(inThread: Bool) -> Bool {
        let text = inThread ? threadDraft : draft, files = attachmentFiles(inThread: inThread)
        guard !(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && files.isEmpty) else { return false }
        return MessageValidation.error(for: text, attachmentCount: files.count) == nil
    }
    /// Whether this composer holds anything to send: non-whitespace text,
    /// staged files or a staged voice message, or its own pending or failed
    /// send. Send is hidden, not disabled, without it; with it Send shows and
    /// `canPressSend` decides whether it is enabled.
    public func composerHasContent(inThread: Bool) -> Bool {
        if isEditing(inThread: inThread) { return true }
        let root = inThread ? threadRootID : nil
        if inThread && root == nil { return false }
        if let pending = delivery.pending, pending.threadRootId == root { return true }
        let text = inThread ? threadDraft : draft
        return !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !attachmentFiles(inThread: inThread).isEmpty
    }
    public var pinErrors: [String: String] = [:]
    public var pendingPins: Set<String> = []
    public var threadRootID: String? {
        didSet { if oldValue != threadRootID { visibleThreadReply = nil; composerRevision += 1; uploadSubmission = nil } }
    }
    public private(set) var unreadThreads: [String: String] = [:]
    /// A thread marked unread this visit: it stays unread until you leave
    /// the conversation (`AppModel.markUnread`).
    public var heldUnreadThread: String?
    private var unreadThreadChannel: String?
    private var unreadThreadRevision = 0
    private var threadReadInFlight: Set<String> = []
    public var visibleThreadReply: (rootID: String, seq: String)?

    /// Roots of the open channel's unread threads.
    public var unreadThreadRoots: Set<String> { unreadThreadChannel == channelID ? Set(unreadThreads.keys) : [] }

    public func threadUnread(_ rootID: String) -> Bool {
        unreadThreadChannel == channelID && unreadThreads[rootID] != nil
    }

    public func refreshUnreadThreads() async {
        guard let channelID else { return }
        let attempt = generation
        unreadThreadRevision += 1
        let revision = unreadThreadRevision
        guard let rows = try? await api.unreadThreads(channelID: channelID),
              generation == attempt, self.channelID == channelID, unreadThreadRevision == revision else { return }
        unreadThreadChannel = channelID
        unreadThreads = rows.reduce(into: [:]) { $0[$1.rootId] = $1.seq }
    }

    /// Only the rendered latest window supplies this cursor; never a fetched history cursor.
    public func acknowledgeVisibleThread() {
        guard let channelID, unreadThreadChannel == channelID,
              let visible = visibleThreadReply, threadRootID == visible.rootID, heldUnreadThread != visible.rootID,
              threadMessages.contains(where: { $0.seq == visible.seq }),
              !threadHasNewer, !threadLoading, let unread = unreadThreads[visible.rootID],
              (try? Sequence.compare(visible.seq, unread)) != .orderedAscending else { return }
        let attempt = generation
        let key = "\(attempt):\(channelID):\(visible.rootID)"
        guard threadReadInFlight.insert(key).inserted else { return }
        Task {
            defer { threadReadInFlight.remove(key) }
            do {
                try await api.markThreadRead(channelID: channelID, rootID: visible.rootID, seq: visible.seq)
                guard generation == attempt, self.channelID == channelID else { return }
                unreadThreadRevision += 1 // Discard GETs started before the durable acknowledgement.
                if let current = unreadThreads[visible.rootID],
                   (try? Sequence.compare(current, visible.seq)) != .orderedDescending {
                    unreadThreads[visible.rootID] = nil
                }
                onThreadRead?()
            } catch { /* Keep the badge; the next visibility change or unread poll retries. */ }
        }
    }

    public var replyTargets: [String: MessageReply] = [:]
    public private(set) var composerFocusRequest: UUID?
    private var composerFocusRoot: String?
    public func composerFocusRequest(inThread: Bool) -> UUID? {
        guard inThread ? threadRootID != nil && composerFocusRoot == threadRootID : composerFocusRoot == nil else { return nil }
        return composerFocusRequest
    }
    public func consumeComposerFocus(_ request: UUID) {
        if composerFocusRequest == request { composerFocusRequest = nil }
    }
    /// Unlike opening a thread to browse, this is an explicit composing intent.
    public func replyInThread(to message: ChatMessage) {
        guard message.channelId == channelID else { return }
        let root = message.threadRootId ?? message.id
        composerFocusRoot = root
        composerFocusRequest = canInteract && delivery.pending == nil ? UUID() : nil
        let request = composerFocusRequest
        Task {
            guard composerFocusRequest == request else { return }
            await openThread(root)
        }
    }
    public var threadLoading = false
    public var threadHasMore = false
    public var threadHasNewer = false
    private var threadAfter: String?
    private var threadWindowStart: String?
    private var threadWindowEnd: String?
    public var threadError: String?
    private var threadBefore: String?
    private var threadRequest = 0
    private var threadPages: [String: (hasMore: Bool, before: String?, hasNewer: Bool, after: String?, windowStart: String?, windowEnd: String?)] = [:]
    private var threadPrefetches: [String: Task<Void, Never>] = [:]
    private var threadSubscriptions: [String: APIClient.ThreadSubscription] = [:]
    private var threadSubscriptionPrefetches: Set<String> = []
    private var threadOnlyRows: Set<String> = [] { didSet { threadOnlyRevision &+= 1 } }
    @ObservationIgnored private var threadOnlyRevision = 0
    private var threadDrafts: [String: String] = [:]
    /// Unsent text of other conversations by channel or DM ID, restored on return.
    private var drafts: [String: String] = [:]
    /// Where every draft is also kept for the signed-in account, so a relaunch
    /// or an update restores it (`SavedDrafts`).
    @ObservationIgnored var draftDefaults: UserDefaults = .standard
    /// Whose saved drafts `drafts` and `threadDrafts` hold, and the
    /// conversation whose text `draft` holds.
    @ObservationIgnored private var draftsAccountID: String?
    @ObservationIgnored private var draftChannelID: String?
    /// Cross-device draft sync (docs/media.md, "Draft sync"): dirty drafts and
    /// the last server `updatedAt` applied per draft, each thread draft's
    /// conversation, and the pending one-second saves.
    @ObservationIgnored private var draftSync = DraftSync()
    @ObservationIgnored private var threadDraftChannels: [String: String] = [:]
    @ObservationIgnored private var draftSaveTimers: [DraftKey: Task<Void, Never>] = [:]
    @ObservationIgnored private var draftPersistTask: Task<Void, Never>?
    @ObservationIgnored private var draftPersistDirty = false
    @ObservationIgnored private var lastDraftPersist: ContinuousClock.Instant?
    /// Synced tiles downloading for Edit; removing the tile cancels its download.
    @ObservationIgnored private var syncedDownloads: [String: Task<LocalAttachmentFile, Error>] = [:]
    /// Changes when the account's drafts are adopted or discarded, so a save
    /// or load from before never lands.
    @ObservationIgnored private var draftEpoch = 0
    /// Set while text changes that are not edits here (restoring a draft on
    /// opening its conversation, clearing, applying a server draft).
    @ObservationIgnored private var syncingDraft = false
    /// Scheduled messages (docs/media.md, "Scheduled messages"): the account's
    /// pending and failed ones, soonest first, from `GET` and `scheduled.updated`.
    public private(set) var scheduledMessages: [ScheduledMessage] = []
    /// Readers by time zone of the conversation they were loaded for.
    private var loadedTimeZones: (channelID: String, value: ConversationTimeZones)?
    @ObservationIgnored private var timeZonesLoad: (channelID: String, at: Date)?
    /// The menu's Your time / their time switch: true picks a DM recipient's zone.
    public var scheduleInRecipientZone = false
    /// A schedule request is under way; the clock button waits for it.
    public private(set) var scheduling = false
    /// "Scheduled for tomorrow at 9:00 AM.", for a few seconds after scheduling a forward.
    public private(set) var scheduleNotice: String?
    /// Counts the composer's scheduled messages: on a change the list above
    /// the composer opens, so the new message shows there.
    public private(set) var scheduledFromComposer = 0
    @ObservationIgnored private var scheduleNoticeToken = UUID()
    /// Changes on sign-out, so a list load from before never lands.
    @ObservationIgnored private var scheduledEpoch = 0
    /// A picker owns its original composer even if selection finishes after
    /// navigation. Access IDs invalidate old callbacks after sign-out/revocation.
    struct AttachmentTarget: Hashable {
        let channelID: String
        let threadRootID: String?
        let accessID: UUID
    }
    private var attachmentAccessIDs: [String: UUID] = [:]
    /// Files of every composer, open or not. Uploads carry on while it is closed.
    private var stagedFiles: [AttachmentTarget: [AttachmentDraft]] = [:]
    private var attachmentNotices: [AttachmentTarget: String] = [:]
    /// A removed photo-library draft, hidden but still uploading for
    /// `removalGrace`, so re-adding the same item to the same composer restores
    /// it instead of copying and uploading it again. Never shown, sent or counted.
    struct ParkedAttachment: Hashable {
        let target: AttachmentTarget
        let source: String
    }
    static let removalGrace: Duration = .seconds(30)
    @ObservationIgnored private var parkedFiles: [ParkedAttachment: (draft: AttachmentDraft, timer: Task<Void, Never>)] = [:]
    /// The conversation each staged file uploads to, open or not.
    private var draftChannels: [String: String] = [:]
    private var restoredDraft: String?
    private var threadBroadcasts: [String: Bool] = [:]
    /// Sequence of the oldest channel message in the current window, without
    /// profiling or filtering the full history.
    public var oldestChannelSeq: String? {
        let start = windowStart, end = windowEnd
        return messageSnapshots.first {
            $0.isChannelMessage && !threadOnlyRows.contains($0.id) && Self.inWindow($0, start: start, end: end)
        }?.seq
    }
    public var channelMessages: [ChatMessage] {
        let source = messages
        let profiles = profileDirectory(), own = profileAuthor
        let start = windowStart, end = windowEnd
        _ = threadOnlyRows.count
        let snapRev = snapshotsRevision, threadRev = threadOnlyRevision
        if let cache = channelMessagesCache, cache.snapshotsRev == snapRev,
           cache.profileEpoch == profiles.epoch, cache.profileRev == profiles.revision,
           cache.own == own, cache.threadOnlyRev == threadRev,
           cache.start == start, cache.end == end {
            return cache.result
        }
        let result = source.filter {
            $0.isChannelMessage && !threadOnlyRows.contains($0.id) && Self.inWindow($0, start: start, end: end)
        }
        channelMessagesCache = (snapRev, profiles.epoch, profiles.revision, own, threadRev, start, end, result)
        return result
    }
    public var displayedChannelMessages: [ChatMessage] {
        let displayed = displayedMessages
        let profiles = profileDirectory(), own = profileAuthor
        let start = windowStart, end = windowEnd
        _ = threadOnlyRows.count
        let snapRev = snapshotsRevision, threadRev = threadOnlyRevision
        if let cache = displayedChannelCache, cache.snapshotsRev == snapRev,
           cache.profileEpoch == profiles.epoch, cache.profileRev == profiles.revision,
           cache.mutations == mutationsRevision, cache.own == own,
           cache.threadOnlyRev == threadRev, cache.start == start, cache.end == end {
            return cache.result
        }
        let result = displayed.filter {
            $0.isChannelMessage && !$0.isDeleted && !threadOnlyRows.contains($0.id) && Self.inWindow($0, start: start, end: end)
        }
        displayedChannelCache = (snapRev, profiles.epoch, profiles.revision, mutationsRevision, own, threadRev, start, end, result)
        return result
    }
    public var threadMessages: [ChatMessage] { messages.filter { $0.threadRootId != nil && $0.threadRootId == threadRootID && Self.inWindow($0, start: threadWindowStart, end: threadWindowEnd) } }
    public var displayedThreadMessages: [ChatMessage] { projected(threadMessages).filter { !$0.isDeleted } }
    private static func inWindow(_ message: ChatMessage, start: String?, end: String?) -> Bool {
        (start == nil || (try? Sequence.compare(message.seq, start!)) != .orderedAscending) &&
        (end == nil || (try? Sequence.compare(message.seq, end!)) != .orderedDescending)
    }
    public var threadDraft: String {
        get { threadRootID.flatMap { threadDrafts[$0] } ?? "" }
        set {
            if let threadRootID {
                let changed = threadDrafts[threadRootID] != newValue
                if changed { composerRevision += 1 }
                threadDrafts[threadRootID] = newValue
                if changed, !syncingDraft && !isEditing(inThread: true), let draftChannelID {
                    threadDraftChannels[threadRootID] = draftChannelID
                    draftEdited(DraftKey(channelID: draftChannelID, threadRootID: threadRootID), persist: false)
                }
                if changed && !isEditing(inThread: true) { saveDrafts(immediate: newValue.isEmpty) }
                // As the channel draft: a sent or cleared reply starts over.
                if newValue.isEmpty { removedThreadPreviewLinks[threadRootID] = nil }
            }
        }
    }
    public var threadBroadcast: Bool {
        get { threadRootID.flatMap { threadBroadcasts[$0] } ?? false }
        set { if let threadRootID { threadBroadcasts[threadRootID] = newValue } }
    }
    private var profileAuthor: ChatAuthor? {
        guard let account = viewerProfile(), let name = account.displayName else { return session?.author }
        return ChatAuthor(id: account.id, name: name, isGuest: false, avatarId: account.avatarId,
                          admin: session?.author.id == account.id ? session?.author.admin : nil,
                          avatarAsset: account.avatarAsset, avatarUrl: account.avatarUrl)
    }
    public var currentAuthor: ChatAuthor? {
        guard let author = session?.author else { return nil }
        guard let profile = profileAuthor, profile.id == author.id else { return author }
        return profile
    }
    public private(set) var canForward = false
    public var forwardTarget: ChatMessage?
    public var forwardConversationTarget: ChatMessage?
    public private(set) var isPreview = false
    /// Changes when account/channel access or its generation changes.
    public var editingContext: String { "\(generation):\(channelID ?? ""):\(currentAuthor?.id ?? ""):\(isPreview)" }
    /// Web's failed first load: no conversation to show, only the error.
    public private(set) var loadFailed = false
    /// Web's session error: history loaded but sending needs a new chat session.
    public private(set) var sessionError: String?
    public var pendingMessage: PendingMessage? { delivery.pending }
    public var sendRejected: Bool { delivery.rejected }
    @ObservationIgnored public var onAccessRevoked: ((String?) -> Void)?
    @ObservationIgnored public var onReadCursor: (() -> Void)?
    @ObservationIgnored var onThreadRead: (() -> Void)?
    @ObservationIgnored public var onOpenForward: ((ChatMessage) async -> Bool)?
    /// Accounts you blocked: their messages collapse in every timeline, and
    /// they never chime or show as typing. Kept in step by `AppModel`.
    public private(set) var blockedAuthorIDs: Set<String> = []
    /// The other person in the open DM, kept by `AppModel`. Blocking them stops
    /// reactions, pins and edits as well as sending; the server refuses them too.
    public var directPeerID: String?
    /// After the server confirms a sent message or reply.
    @ObservationIgnored public var onMessageSent: (() -> Void)?
    /// Reacting, pinning and editing need a chat session (not a preview), and
    /// never reach someone you blocked.
    public var canInteract: Bool {
        !isPreview && currentAuthor != nil && !(directPeerID.map { blockedAuthorIDs.contains($0) } ?? false)
    }
    /// The viewer's bits in a space channel, nil for DMs; kept by `AppModel`
    /// from the bits the server sends (read live, so views follow changes).
    @ObservationIgnored public var spacePermissionBits: (String) -> Int64? = { _ in nil }
    /// The open conversation's bits: every bit outside a space.
    public var permissions: Int64 { channelID.flatMap(spacePermissionBits) ?? SpacePermissions.all }
    public func allows(_ permission: Int64) -> Bool { SpacePermissions.has(permissions, permission) }
    /// Without Send messages the composer becomes `SpacePermissions.cannotSend(_:)`.
    public var canSendMessages: Bool { allows(Permission.sendMessages) }
    /// Attachments and GIFs.
    public var canAttachFiles: Bool { canSendMessages && allows(Permission.attachFiles) }
    /// Adding a reaction; removing your own is always allowed.
    public var canAddReactions: Bool { canInteract && allows(Permission.addReactions) }
    public var canPinMessages: Bool { canInteract && allows(Permission.pinMessages) }
    /// Deleting other people's messages, only ever in a space channel.
    public var canManageMessages: Bool {
        canInteract && channelID.flatMap(spacePermissionBits).map { SpacePermissions.has($0, Permission.manageMessages) } == true
    }
    /// The signed-in account, also while previewing without a chat session.
    @ObservationIgnored public var viewerAccountID: () -> String? = { nil }
    @ObservationIgnored var viewerProfile: () -> Account? = { nil }
    /// After a reaction you added is saved: it can change your quick reactions.
    @ObservationIgnored var reactionAdded: () -> Void = {}
    /// Other people's live profile updates (`AppModel.profileUpdates`).
    @ObservationIgnored var profileDirectory: () -> ProfileDirectory = { ProfileDirectory() }

    /// A `space.updated` for the open conversation's space.
    func renameSpace(id: String, name: String) {
        if spaceID == id { spaceName = name }
    }
    /// Blocks from message actions in panels that only hold the chat model.
    @ObservationIgnored public var blockAccount: ((BlockTarget) async throws -> Void)?
    /// Unblocks from message actions, by account id.
    @ObservationIgnored public var unblockAccount: ((String) async throws -> Void)?
    /// A DM send refused with `dm_blocked`: the block list needs a refresh.
    @ObservationIgnored public var onDirectMessageBlocked: (() -> Void)?
    public var viewerID: String? { session?.author.id ?? viewerAccountID() }
    private let api: APIClient
    /// The open conversation: AppModel follows forwarded messages to it, and
    /// each empty conversation shows its own Caper by it.
    public private(set) var channelID: String?
    private var spaceID: String?
    private var session: ChatSession?
    private var subscriptionID: String?
    private var generation = 0
    private var delivery = ChatDeliveryState()
    private var reactionSnapshots = ReactionSnapshots()
    private var attachmentSnapshots = AttachmentSnapshots()
    private var callSnapshots = CallSnapshots()
    private var embedSnapshots = EmbedSnapshots()
    /// The channel composer's last fetched card and the link it is for (web `useLinkPreview`).
    private var shownPreview: (url: String, embed: ChatEmbed?)?
    /// The link whose card was removed; it lasts while that link stays first in the draft.
    private var removedPreviewLink: String?
    /// The thread composer's own card, and each thread draft's removed link by root.
    private var threadShownPreview: (url: String, embed: ChatEmbed?)?
    private var removedThreadPreviewLinks: [String: String] = [:]
    private func removedLink(inThread: Bool) -> String? {
        inThread ? threadRootID.flatMap { removedThreadPreviewLinks[$0] } : removedPreviewLink
    }
    /// Staged originals this device sent, shown while the server processes
    /// them; removed once the attachment is ready or failed.
    private var localAttachmentCopies: [String: URL] = [:]
    private var pinSnapshots = PinSnapshots()
    private var forwardSnapshots = ForwardSnapshots()
    private var editSnapshots = EditSnapshots()
    private var threadSummaries = ThreadSummaries()
    private var deletingMessages: Set<String> = []
    private var failedPinActions: [String: Bool] = [:]
    private struct PendingReaction: Equatable {
        let active: Bool
        let intent: Int
    }
    private var pendingReactions: [String: [String: PendingReaction]] = [:]
    private var reactionWorkers: Set<String> = []
    private var nextReactionIntent = 0
    private var failedReactions: [String: (emoji: String, active: Bool)] = [:]
    /// Who reacted, per message: the last list with the reaction sequence it
    /// was requested at, the request in flight, and failed loads.
    private var reactorCache: [String: (seq: String, list: ReactorList)] = [:]
    private var reactorRequests: [String: (seq: String, token: Int)] = [:]
    private var reactorFailures: Set<String> = []
    private var nextReactorRequest = 0
    private var typers: [String: (author: ChatAuthor, typing: Bool, revision: String, expires: Date)] = [:]
    private var typingActive = false
    private var typingSent = false
    private var typingSentAt = Date.distantPast
    private var typingTask: Task<Void, Never>?
    private var typingIdleTask: Task<Void, Never>?
    private var typingExpiryTask: Task<Void, Never>?
    private var uploadTasks: [String: Task<Void, Never>] = [:]
    private var uploadGeneration = 0
    private var urlRefreshQueue: Set<String> = []
    /// The URL each attachment held when its refresh was requested: a stale
    /// URL is refreshed at most once, but a later expiry can refresh again.
    private var urlRefreshAttempts: [String: String] = [:]
    private var urlRefreshTask: Task<Void, Never>?
    /// Input on this device: the chat socket counts it toward "used most recently".
    func reportActivity() async { await gateway.reportActivity() }

    @ObservationIgnored lazy var gateway: Gateway = Gateway(baseURL: api.baseURL, token: { [api] in await api.authorizationToken() }) { [weak self] state, error in
        self?.receiveGatewayState(state, error: error)
    }

    public init(api: APIClient) { self.api = api }

    func setBlockedAuthors(_ ids: Set<String>) {
        guard ids != blockedAuthorIDs else { return }
        blockedAuthorIDs = ids
        refreshTypers()
    }

    /// Blocks from a message action; a failure briefly shows as the conversation error.
    public func block(_ target: BlockTarget) async {
        do { try await blockAccount?(target) } catch { showActionError(FriendlyError.message(for: error)) }
    }

    /// Unblocks a message's author; a failure briefly shows web's wording as the conversation error.
    public func unblock(_ author: ChatAuthor) {
        Task {
            do { try await unblockAccount?(author.id) } catch { showActionError("Couldn’t unblock \(author.name). Try again.") }
        }
    }

    /// Shows a failed message action as the conversation error for as long as a
    /// space notice, unless something else replaces it first. Send failures keep
    /// their error until the person acts on the unsent message.
    public func showActionError(_ message: String) {
        error = message
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(8))
            guard let self, self.error == message, self.pendingMessage == nil else { return }
            self.error = nil
        }
    }

    func canEdit(_ message: ChatMessage) -> Bool {
        message.forward == nil && !message.isJoin && canDeleteOwn(message)
    }

    /// Up in an empty composer opens this for editing: your newest message
    /// shown in the channel timeline, or in the open thread, that Edit message
    /// would open.
    public func lastEditableMessage(inThread: Bool) -> ChatMessage? {
        let rootID = inThread ? threadRootID : nil
        if inThread && rootID == nil { return nil }
        let shown = inThread
            ? displayedMessages.filter { $0.id == rootID } + displayedThreadMessages.filter { $0.id != rootID }
            : displayedChannelMessages
        guard let message = LastEditableMessage.find(in: shown, viewerID: currentAuthor?.id, threadRootID: rootID),
              canEdit(message) else { return nil }
        return message
    }

    /// Your own messages, forwards included, while you can participate.
    private func canDeleteOwn(_ message: ChatMessage) -> Bool {
        !message.isDeleted && canInteract && channelID == message.channelId && currentAuthor?.isGuest == false && currentAuthor?.id == message.author.id
    }

    /// Your own messages, and anyone's with Manage messages in a space channel.
    func canDelete(_ message: ChatMessage) -> Bool {
        canDeleteOwn(message) || (!message.isDeleted && canManageMessages && channelID == message.channelId && currentAuthor?.isGuest == false)
    }

    /// Whether the loaded copy of a message is now a tombstone.
    func isDeleted(_ messageID: String) -> Bool {
        (messageSnapshots + pinnedMessageSnapshots).contains { $0.id == messageID && $0.isDeleted }
    }

    /// Merges the returned tombstone like a saved edit; a failure shows as the conversation error.
    func deleteMessage(_ message: ChatMessage) async {
        guard canDelete(message), let session, !deletingMessages.contains(message.id) else { return }
        let request = generation
        deletingMessages.insert(message.id)
        defer { if request == generation { deletingMessages.remove(message.id) } }
        do {
            let result = try await api.deleteMessage(channelID: message.channelId, messageID: message.id, sessionToken: session.token)
            guard request == generation, channelID == message.channelId else { return }
            guard result.author.id == message.author.id else { error = MessageDeletion.failure; return }
            if !applyEditSnapshot(result) { requestResync(generation: request, channelID: message.channelId) }
        } catch {
            guard request == generation, channelID == message.channelId, !(error is CancellationError) else { return }
            self.error = MessageDeletion.failureMessage(for: error)
        }
    }

    func editMessage(_ message: ChatMessage, text: String, attachments: [EditAttachmentInput]? = nil, gif: EditGifChange = .keep) async throws {
        guard canEdit(message), let session else { throw UserFacingError(message: "Only the author can edit while participating.") }
        guard mutations.edits[message.id] == nil else { throw UserFacingError(message: "This message is already being saved.") }
        let request = generation
        mutations.edits[message.id] = (text, message.revision ?? 1)
        defer { if request == generation { mutations.edits[message.id] = nil } }
        let keptCount = attachments?.count ?? message.content.attachments?.count ?? 0
        let result = try await api.editMessage(channelID: message.channelId, messageID: message.id, sessionToken: session.token, text: text, expectedRevision: message.revision ?? 1, attachments: attachments, keptAttachmentCount: keptCount, gif: gif, hasGif: message.content.gif != nil)
        guard request == generation, canEdit(message) else { throw CancellationError() }
        guard result.author.id == session.author.id else { throw UserFacingError(message: "Couldn’t save your edit. Try again.") }
        if !applyEditSnapshot(result) { requestResync(generation: request, channelID: message.channelId) }
    }

    func reloadMessage(_ message: ChatMessage) async throws -> ChatMessage {
        let request = generation
        let result = try await api.loadMessage(channelID: message.channelId, messageID: message.id)
        guard request == generation, channelID == message.channelId else { throw CancellationError() }
        if !applyEditSnapshot(result) { requestResync(generation: request, channelID: message.channelId) }
        return result
    }

    func messageVersions(_ message: ChatMessage, before: Int? = nil) async throws -> MessageVersions {
        let request = generation
        let result = try await api.messageVersions(channelID: message.channelId, messageID: message.id, before: before)
        guard request == generation, channelID == message.channelId else { throw CancellationError() }
        return result
    }

    /// HTTP snapshots never advance delivery/read cursors, insert rows or chime.
    private func applyEditSnapshot(_ message: ChatMessage) -> Bool {
        editSnapshots.seed(messages + pinnedMessages)
        editSnapshots.apply(message)
        guard !editSnapshots.unseenOverflowed else { return false }
        messages = messages.map { editSnapshots.overlay($0) }
        if message.isDeleted {
            replyTargets = replyTargets.filter { $0.value.id != message.id }
        }
        if message.isDeleted, let root = message.threadRootId {
            // A deleted reply leaves its thread's count: it carries the new summary, or none once it was the last.
            let summary = threadSummaries.newest(among: messages + [message])[root]
            messages = messages.map { row in
                guard (row.threadRootId ?? row.id) == root, row.thread != summary else { return row }
                var updated = row
                updated.thread = summary
                return updated
            }
        }
        pinnedMessages = pinnedMessages.map { editSnapshots.overlay($0) }
        forwardSnapshots.seed((messages + pinnedMessages).filter { $0.isDeleted })
        if message.isDeleted, composerEdit?.message.id == message.id { cancelEditing() }
        return true
    }

    /// Starts editing `message` directly inside the main or thread composer.
    /// Existing attachments appear in the composer tray, and the unsent compose
    /// draft, reply target, and staged files are stashed until save or cancel.
    public func startEditing(_ message: ChatMessage, inThread: Bool = false) {
        guard canEdit(message) else { return }
        if composerEdit != nil { cancelEditing() }
        let root = inThread ? threadRootID : (message.isChannelMessage ? nil : message.threadRootId)
        let targetKey = root ?? "channel"
        let openInThread = root != nil
        if !inThread, let root {
            threadRootID = root
        }
        let stashedDraft = openInThread ? threadDraft : draft
        let stashedReply = replyTargets[targetKey]
        replyTargets[targetKey] = nil
        if let channelID {
            if attachmentAccessIDs[channelID] == nil { attachmentAccessIDs[channelID] = UUID() }
            if let target = composerTarget(inThread: openInThread) {
                stashedEditTarget = target
                stashedEditFiles = stagedFiles[target] ?? []
                stagedFiles[target] = (message.content.attachments ?? []).map {
                    AttachmentDraft(existing: $0, id: "edit:\($0.id)")
                }
                attachmentNotices[target] = nil
            }
        }
        composerEdit = ComposerEditSession(
            message: message,
            targetKey: targetKey,
            stashedDraft: stashedDraft,
            stashedReply: stashedReply,
            gif: message.content.gif
        )
        let wasSyncing = syncingDraft
        syncingDraft = true
        restoredDraft = message.content.text
        if openInThread { threadDraft = message.content.text } else { draft = message.content.text }
        syncingDraft = wasSyncing
        composerFocusRoot = root
        composerFocusRequest = UUID()
        if root == nil { closeThread() }
        if !inThread, let root {
            let request = composerFocusRequest
            Task {
                guard composerFocusRequest == request else { return }
                await openThread(root)
            }
        }
    }

    public func cancelEditing() {
        guard let session = composerEdit else { return }
        composerEdit = nil
        if let target = stashedEditTarget {
            for draft in stagedFiles.removeValue(forKey: target) ?? [] {
                abandon(draft, keepingUpload: false)
            }
            stagedFiles[target] = stashedEditFiles
            attachmentNotices[target] = nil
        }
        stashedEditFiles = []
        stashedEditTarget = nil
        let openInThread = session.targetKey != "channel"
        let wasSyncing = syncingDraft
        syncingDraft = true
        restoredDraft = session.stashedDraft
        if openInThread {
            if let root = threadRootID, root == session.targetKey { threadDraft = session.stashedDraft }
            else { threadDrafts[session.targetKey] = session.stashedDraft }
        } else {
            draft = session.stashedDraft
        }
        syncingDraft = wasSyncing
        replyTargets[session.targetKey] = session.stashedReply
    }

    public func saveComposerEdit(inThread: Bool) async {
        guard let session = editingSession(inThread: inThread), !session.saving else { return }
        let text = inThread ? threadDraft : draft
        let target = stashedEditTarget ?? composerTarget(inThread: inThread)
        var files = target.flatMap { stagedFiles[$0] } ?? []
        if files.contains(where: { $0.error != nil }) {
            composerEdit?.error = "Retry or remove the files that failed to upload."
            return
        }
        let pending = files.filter { !$0.synced && ($0.preparing || $0.attachment == nil || $0.needsUpload) }
        composerEdit?.saving = true
        composerEdit?.waitingUploads = !pending.isEmpty
        composerEdit?.error = nil
        if !pending.isEmpty {
            for item in pending {
                if item.needsUpload { retryAttachmentDraft(id: item.id) }
                if let task = uploadTasks[item.id] { await task.value }
            }
            guard editingSession(inThread: inThread)?.message.id == session.message.id else { return }
            files = target.flatMap { stagedFiles[$0] } ?? []
            if files.contains(where: { $0.error != nil || $0.attachment == nil }) {
                composerEdit?.saving = false
                composerEdit?.waitingUploads = false
                composerEdit?.error = "Retry or remove the files that failed to upload."
                return
            }
        }
        let next: [EditAttachmentInput] = files.compactMap { item in
            item.attachment.map { EditAttachmentInput(id: $0.id, spoiler: item.spoiler) }
        }
        let nextGif = editingSession(inThread: inThread)?.gif
        let gifQuery = editingSession(inThread: inThread)?.gifQuery
        let count = next.count + (nextGif != nil ? 1 : 0)
        if let validationError = MessageValidation.error(for: text, attachmentCount: count, hasGif: nextGif != nil) {
            composerEdit?.saving = false
            composerEdit?.waitingUploads = false
            composerEdit?.error = validationError
            return
        }
        let original: [EditAttachmentInput] = (session.message.content.attachments ?? []).map {
            EditAttachmentInput(id: $0.id, spoiler: $0.spoiler)
        }
        let gifChange: EditGifChange = if nextGif == session.message.content.gif {
            .keep
        } else if let nextGif {
            .set(nextGif)
        } else {
            .remove
        }
        do {
            try await editMessage(session.message, text: text, attachments: next == original ? nil : next, gif: gifChange)
            if case .set(let sharedGif) = gifChange, let gifQuery, let klipy {
                KlipyShare.send(sharedGif, query: gifQuery, configuration: klipy)
            }
            guard editingSession(inThread: inThread)?.message.id == session.message.id else { return }
            let finished = composerEdit
            composerEdit = nil
            if let target = stashedEditTarget {
                for item in stagedFiles.removeValue(forKey: target) ?? [] {
                    abandon(item, keepingUpload: true)
                }
                stagedFiles[target] = stashedEditFiles
                attachmentNotices[target] = nil
            }
            stashedEditFiles = []
            stashedEditTarget = nil
            if let finished {
                let wasSyncing = syncingDraft
                syncingDraft = true
                restoredDraft = finished.stashedDraft
                if finished.targetKey != "channel" {
                    threadDraft = finished.stashedDraft
                } else {
                    draft = finished.stashedDraft
                }
                syncingDraft = wasSyncing
                replyTargets[finished.targetKey] = finished.stashedReply
            }
        } catch is CancellationError {
            return
        } catch {
            guard editingSession(inThread: inThread)?.message.id == session.message.id else { return }
            composerEdit?.saving = false
            composerEdit?.waitingUploads = false
            composerEdit?.error = FriendlyError.message(for: error)
        }
    }

    public func reloadComposerEdit(inThread: Bool) async {
        guard let session = editingSession(inThread: inThread), !session.saving else { return }
        composerEdit?.saving = true
        composerEdit?.error = nil
        do {
            let latest = try await reloadMessage(session.message)
            guard editingSession(inThread: inThread)?.message.id == session.message.id else { return }
            if let target = stashedEditTarget {
                for item in stagedFiles.removeValue(forKey: target) ?? [] {
                    abandon(item, keepingUpload: false)
                }
                stagedFiles[target] = (latest.content.attachments ?? []).map {
                    AttachmentDraft(existing: $0, id: "edit:\($0.id)")
                }
                attachmentNotices[target] = nil
            }
            composerEdit?.message = latest
            composerEdit?.gif = latest.content.gif
            composerEdit?.gifQuery = nil
            composerEdit?.saving = false
            composerEdit?.waitingUploads = false
            composerEdit?.error = nil
            let wasSyncing = syncingDraft
            syncingDraft = true
            restoredDraft = latest.content.text
            if inThread { threadDraft = latest.content.text } else { draft = latest.content.text }
            syncingDraft = wasSyncing
        } catch is CancellationError {
            return
        } catch {
            guard editingSession(inThread: inThread)?.message.id == session.message.id else { return }
            composerEdit?.saving = false
            composerEdit?.error = FriendlyError.message(for: error)
        }
    }

    func receiveGatewayState(_ state: GatewayState, error: String?) {
        // Actor callbacks queued before unsubscribe must not revive stopped chat.
        guard channelID != nil else { return }
        let recovered = state == .connected && liveState != .connected
        liveState = state
        // Transport interruptions are represented by liveState and the view's
        // delayed connection indicator. `error` is reserved for durable
        // history, session, subscription and send failures. Gateway reports a
        // rejected subscription with connected state, not reconnecting.
        if state == .connected, let error { self.error = FriendlyError.message(for: GatewayFailure(status: 0, message: error, code: nil)) }
        // A send whose outcome was unknown (the connection dropped) goes again
        // once the connection is back, as the same command and clientMessageId,
        // so a send that did land is not duplicated. Refusals and failed
        // uploads keep waiting for the reader.
        guard recovered, error == nil else { return }
        if session == nil, sessionError != nil, let channelID, !isPreview {
            let requestGeneration = generation
            let name = lastOpen?.displayName ?? "Guest"
            Task { [weak self] in
                guard let self else { return }
                if let recoveredSession = try? await self.api.chatSession(name: name),
                   self.generation == requestGeneration, self.channelID == channelID {
                    self.session = recoveredSession
                    self.sessionError = nil
                }
            }
        }
        if let pending = delivery.pending, !sending, !delivery.rejected, !sendUploadFailed || sendUploadNetworkFailure,
           uploadSubmission == nil {
            Task { await send(inThread: pending.threadRootId != nil, retryPending: true) }
        }
        // Staged files that failed for a network reason upload again too.
        for id in networkFailedUploads { retryAttachmentDraft(id: id) }
    }

    /// Retries an unconfirmed send after 3, 10, then 30 seconds while the
    /// gateway stays connected (a reconnect retries at once instead), always
    /// as the same command with the same clientMessageId.
    private func scheduleAutoRetry(commandID: String, inThread: Bool) {
        let attempts = autoRetry?.id == commandID ? autoRetry!.attempts : 0
        autoRetryTask?.cancel()
        guard attempts < autoRetryDelays.count else { return }
        autoRetry = (commandID, attempts + 1)
        let delay = autoRetryDelays[attempts], expectedGeneration = generation
        autoRetryTask = Task { [weak self] in
            try? await Task.sleep(for: delay)
            guard !Task.isCancelled, let self, self.generation == expectedGeneration, self.liveState == .connected,
                  self.delivery.pending?.id == commandID, !self.sending, !self.delivery.rejected else { return }
            await self.send(inThread: inThread, retryPending: true)
        }
    }

    /// The draft queued behind a message that is now settled goes, in the
    /// same conversation only.
    private func sendQueuedIfReady() {
        guard !queuedSends.isEmpty, !sending, delivery.pending == nil else { return }
        let queued = queuedSends.removeFirst()
        guard channelID == queued.channelID, generation == queued.generation else {
            queuedSends.removeAll()
            return
        }
        if queued.inThread, queued.threadRootID != threadRootID { return }
        Task { await self.send(inThread: queued.inThread) }
    }

    func updateAuthor(account: Account) {
        guard let session, !session.author.isGuest, session.author.id == account.id,
              let name = account.displayName else { return }
        // Account-backed sends resolve the current name server-side. Updating
        // this presentation snapshot must not reopen chat or discard its draft.
        self.session = ChatSession(token: session.token, author: ChatAuthor(id: account.id, name: name, isGuest: false, avatarId: account.avatarId,
                                                                            admin: session.author.admin,
                                                                            avatarAsset: account.avatarAsset, avatarUrl: account.avatarUrl))
    }

    /// A token-free copy of the tail timeline retained for fast channel revisit.
    public func currentSnapshot() -> ChatHistory? {
        guard session != nil || isPreview, let channelID, let spaceID else { return nil }
        let limit = 100
        let truncated = channelMessages.count > limit
        let kept = truncated ? Array(channelMessages.suffix(limit)) : channelMessages
        return ChatHistory(
            space: HistoryIdentity(id: spaceID, name: spaceName),
            channel: HistoryIdentity(id: channelID, name: channelName, direct: spaceID.isEmpty ? true : nil),
            messages: kept.map(overlaySnapshots),
            pinnedMessages: pinnedMessages.map(overlaySnapshots),
            cursor: delivery.cursor,
            hasMore: hasMore || truncated, hasNewer: hasNewer
        )
    }

    public func open(channelID: String?, displayName: String) async {
        await open(channelID: channelID, displayName: displayName, preservingPending: false, prepared: nil)
    }

    public func open(history: ChatHistory, displayName: String) async {
        await open(channelID: history.channel?.id, displayName: displayName, preservingPending: false, prepared: history)
    }

    public func preview(history: ChatHistory) async {
        lastOpen = nil
        generation += 1
        let requestGeneration = generation
        let oldSubscription = subscriptionID
        subscriptionID = nil
        clearLocal(preservingPending: false)
        isPreview = true
        channelID = history.channel?.id; spaceID = history.space?.id
        seedSnapshots(history.messages + history.pinnedMessages)
        pinSnapshots.replace(history.messages + history.pinnedMessages, cursor: history.cursor)
        forwardSnapshots.seed(history.messages + history.pinnedMessages)
        editSnapshots.seed(history.messages + history.pinnedMessages)
        messages = history.messages.map { overlaySnapshots($0) }
        pinnedMessages = history.pinnedMessages.map { overlayPinned($0) }
        delivery.reset(cursor: history.cursor); hasMore = history.hasMore
        hasNewer = history.hasNewer
        windowStart = history.hasNewer ? history.messages.first?.seq : nil
        windowEnd = history.hasNewer ? history.messages.last?.seq : nil
        channelName = history.channel?.name ?? "general"; spaceName = history.space?.name ?? "Caper"
        session = nil; loading = false; loadFailed = false; sessionError = nil
        if let oldSubscription { await gateway.unsubscribe(oldSubscription) }
        let signedIn = await api.isSignedIn
        guard generation == requestGeneration else { return }
        canForward = signedIn
        guard let actualChannel = channelID else { return }
        let subscription = await gateway.subscribeChat(channelID: actualChannel, after: delivery.cursor) { [weak self] event in
            self?.receive(event, generation: requestGeneration, channelID: actualChannel)
        }
        guard generation == requestGeneration, channelID == actualChannel else {
            await gateway.unsubscribe(subscription)
            return
        }
        subscriptionID = subscription
        if await gateway.connectionState() == .connected,
           generation == requestGeneration, channelID == actualChannel {
            receiveGatewayState(.connected, error: nil)
        }
        await refreshUnreadThreads()
    }

    private var lastOpen: (channelID: String?, displayName: String)?

    /// Web's "Try again" after a failed first load.
    public func retryLoad() async {
        guard let lastOpen else { return }
        await open(channelID: lastOpen.channelID, displayName: lastOpen.displayName, preservingPending: channelID == lastOpen.channelID, prepared: nil)
    }

    private func open(channelID: String?, displayName: String, preservingPending: Bool, prepared: ChatHistory?) async {
        flushDraftSaves()
        lastOpen = (channelID, displayName)
        isPreview = false
        let preservingTimeline = preservingPending && self.channelID == channelID
        generation += 1
        unreadThreads = [:]; unreadThreadChannel = nil; visibleThreadReply = nil
        queuedSends.removeAll(); autoRetryTask?.cancel(); autoRetryTask = nil; autoRetry = nil; networkFailedUploads = []
        threadPrefetches.values.forEach { $0.cancel() }; threadPrefetches = [:]
        threadPages = [:]; threadSubscriptions = [:]; threadSubscriptionPrefetches = []
        mutations = MessageMutations(); pendingPins = []
        let requestGeneration = generation
        let oldSubscription = subscriptionID
        subscriptionID = nil
        let preservedDraft = draft
        let preservedMessages = channelMessages
        let preservedCursor = delivery.cursor
        let preservedHasMore = hasMore
        let preservedHasNewer = hasNewer
        historyAnchorRequest += 1
        loadingNewer = false; jumpingToMessage = false
        if preservingTimeline {
            pendingReactions = [:]; reactionWorkers = []
            renderReactions()
            typingTask?.cancel(); typingIdleTask?.cancel(); typingExpiryTask?.cancel()
            typingTask = nil; typingIdleTask = nil; typingExpiryTask = nil
            typers = [:]; typingAuthors = []; typingActive = false; typingSent = false
            loadingOlder = false; olderError = nil; liveState = .disconnected
        } else {
            clearLocal(preservingPending: preservingPending)
        }
        adoptSavedDrafts()
        let restoredDraft = channelID.flatMap { drafts.removeValue(forKey: $0) } ?? ""
        if let channelID { restoreStagedFiles(channelID: channelID) }
        draftChannelID = channelID
        syncingDraft = true
        draft = preservingPending ? preservedDraft : restoredDraft
        syncingDraft = false
        self.restoredDraft = draft.isEmpty ? nil : draft
        // Prepared history is already loaded and authorized by navigation.
        // Show it immediately; obtaining a sending capability is not a new
        // history load (and must not flash the previous channel's title).
        if let prepared {
            self.channelID = prepared.channel?.id; spaceID = prepared.space?.id
            seedSnapshots(prepared.messages + prepared.pinnedMessages)
            pinSnapshots.replace(prepared.messages + prepared.pinnedMessages, cursor: prepared.cursor)
            forwardSnapshots.seed(prepared.messages + prepared.pinnedMessages)
            editSnapshots.seed(messages + pinnedMessages + prepared.messages + prepared.pinnedMessages)
            messages = prepared.messages.map { overlaySnapshots($0) }
            pinnedMessages = prepared.pinnedMessages.map { overlayPinned($0) }
            delivery.reset(cursor: prepared.cursor); hasMore = prepared.hasMore
            hasNewer = prepared.hasNewer
            windowStart = prepared.hasNewer ? prepared.messages.first?.seq : nil
            windowEnd = prepared.hasNewer ? prepared.messages.last?.seq : nil
            channelName = prepared.channel?.name ?? "general"
            spaceName = prepared.space?.name ?? "Caper"
        }
        loading = prepared == nil
        if let oldSubscription { await gateway.unsubscribe(oldSubscription) }
        guard generation == requestGeneration else { return }
        self.channelID = channelID
        loading = prepared == nil; error = nil; loadFailed = false; sessionError = nil
        do {
            async let sessionRequest = api.chatSession(name: displayName)
            let history: ChatHistory
            if let prepared { history = prepared }
            else { history = try await api.history(channelID: channelID) }
            // Web keeps the conversation when only the session fails, with Reconnect.
            let chatSession: ChatSession?
            var sessionFailure: String?
            do { chatSession = try await sessionRequest } catch {
                if let apiError = error as? APIError, [401, 403, 404].contains(apiError.status) { throw error }
                chatSession = nil
                sessionFailure = FriendlyError.message(for: error)
            }
            let signedIn = await api.isSignedIn
            // A late failure from a channel opened earlier never reaches the current one.
            guard self.channelID == channelID, generation == requestGeneration else { return }
            sessionError = sessionFailure
            canForward = signedIn
            let resolvedChannelID = history.channel?.id
            spaceID = history.space?.id
            self.channelID = resolvedChannelID
            let firstRefreshed = history.messages.first?.seq
            let canRetain = preservingTimeline && !preservedHasNewer && Self.refreshAccountsForMissingEvents(
                messages: history.messages,
                after: preservedCursor,
                through: history.cursor
            )
            if prepared == nil {
                // The latest history response is authoritative for the channel-wide
                // pin list. Older pagination responses are deliberately ignored.
                reactionSnapshots.seed(history.messages + history.pinnedMessages)
                pinSnapshots.replace(history.messages + history.pinnedMessages, cursor: history.cursor)
                forwardSnapshots.seed(history.messages + history.pinnedMessages)
                // Overflow requires fresh pages; never keep the resync flag latched.
                if editSnapshots.unseenOverflowed { editSnapshots.reset() }
                editSnapshots.seed(messages + pinnedMessages + history.messages + history.pinnedMessages)
                attachmentSnapshots.seed(history.pinnedMessages)
                let candidates = Dictionary((pinnedMessages + history.pinnedMessages).map { ($0.id, $0) }, uniquingKeysWith: { _, next in next })
                pinnedMessages = candidates.values.map { overlayPinned($0) }.filter { $0.pin != nil }
                    .sorted { (try? Sequence.compare($0.pinSeq ?? "0", $1.pinSeq ?? "0")) == .orderedDescending }
                messages = channelMessages
                threadOnlyRows = []
                if canRetain {
                    // Include HTTP confirmations received while refresh was pending.
                    merge(history.messages) // The refreshed representation wins overlapping IDs.
                } else {
                    // Preserve a newer reaction revision on overlapping rows, but
                    // discard snapshots for rows no longer in the fresh window.
                    seedSnapshots(history.messages)
                    messages = history.messages.map { overlaySnapshots($0) }
                    reactionSnapshots.reset(); attachmentSnapshots.reset(); callSnapshots.reset(); threadSummaries.reset()
                    seedSnapshots(messages + pinnedMessages)
                }
                delivery.reset(cursor: history.cursor, preservingPending: preservingPending)
                let retainedOlderPrefix = canRetain && firstRefreshed.map { first in
                    preservedMessages.contains { (try? Sequence.compare($0.seq, first)) == .orderedAscending }
                } == true
                hasMore = retainedOlderPrefix ? preservedHasMore : history.hasMore
                hasNewer = false; windowStart = nil; windowEnd = nil; focusedMessageID = nil
            }
            channelName = history.channel?.name ?? "general"
            spaceName = history.space?.name ?? "Caper"
            session = chatSession
            if CaperRuntime.isChatPreview("reaction-chips"), let ownID = chatSession?.author.id, !messages.isEmpty {
                let fixtureEmoji = ["👍", "❤️", "😂", "🎉", "🚀", "👀", "🔥", "✅", "👏", "🤔", "💯", "🙌", "😄", "🥳", "🤝", "✨", "💚", "😮", "🤯", "👩‍💻"]
                messages[0].reactions = fixtureEmoji.enumerated().map {
                    MessageReaction(emoji: $0.element, authorIds: $0.offset == 0 ? [ownID, "fixture-other"] : ["fixture-other"])
                }
                messages[0].reactionSeq = history.cursor
                if messages.count > 1 {
                    messages[1].reactions = []
                } else {
                    let source = messages[0]
                    messages.append(ChatMessage(id: "reaction-empty-fixture", channelId: source.channelId, seq: source.seq,
                                                author: source.author, content: ChatContent(version: 1, type: "text", text: "No reactions yet"),
                                                createdAt: source.createdAt, clientMessageId: "reaction-empty-fixture", reactions: [],
                                                reactionSeq: history.cursor))
                }
                reactionSnapshots.seed(messages)
            }
            guard let actualChannel = resolvedChannelID else { throw APIError(status: 502, message: "Couldn’t load messages. Try again.") }
            let newSubscription = await gateway.subscribeChat(channelID: actualChannel, after: delivery.cursor) { [weak self] event in
                self?.receive(event, generation: requestGeneration, channelID: actualChannel)
            }
            guard generation == requestGeneration, self.channelID == actualChannel else {
                await gateway.unsubscribe(newSubscription)
                return
            }
            subscriptionID = newSubscription
            if await gateway.connectionState() == .connected,
               generation == requestGeneration, self.channelID == actualChannel {
                receiveGatewayState(.connected, error: nil)
            }
            onReadCursor?()
            if threadRootID != nil { await loadThread() }
            if CaperRuntime.isChatPreview("chat-rejected") {
                let preview = delivery.begin(text: "Fixture message that was rejected")
                delivery.reject(id: preview.id)
                error = "Fixture rejection; no message was sent."
            }
        } catch {
            guard generation == requestGeneration else { return }
            if let apiError = error as? APIError, [401, 403, 404].contains(apiError.status) {
                clearLocal()
                discardStagedFiles(channelID: channelID)
                onAccessRevoked?(channelID)
            }
            self.error = FriendlyError.message(for: error)
            loadFailed = messages.isEmpty
        }
        if generation == requestGeneration { loading = false }
    }

    private static func refreshAccountsForMissingEvents(messages: [ChatMessage], after oldCursor: String, through newCursor: String) -> Bool {
        guard !messages.isEmpty, let cursorOrder = try? Sequence.compare(newCursor, oldCursor) else { return false }
        if cursorOrder == .orderedSame { return true }
        guard cursorOrder == .orderedDescending else { return false }

        let freshSequences = messages.map(\.seq).filter {
            (try? Sequence.compare($0, oldCursor)) == .orderedDescending &&
                (try? Sequence.compare($0, newCursor)) != .orderedDescending
        }.sorted { (try? Sequence.compare($0, $1)) == .orderedAscending }
        var accountedCursor = oldCursor
        for sequence in freshSequences {
            guard Sequence.isSuccessor(sequence, of: accountedCursor) else { return false }
            accountedCursor = sequence
        }
        return accountedCursor == newCursor
    }

    /// Web’s Reconnect.
    public func retrySession() async {
        guard let lastOpen, session == nil else { return }
        let requestGeneration = generation
        do {
            let chatSession = try await api.chatSession(name: lastOpen.displayName)
            guard generation == requestGeneration else { return }
            session = chatSession; sessionError = nil
        } catch {
            guard generation == requestGeneration else { return }
            sessionError = FriendlyError.message(for: error)
        }
    }

    public func loadOlder() async {
        guard !loading, !loadingOlder, hasMore, let channelID, let before = channelMessages.first?.seq else { return }
        let requestGeneration = generation
        let anchorRequest = historyAnchorRequest
        loadingOlder = true; olderError = nil
        defer { if generation == requestGeneration { loadingOlder = false } }
        do {
            let page = try await api.history(channelID: channelID, before: before)
            guard generation == requestGeneration, anchorRequest == historyAnchorRequest, self.channelID == channelID else { return }
            threadOnlyRows.subtract(page.messages.map(\.id))
            merge(page.messages)
            if windowStart != nil { windowStart = page.messages.first?.seq ?? windowStart }
            hasMore = page.hasMore
        } catch {
            guard generation == requestGeneration, anchorRequest == historyAnchorRequest, self.channelID == channelID else { return }
            if let apiError = error as? APIError, [401, 403, 404].contains(apiError.status) {
                discardStagedFiles(channelID: channelID)
                onAccessRevoked?(channelID)
                await stop()
                guard generation == requestGeneration + 1 else { return }
                self.error = FriendlyError.message(for: error)
            } else { olderError = FriendlyError.message(for: error) }
        }
    }

    public func closeThread() {
        flushDraftSaves()
        if composerFocusRoot != nil { composerFocusRequest = nil }
        threadRequest += 1; threadRootID = nil; threadLoading = false
    }

    static let jumpDeleted = "That message was deleted."

    public func goToMessage(_ message: ChatMessage) async -> Bool {
        await goToMessage(id: message.id, channelID: message.channelId, threadRootID: message.threadRootId)
    }

    public func goToReply(_ reference: MessageReply) async -> Bool {
        guard let channelID else { return false }
        return await goToMessage(id: reference.id, channelID: channelID, threadRootID: reference.threadRootId)
    }

    func goToMessage(id: String, channelID: String, threadRootID: String?) async -> Bool {
        guard !loading, !jumpingToMessage, channelID == self.channelID else { return false }
        // Already in the conversation (a reply's original a few rows up): just scroll to it.
        if threadRootID == nil, channelMessages.contains(where: { $0.id == id && !$0.isDeleted }) {
            jumpError = nil; closeThread()
            focusedMessageID = id; focusRevision += 1; focusedAt = Date()
            return true
        }
        let requestGeneration = generation
        historyAnchorRequest += 1
        let request = historyAnchorRequest
        jumpingToMessage = true; jumpError = nil
        loadingNewer = false; loadingOlder = false
        defer { if generation == requestGeneration && request == historyAnchorRequest { jumpingToMessage = false } }
        do {
            if let root = threadRootID {
                await openThread(root, around: id)
                guard generation == requestGeneration, request == historyAnchorRequest else { return false }
                if let error = threadError { throw APIError(status: 502, message: error) }
                guard threadMessages.contains(where: { $0.id == id }) else { return false }
                if threadMessages.contains(where: { $0.id == id && $0.isDeleted }) { throw APIError(status: 410, message: Self.jumpDeleted) }
            } else {
                let page = try await api.history(channelID: channelID, around: id)
                guard generation == requestGeneration, request == historyAnchorRequest else { return false }
                guard page.messages.contains(where: { $0.id == id }) else { throw APIError(status: 502, message: "Couldn’t open this message. Try again.") }
                // Deleted since the quote or pin was drawn: deleted rows aren't shown, so say so and stay put.
                if page.messages.contains(where: { $0.id == id && $0.isDeleted }) { throw APIError(status: 410, message: Self.jumpDeleted) }
                windowStart = page.messages.first?.seq; windowEnd = page.hasNewer ? page.messages.last?.seq : nil
                threadOnlyRows.subtract(page.messages.map(\.id)); merge(page.messages)
                hasMore = page.hasMore; hasNewer = page.hasNewer; closeThread()
            }
            focusedMessageID = id; focusRevision += 1; focusedAt = Date()
            return true
        } catch {
            if generation == requestGeneration && request == historyAnchorRequest { jumpError = FriendlyError.message(for: error) }
            return false
        }
    }

    public func loadNewer() async {
        guard hasNewer, !loadingNewer, let channelID, let after = channelMessages.last?.seq else { return }
        let requestGeneration = generation; let request = historyAnchorRequest
        loadingNewer = true
        defer { if generation == requestGeneration && request == historyAnchorRequest { loadingNewer = false } }
        do {
            let page = try await api.history(channelID: channelID, after: after)
            guard generation == requestGeneration, request == historyAnchorRequest else { return }
            threadOnlyRows.subtract(page.messages.map(\.id)); merge(page.messages)
            hasNewer = page.hasNewer; windowEnd = page.hasNewer ? page.messages.last?.seq ?? windowEnd : nil
        } catch {
            if generation == requestGeneration && request == historyAnchorRequest { self.error = FriendlyError.message(for: error) }
        }
    }

    /// Releases prefetched thread metadata and cancels in-flight prefetches for
    /// threads not currently open on screen.
    func trimIdleThreads() {
        let openRoot = threadRootID
        for (rootID, task) in threadPrefetches where rootID != openRoot {
            task.cancel()
        }
        if let openRoot {
            threadPrefetches = threadPrefetches.filter { $0.key == openRoot }
            threadPages = threadPages.filter { $0.key == openRoot }
        } else {
            threadPrefetches.removeAll(keepingCapacity: false)
            threadPages.removeAll(keepingCapacity: false)
        }
    }

    public func prefetchThread(_ rootID: String) {
        guard !rootID.isEmpty, let channelID else { return }
        let gen = generation
        if threadPages[rootID] == nil, threadPrefetches[rootID] == nil {
            threadPrefetches[rootID] = Task { [weak self] in
                defer { self?.threadPrefetches.removeValue(forKey: rootID) }
                guard let self else { return }
                do {
                    let page = try await self.api.thread(channelID: channelID, rootID: rootID, before: nil, after: nil, around: nil)
                    guard self.generation == gen, self.channelID == channelID else { return }
                    let loaded = Set(self.messages.map(\.id))
                    let rows = [page.root] + page.messages
                    self.threadOnlyRows.formUnion(rows.filter { $0.isChannelMessage && !loaded.contains($0.id) }.map(\.id))
                    self.merge(rows)
                    let before = page.messages.first?.seq
                    let after = page.messages.last?.seq
                    let hasNewer = page.hasNewer ?? false
                    if self.threadPages.count >= 24, self.threadPages[rootID] == nil { self.threadPages.removeAll() }
                    self.threadPages[rootID] = (page.hasMore, before, hasNewer, after, before, hasNewer ? after : nil)
                } catch {
                    // Hover prefetch failures stay silent; opening the thread retries explicitly.
                }
            }
        }
        if threadSubscriptions[rootID] == nil, threadSubscriptionPrefetches.insert(rootID).inserted {
            Task { [weak self] in
                defer { self?.threadSubscriptionPrefetches.remove(rootID) }
                guard let self else { return }
                if let sub = try? await self.api.threadSubscription(channelID: channelID, rootID: rootID),
                   self.generation == gen, self.channelID == channelID {
                    if self.threadSubscriptions.count >= 64, self.threadSubscriptions[rootID] == nil { self.threadSubscriptions.removeAll() }
                    self.threadSubscriptions[rootID] = sub
                    if self.threadRootID == rootID { self.threadSubscription = sub }
                }
            }
        }
    }

    public func openThread(_ rootID: String, around: String? = nil) async {
        guard around != nil || threadRootID != rootID else { return }
        flushDraftSaves()
        if composerFocusRoot != rootID { composerFocusRequest = nil }
        threadRequest += 1
        let openRequest = threadRequest; let gen = generation
        threadRootID = rootID; threadError = nil
        for file in threadAttachmentDrafts where file.needsUpload { retryAttachmentDraft(id: file.id) }
        var cached = around == nil ? threadPages[rootID] : nil
        threadBefore = cached?.before; threadHasMore = cached?.hasMore ?? false
        threadAfter = cached?.after; threadHasNewer = cached?.hasNewer ?? false
        threadWindowStart = cached?.windowStart; threadWindowEnd = cached?.windowEnd
        threadLoading = false
        threadSubscription = threadSubscriptions[rootID]
        threadSubscriptionSaving = false
        if threadSubscription == nil, let channelID, threadSubscriptionPrefetches.insert(rootID).inserted {
            Task { [weak self] in
                defer { self?.threadSubscriptionPrefetches.remove(rootID) }
                guard let self else { return }
                if let sub = try? await self.api.threadSubscription(channelID: channelID, rootID: rootID),
                   self.generation == gen, self.channelID == channelID {
                    if self.threadSubscriptions.count >= 64, self.threadSubscriptions[rootID] == nil { self.threadSubscriptions.removeAll() }
                    self.threadSubscriptions[rootID] = sub
                    if self.threadRootID == rootID { self.threadSubscription = sub }
                }
            }
        }
        if cached == nil, around == nil, let pending = threadPrefetches[rootID] {
            threadLoading = true
            await pending.value
            guard generation == gen, threadRootID == rootID, threadRequest == openRequest else { return }
            cached = threadPages[rootID]
            if let cached {
                threadBefore = cached.before; threadHasMore = cached.hasMore
                threadAfter = cached.after; threadHasNewer = cached.hasNewer
                threadWindowStart = cached.windowStart; threadWindowEnd = cached.windowEnd
                threadLoading = false
                return
            }
            threadLoading = false
        }
        if cached == nil { await loadThread(around: around) }
    }

    public func toggleThreadSubscription() {
        guard let rootID = threadRootID, let channelID, let current = threadSubscription, !threadSubscriptionSaving else { return }
        let next = current.isFollowing ? "muted" : "following"
        let gen = generation
        threadSubscriptionSaving = true
        Task { [weak self] in
            guard let self else { return }
            defer { if self.generation == gen, self.threadRootID == rootID { self.threadSubscriptionSaving = false } }
            if let updated = try? await self.api.setThreadSubscription(channelID: channelID, rootID: rootID, state: next),
               self.generation == gen, self.threadRootID == rootID {
                self.threadSubscriptions[rootID] = updated
                self.threadSubscription = updated
            }
        }
    }

    public func loadThread(older: Bool = false, newer: Bool = false, around: String? = nil) async {
        guard let rootID = threadRootID, let channelID else { return }
        threadRequest += 1
        let request = threadRequest; let channelGeneration = generation
        if !older && !newer {
            threadBefore = nil; threadAfter = nil; threadHasNewer = false
            threadWindowStart = nil; threadWindowEnd = nil
        }
        threadLoading = true; threadError = nil
        do {
            let page = try await api.thread(channelID: channelID, rootID: rootID, before: older ? threadBefore : nil, after: newer ? threadAfter : nil, around: around)
            guard request == threadRequest, generation == channelGeneration, threadRootID == rootID else { return }
            let loaded = Set(messages.map(\.id))
            let rows = [page.root] + page.messages
            threadOnlyRows.formUnion(rows.filter { $0.isChannelMessage && !loaded.contains($0.id) }.map(\.id))
            merge(rows)
            if !newer { threadHasMore = page.hasMore; threadBefore = page.messages.first?.seq ?? threadBefore; threadWindowStart = threadBefore }
            if !older { threadHasNewer = page.hasNewer ?? false; threadAfter = page.messages.last?.seq ?? threadAfter; threadWindowEnd = threadHasNewer ? threadAfter : nil }
            threadPages[rootID] = (threadHasMore, threadBefore, threadHasNewer, threadAfter, threadWindowStart, threadWindowEnd)
        } catch {
            guard request == threadRequest, generation == channelGeneration else { return }
            if let denied = error as? APIError, [401, 403, 404].contains(denied.status) {
                closeThread(); await retryLoad(); return
            }
            threadError = FriendlyError.message(for: error)
        }
        if request == threadRequest { threadLoading = false }
    }

    public func reply(to message: ChatMessage, inThread: Bool = false) {
        guard canInteract, delivery.pending == nil, message.channelId == channelID, !message.isDeleted else { return }
        guard !inThread || threadRootID != nil else { return }
        let root = inThread ? threadRootID : (message.isChannelMessage ? nil : message.threadRootId)
        replyTargets[root ?? "channel"] = MessageReply(message: message)
        composerFocusRoot = root; composerFocusRequest = UUID()
        if root == nil { closeThread() }
        if !inThread, let root {
            let request = composerFocusRequest
            Task {
                guard composerFocusRequest == request else { return }
                await openThread(root)
            }
        }
    }

    /// `gif` sends a KLIPY GIF as its own message: no text or files, and the
    /// composer's draft and staged files stay. Retries resend the pending GIF.
    public func send(inThread: Bool = false, retryPending: Bool = false, gif: ChatGif? = nil) async {
        if gif == nil, !retryPending, isEditing(inThread: inThread) {
            await saveComposerEdit(inThread: inThread)
            return
        }
        if sending, !retryPending, gif == nil, uploadSubmission == nil, !delivery.rejected,
           !queuedSends.contains(where: { $0.inThread == inThread && $0.threadRootID == (inThread ? threadRootID : nil) }),
           let channelID, !inThread || threadRootID != nil, hasSendableDraft(inThread: inThread) {
            // Never dropped: it goes, in order, once the message in flight is confirmed.
            queuedSends.append((inThread, channelID, inThread ? threadRootID : nil, generation))
            return
        }
        guard !sending, uploadSubmission == nil, !delivery.rejected else { return }
        guard !retryPending || delivery.pending != nil else { return }
        guard gif == nil || delivery.pending == nil else { return }
        guard let channelID else { error = "Not connected to chat. Reconnect, then send again."; return }
        let activeSession: ChatSession
        if let existing = session {
            activeSession = existing
        } else if !isPreview {
            let requestGeneration = generation
            let name = lastOpen?.displayName ?? "Guest"
            do {
                let recovered = try await api.chatSession(name: name)
                guard generation == requestGeneration, self.channelID == channelID else { return }
                session = recovered
                sessionError = nil
                activeSession = recovered
            } catch {
                guard generation == requestGeneration, self.channelID == channelID else { return }
                self.error = FriendlyError.message(for: error)
                return
            }
        } else {
            error = "Not connected to chat. Reconnect, then send again."
            return
        }
        let session = activeSession
        let rootID = inThread ? (retryPending ? delivery.pending?.threadRootId : threadRootID) : nil
        guard !inThread || rootID != nil else { return }
        if let pending = delivery.pending, pending.threadRootId != rootID { return }
        let text = gif != nil ? "" : inThread ? threadDraft : draft
        let target = composerTarget(inThread: inThread)
        var files = gif != nil ? [] : attachmentFiles(inThread: inThread)
        if delivery.pending == nil, gif == nil {
            // Match the disabled Send button when a hardware keyboard submits an empty draft.
            if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && files.isEmpty { return }
            if let validation = MessageValidation.error(for: text, attachmentCount: files.count) { error = validation; return }
            if files.contains(where: { $0.attachment == nil }) {
                let submission = UUID()
                let expectedGeneration = generation
                let expectedUploads = uploadGeneration
                let revision = composerRevision
                let broadcast = threadBroadcast
                let reply = replyTargets[rootID ?? "channel"]?.id
                let ids = files.map(\.id)
                uploadSubmission = submission; uploadSubmissionInThread = inThread
                defer { if uploadSubmission == submission { uploadSubmission = nil } }
                for file in files where file.error != nil { retryAttachmentDraft(id: file.id) }
                let tasks = files.compactMap { uploadTasks[$0.id] }
                for task in tasks { await task.value }
                guard !Task.isCancelled, uploadSubmission == submission, generation == expectedGeneration, uploadGeneration == expectedUploads,
                      self.channelID == channelID, self.session?.token == session.token,
                      composerTarget(inThread: inThread) == target, composerRevision == revision,
                      !inThread || (threadRootID == rootID && threadBroadcast == broadcast),
                      replyTargets[rootID ?? "channel"]?.id == reply,
                      delivery.pending == nil else { return }
                files = attachmentFiles(inThread: inThread)
                guard files.map(\.id) == ids, files.allSatisfy({ $0.attachment != nil }) else { return }
            }
        }
        let newSubmission = delivery.pending == nil
        // The pending row previews the local originals (which this device can
        // decode even when browsers cannot, e.g. HEIC) until the message is confirmed.
        let localAttachments: [ChatAttachment] = newSubmission ? files.compactMap { item in
            guard var attachment = item.attachment else { return nil }
            attachment.kind = item.kind
            attachment.status = .ready
            attachment.animated = false
            attachment.url = item.localURL.absoluteString
            attachment.previewUrl = nil
            attachment.spoiler = item.spoiler
            return attachment
        } : []
        // Removing a composer's card sends without previews (a retry keeps the command's choice).
        let removed = removedLink(inThread: inThread)
        let suppressEmbeds = removed != nil && LinkEmbeds.previewLink(in: text) == removed
        // The card already shown for this draft rides on the pending row, so it keeps its final height.
        let shownEmbeds = gif == nil && !suppressEmbeds && text == (inThread ? threadDraft : draft)
            ? draftLinkPreview(inThread: inThread).map { [$0] } ?? [] : []
        var command = delivery.begin(text: text, attachments: localAttachments, threadRootId: rootID, broadcast: inThread && threadBroadcast,
                                     replyTo: replyTargets[rootID ?? "channel"], gif: gif, suppressEmbeds: suppressEmbeds, embeds: shownEmbeds)
        if newSubmission {
            replyTargets[rootID ?? "channel"] = nil
            pendingDrafts = files
            pendingNeedsUpload = files.contains { $0.needsUpload }
            // Pending and processing rows retain originals from either composer.
            for item in files where item.localURL.isFileURL { if let id = item.attachment?.id { localAttachmentCopies[id] = item.localURL } }
            if gif != nil {
                // The draft and its files stay for the next message.
                if inThread { threadBroadcast = false }
            } else {
                if let target {
                    stagedFiles[target] = nil; attachmentNotices[target] = nil
                    // Before the text clears, so clearing both is one save.
                    if !files.isEmpty { filesEdited(target) }
                }
                // "Also send to channel" applies to one reply, so it resets with the draft.
                if inThread { threadDraft = ""; threadBroadcast = false } else {
                    draft = ""
                }
            }
        }
        let requestGeneration = generation
        sending = true; error = nil; sendUploadFailed = false; sendUploadNetworkFailure = false
        defer {
            sending = false
            sendQueuedIfReady()
            if delivery.pending == nil, self.channelID == channelID, generation == requestGeneration {
                if inThread, let rootID, threadHasNewer {
                    focusedMessageID = nil
                    Task { if self.channelID == channelID, generation == requestGeneration, threadRootID == rootID { await loadThread() } }
                } else if !inThread, hasNewer {
                    Task { if self.channelID == channelID, generation == requestGeneration { await retryLoad() } }
                }
            }
        }
        await gateway.reportActivity()
        do {
            var recovered = false
            let message: ChatMessage
            while true {
                if pendingNeedsUpload {
                    guard !pendingDrafts.isEmpty else { throw APIError(status: 502, message: "Failed to upload.") }
                    var attachments: [ChatAttachment] = []
                    for file in pendingDrafts {
                        var attachment = try await uploadAttachmentDraft(id: file.id)
                        attachment.kind = file.kind; attachment.status = .ready; attachment.animated = false
                        attachment.url = file.localURL.absoluteString; attachment.previewUrl = nil
                        attachment.spoiler = file.spoiler
                        attachments.append(attachment)
                    }
                    guard self.channelID == channelID,
                          let refreshed = delivery.replaceAttachments(id: command.id, attachments: attachments) else { return }
                    for file in pendingDrafts where file.localURL.isFileURL {
                        if let id = file.attachment?.id { localAttachmentCopies[id] = file.localURL }
                    }
                    command = refreshed; pendingNeedsUpload = false
                }
                do {
                    message = try await api.send(channelID: channelID, sessionToken: session.token, clientMessageID: command.id, text: command.text,
                                                 attachmentIDs: command.attachmentIDs, spoilerAttachmentIDs: command.attachments.filter(\.spoiler).map(\.id), threadRootId: command.threadRootId, broadcast: command.broadcast, replyToId: command.replyTo?.id,
                                                 gif: command.gif, suppressEmbeds: command.suppressEmbeds)
                    break
                } catch let refusal as APIError where refusal.status == 409 && refusal.code == "attachment_unavailable" {
                    guard self.channelID == channelID, delivery.pending?.id == command.id else { return }
                    pendingNeedsUpload = true
                    for index in pendingDrafts.indices { pendingDrafts[index].uploadedAt = .distantPast }
                    if recovered { throw APIError(status: 502, message: "Failed to upload.") }
                    recovered = true
                }
            }
            guard self.channelID == channelID,
                  generation == requestGeneration || delivery.pending?.id == command.id else { return }
            guard MessageValidation.acceptsResponse(message, channelID: channelID, command: command, authorID: session.author.id) else {
                throw APIError(status: 502, message: "Retry to make sure it arrives.")
            }
            merge([command.carryingEmbeds(message)]); delivery.confirmHTTP(id: command.id)
            releasePendingUploads()
            onMessageSent?()
        } catch {
            guard self.channelID == channelID,
                  generation == requestGeneration || delivery.pending?.id == command.id else { return }
            if delivery.pending?.id != command.id {
                self.error = nil
                return
            }
            if pendingNeedsUpload {
                sendUploadFailed = true; self.error = AttachmentMetadata.refusalMessage(for: error) ?? "Failed to upload."
                sendUploadNetworkFailure = NetworkFailure.isTransient(error)
                return
            }
            if let apiError = error as? APIError, [400, 404, 409, 413, 422].contains(apiError.status)
                || DirectMessageErrors.isRefusal(status: apiError.status, code: apiError.code) {
                delivery.reject(id: command.id)
                self.error = DirectMessageErrors.message(code: apiError.code) ?? FriendlyError.message(for: apiError)
                if apiError.code == "dm_blocked" { onDirectMessageBlocked?() }
            } else {
                self.error = FriendlyError.message(for: error)
                scheduleAutoRetry(commandID: command.id, inThread: command.threadRootId != nil)
            }
        }
    }

    /// The microphone records only where a voice message could be sent now:
    /// attachments are available and no other message is still pending.
    public func canRecordVoice(inThread: Bool = false) -> Bool {
        canAttach && canInteract && !sending && uploadSubmission == nil && delivery.pending == nil && !delivery.rejected
            && (!inThread || (threadRootID != nil && !threadLoading))
    }

    /// The microphone can stage a recording in this composer (the default,
    /// with "Send voice messages as soon as I stop recording" off): files can
    /// be attached here, no voice note is staged yet and there is room.
    public func canStageVoice(inThread: Bool = false) -> Bool {
        guard canAttach, canInteract, !inThread || (threadRootID != nil && !threadLoading) else { return false }
        let files = attachmentFiles(inThread: inThread)
        return VoiceMessage.canStage(staged: files.count, voiceStaged: files.contains(where: \.isVoice), limit: AttachmentPolicy.maxAttachments)
    }

    /// Stages a stopped recording among the composer's files, where it stays
    /// with the conversation's draft like any staged file and goes with the
    /// next Send (text, files and voice note in one message). Its `voice`
    /// upload starts now, so transcription starts before sending; Remove
    /// cancels the upload and deletes the recording.
    public func stageVoice(_ recording: VoiceRecording, inThread: Bool = false) {
        guard canStageVoice(inThread: inThread), let target = attachmentTarget(inThread: inThread),
              let prepared = PreparedAttachment.voice(recording) else {
            AttachmentStaging.remove(recording.fileURL)
            return
        }
        composerRevision += 1
        let id = UUID().uuidString
        draftChannels[id] = target.channelID
        var draft = AttachmentDraft(id: id, name: VoiceMessage.label, kind: .audio, localURL: recording.fileURL, sourceSize: prepared.byteSize)
        draft.preparing = false
        draft.storedSize = prepared.byteSize
        draft.voiceDurationMs = recording.durationMs
        draft.voiceWaveform = recording.waveform
        preparedUploads[id] = prepared
        stagedFiles[target, default: []].append(draft)
        if error == "Write a message first." || error == "Wait for files to finish uploading." { error = nil }
        let expected = uploadGeneration
        uploadTasks[id] = Task { [weak self] in
            guard let self else { return }
            do { _ = try await self.uploadAttachmentDraft(id: id) }
            catch {
                if !Task.isCancelled, self.uploadGeneration == expected {
                    self.uploadFailed(id, error)
                }
            }
            if !Task.isCancelled { self.uploadTasks[id] = nil }
        }
    }

    /// The words in a dictation recording (`POST /api/dictation`). Throws the
    /// reason to show; the recording file stays with the caller.
    public func dictate(_ recording: VoiceRecording) async throws -> String {
        let url = recording.fileURL
        let audio: Data
        do {
            audio = try await Task.detached(priority: .userInitiated) {
                try Data(contentsOf: url)
            }.value
        }
        catch { throw APIError(status: 400, message: VoiceMessage.recordingFailed) }
        do { return try await api.dictate(audio: audio, contentType: VoiceMessage.uploadContentType) }
        catch let error as APIError { throw APIError(status: error.status, message: VoiceMessage.dictationError(status: error.status)) }
        catch is CancellationError { throw CancellationError() }
        catch { throw APIError(status: 0, message: VoiceMessage.dictationError(status: nil)) }
    }

    /// Opens live dictation's socket (`/api/dictation/live`) for this account.
    var liveDictation: @Sendable () async -> (any GatewaySocket)? {
        let api = api
        return { await api.liveDictationSocket() }
    }

    /// Sends a recorded voice message on its own (the voice-message contract): the
    /// composer's text and files stay untouched, a reply target is honoured.
    /// The pending row appears at once with the local recording; the upload
    /// (`voice`, `durationMs`, `waveform`, no compression) and send then run
    /// through the same pending-delivery path as a re-uploaded message, so
    /// upload failures offer Retry and the completed description is what is sent.
    public func sendVoice(_ recording: VoiceRecording, inThread: Bool = false) async {
        if isEditing(inThread: inThread) {
            stageVoice(recording, inThread: inThread)
            return
        }
        guard canRecordVoice(inThread: inThread), let channelID, session != nil,
              let prepared = PreparedAttachment.voice(recording) else {
            AttachmentStaging.remove(recording.fileURL)
            return
        }
        let rootID = inThread ? threadRootID : nil
        let id = UUID().uuidString
        var draft = AttachmentDraft(id: id, name: VoiceMessage.storedName, kind: .audio, localURL: recording.fileURL, sourceSize: prepared.byteSize)
        draft.preparing = false
        draft.storedSize = prepared.byteSize
        preparedUploads[id] = prepared
        draftChannels[id] = channelID
        pendingDrafts = [draft]
        pendingNeedsUpload = true
        let key = rootID ?? "channel"
        _ = delivery.begin(text: "", attachments: [prepared.localVoiceAttachment(id: id)], threadRootId: rootID, broadcast: false,
                           replyTo: replyTargets[key])
        replyTargets[key] = nil
        await send(inThread: inThread, retryPending: true)
    }

    public func setReaction(messageID: String, emoji: String, active: Bool) async {
        guard !isPreview, let channelID, session != nil, !active || allows(Permission.addReactions) else { return }
        let requestGeneration = generation
        nextReactionIntent += 1
        pendingReactions[messageID, default: [:]][emoji] = PendingReaction(active: active, intent: nextReactionIntent)
        reactionErrors[messageID] = nil
        failedReactions[messageID] = nil
        renderReactions()
        guard !reactionWorkers.contains(messageID) else { return }
        reactionWorkers.insert(messageID)
        await savePendingReactions(messageID: messageID, channelID: channelID, generation: requestGeneration)
    }

    public func retryReaction(messageID: String) async {
        guard let failed = failedReactions[messageID] else { return }
        await setReaction(messageID: messageID, emoji: failed.emoji, active: failed.active)
    }

    /// A custom reaction's details for drawing and labels: the who-reacted
    /// list's (current name), else the snapshot's, else the picker catalog's.
    public func customEmoji(for message: ChatMessage, emoji: String) -> CustomEmoji? {
        guard CustomEmojiRules.isCustom(emoji) else { return nil }
        return reactorCache[message.id]?.list.reactions.first(where: { $0.emoji == emoji })?.custom
            ?? message.reactions?.first(where: { $0.emoji == emoji })?.custom
            ?? CustomEmojiCatalog.shared.custom(forKey: emoji)
    }

    /// What a chip's tooltip or the who-reacted sheet can show for `emoji`
    /// on `message` as currently displayed (including pending own changes).
    public func reactorsState(for message: ChatMessage, emoji: String, viewerID: String?) -> ReactorsState {
        let cached = reactorCache[message.id]
        if let list = cached?.list {
            guard let reaction = message.reactions?.first(where: { $0.emoji == emoji }) else { return .loaded([]) }
            if let people = list.people(for: reaction, viewer: reactorViewer(viewerID)) {
                let account = viewerProfile(), profiles = profileDirectory()
                return .loaded(people.map { person in
                    guard let account, person.id == account.id else { return profiles.apply(person) }
                    let picture = account.ownPicture(asset: person.avatarAsset, url: person.avatarUrl)
                    return ReactorPerson(id: person.id, username: account.username, displayName: account.displayName, avatarId: person.avatarId,
                                         avatarAsset: picture.asset, avatarUrl: picture.url)
                })
            }
        }
        // The snapshot already says who reacted. Name them from the people
        // this client knows (space members, message authors, you) at once,
        // instead of a count until the list loads.
        if let reaction = message.reactions?.first(where: { $0.emoji == emoji }),
           let people = knownReactors(reaction.authorIds, viewerID: viewerID) { return .loaded(people) }
        if reactorRequests[message.id] != nil { return .loading }
        if reactorFailures.contains(message.id) { return .failed }
        // Loaded at this revision yet someone is still unnamed: offer Retry
        // instead of waiting. A stale list is about to be refetched.
        if let cached, Self.reactorListIsCurrent(cached, for: message) { return .failed }
        return .loading
    }

    /// `ids` as people this client already has profiles for, in order, or
    /// nil when anyone is unknown (they left, or have not posted here).
    private func knownReactors(_ ids: [String], viewerID: String?) -> [ReactorPerson]? {
        let profiles = profileDirectory(), own = profileAuthor
        var authors: [String: ChatAuthor]?
        var people: [ReactorPerson] = []
        for id in ids {
            if let person = profiles[id] {
                people.append(ReactorPerson(id: id, username: person.username, displayName: person.displayName, avatarId: person.avatarId,
                                            avatarAsset: person.avatarAsset, avatarUrl: person.avatarUrl))
                continue
            }
            if authors == nil {
                authors = [:]
                for message in messageSnapshots where authors?[message.author.id] == nil { authors?[message.author.id] = message.author }
            }
            guard let author = id == viewerID && own?.id == id ? own : authors?[id] else { return nil }
            people.append(ReactorPerson(id: id, displayName: author.name, avatarId: author.avatarId,
                                        avatarAsset: author.avatarAsset, avatarUrl: author.avatarUrl))
        }
        return people
    }

    private static func reactorListIsCurrent(_ cached: (seq: String, list: ReactorList), for message: ChatMessage) -> Bool {
        let seq = message.reactionSeq ?? "0"
        return cached.seq == seq || cached.list.reactionSeq == seq
    }

    /// Loads who reacted unless the cached list was requested at the message's
    /// current reaction sequence and still names everyone on it. Uses account
    /// authorization only, so read-only previews work too.
    @discardableResult
    public func requestReactors(messageID: String, force: Bool = false) -> Task<Void, Never>? {
        guard let channelID, let message = messages.first(where: { $0.id == messageID }) else { return nil }
        let seq = message.reactionSeq ?? "0"
        if !force, let cached = reactorCache[messageID], Self.reactorListIsCurrent(cached, for: message),
           (message.reactions ?? []).allSatisfy({ cached.list.people(for: $0, viewer: reactorViewer(session?.author.id)) != nil }) {
            return nil
        }
        if reactorRequests[messageID]?.seq == seq { return nil }
        nextReactorRequest += 1
        let token = nextReactorRequest
        reactorRequests[messageID] = (seq, token)
        reactorFailures.remove(messageID)
        let requestGeneration = generation
        let api = self.api
        // Parity fixture chips carry local-only authors the fixture server
        // cannot name, so the fixture answers locally without a request.
        let fixture = CaperRuntime.isChatPreview("reaction-chips") ? fixtureReactors(for: message) : nil
        return Task { [weak self] in
            let result: Result<ReactorList, Error>
            if let fixture { result = .success(fixture) }
            else {
                do { result = .success(try await api.reactors(channelID: channelID, messageID: messageID)) }
                catch { result = .failure(error) }
            }
            self?.finishReactors(messageID: messageID, channelID: channelID, seq: seq, token: token,
                                 generation: requestGeneration, result: result)
        }
    }

    private func finishReactors(messageID: String, channelID: String, seq: String, token: Int,
                                generation requestGeneration: Int, result: Result<ReactorList, Error>) {
        guard reactorRequests[messageID]?.token == token else { return }
        reactorRequests[messageID] = nil
        guard generation == requestGeneration, self.channelID == channelID else { return }
        switch result {
        case .success(let list):
            // A slower response for an older revision must not replace a newer list.
            if let cached = reactorCache[messageID]?.list,
               (try? Sequence.compare(cached.reactionSeq, list.reactionSeq)) == .orderedDescending { return }
            if reactorCache[messageID] == nil, reactorCache.count >= 64, let oldest = reactorCache.keys.first {
                reactorCache.removeValue(forKey: oldest)
            }
            reactorCache[messageID] = (seq, list)
        case .failure:
            reactorFailures.insert(messageID)
        }
    }

    /// The viewer, named from the chat session when it is theirs, so an own
    /// reaction not yet in the fetched list still reads as "You".
    private func reactorViewer(_ id: String?) -> ReactorPerson? {
        guard let id else { return nil }
        guard let author = profileAuthor, author.id == id else { return ReactorPerson(id: id) }
        return ReactorPerson(id: id, displayName: author.name, avatarId: author.avatarId, avatarAsset: author.avatarAsset, avatarUrl: author.avatarUrl)
    }

    private func fixtureReactors(for message: ChatMessage) -> ReactorList {
        let own = session?.author
        let groups: [ReactorGroup] = (message.reactions ?? []).map { reaction -> ReactorGroup in
            ReactorGroup(emoji: reaction.emoji, authors: reaction.authorIds.map { id -> ReactorPerson in
                if let own, id == own.id { return ReactorPerson(id: id, displayName: own.name, avatarId: own.avatarId) }
                if id == "fixture-other" {
                    return ReactorPerson(id: id, username: "fixture_other", displayName: "TEST FIXTURE Other", avatarId: 31)
                }
                return ReactorPerson(id: id)
            })
        }
        return ReactorList(messageId: message.id, reactionSeq: message.reactionSeq ?? "0", reactions: groups)
    }

    public func setPin(messageID: String, active: Bool) async {
        guard !isPreview, let channelID, let session, !pendingPins.contains(messageID), allows(Permission.pinMessages) else { return }
        guard let message = (messages + pinnedMessages).first(where: { $0.id == messageID }) else { return }
        pendingPins.insert(messageID); pinErrors[messageID] = nil
        failedPinActions[messageID] = nil
        let requestGeneration = generation
        mutations.pins[messageID] = MessageMutations.PinIntent(message: message,
            pin: active ? MessagePin(author: session.author, createdAt: CaperDates.formatISO8601(Date())) : nil)
        defer { if generation == requestGeneration { pendingPins.remove(messageID); mutations.pins[messageID] = nil } }
        do {
            let event = try await api.setPin(channelID: channelID, messageID: messageID, sessionToken: session.token, active: active)
            guard generation == requestGeneration, self.channelID == channelID else { return }
            applyPin(event.message)
        } catch {
            guard generation == requestGeneration, self.channelID == channelID else { return }
            let apiError = error as? APIError
            // Only actual channel revocation or sign-out drops the channel;
            // missing PIN_MESSAGES (403) or a just-deleted message (404) stays inline.
            if let apiError,
               (apiError.status == 401 || (apiError.status == 404 && apiError.message == "channel not found")),
               !DirectMessageErrors.isRefusal(status: apiError.status, code: apiError.code) {
                onAccessRevoked?(channelID); await stop(); return
            }
            failedPinActions[messageID] = active
            pinErrors[messageID] = DirectMessageErrors.message(code: apiError?.code)
                ?? (apiError.map { FriendlyError.message(for: $0) })
                ?? "Couldn’t \(active ? "pin" : "unpin") message. Try again."
        }
    }

    public func retryPin(messageID: String) async {
        guard let active = failedPinActions[messageID] else { return }
        await setPin(messageID: messageID, active: active)
    }

    public func forwardDestinations() async throws -> [ForwardDestination] { try await api.forwardDestinations() }

    public func forward(message: ChatMessage, destinationID: String, key: String, text: String) async throws {
        let requestGeneration = generation
        guard await api.isSignedIn else { throw APIError(status: 401, message: "Sign in required.") }
        let capability: ChatSession
        if let session { capability = session }
        else {
            capability = try await api.chatSession(name: "Forward")
            guard generation == requestGeneration else { throw CancellationError() }
            session = capability
        }
        guard !capability.author.isGuest else { throw APIError(status: 401, message: "Sign in required.") }
        let accepted = try await api.forward(source: message, destinationID: destinationID, sessionToken: capability.token, clientMessageID: key, text: text)
        guard generation == requestGeneration else { return }
        if channelID == destinationID { merge([accepted]) }
    }

    public func forwardedConversation(message: ChatMessage, before: String? = nil) async throws -> ForwardConversationHistory {
        try await api.forwardedConversation(message: message, before: before)
    }

    @discardableResult public func discardRejected(edit: Bool = false) -> Bool {
        let root = delivery.pending?.threadRootId
        let target = channelID.flatMap { channel in attachmentAccessIDs[channel].map { AttachmentTarget(channelID: channel, threadRootID: root, accessID: $0) } }
        let textEmpty = root.map { (threadDrafts[$0] ?? "").isEmpty } ?? draft.isEmpty
        guard !sending, delivery.rejected,
              !edit || (textEmpty && (target.flatMap { stagedFiles[$0] } ?? []).isEmpty) else { return false }
        let reference = delivery.pending?.replyTo
        let broadcast = delivery.pending?.broadcast ?? false
        let attachments = delivery.pending?.attachmentIDs ?? []
        guard let text = delivery.discardRejected() else { return false }
        // Only definitively rejected sends may be discarded.
        for id in attachments {
            localAttachmentCopies[id] = nil
        }
        if edit {
            if let target {
                stagedFiles[target] = pendingDrafts
                if !pendingDrafts.isEmpty { filesEdited(target) }
            }
            if let root {
                threadDrafts[root] = text; threadBroadcasts[root] = broadcast
                if let draftChannelID {
                    threadDraftChannels[root] = draftChannelID
                    draftEdited(DraftKey(channelID: draftChannelID, threadRootID: root), persist: false)
                }
                saveDrafts()
            } else { draft = text }
            replyTargets[root ?? "channel"] = reference
        } else {
            pendingDrafts.forEach { abandon($0) }
        }
        releasePendingUploads(keepingDrafts: edit)
        error = nil
        // A draft queued behind the refused message goes now.
        sendQueuedIfReady()
        return true
    }

    /// The channel draft's first link that will get a card, while signed in
    /// (guests and previews get none). The composer reloads its card when this changes.
    public var composerPreviewLink: String? { draftPreviewLink(inThread: false) }
    /// The same for either composer: the thread's reads the open thread's draft.
    public func draftPreviewLink(inThread: Bool) -> String? {
        guard !isEditing(inThread: inThread), canInteract, currentAuthor?.isGuest == false else { return nil }
        return LinkEmbeds.previewLink(in: inThread ? threadDraft : draft)
    }

    /// The card shown above the channel composer, if the current first link has one.
    public var composerLinkPreview: ChatEmbed? { draftLinkPreview(inThread: false) }
    public func draftLinkPreview(inThread: Bool) -> ChatEmbed? {
        guard let link = draftPreviewLink(inThread: inThread), link != removedLink(inThread: inThread),
              let shown = inThread ? threadShownPreview : shownPreview, shown.url == link else { return nil }
        return shown.embed
    }

    /// The composer's ×: the message is sent with `suppressEmbeds` while this link stays first.
    public func removeComposerLinkPreview(inThread: Bool = false) {
        if !inThread { removedPreviewLink = composerPreviewLink }
        else if let threadRootID { removedThreadPreviewLinks[threadRootID] = draftPreviewLink(inThread: true) }
    }

    /// Fetches the first link's card after 400 ms of quiet typing (or right
    /// away when `immediate` is set while preloading a restored draft).
    public func loadComposerLinkPreview(inThread: Bool = false, immediate: Bool = false) async {
        guard let link = draftPreviewLink(inThread: inThread), link != removedLink(inThread: inThread) else { return }
        if (inThread ? threadShownPreview : shownPreview)?.url == link { return }
        if !immediate { try? await Task.sleep(for: .milliseconds(400)) }
        guard !Task.isCancelled, draftPreviewLink(inThread: inThread) == link else { return }
        let embed = (try? await api.embedPreview(url: link)) ?? nil
        guard !Task.isCancelled, draftPreviewLink(inThread: inThread) == link else { return }
        if inThread { threadShownPreview = (url: link, embed: embed) } else { shownPreview = (url: link, embed: embed) }
    }

    /// Typing follows edits, not a draft restored on opening its conversation.
    public func draftChanged(_ value: String) {
        if isEditing(inThread: false) { return }
        if let restored = restoredDraft {
            restoredDraft = nil
            if value == restored { return }
        }
        setTyping(!value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
    }

    public func setTyping(_ active: Bool) {
        typingIdleTask?.cancel()
        typingActive = active
        if active {
            typingIdleTask = Task { [weak self] in
                try? await Task.sleep(for: .milliseconds(500))
                guard !Task.isCancelled else { return }
                await MainActor.run { self?.setTyping(false) }
            }
        }
        flushTyping()
    }

    public func stop(discardingDrafts: Bool = false) async {
        generation += 1
        let oldSubscription = subscriptionID
        subscriptionID = nil
        clearLocal()
        if discardingDrafts {
            // Logout: another account on this device must never see them.
            draftPersistTask?.cancel(); draftPersistTask = nil; draftPersistDirty = false; lastDraftPersist = nil
            if let draftsAccountID { SavedDrafts.remove(accountID: draftsAccountID, defaults: draftDefaults) }
            draftsAccountID = nil; draftChannelID = nil
            drafts = [:]; threadDrafts = [:]; threadBroadcasts = [:]
            resetDraftSync()
            discardStagedFiles(keepingUploads: true)
            scheduledMessages = []; loadedTimeZones = nil; timeZonesLoad = nil
            scheduleInRecipientZone = false; scheduleNotice = nil; scheduledEpoch += 1
        } else if draftPersistDirty {
            persistDraftsNow()
        }
        if let oldSubscription { await gateway.unsubscribe(oldSubscription) }
    }

    /// The generation `receive` currently accepts (tests deliver gateway events with it).
    var eventGeneration: Int { generation }

    func receive(_ event: [String: Any], generation eventGeneration: Int, channelID eventChannelID: String) {
        guard generation == eventGeneration, channelID == eventChannelID else { return }
        guard let type = event["type"] as? String else { return }
        if type == "subscription.error", let status = event["status"] as? Int, [401, 403, 404].contains(status) {
            clearLocal()
            error = (event["error"] as? String).map {
                FriendlyError.message(for: GatewayFailure(status: status, message: $0, code: nil))
            } ?? "Channel access ended."
            discardStagedFiles(channelID: eventChannelID)
            onAccessRevoked?(eventChannelID)
            return
        }
        // The gateway gave up on this feed after retrying: reload history and
        // subscribe again, as web does, instead of going quiet.
        if type == "subscription.error" {
            requestResync(generation: eventGeneration, channelID: eventChannelID)
            return
        }
        if type == "typing.updated",
           event["channelId"] as? String == eventChannelID,
           let rawAuthor = event["author"],
           let data = try? JSONSerialization.data(withJSONObject: rawAuthor),
           let author = try? Self.eventDecoder.decode(ChatAuthor.self, from: data),
           let typing = event["typing"] as? Bool,
           let revision = event["revision"] as? String {
            receiveTyping(author: author, typing: typing, revision: revision)
            return
        }
        if type == "message.reactions" {
            guard let data = try? JSONSerialization.data(withJSONObject: event),
                  let reactionEvent = try? Self.eventDecoder.decode(MessageReactionsEvent.self, from: data),
                  reactionEvent.isValid, reactionEvent.channelId == eventChannelID,
                  delivery.receive(seq: reactionEvent.seq) else {
                requestResync(generation: eventGeneration, channelID: eventChannelID)
                return
            }
            applyReactions(reactionEvent)
            onReadCursor?()
            if reactionSnapshots.unseenOverflowed {
                requestResync(generation: eventGeneration, channelID: eventChannelID)
                return
            }
            if let subscriptionID {
                let cursor = delivery.cursor
                Task { await gateway.updateCursor(subscription: subscriptionID, after: cursor) }
            }
            return
        }
        if type == "message.attachments" {
            guard let data = try? JSONSerialization.data(withJSONObject: event),
                  let attachmentsEvent = try? Self.eventDecoder.decode(MessageAttachmentsEvent.self, from: data),
                  attachmentsEvent.isValid, attachmentsEvent.channelId == eventChannelID,
                  delivery.receive(seq: attachmentsEvent.seq) else {
                requestResync(generation: eventGeneration, channelID: eventChannelID)
                return
            }
            applyAttachments(attachmentsEvent)
            onReadCursor?()
            if attachmentSnapshots.unseenOverflowed {
                requestResync(generation: eventGeneration, channelID: eventChannelID)
                return
            }
            if let subscriptionID {
                let cursor = delivery.cursor
                Task { await gateway.updateCursor(subscription: subscriptionID, after: cursor) }
            }
            return
        }
        if type == "message.call" {
            guard let data = try? JSONSerialization.data(withJSONObject: event),
                  let callEvent = try? Self.eventDecoder.decode(MessageCallEvent.self, from: data),
                  callEvent.isValid, callEvent.channelId == eventChannelID,
                  delivery.receive(seq: callEvent.seq) else {
                requestResync(generation: eventGeneration, channelID: eventChannelID)
                return
            }
            applyCall(callEvent)
            onReadCursor?()
            if let subscriptionID {
                let cursor = delivery.cursor
                Task { await gateway.updateCursor(subscription: subscriptionID, after: cursor) }
            }
            return
        }
        if type == "message.edited" {
            guard let message = EditEvent.message(event, channelID: eventChannelID),
                  let seq = message.editSeq, delivery.receive(seq: seq) else {
                requestResync(generation: eventGeneration, channelID: eventChannelID); return
            }
            if !applyEditSnapshot(message) {
                requestResync(generation: eventGeneration, channelID: eventChannelID); return
            }
            onReadCursor?()
            if let subscriptionID {
                let cursor = delivery.cursor
                Task { await gateway.updateCursor(subscription: subscriptionID, after: cursor) }
            }
            return
        }
        if type == "message.pin" {
            guard let data = try? JSONSerialization.data(withJSONObject: event),
                  let pinEvent = try? Self.eventDecoder.decode(MessagePinEvent.self, from: data), pinEvent.isValid,
                  pinEvent.channelId == eventChannelID, delivery.receive(seq: pinEvent.seq) else {
                requestResync(generation: eventGeneration, channelID: eventChannelID); return
            }
            applyPin(pinEvent.message)
            onReadCursor?()
            if let subscriptionID {
                let cursor = delivery.cursor
                Task { await gateway.updateCursor(subscription: subscriptionID, after: cursor) }
            }
            return
        }
        if type == "message.forward" {
            guard let data = try? JSONSerialization.data(withJSONObject: event),
                  let update = try? Self.eventDecoder.decode(MessageForwardEvent.self, from: data), update.isValid,
                  update.channelId == eventChannelID, delivery.receive(seq: update.seq) else {
                requestResync(generation: eventGeneration, channelID: eventChannelID); return
            }
            forwardSnapshots.seed([update.message])
            if let index = messageSnapshots.lastIndex(where: { $0.id == update.message.id }) {
                let updated = forwardSnapshots.overlay(messageSnapshots[index])
                if updated != messageSnapshots[index] {
                    messageSnapshots[index] = updated
                }
            }
            if let index = pinnedMessageSnapshots.lastIndex(where: { $0.id == update.message.id }) {
                let updated = forwardSnapshots.overlay(pinnedMessageSnapshots[index])
                if updated != pinnedMessageSnapshots[index] {
                    pinnedMessageSnapshots[index] = updated
                }
            }
            onReadCursor?()
            if let subscriptionID {
                let cursor = delivery.cursor
                Task { await gateway.updateCursor(subscription: subscriptionID, after: cursor) }
            }
            return
        }
        if type == "attachment.progress" {
            // Ephemeral and unsequenced, like typing: never a resync.
            if event["channelId"] as? String == eventChannelID { receiveAttachmentProgress(event) }
            return
        }
        if type == "message.embeds" {
            // Unsequenced like progress: a malformed frame is dropped, never a resync.
            if let update = MessageEmbedsEvent(event), update.channelId == eventChannelID { applyEmbeds(update) }
            return
        }
        if type == "message.created", let raw = event["message"], let data = try? JSONSerialization.data(withJSONObject: raw), let message = try? Self.eventDecoder.decode(ChatMessage.self, from: data) {
            guard message.channelId == eventChannelID,
                  event["seq"] as? String == message.seq,
                  message.content.version == 1, message.content.type == "text" else {
                requestResync(generation: eventGeneration, channelID: eventChannelID)
                return
            }
            if delivery.receive(seq: message.seq) {
                // Our pending send confirmed here keeps its composer card too.
                let ownPending = message.author.id == session?.author.id ? delivery.pending : nil
                merge([ownPending?.carryingEmbeds(message) ?? message])
                onReadCursor?()
                if message.threadRootId == delivery.pending?.threadRootId,
                   message.replyTo?.id == delivery.pending?.replyTo?.id,
                   (message.broadcast ?? false) == (delivery.pending?.broadcast ?? false),
                   delivery.confirmGateway(clientMessageID: message.clientMessageId, authorID: message.author.id, ownAuthorID: session?.author.id) {
                    error = nil
                    releasePendingUploads()
                    onMessageSent?()
                    sendQueuedIfReady()
                }
                if let subscriptionID {
                    let cursor = delivery.cursor
                    Task { await gateway.updateCursor(subscription: subscriptionID, after: cursor) }
                }
            } else { requestResync(generation: eventGeneration, channelID: eventChannelID) }
        } else if type == "ready", let next = event["cursor"] as? String {
            if next != delivery.cursor {
                requestResync(generation: eventGeneration, channelID: eventChannelID)
            } else if delivery.pending == nil, error == FriendlyError.serverErrors["messages unavailable"] {
                error = nil
            }
        }
        else if type == "resync_required" { requestResync(generation: eventGeneration, channelID: eventChannelID) }
    }

    private func requestResync(generation expectedGeneration: Int, channelID expectedChannelID: String) {
        let preview = isPreview
        let name = session?.author.name ?? "Guest"
        error = "Messages changed while reconnecting. Refreshing…"
        Task { [weak self] in
            guard let self, self.generation == expectedGeneration, self.channelID == expectedChannelID else { return }
            if preview {
                do {
                    let history = try await self.api.history(channelID: expectedChannelID)
                    guard self.generation == expectedGeneration, self.channelID == expectedChannelID, self.isPreview else { return }
                    await self.preview(history: history)
                } catch {
                    guard self.generation == expectedGeneration, self.channelID == expectedChannelID, self.isPreview else { return }
                    self.error = FriendlyError.message(for: error)
                }
            } else {
                await self.open(channelID: expectedChannelID, displayName: name, preservingPending: true, prepared: nil)
            }
        }
    }

    /// Keeps the open conversation's unsent text so returning to it restores it.
    private func stashDraft() {
        guard let draftChannelID else { return }
        drafts[draftChannelID] = draft.isEmpty ? nil : draft
    }

    /// The signed-in account's saved drafts, read once per account.
    private func adoptSavedDrafts() {
        guard let account = viewerAccountID(), account != draftsAccountID else { return }
        let saved = SavedDrafts.load(accountID: account, defaults: draftDefaults)
        draftsAccountID = account
        drafts = saved.conversations; threadDrafts = saved.threads
        resetDraftSync()
        threadDraftChannels = saved.threadChannels ?? [:]
        draftSync.dirty = Set((saved.dirty ?? []).map { DraftKey(id: $0) }.filter { !$0.channelID.isEmpty })
    }

    /// Persists device drafts to UserDefaults, throttling rapid keystrokes to
    /// 350 ms while flushing immediately on the leading edge, clears, channel
    /// switches, sends, and backgrounding.
    private func saveDrafts(immediate: Bool = false) {
        guard draftsAccountID != nil else { return }
        if immediate || lastDraftPersist.map({ ContinuousClock.now - $0 >= .milliseconds(350) }) ?? true {
            persistDraftsNow()
            return
        }
        draftPersistDirty = true
        draftPersistTask?.cancel()
        draftPersistTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(350))
            guard !Task.isCancelled else { return }
            self?.persistDraftsNow()
        }
    }

    private func persistDraftsNow() {
        draftPersistTask?.cancel()
        draftPersistTask = nil
        draftPersistDirty = false
        guard let draftsAccountID else { return }
        lastDraftPersist = .now
        SavedDrafts.save(SavedDrafts(conversations: deviceConversationDrafts(), threads: threadDrafts, threadChannels: threadDraftChannels,
                                     dirty: draftSync.dirty.map(\.id)),
                         accountID: draftsAccountID, defaults: draftDefaults)
    }

    /// Conversation drafts as the device keeps them: the open one's is `draft`.
    private func deviceConversationDrafts() -> [String: String] {
        var conversations = drafts
        if let draftChannelID { conversations[draftChannelID] = draft }
        return conversations
    }

    private func resetDraftSync() {
        draftSaveTimers.values.forEach { $0.cancel() }
        draftSaveTimers = [:]; draftSync = DraftSync(); threadDraftChannels = [:]
        draftPersistTask?.cancel(); draftPersistTask = nil; draftPersistDirty = false; lastDraftPersist = nil
        draftEpoch += 1
    }

    /// This device's copy of a draft.
    private func draftText(_ key: DraftKey) -> String {
        if let root = key.threadRootID { return threadDrafts[root] ?? "" }
        return key.channelID == draftChannelID ? draft : drafts[key.channelID] ?? ""
    }

    /// Rule 1: an edit here marks the draft dirty and saves it a second after
    /// typing stops; clearing it (a send, or deleting everything) saves at once.
    private func draftEdited(_ key: DraftKey, persist: Bool = true) {
        guard draftsAccountID != nil else { return }
        if draftSync.dirty.insert(key).inserted && persist { saveDrafts() }
        draftSaveTimers.removeValue(forKey: key)?.cancel()
        if draftText(key).isEmpty { saveDraft(key); return }
        draftSaveTimers[key] = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled else { return }
            self?.saveDraft(key)
        }
    }

    /// Saves every draft still waiting out its second: leaving a conversation
    /// or thread, and going to the background.
    public func flushDraftSaves() {
        if draftPersistDirty { persistDraftsNow() }
        lastDraftPersist = nil
        for key in Array(draftSaveTimers.keys) { saveDraft(key) }
    }

    /// One save per draft at a time, in order. A failed save stays dirty and
    /// goes again with the next edit or reload (reconnect).
    private func saveDraft(_ key: DraftKey) {
        draftSaveTimers.removeValue(forKey: key)?.cancel()
        guard draftsAccountID != nil, draftSync.dirty.contains(key) else { return }
        if draftSync.saving.contains(key) { draftSync.again.insert(key); return }
        draftSync.saving.insert(key); draftSync.again.remove(key)
        let content = draftContent(key), epoch = draftEpoch, api = self.api
        Task { [weak self] in
            let saved = try? await api.saveDraft(channelID: key.channelID, threadRootID: key.threadRootID, text: content.text,
                                                 attachmentIDs: content.attachmentIDs, spoilerAttachmentIDs: content.spoilerAttachmentIDs)
            guard let self, self.draftEpoch == epoch else { return }
            self.draftSync.saving.remove(key)
            let unchanged = self.draftContent(key) == content
            if let saved {
                // A save that left files out learns them from its response.
                if self.draftSync.saved(saved, unchanged: unchanged), let files = saved.attachments { self.applyServerFiles(files, to: key) }
                if unchanged { self.saveDrafts() }
            } else if unchanged {
                self.draftSync.again.remove(key)
            }
            if self.draftSync.again.contains(key) { self.saveDraft(key) }
        }
    }

    /// Rule 2: a server draft (`draft.updated` or `GET`) replaces this
    /// device's copy unless it is dirty or not newer than the last one applied.
    /// On screen, the composer shows it without a typing indicator.
    public func receiveServerDraft(_ server: ServerDraft) {
        adoptSavedDrafts()
        guard draftsAccountID != nil, draftSync.accept(server) else { return }
        let key = server.key, text = server.text
        if let edit = composerEdit, key.channelID == channelID, (key.threadRootID ?? "channel") == edit.targetKey {
            return
        }
        syncingDraft = true
        defer { syncingDraft = false }
        if let attachments = server.attachments { applyServerFiles(attachments, to: key) }
        guard draftText(key) != text else { return }
        if let root = key.threadRootID {
            threadDraftChannels[root] = key.channelID
            if root == threadRootID { threadDraft = text }
            else { threadDrafts[root] = text.isEmpty ? nil : text; saveDrafts() }
        } else if key.channelID == draftChannelID {
            // SwiftUI's composer reports every change to `draftChanged`; this one is no edit.
            restoredDraft = text.isEmpty ? nil : text
            draft = text
        } else {
            drafts[key.channelID] = text.isEmpty ? nil : text; saveDrafts()
        }
    }

    /// `GET /api/drafts` once the profiles feed is live (startup and every
    /// reconnect): applies what changed elsewhere (rule 2), then saves device
    /// drafts the server lacks (rule 3) and any still dirty.
    public func reloadServerDrafts() async {
        adoptSavedDrafts()
        guard draftsAccountID != nil else { return }
        let epoch = draftEpoch
        guard let server = try? await api.drafts(), draftEpoch == epoch else { return }
        server.forEach { receiveServerDraft($0) }
        var device: [DraftKey: String] = [:]
        for (channel, text) in deviceConversationDrafts() { device[DraftKey(channelID: channel, threadRootID: nil)] = text }
        for (root, text) in threadDrafts { if let channel = threadDraftChannels[root] { device[DraftKey(channelID: channel, threadRootID: root)] = text } }
        let missing = DraftSync.deviceOnly(device, server: server)
        if !missing.isSubset(of: draftSync.dirty) { draftSync.dirty.formUnion(missing); saveDrafts() }
        for key in draftSync.dirty { saveDraft(key) }
    }

    // MARK: Scheduled messages

    /// The open conversation's pending and failed scheduled messages, soonest first.
    public var scheduledHere: [ScheduledMessage] {
        guard let channelID else { return [] }
        return scheduledMessages.filter { $0.channelId == channelID }
    }

    /// The open conversation's readers by time zone, once loaded.
    public var conversationTimeZones: ConversationTimeZones? {
        guard let loadedTimeZones, loadedTimeZones.channelID == channelID else { return nil }
        return loadedTimeZones.value
    }

    /// The clock button stays visible beside the conversation's composer for
    /// signed-in accounts, disabled until there is something to send.
    public var showsSchedule: Bool {
        !isEditing(inThread: false) && !isPreview && channelID != nil && session?.author.isGuest == false
    }

    /// Scheduling needs something to send and waits for staged files to finish uploading.
    public var canSchedule: Bool {
        showsSchedule && hasSendableDraft(inThread: false) && !scheduling && attachmentFiles().allSatisfy { $0.attachment != nil }
    }

    /// Loads who the open conversation reaches by time zone, at most once a
    /// minute per conversation; the menu reads `conversationTimeZones`.
    public func loadConversationTimeZones() async {
        guard let channelID, !isPreview else { return }
        if let last = timeZonesLoad, last.channelID == channelID, Date().timeIntervalSince(last.at) < 60 { return }
        timeZonesLoad = (channelID, Date())
        let epoch = scheduledEpoch
        guard let zones = try? await api.conversationTimeZones(channelID: channelID), scheduledEpoch == epoch else { return }
        // Each conversation starts on your own time.
        if loadedTimeZones?.channelID != channelID { scheduleInRecipientZone = false }
        loadedTimeZones = (channelID, zones)
    }

    /// The Schedule message picker for the open conversation, now.
    public func scheduleMenu(now: Date = Date(), viewer: TimeZone = .current) -> ScheduleMenu {
        ScheduleMenu.build(now: now, viewer: viewer, zones: conversationTimeZones, recipientTime: scheduleInRecipientZone)
    }

    /// Schedules the conversation composer's text and staged files (as a
    /// reply when one is set) for `date`, picked in `zone`, with the
    /// conversation's chat token. Then the composer, its synced draft and its
    /// reply clear (its uploads stay staged for the scheduled message) and
    /// the list above the composer opens on it (`scheduledFromComposer`).
    /// Errors are a send's, to show in place.
    public func schedule(at date: Date, zone: TimeZone) async throws {
        guard !scheduling else { return }
        guard let channelID, let session, showsSchedule else { throw UserFacingError(message: "Not connected to chat. Reconnect, then try again.") }
        guard hasSendableDraft(inThread: false) else { throw UserFacingError(message: "Type a message or attach a file to schedule.") }
        if let problem = ScheduleTime.problem(date, now: Date()) { throw UserFacingError(message: problem) }
        let files = attachmentFiles()
        guard files.allSatisfy({ $0.attachment != nil }) else { throw UserFacingError(message: "Wait for your files to finish uploading.") }
        let text = draft, target = composerTarget(), expected = generation, reply = replyTargets["channel"]?.id
        let ids = files.compactMap { $0.attachment?.id }
        let spoilers = files.filter(\.spoiler).compactMap { $0.attachment?.id }
        // Removing the composer's card schedules it without previews, as a send.
        let removed = removedLink(inThread: false)
        let suppressEmbeds = removed != nil && LinkEmbeds.previewLink(in: text) == removed
        scheduling = true
        defer { scheduling = false }
        let scheduled = try await api.scheduleMessage(channelID: channelID, sessionToken: session.token,
                                                      clientMessageID: UUID().uuidString.lowercased(), text: text,
                                                      attachmentIDs: ids, spoilerAttachmentIDs: spoilers, suppressEmbeds: suppressEmbeds,
                                                      replyToID: reply, sendAt: date, timeZone: zone.identifier)
        receiveScheduled(scheduled)
        scheduledFromComposer += 1
        // Cleared only while the composer still holds what was scheduled.
        guard generation == expected, self.channelID == channelID, draft == text, composerTarget() == target,
              attachmentFiles().map(\.id) == files.map(\.id), replyTargets["channel"]?.id == reply else { return }
        replyTargets["channel"] = nil
        if let target, !files.isEmpty {
            stagedFiles[target] = nil; attachmentNotices[target] = nil
            // Before the text clears, so clearing both is one save.
            filesEdited(target)
            // Local copies go; the uploads stay staged for the scheduled message.
            for file in files { abandon(file, keepingUpload: true) }
        }
        draft = ""
    }

    /// Who a message in `channelID` reaches by time zone, for the forward
    /// picker's one destination; nil when it can't load.
    func timeZones(of channelID: String) async -> ConversationTimeZones? {
        try? await api.conversationTimeZones(channelID: channelID)
    }

    /// Schedules a forward of `message` into `destinationID` for `date`,
    /// picked in `zone`, with `text` as its note and `key` as its retry key,
    /// with the chat token a forward is sent with.
    func scheduleForward(message: ChatMessage, destinationID: String, key: String, text: String, at date: Date, zone: TimeZone) async throws {
        if let problem = ScheduleTime.problem(date, now: Date()) { throw UserFacingError(message: problem) }
        let requestGeneration = generation, epoch = scheduledEpoch
        guard await api.isSignedIn else { throw APIError(status: 401, message: "Sign in required.") }
        let capability: ChatSession
        if let session { capability = session }
        else {
            capability = try await api.chatSession(name: "Forward")
            guard generation == requestGeneration else { throw CancellationError() }
            session = capability
        }
        guard !capability.author.isGuest else { throw APIError(status: 401, message: "Sign in required.") }
        let scheduled = try await api.scheduleMessage(channelID: destinationID, sessionToken: capability.token, clientMessageID: key,
                                                      text: text, attachmentIDs: [], spoilerAttachmentIDs: [], suppressEmbeds: false,
                                                      forwarding: message, sendAt: date, timeZone: zone.identifier)
        guard scheduledEpoch == epoch else { return }
        receiveScheduled(scheduled)
    }

    func showScheduleNotice(_ text: String) {
        let token = UUID()
        scheduleNoticeToken = token; scheduleNotice = text
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(4))
            guard let self, self.scheduleNoticeToken == token else { return }
            self.scheduleNotice = nil
        }
    }

    /// `scheduled.updated` (and every response): upserts by ID; sent and
    /// canceled ones leave the list.
    public func receiveScheduled(_ message: ScheduledMessage) {
        scheduledMessages = ScheduledList.upsert(message, into: scheduledMessages)
    }

    /// `GET /api/scheduled-messages` once the profiles feed is live (startup
    /// and every reconnect): the feed has no replay.
    public func reloadScheduledMessages() async {
        let epoch = scheduledEpoch
        guard let list = try? await api.scheduledMessages(), scheduledEpoch == epoch else { return }
        scheduledMessages = ScheduledList.sorted(list.filter(\.isListed))
    }

    /// Send now: moved to the current time (a failed one goes pending again).
    public func sendScheduledNow(_ message: ScheduledMessage) async throws {
        receiveScheduled(try await api.rescheduleMessage(id: message.id, sendAt: Date(), timeZone: message.timeZone))
    }

    public func reschedule(_ message: ScheduledMessage, to date: Date, zone: TimeZone) async throws {
        if let problem = ScheduleTime.problem(date, now: Date()) { throw UserFacingError(message: problem) }
        receiveScheduled(try await api.rescheduleMessage(id: message.id, sendAt: date, timeZone: zone.identifier))
    }

    /// Delete (after asking): canceled, it leaves the list.
    public func deleteScheduled(_ message: ScheduledMessage) async throws {
        receiveScheduled(try await api.cancelScheduledMessage(id: message.id))
    }

    /// Edit: new text in place, keeping its time and status; the response
    /// replaces it. A blank text needs files, or is a forward's note.
    public func editScheduled(_ message: ScheduledMessage, text: String) async throws {
        guard message.canSave(text: text) else { throw UserFacingError(message: "Write a message, or delete it.") }
        receiveScheduled(try await api.editScheduledMessage(id: message.id, text: text))
    }

    /// Send now's question when the open conversation is a one-to-one DM
    /// whose recipient has Do Not Disturb on; nil sends without asking.
    public func sendNowNotice(_ message: ScheduledMessage, now: Date = Date(), zone: TimeZone = .current) -> String? {
        guard message.channelId == channelID, let name = conversationTimeZones?.pausedRecipient else { return nil }
        return ScheduleTime.sendNowNotice(name: name, message: message, now: now, in: zone)
    }

    private func draftContent(_ key: DraftKey) -> DraftContent {
        guard draftSync.filesKnown.contains(key) else { return DraftContent(text: draftText(key), attachmentIDs: nil, spoilerAttachmentIDs: nil) }
        let files = DraftSync.fileIDs(syncedFiles(key))
        return DraftContent(text: draftText(key), attachmentIDs: files.ids, spoilerAttachmentIDs: files.spoilers)
    }

    /// A draft's staged files, open or not.
    private func syncedFiles(_ key: DraftKey) -> [AttachmentDraft] {
        guard let access = attachmentAccessIDs[key.channelID] else { return [] }
        return stagedFiles[AttachmentTarget(channelID: key.channelID, threadRootID: key.threadRootID, accessID: access)] ?? []
    }

    private func stagedTarget(_ id: String) -> AttachmentTarget? {
        stagedFiles.first(where: { $0.value.contains(where: { $0.id == id }) })?.key
    }

    /// Rule 4: a server draft's files replace a composer's (open or not) as
    /// `DraftSync.mergeFiles` says; tiles it no longer lists go as Remove does.
    private func applyServerFiles(_ attachments: [ChatAttachment], to key: DraftKey) {
        let local = syncedFiles(key)
        guard !(local.isEmpty && attachments.isEmpty) else { return }
        let access = attachmentAccessIDs[key.channelID] ?? UUID()
        attachmentAccessIDs[key.channelID] = access
        let target = AttachmentTarget(channelID: key.channelID, threadRootID: key.threadRootID, accessID: access)
        let merged = DraftSync.mergeFiles(local: local, server: attachments)
        guard merged.files != local else { return }
        stagedFiles[target] = merged.files.isEmpty ? nil : merged.files
        composerRevision += 1
        // Not cancelled: the device that sent or removed it may still be
        // sending it, and unsent files expire on the server anyway.
        for file in merged.dropped { abandon(file, keepingUpload: true) }
    }

    /// Rule 4: a file finishing its upload, removed, re-marked or edited
    /// changes the synced draft like typing.
    private func filesEdited(_ target: AttachmentTarget) {
        guard !syncingDraft else { return }
        if composerEdit != nil, stashedEditTarget == target { return }
        let key = DraftKey(channelID: target.channelID, threadRootID: target.threadRootID)
        draftSync.filesKnown.insert(key)
        if let root = target.threadRootID { threadDraftChannels[root] = target.channelID }
        draftEdited(key)
    }

    /// Edit (or a preview) on a synced tile: downloads its file from the
    /// signed URL first, so the editor opens a local copy as for a file picked
    /// here. Returns the tile once it has one; a failed download shows the
    /// tile's failure state, whose Retry downloads again.
    public func prepareSyncedFile(id: String) async -> AttachmentDraft? {
        guard let draft = stagedDraft(id) else { return nil }
        guard draft.synced, draft.original == nil else { return draft }
        guard syncedDownloads[id] == nil, let attachment = draft.attachment,
              let url = attachment.url.flatMap({ URL(string: $0) }) else { return nil }
        updateDraft(id) { $0.error = nil }
        let expected = uploadGeneration, name = attachment.name, contentType = attachment.contentType
        let download = Task { try await AttachmentStaging.download(url, name: name, contentType: contentType) }
        syncedDownloads[id] = download
        let result = await download.result
        syncedDownloads[id] = nil
        func current() -> AttachmentDraft? {
            guard uploadGeneration == expected, let latest = stagedDraft(id), latest.synced, latest.original == nil else { return nil }
            return latest
        }
        switch result {
        case .failure:
            if current() != nil, !download.isCancelled { updateDraft(id) { $0.error = "Couldn’t download this file. Try again." } }
            return nil
        case .success(let file):
            var editable = false
            if current()?.editable == true { editable = await AttachmentPreparer.canEdit(file) }
            guard current() != nil else { AttachmentStaging.remove(file.url); return nil }
            updateDraft(id) { $0.original = file; $0.localURL = file.url; $0.editable = editable; $0.error = nil }
            return stagedDraft(id)
        }
    }

    /// Returns a reopened conversation's staged files, renewing any that
    /// failed or expired while it was closed.
    private func restoreStagedFiles(channelID: String) {
        let files = stagedFiles.filter { $0.key.channelID == channelID }.values.flatMap { $0 }
        for file in files where file.needsUpload && preparedUploads[file.id] != nil { retryAttachmentDraft(id: file.id) }
    }

    /// Parked drafts count: their uploads carry on so a restore finds them ready.
    private func hasDraft(_ id: String) -> Bool {
        pendingDrafts.contains(where: { $0.id == id })
            || stagedFiles.values.contains(where: { $0.contains(where: { $0.id == id }) })
            || parkedDraft(id) != nil
    }

    private func parkedDraft(_ id: String) -> AttachmentDraft? { parkedFiles.values.first { $0.draft.id == id }?.draft }

    /// Hides a removed draft. One from the photo library (unedited, not a voice
    /// note) is parked for `removalGrace` with its upload running; anything
    /// else is released at once.
    private func park(_ draft: AttachmentDraft, target: AttachmentTarget) {
        guard let source = draft.source, !draft.edit.isEdited, !draft.isVoice else { abandon(draft); return }
        let key = ParkedAttachment(target: target, source: source)
        releaseParked { $0 == key }
        parkedFiles[key] = (draft, Task { [weak self] in
            try? await Task.sleep(for: Self.removalGrace)
            // A restore or release cancelled this timer; the key may hold a newer park.
            guard !Task.isCancelled else { return }
            self?.releaseParked { $0 == key }
        })
    }

    private func releaseParked(where matches: (ParkedAttachment) -> Bool) {
        for key in parkedFiles.keys where matches(key) {
            guard let parked = parkedFiles.removeValue(forKey: key) else { continue }
            parked.timer.cancel(); abandon(parked.draft)
        }
    }

    /// Gives up staged files that can no longer be sent: on sign-out, or for a
    /// conversation whose access ended. Sign-out keeps ready uploads on the
    /// server, where the synced draft may list them for the next sign-in.
    private func discardStagedFiles(channelID: String? = nil, keepingUploads: Bool = false) {
        let targets = stagedFiles.keys.filter { channelID == nil || $0.channelID == channelID }
        for target in targets {
            for var draft in stagedFiles.removeValue(forKey: target) ?? [] {
                if keepingUploads, draft.attachment != nil { draft.synced = true }
                abandon(draft)
            }
        }
        releaseParked { channelID == nil || $0.target.channelID == channelID }
        attachmentNotices = attachmentNotices.filter { channelID != nil && $0.key.channelID != channelID }
        if let channelID { attachmentAccessIDs[channelID] = nil } else { attachmentAccessIDs = [:]; uploadGeneration += 1 }
    }

    private func abandon(_ draft: AttachmentDraft, keepingUpload: Bool = false) {
        uploadTasks[draft.id]?.cancel()
        uploadTasks[draft.id] = nil
        syncedDownloads.removeValue(forKey: draft.id)?.cancel()
        preparedUploads[draft.id] = nil
        draftChannels[draft.id] = nil
        // Never a file another device picked: its draft may still list it.
        if !draft.synced, !keepingUpload, let asset = draft.attachment?.id { Task { await api.cancelAsset(id: asset) } }
        AttachmentStaging.remove(draft.localURL)
        if let original = draft.original { AttachmentStaging.remove(original.url) }
        if let preview = draft.editPreviewURL { AttachmentStaging.remove(preview) }
    }

    private func clearLocal(preservingPending: Bool = false) {
        cancelEditing()
        uploadSubmission = nil
        unreadThreads = [:]; unreadThreadChannel = nil; visibleThreadReply = nil
        queuedSends.removeAll(); autoRetryTask?.cancel(); autoRetryTask = nil; autoRetry = nil; networkFailedUploads = []
        stashDraft()
        typingTask?.cancel(); typingIdleTask?.cancel(); typingExpiryTask?.cancel()
        typingTask = nil; typingIdleTask = nil; typingExpiryTask = nil
        typers = [:]; typingAuthors = []; typingActive = false; typingSent = false
        delivery.reset(preservingPending: preservingPending)
        reactionSnapshots.reset(); attachmentSnapshots.reset(); callSnapshots.reset(); pendingReactions = [:]; reactionWorkers = []; reactionErrors = [:]; failedReactions = [:]
        embedSnapshots.reset()
        if !preservingPending { shownPreview = nil; removedPreviewLink = nil; threadShownPreview = nil; removedThreadPreviewLinks = [:] }
        if !preservingPending {
            pendingDrafts.forEach { AttachmentStaging.remove($0.localURL) }
            releasePendingUploads()
            localAttachmentCopies.values.forEach { AttachmentStaging.remove($0) }
            localAttachmentCopies = [:]
        }
        attachmentProgress = [:]
        urlRefreshTask?.cancel(); urlRefreshTask = nil; urlRefreshQueue = []; urlRefreshAttempts = [:]
        reactorCache = [:]; reactorRequests = [:]; reactorFailures = []
        pinSnapshots.reset(); pinnedMessages = []; pendingPins = []; pinErrors = [:]
        forwardSnapshots.reset()
        mutations = MessageMutations()
        canForward = false; forwardTarget = nil; forwardConversationTarget = nil
        editSnapshots.reset(); threadSummaries.reset()
        failedPinActions = [:]
        closeThread()
        threadPrefetches.values.forEach { $0.cancel() }; threadPrefetches = [:]
        threadPages = [:]; threadSubscriptions = [:]; threadSubscriptionPrefetches = []; threadOnlyRows = []
        replyTargets = [:]
        composerFocusRequest = nil; composerFocusRoot = nil
        isPreview = false
        syncingDraft = true
        session = nil; channelID = nil; spaceID = nil; messages = []; draft = ""; hasMore = false
        syncingDraft = false
        hasNewer = false; loadingNewer = false; windowStart = nil; windowEnd = nil
        focusedMessageID = nil; jumpingToMessage = false; jumpError = nil; historyAnchorRequest += 1
        channelName = "general"; spaceName = "Caper"; error = nil
        loadingOlder = false; olderError = nil
        loading = false; sending = false; liveState = .disconnected
    }

    /// Parses a canonical non-negative base-10 sequence without allocating a
    /// `String` to check for leading zeroes or signs.
    private static func canonicalSeq(_ seq: String) -> UInt64? {
        let bytes = seq.utf8
        guard let first = bytes.first else { return nil }
        if first == 48 { return bytes.count == 1 ? 0 : nil }
        guard first >= 49 && first <= 57 else { return nil }
        var value = UInt64(first - 48)
        for byte in bytes.dropFirst() {
            guard byte >= 48 && byte <= 57 else { return nil }
            let (multiplied, overflow1) = value.multipliedReportingOverflow(by: 10)
            if overflow1 { return nil }
            let (added, overflow2) = multiplied.addingReportingOverflow(UInt64(byte - 48))
            if overflow2 { return nil }
            value = added
        }
        return value
    }

    private static func compareSeq(_ lhs: String, _ rhs: String) -> ComparisonResult? {
        if let a = canonicalSeq(lhs), let b = canonicalSeq(rhs) {
            if a < b { return .orderedAscending }
            if a > b { return .orderedDescending }
            return .orderedSame
        }
        return try? Sequence.compare(lhs, rhs)
    }

    private func merge(_ incoming: [ChatMessage]) {
        if incoming.count == 1, let single = incoming.first,
           single.threadRootId == nil, single.thread == nil,
           !single.isDeleted, (single.revision ?? 1) == 1,
           pendingReactions[single.id]?.isEmpty ?? true,
           !messageSnapshots.contains(where: { $0.id == single.id }),
           !pinnedMessageSnapshots.contains(where: { $0.id == single.id }),
           messageSnapshots.last.map({ Self.compareSeq($0.seq, single.seq) == .orderedAscending }) ?? true {
            seedSnapshots(incoming)
            pinSnapshots.seed(incoming)
            forwardSnapshots.seed(incoming)
            editSnapshots.seed(incoming)
            messageSnapshots.append(overlaySnapshots(single))
            return
        }
        seedSnapshots(incoming)
        pinSnapshots.seed(incoming)
        forwardSnapshots.seed(incoming)
        editSnapshots.seed(messages + pinnedMessages + incoming)
        var byID = Dictionary(uniqueKeysWithValues: messages.map { ($0.id, $0) })
        let summaries = threadSummaries.newest(among: messages + incoming)
        for message in incoming {
            var next = overlaySnapshots(message)
            // A copy of the same revision without cards (a late send response) keeps the ones shown.
            if next.content.embeds == nil, !next.isDeleted, let existing = byID[message.id],
               (existing.revision ?? 1) == (next.revision ?? 1), let embeds = existing.content.embeds {
                next.content.embeds = embeds
            }
            byID[message.id] = next
        }
        byID = byID.mapValues { message in
            var updated = overlaySnapshots(message)
            updated.thread = summaries[message.threadRootId ?? message.id]
            return updated
        }
        // Parse each sequence once, not twice per comparison: this runs for every
        // incoming message over all loaded history. A value that is not a
        // canonical sequence keeps the full comparison.
        let keyed = byID.values.map { message -> (UInt64?, ChatMessage) in
            (Self.canonicalSeq(message.seq), message)
        }
        messages = keyed.sorted { left, right in
            if let a = left.0, let b = right.0 { return a < b }
            return (try? Sequence.compare(left.1.seq, right.1.seq)) == .orderedAscending
        }.map(\.1)
        renderReactions()
    }

    private func applyPin(_ message: ChatMessage) {
        editSnapshots.seed(messages + pinnedMessages + [message])
        seedSnapshots([message])
        guard pinSnapshots.apply(message) else { renderReactions(); return }
        messages = messages.map { attachmentSnapshots.overlay(editSnapshots.overlay(pinSnapshots.overlay($0))) }
        pinnedMessages.removeAll { $0.id == message.id }
        let updated = overlayPinned(message)
        if updated.pin != nil {
            pinnedMessages.append(updated)
            pinnedMessages.sort { (try? Sequence.compare($0.pinSeq ?? "0", $1.pinSeq ?? "0")) == .orderedDescending }
        }
        renderReactions()
    }

    private func seedSnapshots(_ incoming: [ChatMessage]) {
        reactionSnapshots.seed(incoming)
        attachmentSnapshots.seed(incoming)
        callSnapshots.seed(incoming)
    }

    /// Every per-message snapshot over a timeline row. Attachments go last so
    /// an edit or forward overlay never restores an older attachment state.
    private func overlaySnapshots(_ message: ChatMessage) -> ChatMessage {
        // Link previews go after edits: they belong to the revision the edit overlay settles on.
        let overlaid = attachmentSnapshots.overlay(forwardSnapshots.overlay(editSnapshots.overlay(pinSnapshots.overlay(reactionSnapshots.overlay(message)))))
        // An ended call wins over a copy that still shows it open.
        return callSnapshots.overlay(embedSnapshots.overlay(overlaid))
    }

    /// Pinned-list rows: the same snapshots as timeline rows, so pinned
    /// copies show current reactions and files too.
    private func overlayPinned(_ message: ChatMessage) -> ChatMessage {
        overlaySnapshots(message)
    }

    /// Replaces a message's attachments when the event is newer than its
    /// `attachmentsSeq`, then drops progress and local copies for files that
    /// are no longer processing.
    private func applyAttachments(_ event: MessageAttachmentsEvent) {
        guard attachmentSnapshots.apply(messageID: event.messageId, seq: event.seq, attachments: event.attachments) else { return }
        renderReactions()
        pinnedMessages = pinnedMessages.map { attachmentSnapshots.overlay($0) }
        for attachment in event.attachments where attachment.status != .processing || attachment.unavailable {
            attachmentProgress[attachment.id] = nil
            if let local = localAttachmentCopies.removeValue(forKey: attachment.id) { AttachmentStaging.remove(local) }
        }
    }

    /// A call record's call ended: replaces only its `call`. A record not
    /// loaded is ignored; its history page carries the final state.
    private func applyCall(_ event: MessageCallEvent) {
        let loaded = messageSnapshots.contains { $0.id == event.messageId && $0.call != nil }
            || pinnedMessageSnapshots.contains { $0.id == event.messageId && $0.call != nil }
        guard loaded, callSnapshots.apply(messageID: event.messageId, call: event.call) else { return }
        if let index = messageSnapshots.firstIndex(where: { $0.id == event.messageId }) {
            messageSnapshots[index] = callSnapshots.overlay(messageSnapshots[index])
        }
        if let index = pinnedMessageSnapshots.firstIndex(where: { $0.id == event.messageId }) {
            pinnedMessageSnapshots[index] = callSnapshots.overlay(pinnedMessageSnapshots[index])
        }
    }

    /// Link previews for one revision; any other revision is ignored. A message
    /// not loaded yet takes them when it merges (`embedSnapshots`).
    private func applyEmbeds(_ event: MessageEmbedsEvent) {
        guard embedSnapshots.apply(event) else { return }
        if let index = messageSnapshots.firstIndex(where: { $0.id == event.messageId }) {
            messageSnapshots[index] = embedSnapshots.overlay(messageSnapshots[index])
        }
        if let index = pinnedMessageSnapshots.firstIndex(where: { $0.id == event.messageId }) {
            pinnedMessageSnapshots[index] = embedSnapshots.overlay(pinnedMessageSnapshots[index])
        }
    }

    private func receiveAttachmentProgress(_ event: [String: Any]) {
        guard let attachmentID = event["attachmentId"] as? String, APIClient.validAssetID(attachmentID),
              let messageID = event["messageId"] as? String, !messageID.isEmpty,
              let percent = (event["percent"] as? NSNumber)?.doubleValue, percent.isFinite else { return }
        // Only files still shown as processing; a late frame after "ready" is dropped.
        guard let message = messages.first(where: { $0.id == messageID }) ?? pinnedMessages.first(where: { $0.id == messageID }),
              message.content.attachments?.contains(where: { $0.id == attachmentID && $0.status == .processing }) == true else { return }
        attachmentProgress[attachmentID] = Int(min(100, max(0, percent)).rounded())
    }

    /// The original this device uploaded, while the server still processes it.
    public func localCopy(for attachmentID: String) -> URL? { localAttachmentCopies[attachmentID] }
    private func applyReactions(_ event: MessageReactionsEvent) {
        guard reactionSnapshots.apply(messageID: event.messageId, seq: event.seq, reactions: event.reactions) else { return }
        updateReactions(for: event.messageId)
    }

    private func projectReactions(_ message: ChatMessage, authorID: String?) -> ChatMessage {
        var result = attachmentSnapshots.overlay(reactionSnapshots.overlay(message))
        guard let authorID, let pending = pendingReactions[message.id], !pending.isEmpty else { return result }
        var reactions = result.reactions ?? []
        for (emoji, intent) in pending {
            if let index = reactions.firstIndex(where: { $0.emoji == emoji }) {
                var authors = reactions[index].authorIds.filter { $0 != authorID }
                if intent.active { authors.append(authorID) }
                // Keep a custom emoji's picture from the snapshot.
                if authors.isEmpty { reactions.remove(at: index) }
                else { reactions[index] = MessageReaction(emoji: emoji, authorIds: authors, custom: reactions[index].custom) }
            } else if intent.active {
                // A group this choice starts takes a custom emoji's picture from the picker's catalog.
                reactions.append(MessageReaction(emoji: emoji, authorIds: [authorID],
                                                 custom: CustomEmojiCatalog.shared.custom(forKey: emoji)))
            }
        }
        result.reactions = reactions
        return result
    }

    /// Updates only the single affected message (and pinned copy, if any) instead
    /// of remapping the full timeline and pinned lists on every reaction event.
    private func updateReactions(for messageID: String) {
        let authorID = session?.author.id
        if let index = messageSnapshots.firstIndex(where: { $0.id == messageID }) {
            let updated = projectReactions(messageSnapshots[index], authorID: authorID)
            if updated != messageSnapshots[index] {
                messageSnapshots[index] = updated
            }
        }
        if let index = pinnedMessageSnapshots.firstIndex(where: { $0.id == messageID }) {
            let updated = projectReactions(pinnedMessageSnapshots[index], authorID: authorID)
            if updated != pinnedMessageSnapshots[index] {
                pinnedMessageSnapshots[index] = updated
            }
        }
    }

    private func renderReactions() {
        let authorID = session?.author.id
        messages = messages.map { projectReactions($0, authorID: authorID) }
        pinnedMessages = pinnedMessages.map { projectReactions($0, authorID: authorID) }
    }

    private func savePendingReactions(messageID: String, channelID: String, generation requestGeneration: Int) async {
        defer { if generation == requestGeneration { reactionWorkers.remove(messageID) } }
        while generation == requestGeneration, self.channelID == channelID,
              let session, let pending = pendingReactions[messageID],
              let (emoji, desired) = pending.min(by: { $0.value.intent < $1.value.intent }) {
            do {
                let event = try await api.setReaction(channelID: channelID, messageID: messageID,
                                                      sessionToken: session.token, emoji: emoji, active: desired.active)
                guard generation == requestGeneration, self.channelID == channelID else { return }
                _ = reactionSnapshots.apply(messageID: event.messageId, seq: event.seq, reactions: event.reactions)
                if pendingReactions[messageID]?[emoji] == desired {
                    pendingReactions[messageID]?[emoji] = nil
                }
                if desired.active { reactionAdded() }
                if pendingReactions[messageID]?.isEmpty == true { pendingReactions[messageID] = nil }
                renderReactions()
            } catch {
                guard generation == requestGeneration, self.channelID == channelID else { return }
                let apiError = error as? APIError
                // Only actual channel revocation or sign-out drops the channel;
                // missing ADD_REACTIONS (403) or a just-deleted message (404) stays inline.
                if let apiError,
                   (apiError.status == 401 || (apiError.status == 404 && apiError.message == "channel not found")),
                   !DirectMessageErrors.isRefusal(status: apiError.status, code: apiError.code) {
                    onAccessRevoked?(channelID)
                    await stop()
                    return
                }
                if pendingReactions[messageID]?[emoji] == desired {
                    pendingReactions[messageID]?[emoji] = nil
                    if pendingReactions[messageID]?.isEmpty == true { pendingReactions[messageID] = nil }
                    reactionErrors[messageID] = DirectMessageErrors.message(code: apiError?.code)
                        ?? (apiError?.code == "emoji_unavailable" ? CustomEmojiRules.unavailableMessage : nil) ?? "Couldn’t save reaction. Retry."
                    failedReactions[messageID] = (emoji, desired.active)
                    renderReactions()
                }
            }
        }
    }

    // MARK: Attachments

    func receiveProfileMessage(_ message: ChatMessage) {
        if channelID == message.channelId { merge([message]) }
    }

    /// Uploads are optional server configuration; only a successful usage
    /// response enables the attach control.
    public func checkUploadAvailability() async {
        // A cancelled check (switching conversations) is superseded, not an answer.
        defer { if !Task.isCancelled { uploadsChecked = true } }
        do {
            let usage = try await api.assetUsage()
            attachmentCompression = usage.compression
            uploadsEnabled = true
        } catch {
            uploadsEnabled = false
        }
    }

    /// GIFs are optional server configuration (`KLIPY_APP_KEY`) and need an
    /// account. An answer is kept per account token, rechecked after 15 minutes.
    public func checkKlipyAvailability() async {
        guard let token = await api.authorizationToken() else { klipy = nil; klipyAnswer = nil; return }
        if let answer = klipyAnswer, answer.token == token, Date().timeIntervalSince(answer.at) < 15 * 60 { return }
        do {
            let configuration = try await api.klipyConfiguration()
            guard !Task.isCancelled, await api.authorizationToken() == token else { return }
            klipy = configuration.isValid ? configuration : nil
            klipyAnswer = (token, Date())
        } catch let refusal as APIError where [401, 403, 404].contains(refusal.status) {
            klipy = nil
            klipyAnswer = (token, Date())
        } catch {
            // Offline or a server error: keep what we knew and ask again next time.
            if klipyAnswer?.token != token { klipy = nil }
        }
    }

    /// Whether the GIF picker can send into this conversation now, as its composer could.
    public func canSendGif(inThread: Bool = false) -> Bool {
        if let edit = editingSession(inThread: inThread) {
            return !edit.saving && klipy != nil && canInteract && canAttachFiles && session != nil && channelID != nil && !loadFailed
        }
        return klipy != nil && canInteract && canAttachFiles && session != nil && channelID != nil && !loadFailed
            && !sending && uploadSubmission == nil && delivery.pending == nil && !delivery.rejected
            && (!inThread || (threadRootID != nil && !threadLoading))
    }

    /// Sends `gif` at once into the open conversation (or thread), replying
    /// to the composer's reply target, then tells KLIPY it was shared.
    /// While editing a message, attaches/replaces the edit's staged GIF instead.
    /// `query` is the picker's search text, empty for trending.
    public func sendGif(_ gif: ChatGif, inThread: Bool = false, query: String) async {
        guard canSendGif(inThread: inThread), gif.isValid, let klipy else { return }
        if editingSession(inThread: inThread) != nil {
            composerEdit?.gif = gif
            composerEdit?.gifQuery = query
            composerEdit?.error = nil
            composerRevision += 1
            return
        }
        let channel = channelID
        await send(inThread: inThread, gif: gif)
        guard channelID == channel, delivery.pending == nil, error == nil else { return }
        KlipyShare.send(gif, query: query, configuration: klipy)
    }

    private func composerTarget(inThread: Bool = false) -> AttachmentTarget? {
        guard let channelID, let accessID = attachmentAccessIDs[channelID], !inThread || threadRootID != nil else { return nil }
        return AttachmentTarget(channelID: channelID, threadRootID: inThread ? threadRootID : nil, accessID: accessID)
    }

    /// Capture before opening a picker, not after its asynchronous import.
    func attachmentTarget(inThread: Bool = false) -> AttachmentTarget? {
        guard canAttach, let channelID, !inThread || threadRootID != nil else { return nil }
        if attachmentAccessIDs[channelID] == nil { attachmentAccessIDs[channelID] = UUID() }
        return composerTarget(inThread: inThread)
    }

    func attachmentFiles(inThread: Bool = false) -> [AttachmentDraft] {
        composerTarget(inThread: inThread).flatMap { stagedFiles[$0] } ?? []
    }

    func setAttachmentNotice(_ notice: String?, target: AttachmentTarget) {
        guard attachmentAccessIDs[target.channelID] == target.accessID else { return }
        attachmentNotices[target] = notice
    }

    func attachmentNotice(target: AttachmentTarget) -> String? { attachmentNotices[target] }

    /// Return false for ordinary text/links so the native editor handles them.
    public func pasteAttachments(inThread: Bool = false) -> Bool {
        guard let target = attachmentTarget(inThread: inThread) else { return false }
        do {
            let files = try NativeAttachmentPaste.stage()
            guard !files.isEmpty else { return false }
            addAttachments(files, to: target)
        } catch { setAttachmentNotice("Pasted files couldn’t be added. Try selecting them with Files.", target: target) }
        return true
    }

    /// Compresses (with the server's settings) and uploads staged files for
    /// the next message, up to 10.
    public func addAttachments(_ files: [LocalAttachmentFile], inThread: Bool = false) {
        guard let target = attachmentTarget(inThread: inThread) else {
            files.forEach { AttachmentStaging.remove($0.url) }
            return
        }
        addAttachments(files, to: target)
    }

    func addAttachments(_ files: [LocalAttachmentFile], to target: AttachmentTarget) {
        guard attachmentAccessIDs[target.channelID] == target.accessID, !files.isEmpty else {
            files.forEach { AttachmentStaging.remove($0.url) }
            return
        }
        if let edit = composerEdit, stashedEditTarget == target, edit.message.content.gif != nil {
            setAttachmentNotice("GIF messages can’t include files.", target: target)
            files.forEach { AttachmentStaging.remove($0.url) }
            return
        }
        let room = AttachmentPolicy.maxAttachments - (stagedFiles[target]?.count ?? 0)
        guard room > 0 else {
            setAttachmentNotice("You can attach up to \(AttachmentPolicy.maxAttachments) files.", target: target)
            files.forEach { AttachmentStaging.remove($0.url) }
            return
        }
        composerRevision += 1
        setAttachmentNotice(files.count > room ? "Only \(room) more file\(room == 1 ? "" : "s") can be attached." : nil, target: target)
        files.dropFirst(room).forEach { AttachmentStaging.remove($0.url) }
        if error == "Write a message first." || error == "Wait for files to finish uploading." { error = nil }
        let expectedGeneration = uploadGeneration
        for file in files.prefix(room) {
            // Re-added within the grace period: the parked draft comes back with
            // its upload as it is, and the fresh copy goes.
            if let source = file.source, let parked = parkedFiles.removeValue(forKey: ParkedAttachment(target: target, source: source)) {
                parked.timer.cancel(); AttachmentStaging.remove(file.url)
                var draft = parked.draft
                draft.spoiler = false
                stagedFiles[target, default: []].append(draft)
                if draft.attachment != nil { filesEdited(target) }
                continue
            }
            let id = UUID().uuidString
            draftChannels[id] = target.channelID
            var draft = AttachmentDraft(id: id, name: file.name, kind: AttachmentKind.local(contentType: file.contentType),
                                        localURL: file.url, sourceSize: file.size)
            draft.original = file
            draft.source = file.source
            stagedFiles[target, default: []].append(draft)
            uploadTasks[id] = Task { [weak self] in
                // Only headers are read, so the pencil appears before compressing.
                let editable = await AttachmentPreparer.canEdit(file)
                // Removed or access revoked meanwhile (that removed the file too).
                guard let self, self.uploadGeneration == expectedGeneration, !Task.isCancelled, self.hasDraft(id) else { return }
                self.updateDraft(id) { $0.editable = editable }
                await self.prepareDraft(id: id, original: file, edit: .original, generation: expectedGeneration)
            }
        }
    }

    /// Compresses a staged file's original with `edit` applied, then uploads
    /// the result. An edit that can't be applied fails the draft (with Retry)
    /// and nothing is uploaded: the unedited file is never a fallback.
    private func prepareDraft(id: String, original file: LocalAttachmentFile, edit: AttachmentEdit, generation expected: Int) async {
        let prepared: PreparedAttachment
        do {
            prepared = try await AttachmentPreparer.prepare(file, edit: edit, settings: attachmentCompression)
        } catch {
            guard uploadGeneration == expected, !Task.isCancelled, hasDraft(id) else { return }
            updateDraft(id) { $0.preparing = false; $0.error = AttachmentEdit.failureMessage }
            uploadTasks[id] = nil
            return
        }
        guard uploadGeneration == expected, !Task.isCancelled, hasDraft(id) else {
            // Removed, edited again or access revoked while compressing.
            if prepared.fileURL != file.url { AttachmentStaging.remove(prepared.fileURL) }
            if !hasDraft(id) { AttachmentStaging.remove(file.url) }
            return
        }
        // Editable drafts keep their original for the editor until sent or removed.
        let keepsOriginal = (stagedDraft(id) ?? parkedDraft(id))?.editable == true
        if prepared.fileURL != file.url, !keepsOriginal { AttachmentStaging.remove(file.url) }
        preparedUploads[id] = prepared
        updateDraft(id) {
            if !keepsOriginal { $0.original = nil }
            $0.name = prepared.name
            $0.kind = AttachmentKind.local(contentType: prepared.contentType)
            $0.localURL = prepared.fileURL
            $0.storedSize = prepared.byteSize
            $0.preparing = false
        }
        do {
            _ = try await uploadAttachmentDraft(id: id)
        } catch {
            guard uploadGeneration == expected, !Task.isCancelled else { return }
            uploadFailed(id, error)
        }
        uploadTasks[id] = nil
    }

    /// Saves the editor's change to a staged file (docs/media.md, "Editing
    /// attachments before sending"): cancels its compression or upload and
    /// the server reservation, as Remove does, then prepares the original
    /// with `edit` applied and uploads that in the same place. `preview`, a
    /// staged render of the edit, is the chip's thumbnail meanwhile.
    public func editAttachmentDraft(id: String, edit: AttachmentEdit, preview: URL?) {
        guard let draft = stagedDraft(id), draft.editable, let original = draft.original, edit != draft.edit else {
            if let preview { AttachmentStaging.remove(preview) }
            return
        }
        uploadTasks[id]?.cancel()
        uploadTasks[id] = nil
        preparedUploads[id] = nil
        let target = stagedTarget(id)
        // A synced file stays on the device that picked it; the edit uploads as this device's own.
        if let asset = draft.attachment?.id, !draft.synced {
            localAttachmentCopies[asset] = nil
            Task { await api.cancelAsset(id: asset) }
        }
        if draft.synced, let target { draftChannels[id] = target.channelID }
        if draft.localURL != original.url { AttachmentStaging.remove(draft.localURL) }
        if let old = draft.editPreviewURL { AttachmentStaging.remove(old) }
        // Back to the original: the chip shows it again.
        let thumbnail = edit.isEdited ? preview : nil
        if thumbnail == nil, let preview { AttachmentStaging.remove(preview) }
        // Same place and name; the old compressed file is gone, so it shows the original until the new one is ready.
        updateDraft(id) {
            $0.edit = edit
            $0.editPreviewURL = thumbnail
            $0.localURL = original.url
            $0.storedSize = nil
            $0.preparing = true
            $0.progress = 0
            $0.error = nil
            $0.attachment = nil
            $0.uploadedAt = nil
            $0.synced = false
        }
        // Until its result uploads, it leaves the synced draft.
        if draft.attachment != nil, let target { filesEdited(target) }
        let expected = uploadGeneration
        uploadTasks[id] = Task { [weak self] in
            guard let self else { return }
            await self.prepareDraft(id: id, original: original, edit: edit, generation: expected)
        }
    }

    private func stagedDraft(_ id: String) -> AttachmentDraft? {
        for files in stagedFiles.values {
            if let draft = files.first(where: { $0.id == id }) { return draft }
        }
        return nil
    }

    public func removeAttachmentDraft(id: String) {
        for (target, files) in stagedFiles {
            guard let draft = files.first(where: { $0.id == id }) else { continue }
            stagedFiles[target]?.removeAll { $0.id == id }
            attachmentNotices[target] = nil
            park(draft, target: target)
            if draft.attachment != nil { filesEdited(target) }
            return
        }
    }

    public func toggleAttachmentSpoiler(id: String) {
        updateDraft(id) { $0.spoiler.toggle() }
        // A file still uploading syncs its mark when it is ready.
        if let target = stagedTarget(id), stagedDraft(id)?.attachment != nil { filesEdited(target) }
    }

    private func updateDraft(_ id: String, _ change: (inout AttachmentDraft) -> Void) {
        for (target, files) in stagedFiles {
            if let index = files.firstIndex(where: { $0.id == id }) { change(&stagedFiles[target]![index]) }
        }
        if let index = pendingDrafts.firstIndex(where: { $0.id == id }) { change(&pendingDrafts[index]) }
        if let key = parkedFiles.first(where: { $0.value.draft.id == id })?.key { change(&parkedFiles[key]!.draft) }
    }

    public func refreshDraftUploads() {
        for file in stagedFiles.values.flatMap({ $0 }) where file.needsUpload { retryAttachmentDraft(id: file.id) }
        if sendUploadFailed { Task { await send(inThread: delivery.pending?.threadRootId != nil, retryPending: true) } }
    }

    private func uploadFailed(_ id: String, _ error: Error) {
        updateDraft(id) { $0.error = AttachmentMetadata.refusalMessage(for: error) ?? "Failed to upload." }
        if NetworkFailure.isTransient(error) { networkFailedUploads.insert(id) }
    }

    public func retryAttachmentDraft(id: String) {
        networkFailedUploads.remove(id)
        guard uploadTasks[id] == nil, let draft = stagedDraft(id) else { return }
        // A synced file is never uploaded here; only a failed download for Edit retries.
        if draft.synced {
            if draft.original == nil, draft.error != nil { Task { [weak self] in _ = await self?.prepareSyncedFile(id: id) } }
            return
        }
        guard preparedUploads[id] != nil else {
            // Edits that couldn't be applied are tried again, from the original.
            guard draft.error != nil, let original = draft.original else { return }
            updateDraft(id) { $0.error = nil; $0.preparing = true; $0.progress = 0 }
            let expected = uploadGeneration
            uploadTasks[id] = Task { [weak self] in
                guard let self else { return }
                await self.prepareDraft(id: id, original: original, edit: draft.edit, generation: expected)
            }
            return
        }
        uploadTasks[id] = Task { [weak self] in
            guard let self else { return }
            do { _ = try await uploadAttachmentDraft(id: id) }
            catch {
                if !Task.isCancelled { uploadFailed(id, error) }
            }
            // An edit cancels this task and starts its own.
            if !Task.isCancelled { uploadTasks[id] = nil }
        }
    }

    private func uploadAttachmentDraft(id: String) async throws -> ChatAttachment {
        let staged = stagedFiles.values.flatMap { $0 }
        guard let file = (pendingDrafts + staged).first(where: { $0.id == id }) ?? parkedDraft(id) else { throw CancellationError() }
        // A ready file (a synced one has no prepared upload) sends as it is.
        if !file.needsUpload, let attachment = file.attachment { return attachment }
        guard let channelID = draftChannels[id] ?? channelID, let prepared = preparedUploads[id] else { throw CancellationError() }
        let expected = uploadGeneration
        updateDraft(id) { $0.attachment = nil; $0.error = nil; $0.progress = 0 }
        if let old = file.attachment?.id {
            // The bytes remain owned by the draft, not the expired server ID.
            localAttachmentCopies[old] = nil
            await api.cancelAsset(id: old)
        }
        let attachment = try await AttachmentUploader.upload(prepared, channelID: channelID, api: api) { fraction in
            Task { @MainActor [weak self] in
                guard let self, self.uploadGeneration == expected else { return }
                self.updateDraft(id) { if $0.attachment == nil && $0.error == nil { $0.progress = fraction } }
            }
        }
        guard uploadGeneration == expected, !Task.isCancelled, hasDraft(id) else {
            await api.cancelAsset(id: attachment.id)
            throw CancellationError()
        }
        updateDraft(id) { $0.attachment = attachment; $0.uploadedAt = Date(); $0.progress = 1; $0.error = nil }
        if let target = stagedTarget(id) { filesEdited(target) }
        return attachment
    }

    private func releasePendingUploads(keepingDrafts: Bool = false) {
        if !keepingDrafts {
            for file in pendingDrafts {
                preparedUploads[file.id] = nil; draftChannels[file.id] = nil
                // Kept only for editing; the pending and processing rows show the uploaded copy.
                if let original = file.original, original.url != file.localURL { AttachmentStaging.remove(original.url) }
                if let preview = file.editPreviewURL { AttachmentStaging.remove(preview) }
            }
        }
        pendingDrafts = []; pendingNeedsUpload = false; sendUploadFailed = false
    }

    /// Batches `POST /api/assets/urls` for attachments whose signed URLs are
    /// expiring or failed to load. Each stale URL is refreshed at most once.
    public func requestFreshAttachmentURLs(ids: [String]) {
        for id in ids {
            guard let current = signedURL(id: id), !current.hasPrefix("file:"), urlRefreshAttempts[id] != current else { continue }
            urlRefreshQueue.insert(id)
        }
        guard !urlRefreshQueue.isEmpty, urlRefreshTask == nil else { return }
        urlRefreshTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(100))
            guard !Task.isCancelled else { return }
            await self?.flushAttachmentURLRefresh()
        }
    }

    private func flushAttachmentURLRefresh() async {
        urlRefreshTask = nil
        let ids = Array(urlRefreshQueue.prefix(100))
        urlRefreshQueue.subtract(ids)
        for id in ids { urlRefreshAttempts[id] = signedURL(id: id) ?? "" }
        if !urlRefreshQueue.isEmpty { requestFreshAttachmentURLs(ids: []) }
        guard !ids.isEmpty else { return }
        let requestChannel = channelID
        guard let urls = try? await api.refreshAttachmentURLs(ids: ids), !urls.isEmpty, channelID == requestChannel else { return }
        applyFreshAttachmentURLs(urls)
    }

    /// The URL to open or play now, refreshed first when it is expiring.
    public func currentURL(for attachment: ChatAttachment) async -> URL? {
        var latest = self.attachment(id: attachment.id) ?? attachment
        if AttachmentURLPolicy.needsRefresh(latest.url) {
            let requestChannel = channelID
            if let urls = try? await api.refreshAttachmentURLs(ids: [attachment.id]), !urls.isEmpty, channelID == requestChannel {
                applyFreshAttachmentURLs(urls)
                latest = self.attachment(id: attachment.id) ?? latest
            }
        }
        return latest.url.flatMap { URL(string: $0) }
    }

    private func attachment(id: String) -> ChatAttachment? {
        for message in Array(messages.reversed()) + pinnedMessages {
            if let match = message.content.attachments?.first(where: { $0.id == id }) { return match.unavailable ? nil : match }
        }
        return nil
    }

    /// The delivery URL a refresh replaces: the file, or a processing file's preview.
    private func signedURL(id: String) -> String? {
        guard let attachment = attachment(id: id) else { return nil }
        return attachment.url ?? attachment.previewUrl
    }

    private func applyFreshAttachmentURLs(_ urls: [String: AttachmentURLs]) {
        func refresh(_ attachment: ChatAttachment) -> ChatAttachment {
            guard let fresh = urls[attachment.id], !attachment.unavailable else { return attachment }
            var refreshed = attachment
            // Only ready files have `url`; never clear a URL the response omits.
            refreshed.url = fresh.url ?? attachment.url
            refreshed.previewUrl = fresh.previewUrl ?? attachment.previewUrl
            return refreshed
        }
        func refreshMessage(_ message: ChatMessage) -> ChatMessage {
            guard let attachments = message.content.attachments, attachments.contains(where: { urls[$0.id] != nil }) else { return message }
            var updated = message
            updated.content.attachments = attachments.map(refresh)
            return updated
        }
        attachmentSnapshots.updateAttachments(refresh)
        messages = messages.map(refreshMessage)
        pinnedMessages = pinnedMessages.map(refreshMessage)
    }

    private func flushTyping() {
        guard let channelID, let session else { return }
        let active = typingActive
        if !active && !typingSent { return }
        // Others show typing for 6 s after each start, so a start every 2 s
        // keeps it up; the stop still goes out 0.5 s after the last keystroke.
        if active && typingSent && Date().timeIntervalSince(typingSentAt) < 2 { return }
        typingSent = active; typingSentAt = Date()
        let requestGeneration = generation
        let previous = typingTask
        typingTask = Task { [weak self] in
            await previous?.value
            guard let self, self.generation == requestGeneration, self.channelID == channelID else { return }
            _ = try? await self.gateway.command(
                method: "typing", channelID: channelID, chatToken: session.token,
                body: ["typing": active], timeout: .seconds(2)
            )
            guard self.generation == requestGeneration else { return }
            if self.typingActive != active { self.flushTyping() }
        }
    }

    private func receiveTyping(author: ChatAuthor, typing: Bool, revision: String) {
        guard author.id != session?.author.id, (try? Sequence.compare(revision, "0")) != nil else { return }
        if let previous = typers[author.id], (try? Sequence.compare(revision, previous.revision)) != .orderedDescending { return }
        guard typers[author.id] != nil || typers.count < 64 else { return }
        typers[author.id] = (author, typing, revision, Date().addingTimeInterval(6))
        refreshTypers()
    }

    private func refreshTypers() {
        let now = Date()
        typers = typers.filter { $0.value.expires > now }
        let next = typers.values.compactMap { entry in
            // Stop tombstones remain to reject delayed frames but are not shown.
            entry.typing && entry.expires > now && entry.author.id != session?.author.id
                && !blockedAuthorIDs.contains(entry.author.id) ? entry.author : nil
        }.sorted { lhs, rhs in
            if lhs.name != rhs.name { return lhs.name.localizedCaseInsensitiveCompare(rhs.name) == .orderedAscending }
            return lhs.id < rhs.id
        }
        if next != typingAuthors {
            typingAuthors = next
        }
        typingExpiryTask?.cancel()
        guard let expiry = typers.values.map(\.expires).min() else { return }
        typingExpiryTask = Task { [weak self] in
            let delay = max(0, expiry.timeIntervalSinceNow)
            try? await Task.sleep(for: .seconds(delay))
            guard !Task.isCancelled else { return }
            await MainActor.run { self?.refreshTypers() }
        }
    }
}
