@preconcurrency import AVFoundation

/// The voice chimes (shared/sounds): yours as you join or leave, distinct
/// quieter cues as others come and go while you are in and not deafened,
/// subtle mute/deafen toggle foley, plus the DM call ring, ringtone and
/// no-answer cues.
@MainActor
final class VoiceSounds: NSObject, AVAudioPlayerDelegate {
    enum Sound: String {
        case join = "voice-join"
        case leave = "voice-leave"
        case peerJoin = "voice-peer-join"
        case peerLeave = "voice-peer-leave"
        case mute = "voice-mute"
        case unmute = "voice-unmute"
        case deafen = "voice-deafen"
        case undeafen = "voice-undeafen"
        case ring = "voice-ring"
        case ringtone = "voice-ringtone"
        case noAnswer = "voice-no-answer"
    }

    /// Players stay referenced until they finish.
    private var playing: [AVAudioPlayer] = []
    private var ringTask: Task<Void, Never>?
    private var ringPlayer: AVAudioPlayer?
    var isRinging: Bool { ringTask != nil }

    /// Starting a player waits for the output device, which can take minutes
    /// when the device is stalled, so players start and stop here, in order,
    /// never on the main thread: leaving a call must not freeze the app.
    private static let output = DispatchQueue(label: "chat.caper.voice-sounds", qos: .userInitiated)

    /// Plays `sound` at the call's output gain (0–200%, capped at full volume).
    func play(_ sound: Sound, gain: Int) {
        guard let player = makePlayer(sound, gain: gain) else { return }
        player.delegate = self
        // Referenced until it finishes, or fails to start.
        playing.append(player)
        let id = ObjectIdentifier(player)
        Self.output.async { [weak self] in
            guard !player.play() else { return }
            Task { @MainActor [weak self] in self?.playing.removeAll { ObjectIdentifier($0) == id } }
        }
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        let id = ObjectIdentifier(player)
        Task { @MainActor [weak self] in
            self?.playing.removeAll { ObjectIdentifier($0) == id }
        }
    }

    private static func stop(_ player: AVAudioPlayer?) {
        guard let player else { return }
        output.async { player.stop() }
    }

    /// Repeats `sound` (the gentle pulse while you call someone, the ringtone
    /// while someone calls you) until `stopRing()` is called.
    func startRing(_ sound: Sound = .ring, initialDelay: TimeInterval = 0, interval: TimeInterval = 3.0, gain: @escaping @MainActor () -> Int) {
        stopRing()
        ringTask = Task { @MainActor [weak self] in
            if initialDelay > 0 {
                try? await Task.sleep(for: .seconds(initialDelay))
            }
            while !Task.isCancelled, let self {
                Self.stop(self.ringPlayer)
                self.ringPlayer = nil
                if let player = self.makePlayer(sound, gain: gain()) {
                    self.ringPlayer = player
                    Self.output.async { _ = player.play() }
                }
                try? await Task.sleep(for: .seconds(interval))
            }
        }
    }

    func stopRing() {
        ringTask?.cancel()
        ringTask = nil
        Self.stop(ringPlayer)
        ringPlayer = nil
    }

    private func makePlayer(_ sound: Sound, gain: Int) -> AVAudioPlayer? {
        guard gain > 0,
              let url = Bundle(for: VoiceSounds.self).url(forResource: sound.rawValue, withExtension: "wav"),
              let player = try? AVAudioPlayer(contentsOf: url) else { return nil }
        player.volume = Float(min(100, gain)) / 100
        return player
    }
}
