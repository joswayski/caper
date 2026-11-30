import XCTest
@testable import CaperCore

final class CallRecordTests: XCTestCase {
    private let maya = ChatAuthor(id: "member000001", name: "Maya", isGuest: false)
    private let alex = ChatAuthor(id: "member000002", name: "Alex", isGuest: false)

    private func record(_ call: MessageCall?, author: ChatAuthor? = nil, id: String = "m1",
                        at createdAt: String = "2026-11-30T21:22:00+00:00") -> ChatMessage {
        var message = ChatMessage(id: id, channelId: "dm0000000001", seq: "1", author: author ?? maya,
                                  content: ChatContent(version: 1, type: "text", text: "started a call."), createdAt: createdAt,
                                  clientMessageId: "c-\(id)")
        message.call = call
        return message
    }

    func testDuration() {
        XCTAssertEqual(CallRecord.duration(seconds: -5), "a few seconds")
        XCTAssertEqual(CallRecord.duration(seconds: 0), "a few seconds")
        XCTAssertEqual(CallRecord.duration(seconds: 59), "a few seconds")
        XCTAssertEqual(CallRecord.duration(seconds: 60), "1 minute")
        XCTAssertEqual(CallRecord.duration(seconds: 119), "1 minute")
        XCTAssertEqual(CallRecord.duration(seconds: 20 * 60), "20 minutes")
        XCTAssertEqual(CallRecord.duration(seconds: 3599), "59 minutes")
        XCTAssertEqual(CallRecord.duration(seconds: 3600), "1 hour")
        XCTAssertEqual(CallRecord.duration(seconds: 3660), "1 hour 1 minute")
        XCTAssertEqual(CallRecord.duration(seconds: 3900), "1 hour 5 minutes")
        XCTAssertEqual(CallRecord.duration(seconds: 7200), "2 hours")
        XCTAssertEqual(CallRecord.duration(seconds: 7200 + 59), "2 hours")
        // Whole seconds, from the message's time to `endedAt`, with fractions and offsets.
        XCTAssertEqual(CallRecord.duration(from: "2026-11-30T21:22:00.900Z", to: "2026-11-30T21:23:00.100Z"), "a few seconds")
        XCTAssertEqual(CallRecord.duration(from: "2026-11-30T21:22:00+00:00", to: "2026-11-30T21:42:00+00:00"), "20 minutes")
        XCTAssertEqual(CallRecord.duration(from: "2026-11-30T21:22:00Z", to: "2026-11-30T21:00:00Z"), "a few seconds", "clamped at zero")
    }

    func testLines() throws {
        let live = try XCTUnwrap(CallRecord.line(record(MessageCall()), viewerID: alex.id))
        XCTAssertEqual(live.text, "Maya started a call.")
        XCTAssertEqual(live.name, "Maya")
        XCTAssertEqual(live.tone, .live)

        let lasted = try XCTUnwrap(CallRecord.line(record(MessageCall(endedAt: "2026-11-30T21:42:00+00:00", answered: true)), viewerID: alex.id))
        XCTAssertEqual(lasted.text, "Maya started a call that lasted 20 minutes.")
        XCTAssertEqual(lasted.tone, .neutral)

        let unanswered = record(MessageCall(endedAt: "2026-11-30T21:23:00+00:00", answered: false))
        let noAnswer = try XCTUnwrap(CallRecord.line(unanswered, viewerID: maya.id))
        XCTAssertEqual(noAnswer.text, "Maya started a call. No answer.")
        XCTAssertEqual(noAnswer.tone, .neutral)
        let missed = try XCTUnwrap(CallRecord.line(unanswered, viewerID: alex.id))
        XCTAssertEqual(missed.text, "You missed a call from Maya.")
        XCTAssertEqual(missed.lead, "You missed a call from ")
        XCTAssertEqual(missed.name, "Maya")
        XCTAssertEqual(missed.tone, .missed)
        XCTAssertEqual(CallRecord.line(unanswered, viewerID: nil)?.tone, .missed)

        XCTAssertNil(CallRecord.line(record(nil), viewerID: alex.id), "an ordinary message has no line")
        XCTAssertEqual(CallRecord.accessibilityLabel(missed, time: "9:22 PM"), "You missed a call from Maya. 9:22 PM")
    }

    func testDecodingAndEvent() throws {
        let json = #"{"id":"m1","channelId":"dm0000000001","seq":"4","author":{"id":"member000001","name":"Maya","isGuest":false},"content":{"version":1,"type":"text","text":"started a call."},"createdAt":"2026-11-30T21:22:00+00:00","clientMessageId":"c1","call":{"endedAt":null,"answered":false}}"#
        let message = try JSONDecoder().decode(ChatMessage.self, from: Data(json.utf8))
        XCTAssertEqual(message.call, MessageCall(endedAt: nil, answered: false))
        XCTAssertTrue(message.isCallRecord)
        let plain = try JSONDecoder().decode(ChatMessage.self, from: Data(json.replacingOccurrences(of: #","call":{"endedAt":null,"answered":false}"#, with: "").utf8))
        XCTAssertNil(plain.call)

        let event = try JSONDecoder().decode(MessageCallEvent.self, from: Data(#"{"type":"message.call","schemaVersion":1,"channelId":"dm0000000001","seq":"42","messageId":"m1","call":{"endedAt":"2026-11-30T21:42:00+00:00","answered":true}}"#.utf8))
        XCTAssertTrue(event.isValid)
        XCTAssertEqual(event.call, MessageCall(endedAt: "2026-11-30T21:42:00+00:00", answered: true))
    }

    func testEndedCallWinsOverAnOpenCopy() {
        var snapshots = CallSnapshots()
        let open = record(MessageCall())
        snapshots.seed([open])
        XCTAssertEqual(snapshots.overlay(open), open)
        let ended = MessageCall(endedAt: "2026-11-30T21:42:00+00:00", answered: true)
        XCTAssertTrue(snapshots.apply(messageID: "m1", call: ended))
        var withReaction = open
        withReaction.reactions = [MessageReaction(emoji: "👍", authorIds: [alex.id])]
        let overlaid = snapshots.overlay(withReaction)
        XCTAssertEqual(overlaid.call, ended, "only the call is replaced")
        XCTAssertEqual(overlaid.reactions, withReaction.reactions)
        // A refetched copy that still shows the call open never reopens it.
        snapshots.seed([open])
        XCTAssertEqual(snapshots.overlay(open).call, ended)
        XCTAssertFalse(snapshots.apply(messageID: "m1", call: MessageCall()))
        XCTAssertNil(snapshots.overlay(record(nil)).call, "ordinary messages never gain a call")
    }

    func testCallRecordsNeverGroup() {
        let before = record(nil, id: "m0", at: "2026-11-30T21:21:00Z")
        let call = record(MessageCall(), id: "m1", at: "2026-11-30T21:22:00Z")
        let after = record(nil, id: "m2", at: "2026-11-30T21:23:00Z")
        XCTAssertTrue(MessageGrouping.isGrouped(after, after: before, inThread: false))
        XCTAssertFalse(MessageGrouping.isGrouped(call, after: before, inThread: false))
        XCTAssertFalse(MessageGrouping.isGrouped(after, after: call, inThread: false))
        let layout = MessageGrouping.layout([before, call, after].map(TimelineEntry.message), inThread: false)
        XCTAssertTrue(layout.grouped.isEmpty)
        XCTAssertTrue(layout.continued.isEmpty)
        XCTAssertNil(LastEditableMessage.find(in: [call], viewerID: maya.id, threadRootID: nil), "call records can't be edited")
    }
}
