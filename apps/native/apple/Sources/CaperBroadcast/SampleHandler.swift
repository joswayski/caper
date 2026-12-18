import CoreMedia
import CoreVideo
import Darwin
import Foundation
import ImageIO
import ReplayKit

/// The broadcast upload extension behind "Share your screen" on iPhone and
/// iPad (docs/media.md, "Screen sharing"). It never holds the session or talks
/// to the server: it hands the screen's frames to Caper over the App Group
/// socket (`BroadcastFrames`), and Caper sends them to the call. It runs in its
/// own process with about 50 MB of memory, so frames go out as they arrive,
/// unscaled and uncopied; Caper scales them to the share's caps.
final class SampleHandler: RPBroadcastSampleHandler, @unchecked Sendable {
    private let lock = NSLock()
    /// The connection to Caper; -1 once it's closed.
    private var fd: Int32 = -1
    /// Seconds between frames, once Caper accepted the share; nil until then.
    private var interval: TimeInterval?
    private var lastSent: TimeInterval = 0
    private var stopped = false

    override func broadcastStarted(withSetupInfo setupInfo: [String: NSObject]?) {
        guard let path = BroadcastFrames.socketPath, let fd = BroadcastFrames.connect(to: path) else {
            stop(BroadcastFrames.noCall)
            return
        }
        lock.withLock { self.fd = fd }
        let thread = Thread { [self] in listen(fd) }
        thread.name = "chat.caper.broadcast-messages"
        thread.start()
    }

    /// Caper's messages: the caps once it accepts, or why it ends the share.
    /// Only this thread closes the socket.
    private func listen(_ fd: Int32) {
        var reason = BroadcastFrames.ended
        while let message = BroadcastFrames.readMessage(fd) {
            if case let .settings(_, frameRate) = message {
                lock.withLock { interval = 1 / Double(max(1, frameRate)) }
            } else if case let .end(text) = message {
                reason = text.isEmpty ? BroadcastFrames.ended : text
                break
            }
        }
        // Wait for a frame being written, then close.
        lock.withLock { self.fd = -1 }
        close(fd)
        stop(reason)
    }

    /// Ends the broadcast; the system shows `reason`. Never called holding the lock.
    private func stop(_ reason: String) {
        let first = lock.withLock { () -> Bool in defer { stopped = true }; return !stopped }
        guard first else { return }
        lock.withLock { if fd >= 0 { shutdown(fd, SHUT_RDWR) } }
        finishBroadcastWithError(NSError(domain: "chat.caper.broadcast", code: 1, userInfo: [NSLocalizedDescriptionKey: reason]))
    }

    override func broadcastFinished() {
        // The system's Stop: closing the socket tells Caper.
        lock.withLock {
            stopped = true
            if fd >= 0 { shutdown(fd, SHUT_RDWR) }
        }
    }

    override func processSampleBuffer(_ sampleBuffer: CMSampleBuffer, with sampleBufferType: RPSampleBufferType) {
        guard sampleBufferType == .video, let pixels = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
        let format = CVPixelBufferGetPixelFormatType(pixels)
        guard CVPixelBufferGetPlaneCount(pixels) == 2,
              [BroadcastFrameHeader.fullRange, BroadcastFrameHeader.videoRange].contains(format) else { return }
        // Rotation to show the picture upright, as WebRTC's own iOS capturers read it.
        let orientation = (CMGetAttachment(sampleBuffer, key: RPVideoSampleOrientationKey as CFString, attachmentModeOut: nil) as? NSNumber)
            .flatMap { CGImagePropertyOrientation(rawValue: $0.uint32Value) }
        let rotation = switch orientation ?? .up { case .left: 90; case .down: 180; case .right: 270; default: 0 }
        let now = ProcessInfo.processInfo.systemUptime
        // Writing holds the lock, so the socket can't close underneath it.
        let failed = lock.withLock { () -> Bool in
            guard fd >= 0, !stopped, let interval, now - lastSent >= interval * 0.9 else { return false }
            lastSent = now
            CVPixelBufferLockBaseAddress(pixels, .readOnly)
            defer { CVPixelBufferUnlockBaseAddress(pixels, .readOnly) }
            let header = BroadcastFrameHeader(
                width: CVPixelBufferGetWidth(pixels), height: CVPixelBufferGetHeight(pixels), rotation: rotation,
                lumaBytesPerRow: CVPixelBufferGetBytesPerRowOfPlane(pixels, 0),
                chromaBytesPerRow: CVPixelBufferGetBytesPerRowOfPlane(pixels, 1), pixelFormat: format)
            guard let luma = CVPixelBufferGetBaseAddressOfPlane(pixels, 0),
                  let chroma = CVPixelBufferGetBaseAddressOfPlane(pixels, 1) else { return false }
            return !(BroadcastFrames.write(fd, header.encoded())
                && BroadcastFrames.write(fd, luma, count: header.lumaLength)
                && BroadcastFrames.write(fd, chroma, count: header.chromaLength))
        }
        if failed { stop(BroadcastFrames.ended) }
    }
}
