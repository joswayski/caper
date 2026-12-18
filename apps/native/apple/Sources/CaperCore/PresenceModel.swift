import Foundation
import Observation

@MainActor @Observable
public final class PresenceModel {
    public var query = "" { didSet { if query != oldValue { searchMembers() } } }
    public var online = false
    public var error: String?
    public private(set) var statuses: [String: PresenceStatus] = [:] { didSet { syncOwnStatus() } }
    /// The signed-in viewer's live status alone, so other members' presence
    /// churn does not invalidate observers of the viewer's own status dot.
    public private(set) var ownStatus: PresenceStatus?
    @ObservationIgnored private var ownAccountID: String?
    public private(set) var loading = false
    private static let maxSnapshots = 32
    private var snapshots: [String: [String: PresenceStatus]] = [:]
    @ObservationIgnored private var snapshotOrder: [String] = []
    /// Subscribes again when no snapshot arrives in time or the gateway ended
    /// the feed, so a blip never leaves the roster blank until relaunch.
    @ObservationIgnored private var retryTask: Task<Void, Never>?
    @ObservationIgnored private var retries = 0

    private let api: APIClient
    @ObservationIgnored private let sharedGateway: Gateway?
    @ObservationIgnored private var stateObserverID: UUID?
    @ObservationIgnored private var gatewayCreated = false
    @ObservationIgnored private lazy var gateway: Gateway = {
        if let sharedGateway { return sharedGateway }
        gatewayCreated = true
        return Gateway(baseURL: api.baseURL, token: { [api] in await api.authorizationToken() }) { [weak self] state, message in
            self?.receiveGatewayState(state, message: message)
        }
    }()
    private var subscriptionID: String?
    private var generation = 0
    private var spaceID: String?
    private var members: [Member] = []
    /// A large space's later pages and server search; nil for a space whose
    /// payload lists everyone (and old servers), which behaves as before.
    private var pages: MemberPages?
    /// The first page's ids, which the space subscription covers.
    private var firstPage: Set<String> = []
    /// Live status of later pages' members, from id subscriptions.
    private var extraStatuses: [String: PresenceStatus] = [:]
    private var watchedIDs: Set<String> = []
    private struct ExtraSubscription { let id: String; let spaceID: String; let ids: [String] }
    @ObservationIgnored private var extraSubscriptions: [ExtraSubscription] = []
    /// Subscription changes run one after another, each applying the latest wanted set.
    @ObservationIgnored private var extraTask: Task<Void, Never>?
    @ObservationIgnored private var searchTask: Task<Void, Never>?
    /// The cursor the list's end last loaded, so a failed page waits for Show more members.
    @ObservationIgnored private var endLoaded: String?

    public init(api: APIClient, gateway: Gateway? = nil) {
        self.api = api
        self.sharedGateway = gateway
    }

    isolated deinit {
        if let sharedGateway, let stateObserverID {
            Task { await sharedGateway.removeStateObserver(stateObserverID) }
        }
    }

    private func receiveGatewayState(_ state: GatewayState, message: String?) {
        guard spaceID != nil else { return }
        if state != .connected { online = false }
        if state == .reconnecting { loading = false }
        if state == .connected, let message { error = message }
    }

    private func ensureStateObserver() async {
        guard let sharedGateway, stateObserverID == nil else { return }
        let id = await sharedGateway.addStateObserver { [weak self] state, message in
            self?.receiveGatewayState(state, message: message)
        }
        if stateObserverID == nil { stateObserverID = id }
        else { await sharedGateway.removeStateObserver(id) }
    }

    public func reportActivity() async {
        guard gatewayCreated else { return }
        await gateway.reportActivity()
    }

    public func setOwnAccountID(_ id: String?) {
        guard ownAccountID != id else { return }
        ownAccountID = id
        syncOwnStatus()
    }

    private func syncOwnStatus() {
        let next = ownAccountID.flatMap { statuses[$0] }
        if ownStatus != next { ownStatus = next }
    }

    public var visibleMembers: [Member] {
        MemberPages.shown(members: members, pages: pages, query: query) ?? []
    }

    /// The list is a large space's first page; later pages and search come from the server.
    public var paged: Bool { pages != nil }
    /// A paged search the server hasn't answered yet ("Searching…").
    public var searching: Bool {
        guard let pages, !MemberPages.searchKey(query).isEmpty else { return false }
        return pages.results(for: query) == nil
    }
    /// More members to load (Show more members); hidden while searching.
    public var canLoadMore: Bool { pages?.next != nil && MemberPages.searchKey(query).isEmpty }
    public var loadingMore: Bool { pages?.loading == true }

    public func status(for member: Member) -> PresenceStatus {
        if pages == nil || firstPage.contains(member.id) { return statuses[member.id] ?? .unknown }
        return extraStatuses[member.id] ?? .unknown
    }

    /// A loaded member past the watched ones: listed under "More members" with no status.
    public func isUnwatched(_ member: Member) -> Bool {
        pages != nil && !firstPage.contains(member.id) && !watchedIDs.contains(member.id)
    }

    /// `memberCount` larger than `members` pages the list; `after` is the
    /// first page's last username in server order (default: the last member).
    public func watch(spaceID: String, members: [Member], memberCount: Int? = nil, after: String? = nil) async {
        let sameSpace = self.spaceID == spaceID
        self.members = members
        let ids = Set(members.map(\.id))
        if firstPage != ids { firstPage = ids }
        let paged = (memberCount ?? 0) > members.count
        // Channels share the space roster. Refresh names/avatars without
        // dropping live statuses or restarting the unchanged subscription.
        if sameSpace {
            if !paged { if pages != nil { searchTask?.cancel(); pages = nil } }
            else if pages == nil { pages = MemberPages(spaceID: spaceID, next: after ?? members.last?.username); searchMembers() }
            syncExtraPresence()
            return
        }
        searchTask?.cancel(); searchTask = nil
        pages = nil; endLoaded = nil
        query = ""
        extraStatuses = [:]; watchedIDs = []
        if paged { pages = MemberPages(spaceID: spaceID, next: after ?? members.last?.username) }
        generation += 1
        let attempt = generation
        let previous = subscriptionID
        subscriptionID = nil
        self.spaceID = spaceID
        statuses = snapshots[spaceID] ?? [:]; online = false; error = nil
        loading = snapshots[spaceID] == nil
        retries = 0
        scheduleRetry(generation: attempt, after: .seconds(10))
        await ensureStateObserver()
        guard generation == attempt, self.spaceID == spaceID else { return }
        syncExtraPresence()
        if let previous { await gateway.unsubscribe(previous) }
        await subscribe(generation: attempt)
    }

    /// The next page of a large space (its list's end, or Show more members), one at a time.
    public func loadMore() async {
        guard let spaceID, var current = pages, current.spaceID == spaceID, let next = current.next, !current.loading else { return }
        current.loading = true
        pages = current
        let attempt = generation
        let page = try? await api.spaceMemberPage(spaceID: spaceID, after: next)
        guard generation == attempt, self.spaceID == spaceID, var latest = pages, latest.spaceID == spaceID, latest.next == next else { return }
        // A failed page just stops loading: Show more members tries again.
        if let page { latest = latest.appended(page, firstPage: firstPage) } else { latest.loading = false }
        pages = latest
        syncExtraPresence()
    }

    /// The list's end came into view: loads the next page once per cursor.
    public func loadMoreAtEnd() async {
        guard let next = pages?.next, next != endLoaded else { return }
        endLoaded = next
        await loadMore()
    }

    /// A paged list searches the server, debounced like web.
    private func searchMembers() {
        guard var current = pages else { return }
        let key = MemberPages.searchKey(query)
        guard key != current.query else { return }
        searchTask?.cancel(); searchTask = nil
        current.query = key; current.found = nil
        pages = current
        syncExtraPresence()
        guard !key.isEmpty else { return }
        let spaceID = current.spaceID
        searchTask = Task { [weak self] in
            do { try await Task.sleep(for: .milliseconds(250)) } catch { return }
            guard let self else { return }
            // A failed search shows an empty list.
            let found = (try? await self.api.spaceMemberPage(spaceID: spaceID, query: key))?.members ?? []
            guard !Task.isCancelled, self.spaceID == spaceID, var latest = self.pages, latest.spaceID == spaceID, latest.query == key else { return }
            latest.found = found
            self.pages = latest
            self.syncExtraPresence()
        }
    }

    /// Watches the wanted later-page members by id, in subscriptions of
    /// `MemberPages.chunk`; this socket's only other one is the first page's.
    private func syncExtraPresence() {
        let previous = extraTask
        extraTask = Task { [weak self] in
            await previous?.value
            await self?.applyExtraPresence()
        }
    }

    private func applyExtraPresence() async {
        let space = spaceID
        let wanted: [String] = space == nil ? [] : (pages?.watched(firstPage: firstPage) ?? [])
        let ids = Set(wanted)
        if watchedIDs != ids { watchedIDs = ids }
        let chunks = MemberPages.chunks(wanted)
        // Unchanged leading chunks keep their subscriptions: a new page only adds.
        var kept = 0
        while kept < extraSubscriptions.count, kept < chunks.count,
              extraSubscriptions[kept].spaceID == space, extraSubscriptions[kept].ids == chunks[kept] { kept += 1 }
        let stale = extraSubscriptions[kept...]
        extraSubscriptions.removeSubrange(kept...)
        for subscription in stale { await gateway.unsubscribe(subscription.id) }
        guard let space else { return }
        for chunk in chunks.dropFirst(kept) {
            let id = await gateway.subscribePresence(spaceID: space, userIDs: chunk) { [weak self] event in
                self?.receiveExtra(event, spaceID: space, ids: chunk)
            }
            extraSubscriptions.append(ExtraSubscription(id: id, spaceID: space, ids: chunk))
        }
    }

    private func receiveExtra(_ event: [String: Any], spaceID space: String, ids: [String]) {
        guard spaceID == space else { return }
        if event["type"] as? String == "subscription.error" {
            for id in ids { extraStatuses[id] = nil }
            return
        }
        guard event["type"] as? String == "snapshot", let rawMembers = event["members"] as? [[String: Any]] else { return }
        var next = extraStatuses
        for value in rawMembers {
            guard let id = value["userId"] as? String, watchedIDs.contains(id),
                  let status = PresenceStatus(snapshot: value) else { continue }
            next[id] = status
        }
        if next != extraStatuses { extraStatuses = next }
    }

    private func scheduleRetry(generation attempt: Int, after delay: Duration) {
        retryTask?.cancel()
        retryTask = Task { [weak self] in
            do { try await Task.sleep(for: delay) } catch { return }
            guard let self, self.generation == attempt else { return }
            self.loading = false
            let previous = self.subscriptionID
            self.subscriptionID = nil
            if let previous { await self.gateway.unsubscribe(previous) }
            self.retries += 1
            await self.subscribe(generation: attempt)
            // A snapshot during the resubscribe cancelled this task: done.
            guard !Task.isCancelled, self.generation == attempt else { return }
            self.scheduleRetry(generation: attempt, after: .seconds(min(5 << min(self.retries, 4), 60)))
        }
    }

    public func stop() async {
        generation += 1
        let previous = subscriptionID
        subscriptionID = nil; spaceID = nil; members = []; statuses = [:]
        snapshots = [:]; snapshotOrder = []; loading = false
        retryTask?.cancel(); retryTask = nil
        searchTask?.cancel(); searchTask = nil
        pages = nil; firstPage = []; extraStatuses = [:]; watchedIDs = []; endLoaded = nil
        query = ""; online = false; error = nil
        syncExtraPresence()
        if let previous { await gateway.unsubscribe(previous) }
        await extraTask?.value
    }

    private func subscribe(generation attempt: Int) async {
        guard let spaceID else { return }
        let subscription = await gateway.subscribeSpacePresence(spaceID: spaceID) { [weak self] event in
            self?.receive(event, generation: attempt)
        }
        guard generation == attempt, self.spaceID == spaceID else {
            await gateway.unsubscribe(subscription)
            return
        }
        subscriptionID = subscription
    }

    func receive(_ event: [String: Any], generation attempt: Int) {
        guard generation == attempt else { return }
        if event["type"] as? String == "subscription.error" {
            if let spaceID { snapshots[spaceID] = nil; snapshotOrder.removeAll { $0 == spaceID } }
            loading = false
            statuses = [:]; online = false
            error = event["error"] as? String ?? "Member presence is unavailable."
            // A removed member stays out; an outage subscribes again.
            if [401, 403, 404].contains(event["status"] as? Int ?? 0) { retryTask?.cancel() }
            else { scheduleRetry(generation: attempt, after: .seconds(min(5 << min(retries, 4), 60))) }
            return
        }
        guard event["type"] as? String == "snapshot", let rawMembers = event["members"] as? [[String: Any]] else { return }
        var next: [String: PresenceStatus] = [:]
        for value in rawMembers {
            guard let id = value["userId"] as? String,
                  let status = PresenceStatus(snapshot: value) else {
                error = "Couldn’t load who’s online."
                return
            }
            next[id] = status
        }
        retryTask?.cancel(); retries = 0
        if loading { loading = false }
        if let spaceID {
            snapshots[spaceID] = next
            snapshotOrder.removeAll { $0 == spaceID }
            snapshotOrder.append(spaceID)
            while snapshotOrder.count > Self.maxSnapshots {
                let oldest = snapshotOrder.removeFirst()
                if oldest != spaceID { snapshots.removeValue(forKey: oldest) }
            }
        }
        if statuses != next { statuses = next }
        if !online { online = true }
        if error != nil { error = nil }
    }
}
