import Darwin
import Foundation

// iPhone and iPad screen sharing (docs/media.md, "Screen sharing"). The
// broadcast upload extension captures the screen and hands each frame to the
// app over a Unix socket in their App Group container; the app publishes them
// as the call's screen track. Foundation and Darwin only, so the extension
// compiles this file on its own.
//
// The app listens and the extension connects. App to extension: a message of
// a kind byte, a little-endian UInt32 length and its payload: `settings`
// (maximum lines on the short side and frames per second, UInt32 each) once
// the app accepted the share, or `end` (UTF-8 text for the system's alert)
// just before it closes. Extension to app: frames, each a `BroadcastFrameHeader`
// and then the NV12 picture's luma and chroma planes, rows as the header says.
enum BroadcastFrames {
    /// Info.plist key naming the extension's bundle ID; only builds with the extension have it.
    static let extensionKey = "CaperBroadcastExtension"

    /// What the system says when the extension can't reach a call to share into.
    static let noCall = "Join a voice call in Caper to share your screen."
    /// What it says when the app ended the share without a reason.
    static let ended = "Your screen share ended."

    /// The App Group both processes share, from Info.plist's `CaperAppGroup`.
    static var groupIdentifier: String? {
        (Bundle.main.object(forInfoDictionaryKey: "CaperAppGroup") as? String).flatMap { $0.isEmpty ? nil : $0 }
    }

    /// The socket's path in the App Group container. `sockaddr_un` holds 103
    /// bytes; the container path is about 85.
    static var socketPath: String? {
        guard let group = groupIdentifier,
              let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group) else { return nil }
        let path = container.appendingPathComponent("screen.sock").path
        return path.utf8.count < MemoryLayout.size(ofValue: sockaddr_un().sun_path) ? path : nil
    }

    enum Message: Equatable {
        case settings(maxHeight: Int, frameRate: Int)
        case end(String)
    }

    /// The frame size for a `width` × `height` screen: at most `maxHeight`
    /// lines on the short side and 16:9 of that on the long one, so either
    /// orientation fits the share's budget, in even numbers. Android's rule.
    static func scaledSize(width: Int, height: Int, maxHeight: Int) -> (width: Int, height: Int) {
        let short = Double(max(1, min(width, height))), long = Double(max(1, max(width, height)))
        let scale = min(1, Double(maxHeight) / short, Double(maxHeight) * 16 / 9 / long)
        return (max(2, Int((Double(width) * scale).rounded()) & ~1), max(2, Int((Double(height) * scale).rounded()) & ~1))
    }

    // MARK: Sockets

    /// A stream socket that never raises SIGPIPE and gives up on a write
    /// stuck for two seconds (the other side stopped reading).
    private static func makeSocket() -> Int32? {
        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else { return nil }
        configure(fd)
        return fd
    }

    static func configure(_ fd: Int32) {
        var on: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
        var timeout = timeval(tv_sec: 2, tv_usec: 0)
        setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
    }

    private static func withAddress<T>(_ path: String, _ body: (UnsafePointer<sockaddr>, socklen_t) -> T) -> T {
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        withUnsafeMutableBytes(of: &address.sun_path) { raw in
            let bytes = Array(path.utf8.prefix(raw.count - 1))
            raw.copyBytes(from: bytes)
            raw[bytes.count] = 0
        }
        address.sun_len = UInt8(MemoryLayout<sockaddr_un>.size)
        return withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { body($0, socklen_t(MemoryLayout<sockaddr_un>.size)) }
        }
    }

    /// The app's listening socket, replacing a stale one left by an earlier run.
    static func listen(at path: String) -> Int32? {
        guard let fd = makeSocket() else { return nil }
        unlink(path)
        let bound = withAddress(path) { bind(fd, $0, $1) } == 0
        guard bound, Darwin.listen(fd, 1) == 0 else { close(fd); return nil }
        return fd
    }

    /// The extension's connection to the app, or nil when the app isn't listening.
    static func connect(to path: String) -> Int32? {
        guard let fd = makeSocket() else { return nil }
        guard withAddress(path, { Darwin.connect(fd, $0, $1) }) == 0 else { close(fd); return nil }
        return fd
    }

    /// Writes every byte; false once the other side is gone.
    static func write(_ fd: Int32, _ bytes: UnsafeRawPointer, count: Int) -> Bool {
        var sent = 0
        while sent < count {
            let result = Darwin.write(fd, bytes + sent, count - sent)
            if result > 0 { sent += result } else if result < 0 && errno == EINTR { continue } else { return false }
        }
        return true
    }

    static func write(_ fd: Int32, _ bytes: [UInt8]) -> Bool {
        bytes.withUnsafeBytes { write(fd, $0.baseAddress!, count: $0.count) }
    }

    /// Reads exactly `count` bytes; false at the end of the stream.
    static func read(_ fd: Int32, into buffer: UnsafeMutableRawPointer, count: Int) -> Bool {
        var received = 0
        while received < count {
            let result = Darwin.read(fd, buffer + received, count - received)
            if result > 0 { received += result } else if result < 0 && errno == EINTR { continue } else { return false }
        }
        return true
    }

    // MARK: App to extension

    static func encode(_ message: Message) -> [UInt8] {
        let kind: UInt8, payload: [UInt8]
        switch message {
        case let .settings(maxHeight, frameRate): kind = 1; payload = littleEndian(UInt32(clamping: maxHeight)) + littleEndian(UInt32(clamping: frameRate))
        case let .end(text): kind = 2; payload = Array(text.utf8.prefix(1_024))
        }
        return [kind] + littleEndian(UInt32(payload.count)) + payload
    }

    /// The next message, or nil at the end of the stream or on anything malformed.
    static func readMessage(_ fd: Int32) -> Message? {
        var head = [UInt8](repeating: 0, count: 5)
        guard head.withUnsafeMutableBytes({ read(fd, into: $0.baseAddress!, count: 5) }) else { return nil }
        let length = Int(uint32(head, at: 1))
        guard length <= 1_024 else { return nil }
        var payload = [UInt8](repeating: 0, count: length)
        if length > 0 { guard payload.withUnsafeMutableBytes({ read(fd, into: $0.baseAddress!, count: length) }) else { return nil } }
        switch head[0] {
        case 1 where length == 8: return .settings(maxHeight: Int(uint32(payload, at: 0)), frameRate: Int(uint32(payload, at: 4)))
        case 2: return .end(String(decoding: payload, as: UTF8.self))
        default: return nil
        }
    }

    static func littleEndian(_ value: UInt32) -> [UInt8] {
        [UInt8(value & 0xFF), UInt8((value >> 8) & 0xFF), UInt8((value >> 16) & 0xFF), UInt8(value >> 24)]
    }

    static func uint32(_ bytes: [UInt8], at offset: Int) -> UInt32 {
        UInt32(bytes[offset]) | UInt32(bytes[offset + 1]) << 8 | UInt32(bytes[offset + 2]) << 16 | UInt32(bytes[offset + 3]) << 24
    }
}

/// One NV12 frame's shape. `rotation` (0, 90, 180 or 270 degrees, clockwise)
/// is how far to turn the picture to show it upright.
struct BroadcastFrameHeader: Equatable {
    static let size = 28
    static let magic: UInt32 = 0x4652_5043 // "CPRF"
    /// kCVPixelFormatType_420YpCbCr8BiPlanarFullRange ('420f') and VideoRange ('420v').
    static let fullRange: UInt32 = 0x3432_3066
    static let videoRange: UInt32 = 0x3432_3076

    var width: Int
    var height: Int
    var rotation: Int
    var lumaBytesPerRow: Int
    var chromaBytesPerRow: Int
    var pixelFormat: UInt32

    var lumaLength: Int { lumaBytesPerRow * height }
    var chromaLength: Int { chromaBytesPerRow * ((height + 1) / 2) }

    func encoded() -> [UInt8] {
        [Self.magic, UInt32(width), UInt32(height), UInt32(rotation), UInt32(lumaBytesPerRow), UInt32(chromaBytesPerRow), pixelFormat]
            .flatMap(BroadcastFrames.littleEndian)
    }

    /// Nil for anything that isn't a sane frame, which ends the share.
    init?(_ bytes: [UInt8]) {
        guard bytes.count == Self.size, BroadcastFrames.uint32(bytes, at: 0) == Self.magic else { return nil }
        let field = { Int(BroadcastFrames.uint32(bytes, at: $0 * 4)) }
        self.init(width: field(1), height: field(2), rotation: field(3), lumaBytesPerRow: field(4), chromaBytesPerRow: field(5),
                  pixelFormat: BroadcastFrames.uint32(bytes, at: 24))
        guard (2...8_192).contains(width), (2...8_192).contains(height), [0, 90, 180, 270].contains(rotation),
              [Self.fullRange, Self.videoRange].contains(pixelFormat),
              (width...4 * 8_192).contains(lumaBytesPerRow), (width...4 * 8_192).contains(chromaBytesPerRow) else { return nil }
    }

    init(width: Int, height: Int, rotation: Int, lumaBytesPerRow: Int, chromaBytesPerRow: Int, pixelFormat: UInt32) {
        self.width = width; self.height = height; self.rotation = rotation
        self.lumaBytesPerRow = lumaBytesPerRow; self.chromaBytesPerRow = chromaBytesPerRow
        self.pixelFormat = pixelFormat
    }
}
