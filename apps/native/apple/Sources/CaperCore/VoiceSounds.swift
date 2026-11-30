import AVFoundation

/// The voice chimes (shared/sounds): yours as you join or leave, distinct
/// quieter cues as others come and go while you are in and not deafened,
/// and subtle mute/deafen toggle foley.
@MainActor
final class VoiceSounds {
    enum Sound: String {
        case join = "voice-join"
        case leave = "voice-leave"
        case peerJoin = "voice-peer-join"
        case peerLeave = "voice-peer-leave"
        case mute = "voice-mute"
        case unmute = "voice-unmute"
        case deafen = "voice-deafen"
        case undeafen = "voice-undeafen"
    }

    /// Players stay referenced until they finish.
    private var playing: [AVAudioPlayer] = []

    /// Plays `sound` at the call's output gain (0–200%, capped at full volume).
    func play(_ sound: Sound, gain: Int) {
        playing.removeAll { !$0.isPlaying }
        guard gain > 0,
              let url = Bundle(for: VoiceSounds.self).url(forResource: sound.rawValue, withExtension: "wav"),
              let player = try? AVAudioPlayer(contentsOf: url) else { return }
        player.volume = Float(min(100, gain)) / 100
        if player.play() { playing.append(player) }
    }
}
