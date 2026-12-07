import XCTest
@testable import CaperCore

private final class ScheduleTokenStore: TokenStore, @unchecked Sendable {
    var token: String? = "account-secret"
    func load() throws -> String? { token }
    func save(_ token: String) throws { self.token = token }
    func clear() throws { token = nil }
}

private final class ScheduleMockURLProtocol: URLProtocol, @unchecked Sendable {
    static var handler: ((URLRequest) throws -> (Int, Data))!
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        do {
            let (status, data) = try Self.handler(request)
            client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: nil,
                                                                  headerFields: ["content-type": "application/json"])!,
                                cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: data)
            client?.urlProtocolDidFinishLoading(self)
        } catch { client?.urlProtocol(self, didFailWithError: error) }
    }
    override func stopLoading() {}
}

private func scheduleBody(_ request: URLRequest) -> [String: Any] {
    var data = request.httpBody ?? Data()
    if data.isEmpty, let stream = request.httpBodyStream {
        stream.open()
        defer { stream.close() }
        var buffer = [UInt8](repeating: 0, count: 4096)
        while true {
            let count = stream.read(&buffer, maxLength: buffer.count)
            if count <= 0 { break }
            data.append(buffer, count: count)
        }
    }
    return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
}

/// Scheduled messages (docs/media.md, "Scheduled messages"): presets, zones,
/// wording, decoding, the list's upserts and the API calls.
final class ScheduledMessagesTests: XCTestCase {
    private let newYork = TimeZone(identifier: "America/New_York")!
    private let london = TimeZone(identifier: "Europe/London")!
    private let locale = Locale(identifier: "en_US")
    private let messageID = "Sched000000001A"

    private func at(_ text: String) -> Date { ScheduleTime.parse(text)! }
    /// Foundation's times may use narrow or plain no-break spaces before AM/PM.
    private func plain(_ text: String) -> String {
        text.replacingOccurrences(of: "\u{202F}", with: " ").replacingOccurrences(of: "\u{00A0}", with: " ")
    }
    private func titles(_ now: String, _ zone: TimeZone? = nil) -> [String] {
        let zone = zone ?? newYork
        return ScheduleTime.presets(now: at(now), zone: zone).map { plain(ScheduleTime.title($0, in: zone, locale: locale)) }
    }

    private func scheduledJSON(id: String? = nil, status: String = "pending", sendAt: String = "2026-12-01T14:00:00.000Z",
                               text: String = "See you", failure: String? = nil) -> String {
        let failureField = failure.map { #","failure":"\#($0)""# } ?? ""
        return #"{"id":"\#(id ?? messageID)","channelId":"chan00000001","spaceId":null,"conversationName":"Bob","text":"\#(text)","attachments":[],"suppressEmbeds":false,"sendAt":"\#(sendAt)","timeZone":"America/New_York","status":"\#(status)"\#(failureField)}"#
    }
    private func scheduled(id: String? = nil, status: String = "pending", sendAt: String = "2026-12-01T14:00:00.000Z",
                           failure: String? = nil) throws -> ScheduledMessage {
        try JSONDecoder().decode(ScheduledMessage.self, from: Data(scheduledJSON(id: id, status: status, sendAt: sendAt, failure: failure).utf8))
    }

    // MARK: Presets

    func testPresetsOfferLaterTodayTomorrowAndMonday() {
        // Tuesday 8:30 AM in New York: 9:00 AM is under an hour away, 1:00 PM is not.
        XCTAssertEqual(titles("2026-11-24T13:30:00Z"), ["Later today at 1:00 PM", "Tomorrow at 9:00 AM", "Monday at 9:00 AM"])
        let tuesday = ScheduleTime.presets(now: at("2026-11-24T13:30:00Z"), zone: newYork)
        XCTAssertEqual(tuesday.map(\.date), [at("2026-11-24T18:00:00Z"), at("2026-11-25T14:00:00Z"), at("2026-11-30T14:00:00Z")])
        // Exactly an hour before 1:00 PM still counts.
        XCTAssertEqual(titles("2026-11-24T17:00:00Z").first, "Later today at 1:00 PM")
        // Early morning: 9:00 AM itself.
        XCTAssertEqual(titles("2026-11-24T11:00:00Z").first, "Later today at 9:00 AM")
        // 5:30 PM: 6:00 PM is too close, so no Later today.
        XCTAssertEqual(titles("2026-11-24T22:30:00Z"), ["Tomorrow at 9:00 AM", "Monday at 9:00 AM"])
    }

    func testMondayIsSkippedWhenItIsTomorrowAndIsNextMondayOnAMonday() {
        // Sunday 10:00 AM: Tomorrow at 9:00 AM is Monday already.
        XCTAssertEqual(titles("2026-11-29T15:00:00Z"), ["Later today at 1:00 PM", "Tomorrow at 9:00 AM"])
        // Monday 10:00 AM: Monday's preset is a week away.
        XCTAssertEqual(titles("2026-11-30T15:00:00Z"), ["Later today at 1:00 PM", "Tomorrow at 9:00 AM", "Next Monday at 9:00 AM"])
        let monday = ScheduleTime.presets(now: at("2026-11-30T15:00:00Z"), zone: newYork)
        XCTAssertEqual(monday.last?.kind, .nextMonday)
        XCTAssertEqual(monday.last?.date, at("2026-12-07T14:00:00Z"))
    }

    func testNineAMStaysNineAMAcrossDaylightSavingChanges() {
        // Saturday evening before clocks fall back (Nov 1): Sunday 9:00 AM is EST.
        let fall = ScheduleTime.presets(now: at("2026-11-01T00:00:00Z"), zone: newYork)
        XCTAssertEqual(fall.map(\.kind), [.tomorrow, .monday])
        XCTAssertEqual(fall.map(\.date), [at("2026-11-01T14:00:00Z"), at("2026-11-02T14:00:00Z")])
        // Saturday night before clocks spring forward (Mar 8): Sunday 9:00 AM is EDT.
        let spring = ScheduleTime.presets(now: at("2026-03-08T03:00:00Z"), zone: newYork)
        XCTAssertEqual(spring.first?.date, at("2026-03-08T13:00:00Z"))
        XCTAssertEqual(ScheduleTime.time(hour: 9, daysAfter: 2, from: at("2026-03-08T03:00:00Z"), in: newYork), at("2026-03-09T13:00:00Z"))
    }

    func testPresetsUseTheChosenZonesNineAM() {
        // Tuesday 8:30 AM in New York is 1:30 PM in London: London's presets are London's 9:00 AM.
        let presets = ScheduleTime.presets(now: at("2026-11-24T13:30:00Z"), zone: london)
        XCTAssertEqual(presets.map(\.kind), [.laterToday, .tomorrow, .monday])
        XCTAssertEqual(presets.map(\.date), [at("2026-11-24T18:00:00Z"), at("2026-11-25T09:00:00Z"), at("2026-11-30T09:00:00Z")])
    }

    // MARK: Time zones

    func testOneToOneDMAcrossZonesShowsTheirTimeAndSwitch() throws {
        let zones = try JSONDecoder().decode(ConversationTimeZones.self, from: Data(
            #"{"recipient":{"name":"Bob","timeZone":"Europe/London"},"zones":[{"timeZone":"Europe/London","members":1}],"unknown":0}"#.utf8))
        let now = at("2026-11-24T15:12:00Z") // 10:12 AM in New York, 3:12 PM in London
        let mine = ScheduleMenu.build(now: now, viewer: newYork, zones: zones, recipientTime: false, locale: locale)
        XCTAssertEqual(mine.heading.map(plain), "It’s 3:12 PM for Bob")
        XCTAssertNil(mine.notice, "a one-to-one DM has no spread notice")
        XCTAssertEqual(mine.recipientTimeLabel, "Bob’s time")
        XCTAssertEqual(mine.zone, newYork)
        XCTAssertEqual(mine.choices.map { plain($0.label) },
                       ["Later today at 1:00 PM · 6:00 PM for Bob", "Tomorrow at 9:00 AM · 2:00 PM for Bob", "Monday at 9:00 AM · 2:00 PM for Bob"])

        let theirs = ScheduleMenu.build(now: now, viewer: newYork, zones: zones, recipientTime: true, locale: locale)
        XCTAssertEqual(theirs.zone, london, "the switch's zone is the one stored")
        XCTAssertTrue(theirs.usesRecipientZone)
        XCTAssertEqual(theirs.choices.first?.date, at("2026-11-24T18:00:00Z"), "6:00 PM in London")
        XCTAssertEqual(theirs.choices.first.map { plain($0.label) }, "Later today at 6:00 PM · 1:00 PM your time")

        // A recipient in your offset (or without a zone) gets neither.
        for other in [#""America/Toronto""#, "null"] {
            let same = try JSONDecoder().decode(ConversationTimeZones.self, from: Data(
                #"{"recipient":{"name":"Bob","timeZone":\#(other)},"zones":[],"unknown":1}"#.utf8))
            let menu = ScheduleMenu.build(now: now, viewer: newYork, zones: same, recipientTime: true, locale: locale)
            XCTAssertNil(menu.heading); XCTAssertNil(menu.recipientTimeLabel)
            XCTAssertEqual(menu.zone, newYork)
            XCTAssertNil(menu.choices.first?.detail)
        }
    }

    func testSpreadNoticeCountsOtherOffsetsExcludingYou() throws {
        func zones(_ names: [(String, String?)]) throws -> ConversationTimeZones {
            let list = names.map { zone, ex in
                let exField = ex.map { #","example":"\#($0)""# } ?? ""
                return #"{"timeZone":"\#(zone)","members":1\#(exField)}"#
            }.joined(separator: ",")
            return try JSONDecoder().decode(ConversationTimeZones.self, from: Data(#"{"recipient":null,"zones":[\#(list)],"unknown":2}"#.utf8))
        }
        let now = at("2026-11-24T15:00:00Z")
        XCTAssertNil(try zones([("America/Toronto", "Tom"), ("America/New_York", "Ann")]).spreadNotice(viewer: newYork, now: now),
                     "New York and Toronto match your offset")
        XCTAssertEqual(try zones([("America/Toronto", "Tom"), ("America/Denver", "Dr. Backwood")]).otherOffsetCount(viewer: newYork, now: now), 1)
        XCTAssertNil(try zones([("America/Toronto", "Tom"), ("America/Denver", "Dr. Backwood")]).spreadNotice(viewer: newYork, now: now),
                     "a single named other zone shows the person's local time directly without a banner")
        XCTAssertEqual(try zones([("America/Chicago", nil), ("Europe/London", nil), ("Not/AZone", nil)]).otherOffsetCount(viewer: newYork, now: now), 2,
                       "Chicago and London exclude your own offset; unknown names are skipped")
        XCTAssertEqual(try zones([("America/Chicago", "Bob"), ("Europe/London", "Eve")]).spreadNotice(viewer: newYork, now: now),
                       "Reaches 2 other time zones")
        XCTAssertEqual(try zones([("Europe/London", nil)]).spreadNotice(viewer: newYork, now: now),
                       "Reaches 1 other time zone")
        XCTAssertNil(try zones([]).spreadNotice(viewer: newYork, now: now))
        let menu = ScheduleMenu.build(now: now, viewer: newYork, zones: try zones([("Europe/London", "Bob"), ("Asia/Tokyo", "Carol")]), recipientTime: false, locale: locale)
        XCTAssertEqual(menu.notice, "Reaches 2 other time zones")
        XCTAssertEqual(menu.otherZoneCount, 2)
        XCTAssertNil(menu.recipientTimeLabel)
    }

    func testChannelKeepsFullDisplayNamesAndMemberCountsPerOtherOffsetBusiestFirst() throws {
        let zones = try JSONDecoder().decode(ConversationTimeZones.self, from: Data(#"""
            {"recipient":null,"unknown":0,"zones":[
              {"timeZone":"Europe/Madrid","members":3,"example":"Dr. Backwood"},
              {"timeZone":"Asia/Kolkata","members":2,"example":"Raj"},
              {"timeZone":"America/Toronto","members":5,"example":"Tom"},
              {"timeZone":"Europe/Paris","members":2,"example":"Eve"},
              {"timeZone":"Asia/Tokyo","members":1,"example":"Carol"},
              {"timeZone":"Pacific/Auckland","members":4}]}
            """#.utf8))
        let now = at("2026-12-02T12:00:00Z")
        // Toronto shares New York's clock; Madrid and Paris are one offset of
        // 5, named after Madrid with its full display name; Auckland names nobody.
        XCTAssertEqual(zones.examples(viewer: newYork, now: now, limit: 2).map(\.label), ["Dr. Backwood & 4 others", "Raj & 1 other"])
        XCTAssertEqual(zones.examples(viewer: newYork, now: now, limit: 3).map(\.label), ["Dr. Backwood & 4 others", "Raj & 1 other", "Carol"])
        XCTAssertEqual(zones.examples(viewer: TimeZone(identifier: "Europe/Madrid")!, now: now, limit: 3).map(\.name),
                       ["Tom", "Raj", "Carol"])
        // Wednesday 7:00 AM in New York: Later today at 9:00 AM is 3:00 PM in
        // Madrid and 7:30 PM in Kolkata; 11:00 PM in Tokyo (same calendar date).
        let menu = ScheduleMenu.build(now: now, viewer: newYork, zones: zones, recipientTime: false, locale: locale)
        XCTAssertEqual(menu.choices.first.map { plain($0.label) },
                       "Later today at 9:00 AM · 3:00 PM for Dr. Backwood & 4 others · 7:30 PM for Raj & 1 other")
        XCTAssertEqual(menu.localTimes(for: at("2026-12-02T14:00:00Z"), viewer: newYork, locale: locale).map { "\($0.label) | \(plain($0.time))" }, [
            "Dr. Backwood & 4 others | 3:00 PM",
            "Raj & 1 other | 7:30 PM",
            "Carol | 11:00 PM",
        ])
        // Wednesday 10:00 PM in New York is Thursday 4:00 AM in Madrid: includes short weekday and date.
        XCTAssertEqual(plain(ScheduleTime.localTime(at("2026-12-03T03:00:00Z"), in: TimeZone(identifier: "Europe/Madrid")!, relativeTo: newYork, locale: locale)),
                       "Thu, Dec 3, 4:00 AM")
    }

    func testTimeZonesDecode() throws {
        let decoded = try JSONDecoder().decode(ConversationTimeZones.self, from: Data(
            #"{"recipient":{"name":"Bob","timeZone":null},"zones":[{"timeZone":"Europe/London","members":2}],"unknown":1}"#.utf8))
        XCTAssertEqual(decoded.recipient?.name, "Bob")
        XCTAssertNil(decoded.recipient?.timeZone)
        XCTAssertEqual(decoded.zones.first?.timeZone, "Europe/London")
        XCTAssertEqual(decoded.zones.first?.members, 2)
        XCTAssertEqual(decoded.unknown, 1)
        let channel = try JSONDecoder().decode(ConversationTimeZones.self, from: Data(#"{"recipient":null,"zones":[],"unknown":0}"#.utf8))
        XCTAssertNil(channel.recipient)
    }

    func testOnlyIANANamesAreReported() {
        XCTAssertEqual(ScheduleTime.reportableZone("America/New_York"), "America/New_York")
        XCTAssertNil(ScheduleTime.reportableZone("GMT+0300"))
        XCTAssertNil(ScheduleTime.reportableZone(""))
        XCTAssertNil(ScheduleTime.reportableZone("Not/AZone"))
    }

    // MARK: Wording

    func testWhenAndConfirmationWording() {
        let now = at("2026-11-24T15:00:00Z") // Tuesday 10:00 AM in New York
        func notice(_ date: String) -> String { plain(ScheduleTime.scheduledNotice(at(date), now: now, in: newYork, locale: locale)) }
        XCTAssertEqual(notice("2026-11-24T18:00:00Z"), "Scheduled for today at 1:00 PM.")
        XCTAssertEqual(notice("2026-11-25T14:00:00Z"), "Scheduled for tomorrow at 9:00 AM.")
        XCTAssertEqual(notice("2026-11-27T14:00:00Z"), "Scheduled for Friday at 9:00 AM.", "weekdays keep their capitals")
        XCTAssertEqual(notice("2026-12-14T14:00:00Z"), "Scheduled for Dec 14 at 9:00 AM.")
        XCTAssertEqual(plain(ScheduleTime.when(at("2026-11-25T14:00:00Z"), now: now, in: newYork, locale: locale)), "Tomorrow at 9:00 AM")
        XCTAssertEqual(ScheduleTime.zoneSubtitle(newYork, at: now, locale: locale), "Time zone: Eastern Standard Time")
        XCTAssertEqual(ScheduleTime.problem(now.addingTimeInterval(-60), now: now), "Pick a time in the future.")
        XCTAssertEqual(ScheduleTime.problem(now.addingTimeInterval(121 * 86_400), now: now), "Schedule up to 120 days ahead.")
        XCTAssertNil(ScheduleTime.problem(now.addingTimeInterval(3600), now: now))
    }

    func testBarAndRowWording() throws {
        let now = at("2026-11-30T15:00:00Z")
        let one = try scheduled()
        XCTAssertEqual(ScheduleTime.barTitle([one], now: now, in: newYork, locale: locale).map(plain), "1 scheduled message · Tomorrow at 9:00 AM")
        XCTAssertNil(ScheduleTime.barTitle([], now: now, in: newYork, locale: locale))
        let failed = try scheduled(id: "Sched000000002A", status: "failed", failure: "you were blocked")
        XCTAssertEqual(ScheduleTime.barTitle([one, failed], now: now, in: newYork, locale: locale), "2 scheduled messages · Not sent")
        XCTAssertEqual(ScheduleTime.rowText(one), "See you")
        XCTAssertEqual(ScheduleTime.rowDetail(failed, now: now, in: newYork, locale: locale), "Not sent: you were blocked")
        XCTAssertEqual(plain(ScheduleTime.rowDetail(one, now: now, in: newYork, locale: locale)), "Tomorrow at 9:00 AM")
        // Picked in another zone: that zone's time too.
        XCTAssertEqual(plain(ScheduleTime.rowDetail(one, now: now, in: london, locale: locale)), "Tomorrow at 2:00 PM · 9:00 AM in New York")
    }

    // MARK: Decoding and the list

    func testScheduledMessagesDecodeAndSkipMalformedFiles() throws {
        let message = try JSONDecoder().decode(ScheduledMessage.self, from: Data(#"""
        {"id":"Sched000000001A","channelId":"chan00000001","spaceId":"Space0000001","conversationName":"design","text":"",
         "attachments":[{"id":"Asset0000001","kind":"image","contentType":"image/avif","name":"a.avif","size":5,"status":"ready"},{"id":7}],
         "suppressEmbeds":true,"sendAt":"2026-12-01T14:00:00.000Z","timeZone":"Europe/London","status":"failed","failure":"you left","messageId":null}
        """#.utf8))
        XCTAssertEqual(message.spaceId, "Space0000001")
        XCTAssertEqual(message.attachments.map(\.id), ["Asset0000001"])
        XCTAssertTrue(message.suppressEmbeds)
        XCTAssertEqual(message.sendDate, at("2026-12-01T14:00:00Z"))
        XCTAssertEqual(message.pickedZone, london)
        XCTAssertTrue(message.isFailed); XCTAssertTrue(message.isListed)
        XCTAssertEqual(message.failure, "you left")
        XCTAssertNil(message.messageId)
        XCTAssertEqual(ScheduleTime.rowText(message), "1 file")
        let list = try JSONDecoder().decode(ScheduledMessageList.self, from: Data(#"{"scheduled":[\#(scheduledJSON())]}"#.utf8))
        XCTAssertEqual(list.scheduled.map(\.id), [messageID])
    }

    func testScheduledRepliesAndForwardsDecodeAndRead() throws {
        func decode(_ text: String, _ extra: String) throws -> ScheduledMessage {
            let json = String(scheduledJSON(text: text).dropLast()) + ",\(extra)}"
            return try JSONDecoder().decode(ScheduledMessage.self, from: Data(json.utf8))
        }
        let reply = try decode("See you", #""replyTo":{"id":"Message00000001","authorName":"Bob"}"#)
        XCTAssertEqual(reply.replyTo, ScheduledMessage.ReplyTo(id: "Message00000001", authorName: "Bob"))
        XCTAssertNil(reply.forward)
        XCTAssertEqual(ScheduleTime.rowContext(reply), "Reply to Bob")
        XCTAssertEqual(ScheduleTime.rowText(reply), "See you")
        let deletedReply = try decode("See you", #""replyTo":{"id":"Message00000001","authorName":null}"#)
        XCTAssertNil(deletedReply.replyTo?.authorName)
        XCTAssertEqual(ScheduleTime.rowContext(deletedReply), "Reply")

        let forward = try decode("", #""forward":{"channelId":"chan00000002","messageId":"Message00000002","authorName":"Dana"}"#)
        XCTAssertEqual(forward.forward, ScheduledMessage.Forward(channelId: "chan00000002", messageId: "Message00000002", authorName: "Dana"))
        XCTAssertEqual(ScheduleTime.rowContext(forward), "Forward of Dana's message")
        XCTAssertNil(ScheduleTime.rowText(forward), "nothing under a forward without a note")
        let noted = try decode("Look", #""forward":{"channelId":"chan00000002","messageId":"Message00000002","authorName":null}"#)
        XCTAssertEqual(ScheduleTime.rowContext(noted), "Forward")
        XCTAssertEqual(ScheduleTime.rowText(noted), "Look")

        let plain = try scheduled()
        XCTAssertNil(plain.replyTo); XCTAssertNil(plain.forward)
        XCTAssertNil(ScheduleTime.rowContext(plain))
        XCTAssertEqual(ScheduleTime.rowText(plain), "See you")
    }

    func testRowsClipToAHundredCharacters() throws {
        let hundred = String(repeating: "a", count: 100)
        XCTAssertEqual(ScheduleTime.clip(hundred), hundred, "not cut")
        XCTAssertEqual(ScheduleTime.clip(hundred + "b"), hundred + "…")
        XCTAssertEqual(ScheduleTime.clip(String(repeating: "a", count: 98) + "  next words"), String(repeating: "a", count: 98) + "…",
                       "trailing whitespace goes before the ellipsis")
        // A skin-toned emoji is two scalars but one character: never split.
        let emoji = String(repeating: "a", count: 99) + "👍🏽" + "zz"
        XCTAssertEqual(ScheduleTime.clip(emoji), String(repeating: "a", count: 99) + "👍🏽…")
        let long = try JSONDecoder().decode(ScheduledMessage.self, from: Data(scheduledJSON(text: hundred + "b").utf8))
        XCTAssertEqual(ScheduleTime.rowText(long), hundred + "…")
    }

    func testEditCanSaveBlankTextOnlyWithFilesOrAsAForwardsNote() throws {
        let plain = try scheduled()
        XCTAssertTrue(plain.canSave(text: "Later"))
        XCTAssertFalse(plain.canSave(text: "  \n "))
        let withFile = String(scheduledJSON().replacingOccurrences(of: #""attachments":[]"#, with:
            #""attachments":[{"id":"Asset0000001","kind":"image","contentType":"image/avif","name":"a.avif","size":5,"status":"ready"}]"#))
        XCTAssertTrue(try JSONDecoder().decode(ScheduledMessage.self, from: Data(withFile.utf8)).canSave(text: ""))
        let forward = String(scheduledJSON().dropLast()) + #","forward":{"channelId":"chan00000002","messageId":"Message00000002","authorName":"Dana"}}"#
        XCTAssertTrue(try JSONDecoder().decode(ScheduledMessage.self, from: Data(forward.utf8)).canSave(text: ""), "a forward's note may be blank")
    }

    func testPausedRecipientDecodesAndSendNowAsksFirst() throws {
        let paused = try JSONDecoder().decode(ConversationTimeZones.self, from: Data(
            #"{"recipient":{"name":"Dr. Backwood","timeZone":null,"paused":true},"zones":[],"unknown":0}"#.utf8))
        XCTAssertEqual(paused.recipient?.paused, true)
        XCTAssertEqual(paused.pausedRecipient, "Dr. Backwood", "full display name")
        let missing = try JSONDecoder().decode(ConversationTimeZones.self, from: Data(
            #"{"recipient":{"name":"Bob","timeZone":"Europe/London"},"zones":[],"unknown":0}"#.utf8))
        XCTAssertEqual(missing.recipient?.paused, false, "missing is not paused")
        XCTAssertNil(missing.pausedRecipient)
        let off = try JSONDecoder().decode(ConversationTimeZones.self, from: Data(
            #"{"recipient":{"name":"Bob","timeZone":null,"paused":false},"zones":[],"unknown":0}"#.utf8))
        XCTAssertNil(off.pausedRecipient)
        let channel = try JSONDecoder().decode(ConversationTimeZones.self, from: Data(#"{"recipient":null,"zones":[],"unknown":0}"#.utf8))
        XCTAssertNil(channel.pausedRecipient)

        let now = at("2026-11-30T15:00:00Z") // Monday 10:00 AM in New York
        XCTAssertEqual(plain(ScheduleTime.sendNowNotice(name: "Bob", message: try scheduled(), now: now, in: newYork, locale: locale)),
                       "Bob has Do Not Disturb on, so they won’t be notified until it ends. It was going to send tomorrow at 9:00 AM.")
        XCTAssertEqual(plain(ScheduleTime.sendNowNotice(name: "Bob", message: try scheduled(sendAt: "2026-12-04T14:00:00.000Z"),
                                                        now: now, in: newYork, locale: locale)),
                       "Bob has Do Not Disturb on, so they won’t be notified until it ends. It was going to send Friday at 9:00 AM.",
                       "weekdays keep their capitals")

        XCTAssertEqual(plain(ScheduleTime.deleteNotice(try scheduled(), now: now, in: newYork, locale: locale)),
                       "It was going to send tomorrow at 9:00 AM. This can’t be undone.")
        XCTAssertEqual(ScheduleTime.deleteNotice(try scheduled(status: "failed", failure: "you were blocked"), now: now, in: newYork, locale: locale),
                       "This can’t be undone.", "a failed one was not going to send")
    }

    func testScheduledUpdatedEventsParse() throws {
        let raw = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(scheduledJSON().utf8)) as? [String: Any])
        XCTAssertEqual(ProfileFeedEvent.parse(["type": "scheduled.updated", "scheduled": raw]), .scheduledUpdated(try scheduled()))
        XCTAssertNil(ProfileFeedEvent.parse(["type": "scheduled.updated", "scheduled": ["id": messageID]]), "malformed")
        XCTAssertNil(ProfileFeedEvent.parse(["type": "scheduled.updated"]))
    }

    func testUpsertsByIDAndSentOrCanceledLeave() throws {
        var list: [ScheduledMessage] = []
        list = ScheduledList.upsert(try scheduled(id: "Sched000000002A", sendAt: "2026-12-02T14:00:00.000Z"), into: list)
        list = ScheduledList.upsert(try scheduled(), into: list)
        XCTAssertEqual(list.map(\.id), [messageID, "Sched000000002A"], "soonest first")
        list = ScheduledList.upsert(try scheduled(sendAt: "2026-12-03T14:00:00.000Z"), into: list)
        XCTAssertEqual(list.map(\.id), ["Sched000000002A", messageID], "moved, replaced by id")
        list = ScheduledList.upsert(try scheduled(id: "Sched000000002A", status: "failed", failure: "busy"), into: list)
        XCTAssertEqual(list.first?.status, "failed")
        list = ScheduledList.upsert(try scheduled(status: "sent"), into: list)
        list = ScheduledList.upsert(try scheduled(id: "Sched000000002A", status: "canceled"), into: list)
        XCTAssertTrue(list.isEmpty)
    }

    // MARK: API and model

    private func client() -> APIClient {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [ScheduleMockURLProtocol.self]
        return APIClient(baseURL: URL(string: "https://caper.invalid")!, session: URLSession(configuration: configuration),
                         tokenStore: ScheduleTokenStore())
    }

    func testAPICallsUseTheDocumentedRoutes() async throws {
        var requests: [String] = []
        var bodies: [String: [String: Any]] = [:]
        var headers: [String: String] = [:]
        let one = scheduledJSON()
        ScheduleMockURLProtocol.handler = { request in
            let key = "\(request.httpMethod ?? "") \(request.url!.path)"
            requests.append(key); bodies[key] = scheduleBody(request)
            headers[key] = request.value(forHTTPHeaderField: "x-caper-chat-token")
            switch key {
            case "PUT /api/account/time-zone": return (200, Data(#"{"timeZone":"Europe/London"}"#.utf8))
            case "GET /api/conversations/chan00000001/time-zones": return (200, Data(#"{"recipient":null,"zones":[],"unknown":0}"#.utf8))
            case "GET /api/scheduled-messages": return (200, Data(#"{"scheduled":[\#(one)]}"#.utf8))
            default: return (200, Data(one.utf8))
            }
        }
        let api = client()
        try await api.setTimeZone("Europe/London")
        _ = try await api.conversationTimeZones(channelID: "chan00000001")
        let list = try await api.scheduledMessages()
        XCTAssertEqual(list.count, 1)
        let sendAt = at("2026-12-01T14:00:00Z")
        _ = try await api.scheduleMessage(channelID: "chan00000001", sessionToken: "chat-secret", clientMessageID: "client-1", text: "See you",
                                          attachmentIDs: ["Asset0000001"], spoilerAttachmentIDs: [], suppressEmbeds: false,
                                          sendAt: sendAt, timeZone: "America/New_York")
        _ = try await api.rescheduleMessage(id: messageID, sendAt: sendAt, timeZone: "Europe/London")
        let move = try XCTUnwrap(bodies["PATCH /api/scheduled-messages/\(messageID)"])
        _ = try await api.editScheduledMessage(id: messageID, text: "See you at 10")
        let edit = try XCTUnwrap(bodies["PATCH /api/scheduled-messages/\(messageID)"])
        _ = try await api.cancelScheduledMessage(id: messageID)
        XCTAssertEqual(requests, [
            "PUT /api/account/time-zone",
            "GET /api/conversations/chan00000001/time-zones",
            "GET /api/scheduled-messages",
            "POST /api/chat/channels/chan00000001/scheduled",
            "PATCH /api/scheduled-messages/\(messageID)",
            "PATCH /api/scheduled-messages/\(messageID)",
            "DELETE /api/scheduled-messages/\(messageID)",
        ])
        XCTAssertEqual(bodies["PUT /api/account/time-zone"]?["timeZone"] as? String, "Europe/London")
        let create = try XCTUnwrap(bodies["POST /api/chat/channels/chan00000001/scheduled"])
        XCTAssertEqual(headers["POST /api/chat/channels/chan00000001/scheduled"], "chat-secret", "scheduled with the chat token, like a send")
        XCTAssertEqual(create["clientMessageId"] as? String, "client-1")
        XCTAssertEqual(create["text"] as? String, "See you")
        XCTAssertEqual(create["attachmentIds"] as? [String], ["Asset0000001"])
        XCTAssertNil(create["spoilerAttachmentIds"]); XCTAssertNil(create["suppressEmbeds"])
        XCTAssertNil(create["replyToId"]); XCTAssertNil(create["forward"])
        XCTAssertEqual((create["sendAt"] as? String).flatMap(ScheduleTime.parse), sendAt)
        XCTAssertEqual(create["timeZone"] as? String, "America/New_York")
        XCTAssertEqual(move["timeZone"] as? String, "Europe/London")
        XCTAssertNil(move["text"])
        XCTAssertEqual(edit as NSDictionary, ["text": "See you at 10"] as NSDictionary, "new text alone keeps the time")
        XCTAssertNil(headers["PATCH /api/scheduled-messages/\(messageID)"])
    }

    func testSchedulingAForwardSendsItsSourceAndNote() async throws {
        var path = ""
        var body: [String: Any] = [:]
        ScheduleMockURLProtocol.handler = { [one = self.scheduledJSON()] request in
            path = request.url!.path; body = scheduleBody(request)
            return (200, Data(one.utf8))
        }
        let source = try JSONDecoder().decode(ChatMessage.self, from: Data(#"""
            {"id":"source000000001","channelId":"private00001","seq":"89","clientMessageId":"source-key",
             "author":{"id":"alice","name":"Alice","isGuest":false},"content":{"version":1,"type":"text","text":"hello"},"createdAt":"2026-10-06T12:00:00Z"}
            """#.utf8))
        _ = try await client().scheduleMessage(channelID: "chan00000002", sessionToken: "chat-secret", clientMessageID: "client-2", text: "Look",
                                               attachmentIDs: [], spoilerAttachmentIDs: [], suppressEmbeds: false, forwarding: source,
                                               sendAt: at("2026-12-01T14:00:00Z"), timeZone: "America/New_York")
        XCTAssertEqual(path, "/api/chat/channels/chan00000002/scheduled", "posted to the destination")
        XCTAssertEqual(body["text"] as? String, "Look", "the note")
        let forward = try XCTUnwrap(body["forward"] as? [String: Any])
        XCTAssertEqual(forward["sourceChannelId"] as? String, "private00001")
        XCTAssertEqual(forward["sourceMessageId"] as? String, "source000000001")
        XCTAssertNil(body["attachmentIds"]); XCTAssertNil(body["replyToId"]); XCTAssertNil(body["suppressEmbeds"])
    }

    @MainActor
    func testProfilesFeedReloadsTheListWhenReadyAndUpsertsEvents() async throws {
        var zoneReports: [String] = []
        ScheduleMockURLProtocol.handler = { [scheduledJSON = self.scheduledJSON()] request in
            switch request.url?.path {
            case "/api/drafts": return (200, Data(#"{"drafts":[]}"#.utf8))
            case "/api/scheduled-messages": return (200, Data(#"{"scheduled":[\#(scheduledJSON)]}"#.utf8))
            case "/api/account/time-zone":
                let zone = scheduleBody(request)["timeZone"] as? String ?? ""
                zoneReports.append(zone)
                return (200, Data(#"{"timeZone":"\#(zone)"}"#.utf8))
            default: return (404, Data(#"{"error":"not found"}"#.utf8))
            }
        }
        let model = AppModel(api: client(), landingDefaults: UserDefaults(suiteName: "caper.tests.\(UUID().uuidString)")!)
        model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
        model.receiveProfileFeed(["type": "ready"])
        for _ in 0..<200 where model.chat.scheduledMessages.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(model.chat.scheduledMessages.map(\.id), [messageID])
        if let zone = ScheduleTime.reportableZone(TimeZone.current.identifier) {
            for _ in 0..<200 where zoneReports.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertEqual(zoneReports, [zone], "the device's IANA zone is reported once the feed is live")
            model.receiveProfileFeed(["type": "ready"])
            try await Task.sleep(for: .milliseconds(100))
            XCTAssertEqual(zoneReports, [zone], "an unchanged zone is not reported again")
        }

        let moved = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(scheduledJSON(sendAt: "2026-12-05T14:00:00.000Z").utf8)) as? [String: Any])
        model.receiveProfileFeed(["type": "scheduled.updated", "scheduled": moved])
        XCTAssertEqual(model.chat.scheduledMessages.first?.sendAt, "2026-12-05T14:00:00.000Z")
        let sent = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(scheduledJSON(status: "sent").utf8)) as? [String: Any])
        model.receiveProfileFeed(["type": "scheduled.updated", "scheduled": sent])
        XCTAssertTrue(model.chat.scheduledMessages.isEmpty, "sent ones leave the list")
    }

    @MainActor
    func testSchedulingClearsTheComposerAndEditChangesTheTextInPlace() async throws {
        let channel = "chan00000001"
        var created: [String: Any]?
        var edited: [String: Any]?
        var token: String?
        ScheduleMockURLProtocol.handler = { [messageID = self.messageID, scheduledJSON = self.scheduledJSON(),
                                             changed = self.scheduledJSON(text: "See you at 10")] request in
            switch (request.httpMethod ?? "", request.url?.path ?? "") {
            case ("POST", "/api/chat/session"):
                return (200, Data(#"{"token":"chat-secret","author":{"id":"self","name":"Me","isGuest":false}}"#.utf8))
            case ("GET", "/api/chat/channels/\(channel)/messages"):
                return (200, Data(#"{"space":{"id":"Space0000001","name":"Fixture"},"channel":{"id":"\#(channel)","name":"general"},"messages":[],"cursor":"0","hasMore":false}"#.utf8))
            case ("POST", "/api/chat/channels/\(channel)/scheduled"):
                created = scheduleBody(request); token = request.value(forHTTPHeaderField: "x-caper-chat-token")
                return (200, Data(scheduledJSON.utf8))
            case ("PATCH", "/api/scheduled-messages/\(messageID)"):
                edited = scheduleBody(request)
                return (200, Data(changed.utf8))
            case ("GET", "/api/conversations/\(channel)/time-zones"):
                return (200, Data(#"{"recipient":{"name":"Bob Smith","timeZone":null,"paused":true},"zones":[],"unknown":0}"#.utf8))
            default: throw URLError(.badURL)
            }
        }
        let chat = ChatModel(api: client())
        await chat.open(channelID: channel, displayName: "Me")
        XCTAssertTrue(chat.showsSchedule, "schedule button stays visible for writable conversations")
        XCTAssertFalse(chat.canSchedule, "nothing to send")
        chat.draft = "See you"
        XCTAssertTrue(chat.canSchedule)
        chat.replyTargets["channel"] = try JSONDecoder().decode(MessageReply.self, from: Data(
            #"{"id":"Message00000001","author":{"id":"u","name":"U","isGuest":false},"text":"hi","hasAttachments":false}"#.utf8))
        XCTAssertTrue(chat.canSchedule, "a reply can be scheduled")

        let when = Date().addingTimeInterval(3600)
        try await chat.schedule(at: when, zone: newYork)
        XCTAssertEqual(token, "chat-secret")
        XCTAssertEqual(created?["text"] as? String, "See you")
        XCTAssertEqual(created?["timeZone"] as? String, "America/New_York")
        XCTAssertEqual(created?["replyToId"] as? String, "Message00000001")
        XCTAssertNil(created?["forward"])
        XCTAssertNotNil(created?["clientMessageId"] as? String)
        XCTAssertEqual(chat.draft, "", "scheduling clears the composer")
        XCTAssertNil(chat.replyTargets["channel"], "and its reply")
        XCTAssertEqual(chat.scheduledHere.map(\.id), [messageID])
        XCTAssertEqual(chat.scheduleNotice?.hasPrefix("Scheduled for "), true)

        try await chat.editScheduled(chat.scheduledHere[0], text: "See you at 10")
        XCTAssertEqual((edited ?? [:]) as NSDictionary, ["text": "See you at 10"] as NSDictionary, "Edit sends the text alone")
        XCTAssertEqual(chat.scheduledHere.map(\.text), ["See you at 10"], "the response replaces it, still scheduled")
        XCTAssertEqual(chat.draft, "", "and the composer stays empty")
        do {
            try await chat.editScheduled(chat.scheduledHere[0], text: "  ")
            XCTFail("a blank text without files is refused")
        } catch {}

        XCTAssertNil(chat.sendNowNotice(chat.scheduledHere[0]), "before the conversation's time zones load")
        await chat.loadConversationTimeZones()
        XCTAssertEqual(chat.sendNowNotice(chat.scheduledHere[0])?.hasPrefix("Bob Smith has Do Not Disturb on"), true,
                       "Send now asks first while the DM recipient has Do Not Disturb on")

        chat.draft = "See you"
        do {
            try await chat.schedule(at: Date().addingTimeInterval(-120), zone: newYork)
            XCTFail("a past time is refused")
        } catch {
            XCTAssertEqual(FriendlyError.message(for: error), "Pick a time in the future.")
        }
        XCTAssertEqual(chat.draft, "See you")
        await chat.stop()
    }
}
