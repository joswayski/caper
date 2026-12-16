import Foundation
import Observation

public struct VoiceSpectator: Decodable, Identifiable, Equatable, Sendable {
    public let id: String
    public var avatarId: Int? = nil
    public let name: String
    public let muted: Bool
    public let deafened: Bool
    public var avatarAsset: String? = nil
    public var avatarUrl: String? = nil
    /// Sharing their screen. Absent from older servers and when not sharing.
    public var sharing: Bool? = nil
    /// A seat of your own account, on any device. Only channel presence
    /// rosters carry it; absent means not yours.
    public var own: Bool? = nil
}

extension VoiceSpectator: AvatarPictureCarrying {}

/// Read-only occupancy. Its one Gateway multiplexes at most 24 token-free media
/// subscriptions; VoiceClient's participant-token subscription owns actual tracks.
@MainActor @Observable
public final class VoicePresenceModel {
    public private(set) var rosters: [String: [VoiceSpectator]] = [:]
    public private(set) var sessionStartedAt: [String: Double] = [:]
    public private(set) var unavailableChannels: Set<String> = []
    public private(set) var online = false
    private let api: APIClient
    @ObservationIgnored private let sharedGateway: Gateway?
    @ObservationIgnored private var stateObserverID: UUID?
    @ObservationIgnored private var gatewayCreated = false
    @ObservationIgnored private lazy var gateway: Gateway = {
        if let sharedGateway { return sharedGateway }
        gatewayCreated = true
        return Gateway(baseURL: api.baseURL, token: { [api] in await api.authorizationToken() }) { [weak self] state, _ in
            self?.receiveGatewayState(state)
        }
    }()
    private var subscriptions: [String: String] = [:]
    private var watching: Set<String> = []
    private var revisions: [String: MonotonicRevision] = [:]
    private var suppressedSelf: [String: (ids: Set<String>, until: Date)] = [:]
    private var generation = 0
    private var spaceID: String?

    public init(api: APIClient, gateway: Gateway? = nil) {
        self.api = api
        self.sharedGateway = gateway
    }

    isolated deinit {
        if let sharedGateway, let stateObserverID {
            Task { await sharedGateway.removeStateObserver(stateObserverID) }
        }
    }

    private func receiveGatewayState(_ state: GatewayState) {
        online = state == .connected && spaceID != nil
        if state != .connected { rosters = [:]; sessionStartedAt = [:]; revisions = [:] }
    }

    private func ensureStateObserver() async {
        guard let sharedGateway, stateObserverID == nil else { return }
        let id = await sharedGateway.addStateObserver { [weak self] state, _ in
            self?.receiveGatewayState(state)
        }
        if stateObserverID == nil { stateObserverID = id }
        else { await sharedGateway.removeStateObserver(id) }
    }

    public func reportActivity() async {
        guard gatewayCreated else { return }
        await gateway.reportActivity()
    }

    public func roster(for channelID: String) -> [VoiceSpectator] { rosters[channelID] ?? [] }

    public func sessionStartedAt(for channelID: String) -> Double? { sessionStartedAt[channelID] }

    /// Immediately removes the leaving user from a channel's spectator roster
    /// and suppresses stale in-flight snapshots briefly so leaving an otherwise
    /// empty call never flashes a "Join" card before disappearing.
    public func optimisticallyRemove(channelID: String, ids: [String]) {
        let removeSet = Set(ids.filter { !$0.isEmpty })
        guard !removeSet.isEmpty else { return }
        suppressedSelf[channelID] = (removeSet, Date().addingTimeInterval(2.5))
        if let current = rosters[channelID] {
            let filtered = current.filter { !removeSet.contains($0.id) }
            if filtered.isEmpty {
                rosters.removeValue(forKey: channelID)
                sessionStartedAt.removeValue(forKey: channelID)
            } else {
                rosters[channelID] = filtered
            }
        }
    }

    public func clearOptimisticRemoval(channelID: String) {
        suppressedSelf.removeValue(forKey: channelID)
    }

    public func watch(spaceID: String, channels: [Channel], demo: Bool) async {
        let wanted = Array(channels.prefix(demo ? 1 : 24)).map(\.id)
        if self.spaceID == spaceID, watching == Set(wanted) { return }
        generation += 1
        let attempt = generation
        let previous = subscriptions.values
        subscriptions = [:]; watching = Set(wanted); rosters = [:]; sessionStartedAt = [:]; revisions = [:]; suppressedSelf = [:]; online = false
        unavailableChannels = []
        self.spaceID = spaceID
        await ensureStateObserver()
        for id in previous { await gateway.unsubscribe(id) }
        guard generation == attempt, self.spaceID == spaceID else { return }
        for channelID in wanted {
            let subscription = await gateway.subscribeMedia(channelID: demo ? nil : channelID, token: nil) { [weak self] event in
                self?.receive(event, generation: attempt, channelID: channelID)
            }
            guard generation == attempt, self.spaceID == spaceID, watching.contains(channelID) else {
                await gateway.unsubscribe(subscription)
                return
            }
            subscriptions[channelID] = subscription
        }
        if !wanted.isEmpty {
            let state = await gateway.connectionState()
            if generation == attempt, self.spaceID == spaceID {
                online = state == .connected
            }
        }
    }

    public func stop() async {
        generation += 1
        let previous = subscriptions.values
        subscriptions = [:]; watching = []; rosters = [:]; sessionStartedAt = [:]; revisions = [:]; suppressedSelf = [:]; spaceID = nil; online = false
        unavailableChannels = []
        for id in previous { await gateway.unsubscribe(id) }
    }

    public func revoke(channelID: String) {
        unavailableChannels.insert(channelID)
        watching.remove(channelID)
        rosters.removeValue(forKey: channelID)
        sessionStartedAt.removeValue(forKey: channelID)
        revisions.removeValue(forKey: channelID)
        suppressedSelf.removeValue(forKey: channelID)
        if let id = subscriptions.removeValue(forKey: channelID) {
            Task { await gateway.unsubscribe(id) }
        }
    }

    func receive(_ event: [String: Any], generation attempt: Int, channelID: String) {
        guard generation == attempt, watching.contains(channelID) else { return }
        if event["type"] as? String == "subscription.error" {
            let status = event["status"] as? Int ?? 0
            if [401, 403, 404].contains(status) {
                revoke(channelID: channelID)
            } else {
                subscriptions.removeValue(forKey: channelID)
                Task { [weak self] in
                    try? await Task.sleep(for: .seconds(2))
                    guard !Task.isCancelled, let self,
                          self.generation == attempt,
                          self.watching.contains(channelID),
                          self.subscriptions[channelID] == nil else { return }
                    let id = await self.gateway.subscribeMedia(channelID: channelID, token: nil) { [weak self] event in
                        self?.receive(event, generation: attempt, channelID: channelID)
                    }
                    guard self.generation == attempt, self.watching.contains(channelID) else {
                        await self.gateway.unsubscribe(id)
                        return
                    }
                    self.subscriptions[channelID] = id
                }
            }
            return
        }
        guard event["type"] as? String == "snapshot",
              let values = event["participants"] as? [[String: Any]],
              let data = try? JSONSerialization.data(withJSONObject: values),
              var people = try? JSONDecoder().decode([VoiceSpectator].self, from: data),
              people.count <= 256, Set(people.map(\.id)).count == people.count else { return }
        var revision = revisions[channelID] ?? MonotonicRevision()
        guard revision.accept(event["revision"] as? Int) else { return }
        revisions[channelID] = revision
        if let suppressed = suppressedSelf[channelID] {
            if Date() >= suppressed.until {
                suppressedSelf.removeValue(forKey: channelID)
            } else {
                let containsSelf = people.contains { suppressed.ids.contains($0.id) }
                if containsSelf {
                    people.removeAll { suppressed.ids.contains($0.id) }
                } else {
                    // Server has caught up with our departure.
                    suppressedSelf.removeValue(forKey: channelID)
                }
            }
        }
        if rosters[channelID] != people {
            rosters[channelID] = people
        }
        let nextStart: Double? = !people.isEmpty ? (event["sessionStartedAt"] as? NSNumber)?.doubleValue : nil
        if sessionStartedAt[channelID] != nextStart {
            sessionStartedAt[channelID] = nextStart
        }
    }
}
