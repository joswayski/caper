#if os(iOS)
import CoreVideo
import Darwin
import Foundation
import WebRTC

/// Listens for the broadcast extension while you're in a call
/// (`BroadcastFrames` describes the socket).
@MainActor final class BroadcastListener {
    private var source: DispatchSourceRead?
    private var path: String?

    /// Idempotent; `accepted` runs on the main actor for each extension that connects.
    func start(_ accepted: @escaping @MainActor @Sendable (BroadcastConnection) -> Void) {
        guard source == nil, let path = BroadcastFrames.socketPath, let fd = BroadcastFrames.listen(at: path) else { return }
        self.path = path
        source = Self.accepting(fd, accepted)
    }

    nonisolated private static func accepting(_ fd: Int32, _ accepted: @escaping @MainActor @Sendable (BroadcastConnection) -> Void) -> DispatchSourceRead {
        let source = DispatchSource.makeReadSource(fileDescriptor: fd, queue: DispatchQueue(label: "chat.caper.broadcast-listener"))
        source.setEventHandler {
            let client = accept(fd, nil, nil)
            guard client >= 0 else { return }
            BroadcastFrames.configure(client)
            let connection = BroadcastConnection(fd: client)
            DispatchQueue.main.async { MainActor.assumeIsolated { accepted(connection) } }
        }
        source.setCancelHandler { close(fd) }
        source.resume()
        return source
    }

    func stop() {
        source?.cancel(); source = nil
        if let path { unlink(path) }
        path = nil
    }
}

/// One broadcast from the extension: its frames go to a WebRTC screen-cast
/// source at the share's caps, and the last picture repeats each second while
/// the screen is still, so someone who starts watching sees it.
final class BroadcastConnection: @unchecked Sendable {
    private let fd: Int32
    private let lock = NSLock()
    private var finished = false
    private let writes = DispatchQueue(label: "chat.caper.broadcast-writes")
    private let repeats = DispatchQueue(label: "chat.caper.broadcast-repeat")
    private let delivery = DispatchQueue(label: "chat.caper.broadcast-delivery")
    private var last: (pixels: CVPixelBuffer, rotation: RTCVideoRotation)?
    private var lastSentNs: UInt64 = 0
    private var repeater: DispatchSourceTimer?
    /// The extension stopped without being asked: the system's Stop, or it ended.
    @MainActor var ended: (@MainActor () -> Void)?

    init(fd: Int32) { self.fd = fd }
    deinit { close(fd) }

    /// Accepts the broadcast: tells the extension the caps, then reads its frames.
    func start(source: RTCVideoSource, maxHeight: Int, frameRate: Int) {
        let capturer = RTCVideoCapturer(delegate: source)
        let fd = fd
        writes.async { [self] in
            _ = BroadcastFrames.write(fd, BroadcastFrames.encode(.settings(maxHeight: maxHeight, frameRate: frameRate)))
            _ = self // deinit closes the socket, so it lives until the message is out.
        }
        let timer = DispatchSource.makeTimerSource(queue: repeats)
        timer.schedule(deadline: .now() + 1, repeating: 1)
        timer.setEventHandler { [weak self] in self?.repeatStill(source: source, capturer: capturer) }
        lock.withLock { repeater = timer }
        timer.resume()
        let thread = Thread { [self] in
            readFrames(source: source, capturer: capturer, maxHeight: max(2, maxHeight), frameRate: max(1, frameRate))
        }
        thread.name = "chat.caper.broadcast-frames"
        thread.qualityOfService = .userInteractive
        thread.start()
    }

    /// Ends the broadcast; the system shows `reason` as it stops.
    func finish(_ reason: String) {
        let first = lock.withLock { () -> Bool in defer { finished = true }; return !finished }
        guard first else { return }
        let fd = fd
        writes.async { [self] in
            _ = BroadcastFrames.write(fd, BroadcastFrames.encode(.end(reason)))
            shutdown(fd, SHUT_RDWR)
            _ = self // deinit closes the socket, so it lives until the message is out.
        }
    }

    private func readFrames(source: RTCVideoSource, capturer: RTCVideoCapturer, maxHeight: Int, frameRate: Int) {
        var head = [UInt8](repeating: 0, count: BroadcastFrameHeader.size)
        var scratch = [UInt8]()
        var pool: CVPixelBufferPool?
        var poolShape: (Int, Int, UInt32)?
        var adapted: (Int, Int)?
        while head.withUnsafeMutableBytes({ BroadcastFrames.read(fd, into: $0.baseAddress!, count: BroadcastFrameHeader.size) }),
              let header = BroadcastFrameHeader(head) {
            if poolShape.map({ $0 != (header.width, header.height, header.pixelFormat) }) ?? true {
                pool = Self.makePool(header)
                poolShape = (header.width, header.height, header.pixelFormat)
            }
            // Scale on the frame's own aspect ratio: the adapter crops to the one it's given.
            let size = BroadcastFrames.scaledSize(width: header.width, height: header.height, maxHeight: maxHeight)
            if adapted.map({ $0 != (size.width, size.height) }) ?? true {
                delivery.sync {
                    source.adaptOutputFormat(toWidth: Int32(size.width), height: Int32(size.height), fps: Int32(frameRate))
                }
                adapted = (size.width, size.height)
            }
            var pixels: CVPixelBuffer?
            if let pool { CVPixelBufferPoolCreatePixelBuffer(nil, pool, &pixels) }
            guard let pixels else { break }
            CVPixelBufferLockBaseAddress(pixels, [])
            var complete = true
            for (plane, sourceRow) in [(0, header.lumaBytesPerRow), (1, header.chromaBytesPerRow)] {
                let rows = plane == 0 ? header.height : (header.height + 1) / 2
                let length = sourceRow * rows
                if scratch.count < length { scratch = [UInt8](repeating: 0, count: length) }
                guard scratch.withUnsafeMutableBytes({ BroadcastFrames.read(fd, into: $0.baseAddress!, count: length) }),
                      let destination = CVPixelBufferGetBaseAddressOfPlane(pixels, plane) else { complete = false; break }
                let destinationRow = CVPixelBufferGetBytesPerRowOfPlane(pixels, plane)
                let copied = min(sourceRow, destinationRow)
                let destinationRows = min(rows, CVPixelBufferGetHeightOfPlane(pixels, plane))
                scratch.withUnsafeBytes { bytes in
                    for row in 0..<destinationRows {
                        memcpy(destination + row * destinationRow, bytes.baseAddress! + row * sourceRow, copied)
                    }
                }
            }
            CVPixelBufferUnlockBaseAddress(pixels, [])
            guard complete else { break }
            let rotation: RTCVideoRotation = switch header.rotation { case 90: ._90; case 180: ._180; case 270: ._270; default: ._0 }
            delivery.sync {
                let now = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
                lock.withLock { last = (pixels, rotation); lastSentNs = now }
                send(pixels, rotation: rotation, at: now, source: source, capturer: capturer)
            }
        }
        let (asked, timer) = lock.withLock { () -> (Bool, DispatchSourceTimer?) in
            defer { repeater = nil; last = nil }
            return (finished, repeater)
        }
        timer?.cancel()
        guard !asked else { return }
        DispatchQueue.main.async { [self] in MainActor.assumeIsolated { ended?() } }
    }

    private func repeatStill(source: RTCVideoSource, capturer: RTCVideoCapturer) {
        delivery.sync {
            let ready = lock.withLock { () -> (pixels: CVPixelBuffer, rotation: RTCVideoRotation, at: UInt64)? in
                let now = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
                guard let last, now >= lastSentNs, now - lastSentNs >= 1_000_000_000 else { return nil }
                lastSentNs = now
                return (last.pixels, last.rotation, now)
            }
            if let ready { send(ready.pixels, rotation: ready.rotation, at: ready.at, source: source, capturer: capturer) }
        }
    }

    private func send(_ pixels: CVPixelBuffer, rotation: RTCVideoRotation, at time: UInt64, source: RTCVideoSource, capturer: RTCVideoCapturer) {
        let frame = RTCVideoFrame(buffer: RTCCVPixelBuffer(pixelBuffer: pixels), rotation: rotation, timeStampNs: Int64(time))
        source.capturer(capturer, didCapture: frame)
    }

    private static func makePool(_ header: BroadcastFrameHeader) -> CVPixelBufferPool? {
        let attributes: [String: Any] = [
            kCVPixelBufferPixelFormatTypeKey as String: header.pixelFormat,
            kCVPixelBufferWidthKey as String: header.width,
            kCVPixelBufferHeightKey as String: header.height,
            kCVPixelBufferIOSurfacePropertiesKey as String: [String: Any](),
        ]
        var pool: CVPixelBufferPool?
        CVPixelBufferPoolCreate(nil, nil, attributes as CFDictionary, &pool)
        return pool
    }
}
#endif
