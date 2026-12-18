import Darwin
import XCTest
@testable import CaperCore

/// The iPhone screen-sharing extension's socket protocol, which the app and
/// the extension each compile.
final class BroadcastFramesTests: XCTestCase {
    func testFramesFitTheShareBudgetInEitherOrientation() {
        // iPhone portrait: the long side reaches 16:9 of 1080 lines first.
        XCTAssertTrue(BroadcastFrames.scaledSize(width: 1179, height: 2556, maxHeight: 1080) == (886, 1920))
        XCTAssertTrue(BroadcastFrames.scaledSize(width: 2556, height: 1179, maxHeight: 1080) == (1920, 886))
        // iPad portrait: the short side reaches 1080 first.
        XCTAssertTrue(BroadcastFrames.scaledSize(width: 2048, height: 2732, maxHeight: 1080) == (1080, 1440))
        // Smaller screens are never scaled up.
        XCTAssertTrue(BroadcastFrames.scaledSize(width: 800, height: 600, maxHeight: 1080) == (800, 600))
    }

    func testHeaderRoundTripsAndRejectsWhatIsNotAFrame() {
        let header = BroadcastFrameHeader(width: 1179, height: 2556, rotation: 90, lumaBytesPerRow: 1216,
                                          chromaBytesPerRow: 1216, pixelFormat: BroadcastFrameHeader.fullRange)
        let bytes = header.encoded()
        XCTAssertEqual(bytes.count, BroadcastFrameHeader.size)
        XCTAssertEqual(BroadcastFrameHeader(bytes), header)
        XCTAssertEqual(header.lumaLength, 1216 * 2556)
        XCTAssertEqual(header.chromaLength, 1216 * 1278)

        var other = header; other.rotation = 45
        XCTAssertNil(BroadcastFrameHeader(other.encoded()), "Rotation is a quarter turn")
        other = header; other.lumaBytesPerRow = 1000
        XCTAssertNil(BroadcastFrameHeader(other.encoded()), "Rows hold at least the width")
        other = header; other.pixelFormat = 0x4247_5241 // 'BGRA'
        XCTAssertNil(BroadcastFrameHeader(other.encoded()), "Only NV12")
        var corrupt = bytes; corrupt[0] ^= 0xFF
        XCTAssertNil(BroadcastFrameHeader(corrupt), "Wrong magic")
    }

    func testMessagesCrossTheSocket() {
        var fds: [Int32] = [0, 0]
        XCTAssertEqual(socketpair(AF_UNIX, SOCK_STREAM, 0, &fds), 0)
        defer { close(fds[1]) }
        let reason = "Your screen share stopped because nobody answered “Still sharing?”."
        XCTAssertTrue(BroadcastFrames.write(fds[0], BroadcastFrames.encode(.settings(maxHeight: 1080, frameRate: 60))))
        XCTAssertTrue(BroadcastFrames.write(fds[0], BroadcastFrames.encode(.end(reason))))
        XCTAssertTrue(BroadcastFrames.write(fds[0], [9, 0, 0, 0, 0]))
        close(fds[0])
        XCTAssertEqual(BroadcastFrames.readMessage(fds[1]), .settings(maxHeight: 1080, frameRate: 60))
        XCTAssertEqual(BroadcastFrames.readMessage(fds[1]), .end(reason))
        XCTAssertNil(BroadcastFrames.readMessage(fds[1]), "Unknown kinds end the stream")
        XCTAssertNil(BroadcastFrames.readMessage(fds[1]), "So does its end")
    }
}
