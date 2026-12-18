#if os(macOS)
import CoreMedia
import Foundation
import ScreenCaptureKit
import WebRTC
import CaperRTCBridge

/// One screen share's capture: a display, window or app chosen in the system
/// picker (which needs no Screen Recording grant on recent macOS), sent to a
/// WebRTC screen-cast source at the API's height and frame-rate caps.
///
/// With `sound`, it also captures the shared content's sound, leaving out
/// Caper's own output (the call) so nobody hears themselves, and hands it to
/// that device, which sends it on the share's sound connection.
final class ScreenCapture: NSObject, SCContentSharingPickerObserver, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
    private let source: RTCVideoSource
    private let capturer: RTCVideoCapturer
    private let maxHeight: Int
    private let frameRate: Int
    private let sound: CaperScreenAudioDevice?
    private let queue = DispatchQueue(label: "chat.caper.screen-capture", qos: .userInteractive)
    private let soundQueue = DispatchQueue(label: "chat.caper.screen-capture.sound", qos: .userInteractive)
    private let lock = NSLock()
    private var picked: CheckedContinuation<SCContentFilter?, Never>?
    private var stream: SCStream?
    /// The newest picture and when it was sent, to repeat a still screen.
    private var lastPixels: CVPixelBuffer?
    private var lastSent = CMTime.zero
    private var repeater: DispatchSourceTimer?
    /// Capture stopped without being asked: the system's Stop sharing, or the shared window closed.
    var ended: (@MainActor () -> Void)?

    init(source: RTCVideoSource, sound: CaperScreenAudioDevice?, maxHeight: Int, frameRate: Int) {
        self.source = source
        self.sound = sound
        capturer = RTCVideoCapturer(delegate: source)
        self.maxHeight = max(2, maxHeight)
        self.frameRate = max(1, frameRate)
        super.init()
    }

    /// Shows the system picker; nil when it was closed.
    @MainActor func pick() async -> SCContentFilter? {
        let picker = SCContentSharingPicker.shared
        var configuration = SCContentSharingPickerConfiguration()
        configuration.allowedPickerModes = [.singleDisplay, .singleWindow, .singleApplication]
        // Sharing Caper's own window would show the share inside itself.
        if let id = Bundle.main.bundleIdentifier { configuration.excludedBundleIDs = [id] }
        picker.defaultConfiguration = configuration
        picker.add(self)
        picker.isActive = true
        return await withCheckedContinuation { continuation in
            lock.lock(); picked = continuation; lock.unlock()
            picker.present()
        }
    }

    func start(_ filter: SCContentFilter) async throws {
        let stream = SCStream(filter: filter, configuration: configuration(for: filter), delegate: self)
        try stream.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
        if sound != nil { try stream.addStreamOutput(self, type: .audio, sampleHandlerQueue: soundQueue) }
        lock.withLock { self.stream = stream }
        try await stream.startCapture()
        // ScreenCaptureKit sends nothing while the screen is still; repeat the
        // last picture each second so someone who starts watching sees it.
        // Stopped while starting: no repeat timer, since nothing would cancel it.
        let timer: DispatchSourceTimer? = lock.withLock {
            guard self.stream === stream else { return nil }
            let timer = DispatchSource.makeTimerSource(queue: queue)
            timer.schedule(deadline: .now() + 1, repeating: 1)
            timer.setEventHandler { [weak self] in self?.repeatStill() }
            repeater = timer
            return timer
        }
        guard let timer else { stream.stopCapture { _ in }; return }
        timer.resume()
    }

    @MainActor func stop() {
        let picker = SCContentSharingPicker.shared
        picker.remove(self)
        picker.isActive = false
        lock.lock()
        let stream = self.stream, waiting = picked, timer = repeater
        self.stream = nil; picked = nil; repeater = nil; lastPixels = nil
        lock.unlock()
        timer?.cancel()
        waiting?.resume(returning: nil)
        stream?.stopCapture { _ in }
    }

    /// The picture at the content's pixel size, scaled down to the height cap.
    private func configuration(for filter: SCContentFilter) -> SCStreamConfiguration {
        let configuration = SCStreamConfiguration()
        let scale = CGFloat(filter.pointPixelScale)
        var width = filter.contentRect.width * scale, height = filter.contentRect.height * scale
        if height > CGFloat(maxHeight) { width *= CGFloat(maxHeight) / height; height = CGFloat(maxHeight) }
        // Encoders want even dimensions.
        configuration.width = max(2, Int(width) & ~1)
        configuration.height = max(2, Int(height) & ~1)
        configuration.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(frameRate))
        configuration.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
        configuration.queueDepth = 5
        configuration.showsCursor = true
        configuration.capturesAudio = sound != nil
        if sound != nil {
            configuration.sampleRate = 48_000
            configuration.channelCount = 2
            configuration.excludesCurrentProcessAudio = true
        }
        return configuration
    }

    private func resume(_ filter: SCContentFilter?) {
        lock.lock(); let waiting = picked; picked = nil; lock.unlock()
        waiting?.resume(returning: filter)
    }

    private func send(_ pixels: CVPixelBuffer, at time: CMTime) {
        let nanoseconds = Int64(CMTimeGetSeconds(time) * 1_000_000_000)
        let frame = RTCVideoFrame(buffer: RTCCVPixelBuffer(pixelBuffer: pixels), rotation: ._0, timeStampNs: nanoseconds)
        source.capturer(capturer, didCapture: frame)
    }

    private func repeatStill() {
        let now = CMClockGetTime(CMClockGetHostTimeClock())
        lock.lock()
        let pixels = lastPixels, due = CMTimeGetSeconds(now) - CMTimeGetSeconds(lastSent) >= 1
        if pixels != nil && due { lastSent = now }
        lock.unlock()
        if let pixels, due { send(pixels, at: now) }
    }

    // MARK: SCContentSharingPickerObserver

    func contentSharingPicker(_ picker: SCContentSharingPicker, didCancelFor stream: SCStream?) {
        if stream == nil { resume(nil) }
    }

    func contentSharingPicker(_ picker: SCContentSharingPicker, didUpdateWith filter: SCContentFilter, for stream: SCStream?) {
        guard let stream else { resume(filter); return }
        // Another window or display chosen from the menu bar while sharing.
        lock.lock(); let current = self.stream; lock.unlock()
        guard stream === current else { return }
        stream.updateContentFilter(filter) { _ in }
        stream.updateConfiguration(configuration(for: filter)) { _ in }
    }

    func contentSharingPickerStartDidFailWithError(_ error: Error) { resume(nil) }

    // MARK: SCStreamOutput, SCStreamDelegate

    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of type: SCStreamOutputType) {
        if type == .audio { sound?.append(sampleBuffer); return }
        guard type == .screen, sampleBuffer.isValid,
              let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              let raw = attachments.first?[.status] as? Int, SCFrameStatus(rawValue: raw) == .complete,
              let pixels = sampleBuffer.imageBuffer else { return }
        let time = sampleBuffer.presentationTimeStamp
        lock.lock(); lastPixels = pixels; lastSent = time; lock.unlock()
        send(pixels, at: time)
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        DispatchQueue.main.async { [weak self] in
            MainActor.assumeIsolated { self?.ended?() }
        }
    }
}
#endif
