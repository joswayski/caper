import Foundation
import Observation
import WebRTC
import AVFoundation
#if os(macOS)
import CaperRTCBridge
#else
import CaperRTCBridgeIOS
import AVFAudio
#endif

#if os(iOS)
/// Whether a call (or its microphone test) holds the shared audio session. A
/// voice message then shares it unchanged; otherwise the recording configures
/// the session itself and releases it unless a call has taken it over since.
@MainActor enum CallAudioSession {
    static var active = false
}
#endif

public struct IceServer: Decodable, Sendable {
    public let urls: [String]
    public let username: String?
    public let credential: String?

    enum CodingKeys: String, CodingKey { case urls, username, credential }
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        if let list = try? values.decode([String].self, forKey: .urls) { urls = list }
        else { urls = [try values.decode(String.self, forKey: .urls)] }
        username = try values.decodeIfPresent(String.self, forKey: .username)
        credential = try values.decodeIfPresent(String.self, forKey: .credential)
    }
}

/// What the API lets this call share, sent with every join.
public struct ScreenShareSettings: Decodable, Equatable, Sendable {
    /// Simultaneous shares per call; 0 means sharing is off.
    public let maxShares: Int
    public let maxHeight: Int
    public let maxFrameRate: Int
    public let maxBitrateKbps: Int
    /// "Still sharing?" appears this long after starting or last answering,
    public let checkAfterSeconds: Double
    /// and the share stops when nobody answers within this.
    public let answerWithinSeconds: Double
}

/// Your own screen share while it runs.
public struct OwnScreenShare: Equatable, Sendable {
    /// The server accepted it; until then it is starting.
    public var published = false
    /// It carries the computer's sound.
    public var audio = false
    /// "Still sharing?" is showing and the share stops at this time.
    public var checkDeadline: Date?
}

private struct TurnGeneration: Codable { let generation: String; let refreshAfterMs: Int; let expiresInMs: Int }
private struct JoinResponse: Decodable { let token: String; let id: String; let iceServers: [IceServer]; let turn: TurnGeneration?; let screenShare: ScreenShareSettings? }
private struct TurnResponse: Decodable { let iceServers: [IceServer]; let turn: TurnGeneration }
private struct JoinBody: Encodable { let name: String; let muted: Bool; let deafened: Bool; let joinStartedAt: Int64 }
private struct SDP: Codable { let type: String; let sdp: String }
private struct PublishBody: Encodable { let kind = "microphone"; let mid: String; let sessionDescription: SDP }
private struct TrackRef: Decodable { let mid: String }
private struct SignalingResponse: Decodable { let sessionDescription: SDP?; let tracks: [TrackRef]?; let requiresImmediateRenegotiation: Bool? }
private struct SubscribeBody: Encodable { let trackId: String }
private struct ShareBody: Encodable { let mid: String; let sessionDescription: SDP }
private struct ShareSoundRestartBody: Encodable { let generation: String; let sessionDescription: SDP }
private struct NegotiateBody: Encodable { let sessionDescription: SDP }
private struct StateBody: Encodable { let muted: Bool; let deafened: Bool; let sequence: Int }
private struct EmptyBody: Encodable {}
private struct VoiceTrack: Decodable, Hashable { let id: String; let kind: String }
public struct VoiceParticipant: Decodable, Identifiable, Sendable {
    public let id: String
    public var avatarId: Int? = nil
    public let name: String
    public let muted: Bool
    public let deafened: Bool
    fileprivate let tracks: [VoiceTrack]
    public var avatarAsset: String? = nil
    public var avatarUrl: String? = nil
    /// Sharing their screen: the roster lists its `screen` track.
    public var sharing: Bool { tracks.contains { $0.kind == "screen" } }
}

extension VoiceParticipant: AvatarPictureCarrying {}

struct VoiceSnapshot: Decodable {
    let participants: [VoiceParticipant]
    let revision: Int?
    let sessionStartedAt: Double?
}
private struct RestartBody: Encodable { let generation: String; let sequence: Int; let sessionDescription: SDP }
private struct RestartAckBody: Encodable { let generation: String; let sequence: Int }

public struct AudioDevice: Identifiable, Hashable, Sendable {
    public let id: String
    public let name: String
    public var symbol: String = ""

    /// macOS's bridge exposes names, not transport types. Avoid guessing from
    /// arbitrary Bluetooth/USB product names.
    public func icon(input: Bool) -> String {
        if !symbol.isEmpty { return symbol }
        let label = name.lowercased()
        if label.contains("bluetooth") { return "bluetooth" }
        if label.contains("headset") { return "headset" }
        if label.contains("headphone") || label.contains("airpods") { return "headphones" }
        if !input && (label.contains("monitor") || label.contains("hdmi") || label.contains("displayport")) { return "monitor" }
        return input ? "mic" : "speaker.wave.2"
    }

    #if os(iOS)
    init(port: AVAudioSessionPortDescription) {
        id = port.uid; name = port.portName
        switch port.portType {
        case .bluetoothA2DP, .bluetoothHFP, .bluetoothLE: symbol = "bluetooth"
        case .headsetMic: symbol = "headset"
        case .headphones: symbol = "headphones"
        case .HDMI, .displayPort: symbol = "monitor"
        case .builtInMic: symbol = "mic"
        case .builtInReceiver: symbol = "iphone"
        case .builtInSpeaker: symbol = "speaker.wave.2"
        case .airPlay: symbol = "airplayaudio"
        default: symbol = ""
        }
    }
    #endif

    init(id: String, name: String) { self.id = id; self.name = name }
}

public struct VoiceContext: Equatable, Sendable {
    public let channelID: String
    public let channelName: String
    public let spaceID: String
    public let spaceName: String
    /// A DM's call: `channelID` is the conversation, `channelName` the peer's
    /// name or the group's title, and there is no space.
    public let direct: Bool

    public init(channelID: String, channelName: String, spaceID: String, spaceName: String, direct: Bool = false) {
        self.channelID = channelID; self.channelName = channelName
        self.spaceID = spaceID; self.spaceName = spaceName
        self.direct = direct
    }

    /// How call controls name it: "#general", or a DM's name.
    public var label: String { direct ? channelName : "#\(channelName)" }
}

private final class DetachedMediaCleanup: @unchecked Sendable {
    var peer: RTCPeerConnection?
    var microphone: RTCAudioTrack?
    var remoteAudio: [RTCAudioTrack]
    var factory: RTCPeerConnectionFactory?

    init(peer: RTCPeerConnection?, microphone: RTCAudioTrack?, remoteAudio: [RTCAudioTrack], factory: RTCPeerConnectionFactory?) {
        self.peer = peer
        self.microphone = microphone
        self.remoteAudio = remoteAudio
        self.factory = factory
    }

    func finish() {
        microphone?.isEnabled = false
        remoteAudio.forEach { $0.isEnabled = false }
        peer?.close()
        microphone = nil
        remoteAudio = []
        peer = nil
        factory = nil
    }
}

@MainActor @Observable
public final class VoiceClient {
    public enum Phase: Equatable { case idle, joining, connected, reconnecting, leaving, failed }
    public var phase: Phase = .idle {
        didSet {
            // You getting in, and leaving or dropping; a cancelled join stays quiet.
            let inCall: (Phase) -> Bool = { $0 == .connected || $0 == .reconnecting }
            if oldValue == .joining && phase == .connected { sounds.play(.join, gain: outputGain) }
            else if inCall(oldValue) && !inCall(phase) { sounds.play(.leave, gain: outputGain) }
            // Out of a space's voice, however it ended (as `isActive(spaceID:)` reads
            // it). Failures clear the context first, so the space is remembered here;
            // an automatic reconnect's step through idle stays in the call.
            let space = (phase != .idle && phase != .failed) || rejoining ? context.flatMap { $0.direct ? nil : $0.spaceID } : nil
            if let left = voiceSpace, left != space { onLeftSpace?(left) }
            voiceSpace = space
            updateRing()
            #if os(iOS)
            // The broadcast extension can reach the app only while you're in a call.
            if phase == .connected, Self.canShareScreen {
                broadcastListener.start { [weak self] connection in Task { await self?.startBroadcastShare(connection) } }
            } else { broadcastListener.stop() }
            #endif
        }
    }
    /// The space whose voice you just left, so its rail activity can catch up.
    @ObservationIgnored public var onLeftSpace: ((String) -> Void)?
    @ObservationIgnored private var voiceSpace: String?
    @ObservationIgnored private var rejoining = false
    public var muted = false
    /// The channel's Speak bit: without it you join muted and stay muted
    /// (the server refuses the microphone track). Kept by `AppModel`.
    public private(set) var speakAllowed = true
    /// In a call without Speak: mute controls can't unmute.
    public var speakBlocked: Bool { !speakAllowed && phase != .idle && phase != .failed }
    public static let speakBlockedHelp = "You don't have permission to speak in this channel."
    /// The channel's Stream bit: without it Share screen hides and can't start;
    /// a share already running can still be stopped. Kept by `AppModel`; DMs allow it.
    public private(set) var streamAllowed = true
    public func setStreamAllowed(_ allowed: Bool) { if streamAllowed != allowed { streamAllowed = allowed } }
    public var deafened = false {
        didSet {
            guard deafened != oldValue else { return }
            if deafened { sounds.stopRing() }
            else if ring == .calling && phase == .connected { startOutgoingRing() }
        }
    }
    public var participants: [VoiceParticipant] = [] {
        didSet {
            // Others coming and going while you are in. A reconnect changes your
            // id, so its first roster only sets who is already here.
            defer { heardSelfID = selfID; updateRing() }
            guard phase == .connected, !deafened, let selfID, heardSelfID == selfID else { return }
            let others = { (people: [VoiceParticipant]) in Set(people.map(\.id).filter { $0 != selfID }) }
            let before = others(oldValue), after = others(participants)
            if !after.isSubset(of: before) { sounds.play(.peerJoin, gain: outputGain) }
            else if !before.isSubset(of: after) { sounds.play(.peerLeave, gain: outputGain) }
        }
    }
    /// A DM call you started, while nobody has joined it: "Calling…", then
    /// "No answer" once it stops ringing them. Nil once anyone joins, and for
    /// a call someone was already in.
    public private(set) var ring: DirectCall.Ring?
    /// Whether this call's ring was decided: it rings only when you joined it
    /// empty, and stops for good once someone joins.
    @ObservationIgnored private var ringDecided = false
    @ObservationIgnored private var ringTimeout: Task<Void, Never>?
    @ObservationIgnored private let sounds = VoiceSounds()
    @ObservationIgnored private var heardSelfID: String?
    public private(set) var sessionStartedAt: Double?
    public var outputGain = UserDefaults.standard.object(forKey: "caper.voice.outputGain") == nil
        ? 100 : min(200, max(0, UserDefaults.standard.integer(forKey: "caper.voice.outputGain")))
    public var participantGains: [String: Int] = [:]
    public var locallyMutedParticipants: Set<String> = []
    /// People currently speaking, from WebRTC audio levels (web's VoiceActivity).
    public private(set) var speakingParticipants: Set<String> = []
    @ObservationIgnored private var lastLoud: [String: Date] = [:]
    /// The loopback UI fixture's roster, whose speakers no audio level replaces.
    @ObservationIgnored private var rosterPreview = false
    public var error: String?
    public var availableInputs: [AudioDevice] = []
    public var availableOutputs: [AudioDevice] = []
    public var selectedInputID: String?
    public var selectedOutputID: String?
    /// macOS: the devices the system default input and output are now.
    public var defaultInputID: String?
    public var defaultOutputID: String?
    #if os(iOS)
    /// iPhone: calls play through the loudspeaker (the default) or, when off,
    /// the earpiece. Headphones, Bluetooth and AirPlay still take over.
    public private(set) var speakerOutput = UserDefaults.standard.object(forKey: "caper.voice.speaker") as? Bool ?? true
    /// The call plays on the phone's own speaker or earpiece, where Speaker applies.
    public private(set) var builtInOutput = true
    #endif
    public private(set) var inputGain = 100
    public private(set) var voiceProcessingStrength = 25
    /// The call's input went away and none could be reopened: muted until an
    /// unmute opens one (web's microphoneLost). iOS reroutes and never sets it.
    public private(set) var microphoneLost = false
    nonisolated static let microphoneDisconnected = "Microphone disconnected"
    nonisolated static let microphoneUnavailable = "Your microphone disconnected. Connect a microphone or choose another input and try again."
    public var noiseSuppressionStatus: String {
        if microphoneLost { return Self.microphoneDisconnected }
        switch audioDevice.denoiseMode {
        case 1: return "DPDFNet-8 HR active · on-device"
        case 2: return "DPDFNet-8 unavailable · RNNoise active · on-device"
        default: return phase == .idle || phase == .failed
            ? "On-device noise suppression starts when you test or join."
            : "Noise suppression unavailable · microphone audio stays silent."
        }
    }
    #if os(macOS)
    public var audioProcessingReport: CaperAudioProcessingReport? { audioDevice.audioProcessingReport }
    private let audioDevice: CaperMacAudioDevice
    #else
    public var audioProcessingReport: CaperIOSAudioProcessingReport? { audioDevice.audioProcessingReport }
    private let audioDevice: CaperIOSAudioDevice
    #endif
    private var comparisonPeer: RTCPeerConnection?
    private var comparisonGeneration: Int?
    public private(set) var diagnostics: VoiceDiagnostics?
    public internal(set) var context: VoiceContext?
    /// What this call lets you share; nil before joining and from APIs without screen sharing.
    public private(set) var screenShareSettings: ScreenShareSettings?
    /// Your own screen share while it runs.
    public private(set) var screenShare: OwnScreenShare?
    /// Why your share ended or runs without sound, until the next share or call.
    public var screenShareNotice: String?
    /// Participants whose screen share this device pulls.
    public private(set) var watching: Set<String> = []
    /// Watched shares' pictures by sharer, once their video arrives.
    private(set) var screenVideo: [String: RTCVideoTrack] = [:]
    /// Local video track of your own active screen share, for live self-preview.
    public private(set) var ownScreenVideo: RTCVideoTrack?
    /// Whether your next share carries the computer's sound, as the desktop
    /// pickers' Share sound switch. Remembered; on until turned off.
    public var shareSound = UserDefaults.standard.object(forKey: "caper.screenShare.sound") as? Bool ?? true {
        didSet { UserDefaults.standard.set(shareSound, forKey: "caper.screenShare.sound") }
    }
    /// Whether this device can share: the Mac through ScreenCaptureKit's picker,
    /// iPhone and iPad through the broadcast extension, in builds that embed it.
    public static var canShareScreen: Bool {
        #if os(macOS)
        true
        #else
        broadcastAvailable
        #endif
    }
    #if os(iOS)
    private static let broadcastAvailable = broadcastExtension != nil && BroadcastFrames.socketPath != nil
    #endif

    /// The broadcast upload extension's bundle ID, which the system picker offers.
    public static var broadcastExtension: String? {
        (Bundle.main.object(forInfoDictionaryKey: BroadcastFrames.extensionKey) as? String).flatMap { $0.isEmpty ? nil : $0 }
    }

    private let api: APIClient
    private var channelID: String?
    private var token: String?
    private var selfID: String?
    private var peer: RTCPeerConnection?
    private var microphone: RTCAudioTrack?
    private var publishedMID: String?
    private var subscribed: [String: String] = [:]
    private var remoteAudio: [RTCAudioTrack] = []
    private var remoteAudioByMID: [String: RTCAudioTrack] = [:]
    private var remoteVideoByMID: [String: RTCVideoTrack] = [:]
    private var participantByMID: [String: String] = [:]
    /// Each pulled track's kind (microphone, screen, screenAudio), by MID.
    private var kindByMID: [String: String] = [:]
    /// The newest roster, replayed when watching starts or stops.
    private var lastSnapshot: VoiceSnapshot?
    private var share: ShareSession?
    #if os(iOS)
    private let broadcastListener = BroadcastListener()
    #endif
    private var pollTask: Task<Void, Never>?
    private var pollRetryTask: Task<Void, Never>?
    private var controlFailedSince: ContinuousClock.Instant?
    private var stateRetryTask: Task<Void, Never>?
    private var turnTask: Task<Void, Never>?
    private var reconnectTask: Task<Void, Never>?
    private var reconnectingAttempt = false
    private var disconnectGraceTask: Task<Void, Never>?
    private var resubscribeTask: Task<Void, Never>?
    private var pullRetryTask: Task<Void, Never>?
    private var pullRetryIndex = 0
    private var mediaSubscriptionID: String?
    private var stateSequence = 0
    private var restartSequence = 0
    private var muteBeforeDeafen: Bool?
    private var snapshotRevisions = MonotonicRevision()
    private var reconnectAttempts = 0
    private var joinName = "Guest"
    private var signalingOwner: Int?
    private var generation = 0
    private var previousStatistics: VoiceStatisticsSample?
    /// Measured once per join; checks are web's first sample after joining.
    private var joinTiming: VoiceJoinTiming?
    private var joinChecks: String?
    private var delegate: PeerDelegate?
    private var factory: RTCPeerConnectionFactory?
    #if os(macOS)
    /// Records a share's computer sound for its own connection, whose factory
    /// it backs: the call's factory gives every audio sender the microphone.
    private let screenAudioDevice = CaperScreenAudioDevice()
    private var screenAudioFactory: RTCPeerConnectionFactory?
    /// The call's current TURN generation, so share sound follows renewals.
    private var turnGeneration: String?
    #endif
    private static let initializeSSL: Void = { RTCInitializeSSL() }()
    private var gatewayCreated = false
    @ObservationIgnored private lazy var gateway: Gateway = {
        gatewayCreated = true
        return Gateway(baseURL: api.baseURL, token: { [api] in await api.authorizationToken() }) { _, _ in }
    }()
    private let requestMicrophonePermission: @MainActor () async -> Bool
    #if os(iOS)
    private var audioObservers: [NSObjectProtocol] = []
    private var audioCleanup: Task<Void, Never>?
    #elseif os(macOS)
    private var macAudioCleanup: Task<Void, Never>?
    #endif

    isolated deinit {
        #if os(iOS)
        removeAudioObservers()
        audioCleanup?.cancel()
        #endif
    }

    public convenience init(api: APIClient) {
        self.init(api: api, requestMicrophonePermission: Self.microphonePermission)
    }

    init(api: APIClient, requestMicrophonePermission: @escaping @MainActor () async -> Bool) {
        self.api = api
        self.requestMicrophonePermission = requestMicrophonePermission
        #if os(macOS)
        let audioDevice = CaperMacAudioDevice()
        #else
        let audioDevice = CaperIOSAudioDevice()
        #endif
        self.audioDevice = audioDevice
        let inputGain = UserDefaults.standard.object(forKey: "caper.voice.inputGain") == nil ? 100 : UserDefaults.standard.integer(forKey: "caper.voice.inputGain")
        let initialGain = min(200, max(0, inputGain))
        let initialStrength = VoiceMessage.processingStrength(stored: UserDefaults.standard.object(forKey: VoiceMessage.processingStrengthKey))
        self.inputGain = initialGain
        voiceProcessingStrength = initialStrength
        audioDevice.inputGain = initialGain
        audioDevice.processingStrength = initialStrength
        #if os(macOS)
        for (key, select) in [("caper.voice.inputUID", true), ("caper.voice.outputUID", false)] {
            let uid = UserDefaults.standard.string(forKey: key) ?? ""
            // A remembered microphone that no longer exists is forgotten, as on web.
            if select { if !audioDevice.selectInputUID(uid) { UserDefaults.standard.removeObject(forKey: key) } }
            else { _ = audioDevice.selectOutputUID(uid) }
        }
        audioDevice.inputRoutesChanged = { [weak self] reopenFailed in
            Task { @MainActor [weak self] in await self?.inputRoutesChanged(reopenFailed: reopenFailed) }
        }
        #endif
    }

    private func ensureFactory() -> RTCPeerConnectionFactory? {
        if let factory { return factory }
        _ = Self.initializeSSL
        #if os(macOS)
        let created = CaperCreateAudioPeerFactory(audioDevice)
        #else
        let created = CaperCreateIOSAudioPeerFactory(audioDevice)
        #endif
        factory = created
        return created
    }

    static func configuration(iceServers: [IceServer]) -> RTCConfiguration {
        let configuration = RTCConfiguration()
        configuration.sdpSemantics = .unifiedPlan
        configuration.bundlePolicy = .maxBundle
        // Network recovery explicitly restarts ICE. Send pending SDP just as
        // the web client does; never wait for all STUN/TURN probes to finish.
        configuration.continualGatheringPolicy = .gatherOnce
        configuration.iceServers = iceServers.map { RTCIceServer(urlStrings: $0.urls, username: $0.username, credential: $0.credential) }
        return configuration
    }

    public func reportActivity() async {
        guard gatewayCreated else { return }
        await gateway.reportActivity()
    }

    public func join(channelID: String?, context: VoiceContext, name: String,
                     joinStartedAt: Int64 = Int64(Date().timeIntervalSince1970 * 1_000), sessionStartedAt: Double? = nil) async {
        guard phase == .idle || phase == .failed else { return }
        reconnectAttempts = 0
        await joinCall(channelID: channelID, context: context, name: name,
                       joinStartedAt: joinStartedAt, sessionStartedAt: sessionStartedAt)
    }

    private func joinCall(channelID: String?, context: VoiceContext, name: String,
                          joinStartedAt: Int64 = Int64(Date().timeIntervalSince1970 * 1_000), sessionStartedAt: Double? = nil) async {
        guard phase == .idle || phase == .failed else { return }
        #if os(iOS)
        // A prejoin comparison must be stopped before this new generation can
        // claim the same ADM. The sheet's later cleanup is intentionally stale.
        if comparisonGeneration != nil {
            audioDevice.publicationEnabled = false
            _ = audioDevice.endComparison()
            comparisonGeneration = nil; comparisonPeer = nil
        }
        #endif
        generation += 1
        let attempt = generation
        stateSequence = 0; restartSequence = 0
        joinName = name
        self.context = context
        phase = .joining; error = nil; self.channelID = channelID
        self.sessionStartedAt = sessionStartedAt ?? Double(joinStartedAt)
        joinTiming = nil; joinChecks = nil
        let clock = ContinuousClock()
        let started = clock.now
        func elapsed(_ from: ContinuousClock.Instant, _ to: ContinuousClock.Instant) -> Int {
            let duration = from.duration(to: to)
            return Int(duration.components.seconds * 1_000 + duration.components.attoseconds / 1_000_000_000_000_000)
        }
        do {
            #if os(iOS)
            // Closing the old peer and deactivating its audio session can take
            // seconds. Suspend Join, never the UI, before reusing that hardware.
            await finishAudioCleanup()
            guard generation == attempt, phase == .joining else { return }
            #endif
            guard await requestMicrophonePermission() else { throw VoiceError.permission }
            guard generation == attempt, phase == .joining else { return }
            #if os(iOS)
            try activateAudioSession()
            audioDevice.playoutEnabled = true
            installAudioObservers(generation: attempt)
            #endif
            let sessionStarted = clock.now
            // Mute or Deafen pressed while connecting is sent once connected.
            let joinedMuted = muted, joinedDeafened = deafened
            let joined: JoinResponse = try await api.media(channelID: channelID, operation: "join", body: JoinBody(name: name, muted: muted, deafened: deafened, joinStartedAt: joinStartedAt))
            guard generation == attempt, phase == .joining else {
                try? await api.media(channelID: channelID, operation: "leave", token: joined.token, body: EmptyBody())
                return
            }
            token = joined.token; selfID = joined.id; screenShareSettings = joined.screenShare
            #if os(macOS) || os(iOS)
            // A canceled or denied join must not initialize local audio. Warm
            // inference only for the current owned lease, before creating media.
            guard await prepareMicrophoneDenoise(), generation == attempt, phase == .joining else {
                throw VoiceError.setup
            }
            #endif
            guard let factory = ensureFactory() else { throw VoiceError.setup }
            let configuration = Self.configuration(iceServers: joined.iceServers)
            let constraints = RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: ["DtlsSrtpKeyAgreement": kRTCMediaConstraintsValueTrue])
            let delegate = PeerDelegate()
            guard let peer = factory.peerConnection(with: configuration, constraints: constraints, delegate: delegate) else { throw VoiceError.setup }
            self.delegate = delegate
            self.peer = peer
            delegate.receivedAudio = { [weak self, weak peer] callbackPeer, transceiver, track in
                track.isEnabled = false
                Task { @MainActor in
                    guard let self, let peer, callbackPeer === peer, self.peer === peer,
                          self.generation == attempt, (self.phase == .connected || self.phase == .joining) else {
                        track.isEnabled = false
                        return
                    }
                    track.isEnabled = false
                    track.source.volume = 0
                    self.remoteAudio.append(track)
                    if !transceiver.mid.isEmpty {
                        self.remoteAudioByMID[transceiver.mid] = track
                        if let participantID = self.participantByMID[transceiver.mid] {
                            self.applyLocalPlayback(to: track, participantID: participantID)
                        }
                    }
                }
            }
            // A watched screen share's picture; its sound arrives as audio above.
            delegate.receivedVideo = { [weak self, weak peer] callbackPeer, transceiver, track in
                Task { @MainActor in
                    guard let self, let peer, callbackPeer === peer, self.peer === peer, self.generation == attempt,
                          !transceiver.mid.isEmpty else { return }
                    self.remoteVideoByMID[transceiver.mid] = track
                    self.updateScreenVideo()
                }
            }
            delegate.connectionChanged = { [weak self, weak peer] callbackPeer, state in
                Task { @MainActor in
                    guard let self, let peer, callbackPeer === peer, self.peer === peer,
                          self.generation == attempt, self.phase == .connected else { return }
                    // Web (DISCONNECT_GRACE_MS): "disconnected" often recovers by
                    // itself within seconds; only "failed" or a lasting drop rejoins.
                    switch state {
                    case .failed: self.scheduleReconnect(generation: attempt)
                    case .disconnected: self.startDisconnectGrace(generation: attempt, peer: peer)
                    case .connected: self.disconnectGraceTask?.cancel(); self.disconnectGraceTask = nil
                    default: break
                    }
                }
            }
            // Caper runs DPDFNet-8/RNNoise in the audio device before WebRTC;
            // disable redundant software noise suppression inside WebRTC APM.
            let source = factory.audioSource(with: RTCMediaConstraints(
                mandatoryConstraints: nil,
                optionalConstraints: [
                    "googNoiseSuppression": "false",
                    "googNoiseSuppression2": "false",
                ]
            ))
            let track = factory.audioTrack(with: source, trackId: "caper-microphone")
            // Capture remains locally silenced until the server answer is applied
            // and this exact join attempt is still current.
            track.isEnabled = false
            microphone = track
            guard let transceiver = peer.addTransceiver(with: track, init: RTCRtpTransceiverInit()) else { throw VoiceError.setup }
            var directionError: NSError?
            transceiver.setDirection(.sendOnly, error: &directionError)
            if let directionError { throw directionError }
            let offer = try await peer.offer(for: RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil))
            try checkCurrentAttempt(attempt, peer: peer)
            try await peer.setLocalDescription(offer)
            try checkCurrentAttempt(attempt, peer: peer)
            let mid = transceiver.mid
            guard let local = peer.localDescription, !mid.isEmpty else { throw VoiceError.setup }
            let published: SignalingResponse = try await api.media(channelID: channelID, operation: "publish", token: joined.token, body: PublishBody(mid: mid, sessionDescription: SDP(type: "offer", sdp: local.sdp)))
            try checkCurrentAttempt(attempt, peer: peer)
            guard let answer = published.sessionDescription else { throw VoiceError.invalidAnswer }
            try await peer.setRemoteDescription(RTCSessionDescription(type: .answer, sdp: answer.sdp))
            guard generation == attempt, phase == .joining else {
                track.isEnabled = false; peer.close()
                try? await api.media(channelID: channelID, operation: "leave", token: joined.token, body: EmptyBody())
                return
            }
            let signaled = clock.now
            try await Self.waitForConnected(peer)
            try checkCurrentAttempt(attempt, peer: peer)
            let transportConnected = clock.now
            await refreshRoster(expectedGeneration: attempt, expectedPeer: peer)
            guard generation == attempt, self.peer === peer, error == nil else { throw VoiceError.setup }
            let rostered = clock.now
            let subscriptionID = await gateway.subscribeMedia(channelID: channelID, token: joined.token) { [weak self] event in
                self?.receiveMedia(event, generation: attempt, peer: peer)
            }
            guard generation == attempt, self.peer === peer else {
                await gateway.unsubscribe(subscriptionID)
                return
            }
            mediaSubscriptionID = subscriptionID
            publishedMID = mid
            joinTiming = VoiceJoinTiming(joinedMs: elapsed(started, clock.now), sessionMs: elapsed(sessionStarted, signaled),
                                         transportMs: elapsed(signaled, transportConnected), rosterMs: elapsed(transportConnected, rostered))
            phase = .connected
            reconnectingAttempt = false
            controlFailedSince = nil
            #if os(macOS) || os(iOS)
            audioDevice.publicationEnabled = !muted
            #endif
            track.isEnabled = !muted
            startLeaseRenewal(generation: attempt, peer: peer)
            if let turn = joined.turn { scheduleTurnRenewal(turn, generation: attempt, peer: peer) }
            #if os(macOS)
            turnGeneration = joined.turn?.generation
            #endif
            if muted != joinedMuted || deafened != joinedDeafened { await syncState() }
        } catch {
            guard generation == attempt else { return }
            let wasReconnecting = reconnectingAttempt
            reconnectingAttempt = false
            if wasReconnecting, !((error as? APIError)?.endsVoiceAccess == true), reconnectAttempts < 8 {
                scheduleReconnect(generation: attempt)
                return
            }
            await teardown(sendLeave: true)
            guard generation == attempt else { return }
            phase = .failed; self.error = error.localizedDescription
        }
    }

    /// Speak lost: mute at once; Speak back: unmuting is up to you again.
    public func setSpeakAllowed(_ allowed: Bool) async {
        guard speakAllowed != allowed else { return }
        speakAllowed = allowed
        if !allowed, !muted { await setMuted(true) }
    }

    public func setMuted(_ value: Bool) async {
        // Without Speak the microphone stays off for the call.
        if !value, speakBlocked { return }
        #if os(macOS)
        // Web setMuted: unmuting a lost microphone means opening one again first.
        if !value, microphoneLost {
            guard phase == .connected, audioDevice.reopenLostInput() else { error = Self.microphoneUnavailable; return }
            microphoneLost = false
            selectedInputID = audioDevice.inputUID
            if error == Self.microphoneDisconnected || error == Self.microphoneUnavailable { error = nil }
        }
        #endif
        let wasMuted = muted
        let wasDeafened = deafened
        if !value {
            muteBeforeDeafen = nil
            if deafened {
                deafened = false
                refreshLocalPlayback()
            }
        }
        muted = value
        let active = phase == .joining || phase == .connected || phase == .reconnecting
        if active {
            if wasDeafened != deafened { sounds.play(.undeafen, gain: outputGain) }
            else if wasMuted != muted { sounds.play(muted ? .mute : .unmute, gain: outputGain) }
        }
        #if os(macOS) || os(iOS)
        audioDevice.publicationEnabled = phase == .connected && !muted && comparisonGeneration == nil
        #endif
        microphone?.isEnabled = phase == .connected && !muted
        await syncState()
    }

    public func setDeafened(_ value: Bool) async {
        guard value != deafened else { return }
        if value { muteBeforeDeafen = muted; muted = true }
        else { muted = (muteBeforeDeafen ?? false) || !speakAllowed; muteBeforeDeafen = nil }
        deafened = value
        if phase == .joining || phase == .connected || phase == .reconnecting {
            sounds.play(value ? .deafen : .undeafen, gain: outputGain)
        }
        for (mid, track) in remoteAudioByMID {
            if let participantID = participantByMID[mid] { applyLocalPlayback(to: track, participantID: participantID) }
            else { track.isEnabled = false }
        }
        #if os(macOS) || os(iOS)
        audioDevice.publicationEnabled = phase == .connected && !muted && comparisonGeneration == nil
        #endif
        microphone?.isEnabled = phase == .connected && !muted
        await syncState()
    }

    public func setOutputGain(_ value: Int) {
        outputGain = min(200, max(0, value))
        UserDefaults.standard.set(outputGain, forKey: "caper.voice.outputGain")
        refreshLocalPlayback()
    }

    public func setParticipantMuted(_ value: Bool, participantID: String) {
        if value { locallyMutedParticipants.insert(participantID) }
        else { locallyMutedParticipants.remove(participantID) }
        refreshLocalPlayback(participantID: participantID)
    }

    public func setParticipantGain(_ value: Int, participantID: String) {
        participantGains[participantID] = min(200, max(0, value))
        refreshLocalPlayback(participantID: participantID)
    }

    /// Decides the ring once your own roster arrives, so joining a call
    /// someone is already in never shows "Calling…". Reconnecting keeps it.
    private func updateRing() {
        switch phase {
        case .reconnecting:
            sounds.stopRing()
            return
        case .connected:
            if ring == .calling && !deafened && !sounds.isRinging { startOutgoingRing() }
        default:
            ringDecided = false
            setRing(nil)
            return
        }
        let others = participants.filter { $0.id != selfID }.count
        if !ringDecided, context?.direct == true, let selfID, participants.contains(where: { $0.id == selfID }) {
            ringDecided = true
            setRing(others == 0 ? .calling : nil)
        } else if ring != nil, others > 0 {
            setRing(nil)
        }
    }

    private func setRing(_ value: DirectCall.Ring?) {
        guard ring != value else { return }
        let previous = ring
        ring = value
        ringTimeout?.cancel()
        sounds.stopRing()
        if value == .noAnswer {
            if previous == .calling && !deafened {
                sounds.play(.noAnswer, gain: outputGain)
            }
            return
        }
        guard value == .calling else { return }
        if !deafened && phase == .connected {
            startOutgoingRing()
        }
        ringTimeout = Task { [weak self] in
            try? await Task.sleep(for: .seconds(DirectCall.ringSeconds))
            guard !Task.isCancelled, let self, self.ring == .calling else { return }
            self.setRing(.noAnswer)
        }
    }

    private func startOutgoingRing() {
        sounds.startRing(initialDelay: 1.0, interval: 3.2) { [weak self] in
            guard let self, self.ring == .calling, self.phase == .connected, !self.deafened else { return 0 }
            return Int(Double(self.outputGain) * 0.75)
        }
    }

    public var currentSelfID: String? { selfID }
    public func isSelf(participantID: String) -> Bool { participantID == selfID }
    /// Whether you are currently speaking in your active voice call.
    public var isSelfSpeaking: Bool {
        guard phase == .connected || phase == .reconnecting, !muted, let selfID else { return false }
        return speakingParticipants.contains(selfID)
    }

    // Loopback UI fixture only: displays controls without opening capture,
    // constructing a peer, or sending media to the fixture's 503-only endpoint.
    func displayRosterPreview(context: VoiceContext, selfID: String, participants: [VoiceParticipant], speaking: Set<String> = []) {
        self.context = context
        self.selfID = selfID
        self.participants = participants
        speakingParticipants = speaking
        rosterPreview = true
        phase = .connected
    }

    public func leave() async { leaveImmediately() }

    /// Silences local audio and clears call state synchronously. iOS hardware
    /// disposal and remote cleanup must not block the UI or revive an old call.
    public func leaveImmediately() {
        reconnectAttempts = 0
        #if os(iOS)
        guard phase != .idle || comparisonGeneration != nil else { return }
        #else
        guard phase != .idle else { return }
        #endif
        generation += 1
        let oldToken = token
        let oldChannelID = channelID
        phase = .idle
        rosterPreview = false
        detachLocal()
        Task { [api] in
            if let oldToken { try? await api.media(channelID: oldChannelID, operation: "leave", token: oldToken, body: EmptyBody()) }
        }
    }

    public func isActive(channelID: String) -> Bool {
        context?.channelID == channelID && phase != .idle && phase != .failed
    }

    public func isActive(spaceID: String) -> Bool {
        context?.spaceID == spaceID && phase != .idle && phase != .failed
    }

    private func startLeaseRenewal(generation attempt: Int, peer expectedPeer: RTCPeerConnection) {
        pollTask?.cancel()
        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                do { try await Task.sleep(for: .seconds(15)) }
                catch { return }
                guard !Task.isCancelled, let self, self.generation == attempt,
                      self.peer === expectedPeer, self.phase == .connected else { return }
                await self.refreshRoster(expectedGeneration: attempt, expectedPeer: expectedPeer)
                // A call that stayed up through a lease renewal earns a fresh
                // reconnect budget; resetting on connect let a flapping call loop forever.
                if self.generation == attempt, self.phase == .connected { self.reconnectAttempts = 0 }
            }
        }
    }

    private static func isTransientControl(_ error: Error) -> Bool {
        if let apiError = error as? APIError { return apiError.retryableVoiceControl }
        return error is URLError
    }

    /// Whether a call command's refusal ends the call. A lease that lapsed
    /// while the Mac slept or was offline answers 401: the call rejoins, as
    /// web's does, and a rejoin without access still ends it.
    private static func endsCall(_ error: Error) -> Bool {
        guard let failure = error as? APIError else { return false }
        return failure.endsVoiceAccess && failure.status != 401
    }

    private func refreshRoster(expectedGeneration attempt: Int, expectedPeer peer: RTCPeerConnection) async {
        guard (phase == .connected || phase == .joining), let token, self.peer === peer, generation == attempt else { return }
        let started = ContinuousClock.now
        do {
            let snapshot: VoiceSnapshot = try await api.media(channelID: channelID, operation: "snapshot", token: token, body: EmptyBody())
            guard generation == attempt, self.peer === peer, (phase == .connected || phase == .joining) else { return }
            controlFailedSince = nil
            pollRetryTask?.cancel(); pollRetryTask = nil
            try await apply(snapshot: snapshot, generation: attempt, peer: peer, token: token)
        } catch {
            guard generation == attempt else { return }
            if Self.endsCall(error) {
                detachLocal(); phase = .failed; self.error = "Voice access ended. Rejoin to recover."
            } else if phase == .connected, Self.isTransientControl(error) {
                let firstFailure = controlFailedSince ?? started
                controlFailedSince = firstFailure
                if firstFailure.duration(to: .now) >= .seconds(30) {
                    scheduleReconnect(generation: attempt)
                } else {
                    pollRetryTask?.cancel()
                    pollRetryTask = Task { [weak self, weak peer] in
                        try? await Task.sleep(for: .seconds(3))
                        guard !Task.isCancelled, let self, let peer,
                              self.generation == attempt, self.peer === peer, self.phase == .connected else { return }
                        self.pollRetryTask = nil
                        await self.refreshRoster(expectedGeneration: attempt, expectedPeer: peer)
                    }
                }
            } else {
                scheduleReconnect(generation: attempt)
            }
        }
    }

    private func receiveMedia(_ event: [String: Any], generation attempt: Int, peer expectedPeer: RTCPeerConnection) {
        guard generation == attempt, peer === expectedPeer else { return }
        if event["type"] as? String == "subscription.error" {
            let status = event["status"] as? Int
            if let status, [403, 404].contains(status) {
                detachLocal(); phase = .failed; error = "Voice access ended. Rejoin to recover."
            } else if status == 401 {
                // The call's lease lapsed (see `endsCall`): rejoin.
                scheduleReconnect(generation: attempt)
            } else {
                mediaSubscriptionID = nil
                resubscribeMedia(generation: attempt, peer: expectedPeer)
            }
            return
        }
        guard event["type"] as? String == "snapshot",
              let data = try? JSONSerialization.data(withJSONObject: event),
              let snapshot = try? JSONDecoder().decode(VoiceSnapshot.self, from: data) else { return }
        Task { [weak self, weak expectedPeer] in
            guard let self, let expectedPeer, let token = self.token,
                  self.generation == attempt, self.peer === expectedPeer else { return }
            do { try await self.apply(snapshot: snapshot, generation: attempt, peer: expectedPeer, token: token) }
            catch {
                guard self.generation == attempt, self.peer === expectedPeer else { return }
                if Self.endsCall(error) {
                    self.detachLocal(); self.phase = .failed; self.error = "Voice access ended. Rejoin to recover."
                } else { self.scheduleReconnect(generation: attempt) }
            }
        }
    }

    private func apply(snapshot: VoiceSnapshot, generation attempt: Int, peer: RTCPeerConnection, token: String) async throws {
        guard generation == attempt, self.peer === peer else { return }
        let callChannelID = channelID
        try await acquireSignaling(generation: attempt, peer: peer)
        defer { releaseSignaling(generation: attempt, peer: peer) }
        // An equal revision is replayed on purpose: the lease refresh and the
        // unavailable-pull retry must be able to reconcile the same roster again.
        guard snapshot.revision == snapshotRevisions.latest || snapshotRevisions.accept(snapshot.revision) else { return }
        lastSnapshot = snapshot
        participants = snapshot.participants
        sessionStartedAt = snapshot.sessionStartedAt
        // A share that ended is not watched again when its sharer shares later.
        let sharing = Set(snapshot.participants.filter(\.sharing).map(\.id))
        if !watching.isSubset(of: sharing) { watching.formIntersection(sharing) }
        reconcileScreenShare()
        var unavailable = false
        // Microphones play at once; a screen share only while someone watches it.
        let wanted = Set(snapshot.participants.filter { $0.id != selfID }.flatMap { participant in
            participant.tracks.filter { $0.kind == "microphone" || watching.contains(participant.id) }
        }.map(\.id))
        for departed in Set(subscribed.keys).subtracting(wanted) {
            if let mid = subscribed.removeValue(forKey: departed) {
                if let track = remoteAudioByMID.removeValue(forKey: mid) {
                    track.isEnabled = false
                    remoteAudio.removeAll { $0 === track }
                }
                remoteVideoByMID.removeValue(forKey: mid)
                participantByMID.removeValue(forKey: mid)
                kindByMID.removeValue(forKey: mid)
                updateScreenVideo()
                do { try await api.media(channelID: callChannelID, operation: "close", token: token, body: CloseBody(mid: mid)) }
                catch let failure as APIError where failure.status == 404 {
                    // Web closeMid: the server already dropped subscriptions to a
                    // participant who left, so this is done, not lost voice access.
                } catch where Self.isTransientControl(error) {
                    // Departed audio is already stopped locally; transient close
                    // errors during a deploy must not drop an active call.
                }
                guard generation == attempt, self.peer === peer else { return }
            }
        }
        for participant in snapshot.participants where participant.id != selfID {
            for track in participant.tracks where wanted.contains(track.id) && subscribed[track.id] == nil {
                guard generation == attempt, self.peer === peer else { return }
                let response: SignalingResponse
                do { response = try await api.media(channelID: callChannelID, operation: "subscribe", token: token, body: SubscribeBody(trackId: track.id)) }
                catch let failure as APIError where failure.status == 404 && failure.code == "track_gone" {
                    // Web: a newcomer's track is listed at publication but pullable
                    // only once its media flows. Retry instead of waiting for a new revision.
                    try checkCurrentAttempt(attempt, peer: peer)
                    unavailable = true
                    continue
                } catch let failure as APIError where failure.status == 409 || failure.isApiDraining {
                    // Another negotiation or explicit pre-mutation API drain;
                    // pull this track on the next retry without dropping the call.
                    try checkCurrentAttempt(attempt, peer: peer)
                    unavailable = true
                    continue
                }
                try checkCurrentAttempt(attempt, peer: peer)
                guard let mid = response.tracks?.first?.mid, !mid.isEmpty else { throw VoiceError.invalidAnswer }
                if let offer = response.sessionDescription {
                    try await peer.setRemoteDescription(RTCSessionDescription(type: .offer, sdp: offer.sdp))
                    try checkCurrentAttempt(attempt, peer: peer)
                    let answer = try await peer.answer(for: RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil))
                    try checkCurrentAttempt(attempt, peer: peer)
                    try await peer.setLocalDescription(answer)
                    try checkCurrentAttempt(attempt, peer: peer)
                    guard generation == attempt, self.peer === peer, let local = peer.localDescription else { return }
                    try await api.media(channelID: callChannelID, operation: "negotiate", token: token, body: NegotiateBody(sessionDescription: SDP(type: "answer", sdp: local.sdp)))
                } else if response.requiresImmediateRenegotiation == true { throw VoiceError.invalidAnswer }
                guard generation == attempt, self.peer === peer else { return }
                subscribed[track.id] = mid
                participantByMID[mid] = participant.id
                kindByMID[mid] = track.kind
                // Watching a share again can reuse its MID, whose transceiver
                // never reports receiving again: take the receiver's track.
                let receiver = peer.transceivers.first { $0.mid == mid }?.receiver.track
                if let video = receiver as? RTCVideoTrack, remoteVideoByMID[mid] == nil { remoteVideoByMID[mid] = video }
                if let audio = receiver as? RTCAudioTrack, remoteAudioByMID[mid] == nil, track.kind != "microphone" {
                    remoteAudio.append(audio); remoteAudioByMID[mid] = audio
                }
                if let audio = remoteAudioByMID[mid] { applyLocalPlayback(to: audio, participantID: participant.id) }
                updateScreenVideo()
            }
        }
        schedulePullRetry(unavailable: unavailable, generation: attempt, peer: peer)
    }

    /// Starts pulling a participant's screen share and its sound. Only people
    /// in the call can watch; microphones keep playing either way.
    public func watchScreen(participantID: String) async {
        guard phase == .connected, participantID != selfID, !watching.contains(participantID),
              participants.contains(where: { $0.id == participantID && $0.sharing }) else { return }
        watching.insert(participantID)
        await replayRoster()
    }

    /// Stops pulling a participant's screen share, so it costs no bandwidth.
    public func unwatchScreen(participantID: String) async {
        guard watching.remove(participantID) != nil else { return }
        updateScreenVideo()
        await replayRoster()
    }

    /// Leaving the call's conversation stops watching every share in it.
    public func unwatchAllScreens() async {
        guard !watching.isEmpty else { return }
        watching = []
        updateScreenVideo()
        await replayRoster()
    }

    /// Reconciles subscriptions with the newest roster after `watching` changed.
    private func replayRoster() async {
        guard phase == .connected, let snapshot = lastSnapshot, let token, let peer else { return }
        let attempt = generation
        do { try await apply(snapshot: snapshot, generation: attempt, peer: peer, token: token) }
        catch {
            guard generation == attempt, self.peer === peer else { return }
            if Self.endsCall(error) {
                detachLocal(); phase = .failed; self.error = "Voice access ended. Rejoin to recover."
            } else { scheduleReconnect(generation: attempt) }
        }
    }

    /// Publishes each watched sharer's video once both its track and its owner are known.
    private func updateScreenVideo() {
        var next: [String: RTCVideoTrack] = [:]
        for (mid, track) in remoteVideoByMID {
            if let id = participantByMID[mid], watching.contains(id) { next[id] = track }
        }
        if next.count != screenVideo.count || next.contains(where: { screenVideo[$0.key] !== $0.value }) { screenVideo = next }
    }

    /// Shares a display, window or app chosen in the system picker, with the
    /// computer's sound when `shareSound` is on. Returns once the share is
    /// live, refused, or the picker was closed. iPhone and iPad start sharing
    /// from the system's broadcast picker instead (`startBroadcastShare`).
    public func startScreenShare() async {
        #if os(macOS)
        guard phase == .connected, share == nil, streamAllowed, let settings = screenShareSettings,
              let factory, let peer, let token else { return }
        guard settings.maxShares > 0 else { error = "Screen sharing is turned off."; return }
        let attempt = generation
        let callChannelID = channelID
        screenShareNotice = nil
        let source = factory.videoSource(forScreenCast: true)
        let sound = shareSound ? screenAudioDevice : nil
        let capture = ScreenCapture(source: source, sound: sound, maxHeight: settings.maxHeight, frameRate: settings.maxFrameRate)
        // Closing the picker is not an error.
        guard let filter = await capture.pick() else { capture.stop(); return }
        guard generation == attempt, self.peer === peer, phase == .connected, share == nil else { capture.stop(); return }
        let session = ShareSession { _ in capture.stop() }
        share = session
        screenShare = OwnScreenShare()
        // The system's Stop sharing, or the shared window closing.
        capture.ended = { [weak self, weak session] in
            guard let self, let session, self.share === session else { return }
            Task { await self.stopScreenShare() }
        }
        do { try await capture.start(filter) } catch {
            if share === session { endScreenShare() }
            self.error = "Caper couldn’t capture your screen. Allow Screen Recording for Caper in System Settings › Privacy & Security."
            return
        }
        guard share === session, generation == attempt else { return }
        await publishScreenShare(session, source: source, factory: factory, peer: peer, token: token,
                                 channelID: callChannelID, settings: settings, attempt: attempt)
        // Once the call's signaling is free again: sound has its own connection.
        guard sound != nil, share === session, session.publishedAt != nil, generation == attempt else { return }
        await startShareSound(session, iceServers: peer.configuration.iceServers, token: token, channelID: callChannelID)
        #endif
    }

    #if os(iOS)
    /// The broadcast extension connected after you chose Caper in the system's
    /// broadcast picker: shares its frames, or tells it why it can't, which the
    /// system shows. Shares without sound, as the Mac does.
    private func startBroadcastShare(_ connection: BroadcastConnection) async {
        guard phase == .connected, share == nil, let settings = screenShareSettings,
              let factory, let peer, let token else {
            connection.finish(share != nil ? "You’re already sharing your screen." : BroadcastFrames.noCall)
            return
        }
        guard streamAllowed else { connection.finish("You don’t have permission to share your screen here."); return }
        guard settings.maxShares > 0 else { connection.finish("Screen sharing is turned off."); return }
        let attempt = generation
        let callChannelID = channelID
        let source = factory.videoSource(forScreenCast: true)
        let session = ShareSession { reason in connection.finish(reason ?? BroadcastFrames.ended) }
        share = session
        screenShare = OwnScreenShare()
        // The system's Stop, from the status bar or Control Center.
        connection.ended = { [weak self, weak session] in
            guard let self, let session, self.share === session else { return }
            Task { await self.stopScreenShare() }
        }
        connection.start(source: source, maxHeight: settings.maxHeight, frameRate: settings.maxFrameRate)
        screenShareNotice = "Your screen is shared without sound: Caper can’t send this device’s sound yet."
        await publishScreenShare(session, source: source, factory: factory, peer: peer, token: token,
                                 channelID: callChannelID, settings: settings, attempt: attempt)
    }
    #endif

    /// Sends a running capture as the call's screen track at the API's caps.
    private func publishScreenShare(_ session: ShareSession, source: RTCVideoSource, factory: RTCPeerConnectionFactory,
                                    peer: RTCPeerConnection, token: String, channelID callChannelID: String?,
                                    settings: ScreenShareSettings, attempt: Int) async {
        do {
            try await acquireSignaling(generation: attempt, peer: peer)
            defer { releaseSignaling(generation: attempt, peer: peer) }
            guard share === session else { return }
            let track = factory.videoTrack(with: source, trackId: "caper-screen")
            ownScreenVideo = track
            let options = RTCRtpTransceiverInit()
            options.direction = .sendOnly
            options.streamIds = ["caper-screen"]
            let encoding = RTCRtpEncodingParameters()
            encoding.maxBitrateBps = NSNumber(value: settings.maxBitrateKbps * 1_000)
            encoding.maxFramerate = NSNumber(value: settings.maxFrameRate)
            encoding.scaleResolutionDownBy = NSNumber(value: 1.0)
            options.sendEncodings = [encoding]
            guard let transceiver = peer.addTransceiver(with: track, init: options) else { throw VoiceError.setup }
            // Keep full resolution over frame rate so shared text stays sharp.
            let params = transceiver.sender.parameters
            params.degradationPreference = NSNumber(value: RTCDegradationPreference.maintainResolution.rawValue)
            transceiver.sender.parameters = params
            session.transceiver = transceiver
            let offer = try await peer.offer(for: RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil))
            try checkCurrentAttempt(attempt, peer: peer)
            try await peer.setLocalDescription(offer)
            try checkCurrentAttempt(attempt, peer: peer)
            guard let local = peer.localDescription, !transceiver.mid.isEmpty else { throw VoiceError.setup }
            let response: SignalingResponse
            do {
                response = try await api.media(channelID: callChannelID, operation: "share", token: token,
                                               body: ShareBody(mid: transceiver.mid, sessionDescription: SDP(type: "offer", sdp: local.sdp)))
            } catch let failure as APIError where (failure.status < 500 && failure.status != 408) || failure.isApiDraining {
                // Refused before reaching the provider (limit, permission, draining):
                // the offer was never answered, so roll it back; the microphone stays.
                try? await peer.setLocalDescription(RTCSessionDescription(type: .rollback, sdp: ""))
                transceiver.stopInternal()
                session.transceiver = nil
                throw failure
            }
            try checkCurrentAttempt(attempt, peer: peer)
            guard let answer = response.sessionDescription else { throw VoiceError.invalidAnswer }
            try await peer.setRemoteDescription(RTCSessionDescription(type: .answer, sdp: answer.sdp))
            // Stopped while starting: the next roster stops it on the server too.
            guard share === session else { return }
            session.publishedAt = Date()
            screenShare?.published = true
            scheduleShareCheck(session)
        } catch {
            var refusal: String?
            if let failure = error as? APIError, (failure.status < 500 && failure.status != 408) || failure.isApiDraining {
                refusal = Self.shareRefusal(failure)
            }
            if share === session { endScreenShare(reason: refusal); screenShareNotice = nil }
            guard generation == attempt, self.peer === peer else { return }
            if let refusal {
                self.error = refusal
            } else if !(error is CancellationError) {
                // A provider failure ended this participant on the server, as
                // after a failed microphone publication.
                scheduleReconnect(generation: attempt)
            }
        }
    }

    #if os(macOS)
    /// Sends a live share's computer sound from a second, send-only connection
    /// (`share-audio`). Failing leaves the share running without sound, and says so.
    private func startShareSound(_ session: ShareSession, iceServers: [RTCIceServer], token: String, channelID callChannelID: String?) async {
        let startedGeneration = turnGeneration
        if screenAudioFactory == nil { screenAudioFactory = CaperCreateAudioPeerFactory(screenAudioDevice) }
        do {
            guard let factory = screenAudioFactory else { throw VoiceError.setup }
            let configuration = Self.configuration(iceServers: [])
            configuration.iceServers = iceServers
            let constraints = RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: ["DtlsSrtpKeyAgreement": kRTCMediaConstraintsValueTrue])
            let delegate = PeerDelegate()
            guard let peer = factory.peerConnection(with: configuration, constraints: constraints, delegate: delegate) else { throw VoiceError.setup }
            session.sound = peer; session.soundDelegate = delegate
            // Computer sound is not a voice: no echo cancellation, noise
            // suppression or gain control on it.
            let plain = RTCMediaConstraints(mandatoryConstraints: [
                "googEchoCancellation": kRTCMediaConstraintsValueFalse, "googAutoGainControl": kRTCMediaConstraintsValueFalse,
                "googNoiseSuppression": kRTCMediaConstraintsValueFalse, "googHighpassFilter": kRTCMediaConstraintsValueFalse,
            ], optionalConstraints: nil)
            let track = factory.audioTrack(with: factory.audioSource(with: plain), trackId: "caper-screen-audio")
            let options = RTCRtpTransceiverInit()
            options.direction = .sendOnly
            options.streamIds = ["caper-screen"]
            guard let transceiver = peer.addTransceiver(with: track, init: options) else { throw VoiceError.setup }
            let offer = try await peer.offer(for: RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil))
            try await peer.setLocalDescription(offer)
            guard share === session, session.sound === peer else { return }
            guard let local = peer.localDescription, !transceiver.mid.isEmpty else { throw VoiceError.setup }
            let response: SignalingResponse = try await api.media(channelID: callChannelID, operation: "share-audio", token: token,
                                                                  body: ShareBody(mid: transceiver.mid, sessionDescription: SDP(type: "offer", sdp: local.sdp)))
            guard share === session, session.sound === peer else { return }
            guard let answer = response.sessionDescription else { throw VoiceError.invalidAnswer }
            try await peer.setRemoteDescription(RTCSessionDescription(type: .answer, sdp: answer.sdp))
            guard share === session, session.sound === peer else { return }
            session.soundReady = true
            screenShare?.audio = true
            // TURN renewed while this connected: move it to the new credentials.
            if let current = turnGeneration, current != startedGeneration, let servers = self.peer?.configuration.iceServers {
                scheduleShareSoundRestart(iceServers: servers, turnGeneration: current)
            }
        } catch {
            guard share === session else { return }
            session.closeSound()
            screenShareNotice = "Your screen is shared without sound. Stop and share again to try with sound."
        }
    }

    /// Serializes share-sound ICE restarts so overlapping TURN renewals never
    /// race SDP negotiation on the sound peer connection.
    private func scheduleShareSoundRestart(iceServers: [RTCIceServer], turnGeneration: String) {
        guard let session = share, session.sound != nil, session.soundReady else { return }
        session.soundRestartTask?.cancel()
        session.soundRestartTask = Task { [weak self] in
            await self?.restartShareSound(iceServers: iceServers, turnGeneration: turnGeneration)
        }
    }

    /// Moves the share's sound connection to the call's fresh TURN credentials
    /// with an ICE restart (`share-audio-restart`), before the old ones are
    /// revoked. A failed try is rolled back, so the sound keeps flowing on the
    /// old credentials while it retries.
    private func restartShareSound(iceServers: [RTCIceServer], turnGeneration: String) async {
        guard let session = share, session.soundReady, let peer = session.sound, let token else { return }
        let callChannelID = channelID
        for attempt in 0..<5 {
            guard !Task.isCancelled else { return }
            if attempt > 0 {
                try? await Task.sleep(for: .seconds(1 << attempt))
                guard !Task.isCancelled, share === session, session.sound === peer else { return }
            }
            do {
                let configuration = peer.configuration
                configuration.iceServers = iceServers
                guard peer.setConfiguration(configuration) else { throw VoiceError.setup }
                peer.restartIce()
                let offer = try await peer.offer(for: RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil))
                try await peer.setLocalDescription(offer)
                guard !Task.isCancelled, share === session, session.sound === peer else { return }
                guard let local = peer.localDescription else { throw VoiceError.setup }
                let response: SignalingResponse = try await api.media(channelID: callChannelID, operation: "share-audio-restart", token: token,
                                                                      body: ShareSoundRestartBody(generation: turnGeneration, sessionDescription: SDP(type: "offer", sdp: local.sdp)))
                guard !Task.isCancelled, share === session, session.sound === peer else { return }
                guard let answer = response.sessionDescription else { throw VoiceError.invalidAnswer }
                try await peer.setRemoteDescription(RTCSessionDescription(type: .answer, sdp: answer.sdp))
                return
            } catch {
                guard share === session, session.sound === peer else { return }
                if peer.signalingState == .haveLocalOffer {
                    try? await peer.setLocalDescription(RTCSessionDescription(type: .rollback, sdp: ""))
                }
                guard !Task.isCancelled else { return }
                // A newer TURN generation, or a share without sound on the
                // server, makes retrying pointless; the next renewal tries again.
                if let failure = error as? APIError, failure.status == 404 || failure.status == 409 { return }
            }
        }
    }
    #endif

    /// What a refused share tells you: the server's limit and switch wording, else Caper's.
    nonisolated static func shareRefusal(_ failure: APIError) -> String {
        switch failure.code {
        case "share_limit", "share_off": return failure.message
        case "already_sharing": return "You’re already sharing your screen."
        default: return failure.status == 403 ? "You don’t have permission to share your screen here."
            : "Your screen share couldn’t start. Try again."
        }
    }

    /// Stops your screen share; the call and microphone carry on.
    public func stopScreenShare(notice: String? = nil) async {
        guard let session = share else { return }
        let published = session.publishedAt != nil
        endScreenShare(reason: notice)
        screenShareNotice = notice
        // An unpublished share is rolled back by its own start.
        guard published, phase == .connected, let token else { return }
        // A lost response is retried by the next roster (reconcileScreenShare).
        try? await api.media(channelID: channelID, operation: "share-stop", token: token, body: EmptyBody())
    }

    /// Answers "Still sharing?": the share runs another check period.
    public func confirmScreenShare() async {
        guard let session = share, session.publishedAt != nil, let token else { return }
        for attempt in 0...4 {
            do {
                try await api.media(channelID: channelID, operation: "share-confirm", token: token, body: EmptyBody())
                guard share === session else { return }
                scheduleShareCheck(session)
                return
            } catch let failure as APIError where failure.status == 403 || failure.status == 404 {
                // The share already ended, or you lost the Stream permission.
                guard share === session else { return }
                await stopScreenShare(notice: "Your screen share ended.")
                return
            } catch {
                guard share === session else { return }
                if attempt < 4, Self.isTransientControl(error) {
                    try? await Task.sleep(for: .seconds(1 << attempt))
                    guard share === session else { return }
                    continue
                }
                self.error = "Your answer didn’t reach Caper. Try again."
                return
            }
        }
    }

    /// Asks "Still sharing?" after the check period; nobody answering stops the share.
    private func scheduleShareCheck(_ session: ShareSession) {
        guard let settings = screenShareSettings else { return }
        session.timer?.cancel()
        screenShare?.checkDeadline = nil
        #if os(iOS)
        ShareCheckNotice.remove()
        #endif
        session.timer = Task { [weak self, weak session] in
            try? await Task.sleep(for: .seconds(settings.checkAfterSeconds))
            guard !Task.isCancelled, let self, let session, self.share === session else { return }
            let deadline = Date().addingTimeInterval(settings.answerWithinSeconds)
            self.screenShare?.checkDeadline = deadline
            #if os(iOS)
            // Sharing usually puts another app in front, so the question also
            // arrives as a notification with Keep sharing and Stop sharing.
            ShareCheckNotice.post(detail: ScreenSharePresentation.checkDetail(deadline: deadline, now: Date()))
            #endif
            try? await Task.sleep(for: .seconds(settings.answerWithinSeconds))
            guard !Task.isCancelled, self.share === session else { return }
            await self.stopScreenShare(notice: "Your screen share stopped because nobody answered “Still sharing?”.")
        }
    }

    /// Stops local capture and retires the share's sender without renegotiating:
    /// the server closes its MID, and later offers list it as inactive.
    /// `reason` is what the iPhone's broadcast extension shows as it stops.
    private func endScreenShare(reason: String? = nil) {
        guard let session = share else { return }
        share = nil; screenShare = nil; ownScreenVideo = nil
        session.timer?.cancel()
        #if os(iOS)
        ShareCheckNotice.remove()
        #endif
        session.stopCapture(reason)
        session.closeSound()
        if let transceiver = session.transceiver, !transceiver.isStopped {
            transceiver.sender.track = nil
            var directionError: NSError?
            transceiver.setDirection(.inactive, error: &directionError)
        }
    }

    /// Keeps your share and the roster in agreement after missed responses.
    private func reconcileScreenShare() {
        let listed = participants.first { $0.id == selfID }?.sharing == true
        if listed, share == nil, let token {
            // A stop whose response was lost.
            let callChannelID = channelID
            Task { [api] in try? await api.media(channelID: callChannelID, operation: "share-stop", token: token, body: EmptyBody()) }
        } else if !listed, let session = share, let publishedAt = session.publishedAt,
                  // A roster sent just before the share committed can arrive after it.
                  Date().timeIntervalSince(publishedAt) > 5 {
            Task { await self.stopScreenShare(notice: "Your screen share ended.") }
        }
    }

    /// Web PULL_RETRY_DELAYS_MS: re-read the roster until every listed track pulls.
    private func schedulePullRetry(unavailable: Bool, generation attempt: Int, peer expectedPeer: RTCPeerConnection) {
        guard unavailable else { pullRetryIndex = 0; return }
        let delays = [250, 250, 500, 500, 1_000, 2_000, 4_000, 8_000]
        guard pullRetryTask == nil, pullRetryIndex < delays.count else { return }
        let delay = delays[pullRetryIndex]
        pullRetryIndex += 1
        pullRetryTask = Task { [weak self, weak expectedPeer] in
            try? await Task.sleep(for: .milliseconds(delay))
            guard !Task.isCancelled, let self, let expectedPeer,
                  self.generation == attempt, self.peer === expectedPeer else { return }
            self.pullRetryTask = nil
            await self.refreshRoster(expectedGeneration: attempt, expectedPeer: expectedPeer)
        }
    }

    /// Web DISCONNECT_GRACE_MS: rejoin only if the transport stays down.
    private func startDisconnectGrace(generation attempt: Int, peer expectedPeer: RTCPeerConnection) {
        guard disconnectGraceTask == nil else { return }
        disconnectGraceTask = Task { [weak self, weak expectedPeer] in
            try? await Task.sleep(for: .seconds(10))
            guard !Task.isCancelled, let self, let expectedPeer,
                  self.generation == attempt, self.peer === expectedPeer else { return }
            self.disconnectGraceTask = nil
            if expectedPeer.connectionState != .connected { self.scheduleReconnect(generation: attempt) }
        }
    }

    /// The gateway drops a subscription that errored; the call itself is still up.
    private func resubscribeMedia(generation attempt: Int, peer expectedPeer: RTCPeerConnection) {
        guard resubscribeTask == nil, let token else { return }
        let callChannelID = channelID
        resubscribeTask = Task { [weak self, weak expectedPeer] in
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled, let self, let expectedPeer,
                  self.generation == attempt, self.peer === expectedPeer, self.phase == .connected else { return }
            self.resubscribeTask = nil
            let id = await self.gateway.subscribeMedia(channelID: callChannelID, token: token) { [weak self] event in
                self?.receiveMedia(event, generation: attempt, peer: expectedPeer)
            }
            guard self.generation == attempt, self.peer === expectedPeer else {
                await self.gateway.unsubscribe(id); return
            }
            self.mediaSubscriptionID = id
            // Catch up on anything the dropped subscription missed.
            await self.refreshRoster(expectedGeneration: attempt, expectedPeer: expectedPeer)
        }
    }

    private func applyLocalPlayback(to track: RTCAudioTrack, participantID: String) {
        let participantGain = participantGains[participantID] ?? 100
        track.source.volume = Double(outputGain * participantGain) / 10_000
        track.isEnabled = !deafened && !locallyMutedParticipants.contains(participantID)
    }

    private func refreshLocalPlayback(participantID: String? = nil) {
        for (mid, track) in remoteAudioByMID {
            guard let id = participantByMID[mid], participantID == nil || participantID == id else { continue }
            applyLocalPlayback(to: track, participantID: id)
        }
    }

    private func syncState() async {
        guard phase == .connected, let token, let expectedPeer = peer else { return }
        let attempt = generation
        let expectedChannelID = channelID
        stateSequence += 1
        let body = StateBody(muted: muted, deafened: deafened, sequence: stateSequence)
        do {
            try await api.media(channelID: expectedChannelID, operation: "state", token: token, body: body)
            guard generation == attempt, peer === expectedPeer else { return }
            stateRetryTask?.cancel(); stateRetryTask = nil
        }
        catch let failure as APIError where failure.endsVoiceAccess {
            guard generation == attempt, peer === expectedPeer else { return }
            // A lapsed lease rejoins, sending this state with the join.
            guard Self.endsCall(failure) else { scheduleReconnect(generation: attempt); return }
            generation += 1
            detachLocal(); phase = .failed; error = "Voice access ended. Rejoin to recover."
        } catch {
            guard generation == attempt, peer === expectedPeer else { return }
            if Self.isTransientControl(error) {
                stateRetryTask?.cancel()
                stateRetryTask = Task { [weak self, weak expectedPeer] in
                    try? await Task.sleep(for: .seconds(1))
                    guard !Task.isCancelled, let self, let expectedPeer,
                          self.generation == attempt, self.peer === expectedPeer, self.phase == .connected else { return }
                    self.stateRetryTask = nil
                    await self.syncState()
                }
            } else {
                self.error = "Couldn’t update your mute or deafen status. Try again."
            }
        }
    }

    private func teardown(sendLeave: Bool) async {
        let oldToken = token
        let oldChannelID = channelID
        detachLocal()
        if sendLeave, let oldToken { try? await api.media(channelID: oldChannelID, operation: "leave", token: oldToken, body: EmptyBody()) }
    }

    private func detachLocal(preservingContext: Bool = false) {
        diagnostics = nil; previousStatistics = nil; joinTiming = nil; joinChecks = nil
        pollTask?.cancel(); pollTask = nil
        pollRetryTask?.cancel(); pollRetryTask = nil; controlFailedSince = nil
        stateRetryTask?.cancel(); stateRetryTask = nil
        turnTask?.cancel(); turnTask = nil
        reconnectTask?.cancel(); reconnectTask = nil
        disconnectGraceTask?.cancel(); disconnectGraceTask = nil
        resubscribeTask?.cancel(); resubscribeTask = nil
        pullRetryTask?.cancel(); pullRetryTask = nil; pullRetryIndex = 0
        if let mediaSubscriptionID { Task { await gateway.unsubscribe(mediaSubscriptionID) } }
        mediaSubscriptionID = nil
        // Leaving the call ends your share and every watched one. A reconnect
        // says so in place of the live share's notice.
        if preservingContext, share != nil { screenShareNotice = "Your screen share ended." }
        endScreenShare()
        screenShareSettings = nil; watching = []; screenVideo = [:]
        remoteVideoByMID = [:]; kindByMID = [:]; lastSnapshot = nil
        let oldFactory: RTCPeerConnectionFactory? = preservingContext ? nil : factory
        if !preservingContext { factory = nil }
        let mediaCleanup = DetachedMediaCleanup(peer: peer, microphone: microphone, remoteAudio: remoteAudio, factory: oldFactory)
        peer = nil; delegate = nil; microphone = nil
        remoteAudio = []; remoteAudioByMID = [:]; participantByMID = [:]
        #if os(macOS) || os(iOS)
        audioDevice.publicationEnabled = false
        #if os(iOS)
        audioDevice.playoutEnabled = false
        removeAudioObservers()
        let previousCleanup = audioCleanup
        CallAudioSession.active = false
        audioCleanup = Task.detached(priority: .userInitiated) { [audioDevice] in
            await previousCleanup?.value
            _ = audioDevice.endComparison()
            mediaCleanup.finish()
            audioDevice.releaseIdleDenoise()
            let audio = RTCAudioSession.sharedInstance()
            audio.lockForConfiguration()
            try? audio.setActive(false)
            audio.unlockForConfiguration()
        }
        #else
        _ = audioDevice.endComparison()
        let previousCleanup = macAudioCleanup
        macAudioCleanup = Task.detached(priority: .userInitiated) { [audioDevice] in
            await previousCleanup?.value
            mediaCleanup.finish()
            audioDevice.releaseIdleDenoise()
        }
        #endif
        comparisonPeer = nil; comparisonGeneration = nil
        #else
        if mediaCleanup.peer != nil || mediaCleanup.microphone != nil || !mediaCleanup.remoteAudio.isEmpty || mediaCleanup.factory != nil {
            Task.detached(priority: .userInitiated) {
                mediaCleanup.finish()
            }
        }
        #endif
        token = nil; selfID = nil; subscribed = [:]; participants = []; sessionStartedAt = nil
        publishedMID = nil; snapshotRevisions = MonotonicRevision(); signalingOwner = nil
        channelID = nil
        // An automatic reconnect rejoins the same call, where everyone else keeps
        // their id: keep each person's volume and Mute for me, as web does.
        if !preservingContext { context = nil; participantGains = [:]; locallyMutedParticipants = []; microphoneLost = false; screenShareNotice = nil }
    }

    private func scheduleReconnect(generation attempt: Int) {
        guard generation == attempt, (phase == .connected || phase == .joining) else { return }
        guard reconnectTask == nil else { return }
        reconnectAttempts += 1
        guard reconnectAttempts <= 8 else {
            generation += 1; detachLocal(); phase = .failed; error = "Connection lost. Please join again."
            return
        }
        let nextAttempt = attempt + 1
        let oldToken = token, oldChannelID = channelID, oldName = joinName, oldContext = context
        generation = nextAttempt
        phase = .reconnecting
        detachLocal(preservingContext: true)
        phase = .reconnecting
        if let oldToken { Task { [api] in try? await api.media(channelID: oldChannelID, operation: "leave", token: oldToken, body: EmptyBody()) } }
        reconnectTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(min(pow(2, Double(self?.reconnectAttempts ?? 1)), 5)))
            guard !Task.isCancelled, let self, self.generation == nextAttempt, self.phase == .reconnecting else { return }
            self.reconnectTask = nil
            self.rejoining = true; self.phase = .idle; self.rejoining = false
            guard let oldContext else { return }
            self.reconnectingAttempt = true
            await self.joinCall(channelID: oldChannelID, context: oldContext, name: oldName)
        }
    }

    private func scheduleTurnRenewal(_ turn: TurnGeneration, generation attempt: Int, peer: RTCPeerConnection) {
        turnTask?.cancel()
        turnTask = Task { [weak self, weak peer] in
            try? await Task.sleep(for: .milliseconds(max(1_000, turn.refreshAfterMs)))
            guard !Task.isCancelled, let self, let peer,
                  self.generation == attempt, self.peer === peer, self.phase == .connected else { return }
            await self.renewTurn(current: turn, generation: attempt, peer: peer)
        }
    }

    private func renewTurn(current: TurnGeneration, generation attempt: Int, peer: RTCPeerConnection) async {
        guard let token, generation == attempt, self.peer === peer else { return }
        let callChannelID = channelID
        do {
            let response: TurnResponse = try await retryControl(generation: attempt, peer: peer) {
                try await self.api.media(channelID: callChannelID, operation: "turn", token: token, body: TurnRequest(generation: current.generation))
            }
            guard generation == attempt, self.peer === peer else { return }
            if response.turn.generation == current.generation {
                scheduleTurnRenewal(response.turn, generation: attempt, peer: peer)
                return
            }
            try await acquireSignaling(generation: attempt, peer: peer)
            defer { releaseSignaling(generation: attempt, peer: peer) }
            let configuration = peer.configuration
            configuration.iceServers = response.iceServers.map { RTCIceServer(urlStrings: $0.urls, username: $0.username, credential: $0.credential) }
            guard peer.setConfiguration(configuration) else { throw VoiceError.setup }
            restartSequence += 1
            let sequence = restartSequence
            peer.restartIce()
            let offer = try await peer.offer(for: RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil))
            try checkCurrentAttempt(attempt, peer: peer)
            try await peer.setLocalDescription(offer)
            try checkCurrentAttempt(attempt, peer: peer)
            guard generation == attempt, self.peer === peer, let local = peer.localDescription else { throw CancellationError() }
            let restarted: SignalingResponse = try await retryControl(generation: attempt, peer: peer) {
                try await self.api.media(channelID: callChannelID, operation: "restart-ice", token: token, body: RestartBody(generation: response.turn.generation, sequence: sequence, sessionDescription: SDP(type: "offer", sdp: local.sdp)))
            }
            guard generation == attempt, self.peer === peer else { return }
            guard let answer = restarted.sessionDescription else { throw VoiceError.invalidAnswer }
            try await peer.setRemoteDescription(RTCSessionDescription(type: .answer, sdp: answer.sdp))
            guard generation == attempt, self.peer === peer else { return }
            try await retryControl(generation: attempt, peer: peer) {
                try await self.api.media(channelID: callChannelID, operation: "restart-ice-ack", token: token, body: RestartAckBody(generation: response.turn.generation, sequence: sequence))
            }
            guard generation == attempt, self.peer === peer else { return }
            scheduleTurnRenewal(response.turn, generation: attempt, peer: peer)
            #if os(macOS)
            // The share's sound connection used the same credentials; it
            // restarts on its own, outside the call's signaling.
            let iceServers = configuration.iceServers, renewed = response.turn.generation
            turnGeneration = renewed
            scheduleShareSoundRestart(iceServers: iceServers, turnGeneration: renewed)
            #endif
        } catch {
            guard generation == attempt, self.peer === peer else { return }
            releaseSignaling(generation: attempt, peer: peer)
            if Self.endsCall(error) {
                detachLocal(); phase = .failed; self.error = "Voice access ended. Rejoin to recover."
            } else { scheduleReconnect(generation: attempt) }
        }
    }

    private func checkCurrentAttempt(_ attempt: Int, peer: RTCPeerConnection) throws {
        try Task.checkCancellation()
        guard generation == attempt, self.peer === peer else { throw CancellationError() }
    }

    private func acquireSignaling(generation attempt: Int, peer: RTCPeerConnection) async throws {
        while signalingOwner != nil {
            try Task.checkCancellation()
            guard generation == attempt, self.peer === peer else { throw CancellationError() }
            try await Task.sleep(for: .milliseconds(25))
        }
        guard generation == attempt, self.peer === peer else { throw CancellationError() }
        signalingOwner = attempt
    }

    private func releaseSignaling(generation attempt: Int, peer: RTCPeerConnection) {
        if signalingOwner == attempt, self.peer === peer { signalingOwner = nil }
    }

    private func retryControl<T>(generation expectedGeneration: Int, peer expectedPeer: RTCPeerConnection, _ operation: () async throws -> T) async throws -> T {
        var delay = 1.0
        for attempt in 0..<4 {
            try Task.checkCancellation()
            guard generation == expectedGeneration, peer === expectedPeer else { throw CancellationError() }
            do {
                let result = try await operation()
                guard generation == expectedGeneration, peer === expectedPeer else { throw CancellationError() }
                return result
            }
            catch is CancellationError { throw CancellationError() }
            catch let failure as APIError {
                guard failure.retryableVoiceControl, attempt < 3 else { throw failure }
            } catch let error as URLError {
                guard attempt < 3 else { throw error }
            }
            try await Task.sleep(for: .seconds(delay)); delay *= 2
        }
        throw VoiceError.timeout
    }

    public func refreshAudioDevices() async {
        #if os(iOS)
        let audio = AVAudioSession.sharedInstance()
        availableInputs = audio.currentRoute.inputs.map { AudioDevice(port: $0) }
        availableOutputs = audio.currentRoute.outputs.map { AudioDevice(port: $0) }
        selectedInputID = audio.currentRoute.inputs.first?.uid
        selectedOutputID = audio.currentRoute.outputs.first?.uid
        let outputs = audio.currentRoute.outputs.map(\.portType)
        builtInOutput = outputs.allSatisfy { $0 == .builtInSpeaker || $0 == .builtInReceiver }
        #else
        availableInputs = CaperMacAudioDevice.inputRoutes().map { AudioDevice(id: $0.uid, name: $0.name) }
        availableOutputs = CaperMacAudioDevice.outputRoutes().map { AudioDevice(id: $0.uid, name: $0.name) }
        selectedInputID = audioDevice.inputUID
        selectedOutputID = audioDevice.outputUID
        defaultInputID = CaperMacAudioDevice.defaultRouteUID(true)
        defaultOutputID = CaperMacAudioDevice.defaultRouteUID(false)
        #endif
    }

    /// A device menu's rows: following the system default first, named for
    /// the device it is now, then every other device once. `id` "" follows
    /// the default; `isDefault` marks the row that shows the Default tag.
    public func deviceRows(input: Bool) -> [(id: String, name: String, isDefault: Bool)] {
        let devices = input ? availableInputs : availableOutputs
        let current = devices.first { $0.id == (input ? defaultInputID : defaultOutputID) }
        return [("", current?.name ?? "System default", current != nil)]
            + devices.filter { $0.id != current?.id }.map { ($0.id, $0.name, false) }
    }

    /// The `deviceRows` id shown as chosen: a pin to the default's device
    /// shows on the default's row.
    public func chosenDeviceRow(input: Bool) -> String {
        let selected = (input ? selectedInputID : selectedOutputID) ?? ""
        return selected == (input ? defaultInputID : defaultOutputID) ? "" : selected
    }

    /// RMS of the latest natural microphone-comparison chunk (local input meter).
    func microphoneComparisonLevel() -> Float { audioDevice.comparisonLevel }

    func prepareMicrophoneDenoise() async -> Bool {
        #if os(iOS)
        let attempt = generation
        await finishAudioCleanup()
        guard generation == attempt else { return false }
        if phase == .idle || phase == .failed {
            do { try activateAudioSession() } catch { return false }
        }
        #elseif os(macOS)
        let attempt = generation
        while let cleanup = macAudioCleanup {
            await cleanup.value
            if macAudioCleanup == cleanup { macAudioCleanup = nil }
        }
        guard generation == attempt else { return false }
        #endif
        let device = audioDevice
        let ready = await Task.detached(priority: .userInitiated) { device.prepareDenoise() }.value
        if !ready {
            #if os(iOS)
            releaseIdleAudioPreparation()
            #else
            audioDevice.releaseIdleDenoise()
            #endif
        }
        return ready
    }

    #if os(iOS)
    func releaseIdleAudioPreparation() {
        guard audioCleanup == nil else { return }
        if (phase == .idle || phase == .failed) && comparisonGeneration == nil {
            audioDevice.releaseIdleDenoise()
            deactivateAudioSession()
        }
    }
    #endif

    /// Keep publication gated through recording and playback; stale tests cannot open a replacement call.
    func beginMicrophoneComparison() -> Int? {
        #if os(iOS)
        guard audioCleanup == nil else { return nil }
        #endif
        if phase == .idle || phase == .failed {
            #if os(iOS)
            do { try activateAudioSession() } catch { return nil }
            #endif
            guard comparisonGeneration == nil || comparisonGeneration == generation && comparisonPeer == nil,
                  audioDevice.beginComparison() else {
                #if os(iOS)
                releaseIdleAudioPreparation()
                #else
                audioDevice.releaseIdleDenoise()
                #endif
                return nil
            }
            comparisonGeneration = generation
            return generation
        }
        guard phase == .connected, let peer else { return nil }
        if let attempt = comparisonGeneration {
            guard attempt == generation, comparisonPeer === peer else { return nil }
            return audioDevice.beginComparison() ? attempt : nil
        }
        audioDevice.publicationEnabled = false
        guard audioDevice.beginComparison() else {
            audioDevice.publicationEnabled = !muted
            return nil
        }
        comparisonPeer = peer; comparisonGeneration = generation
        return generation
    }

    #if os(macOS)
    func finishMicrophoneRecording(generation attempt: Int) -> CaperAudioComparison? {
        guard generation == attempt, comparisonGeneration == attempt,
              ((phase == .idle || phase == .failed) && comparisonPeer == nil ||
               phase == .connected && comparisonPeer === peer) else { return nil }
        return audioDevice.endComparison()
    }
    #else
    func finishMicrophoneRecording(generation attempt: Int) -> CaperIOSAudioComparison? {
        guard generation == attempt, comparisonGeneration == attempt,
              ((phase == .idle || phase == .failed) && comparisonPeer == nil ||
               phase == .connected && comparisonPeer === peer) else { return nil }
        return audioDevice.endComparison()
    }
    #endif

    func endMicrophoneComparison(generation attempt: Int) {
        guard generation == attempt, comparisonGeneration == attempt,
              ((phase == .idle || phase == .failed) && comparisonPeer == nil ||
               phase == .connected && comparisonPeer === peer) else { return }
        _ = audioDevice.endComparison()
        if let attempt = comparisonGeneration, attempt == generation, phase == .connected,
           let oldPeer = comparisonPeer, oldPeer === peer {
            audioDevice.publicationEnabled = !muted
        }
        comparisonPeer = nil; comparisonGeneration = nil
        #if os(iOS)
        if phase == .idle || phase == .failed { deactivateAudioSession() }
        #endif
    }

    #if os(macOS)
    func comparisonOutputDeviceID() -> UInt32 { audioDevice.resolvedOutputDeviceID }

    /// Web recoverMicrophone, for the cases CoreAudio does not reroute by itself:
    /// the device list changed, or capture could not follow a new system default.
    /// A selected input that vanished is forgotten and the system default reopened
    /// once. When no input can be opened the call stays connected but muted.
    private func inputRoutesChanged(reopenFailed: Bool) async {
        await refreshAudioDevices()
        let chosen = audioDevice.inputUID
        var lost = reopenFailed || availableInputs.isEmpty
        if !chosen.isEmpty, !availableInputs.contains(where: { $0.id == chosen }) {
            UserDefaults.standard.removeObject(forKey: "caper.voice.inputUID")
            if audioDevice.selectInputUID("") { selectedInputID = "" } else { lost = true }
        }
        // A chosen output that went away (headphones unplugged) plays through
        // the system default instead of nothing.
        let output = audioDevice.outputUID
        if !output.isEmpty, !availableOutputs.isEmpty, !availableOutputs.contains(where: { $0.id == output }),
           audioDevice.selectOutputUID("") {
            UserDefaults.standard.removeObject(forKey: "caper.voice.outputUID")
            selectedOutputID = ""
        }
        guard lost, phase == .connected, !rosterPreview, !microphoneLost else { return }
        microphoneLost = true
        // Undeafening must not unmute a dead input.
        if deafened { muteBeforeDeafen = true }
        error = Self.microphoneDisconnected
        await setMuted(true)
    }

    @discardableResult public func selectInput(_ uid: String) -> Bool {
        guard audioDevice.selectInputUID(uid) else { return false }
        selectedInputID = uid
        UserDefaults.standard.set(uid, forKey: "caper.voice.inputUID")
        return true
    }

    @discardableResult public func selectOutput(_ uid: String) -> Bool {
        guard audioDevice.selectOutputUID(uid) else { return false }
        selectedOutputID = uid
        UserDefaults.standard.set(uid, forKey: "caper.voice.outputUID")
        return true
    }
    #endif

    public func setInputGain(_ value: Int) {
        inputGain = min(200, max(0, value))
        audioDevice.inputGain = inputGain
        UserDefaults.standard.set(inputGain, forKey: "caper.voice.inputGain")
    }

    public func setVoiceProcessingStrength(_ value: Int) {
        voiceProcessingStrength = min(100, max(0, value))
        audioDevice.processingStrength = voiceProcessingStrength
        UserDefaults.standard.set(voiceProcessingStrength, forKey: VoiceMessage.processingStrengthKey)
    }

    /// Web: RMS >= 0.004 counts as speech, released 180 ms after the last loud
    /// sample, and a muted participant is never shown speaking.
    nonisolated static let speakingThreshold = 0.004
    nonisolated static let speakingRelease: TimeInterval = 0.18

    nonisolated static func speaking(levels: [String: Double], muted: Set<String>, lastLoud: inout [String: Date], now: Date) -> Set<String> {
        for (id, level) in levels where level >= speakingThreshold && !muted.contains(id) { lastLoud[id] = now }
        lastLoud = lastLoud.filter { !muted.contains($0.key) && now.timeIntervalSince($0.value) < speakingRelease }
        return Set(lastLoud.keys)
    }

    /// Samples inbound (per participant) and local microphone audio levels once.
    public func sampleSpeaking() async {
        guard phase == .connected, let peer else {
            if !rosterPreview { clearSpeaking() }
            return
        }
        // Nobody can light up while everyone is muted, so skip the stats read.
        // `self.`: the `muted` set declared further down shadows the property here.
        guard participants.contains(where: { $0.id == selfID ? !self.muted : !$0.muted }) else {
            clearSpeaking()
            return
        }
        let attempt = generation
        let report: RTCStatisticsReport = await withCheckedContinuation { continuation in
            peer.statistics { continuation.resume(returning: $0) }
        }
        guard generation == attempt, self.peer === peer, phase == .connected else { return }
        var levels: [String: Double] = [:]
        for stat in report.statistics.values {
            guard (stat.values["kind"] as? String) == "audio",
                  let level = (stat.values["audioLevel"] as? NSNumber)?.doubleValue, level.isFinite else { continue }
            // Shared computer sound is not the sharer speaking.
            if stat.type == "inbound-rtp", let mid = stat.values["mid"] as? String, let id = participantByMID[mid],
               kindByMID[mid] ?? "microphone" == "microphone" {
                levels[id] = max(levels[id] ?? 0, level)
            } else if stat.type == "media-source", let selfID {
                levels[selfID] = max(levels[selfID] ?? 0, level)
            }
        }
        var muted = Set(participants.filter(\.muted).map(\.id))
        if let selfID { if self.muted { muted.insert(selfID) } else { muted.remove(selfID) } }
        let next = Self.speaking(levels: levels, muted: muted, lastLoud: &lastLoud, now: Date())
        if next != speakingParticipants { speakingParticipants = next }
    }

    public func clearSpeaking() {
        lastLoud = [:]
        if !speakingParticipants.isEmpty { speakingParticipants = [] }
    }

    public func refreshDiagnostics() async {
        guard phase == .connected, let peer else { return }
        let attempt = generation
        let report: RTCStatisticsReport = await withCheckedContinuation { continuation in
            peer.statistics { continuation.resume(returning: $0) }
        }
        guard generation == attempt, self.peer === peer, phase == .connected else { return }
        let stats = report.statistics.mapValues { VoiceStatistic(type: $0.type, values: $0.values) }
        let (read, sample) = VoiceDiagnostics.read(stats, timestampUs: report.timestamp_us, previous: previousStatistics)
        var current = read
        if joinTiming != nil, joinChecks == nil { joinChecks = current.checks }
        current.checks = joinChecks; current.timing = joinTiming
        diagnostics = current
        previousStatistics = sample
    }

    private static func microphonePermission() async -> Bool {
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized: return true
        case .notDetermined: return await AVCaptureDevice.requestAccess(for: .audio)
        default: return false
        }
    }

    #if os(iOS)
    private func finishAudioCleanup() async {
        while let cleanup = audioCleanup {
            await cleanup.value
            // Cancel/rejoin can append another cleanup while this actor yields.
            if audioCleanup == cleanup { audioCleanup = nil }
        }
    }

    private func activateAudioSession() throws {
        let audio = RTCAudioSession.sharedInstance()
        audio.lockForConfiguration()
        defer { audio.unlockForConfiguration() }
        try audio.setCategory(.playAndRecord, with: speakerOutput ? [.allowBluetooth, .defaultToSpeaker] : [.allowBluetooth])
        try audio.setMode(.voiceChat)
        try AVAudioSession.sharedInstance().setPreferredSampleRate(48_000)
        try AVAudioSession.sharedInstance().setPreferredIOBufferDuration(0.02)
        try audio.setActive(true)
        applySpeakerRoute(audio)
        CallAudioSession.active = true
    }

    /// Speaker on: the loudspeaker, or the earpiece when off. Applies at once
    /// to a call or microphone test in progress and to every later one.
    public func setSpeakerOutput(_ on: Bool) {
        speakerOutput = on
        UserDefaults.standard.set(on, forKey: "caper.voice.speaker")
        guard CallAudioSession.active else { return }
        let audio = RTCAudioSession.sharedInstance()
        audio.lockForConfiguration()
        // A category change only reroutes; the route observer keeps the call's unit.
        try? audio.setCategory(.playAndRecord, with: on ? [.allowBluetooth, .defaultToSpeaker] : [.allowBluetooth])
        try? audio.setMode(.voiceChat)
        applySpeakerRoute(audio)
        audio.unlockForConfiguration()
        Task { await refreshAudioDevices() }
    }

    /// `.defaultToSpeaker` normally picks the loudspeaker; this also moves a
    /// call that iOS left on the earpiece, and clears the override when off.
    /// The caller holds the session's configuration lock.
    private func applySpeakerRoute(_ audio: RTCAudioSession) {
        guard speakerOutput else { try? audio.overrideOutputAudioPort(.none); return }
        let earpiece = AVAudioSession.sharedInstance().currentRoute.outputs.contains { $0.portType == .builtInReceiver }
        if earpiece { try? audio.overrideOutputAudioPort(.speaker) }
    }

    private func deactivateAudioSession() {
        CallAudioSession.active = false
        let audio = RTCAudioSession.sharedInstance()
        audio.lockForConfiguration()
        try? audio.setActive(false)
        audio.unlockForConfiguration()
    }

    private func installAudioObservers(generation attempt: Int) {
        removeAudioObservers()
        let center = NotificationCenter.default
        audioObservers.append(center.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { [weak self] note in
            Task { @MainActor in
                guard self?.generation == attempt else { return }
                self?.handleAudioInterruption(note, generation: attempt)
            }
        })
        audioObservers.append(center.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { [weak self] note in
            let raw = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
            let reason = raw.flatMap(AVAudioSession.RouteChangeReason.init(rawValue:))
            Task { @MainActor in
                guard let self, self.generation == attempt else { return }
                // Starting the voice unit, the join chime or a category/override
                // change also posts route changes. Only a device appearing or
                // leaving needs the unit rebuilt; rebuilding on every notice made
                // each rejoin trigger the next one.
                guard reason == .oldDeviceUnavailable || reason == .newDeviceAvailable else {
                    await self.refreshAudioDevices()
                    return
                }
                self.audioDevice.audioRouteInterrupted() // fail closed before route reconfiguration
                await self.refreshAudioDevices()
                if self.generation == attempt && self.phase == .connected { self.scheduleReconnect(generation: attempt) }
            }
        })
        audioObservers.append(center.addObserver(forName: AVAudioSession.mediaServicesWereLostNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in
                guard let self, self.generation == attempt else { return }
                self.audioDevice.audioRouteInterrupted()
                self.microphone?.isEnabled = false
            }
        })
        audioObservers.append(center.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in
                guard let self, self.generation == attempt, self.phase == .connected else { return }
                do {
                    try self.activateAudioSession()
                    guard self.generation == attempt, self.phase == .connected else { return }
                    self.scheduleReconnect(generation: attempt)
                } catch { self.scheduleReconnect(generation: attempt) }
            }
        })
    }

    private func removeAudioObservers() {
        let center = NotificationCenter.default
        audioObservers.forEach(center.removeObserver)
        audioObservers = []
    }

    private func handleAudioInterruption(_ note: Notification, generation attempt: Int) {
        guard let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
              let type = AVAudioSession.InterruptionType(rawValue: raw) else { return }
        if type == .began {
            audioDevice.audioRouteInterrupted()
            microphone?.isEnabled = false
        }
        else if phase == .connected,
                let optionsRaw = note.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt,
                AVAudioSession.InterruptionOptions(rawValue: optionsRaw).contains(.shouldResume) {
            do { try activateAudioSession(); scheduleReconnect(generation: attempt) }
            catch { scheduleReconnect(generation: attempt) }
        } else if phase == .connected {
            muted = true
            microphone?.isEnabled = false
            error = "Audio was interrupted. Unmute when you are ready to resume."
            Task { [weak self] in
                guard let self, self.generation == attempt else { return }
                await self.syncState()
            }
        }
    }
    #endif

    static func waitForConnected(_ peer: RTCPeerConnection) async throws {
        let deadline = ContinuousClock.now + .seconds(12)
        while peer.connectionState != .connected {
            try Task.checkCancellation()
            guard peer.connectionState != .failed, ContinuousClock.now < deadline else { throw VoiceError.timeout }
            try await Task.sleep(for: .milliseconds(50))
        }
    }
}

/// Your running screen share: its sender, when the server accepted it, and its
/// "Still sharing?" timer. `stopCapture` ends the platform capture, with why.
@MainActor private final class ShareSession {
    var transceiver: RTCRtpTransceiver?
    var publishedAt: Date?
    var timer: Task<Void, Never>?
    /// The computer sound's own connection, while the share sends sound.
    var sound: RTCPeerConnection?
    var soundDelegate: PeerDelegate?
    var soundReady = false
    var soundRestartTask: Task<Void, Never>?
    let stopCapture: @MainActor (String?) -> Void
    init(stopCapture: @escaping @MainActor (String?) -> Void) { self.stopCapture = stopCapture }
    /// Closes the sound connection off the main thread, as leaving closes the call's.
    func closeSound() {
        soundRestartTask?.cancel(); soundRestartTask = nil
        soundReady = false
        guard sound != nil else { return }
        let cleanup = DetachedMediaCleanup(peer: sound, microphone: nil, remoteAudio: [], factory: nil)
        sound = nil; soundDelegate = nil
        Task.detached(priority: .userInitiated) { cleanup.finish() }
    }
}

private struct TurnRequest: Encodable { let generation: String }
private struct CloseBody: Encodable { let mid: String }
private enum VoiceError: LocalizedError { case setup, invalidAnswer, permission, timeout
    var errorDescription: String? {
        switch self {
        case .setup: return "The audio connection could not be prepared."
        case .invalidAnswer: return "Couldn’t connect to the call. Try again."
        case .permission: return "Microphone permission is required to join voice."
        case .timeout: return "The voice connection timed out."
        }
    }
}

private final class PeerDelegate: NSObject, RTCPeerConnectionDelegate, @unchecked Sendable {
    var receivedAudio: (@Sendable (RTCPeerConnection, RTCRtpTransceiver, RTCAudioTrack) -> Void)?
    var receivedVideo: (@Sendable (RTCPeerConnection, RTCRtpTransceiver, RTCVideoTrack) -> Void)?
    var connectionChanged: (@Sendable (RTCPeerConnection, RTCPeerConnectionState) -> Void)?
    func peerConnection(_ peerConnection: RTCPeerConnection, didChange stateChanged: RTCSignalingState) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didAdd stream: RTCMediaStream) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didRemove stream: RTCMediaStream) {}
    func peerConnectionShouldNegotiate(_ peerConnection: RTCPeerConnection) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didChange newState: RTCIceConnectionState) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didChange newState: RTCIceGatheringState) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didGenerate candidate: RTCIceCandidate) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didRemove candidates: [RTCIceCandidate]) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didOpen dataChannel: RTCDataChannel) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didChange newState: RTCPeerConnectionState) { connectionChanged?(peerConnection, newState) }
    func peerConnection(_ peerConnection: RTCPeerConnection, didStartReceivingOn transceiver: RTCRtpTransceiver) {
        if let track = transceiver.receiver.track as? RTCAudioTrack { receivedAudio?(peerConnection, transceiver, track) }
        else if let track = transceiver.receiver.track as? RTCVideoTrack { receivedVideo?(peerConnection, transceiver, track) }
    }
}

private extension RTCPeerConnection {
    func offer(for constraints: RTCMediaConstraints) async throws -> RTCSessionDescription { try await withCheckedThrowingContinuation { continuation in offer(for: constraints) { value, error in value.map { continuation.resume(returning: $0) } ?? continuation.resume(throwing: error ?? VoiceError.setup) } } }
    func answer(for constraints: RTCMediaConstraints) async throws -> RTCSessionDescription { try await withCheckedThrowingContinuation { continuation in answer(for: constraints) { value, error in value.map { continuation.resume(returning: $0) } ?? continuation.resume(throwing: error ?? VoiceError.setup) } } }
    func setLocalDescription(_ description: RTCSessionDescription) async throws { try await withCheckedThrowingContinuation { continuation in setLocalDescription(description) { error in error.map { continuation.resume(throwing: $0) } ?? continuation.resume() } } }
    func setRemoteDescription(_ description: RTCSessionDescription) async throws { try await withCheckedThrowingContinuation { continuation in setRemoteDescription(description) { error in error.map { continuation.resume(throwing: $0) } ?? continuation.resume() } } }
}
