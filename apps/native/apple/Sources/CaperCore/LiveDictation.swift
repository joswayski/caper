import AVFoundation
import Foundation

/// Live dictation (`/api/dictation/live`, docs/media.md "Live dictation"): the
/// processed microphone streams to the API, which sends back the words so far
/// while the person speaks. The recording carries on regardless, so anything
/// short of the final words (no socket, `failed`, a dropped connection, no
/// answer 15 s after Done) ends as nil, and Done posts the recording instead.
///
/// `send` takes audio from the voice-message writer queue; `finish`, `close`
/// and `result` come from the main actor. Frames leave in the order they were
/// queued, audio held until the socket opens included; `onText` runs on the
/// main actor in the order the words arrive.
final class LiveDictation: @unchecked Sendable {
    /// After Done, the last phrase gets this long before the recording is posted instead.
    static let finishTimeout: Duration = .seconds(15)
    /// Audio waiting to go (while the socket opens, or a slow network): 10 s.
    /// Past it the words would be too late to follow, so live mode gives up.
    static let backlogBytes = 10 * LiveDictationPCM.bytesPerSecond
    static let doneFrame = #"{"type":"done"}"#

    private let lock = NSLock()
    private let onText: @MainActor @Sendable (String) -> Void
    private let outbox: AsyncStream<GatewaySocketMessage>.Continuation
    private var socket: (any GatewaySocket)?
    private var queuedBytes = 0
    private var finishing = false
    private var settled = false
    private var words: String?
    private var waiters: [CheckedContinuation<String?, Never>] = []
    private var timeout: Task<Void, Never>?

    /// Starts connecting at once; audio sent meanwhile waits for the socket.
    init(connect: @escaping @Sendable () async -> (any GatewaySocket)?, onText: @escaping @MainActor @Sendable (String) -> Void) {
        self.onText = onText
        let (frames, outbox) = AsyncStream.makeStream(of: GatewaySocketMessage.self)
        self.outbox = outbox
        Task { [weak self] in
            let socket = await connect()
            guard let socket else { self?.settle(nil); return }
            guard let self, self.adopt(socket) else { socket.cancel(); return }
            socket.resume()
            await withTaskGroup(of: Void.self) { group in
                group.addTask { await self.sendAll(frames, on: socket) }
                group.addTask { await self.receiveAll(on: socket) }
            }
        }
    }

    /// 16 kHz mono 16-bit little-endian samples, one frame of 20 to 250 ms.
    func send(_ pcm: Data) {
        lock.lock()
        guard !settled, !finishing else { lock.unlock(); return }
        guard queuedBytes + pcm.count <= Self.backlogBytes else {
            lock.unlock()
            settle(nil)
            return
        }
        queuedBytes += pcm.count
        outbox.yield(.data(pcm))
        lock.unlock()
    }

    /// Done: asks for the last words, after every frame already sent. `result`
    /// then has them, or nil after `finishTimeout`.
    func finish() {
        lock.lock()
        guard !settled, !finishing else { lock.unlock(); return }
        finishing = true
        outbox.yield(.string(Self.doneFrame))
        timeout = Task { [weak self] in
            try? await Task.sleep(for: Self.finishTimeout)
            guard !Task.isCancelled else { return }
            self?.settle(nil)
        }
        lock.unlock()
    }

    /// Every word ("" when no speech was heard), or nil when the recording has
    /// to be posted instead. Cancelling the waiting task discards.
    func result() async -> String? {
        await withTaskCancellationHandler {
            await withCheckedContinuation { (continuation: CheckedContinuation<String?, Never>) in
                lock.lock()
                if settled {
                    let words = self.words
                    lock.unlock()
                    continuation.resume(returning: words)
                } else {
                    waiters.append(continuation)
                    lock.unlock()
                }
            }
        } onCancel: {
            close()
        }
    }

    /// Discards: nothing more is shown or kept.
    func close() { settle(nil) }

    private func adopt(_ socket: any GatewaySocket) -> Bool {
        lock.withLock {
            guard !settled else { return false }
            self.socket = socket
            return true
        }
    }

    private func settle(_ words: String?) {
        lock.lock()
        guard !settled else { lock.unlock(); return }
        settled = true
        self.words = words
        let waiting = waiters, socket = self.socket, timeout = self.timeout
        waiters = []; self.timeout = nil
        lock.unlock()
        outbox.finish()
        timeout?.cancel()
        socket?.cancel()
        for waiter in waiting { waiter.resume(returning: words) }
    }

    private func sendAll(_ frames: AsyncStream<GatewaySocketMessage>, on socket: any GatewaySocket) async {
        for await frame in frames {
            do { try await socket.send(frame) } catch { settle(nil); return }
            if case .data(let pcm) = frame { lock.withLock { queuedBytes -= pcm.count } }
        }
    }

    private func receiveAll(on socket: any GatewaySocket) async {
        while true {
            let message: GatewaySocketMessage
            do { message = try await socket.receive() } catch { settle(nil); return }
            guard case .string(let text) = message,
                  let frame = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any],
                  let type = frame["type"] as? String else { continue }
            let words = frame["text"] as? String ?? ""
            switch type {
            case "text":
                // The words so far replace what is shown, until Done.
                guard lock.withLock({ !settled && !finishing }) else { continue }
                await onText(words)
            case "done":
                settle(words.trimmingCharacters(in: .whitespacesAndNewlines))
                return
            case "failed":
                settle(nil)
                return
            default:
                continue
            }
        }
    }
}

/// The processed recording as live dictation's audio: converted to 16 kHz
/// mono 16-bit PCM and sent in 100 ms frames, as the web client sends them.
/// Belongs to the voice-message writer queue.
final class LiveDictationPCM {
    static let sampleRate: Double = 16_000
    static let bytesPerSecond = 32_000
    /// 100 ms.
    static let frameBytes = 3_200
    /// The shortest frame the API takes (20 ms); a shorter tail is dropped.
    static let minimumBytes = 640

    private let converter: AVAudioConverter
    private let output: AVAudioPCMBuffer
    private let send: (Data) -> Void
    private var pending = Data()
    private var ended = false

    /// `inputSampleRate`: the processed audio's rate (mono, 16-bit, interleaved).
    init?(inputSampleRate: Double, send: @escaping (Data) -> Void) {
        guard let input = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: inputSampleRate, channels: 1, interleaved: true),
              let format = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: Self.sampleRate, channels: 1, interleaved: true),
              let converter = AVAudioConverter(from: input, to: format),
              let output = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 4_096) else { return nil }
        self.converter = converter
        self.output = output
        self.send = send
    }

    /// Converts `buffer` (mono 16-bit at the input rate) and sends every whole
    /// frame; nil flushes the converter and sends the tail, once, at the end.
    func add(_ buffer: AVAudioPCMBuffer?) {
        guard !ended else { return }
        let input = VoiceConverterInput(buffer)
        while true {
            output.frameLength = 0
            var error: NSError?
            let status = converter.convert(to: output, error: &error) { _, state in
                if let buffer = input.take() {
                    state.pointee = .haveData
                    return buffer
                }
                state.pointee = input.ending ? .endOfStream : .noDataNow
                return nil
            }
            if status == .error { ended = true; pending = Data(); return }
            if output.frameLength > 0, let samples = output.int16ChannelData?[0] {
                pending.append(UnsafeBufferPointer(start: samples, count: Int(output.frameLength)))
            }
            guard status == .haveData else { break }
        }
        while pending.count >= Self.frameBytes {
            send(Data(pending.prefix(Self.frameBytes)))
            pending = Data(pending.dropFirst(Self.frameBytes))
        }
        if input.ending {
            ended = true
            if pending.count >= Self.minimumBytes { send(pending) }
            pending = Data()
        }
    }
}

/// The words so far above the dictation bar's controls (web
/// `.chat-voice-words`): muted italics, the newest line in view, at most
/// three, older ones fading out of the top. They fade in as they appear
/// (still under Reduce Motion) and show only while dictating.
enum LiveDictationWords {
    static let lines = 3
    static let size: CGFloat = 15
    static let inset: CGFloat = 10
    static let top: CGFloat = 8
    /// The top band they fade out through.
    static let fade: CGFloat = 12
    /// The draft's synthetic italic (`EmojiAutocomplete`), as the fonts have no italic face.
    static let obliqueness = 0.2
}
