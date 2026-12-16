import AVFoundation
import Foundation
import Observation
import os
#if os(macOS)
import CaperRTCBridge
#else
import CaperRTCBridgeIOS
import UIKit
#endif

// Recording and playing voice messages (the shared voice-message contract). The rules are
// in `VoiceMessages.swift`; the views are in `VoiceMessageViews.swift`.

/// Which recording path ran and why the processed one couldn't; never audio.
private let voiceMessageLog = Logger(subsystem: "chat.caper", category: "voice-messages")

/// Which composer a recording belongs to: one conversation's channel
/// composer, one thread's, or a profile card's message to one person.
/// Opening another conversation or thread changes it, which discards the
/// recording.
struct VoiceComposerID: Hashable {
    let chat: ObjectIdentifier?
    let channelID: String?
    let threadRootID: String?
    let inThread: Bool
    /// The person a profile card's composer messages.
    let profilePersonID: String?

    @MainActor init(chat: ChatModel, inThread: Bool) {
        self.chat = ObjectIdentifier(chat)
        channelID = chat.channelID
        threadRootID = inThread ? chat.threadRootID : nil
        self.inThread = inThread
        profilePersonID = nil
    }

    init(profilePersonID: String) {
        chat = nil; channelID = nil; threadRootID = nil; inThread = false
        self.profilePersonID = profilePersonID
    }
}

/// "Send voice messages as soon as I stop recording": a per-device setting,
/// off by default (a stopped recording waits in the composer).
@MainActor @Observable
final class VoiceMessageSettings {
    static let shared = VoiceMessageSettings()
    @ObservationIgnored private let defaults: UserDefaults
    var sendOnStop: Bool {
        didSet { defaults.set(sendOnStop, forKey: VoiceMessage.sendOnStopKey) }
    }

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        sendOnStop = VoiceMessage.sendsOnStop(stored: defaults.object(forKey: VoiceMessage.sendOnStopKey))
    }
}

/// The app's one voice-message recorder. The microphone runs through the call's
/// processing (`ProcessedVoiceCapture`: the call's denoiser and voice contour at
/// the saved "Voice enhancement" strength, plus iPhone calls' voice-processing
/// I/O outside a call) into AAC in MP4 (mono, 48 kHz, ~64 kbps) in a private
/// staging file; the live bars and the uploaded waveform measure that processed
/// audio. If the processed chain can't start, AVAudioRecorder records the
/// default input unprocessed instead (logged), so recording never breaks.
/// Neither touches a call's audio: on iOS an active call's play-and-record
/// session is shared as it is, and otherwise a session is configured for the
/// recording (as a call configures it) and released afterwards; on macOS the
/// call's HAL route is separate from the recording's default-device input.
@MainActor @Observable
final class VoiceMessageRecorder {
    static let shared = VoiceMessageRecorder()

    enum Phase: Equatable { case idle, starting, recording }

    private(set) var phase: Phase = .idle
    /// The composer recording (or asking for permission).
    private(set) var owner: VoiceComposerID?
    private(set) var elapsedMs = 0
    /// Live bars (0...1), one per `VoiceMessage.liveBarInterval`, newest last.
    private(set) var levels: [Float] = []
    /// Multi-strata Signal Drift meter (randomized prismatic for dictation, botanical for voice notes).
    @ObservationIgnored private(set) var strataMeter = VoiceStrataMeter(theme: .prismatic)
    /// Stopped voice note awaiting inline preview, `+ Resume`, Discard, or `↑ Send`.
    var preview: (owner: VoiceComposerID, target: VoiceTarget, recording: VoiceRecording)?
    /// When `+ Resume` appends onto a stopped voice note, the prior take to stitch on finish.
    @ObservationIgnored private var resumingFrom: VoiceRecording?
    /// Cumulative duration from prior takes when resuming a voice note.
    @ObservationIgnored private var prefixDurationMs = 0
    /// Timestamp when transcription began, used to suppress sub-250ms spinner flashes.
    @ObservationIgnored var dictationStartedAt: Date?
    /// When the newest live bar was due, for the bars' constant scroll.
    @ObservationIgnored private(set) var lastBarAt = Date()
    /// The live bar still forming, drawn at the right edge every frame.
    @ObservationIgnored private(set) var pendingLevel: Float = 0
    /// A short inline message for one composer: a denied permission or a failure.
    private(set) var notice: (owner: VoiceComposerID, text: String)?
    /// How far a held recording's finger has slid up (points, 0 or negative).
    var lift: Double = 0
    /// A finger has held the microphone past a tap's length: the release hint
    /// and the lock show.
    var holding = false
    /// Recording continues without a finger on the microphone (a tap, a hold
    /// slid up to the lock, or the Mac's click): the bar shows Discard and Stop.
    var handsFree = false
    /// The recording is dictation (a tap or click): Done inserts its words.
    /// A hold, the lock or "Voice note" makes it a voice message, which stops
    /// live dictation.
    var dictating = false {
        didSet { if !dictating { endLive() } }
    }
    /// While dictating, the words so far (live dictation), replaced as they come.
    private(set) var liveWords = ""
    /// A finished dictation being transcribed, or one that failed (its audio
    /// kept for Retry or "Keep as voice note").
    var dictation: VoiceDictation? {
        didSet { if dictation?.error != nil || dictation == nil { finishing = nil } }
    }
    /// Done while live words showed: the bar stays, still and showing them,
    /// until they land in the draft (or fail), so the bar and the draft swap
    /// once instead of the bar leaving before the words arrive.
    var finishing: (owner: VoiceComposerID, words: String, elapsedMs: Int)?

    /// The processed recording; nil while the plain recorder is the fallback.
    @ObservationIgnored private var capture: ProcessedVoiceCapture?
    /// Live dictation of the processed recording; nil without it (the plain
    /// recorder, a voice message, or a socket that gave up).
    @ObservationIgnored private var live: LiveDictation?
    @ObservationIgnored private var recorder: AVAudioRecorder?
    @ObservationIgnored private var fileURL: URL?
    /// Linear RMS readings over the whole recording, the waveform's fallback
    /// when the finished file can't be decoded.
    @ObservationIgnored private var readings: [Float] = []
    /// The processed level last read, held when the writer had nothing new.
    @ObservationIgnored private var lastReading: Float = 0
    @ObservationIgnored private var meter = VoiceLiveMeter()
    @ObservationIgnored private var meterTask: Task<Void, Never>?
    @ObservationIgnored private var noticeTask: Task<Void, Never>?
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private var onLimit: (() -> Void)?
    /// iOS: this recorder configured the audio session (no call was using it).
    @ObservationIgnored private var ownsSession = false
    @ObservationIgnored private var interruptionObserver: NSObjectProtocol?
    @ObservationIgnored private var engineObserver: NSObjectProtocol?

    private init() {}

    func isActive(_ owner: VoiceComposerID) -> Bool { phase != .idle && self.owner == owner }
    func isRecording(_ owner: VoiceComposerID) -> Bool { phase == .recording && self.owner == owner }
    func isPreviewing(_ owner: VoiceComposerID) -> Bool { preview?.owner == owner }
    /// The inline bar shows while recording, previewing a voice note, or settling dictation.
    func showsBar(_ owner: VoiceComposerID) -> Bool { isRecording(owner) || isPreviewing(owner) || finishing?.owner == owner }

    func discardPreview(for owner: VoiceComposerID) {
        guard let current = preview, current.owner == owner else { return }
        VoiceMessagePlayer.shared.stop()
        AttachmentStaging.remove(current.recording.fileURL)
        preview = nil
    }

    func sendPreview(for owner: VoiceComposerID) {
        guard let current = preview, current.owner == owner else { return }
        VoiceMessagePlayer.shared.stop()
        preview = nil
        Task { await current.target.send(current.recording) }
    }
    /// Done's words for `owner`, while they are on their way into the draft.
    func settling(for owner: VoiceComposerID) -> (words: String, elapsedMs: Int)? {
        guard let finishing, finishing.owner == owner else { return nil }
        return (words: finishing.words, elapsedMs: finishing.elapsedMs)
    }
    func notice(for owner: VoiceComposerID) -> String? { notice?.owner == owner ? notice?.text : nil }

    /// Dictation that heard no words shakes the composer's microphone (once
    /// per increment) and hands it back, rather than offering Retry for silence.
    private(set) var nudges: [VoiceComposerID: Int] = [:]
    func nudge(_ owner: VoiceComposerID) {
        nudges[owner, default: 0] += 1
        Self.haptic()
    }

    /// Shows `text` under the composer for a few seconds.
    func show(_ text: String, for owner: VoiceComposerID, seconds: Double = 3) {
        notice = (owner, text)
        noticeTask?.cancel()
        noticeTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(seconds))
            guard !Task.isCancelled, let self, self.notice?.owner == owner, self.notice?.text == text else { return }
            self.notice = nil
        }
    }

    func clearNotice(for owner: VoiceComposerID) {
        if notice?.owner == owner { notice = nil }
    }

    /// Asks for the microphone on first use, then starts recording. Returns
    /// false when denied or failed (the composer shows the notice) or when
    /// cancelled meanwhile. `onLimit` runs once the 10-minute limit is reached;
    /// the caller then finishes and sends. `liveDictation` opens the socket
    /// that shows the words while dictating the processed recording.
    @discardableResult
    func start(for owner: VoiceComposerID, handsFree: Bool = true, dictating: Bool = false,
               resumingFrom prior: VoiceRecording? = nil,
               liveDictation: (@Sendable () async -> (any GatewaySocket)?)? = nil,
               onLimit: @escaping () -> Void) async -> Bool {
        cancel()
        if let existing = preview {
            if prior?.fileURL != existing.recording.fileURL {
                AttachmentStaging.remove(existing.recording.fileURL)
            }
            preview = nil
        }
        finishing = nil
        generation += 1
        let attempt = generation
        self.owner = owner
        self.resumingFrom = prior
        self.prefixDurationMs = prior?.durationMs ?? 0
        self.strataMeter.reset(theme: .prismatic)
        phase = .starting
        clearNotice(for: owner)
        // Stop any playing voice message when recording starts.
        VoiceMessagePlayer.shared.stop()
        let permitted: Bool
        self.handsFree = handsFree
        self.dictating = dictating
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized: permitted = true
        case .notDetermined:
            permitted = await AVCaptureDevice.requestAccess(for: .audio)
        default: permitted = false
        }
        guard permitted else {
            // Cancelled while the system asked: the composer has moved on, so no notice.
            guard attempt == generation else { return false }
            reset(); show(VoiceMessage.permissionDenied, for: owner, seconds: 6)
            return false
        }
        guard attempt == generation else { return false }
        let url: URL
        let sharesCallSession: Bool
        do {
            sharesCallSession = try beginSession()
            url = try AttachmentStaging.newDirectory().appendingPathComponent(VoiceMessage.uploadFilename)
            fileURL = url
        } catch {
            discardFile()
            reset()
            show(VoiceMessage.recordingFailed, for: owner)
            return false
        }
        // The call's processing first; the plain recorder only if it can't start.
        let processed = await startProcessed(url: url, sharesCallSession: sharesCallSession, attempt: attempt)
        guard attempt == generation else {
            // Cancelled (or restarted) while the chain started: nothing of it may stay open.
            processed?.discard()
            AttachmentStaging.remove(url)
            return false
        }
        if let processed {
            capture = processed
            observeEngine(processed, attempt: attempt)
            // Still a dictation (a hold may have made it a voice message meanwhile).
            if self.dictating, let liveDictation { startLive(processed, connect: liveDictation, attempt: attempt) }
        } else {
            do {
                try startPlainRecorder(url: url)
            } catch {
                discardFile()
                reset()
                show(VoiceMessage.recordingFailed, for: owner)
                return false
            }
        }
        self.onLimit = onLimit
        readings = []; levels = []; elapsedMs = prefixDurationMs; meter = VoiceLiveMeter(); lastReading = 0
        lastBarAt = Date()
        phase = .recording
        observeInterruptions(owner: owner)
        let started = Date()
        meterTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(Int(VoiceMessage.meterInterval * 1000)))
                guard !Task.isCancelled, let self, self.generation == attempt else { return }
                self.sample(started: started)
            }
        }
        return true
    }

    /// Streams the processed audio to live dictation; its words show in the bar.
    private func startLive(_ capture: ProcessedVoiceCapture, connect: @escaping @Sendable () async -> (any GatewaySocket)?, attempt: Int) {
        let live = LiveDictation(connect: connect) { [weak self] words in
            guard let self, self.generation == attempt, self.dictating, self.live != nil else { return }
            self.liveWords = words
        }
        guard capture.stream(to: live) else { live.close(); return }
        self.live = live
    }

    /// Live dictation stops: nothing more is sent or shown.
    private func endLive() {
        guard let live else { return }
        self.live = nil
        live.close()
        capture?.stopStreaming()
        liveWords = ""
    }

    /// Starts the call's microphone chain into `url`, or returns nil (logged,
    /// with no audio in the log) so the plain recorder takes over.
    private func startProcessed(url: URL, sharesCallSession: Bool, attempt: Int) async -> ProcessedVoiceCapture? {
        #if os(iOS)
        let iOS = true
        #else
        let iOS = false
        #endif
        guard case .processed(let voiceProcessing) = VoiceMessage.capture(iOS: iOS, sharesCallSession: sharesCallSession) else { return nil }
        let strength = VoiceMessage.processingStrength(stored: UserDefaults.standard.object(forKey: VoiceMessage.processingStrengthKey))
        var started: ProcessedVoiceCapture?
        do {
            let (engine, format) = try ProcessedVoiceCapture.input(voiceProcessing: voiceProcessing)
            // Loading the model takes a moment: off the main actor, as a call warms it.
            let rate = format.sampleRate
            let made = await Task.detached(priority: .userInitiated) {
                VoiceProcessorBox(processor: CaperVoiceNoteProcessor(sampleRate: rate, strength: strength))
            }.value
            guard attempt == generation else { return nil }
            guard let processor = made.processor else { throw ProcessedVoiceCapture.Failure.denoiser }
            let capture = try ProcessedVoiceCapture(engine: engine, format: format, processor: processor, url: url)
            started = capture
            try await capture.start()
            return capture
        } catch {
            started?.discard()
            // Only the partial file: its private directory is where the fallback records.
            try? FileManager.default.removeItem(at: url)
            if attempt == generation {
                voiceMessageLog.notice("Voice message recording without call processing: \(ProcessedVoiceCapture.reason(error), privacy: .public)")
            }
            return nil
        }
    }

    /// The unprocessed fallback: AVAudioRecorder on the default input.
    private func startPlainRecorder(url: URL) throws {
        #if os(iOS)
        // Without voice-processing I/O, record as before rather than tuned for calls.
        if ownsSession { try? AVAudioSession.sharedInstance().setMode(.default) }
        #endif
        let recorder = try AVAudioRecorder(url: url, settings: VoiceMessageFile.settings)
        recorder.isMeteringEnabled = true
        // The recorder itself also stops at the limit, so a stalled UI never records longer.
        guard recorder.prepareToRecord(), recorder.record(forDuration: Double(VoiceMessage.maximumDurationMs) / 1000) else {
            throw CocoaError(.fileWriteUnknown)
        }
        self.recorder = recorder
    }

    private func sample(started: Date) {
        guard phase == .recording, capture != nil || recorder != nil else { return }
        let now = Date()
        elapsedMs = min(VoiceMessage.maximumDurationMs, prefixDurationMs + Int(now.timeIntervalSince(started) * 1000))
        var running = false
        if let capture {
            running = capture.isRecording
            if running {
                // The processed audio's RMS since the last reading: what listeners hear.
                let rms = capture.takeLevel() ?? lastReading
                lastReading = rms
                readings.append(rms)
                addBar(VoiceWaveform.level(rms: rms), at: now)
            }
        } else if let recorder {
            running = recorder.isRecording
            if running {
                recorder.updateMeters()
                let power = recorder.averagePower(forChannel: 0)
                readings.append(VoiceWaveform.amplitude(decibels: power))
                addBar(VoiceWaveform.meterLevel(decibels: power), at: now)
            }
        }
        if elapsedMs >= VoiceMessage.maximumDurationMs || !running {
            let limit = onLimit
            onLimit = nil
            // Stopped well short of the limit: the input ended it, so say why.
            let lost = !running && elapsedMs < VoiceMessage.maximumDurationMs - 1000 ? owner : nil
            limit?()
            if let lost { show(VoiceMessage.inputLost, for: lost, seconds: 6) }
        }
    }

    /// Each bar takes the loudest reading in its window and falls fast between words.
    private func addBar(_ level: Float, at now: Date) {
        strataMeter.sample(level)
        if meter.add(level, at: now) {
            levels = meter.bars
        }
        lastBarAt = meter.lastBarAt ?? now
        pendingLevel = meter.pending
    }

    /// Stops and returns the recording, or nil when it was under a second
    /// (discarded without uploading) or could not be read. `keepingLive`
    /// (Done while dictating): live dictation, if it ran, is asked for the
    /// last words and returned with the recording; otherwise it is closed.
    func finish(keepingLive: Bool = false) async -> (recording: VoiceRecording, live: LiveDictation?)? {
        guard phase == .recording, capture != nil || recorder != nil, let url = fileURL else { cancel(); return nil }
        let elapsed = max(0, elapsedMs - prefixDurationMs)
        let prior = resumingFrom
        resumingFrom = nil
        prefixDurationMs = 0
        // Taken first, so `reset` (which ends dictating) doesn't close it.
        let live = self.live
        self.live = nil
        recorder?.stop()
        let activeCapture = capture
        // Stop the microphone synchronously before releasing the audio session in `reset()`,
        // then drain the processed tail off the main actor.
        activeCapture?.stopInput()
        let fallback = readings
        fileURL = nil
        reset()
        // Writes the processed tail (and live dictation's) and closes the file.
        await activeCapture?.finish()
        // After the tail: Stop/Send asks for the last words straight away.
        let kept = keepingLive ? live : nil
        if let kept { kept.finish() } else { live?.close() }
        let measured = await AttachmentPreparer.durationMs(AVURLAsset(url: url))
        let duration = VoiceMessage.uploadDuration(measuredMs: measured, elapsedMs: elapsed)
        guard VoiceMessage.keeps(durationMs: duration) else {
            finishing = nil
            kept?.close()
            AttachmentStaging.remove(url)
            if let prior { return (prior, nil) }
            return nil
        }
        // Per-slice RMS of the decoded recording; the meter readings if it can't be read.
        let rms = await Task.detached(priority: .userInitiated) { VoiceMessageRecorder.sliceRMS(of: url) }.value ?? fallback
        let current = VoiceRecording(fileURL: url, durationMs: duration, waveform: VoiceWaveform.build(rms: rms))
        if let prior {
            if let merged = await VoiceAudioStitcher.merge(first: prior, second: current) {
                AttachmentStaging.remove(prior.fileURL)
                AttachmentStaging.remove(current.fileURL)
                return (merged, nil)
            }
            AttachmentStaging.remove(current.fileURL)
            return (prior, nil)
        }
        return (current, kept)
    }

    /// Decodes the recording in chunks into 64 per-slice RMS values.
    nonisolated static func sliceRMS(of url: URL) -> [Float]? {
        guard let file = try? AVAudioFile(forReading: url), file.length > 0,
              let buffer = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: 16_384) else { return nil }
        var accumulator = VoiceWaveform.RMSAccumulator(totalFrames: Int(file.length))
        var frame = 0
        while frame < Int(file.length) {
            do { try file.read(into: buffer) } catch { return nil }
            let count = Int(buffer.frameLength)
            guard count > 0, let channel = buffer.floatChannelData?[0] else { break }
            accumulator.add(UnsafeBufferPointer(start: channel, count: count), start: frame)
            frame += count
        }
        return frame > 0 ? accumulator.rms : nil
    }

    /// Discards the recording (or a pending permission request) without uploading.
    func cancel() {
        generation += 1
        recorder?.stop()
        capture?.discard()
        if let prior = resumingFrom {
            AttachmentStaging.remove(prior.fileURL)
            resumingFrom = nil
        }
        prefixDurationMs = 0
        discardFile()
        reset()
    }

    private func discardFile() {
        recorder?.deleteRecording()
        if let fileURL { AttachmentStaging.remove(fileURL) }
        fileURL = nil
    }

    private func reset() {
        meterTask?.cancel(); meterTask = nil
        // Every path closes the capture before this; releasing it frees the model.
        capture = nil
        recorder = nil; onLimit = nil
        phase = .idle; owner = nil
        elapsedMs = 0; levels = []; readings = []; lastReading = 0; pendingLevel = 0; lift = 0; holding = false; handsFree = false; dictating = false
        liveWords = ""
        stopObservingInterruptions()
        stopObservingEngine()
        endSession()
    }

    // MARK: Audio session

    /// Returns whether the recording shares a call's session (iOS).
    private func beginSession() throws -> Bool {
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        if session.category == .playAndRecord && CallAudioSession.active {
            // A voice call (or microphone test) already records: share its
            // session unchanged so the call keeps its route and processing.
            ownsSession = false
            return true
        }
        // Configured as a call configures it, for its voice-processing I/O.
        try session.setCategory(.playAndRecord, mode: .voiceChat, options: [.defaultToSpeaker, .allowBluetooth])
        try? session.setPreferredSampleRate(VoiceMessage.sampleRate)
        try? session.setPreferredIOBufferDuration(0.02)
        try session.setActive(true)
        ownsSession = true
        #endif
        return false
    }

    private func endSession() {
        #if os(iOS)
        guard ownsSession else { return }
        ownsSession = false
        // A call joined while recording owns the session now.
        guard !CallAudioSession.active else { return }
        let session = AVAudioSession.sharedInstance()
        try? session.setActive(false, options: .notifyOthersOnDeactivation)
        // Other apps' audio mixes in again.
        try? session.setCategory(.ambient, mode: .default)
        #endif
    }

    private func observeInterruptions(owner: VoiceComposerID) {
        #if os(iOS)
        interruptionObserver = NotificationCenter.default.addObserver(
            forName: AVAudioSession.interruptionNotification, object: nil, queue: .main
        ) { [weak self] note in
            guard let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
                  AVAudioSession.InterruptionType(rawValue: raw) == .began else { return }
            MainActor.assumeIsolated {
                guard let self, self.owner == owner, self.phase == .recording else { return }
                self.cancel()
                self.show(VoiceMessage.interrupted, for: owner)
            }
        }
        #endif
    }

    private func stopObservingInterruptions() {
        #if os(iOS)
        if let interruptionObserver { NotificationCenter.default.removeObserver(interruptionObserver) }
        interruptionObserver = nil
        #endif
    }

    /// A route or input-device change stops the engine. It carries on when the
    /// microphone's format is unchanged; otherwise the recording ends there and
    /// is kept, as when the recorder stops by itself.
    private func observeEngine(_ capture: ProcessedVoiceCapture, attempt: Int) {
        engineObserver = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange, object: capture.engine, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, self.generation == attempt, let capture = self.capture else { return }
                if !capture.resumeAfterConfigurationChange() {
                    voiceMessageLog.notice("Voice message input changed format while recording; keeping what was recorded")
                }
            }
        }
    }

    private func stopObservingEngine() {
        if let engineObserver { NotificationCenter.default.removeObserver(engineObserver) }
        engineObserver = nil
    }

    /// A short tap of feedback where the device has a haptic engine.
    static func haptic() {
        #if os(iOS)
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        #endif
    }
}

/// What the uploaded file is, whichever path writes it.
/// A dictation after recording stopped: transcribing (no error) or failed.
struct VoiceDictation {
    let target: VoiceTarget
    let recording: VoiceRecording
    var error: String?
    var task: Task<Void, Never>?
}

private enum VoiceMessageFile {
    static var settings: [String: Any] {
        [
            AVFormatIDKey: Int(kAudioFormatMPEG4AAC),
            AVSampleRateKey: VoiceMessage.sampleRate,
            AVNumberOfChannelsKey: 1,
            AVEncoderBitRateKey: VoiceMessage.bitRate,
            AVEncoderAudioQualityKey: AVAudioQuality.high.rawValue,
        ]
    }
}

/// Carries a new processor out of the task that loaded its model.
private struct VoiceProcessorBox: @unchecked Sendable {
    let processor: CaperVoiceNoteProcessor?
}

/// Transfers a freshly created `LiveDictationPCM` onto the writer queue.
private struct LivePCMBox: @unchecked Sendable {
    let pcm: LiveDictationPCM
}

/// The one buffer a conversion may still take; nil flushes the converter.
final class VoiceConverterInput {
    private var buffer: AVAudioPCMBuffer?
    let ending: Bool

    init(_ buffer: AVAudioPCMBuffer?) {
        self.buffer = buffer
        ending = buffer == nil
    }

    func take() -> AVAudioPCMBuffer? {
        defer { buffer = nil }
        return buffer
    }
}

/// A voice message through the call's microphone chain. AVAudioEngine's input
/// (with voice-processing I/O where `VoiceMessage.capture` asks for it) feeds
/// `CaperVoiceNoteProcessor` — the call's denoiser worker and voice contour —
/// from the capture thread; a writer queue encodes the processed audio into
/// the uploaded AAC/MP4 file and measures it for the live bars. Nothing is
/// published. The engine is driven from the main actor; `file`, `converter`,
/// the buffers and the timer belong to `queue`; levels cross under `lock`.
final class ProcessedVoiceCapture: @unchecked Sendable {
    enum Failure: Error {
        case input, denoiser, encoder, silent
    }

    let engine: AVAudioEngine
    private let processor: CaperVoiceNoteProcessor
    private let format: AVAudioFormat
    /// The engine stopped for good (main actor).
    private var stopped = false
    private var closed = false
    private var finished = false

    private let queue = DispatchQueue(label: "chat.caper.voice-message-writer", qos: .userInitiated)
    private var file: AVAudioFile?
    private let converter: AVAudioConverter
    private let chunk: AVAudioPCMBuffer
    private let encoded: AVAudioPCMBuffer
    private var timer: DispatchSourceTimer?
    private var writtenFrames: AVAudioFramePosition = 0
    private var writing = true
    /// Live dictation's copy of the processed audio, while dictating.
    private var live: LiveDictationPCM?

    private let lock = NSLock()
    private var squares: Double = 0
    private var measured = 0
    /// The 10:00 limit or a write error ended the file.
    private var ended = false

    deinit {
        // Every owner closes first; a cancelled source never fires into a freed writer.
        timer?.cancel()
    }

    /// A fresh engine's microphone format, with voice processing switched on
    /// first where asked (it changes the format).
    @MainActor static func input(voiceProcessing: Bool) throws -> (AVAudioEngine, AVAudioFormat) {
        let engine = AVAudioEngine()
        let input = engine.inputNode
        if voiceProcessing { try input.setVoiceProcessingEnabled(true) }
        let format = input.outputFormat(forBus: 0)
        guard format.commonFormat == .pcmFormatFloat32, format.channelCount > 0,
              format.sampleRate >= 8_000, format.sampleRate <= 192_000 else { throw Failure.input }
        return (engine, format)
    }

    /// A loggable reason without any audio or device names.
    static func reason(_ error: Error) -> String {
        if let failure = error as? Failure { return "\(failure)" }
        let error = error as NSError
        return "\(error.domain) \(error.code)"
    }

    @MainActor init(engine: AVAudioEngine, format: AVAudioFormat, processor: CaperVoiceNoteProcessor, url: URL) throws {
        self.engine = engine
        self.format = format
        self.processor = processor
        let file = try AVAudioFile(forWriting: url, settings: VoiceMessageFile.settings,
                                   commonFormat: .pcmFormatFloat32, interleaved: false)
        let capacity: AVAudioFrameCount = 4_096
        guard let processed = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: format.sampleRate, channels: 1, interleaved: true),
              let converter = AVAudioConverter(from: processed, to: file.processingFormat),
              let chunk = AVAudioPCMBuffer(pcmFormat: processed, frameCapacity: capacity),
              let encoded = AVAudioPCMBuffer(pcmFormat: file.processingFormat,
                                             frameCapacity: AVAudioFrameCount((Double(capacity) * file.processingFormat.sampleRate / format.sampleRate).rounded(.up)) + 1_024)
        else { throw Failure.encoder }
        self.file = file
        self.converter = converter
        self.chunk = chunk
        self.encoded = encoded
        // Channel 0, as a call's mono capture takes it.
        let stride = format.isInterleaved ? Int(format.channelCount) : 1
        let sink = AVAudioSinkNode { [processor] _, frames, list in
            let buffer = list.pointee.mBuffers
            guard let data = buffer.mData, frames > 0 else { return noErr }
            let available = Int(buffer.mDataByteSize) / (MemoryLayout<Float>.size * stride)
            processor.capture(data.assumingMemoryBound(to: Float.self), frameCount: UInt(min(Int(frames), available)), stride: UInt(stride))
            return noErr
        }
        engine.attach(sink)
        engine.connect(engine.inputNode, to: sink, format: format)
    }

    /// Starts the microphone and the writer. Throws if the engine won't start
    /// or no input arrives within half a second (some routes start silent).
    @MainActor func start() async throws {
        engine.prepare()
        try engine.start()
        queue.async { [weak self] in
            guard let self, self.writing else { return }
            let timer = DispatchSource.makeTimerSource(queue: self.queue)
            timer.schedule(deadline: .now() + .milliseconds(10), repeating: .milliseconds(10), leeway: .milliseconds(5))
            timer.setEventHandler { [weak self] in self?.drain(final: false) }
            self.timer = timer
            timer.resume()
        }
        var waited = 0
        while processor.capturedFrames == 0 && waited < 50 {
            try? await Task.sleep(for: .milliseconds(10))
            waited += 1
        }
        // Still running: a route change meanwhile is caught here, later ones by the recorder.
        guard processor.capturedFrames > 0, engine.isRunning else { throw Failure.silent }
    }

    /// Still capturing and writing (main actor).
    var isRecording: Bool { !stopped && !closed && !lock.withLock { ended } }

    /// RMS (0...1) of the processed audio written since the last call; nil
    /// when nothing new arrived.
    func takeLevel() -> Float? {
        lock.withLock {
            guard measured > 0 else { return nil }
            let rms = Float((squares / Double(measured)).squareRoot())
            squares = 0; measured = 0
            return rms
        }
    }

    /// After a configuration change stopped the engine: restarts it when the
    /// input format is unchanged. Returns false when the recording ends instead.
    @MainActor func resumeAfterConfigurationChange() -> Bool {
        guard !closed, !stopped else { return false }
        guard !engine.isRunning else { return true }
        let now = engine.inputNode.outputFormat(forBus: 0)
        if now.sampleRate == format.sampleRate, now.channelCount == format.channelCount,
           now.commonFormat == format.commonFormat, now.isInterleaved == format.isInterleaved {
            engine.prepare()
            if (try? engine.start()) != nil { return true }
        }
        stopped = true
        engine.stop()
        return false
    }

    /// Sends the processed audio to live dictation from now on, as it is
    /// written. False when it can't be converted.
    @MainActor func stream(to dictation: LiveDictation) -> Bool {
        guard !closed, let pcm = LiveDictationPCM(inputSampleRate: format.sampleRate, send: { dictation.send($0) }) else { return false }
        let box = LivePCMBox(pcm: pcm)
        queue.async { [self] in
            if writing { live = box.pcm }
        }
        return true
    }

    /// Stops sending audio to live dictation.
    @MainActor func stopStreaming() {
        queue.async { [self] in live = nil }
    }

    /// Stops the microphone synchronously on the main actor before finishing
    /// the file asynchronously on the writer queue.
    @MainActor func stopInput() {
        guard !closed else { return }
        closed = true
        engine.stop()
    }

    /// Stops the microphone, writes what is left and closes the file.
    @MainActor func finish() async {
        stopInput()
        guard !finished else { return }
        finished = true
        let dropped = processor.droppedFrames
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            queue.async { [self] in
                timer?.cancel(); timer = nil
                drain(final: true)
                writing = false
                live = nil
                // Releasing the file finishes the MP4.
                file = nil
                continuation.resume()
            }
        }
        if dropped > 0 { voiceMessageLog.notice("Voice message writer fell behind: \(dropped, privacy: .public) frames dropped") }
    }

    /// Stops the microphone and closes the file without finishing it.
    @MainActor func discard() {
        stopInput()
        guard !finished else { return }
        finished = true
        let dropped = processor.droppedFrames
        queue.async { [self] in
            timer?.cancel(); timer = nil
            writing = false
            live = nil
            // Releasing the file closes the handle off the main actor.
            file = nil
        }
        if dropped > 0 { voiceMessageLog.notice("Voice message writer fell behind: \(dropped, privacy: .public) frames dropped") }
    }

    // MARK: Writer queue

    private func drain(final: Bool) {
        guard file != nil, let samples = chunk.int16ChannelData?[0] else { return }
        while true {
            let count = Int(processor.read(into: samples, maxFrames: UInt(chunk.frameCapacity)))
            guard count > 0 else { break }
            chunk.frameLength = AVAudioFrameCount(count)
            measure(UnsafeBufferPointer(start: samples, count: count))
            encode(chunk)
            live?.add(chunk)
            if count < Int(chunk.frameCapacity) { break }
        }
        if final { encode(nil); live?.add(nil) }
    }

    private func measure(_ samples: UnsafeBufferPointer<Int16>) {
        var sum: Double = 0
        for sample in samples {
            let value = Double(sample) / 32_768
            sum += value * value
        }
        lock.withLock { squares += sum; measured += samples.count }
    }

    /// Converts to the file's 48 kHz float and appends it, up to 10:00.
    /// `nil` flushes the converter at the end.
    private func encode(_ input: AVAudioPCMBuffer?) {
        guard writing, let file else { return }
        let pending = VoiceConverterInput(input)
        while true {
            encoded.frameLength = 0
            var error: NSError?
            let status = converter.convert(to: encoded, error: &error) { _, state in
                if let buffer = pending.take() {
                    state.pointee = .haveData
                    return buffer
                }
                state.pointee = pending.ending ? .endOfStream : .noDataNow
                return nil
            }
            if status == .error { end(); return }
            let room = AVAudioFramePosition(VoiceMessage.maximumFrames) - writtenFrames
            if encoded.frameLength > 0 && room > 0 {
                encoded.frameLength = AVAudioFrameCount(min(AVAudioFramePosition(encoded.frameLength), room))
                do { try file.write(from: encoded) } catch { end(); return }
                writtenFrames += AVAudioFramePosition(encoded.frameLength)
            }
            if writtenFrames >= AVAudioFramePosition(VoiceMessage.maximumFrames) { end(); return }
            guard status == .haveData else { return }
        }
    }

    private func end() {
        writing = false
        lock.withLock { ended = true }
    }
}

/// The app's one voice-message player: starting another note (or recording)
/// stops the current one, and reaching the end returns to idle. AVPlayer
/// streams the signed URL (the server stores AAC in MP4), refreshed first when
/// it is about to expire; the pending row plays its local copy.
@MainActor @Observable
final class VoiceMessagePlayer {
    static let shared = VoiceMessagePlayer()

    /// The note playing or paused, if any.
    private(set) var attachmentID: String?
    private(set) var playing = false
    private(set) var elapsedMs = 0
    /// Playback speed shared across voice notes (`0.5`, `0.75`, `1.0`, `1.5`, `2.0`).
    private(set) var playbackSpeed: Float = 1.0
    nonisolated static let playbackSpeeds: [Float] = [0.5, 0.75, 1.0, 1.5, 2.0]

    nonisolated static func speedLabel(for speed: Float) -> String {
        if abs(speed - 0.5) < 0.01 { return "0.5×" }
        if abs(speed - 0.75) < 0.01 { return "0.75×" }
        if abs(speed - 1.5) < 0.01 { return "1.5×" }
        if abs(speed - 2.0) < 0.01 { return "2×" }
        return "1×"
    }

    nonisolated static func nextPlaybackSpeed(after current: Float) -> Float {
        let index = playbackSpeeds.firstIndex { abs($0 - current) < 0.01 } ?? 2
        return playbackSpeeds[(index + 1) % playbackSpeeds.count]
    }

    var playbackSpeedLabel: String {
        Self.speedLabel(for: playbackSpeed)
    }

    func cyclePlaybackSpeed() {
        CaperHaptics.tap()
        playbackSpeed = Self.nextPlaybackSpeed(after: playbackSpeed)
        if playing { player?.rate = playbackSpeed }
    }

    @ObservationIgnored private var player: AVPlayer?
    @ObservationIgnored private var timeObserver: Any?
    @ObservationIgnored private var endObserver: NSObjectProtocol?
    @ObservationIgnored private var failure: NSKeyValueObservation?
    @ObservationIgnored private var request = 0
    @ObservationIgnored private var durationMs: Int?
    @ObservationIgnored private var pendingSeekMs: Int?
    /// iOS: this player switched the session to playback.
    @ObservationIgnored private var ownsSession = false

    private init() {}

    func isCurrent(_ attachment: ChatAttachment) -> Bool { attachmentID == attachment.id }
    func isPlaying(_ attachment: ChatAttachment) -> Bool { playing && attachmentID == attachment.id }

    func isPlayingLocal(_ url: URL) -> Bool { playing && attachmentID == "local:\(url.path)" }

    func localProgress(for recording: VoiceRecording) -> Double {
        let key = "local:\(recording.fileURL.path)"
        guard attachmentID == key, recording.durationMs > 0 else { return 0 }
        let ms: Int
        if playing, let time = player?.currentTime().seconds, time.isFinite {
            ms = max(0, Int(time * 1000))
        } else {
            ms = elapsedMs
        }
        return min(1, max(0, Double(ms) / Double(recording.durationMs)))
    }

    func toggleLocal(_ recording: VoiceRecording) {
        CaperHaptics.tap()
        let key = "local:\(recording.fileURL.path)"
        if attachmentID == key {
            if playing {
                player?.pause()
                playing = false
                endSession()
            } else if let player {
                beginSession()
                player.playImmediately(atRate: playbackSpeed)
                playing = true
            }
            return
        }
        startLocal(recording, atMs: 0)
    }

    func seekLocal(_ recording: VoiceRecording, fraction: Double) {
        let key = "local:\(recording.fileURL.path)"
        let target = Int((min(1, max(0, fraction)) * Double(recording.durationMs)).rounded())
        guard attachmentID == key else {
            startLocal(recording, atMs: target)
            return
        }
        elapsedMs = target
        guard let player else { pendingSeekMs = target; return }
        player.seek(to: CMTime(value: CMTimeValue(target), timescale: 1000), toleranceBefore: .zero, toleranceAfter: .zero)
    }

    private func startLocal(_ recording: VoiceRecording, atMs: Int) {
        guard VoiceMessageRecorder.shared.phase == .idle else { return }
        stop()
        request += 1
        let attempt = request
        attachmentID = "local:\(recording.fileURL.path)"
        durationMs = recording.durationMs
        elapsedMs = atMs
        playing = true
        let player = AVPlayer(url: recording.fileURL)
        self.player = player
        self.timeObserver = player.addPeriodicTimeObserver(forInterval: CMTime(value: 1, timescale: 30), queue: .main) { [weak self] time in
            MainActor.assumeIsolated {
                guard let self, self.request == attempt, time.seconds.isFinite else { return }
                self.elapsedMs = max(0, Int(time.seconds * 1000))
            }
        }
        self.endObserver = NotificationCenter.default.addObserver(
            forName: AVPlayerItem.didPlayToEndTimeNotification, object: player.currentItem, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, self.request == attempt else { return }
                self.stop()
            }
        }
        if atMs > 0 {
            player.seek(to: CMTime(value: CMTimeValue(atMs), timescale: 1000), toleranceBefore: .zero, toleranceAfter: .zero)
        }
        beginSession()
        player.play()
    }

    /// Elapsed time of `attachment` when it is the current note.
    func elapsed(for attachment: ChatAttachment) -> Int? { attachmentID == attachment.id ? elapsedMs : nil }

    /// The playhead read from the player itself, for per-frame progress
    /// between the periodic time updates.
    func preciseElapsedMs(for attachment: ChatAttachment) -> Int? {
        guard attachmentID == attachment.id else { return nil }
        guard playing, let time = player?.currentTime().seconds, time.isFinite else { return elapsedMs }
        return max(0, Int(time * 1000))
    }

    func toggle(_ attachment: ChatAttachment, chat: ChatModel?) {
        CaperHaptics.tap()
        if attachmentID == attachment.id {
            if playing {
                player?.pause()
                playing = false
                endSession()
            } else if let player {
                beginSession()
                player.playImmediately(atRate: playbackSpeed)
                playing = true
            }
            return
        }
        start(attachment, chat: chat, atMs: 0)
    }

    /// Moves the playhead; a note that isn't current starts playing from there.
    func seek(_ attachment: ChatAttachment, chat: ChatModel?, fraction: Double) {
        let total = attachment.durationMs ?? durationMs ?? 0
        let target = Int((min(1, max(0, fraction)) * Double(total)).rounded())
        guard attachmentID == attachment.id else {
            start(attachment, chat: chat, atMs: target)
            return
        }
        elapsedMs = target
        guard let player else { pendingSeekMs = target; return }
        player.seek(to: CMTime(value: CMTimeValue(target), timescale: 1000), toleranceBefore: .zero, toleranceAfter: .zero)
    }

    func stop() {
        request += 1
        player?.pause()
        if let timeObserver { player?.removeTimeObserver(timeObserver) }
        if let endObserver { NotificationCenter.default.removeObserver(endObserver) }
        failure?.invalidate(); failure = nil
        timeObserver = nil; endObserver = nil; player = nil
        attachmentID = nil; playing = false; elapsedMs = 0; durationMs = nil; pendingSeekMs = nil
        endSession()
    }

    private func start(_ attachment: ChatAttachment, chat: ChatModel?, atMs: Int) {
        // Never over a recording; the recorder stops playback when it starts.
        guard VoiceMessageRecorder.shared.phase == .idle else { return }
        stop()
        request += 1
        let attempt = request
        attachmentID = attachment.id
        durationMs = attachment.durationMs
        elapsedMs = atMs
        pendingSeekMs = atMs > 0 ? atMs : nil
        playing = true
        Task { @MainActor [weak self] in
            let url: URL?
            if let chat { url = await chat.currentURL(for: attachment) } else { url = attachment.url.flatMap { URL(string: $0) } }
            guard let self, self.request == attempt else { return }
            guard let url else { self.stop(); return }
            let player = AVPlayer(url: url)
            self.player = player
            self.timeObserver = player.addPeriodicTimeObserver(forInterval: CMTime(value: 1, timescale: 20), queue: .main) { [weak self] time in
                MainActor.assumeIsolated {
                    guard let self, self.request == attempt, time.seconds.isFinite else { return }
                    self.elapsedMs = max(0, Int(time.seconds * 1000))
                }
            }
            self.endObserver = NotificationCenter.default.addObserver(
                forName: AVPlayerItem.didPlayToEndTimeNotification, object: player.currentItem, queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated {
                    guard let self, self.request == attempt else { return }
                    self.stop()
                }
            }
            // A note that can't load or decode ends like a finished one, rather
            // than showing Pause over a playhead that never moves.
            self.failure = player.currentItem?.observe(\.status) { [weak self] item, _ in
                guard item.status == .failed else { return }
                Task { @MainActor [weak self] in
                    guard let self, self.request == attempt else { return }
                    self.stop()
                }
            }
            if let seek = self.pendingSeekMs {
                self.pendingSeekMs = nil
                _ = await player.seek(to: CMTime(value: CMTimeValue(seek), timescale: 1000), toleranceBefore: .zero, toleranceAfter: .zero)
                guard self.request == attempt else { return }
            }
            self.beginSession()
            if self.playing { player.playImmediately(atRate: self.playbackSpeed) }
        }
    }

    private func beginSession() {
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        // A call (or recording) keeps its own session; otherwise play like media,
        // loud on the speaker, even where a finished call left play-and-record.
        guard !CallAudioSession.active, VoiceMessageRecorder.shared.phase == .idle, session.category != .record else { return }
        if session.category != .playback || session.mode != .default { try? session.setCategory(.playback, mode: .default) }
        try? session.setActive(true)
        ownsSession = true
        #endif
    }

    private func endSession() {
        #if os(iOS)
        guard ownsSession else { return }
        ownsSession = false
        let session = AVAudioSession.sharedInstance()
        guard session.category == .playback else { return }
        try? session.setActive(false, options: .notifyOthersOnDeactivation)
        try? session.setCategory(.ambient)
        #endif
    }
}
