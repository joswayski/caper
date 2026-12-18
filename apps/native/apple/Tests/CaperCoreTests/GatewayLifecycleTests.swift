import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
@testable import CaperCore

private enum TestSocketError: Error { case closed }

private final class TestSocket: GatewaySocket, @unchecked Sendable {
    private let lock = NSLock()
    private var inbox: [Result<GatewaySocketMessage, Error>] = []
    private var waiter: CheckedContinuation<GatewaySocketMessage, Error>?
    private var sent: [[String: Any]] = []
    private var isCancelled = false
    var cancelled: Bool { lock.lock(); defer { lock.unlock() }; return isCancelled }

    func resume() {}
    func receive() async throws -> GatewaySocketMessage {
        try await withCheckedThrowingContinuation { continuation in
            lock.lock()
            if !inbox.isEmpty {
                let value = inbox.removeFirst(); lock.unlock(); continuation.resume(with: value)
            } else if isCancelled {
                lock.unlock(); continuation.resume(throwing: TestSocketError.closed)
            } else {
                waiter = continuation; lock.unlock()
            }
        }
    }
    func send(_ message: GatewaySocketMessage) async throws {
        guard case .string(let text) = message,
              let value = try JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any] else { return }
        append(value)
    }
    func cancel() { finish(.failure(TestSocketError.closed), markCancelled: true) }
    func push(_ value: [String: Any]) {
        let data = try! JSONSerialization.data(withJSONObject: value)
        finish(.success(.string(String(decoding: data, as: UTF8.self))), markCancelled: false)
    }
    func fail() { finish(.failure(TestSocketError.closed), markCancelled: false) }
    func frames(type: String) -> [[String: Any]] {
        lock.lock(); defer { lock.unlock() }; return sent.filter { $0["type"] as? String == type }
    }
    var allFrames: [[String: Any]] {
        lock.lock(); defer { lock.unlock() }; return sent
    }
    private func append(_ value: [String: Any]) { lock.lock(); defer { lock.unlock() }; sent.append(value) }
    private func finish(_ result: Result<GatewaySocketMessage, Error>, markCancelled: Bool) {
        lock.lock()
        if markCancelled { isCancelled = true }
        if let continuation = waiter { waiter = nil; lock.unlock(); continuation.resume(with: result) }
        else { inbox.append(result); lock.unlock() }
    }
}

private final class SocketFactory: @unchecked Sendable {
    private let lock = NSLock()
    private(set) var sockets: [TestSocket] = []
    func make(_: URLRequest) -> any GatewaySocket {
        lock.lock(); defer { lock.unlock() }
        let socket = TestSocket(); sockets.append(socket); return socket
    }
    func socket(_ index: Int) -> TestSocket? {
        lock.lock(); defer { lock.unlock() }; return sockets.indices.contains(index) ? sockets[index] : nil
    }
    var count: Int { lock.lock(); defer { lock.unlock() }; return sockets.count }
}

private actor TokenRequests {
    private(set) var count = 0
    private var continuations: [CheckedContinuation<String?, Never>] = []
    func fetch() async -> String? {
        count += 1
        return await withCheckedContinuation { continuations.append($0) }
    }
    func finishNext() { if !continuations.isEmpty { continuations.removeFirst().resume(returning: nil) } }
    func finishAll() { continuations.forEach { $0.resume(returning: nil) }; continuations = [] }
}

@MainActor
final class GatewayLifecycleTests: XCTestCase {
    private func gateway(_ factory: SocketFactory, states: ((GatewayState) -> Void)? = nil) -> Gateway {
        Gateway(baseURL: URL(string: "https://caper.invalid")!, socketFactory: { factory.make($0) },
                token: { nil }, state: { state, _ in states?(state) })
    }

    private func eventually(_ message: String = "condition", timeout: Duration = .seconds(2),
                            _ condition: @escaping () -> Bool) async {
        let deadline = ContinuousClock.now.advanced(by: timeout)
        while !condition(), ContinuousClock.now < deadline { try? await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(condition(), message)
    }

    private func subscribeID(_ socket: TestSocket, kind: String) async -> String {
        await eventually("missing \(kind) subscription") { socket.frames(type: "subscribe").contains { $0["kind"] as? String == kind } }
        return socket.frames(type: "subscribe").first { $0["kind"] as? String == kind }!["id"] as! String
    }

    func testNotificationsResumeSparseIDsAndDeduplicateDuringHandoff() async {
        let factory = SocketFactory(); var delivered: [String] = []
        let subject = gateway(factory)
        _ = await subject.subscribeNotifications { event in
            if let seq = event["seq"] as? String { delivered.append(seq) }
            if event["type"] as? String == "inbox.changed" { delivered.append("inbox") }
        }
        await eventually { factory.socket(0) != nil }; let old = factory.socket(0)!
        old.push(["type": "hello"])
        let id = await subscribeID(old, kind: "notifications")
        XCTAssertEqual(old.frames(type: "subscribe").first { $0["kind"] as? String == "notifications" }?["inbox"] as? Bool, true)
        old.push(["type": "event", "id": id, "event": ["type": "ready", "cursor": "9007199254740993"]])
        old.push(["type": "subscribed", "id": id]); old.push(["type": "migrating"])
        await eventually { factory.socket(1) != nil }; let candidate = factory.socket(1)!
        candidate.push(["type": "hello"]); _ = await subscribeID(candidate, kind: "notifications")
        XCTAssertEqual(candidate.frames(type: "subscribe").first?["after"] as? String, "9007199254740993")
        candidate.push(["type": "subscribed", "id": id])
        try? await Task.sleep(for: .milliseconds(50))
        XCTAssertFalse(old.cancelled, "an echoed cursor is not proof of catch-up")
        let event: [String: Any] = ["type": "notification.created", "seq": "9007199254740999", "senderAvatarId": 317]
        old.push(["type": "event", "id": id, "event": event])
        await eventually { delivered == ["9007199254740999"] }
        candidate.push(["type": "event", "id": id, "event": event])
        // Both sockets announce one inbox change; only the one in use reports it.
        old.push(["type": "event", "id": id, "event": ["type": "inbox.changed"]])
        candidate.push(["type": "event", "id": id, "event": ["type": "inbox.changed"]])
        await eventually { delivered.count == 2 }
        candidate.push(["type": "event", "id": id, "event": ["type": "ready", "cursor": "9007199254741005"]])
        await eventually { old.cancelled }
        XCTAssertEqual(delivered, ["9007199254740999", "inbox"])
        await subject.stop()
    }

    func testHandoffWaitsForChatReadyAndMediaWhileOldDeliversAndSuppressesDuplicates() async {
        let factory = SocketFactory(); var chatEvents: [String] = []; var mediaRevisions: [Int] = []
        var states: [GatewayState] = []
        let subject = gateway(factory, states: { states.append($0) })
        _ = await subject.subscribeChat(channelID: "chat", after: "0") { chatEvents.append($0["type"] as! String) }
        _ = await subject.subscribeMedia(channelID: "voice", token: "cap") { mediaRevisions.append($0["revision"] as! Int) }
        await eventually { factory.socket(0) != nil }; let old = factory.socket(0)!
        old.push(["type": "hello"])
        let chat = await subscribeID(old, kind: "chat"), media = await subscribeID(old, kind: "media")
        old.push(["type": "subscribed", "id": chat]); old.push(["type": "event", "id": chat, "event": ["type": "ready", "cursor": "0"]])
        old.push(["type": "subscribed", "id": media]); old.push(["type": "event", "id": media, "event": ["type": "snapshot", "revision": 1]])
        old.push(["type": "migrating"])
        await eventually { factory.socket(1) != nil }; let candidate = factory.socket(1)!; candidate.push(["type": "hello"])
        _ = await subscribeID(candidate, kind: "chat"); _ = await subscribeID(candidate, kind: "media")
        XCTAssertEqual(candidate.frames(type: "subscribe").first { $0["kind"] as? String == "media" }?["token"] as? String, "cap")
        candidate.push(["type": "subscribed", "id": chat]); candidate.push(["type": "subscribed", "id": media])
        await eventually { !old.cancelled }; XCTAssertFalse(old.cancelled, "subscribed at cursor zero must not promote before ready")
        old.push(["type": "event", "id": chat, "event": ["type": "message.created", "seq": "1"]])
        candidate.push(["type": "event", "id": chat, "event": ["type": "message.created", "seq": "1"]])
        await eventually { chatEvents.contains("message.created") }
        let reaction: [String: Any] = ["type": "message.reactions", "schemaVersion": 1, "channelId": "chat",
                                       "seq": "2", "messageId": "message-1", "reactions": [["emoji": "🎉", "authorIds": ["peer"]]]]
        old.push(["type": "event", "id": chat, "event": reaction])
        await eventually { chatEvents.contains("message.reactions") }
        let attachments: [String: Any] = ["type": "message.attachments", "schemaVersion": 1, "channelId": "chat",
                                          "seq": "3", "messageId": "message-1", "attachments": [[String: Any]]()]
        old.push(["type": "event", "id": chat, "event": attachments])
        await eventually { chatEvents.contains("message.attachments") }
        candidate.push(["type": "event", "id": chat, "event": reaction])
        candidate.push(["type": "event", "id": chat, "event": attachments])
        candidate.push(["type": "event", "id": chat, "event": ["type": "ready", "cursor": "3"]])
        XCTAssertEqual(chatEvents.filter { $0 == "message.created" }.count, 1)
        XCTAssertFalse(old.cancelled, "chat catch-up alone must not drop voice")
        candidate.push(["type": "event", "id": media, "event": ["type": "snapshot", "revision": 1]])
        await eventually("candidate did not promote") { old.cancelled }
        XCTAssertEqual(chatEvents.filter { $0 == "message.reactions" }.count, 1, "candidate reaction replay must be deduplicated")
        XCTAssertEqual(chatEvents.filter { $0 == "message.attachments" }.count, 1, "attachment updates are sequenced like reactions")
        XCTAssertEqual(mediaRevisions, [1], "stale candidate snapshot must not be redelivered")
        XCTAssertEqual(states, [.connecting, .connected], "planned handoff must not publish disconnection")
        await subject.stop()
    }

    func testForwardUpdatesAdvanceReplayAndDeduplicateDuringHandoff() async {
        let factory = SocketFactory(); var delivered: [String] = []
        let subject = gateway(factory)
        _ = await subject.subscribeChat(channelID: "chat", after: "4") { event in
            if let seq = event["seq"] as? String { delivered.append(seq) }
        }
        await eventually { factory.socket(0) != nil }; let old = factory.socket(0)!
        old.push(["type": "hello"])
        let id = await subscribeID(old, kind: "chat")
        old.push(["type": "subscribed", "id": id])
        old.push(["type": "event", "id": id, "event": ["type": "ready", "cursor": "4"]])
        old.push(["type": "migrating"])
        await eventually { factory.socket(1) != nil }; let candidate = factory.socket(1)!
        candidate.push(["type": "hello"])
        _ = await subscribeID(candidate, kind: "chat")
        let forward: [String: Any] = ["type": "message.forward", "seq": "5",
                                      "message": ["seq": "1", "forwardSeq": "5"]]
        old.push(["type": "event", "id": id, "event": forward])
        await eventually { delivered == ["5"] }
        candidate.push(["type": "event", "id": id, "event": forward])
        candidate.push(["type": "event", "id": id, "event": ["type": "ready", "cursor": "5"]])
        candidate.push(["type": "subscribed", "id": id])
        await eventually("forward checkpoint did not promote candidate") { old.cancelled }
        XCTAssertFalse(candidate.cancelled)
        XCTAssertEqual(delivered, ["5"], "overlapping forward events must not be redelivered")
        candidate.push(["type": "event", "id": id, "event": ["type": "message.created", "seq": "6"]])
        await eventually { delivered == ["5", "6"] }
        XCTAssertFalse(candidate.cancelled, "a message after a forward must not be treated as a gap")
        await subject.stop()
    }

    func testChatCandidateNeedsReadyCheckpointEvenAtZero() async {
        let factory = SocketFactory(); var delivered = 0; let subject = gateway(factory)
        _ = await subject.subscribeChat(channelID: "chat", after: "0") { if $0["type"] as? String == "message.created" { delivered += 1 } }
        await eventually { factory.socket(0) != nil }; let old = factory.socket(0)!; old.push(["type": "hello"])
        let id = await subscribeID(old, kind: "chat")
        old.push(["type": "subscribed", "id": id]); old.push(["type": "event", "id": id, "event": ["type": "ready", "cursor": "0"]])
        old.push(["type": "migrating"])
        await eventually { factory.socket(1) != nil }; let candidate = factory.socket(1)!; candidate.push(["type": "hello"])
        _ = await subscribeID(candidate, kind: "chat"); candidate.push(["type": "subscribed", "id": id])
        try? await Task.sleep(for: .milliseconds(50))
        XCTAssertFalse(old.cancelled, "subscription acknowledgment is not a replay checkpoint")
        old.push(["type": "event", "id": id, "event": ["type": "message.created", "seq": "1"]])
        await eventually { delivered == 1 }
        candidate.push(["type": "event", "id": id, "event": ["type": "message.created", "seq": "1"]])
        candidate.push(["type": "event", "id": id, "event": ["type": "ready", "cursor": "1"]])
        await eventually { old.cancelled }; XCTAssertEqual(delivered, 1)
        await subject.stop()
    }

    func testCandidateThatReceivesHelloButNeverCatchesUpIsReplaced() async {
        let factory = SocketFactory(); var revisions: [Int] = []
        // Catch-up starts when the candidate opens, before the fixture sends
        // hello. Leave setup time on busy runners while still testing expiry.
        let subject = Gateway(baseURL: URL(string: "https://caper.invalid")!, socketFactory: { factory.make($0) },
                              catchupTimeout: .seconds(1), token: { nil }, state: { _, _ in })
        _ = await subject.subscribeMedia(channelID: "voice", token: "cap") { revisions.append($0["revision"] as! Int) }
        await eventually { factory.socket(0) != nil }; let old = factory.socket(0)!; old.push(["type": "hello"])
        let id = await subscribeID(old, kind: "media")
        old.push(["type": "subscribed", "id": id]); old.push(["type": "event", "id": id, "event": ["type": "snapshot", "revision": 0]])
        old.push(["type": "migrating"])
        await eventually { factory.socket(1) != nil }; let stalled = factory.socket(1)!; stalled.push(["type": "hello"])
        _ = await subscribeID(stalled, kind: "media"); stalled.push(["type": "subscribed", "id": id])
        await eventually { stalled.cancelled }
        old.push(["type": "event", "id": id, "event": ["type": "snapshot", "revision": 1]])
        await eventually { revisions == [0, 1] }; XCTAssertFalse(old.cancelled)
        await eventually { factory.socket(2) != nil }
        await subject.stop()
    }

    func testCandidateResyncRetriesWithoutResettingActiveChat() async {
        let factory = SocketFactory(); var events: [String] = []
        let subject = gateway(factory)
        _ = await subject.subscribeChat(channelID: "chat", after: "0") { events.append($0["type"] as! String) }
        await eventually { factory.socket(0) != nil }; let old = factory.socket(0)!
        old.push(["type": "hello"])
        let id = await subscribeID(old, kind: "chat")
        old.push(["type": "subscribed", "id": id])
        old.push(["type": "event", "id": id, "event": ["type": "ready", "cursor": "0"]])
        old.push(["type": "migrating"])
        await eventually { factory.socket(1) != nil }; let candidate = factory.socket(1)!
        candidate.push(["type": "hello"]); _ = await subscribeID(candidate, kind: "chat")
        candidate.push(["type": "event", "id": id, "event": ["type": "resync_required"]])
        await eventually("failed candidate was not discarded") { candidate.cancelled }
        XCTAssertFalse(events.contains("resync_required"))
        XCTAssertFalse(old.cancelled)
        old.push(["type": "event", "id": id, "event": ["type": "message.created", "seq": "1"]])
        await eventually { events.contains("message.created") }
        await eventually("replacement was not retried") { factory.socket(2) != nil }
        let retry = factory.socket(2)!
        retry.push(["type": "hello"]); _ = await subscribeID(retry, kind: "chat")
        XCTAssertEqual(retry.frames(type: "subscribe").first?["after"] as? String, "1")
        retry.push(["type": "subscribed", "id": id])
        retry.push(["type": "event", "id": id, "event": ["type": "ready", "cursor": "1"]])
        await eventually { old.cancelled }
        retry.push(["type": "event", "id": id, "event": ["type": "resync_required"]])
        await eventually("authoritative resync must still reach chat") { events.contains("resync_required") }
        XCTAssertEqual(events.filter { $0 == "resync_required" }.count, 1)
        await subject.stop()
    }

    func testCandidateFailureLeavesOldStreamDelivering() async {
        let factory = SocketFactory(); var delivered = 0; let subject = gateway(factory)
        _ = await subject.subscribeChat(channelID: "chat", after: "0") { if $0["type"] as? String == "message.created" { delivered += 1 } }
        await eventually { factory.socket(0) != nil }; let old = factory.socket(0)!; old.push(["type": "hello"])
        let id = await subscribeID(old, kind: "chat"); old.push(["type": "subscribed", "id": id]); old.push(["type": "event", "id": id, "event": ["type": "ready", "cursor": "0"]]); old.push(["type": "migrating"])
        await eventually { factory.socket(1) != nil }; factory.socket(1)!.fail()
        old.push(["type": "event", "id": id, "event": ["type": "message.created", "seq": "1"]])
        await eventually { delivered == 1 }; XCTAssertFalse(old.cancelled)
        await subject.stop()
    }

    func testCandidateOpenTimeoutLeavesOldStreamAndRetriesReplacement() async {
        let factory = SocketFactory(); var delivered = 0
        // This timeout also covers the initial healthy socket. Leave enough
        // time for the fixture to send hello on a busy hosted runner.
        let subject = Gateway(baseURL: URL(string: "https://caper.invalid")!, socketFactory: { factory.make($0) },
                              openTimeout: .seconds(1), token: { nil }, state: { _, _ in })
        _ = await subject.subscribeChat(channelID: "chat", after: "0") { if $0["type"] as? String == "message.created" { delivered += 1 } }
        await eventually { factory.socket(0) != nil }; let old = factory.socket(0)!; old.push(["type": "hello"])
        let id = await subscribeID(old, kind: "chat"); old.push(["type": "subscribed", "id": id]); old.push(["type": "event", "id": id, "event": ["type": "ready", "cursor": "0"]]); old.push(["type": "migrating"])
        await eventually { factory.socket(1) != nil }; let timedOut = factory.socket(1)!
        await eventually("candidate watchdog did not close socket") { timedOut.cancelled }
        old.push(["type": "event", "id": id, "event": ["type": "message.created", "seq": "1"]])
        await eventually { delivered == 1 }; XCTAssertFalse(old.cancelled)
        await eventually("replacement was not retried", timeout: .seconds(1)) { factory.socket(2) != nil }
        await subject.stop()
    }

    func testStableCommandRetriesAcrossPendingAndDrainingHandoff() async throws {
        let factory = SocketFactory(); let subject = gateway(factory)
        _ = await subject.subscribeMedia(channelID: "voice", token: nil) { _ in }
        await eventually { factory.socket(0) != nil }; let old = factory.socket(0)!; old.push(["type": "hello"])
        let media = await subscribeID(old, kind: "media"); old.push(["type": "subscribed", "id": media]); old.push(["type": "event", "id": media, "event": ["type": "snapshot", "revision": 0]])
        let command = Task { try await subject.command(method: "mute", timeout: .seconds(3)) }
        await eventually { old.frames(type: "command").count == 1 }; let first = old.frames(type: "command")[0]; let id = first["id"] as! String
        old.push(["type": "result", "id": id, "status": 409, "body": ["code": "command_pending"]])
        await eventually { old.frames(type: "command").count == 2 }
        XCTAssertEqual(old.frames(type: "command")[1]["id"] as? String, id); XCTAssertEqual(old.frames(type: "command")[1]["issuedAt"] as? Int, first["issuedAt"] as? Int)
        old.push(["type": "result", "id": id, "status": 503, "body": ["code": "gateway_draining"]])
        await eventually { factory.socket(1) != nil }; let next = factory.socket(1)!; next.push(["type": "hello"])
        _ = await subscribeID(next, kind: "media"); next.push(["type": "subscribed", "id": media]); next.push(["type": "event", "id": media, "event": ["type": "snapshot", "revision": 0]])
        await eventually { next.frames(type: "command").count == 1 }; let retried = next.frames(type: "command")[0]
        XCTAssertEqual(retried["id"] as? String, id); XCTAssertEqual(retried["issuedAt"] as? Int, first["issuedAt"] as? Int)
        next.push(["type": "result", "id": id, "status": 200, "body": ["ok": true]])
        let result = try await command.value
        XCTAssertEqual(result["ok"] as? Bool, true); await subject.stop()
    }

    func testRepeatedHandoffs() async {
        let factory = SocketFactory(); let subject = gateway(factory)
        _ = await subject.subscribeMedia(channelID: "voice", token: nil) { _ in }
        await eventually { factory.socket(0) != nil }; var current = factory.socket(0)!; current.push(["type": "hello"])
        let id = await subscribeID(current, kind: "media"); current.push(["type": "subscribed", "id": id]); current.push(["type": "event", "id": id, "event": ["type": "snapshot", "revision": 0]])
        for index in 1...2 {
            current.push(["type": "migrating"]); await eventually { factory.socket(index) != nil }
            let next = factory.socket(index)!; next.push(["type": "hello"]); _ = await subscribeID(next, kind: "media")
            next.push(["type": "subscribed", "id": id]); next.push(["type": "event", "id": id, "event": ["type": "snapshot", "revision": index]])
            await eventually { current.cancelled }; current = next
        }
        XCTAssertFalse(current.cancelled); await subject.stop()
    }

    func testStopDuringPendingAuthorizationThenResubscribeDoesNotClearNewOpeningTask() async {
        let tokens = TokenRequests(); let factory = SocketFactory()
        let subject = Gateway(baseURL: URL(string: "https://caper.invalid")!, socketFactory: { factory.make($0) },
                              token: { await tokens.fetch() }, state: { _, _ in })
        _ = await subject.subscribeMedia(channelID: "one", token: nil) { _ in }
        while await tokens.count != 1 { try? await Task.sleep(for: .milliseconds(10)) }
        await subject.stop()
        _ = await subject.subscribeMedia(channelID: "two", token: nil) { _ in }
        while await tokens.count != 2 { try? await Task.sleep(for: .milliseconds(10)) }
        await tokens.finishNext(); try? await Task.sleep(for: .milliseconds(30))
        _ = await subject.subscribeMedia(channelID: "three", token: nil) { _ in }
        try? await Task.sleep(for: .milliseconds(30)); let tokenCount = await tokens.count
        XCTAssertEqual(tokenCount, 2)
        await tokens.finishAll(); await eventually { factory.socket(0) != nil }; XCTAssertEqual(factory.count, 1); await subject.stop()
    }

    func testActiveFailureDuringReplacementAuthorizationDoesNotBlockRecovery() async {
        let tokens = TokenRequests(); let factory = SocketFactory()
        let subject = Gateway(baseURL: URL(string: "https://caper.invalid")!, socketFactory: { factory.make($0) },
                              token: { factory.count == 0 ? nil : await tokens.fetch() }, state: { _, _ in })
        _ = await subject.subscribeMedia(channelID: "voice", token: "cap") { _ in }
        await eventually { factory.socket(0) != nil }; let old = factory.socket(0)!; old.push(["type": "hello"])
        let id = await subscribeID(old, kind: "media")
        old.push(["type": "subscribed", "id": id]); old.push(["type": "event", "id": id, "event": ["type": "snapshot", "revision": 0]])
        old.push(["type": "migrating"])
        let authorizationDeadline = ContinuousClock.now.advanced(by: .seconds(3))
        while await tokens.count != 1, ContinuousClock.now < authorizationDeadline { try? await Task.sleep(for: .milliseconds(10)) }
        old.fail()
        let recoveryDeadline = ContinuousClock.now.advanced(by: .seconds(3))
        while await tokens.count != 2, ContinuousClock.now < recoveryDeadline { try? await Task.sleep(for: .milliseconds(10)) }
        let requests = await tokens.count
        XCTAssertEqual(requests, 2, "cancelled replacement authorization must not block an active reconnect")
        await tokens.finishAll()
        await eventually { factory.socket(1) != nil }
        XCTAssertEqual(factory.count, 2, "the stale authorization must not open an extra socket")
        await subject.stop()
    }

    func testUnavailableSubscriptionIsSentAgainWithoutPublishingAnError() async {
        let factory = SocketFactory(); var messages: [String] = []; var chatEvents: [String] = []
        let subject = Gateway(baseURL: URL(string: "https://caper.invalid")!, socketFactory: { factory.make($0) },
                              token: { nil }, state: { _, message in if let message { messages.append(message) } })
        _ = await subject.subscribeChat(channelID: "chat", after: "4") { if let type = $0["type"] as? String { chatEvents.append(type) } }
        await eventually { factory.socket(0) != nil }; let socket = factory.socket(0)!; socket.push(["type": "hello"])
        let id = await subscribeID(socket, kind: "chat")
        socket.push(["type": "error", "id": id, "status": 503, "error": "messages unavailable"])
        await eventually("resubscribed") { socket.frames(type: "subscribe").filter { $0["id"] as? String == id }.count == 2 }
        XCTAssertEqual(socket.frames(type: "subscribe").last?["after"] as? String, "4", "the retry resumes from the same cursor")
        socket.push(["type": "subscribed", "id": id]); socket.push(["type": "event", "id": id, "event": ["type": "ready", "cursor": "4"]])
        await eventually { chatEvents == ["ready"] }
        XCTAssertTrue(messages.isEmpty, "a retried outage is not shown as an error")
        XCTAssertFalse(socket.cancelled)
        // A denial is never retried.
        socket.push(["type": "error", "id": id, "status": 403, "error": "channel access denied"])
        await eventually { chatEvents == ["ready", "subscription.error"] }
        XCTAssertEqual(messages, ["channel access denied"])
        XCTAssertEqual(socket.frames(type: "subscribe").count, 2)
        await subject.stop()
    }

    func testProfilesFeedUsesItsFixedIDAndAnOlderGatewayOnlyDropsIt() async {
        let factory = SocketFactory(); var messages: [String] = []; var profileEvents: [String] = []; var chatEvents = 0
        let subject = Gateway(baseURL: URL(string: "https://caper.invalid")!, socketFactory: { factory.make($0) },
                              token: { nil }, state: { _, message in if let message { messages.append(message) } })
        _ = await subject.subscribeChat(channelID: "chat", after: "0") { if $0["type"] as? String == "message.created" { chatEvents += 1 } }
        let id = await subject.subscribeProfiles { if let type = $0["type"] as? String { profileEvents.append(type) } }
        XCTAssertEqual(id, "profiles")
        await eventually { factory.socket(0) != nil }; let socket = factory.socket(0)!; socket.push(["type": "hello"])
        let chatID = await subscribeID(socket, kind: "chat")
        _ = await subscribeID(socket, kind: "profiles")
        let frame = socket.frames(type: "subscribe").first { $0["kind"] as? String == "profiles" }!
        XCTAssertEqual(Set(frame.keys), ["type", "id", "kind"], "the profiles subscription has no other fields")
        XCTAssertEqual(frame["id"] as? String, "profiles")
        socket.push(["type": "subscribed", "id": chatID]); socket.push(["type": "event", "id": chatID, "event": ["type": "ready", "cursor": "0"]])
        // An older gateway does not know the kind.
        socket.push(["type": "error", "id": "profiles", "status": 400, "error": "unknown subscription kind"])
        await eventually { profileEvents == ["subscription.error"] }
        socket.push(["type": "event", "id": chatID, "event": ["type": "message.created", "seq": "1"]])
        await eventually { chatEvents == 1 }
        XCTAssertFalse(socket.cancelled, "the socket and other subscriptions stay")
        XCTAssertTrue(messages.isEmpty, "no live-updates error is published")
        // It is not retried, even after a reconnect.
        socket.fail()
        await eventually { factory.socket(1) != nil }; let next = factory.socket(1)!; next.push(["type": "hello"])
        _ = await subscribeID(next, kind: "chat")
        XCTAssertFalse(next.frames(type: "subscribe").contains { $0["kind"] as? String == "profiles" })
        await subject.stop()
    }

    func testProfilesFeedIsSentAgainAfterReconnectAndDoesNotHoldUpAHandoff() async {
        let factory = SocketFactory(); var updates: [String] = []; let subject = gateway(factory)
        _ = await subject.subscribeProfiles { if let type = $0["type"] as? String { updates.append(type) } }
        let again = await subject.subscribeProfiles { if let type = $0["type"] as? String { updates.append(type) } }
        XCTAssertEqual(again, "profiles", "subscribing twice keeps one feed")
        await eventually { factory.socket(0) != nil }; let first = factory.socket(0)!; first.push(["type": "hello"])
        _ = await subscribeID(first, kind: "profiles")
        XCTAssertEqual(first.frames(type: "subscribe").count, 1)
        first.push(["type": "subscribed", "id": "profiles"])
        first.push(["type": "event", "id": "profiles", "event": ["type": "profile.updated", "person": ["id": "a", "username": "a", "displayName": "A"]]])
        await eventually { updates == ["ready", "profile.updated"] }
        first.fail()
        await eventually { factory.socket(1) != nil }; let second = factory.socket(1)!; second.push(["type": "hello"])
        let resent = await subscribeID(second, kind: "profiles")
        XCTAssertEqual(resent, "profiles")
        second.push(["type": "subscribed", "id": "profiles"]); second.push(["type": "migrating"])
        await eventually { factory.socket(2) != nil }; let candidate = factory.socket(2)!; candidate.push(["type": "hello"])
        _ = await subscribeID(candidate, kind: "profiles"); candidate.push(["type": "subscribed", "id": "profiles"])
        await eventually("a subscribed profiles feed needs no catch-up") { second.cancelled }
        candidate.push(["type": "event", "id": "profiles", "event": ["type": "space.updated", "space": ["id": "s", "name": "S", "ownerId": "o"]]])
        await eventually("a reconnect reloads once; the handoff's candidate does not") {
            updates == ["ready", "profile.updated", "ready", "space.updated"]
        }
        await subject.stop()
    }

    func testStopDuringPendingHandoffClosesBothStreams() async {
        let factory = SocketFactory(); let subject = gateway(factory)
        _ = await subject.subscribeMedia(channelID: "voice", token: nil) { _ in }
        await eventually { factory.socket(0) != nil }; let old = factory.socket(0)!; old.push(["type": "hello"])
        let id = await subscribeID(old, kind: "media"); old.push(["type": "subscribed", "id": id]); old.push(["type": "event", "id": id, "event": ["type": "snapshot", "revision": 0]]); old.push(["type": "migrating"])
        await eventually { factory.socket(1) != nil }; let candidate = factory.socket(1)!; await subject.stop()
        await eventually { old.cancelled && candidate.cancelled }; XCTAssertEqual(factory.count, 2)
    }

    func testHelloSendsImmediateHeartbeatBeforeSubscriptionsAndActivityWakesImmediately() async {
        let factory = SocketFactory(); let subject = gateway(factory)
        _ = await subject.subscribeSpacePresence(spaceID: "space-1") { _ in }
        await eventually { factory.socket(0) != nil }
        let socket = factory.socket(0)!
        socket.push(["type": "hello", "idleTimeoutSeconds": 1])
        _ = await subscribeID(socket, kind: "presence")
        let types = socket.allFrames.compactMap { $0["type"] as? String }
        XCTAssertEqual(types.first, "heartbeat", "initial heartbeat must precede presence subscribe")
        let initialHeartbeat = socket.frames(type: "heartbeat").first
        XCTAssertNotNil(initialHeartbeat?["activityAgeMs"] as? Int)

        try? await Task.sleep(for: .milliseconds(1_100))
        await subject.reportActivity()
        await eventually("waking from idle sends an immediate activity frame", timeout: .milliseconds(400)) {
            !socket.frames(type: "activity").isEmpty
        }
        let age = socket.frames(type: "activity").last?["activityAgeMs"] as? Int ?? .max
        XCTAssertLessThan(age, 1_000)
        await subject.stop()
    }
}
