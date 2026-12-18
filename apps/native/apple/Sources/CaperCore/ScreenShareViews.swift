import Foundation
import MetalKit
import WebRTC
#if os(macOS)
import AppKit
public typealias ScreenVideoBase = NSView
#else
import UIKit
public typealias ScreenVideoBase = UIView
#endif

/// Someone's shared screen, drawn with Metal and letterboxed in its bounds.
/// It plays no sound: the share's sound plays with the call's audio.
@MainActor public final class ScreenVideoView: ScreenVideoBase {
    #if os(macOS)
    private let renderer = RTCMTLNSVideoView(frame: .zero)
    #else
    private let renderer = RTCMTLVideoView(frame: .zero)
    #endif
    /// What the track feeds: the renderer, drawn only when its picture changes.
    private let sink: ScreenVideoSink
    private weak var track: RTCVideoTrack?
    private var participantID: String?
    private weak var voice: VoiceClient?
    private let observation = ScreenVideoObservation()
    /// Whether the picture arrived, to hide the "Connecting…" placeholder.
    public var receivingChanged: ((Bool) -> Void)?

    public init() {
        sink = ScreenVideoSink(renderer)
        super.init(frame: .zero)
        #if os(macOS)
        wantsLayer = true
        layer?.backgroundColor = NSColor(srgbRed: 9 / 255, green: 10 / 255, blue: 12 / 255, alpha: 1).cgColor
        #else
        backgroundColor = UIColor(red: 9 / 255, green: 10 / 255, blue: 12 / 255, alpha: 1)
        renderer.videoContentMode = .scaleAspectFit
        isUserInteractionEnabled = false
        #endif
        addSubview(renderer)
        setAccessibilityHiddenRecursively()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    isolated deinit {
        observation.stop()
        track?.remove(sink)
    }

    private func setAccessibilityHiddenRecursively() {
        #if os(macOS)
        renderer.setAccessibilityElement(false)
        #else
        renderer.isAccessibilityElement = false
        #endif
    }

    /// Shows the participant's share while it is watched; nil detaches it.
    public func show(participantID: String?, voice: VoiceClient?) {
        self.participantID = participantID; self.voice = voice
        guard participantID != nil, let voice else { attach(nil); observation.stop(); return }
        observation.start(reading: { [weak self, weak voice] in
            guard let self, let voice, let id = self.participantID else { return nil as RTCVideoTrack? }
            return voice.screenVideo[id]
        }) { [weak self] track in self?.attach(track) }
    }

    /// Shows your own active screen share's local video track.
    public func showOwn(voice: VoiceClient?) {
        self.participantID = nil; self.voice = voice
        guard let voice else { attach(nil); observation.stop(); return }
        observation.start(reading: { [weak voice] in voice?.ownScreenVideo }) { [weak self] track in
            self?.attach(track)
        }
    }

    private func attach(_ next: RTCVideoTrack?) {
        guard next !== track else { return }
        track?.remove(sink)
        track = next
        next?.add(sink)
        receivingChanged?(next != nil)
    }

    #if os(macOS)
    public override func layout() { super.layout(); renderer.frame = bounds; sink.redraw() }
    public override func viewDidChangeBackingProperties() { super.viewDidChangeBackingProperties(); sink.redraw() }
    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { track?.remove(sink) } else if let track { track.add(sink); sink.redraw() }
    }
    #else
    public override func layoutSubviews() { super.layoutSubviews(); renderer.frame = bounds; sink.redraw() }
    public override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil { track?.remove(sink) } else if let track { track.add(sink); sink.redraw() }
    }
    #endif
}

/// Feeds the share's frames to the renderer and draws each new picture once.
/// The renderer's MTKView otherwise redraws its last frame on every display
/// refresh (60–120 Hz, re-uploading and presenting) even while the share is
/// still, so its clock is paused and frames, layout and backing changes draw
/// instead. Without that MTKView the renderer keeps drawing on its own.
private final class ScreenVideoSink: NSObject, RTCVideoRenderer, @unchecked Sendable {
    private let renderer: RTCVideoRenderer
    private let metal: MTKView?
    private let lock = NSLock()
    private var drawPending = false

    #if os(macOS)
    @MainActor init(_ renderer: RTCMTLNSVideoView) {
        self.renderer = renderer
        metal = renderer.subviews.lazy.compactMap { $0 as? MTKView }.first { $0.delegate === renderer }
        metal?.isPaused = true
        metal?.enableSetNeedsDisplay = false
    }
    #else
    @MainActor init(_ renderer: RTCMTLVideoView) {
        self.renderer = renderer
        metal = renderer.subviews.lazy.compactMap { $0 as? MTKView }.first { $0.delegate === renderer }
        metal?.isPaused = true
        metal?.enableSetNeedsDisplay = false
    }
    #endif

    func setSize(_ size: CGSize) { renderer.setSize(size) }

    func renderFrame(_ frame: RTCVideoFrame?) {
        renderer.renderFrame(frame)
        if frame != nil { redraw() }
    }

    /// Draws the latest frame on the main thread; a burst of calls draws once.
    func redraw() {
        guard metal != nil else { return }
        lock.lock(); let pending = drawPending; drawPending = true; lock.unlock()
        guard !pending else { return }
        DispatchQueue.main.async { [self] in
            lock.lock(); drawPending = false; lock.unlock()
            MainActor.assumeIsolated {
                #if os(macOS)
                guard let metal, metal.window?.occlusionState.contains(.visible) != false else { return }
                #else
                guard let metal, metal.window != nil, UIApplication.shared.applicationState != .background else { return }
                #endif
                metal.draw()
            }
        }
    }
}

/// Re-reads an observable value until stopped.
@MainActor private final class ScreenVideoObservation {
    private var generation: UInt64 = 0
    private var track: (() -> Void)?

    func start<Value>(reading: @escaping () -> Value, update: @escaping (Value) -> Void) {
        generation &+= 1
        let current = generation
        track = { [weak self] in
            guard let self, current == self.generation else { return }
            let value = withObservationTracking(reading) { [weak self] in
                Task { @MainActor [weak self] in
                    guard let self, current == self.generation else { return }
                    self.track?()
                }
            }
            guard current == self.generation else { return }
            update(value)
        }
        track?()
    }

    func stop() {
        generation &+= 1
        track = nil
    }
}

/// One live share in your call, as the shares panel lists it.
public struct ScreenSharer: Identifiable, Equatable {
    public let id: String
    public let name: String
    public let isSelf: Bool
    /// You opened it: its picture and sound are pulled.
    public let watching: Bool
}

/// Web's screen-share wording and rules, shared by the Mac and iPhone hosts.
@MainActor public enum ScreenSharePresentation {
    /// Everyone sharing in your call, you first; empty unless connected.
    public static func sharers(_ model: AppModel) -> [ScreenSharer] {
        let voice = model.voice
        guard voice.phase == .connected else { return [] }
        let list = voice.participants.compactMap { participant -> ScreenSharer? in
            let isSelf = voice.isSelf(participantID: participant.id)
            let sharing = isSelf ? voice.screenShare?.published == true : participant.sharing
            guard sharing else { return nil }
            let name = isSelf ? (model.account?.displayName ?? participant.name) : participant.name
            return ScreenSharer(
                id: participant.id,
                name: name,
                isSelf: isSelf,
                watching: voice.watching.contains(participant.id)
            )
        }
        return LiveNow.selfFirst(list) { $0.isSelf }
    }

    /// Whether the open conversation is your call's: shares show above it,
    /// and leaving it stops watching them.
    public static func here(_ model: AppModel) -> Bool {
        let voice = model.voice
        guard voice.phase == .connected, let context = voice.context else { return false }
        if let channel = model.visitChannel, model.visit != nil { return channel.id == context.channelID }
        if context.direct { return model.selectedDirectMessageID == context.channelID }
        return model.selectedDirectMessageID == nil && model.selectedChannelID == context.channelID
    }

    /// Whether the shares panel shows: a share in the call, or why yours ended.
    public static func showsPanel(_ model: AppModel) -> Bool {
        here(model) && (!sharers(model).isEmpty || model.voice.screenShareNotice != nil)
    }

    /// "Sam is sharing their screen" / "You are sharing your screen".
    public static func cardText(_ sharer: ScreenSharer) -> (name: String, rest: String) {
        sharer.isSelf ? ("You", " are sharing your screen") : (sharer.name, " is sharing their screen")
    }

    /// This device can share now: connected, sharing on, the channel's Stream
    /// bit (DMs always), and a device that can (`VoiceClient.canShareScreen`).
    public static func canShare(_ voice: VoiceClient) -> Bool {
        VoiceClient.canShareScreen && voice.phase == .connected && voice.streamAllowed && (voice.screenShareSettings?.maxShares ?? 0) > 0
    }

    /// Every share slot is taken by someone else.
    public static func full(_ model: AppModel) -> Bool {
        let voice = model.voice
        return voice.screenShare == nil && sharers(model).count >= (voice.screenShareSettings?.maxShares ?? 0)
    }

    /// The share toggle's tooltip, as web's.
    public static func toggleHelp(_ model: AppModel) -> String {
        let voice = model.voice
        if voice.screenShare != nil { return "Stop sharing" }
        guard full(model) else { return "Share your screen" }
        let limit = voice.screenShareSettings?.maxShares ?? 0
        return limit == 1 ? "Someone is already sharing" : "\(limit) people are already sharing"
    }

    public static func toggle(_ model: AppModel) {
        let voice = model.voice
        if voice.screenShare != nil { CaperHaptics.tap(); Task { await voice.stopScreenShare() }; return }
        guard canShare(voice), !full(model) else { return }
        CaperHaptics.tap()
        Task { await voice.startScreenShare() }
    }

    /// "Your share stops in 42 seconds unless you keep it going."
    public static func checkDetail(deadline: Date, now: Date) -> String {
        let seconds = max(0, Int(deadline.timeIntervalSince(now).rounded(.up)))
        return "Your share stops in \(seconds) \(seconds == 1 ? "second" : "seconds") unless you keep it going."
    }
}
