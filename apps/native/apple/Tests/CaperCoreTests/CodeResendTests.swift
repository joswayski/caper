import XCTest
@testable import CaperCore

/// Answers `POST /api/auth/email/request` with a status, headers and body.
private final class CodeRequestURLProtocol: URLProtocol, @unchecked Sendable {
    static var response: (status: Int, headers: [String: String], body: String)?
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        guard let response = Self.response, request.url?.path == "/api/auth/email/request" else {
            client?.urlProtocol(self, didFailWithError: URLError(.cancelled)); return
        }
        let headers = response.headers.merging(["content-type": "application/json"]) { kept, _ in kept }
        client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: response.status, httpVersion: nil,
                                                              headerFields: headers)!, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: Data(response.body.utf8))
        client?.urlProtocolDidFinishLoading(self)
    }
    override func stopLoading() {}
}

private final class NoTokenStore: TokenStore, @unchecked Sendable {
    func load() throws -> String? { nil }
    func save(_ token: String) throws {}
    func clear() throws {}
}

final class CodeResendTests: XCTestCase {
    override func tearDown() {
        CodeRequestURLProtocol.response = nil
        super.tearDown()
    }

    private func api() -> APIClient {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [CodeRequestURLProtocol.self]
        return APIClient(baseURL: URL(string: "https://caper.invalid")!, session: URLSession(configuration: configuration), tokenStore: NoTokenStore())
    }

    private func respond(_ status: Int, _ body: String, headers: [String: String] = [:]) {
        CodeRequestURLProtocol.response = (status, headers, body)
    }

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

    func testWaitIsACountdownUnderAnHourThenHoursAndMinutes() {
        XCTAssertEqual(CodeResend.waitText(42), "0:42")
        XCTAssertEqual(CodeResend.waitText(12 * 60 + 34), "12:34")
        XCTAssertEqual(CodeResend.waitText(3599), "59:59")
        XCTAssertEqual(CodeResend.waitText(3600), "1h")
        XCTAssertEqual(CodeResend.waitText(4 * 3600), "4h", "no 0m")
        XCTAssertEqual(CodeResend.waitText(4 * 3600 + 12 * 60), "4h 12m")
        XCTAssertEqual(CodeResend.waitText(4 * 3600 + 11 * 60 + 1), "4h 12m", "rounds up to the minute")
        XCTAssertEqual(CodeResend.waitText(4 * 3600 + 59 * 60 + 30), "5h")
        XCTAssertEqual(CodeResend.waitText(-5), "0:00")
    }

    func testLimitedErrorCopy() {
        XCTAssertEqual(CodeResend.limitedMessage(retryAfterSeconds: 754), "Too many codes requested. Try again in 12:34.")
        XCTAssertEqual(CodeResend.limitedMessage(retryAfterSeconds: 4 * 3600 + 12 * 60), "Too many codes requested. Try again in 4h 12m.")
        XCTAssertEqual(CodeResend.limitedMessage(retryAfterSeconds: nil), "Too many codes requested. Try again later.")
    }

    func testExhaustedResendsWaitForTheServerThenOfferResendAgain() {
        let now = Date(timeIntervalSince1970: 1_000_000)
        let availableAt = now.addingTimeInterval(4 * 3600 + 12 * 60)
        let waiting = NativePresentation.resend(availableAt: availableAt, resendsRemaining: 0, now: now)
        XCTAssertFalse(waiting.allowed, "Resend code and Email me a new code are hidden during the wait")
        XCTAssertFalse(waiting.enabled)
        XCTAssertTrue(waiting.waiting)
        XCTAssertEqual(waiting.note, "Still didn’t get it? Check your spam folder. You can request a new code in 4h 12m.")
        let later = NativePresentation.resend(availableAt: availableAt, resendsRemaining: 0, now: availableAt.addingTimeInterval(-754))
        XCTAssertEqual(later.note, "Still didn’t get it? Check your spam folder. You can request a new code in 12:34.")
        let over = NativePresentation.resend(availableAt: availableAt, resendsRemaining: 0, now: availableAt)
        XCTAssertTrue(over.allowed, "the server decides once the wait ends")
        XCTAssertTrue(over.enabled)
        XCTAssertFalse(over.waiting)
        XCTAssertNil(over.note)
        XCTAssertEqual(over.label, "Resend code")
        // An ordinary cooldown keeps Resend code visible with its countdown and no note.
        let cooldown = NativePresentation.resend(availableAt: now.addingTimeInterval(42), resendsRemaining: 1, now: now)
        XCTAssertTrue(cooldown.allowed)
        XCTAssertFalse(cooldown.enabled)
        XCTAssertNil(cooldown.note)
        XCTAssertEqual(cooldown.label, "Resend code in 0:42")
    }

    func testRateLimitErrorReadsRetryAfterFromTheBodyOrHeader() async {
        let client = api()
        respond(429, #"{"error":"too many codes requested","retryAfterSeconds":754}"#, headers: ["Retry-After": "754"])
        do { _ = try await client.requestCode(email: "a@example.test"); XCTFail("expected a 429") }
        catch { XCTAssertEqual((error as? APIError)?.retryAfterSeconds, 754) }
        respond(429, #"{"error":"too many codes requested"}"#, headers: ["Retry-After": "120"])
        do { _ = try await client.requestCode(email: "a@example.test"); XCTFail("expected a 429") }
        catch { XCTAssertEqual((error as? APIError)?.retryAfterSeconds, 120) }
    }

    @MainActor
    func testRateLimitOnTheEmailStepStaysThere() async {
        let model = AppModel(api: api())
        respond(429, #"{"error":"too many codes requested","retryAfterSeconds":754}"#, headers: ["Retry-After": "754"])
        await model.requestCode(email: "a@example.test")
        XCTAssertNil(model.challengeID, "no code was sent, so the email step stays")
        XCTAssertEqual(model.error, "Too many codes requested. Try again in 12:34.")
        XCTAssertFalse(model.busy)
    }

    @MainActor
    func testRateLimitOnTheCodeStepKeepsTheCodeAndWaits() async {
        let model = AppModel(api: api())
        respond(202, #"{"challengeId":"first","resendAfterSeconds":0,"resendsRemaining":2,"reused":false}"#)
        await model.requestCode(email: "a@example.test")
        XCTAssertEqual(model.challengeID, "first")
        respond(429, #"{"error":"too many codes requested","retryAfterSeconds":15120}"#)
        await model.requestCode(email: "a@example.test")
        XCTAssertEqual(model.challengeID, "first", "the current code stays usable")
        XCTAssertEqual(model.error, "Too many codes requested. Try again in 4h 12m.")
        XCTAssertEqual(model.resendsRemaining, 0)
        let state = NativePresentation.resend(availableAt: model.resendAvailableAt, resendsRemaining: model.resendsRemaining, now: Date())
        XCTAssertFalse(state.allowed)
        XCTAssertEqual(state.note?.hasPrefix("Still didn’t get it? Check your spam folder. You can request a new code in 4h "), true, state.note ?? "")
    }

    @MainActor
    func testLastCodeCarriesTheRealWait() async {
        let model = AppModel(api: api())
        respond(202, #"{"challengeId":"third","resendAfterSeconds":754,"resendsRemaining":0,"reused":false}"#)
        await model.requestCode(email: "a@example.test")
        XCTAssertEqual(model.challengeID, "third")
        XCTAssertNil(model.error)
        let state = NativePresentation.resend(availableAt: model.resendAvailableAt, resendsRemaining: model.resendsRemaining, now: Date())
        XCTAssertFalse(state.allowed)
        XCTAssertTrue(state.note?.hasPrefix("Still didn’t get it? Check your spam folder. You can request a new code in 12:") == true, state.note ?? "")
    }
}
