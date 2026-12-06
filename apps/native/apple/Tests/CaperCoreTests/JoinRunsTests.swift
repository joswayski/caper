import XCTest
@testable import CaperCore

final class JoinRunsTests: XCTestCase {
    private var utc: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }

    private func person(_ index: Int) -> ChatAuthor {
        ChatAuthor(id: String(format: "member%06d", index), name: ["Ana", "Ben", "Cara", "Dev", "Eli"][index % 5], isGuest: false)
    }

    private func message(_ id: String, _ author: ChatAuthor, at createdAt: String, join: Bool = true) -> ChatMessage {
        ChatMessage(id: id, channelId: "chan00000001", seq: "1", author: author,
                    content: ChatContent(version: 1, type: "text", text: join ? "joined the space." : "hi", event: join ? "joined" : nil),
                    createdAt: createdAt, clientMessageId: "c-\(id)")
    }

    func testSentenceWordsTheLine() {
        XCTAssertEqual(JoinRuns.sentence("Ana"), "Ana joined the space.")
    }

    func testJoinsNeverGroupOrTakeTheNewMessagesLine() {
        let ana = person(0)
        let join = message("j1", ana, at: "2026-10-07T10:00:00Z")
        let join2 = message("j2", ana, at: "2026-10-07T10:00:30Z")
        let after = message("m1", ana, at: "2026-10-07T10:01:00Z", join: false)
        let before = message("m0", ana, at: "2026-10-07T09:59:00Z", join: false)
        XCTAssertFalse(MessageGrouping.isGrouped(after, after: join, inThread: false, calendar: utc))
        XCTAssertFalse(MessageGrouping.isGrouped(join, after: before, inThread: false, calendar: utc))
        XCTAssertFalse(MessageGrouping.isGrouped(join2, after: join, inThread: false, calendar: utc))
        let layout = MessageGrouping.layout([before, join, after].map(TimelineEntry.message), inThread: false, calendar: utc)
        XCTAssertTrue(layout.grouped.isEmpty)
        func row(_ seq: String, join: Bool) -> ChatMessage {
            ChatMessage(id: seq, channelId: "chan00000001", seq: seq, author: ana,
                        content: ChatContent(version: 1, type: "text", text: "x", event: join ? "joined" : nil),
                        createdAt: "2026-10-07T10:00:00Z", clientMessageId: seq)
        }
        XCTAssertEqual(ChannelUnreadDivider.messageID(messages: [row("10", join: false), row("11", join: true), row("12", join: false)],
                                                      readSeq: "10", lastSeq: "12", hasMore: false, viewerID: "viewer000001", blocked: []), "12")
    }

    func testJoinsAreNeverEditableByUpArrow() {
        let ana = person(0)
        let join = message("j1", ana, at: "2026-10-07T10:00:00Z")
        XCTAssertNil(LastEditableMessage.find(in: [join], viewerID: ana.id, threadRootID: nil))
        let first = message("m0", ana, at: "2026-10-07T09:59:00Z", join: false)
        XCTAssertEqual(LastEditableMessage.find(in: [first, join], viewerID: ana.id, threadRootID: nil)?.id, "m0")
    }

    func testDecodesOfficialJoinChannelAndJoinEvent() throws {
        let space = try JSONDecoder().decode(Space.self, from: Data(#"{"id":"Space1234567","name":"Caper","ownerId":"Owner1234567","official":true}"#.utf8))
        XCTAssertTrue(space.isOfficial)
        let plain = try JSONDecoder().decode(Space.self, from: Data(#"{"id":"Space1234567","name":"Studio","ownerId":"Owner1234567"}"#.utf8))
        XCTAssertNil(plain.official)
        XCTAssertFalse(plain.isOfficial)

        let detail = try JSONDecoder().decode(SpaceDetail.self, from: Data(#"{"space":{"id":"Space1234567","name":"Caper","ownerId":"Owner1234567","official":true},"channels":[],"members":[],"joinChannelId":"Chan12345678"}"#.utf8))
        XCTAssertEqual(detail.joinChannelId, "Chan12345678")
        XCTAssertTrue(detail.space.isOfficial)
        XCTAssertEqual(detail.with(members: []).joinChannelId, "Chan12345678", "a partial rebuild keeps the join channel")
        let off = try JSONDecoder().decode(SpaceDetail.self, from: Data(#"{"space":{"id":"Space1234567","name":"Studio","ownerId":"Owner1234567"},"channels":[],"members":[],"joinChannelId":null}"#.utf8))
        XCTAssertNil(off.joinChannelId)
        let old = try JSONDecoder().decode(SpaceDetail.self, from: Data(#"{"space":{"id":"Space1234567","name":"Studio","ownerId":"Owner1234567"},"channels":[],"members":[]}"#.utf8))
        XCTAssertNil(old.joinChannelId)

        let joined = try JSONDecoder().decode(ChatMessage.self, from: Data("""
            {"id":"Msg123456789012","channelId":"Chan12345678","seq":"4","author":{"id":"Member123456","name":"Ana","isGuest":false},
             "content":{"version":1,"type":"text","text":"joined the space.","event":"joined"},
             "createdAt":"2026-10-07T10:00:00Z","clientMessageId":"join-1"}
            """.utf8))
        XCTAssertTrue(joined.isJoin)
        XCTAssertEqual(joined.content.text, "joined the space.")
        let again = try JSONDecoder().decode(ChatMessage.self, from: JSONEncoder().encode(joined))
        XCTAssertTrue(again.isJoin, "the event survives a round trip (startup cache)")
        let odd = try JSONDecoder().decode(ChatContent.self, from: Data(#"{"version":1,"type":"text","text":"hi","event":7}"#.utf8))
        XCTAssertNil(odd.event, "a malformed event never drops the message")

        let preview = try JSONDecoder().decode(InvitePreview.self, from: Data("""
            {"code":"caper","space":{"name":"Caper","official":true},"channel":null,
             "inviter":{"username":"caper","displayName":"Caper"},"memberCount":3,"expiresAt":null}
            """.utf8))
        XCTAssertEqual(preview.space.official, true)
    }

    func testOfficialSpaceOfferShowsOnlyWithASpaceAndAnOffer() throws {
        let offer = try JSONDecoder().decode(OfficialSpaceOffer.self, from: Data(#"{"space":{"id":"Space1234567","name":"Caper","ownerId":"Owner1234567","official":true},"memberCount":12,"member":false,"offer":true}"#.utf8))
        XCTAssertTrue(offer.shows)
        XCTAssertEqual(offer.memberCount, 12)
        XCTAssertFalse(try JSONDecoder().decode(OfficialSpaceOffer.self, from: Data(#"{"space":null}"#.utf8)).shows)
        XCTAssertFalse(try JSONDecoder().decode(OfficialSpaceOffer.self, from: Data(#"{"space":{"id":"Space1234567","name":"Caper","ownerId":"Owner1234567"},"memberCount":12,"member":true,"offer":false}"#.utf8)).shows)
        XCTAssertEqual(OfficialSpace.members(1), "1 member")
        XCTAssertEqual(OfficialSpace.members(12), "12 members")
        XCTAssertNil(OfficialSpace.members(0))
        let space = try XCTUnwrap(offer.space)
        XCTAssertEqual(OfficialSpace.heading(space), "Join the official Caper space?")
        XCTAssertEqual(OfficialSpace.joinedNotice(space), "You joined Caper. Find it in your spaces.")
    }
}
