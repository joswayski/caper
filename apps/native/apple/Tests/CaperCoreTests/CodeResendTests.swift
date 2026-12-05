import XCTest
@testable import CaperCore

final class CodeResendTests: XCTestCase {
    func testCodeInputUsesTheSharedSixCharacterAlphabet() {
        XCTAssertEqual(NativePresentation.signInCode("a-bc 2349"), "ABC234")
        XCTAssertEqual(NativePresentation.signInCode("OILUV01é中"), "")
        XCTAssertEqual(NativePresentation.signInCode("zxk789"), "ZXK789")
    }

    func testWaitsAMinuteAfterEachCode() {
        let sent = Date(timeIntervalSince1970: 1_000_000)
        XCTAssertEqual(CodeResend.secondsRemaining(sentAt: sent, now: sent), 60)
        XCTAssertEqual(CodeResend.secondsRemaining(sentAt: sent, now: sent.addingTimeInterval(17.4)), 43, "rounds up")
        XCTAssertEqual(CodeResend.secondsRemaining(sentAt: sent, now: sent.addingTimeInterval(59.9)), 1)
        XCTAssertEqual(CodeResend.secondsRemaining(sentAt: sent, now: sent.addingTimeInterval(60)), 0)
        XCTAssertEqual(CodeResend.secondsRemaining(sentAt: sent, now: sent.addingTimeInterval(600)), 0)
        XCTAssertEqual(CodeResend.secondsRemaining(sentAt: nil, now: sent), 0)
    }

    func testCountdownCopy() {
        XCTAssertEqual(CodeResend.label(secondsRemaining: 60), "Resend code in 1:00")
        XCTAssertEqual(CodeResend.label(secondsRemaining: 42), "Resend code in 0:42")
        XCTAssertEqual(CodeResend.label(secondsRemaining: 5), "Resend code in 0:05")
        XCTAssertEqual(CodeResend.label(secondsRemaining: 0), "Resend code")
        XCTAssertEqual(CodeResend.maximumResends, 2, "three codes per email entry")
    }

    func testServerCooldownAndReusedNotice() {
        let now = Date(timeIntervalSince1970: 1_000_000)
        XCTAssertEqual(CodeResend.secondsRemaining(availableAt: now.addingTimeInterval(38.1), now: now), 39)
        XCTAssertEqual(CodeResend.secondsRemaining(availableAt: now, now: now), 0)
        XCTAssertEqual(CodeResend.secondsRemaining(availableAt: nil, now: now), 0)
        XCTAssertEqual(
            CodeResend.notice(reused: true, wasResend: false, resendsRemaining: 2, cooldown: 45),
            "We already sent a code to this email. Enter it below, or wait a moment to request a new one."
        )
        XCTAssertEqual(
            CodeResend.notice(reused: true, wasResend: false, resendsRemaining: 0, cooldown: 0),
            "We already sent a code to this email. Enter it below."
        )
        XCTAssertEqual(
            CodeResend.notice(reused: false, wasResend: true, resendsRemaining: 1, cooldown: 60),
            "New code sent. Previous codes are no longer valid."
        )
        XCTAssertNil(CodeResend.notice(reused: false, wasResend: false, resendsRemaining: 2, cooldown: 60))
    }
}
