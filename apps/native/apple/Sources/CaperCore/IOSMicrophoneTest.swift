#if os(iOS)
import AVFoundation
import CaperRTCBridgeIOS
import Observation

/// Explicit local comparison. VoiceClient keeps publication gated through
/// recording and replay; the system audio route remains user-controlled.
@MainActor @Observable
final class IOSMicrophoneTest {
    private(set) var recording = false
    private(set) var hasRecording = false
    var error: String?
    /// When the current recording started, for web's elapsed clock.
    private(set) var startedAt: Date?
    /// Web: "No audible signal detected" when no natural sample exceeds 0.001.
    private(set) var silent = false
    /// The sample being played back: false natural, true enhanced.
    private(set) var playing: Bool?
    private(set) var naturalWaveform: [UInt8] = []
    private(set) var enhancedWaveform: [UInt8] = []
    private(set) var duration: TimeInterval = 0
    private var playbackStartedAt: Date?
    private var playbackStartFraction: Double = 0
    private var advanceToEnhanced = false
    private var voice: VoiceClient?
    private var attempt: Int?
    private var timer: Task<Void, Never>?
    private var audioObservers: [NSObjectProtocol] = []
    private var generation = 0
    private var playbackGeneration = 0
    private var player: AVAudioPlayerNode?
    private var engine: AVAudioEngine?
    private var volumeNode: AVAudioUnitEQ?
    private var playbackGain = 100
    /// True once permission and denoise init have already succeeded in this session,
    /// so "Record again" reuses them without flashing a preparing state.
    private(set) var canRestartImmediately = false
    private let naturalURL = FileManager.default.temporaryDirectory.appendingPathComponent("caper-ios-mic-\(UUID().uuidString).caf")
    private var enhancedURL: URL { naturalURL.deletingPathExtension().appendingPathExtension("enhanced.caf") }

    isolated deinit {
        let center = NotificationCenter.default
        audioObservers.forEach(center.removeObserver)
        timer?.cancel()
        player?.stop(); engine?.stop()
        if let voice, let attempt { voice.endMicrophoneComparison(generation: attempt) }
        voice?.releaseIdleAudioPreparation()
        clearFiles()
    }

    private func resetForRestart() {
        generation += 1
        let center = NotificationCenter.default
        audioObservers.forEach(center.removeObserver); audioObservers = []
        timer?.cancel(); timer = nil
        recording = false; startedAt = nil; silent = false; advanceToEnhanced = false; stopPlayback()
        if let voice, let attempt { voice.endMicrophoneComparison(generation: attempt) }
        attempt = nil; hasRecording = false
        naturalWaveform = []; enhancedWaveform = []; duration = 0
        clearFiles()
    }

    func start(voice: VoiceClient) async {
        guard !recording else { return }
        let reusing = canRestartImmediately && self.voice === voice
        if reusing {
            resetForRestart()
        } else {
            close()
        }
        let next = generation
        error = nil; self.voice = voice
        let permitted: Bool
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized: permitted = true
        case .notDetermined: permitted = await AVCaptureDevice.requestAccess(for: .audio)
        default: permitted = false
        }
        guard next == generation else { return }
        guard permitted else {
            canRestartImmediately = false
            error = "Microphone access is required for a local test."
            return
        }
        if !reusing {
            let ready = await voice.prepareMicrophoneDenoise()
            guard next == generation else { voice.releaseIdleAudioPreparation(); return }
            guard ready else { error = "Couldn’t start noise suppression, so nothing was recorded. Try again."; return }
            canRestartImmediately = true
        }
        guard let attempt = voice.beginMicrophoneComparison() else {
            canRestartImmediately = false
            error = "Could not start recording from this microphone."
            return
        }
        self.attempt = attempt
        recording = true
        startedAt = Date()
        let center = NotificationCenter.default
        audioObservers.append(center.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in
                guard let self, self.recording || self.hasRecording else { return }
                self.close(); self.error = "Audio route changed. Start the local test again."
            }
        })
        audioObservers.append(center.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { [weak self] note in
            guard let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
                  AVAudioSession.InterruptionType(rawValue: raw) == .began else { return }
            Task { @MainActor in
                guard let self, self.recording || self.hasRecording else { return }
                self.close(); self.error = "Audio was interrupted. Start the local test again."
            }
        })
        timer = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(30)) } catch { return }
            self?.stopRecording()
        }
    }

    /// RMS of the latest natural chunk while recording.
    var level: Float { recording ? (voice?.microphoneComparisonLevel() ?? 0) : 0 }

    func stopRecording() {
        guard recording else { return }
        recording = false; startedAt = nil; timer?.cancel(); timer = nil
        playbackGain = voice?.outputGain ?? 100
        guard let voice, let attempt, let samples = voice.finishMicrophoneRecording(generation: attempt),
              samples.natural.count == samples.enhanced.count,
              Double(samples.natural.count) > 0.2 * samples.sampleRate * 2 else {
            error = "Record a little longer to hear your voice."
            return
        }
        do {
            try Self.write(samples.natural, rate: samples.sampleRate, to: naturalURL)
            try Self.write(samples.enhanced, rate: samples.sampleRate, to: enhancedURL)
            naturalWaveform = MicrophoneSignal.waveform(samples.natural)
            enhancedWaveform = MicrophoneSignal.waveform(samples.enhanced)
            duration = samples.sampleRate > 0 ? Double(samples.natural.count / 2) / samples.sampleRate : 0
            silent = !MicrophoneSignal.audible(samples.natural)
            hasRecording = true
            if !silent {
                playComparison()
            }
        } catch {
            clearFiles(); self.error = "Could not save the local comparison."
        }
    }

    private static func write(_ pcm: Data, rate: Double, to url: URL) throws {
        guard let format = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: rate, channels: 1, interleaved: true),
              let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(pcm.count / 2)),
              let channel = buffer.int16ChannelData?.pointee else { throw CocoaError(.fileWriteUnknown) }
        pcm.copyBytes(to: UnsafeMutableRawBufferPointer(start: channel, count: pcm.count))
        buffer.frameLength = AVAudioFrameCount(pcm.count / 2)
        try AVAudioFile(forWriting: url, settings: format.settings,
                        commonFormat: .pcmFormatInt16, interleaved: true).write(from: buffer)
    }

    var playbackProgress: Double {
        guard playing != nil, duration > 0 else { return 0 }
        if let player, let engine,
           let nodeTime = player.lastRenderTime,
           let playerTime = player.playerTime(forNodeTime: nodeTime),
           playerTime.sampleRate > 0 {
            let rendered = Double(playerTime.sampleTime) / playerTime.sampleRate
            let heard = max(0.0, rendered - engine.outputNode.presentationLatency)
            return min(1.0, max(0.0, playbackStartFraction + heard / duration))
        }
        guard let started = playbackStartedAt else { return playbackStartFraction }
        let elapsed = Date().timeIntervalSince(started)
        return min(1.0, max(0.0, playbackStartFraction + elapsed / duration))
    }

    func setOutputGain(_ value: Int) {
        playbackGain = min(200, max(0, value))
        player?.volume = playbackGain == 0 ? 0 : 1
        volumeNode?.globalGain = AudioVolume.outputDecibels(for: playbackGain)
    }

    func play(enhanced: Bool, from fraction: Double = 0) {
        guard hasRecording && !silent && !recording else { return }
        stopPlayback(); error = nil
        do {
            let file = try AVAudioFile(forReading: enhanced ? enhancedURL : naturalURL)
            let engine = AVAudioEngine(), player = AVAudioPlayerNode()
            let gain = min(200, max(0, playbackGain))
            player.volume = gain == 0 ? 0 : 1
            let volume = AVAudioUnitEQ(numberOfBands: 1)
            volume.bands[0].bypass = true
            volume.globalGain = AudioVolume.outputDecibels(for: gain)
            engine.attach(player); engine.attach(volume)
            engine.connect(player, to: volume, format: file.processingFormat)
            engine.connect(volume, to: engine.mainMixerNode, format: file.processingFormat)
            let clamped = min(0.99, max(0.0, fraction))
            let playback = playbackGeneration
            let onComplete: @Sendable (AVAudioPlayerNodeCompletionCallbackType) -> Void = { [weak self, weak player] _ in
                Task { @MainActor in
                    guard let self, let player, self.playbackGeneration == playback, self.player === player else { return }
                    // Web plays the natural sample, then the enhanced one.
                    if self.advanceToEnhanced && !enhanced { self.advanceToEnhanced = false; self.play(enhanced: true) }
                    else { self.stopPlayback() }
                }
            }
            if clamped > 0.002 && file.length > 1 {
                let startFrame = AVAudioFramePosition(Double(file.length) * clamped)
                let remaining = AVAudioFrameCount(max(1, file.length - startFrame))
                player.scheduleSegment(file, startingFrame: startFrame, frameCount: remaining, at: nil, completionCallbackType: .dataPlayedBack, completionHandler: onComplete)
            } else {
                player.scheduleFile(file, at: nil, completionCallbackType: .dataPlayedBack, completionHandler: onComplete)
            }
            try engine.start()
            self.engine = engine; self.player = player; self.volumeNode = volume
            playbackStartFraction = clamped
            playbackStartedAt = Date()
            player.play()
            playing = enhanced
        } catch { stopPlayback(); self.error = "Could not play the local recording." }
    }

    func playComparison() {
        guard hasRecording, !silent, !recording else { return }
        play(enhanced: false)
        advanceToEnhanced = playing == false
    }

    func stopPlayback() {
        playing = nil; advanceToEnhanced = false; playbackStartedAt = nil; playbackStartFraction = 0
        playbackGeneration += 1
        player?.stop(); engine?.stop()
        player = nil; engine = nil; volumeNode = nil
    }

    func close() {
        canRestartImmediately = false
        resetForRestart()
        voice?.releaseIdleAudioPreparation()
        voice = nil
    }

    private func clearFiles() {
        try? FileManager.default.removeItem(at: naturalURL)
        try? FileManager.default.removeItem(at: enhancedURL)
    }
}
#endif
