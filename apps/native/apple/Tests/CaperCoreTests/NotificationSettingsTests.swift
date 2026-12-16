import XCTest
@testable import CaperCore

/// The spec's sample settings: a space level, a timed channel mute and an off, muted DM.
private let sampleSettings = #"""
{"level":"all","mobile":"whenInactive","overrides":[
  {"spaceId":"space0000001","level":"mentions","mutedUntil":null},
  {"spaceId":"space0000001","channelId":"chan00000002","level":null,"mutedUntil":"2026-10-08T05:00:00Z"},
  {"conversationId":"dm0000000001","level":"nothing","mutedUntil":"forever"}
]}
"""#

final class NotificationSettingsTests: XCTestCase {
    private let space = NotificationScope.space("space0000001")
    private let general = NotificationScope.channel(spaceID: "space0000001", channelID: "chan00000001")
    private let design = NotificationScope.channel(spaceID: "space0000001", channelID: "chan00000002")
    private let direct = NotificationScope.direct("dm0000000001")
    private let beforeMute = Date(timeIntervalSince1970: 1_791_432_000) // 2026-10-08T04:00:00Z
    private let afterMute = Date(timeIntervalSince1970: 1_791_439_200) // 2026-10-08T06:00:00Z

    private func decode(_ json: String) throws -> NotificationSettings {
        try JSONDecoder().decode(NotificationSettings.self, from: Data(json.utf8))
    }

    private func object(_ value: some Encodable) throws -> NSDictionary {
        try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(value)) as? NSDictionary)
    }

    // MARK: Decoding

    func testVoiceSettingsDefaultsAndExplicitReset() throws {
        XCTAssertTrue(try decode("{}").voiceStarted)
        let settings = try decode(#"{"voiceStarted":false,"overrides":[{"spaceId":"space0000001","voiceStarted":true}]}"#)
        XCTAssertFalse(settings.voiceStarted)
        XCTAssertEqual(settings.override(for: space)?.voiceStarted, true)
        XCTAssertFalse(try XCTUnwrap(settings.override(for: space)).isEmpty)
        var change = NotificationOverrideChange()
        change.voiceStarted = .some(nil)
        XCTAssertEqual(try object(change), ["voiceStarted": NSNull()] as NSDictionary)
        XCTAssertNil(settings.applying(change, to: space).override(for: space))
        XCTAssertEqual(NotificationRoute(userInfo: ["kind": "voice.started", "notificationId": "94", "spaceId": "space0000001", "channelId": "chan00000001"]),
                       .channel(spaceID: "space0000001", channelID: "chan00000001"))
    }

    func testHideMutedChannelsDecodesSavesAndFilters() throws {
        // Older servers omit the field: off.
        XCTAssertFalse(try decode(sampleSettings).hidesMutedChannels(spaceID: "space0000001"))
        var change = NotificationOverrideChange()
        change.hideMutedChannels = .some(true)
        XCTAssertEqual(try object(change), ["hideMutedChannels": true])
        change.hideMutedChannels = .some(nil)
        XCTAssertEqual(try object(change), ["hideMutedChannels": NSNull()] as NSDictionary)

        let json = #"""
        {"overrides":[
          {"spaceId":"space0000001","level":null,"mutedUntil":"forever","voiceStarted":null,"hideMutedChannels":true},
          {"spaceId":"space0000001","channelId":"chan00000002","mutedUntil":"2026-10-08T05:00:00Z"},
          {"spaceId":"space0000001","channelId":"chan00000003","mutedUntil":"forever"},
          {"spaceId":"space0000001","channelId":"chan00000004","level":"nothing"}
        ]}
        """#
        let settings = try decode(json)
        XCTAssertTrue(settings.hidesMutedChannels(spaceID: "space0000001"))
        XCTAssertFalse(settings.hidesMutedChannels(spaceID: "space0000009"))
        let ids = ["chan00000001", "chan00000002", "chan00000003", "chan00000004"]
        // Only channels muted on their own hide; the space's own mute hides nothing.
        XCTAssertEqual(settings.visibleChannels(ids, spaceID: "space0000001", now: beforeMute) { $0 },
                       ["chan00000001", "chan00000004"])
        // An expired timed mute shows again.
        XCTAssertEqual(settings.visibleChannels(ids, spaceID: "space0000001", now: afterMute) { $0 },
                       ["chan00000001", "chan00000002", "chan00000004"])
        // The open channel and your voice channel stay.
        XCTAssertEqual(settings.visibleChannels(ids, spaceID: "space0000001", keeping: ["chan00000002", "chan00000003"],
                                                now: beforeMute) { $0 }, ids)
        // Off (reset to null) lists every channel, and the override keeps its mute.
        var reset = NotificationOverrideChange()
        reset.hideMutedChannels = .some(nil)
        let off = settings.applying(reset, to: space)
        XCTAssertEqual(off.visibleChannels(ids, spaceID: "space0000001", now: beforeMute) { $0 }, ids)
        XCTAssertNotNil(off.override(for: space))
        var on = NotificationOverrideChange()
        on.hideMutedChannels = .some(true)
        XCTAssertTrue(NotificationSettings().applying(on, to: space).hidesMutedChannels(spaceID: "space0000001"))
    }

    // MARK: Calls in DMs

    private let directCall: [AnyHashable: Any] = [
        "kind": "voice.started", "notificationId": "95", "conversationId": "dm0000000001", "title": "Maya",
        "body": "Maya is calling you.", "sender": "Maya", "senderId": "acct00000002", "senderAvatarId": 7,
        "createdAt": "2026-10-08T04:00:00.000Z",
    ]

    func testDirectCallNotificationOpensTheConversation() {
        XCTAssertEqual(NotificationRoute(userInfo: directCall), .direct(conversationID: "dm0000000001"))
        // A voice.started naming both a DM and a space is malformed.
        var mixed = directCall; mixed["spaceId"] = "space0000001"; mixed["channelId"] = "chan00000001"
        XCTAssertNil(NotificationRoute(userInfo: mixed))
        XCTAssertNil(IncomingCall(userInfo: mixed))
    }

    func testIncomingCallParsesOnlyDirectCalls() throws {
        let call = try XCTUnwrap(IncomingCall(userInfo: directCall))
        XCTAssertEqual(call.id, "95")
        XCTAssertEqual(call.conversationID, "dm0000000001")
        XCTAssertEqual(call.title, "Maya")
        XCTAssertEqual(call.body, "Maya is calling you.")
        XCTAssertEqual(call.callerID, "acct00000002")
        XCTAssertEqual(call.callerAvatarID, 7)
        XCTAssertEqual(call.createdAt, beforeMute)
        // A space's voice room is not a call; nor is a DM message or a call without its notification id.
        XCTAssertNil(IncomingCall(userInfo: ["kind": "voice.started", "notificationId": "94", "spaceId": "space0000001", "channelId": "chan00000001"]))
        XCTAssertNil(IncomingCall(userInfo: ["kind": "direct.message", "conversationId": "dm0000000001", "messageId": "m1"]))
        var unnumbered = directCall; unnumbered.removeValue(forKey: "notificationId")
        XCTAssertNil(IncomingCall(userInfo: unnumbered))
        // A group call's title is "Caller · Group"; the card still names the caller.
        var group = directCall; group["title"] = "Maya · Weekend plans"; group["body"] = "Maya started a call."
        XCTAssertEqual(IncomingCall(userInfo: group)?.callerName, "Maya")
    }

    func testIncomingCallRingsFortyFiveSecondsAndNotWhenStale() throws {
        let call = try XCTUnwrap(IncomingCall(userInfo: directCall))
        XCTAssertEqual(call.remaining(at: beforeMute), 45)
        XCTAssertEqual(call.remaining(at: beforeMute.addingTimeInterval(5)), 40)
        // Late but current: a short ring; replayed long after: none.
        XCTAssertEqual(call.remaining(at: beforeMute.addingTimeInterval(44)), 10)
        XCTAssertNil(call.remaining(at: beforeMute.addingTimeInterval(80)))
        var untimed = directCall; untimed.removeValue(forKey: "createdAt")
        XCTAssertEqual(IncomingCall(userInfo: untimed)?.remaining(at: afterMute), 45)
    }

    func testOnlyAcceptedDirectMessagesAndGroupsAreCallable() {
        let me = "acct00000001"
        func peer(_ id: String) -> DirectMessagePeer { DirectMessagePeer(id: id, username: id, displayName: id) }
        let accepted = DirectMessageConversation(id: "dm0000000001", peer: peer("acct00000002"), lastSeq: "0", readSeq: "0")
        XCTAssertTrue(DirectCall.callable(accepted, accountID: me))
        XCTAssertEqual(DirectCall.channel(accepted), Channel(id: "dm0000000001", spaceId: "", name: "acct00000002", private: true, joined: true))
        for status in [DirectMessageStatus.incoming, .outgoing] {
            let request = DirectMessageConversation(id: "dm0000000001", peer: peer("acct00000002"), lastSeq: "0", readSeq: "0", status: status)
            XCTAssertFalse(DirectCall.callable(request, accountID: me))
        }
        let blocked = DirectMessageConversation(id: "dm0000000001", peer: peer("acct00000002"), lastSeq: "0", readSeq: "0", blocked: true)
        XCTAssertFalse(DirectCall.callable(blocked, accountID: me))
        let notes = DirectMessageConversation(id: "dm0000000003", peer: peer(me), lastSeq: "0", readSeq: "0")
        XCTAssertFalse(DirectCall.callable(notes, accountID: me))
        XCTAssertEqual(VoiceContext(channelID: "dm0000000001", channelName: "Maya", spaceID: "", spaceName: "", direct: true).label, "Maya")
        XCTAssertEqual(VoiceContext(channelID: "chan00000001", channelName: "general", spaceID: "space0000001", spaceName: "Studio").label, "#general")
    }

    func testSettingsDecodeEveryScope() throws {
        let settings = try decode(sampleSettings)
        XCTAssertEqual(settings.level, .all)
        XCTAssertEqual(settings.mobile, .whenInactive)
        XCTAssertEqual(settings.overrides.map(\.scope), [space, design, direct])
        XCTAssertEqual(settings.overrideLevel(for: space), .mentions)
        XCTAssertNil(settings.overrideLevel(for: design))
        XCTAssertEqual(settings.override(for: design)?.mutedUntil, .date(Date(timeIntervalSince1970: 1_791_435_600)))
        XCTAssertEqual(settings.override(for: direct)?.mutedUntil, .forever)
        XCTAssertNil(settings.override(for: general))
    }

    func testSettingsTolerateUnknownValuesAndMalformedOverrides() throws {
        let settings = try decode(#"""
        {"level":"someday","mobile":"sometimes","overrides":[
          {"level":"all"},
          {"spaceId":"space0000002","level":"later","mutedUntil":"2026-10-08T05:00:00.250Z"},
          {"spaceId":"space0000003","level":null,"mutedUntil":"tomorrow"}
        ]}
        """#)
        XCTAssertEqual(settings.level, .mentions, "an unknown level reads as mentions")
        XCTAssertEqual(settings.mobile, .whenInactive)
        XCTAssertEqual(settings.overrides.map(\.scope), [.space("space0000002"), .space("space0000003")], "an override without a scope is skipped")
        XCTAssertEqual(settings.overrides[0].level, .mentions)
        guard case let .date(fractional)? = settings.overrides[0].mutedUntil else { return XCTFail("fractional seconds parse") }
        XCTAssertEqual(fractional.timeIntervalSince1970, 1_791_435_600.25, accuracy: 0.001)
        XCTAssertNil(settings.overrides[1].mutedUntil, "an unreadable mute is ignored")
        let empty = try decode("{}")
        XCTAssertEqual(empty, NotificationSettings(), "missing fields are the defaults")
    }

    // MARK: Request bodies

    func testOverrideChangesSendOnlyTheirFieldAndNullResets() throws {
        XCTAssertEqual(try object(NotificationOverrideChange.level(.mentions)), ["level": "mentions"])
        XCTAssertEqual(try object(NotificationOverrideChange.level(nil)), ["level": NSNull()], "null resets to Default")
        XCTAssertEqual(try object(NotificationOverrideChange.mute(.forever)), ["mutedUntil": "forever"])
        XCTAssertEqual(try object(NotificationOverrideChange.mute(nil)), ["mutedUntil": NSNull()], "null unmutes")
        let timed = NotificationOverrideChange.mute(.date(Date(timeIntervalSince1970: 1_791_435_600.75)))
        XCTAssertEqual(try object(timed), ["mutedUntil": "2026-10-08T05:00:00Z"], "whole-second UTC")
        XCTAssertEqual(try object(NotificationAccountChange(level: .nothing)), ["level": "nothing"])
        XCTAssertEqual(try object(NotificationAccountChange(mobile: .always)), ["mobile": "always"])
    }

    // MARK: Labels

    func testMenuAndSettingsCopy() {
        XCTAssertEqual(NotificationLevel.allCases.map(\.accountTitle), ["All messages", "Only @mentions and DMs", "Nothing"])
        XCTAssertEqual(NotificationLevel.allCases.map(\.overrideTitle), ["All messages", "Only @mentions", "Nothing"])
        XCTAssertEqual(NotificationLevel.defaultTitle(inheriting: .all), "Default (All messages)")
        XCTAssertEqual(NotificationLevel.defaultTitle(inheriting: .mentions), "Default (Only @mentions)")
        XCTAssertEqual(MobilePushPolicy.allCases.map(\.title), ["When I'm not active elsewhere", "Always"])
        XCTAssertEqual(MutePreset.allCases.map(\.title),
                       ["For 15 minutes", "For 1 hour", "For 8 hours", "For 24 hours", "Until I turn it back on"])
        XCTAssertEqual(NotificationLabels.muteTitle(for: space, muted: false), "Mute space")
        XCTAssertEqual(NotificationLabels.muteTitle(for: space, muted: true), "Unmute space")
        XCTAssertEqual(NotificationLabels.muteTitle(for: design, muted: false), "Mute channel")
        XCTAssertEqual(NotificationLabels.muteTitle(for: design, muted: true), "Unmute channel")
        XCTAssertEqual(NotificationLabels.muteTitle(for: direct, muted: false), "Mute conversation")
        XCTAssertEqual(NotificationLabels.muteTitle(for: direct, muted: true), "Unmute conversation")
        XCTAssertEqual(NotificationLabels.directNotificationsTitle(off: false), "Turn off notifications")
        XCTAssertEqual(NotificationLabels.directNotificationsTitle(off: true), "Turn on notifications")
        XCTAssertEqual(NotificationLabels.mutedWithSpace, "Muted with the space")
    }

    func testMutePresetsEndAfterTheirDuration() {
        let now = Date(timeIntervalSince1970: 1_791_432_000)
        let ends = MutePreset.allCases.map { $0.until(from: now) }
        XCTAssertEqual(ends, [.date(now.addingTimeInterval(900)), .date(now.addingTimeInterval(3_600)),
                              .date(now.addingTimeInterval(28_800)), .date(now.addingTimeInterval(86_400)), .forever])
    }

    func testMutedStatusUsesLocalTimeAndAddsTheDateWhenNotToday() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try XCTUnwrap(TimeZone(identifier: "America/Los_Angeles"))
        let locale = Locale(identifier: "en_US")
        let now = Date(timeIntervalSince1970: 1_791_478_800) // 2026-10-08T17:00:00Z, 10:00 AM PDT
        func label(_ mute: MuteUntil, _ format: CaperDateFormat = .auto) -> String {
            // Newer ICU puts a narrow no-break space before AM/PM.
            NotificationLabels.mutedStatus(mute, now: now, calendar: calendar, locale: locale, format: format)
                .replacingOccurrences(of: "\u{202F}", with: " ").replacingOccurrences(of: "\u{00A0}", with: " ")
        }
        XCTAssertEqual(label(.forever), "Muted")
        XCTAssertEqual(label(.date(Date(timeIntervalSince1970: 1_791_504_000))), "Muted until 5:00 PM") // same day
        XCTAssertEqual(label(.date(Date(timeIntervalSince1970: 1_791_590_400))), "Muted until Oct 9, 5:00 PM")
        XCTAssertEqual(label(.date(Date(timeIntervalSince1970: 1_798_938_000))), "Muted until Jan 2, 2027, 5:00 PM")
        // Day/Month/Year puts the day first.
        XCTAssertEqual(label(.date(Date(timeIntervalSince1970: 1_791_590_400)), .dmy), "Muted until 9 Oct, 5:00 PM")
        XCTAssertEqual(label(.date(Date(timeIntervalSince1970: 1_798_938_000)), .dmy), "Muted until 2 Jan 2027, 5:00 PM")
    }

    // MARK: Effective state

    func testMutesInheritFromTheSpaceAndExpire() throws {
        var settings = try decode(sampleSettings)
        XCTAssertTrue(settings.isMuted(design, now: beforeMute))
        XCTAssertFalse(settings.isMuted(design, now: afterMute), "an expired mute reads as unmuted")
        XCTAssertNil(settings.ownMute(for: design, now: afterMute))
        XCTAssertFalse(settings.isMutedWithSpace(design, now: beforeMute))
        XCTAssertEqual(settings.nextMuteExpiry(after: beforeMute), Date(timeIntervalSince1970: 1_791_435_600))
        XCTAssertNil(settings.nextMuteExpiry(after: afterMute), "forever never expires")

        settings = settings.applying(.mute(.forever), to: space)
        XCTAssertTrue(settings.isMuted(general, now: afterMute), "muting a space mutes its channels")
        XCTAssertTrue(settings.isMutedWithSpace(general, now: afterMute))
        XCTAssertNil(settings.ownMute(for: general, now: afterMute), "the channel's own mute stays separate")
        XCTAssertFalse(settings.isMutedWithSpace(space, now: afterMute))
        XCTAssertTrue(settings.isMuted(direct, now: afterMute))
    }

    func testDefaultNamesTheInheritedLevel() throws {
        let settings = try decode(sampleSettings)
        XCTAssertEqual(settings.inheritedLevel(for: space), .all, "a space inherits the account level")
        XCTAssertEqual(settings.inheritedLevel(for: design), .mentions, "a channel inherits its space's level")
        XCTAssertEqual(settings.inheritedLevel(for: .channel(spaceID: "space0000009", channelID: "chan00000009")), .all)
        XCTAssertTrue(settings.notificationsOff(direct))
        XCTAssertFalse(settings.notificationsOff(.direct("dm0000000002")))
    }

    func testChangesApplyAndEmptyOverridesDrop() throws {
        let settings = try decode(sampleSettings)
        let leveled = settings.applying(.level(.nothing), to: general)
        XCTAssertEqual(leveled.overrideLevel(for: general), .nothing)
        XCTAssertNil(leveled.override(for: general)?.mutedUntil)
        let reset = settings.applying(.mute(nil), to: design)
        XCTAssertNil(reset.override(for: design), "an override with no level and no mute is dropped")
        let unchanged = settings.applying(.level(.all), to: design)
        XCTAssertEqual(unchanged.override(for: design)?.mutedUntil, settings.override(for: design)?.mutedUntil, "a level change keeps the mute")
        let restored = reset.replacing(settings.override(for: design), for: design)
        XCTAssertEqual(restored.override(for: design), settings.override(for: design), "a failed change restores the previous override")
        let account = settings.applying(NotificationAccountChange(mobile: .always))
        XCTAssertEqual(account.mobile, .always)
        XCTAssertEqual(account.level, .all, "an account change touches only its field")
    }

    // MARK: Push payloads

    func testPushPayloadsRouteToTheirConversation() {
        let channel: [AnyHashable: Any] = ["aps": ["alert": ["title": "Maya · #design (Fixture Studio)", "body": "Hi"]],
                                           "kind": "channel.message", "messageId": "chan00000002m05",
                                           "spaceId": "space0000001", "channelId": "chan00000002"]
        let dm: [AnyHashable: Any] = ["aps": ["alert": ["title": "Maya", "body": "Hi"]], "kind": "direct.message",
                                      "messageId": "dm0000000001m01", "conversationId": "dm0000000001"]
        let future: [AnyHashable: Any] = ["kind": "reaction.added", "conversationId": "dm0000000001"]
        XCTAssertEqual(NotificationRoute(userInfo: channel), .channel(spaceID: "space0000001", channelID: "chan00000002"))
        XCTAssertEqual(NotificationRoute(userInfo: dm), .direct(conversationID: "dm0000000001"))
        XCTAssertEqual(NotificationRoute(userInfo: future), .direct(conversationID: "dm0000000001"), "unknown kinds still route")
        XCTAssertNil(NotificationRoute(userInfo: ["spaceId": "space0000001"]))
        XCTAssertNil(NotificationRoute(userInfo: ["conversationId": "", "channelId": 4]))

        let route = NotificationRoute.channel(spaceID: "space0000001", channelID: "chan00000002")
        XCTAssertTrue(route.isOpen(spaceID: "space0000001", channelID: "chan00000002", directMessageID: nil))
        XCTAssertFalse(route.isOpen(spaceID: "space0000001", channelID: "chan00000001", directMessageID: nil))
        XCTAssertFalse(route.isOpen(spaceID: "space0000001", channelID: "chan00000002", directMessageID: "dm0000000001"),
                       "a DM covers the channel that stays selected behind it")
        XCTAssertTrue(NotificationRoute.direct(conversationID: "dm0000000001")
            .isOpen(spaceID: "space0000001", channelID: nil, directMessageID: "dm0000000001"))
        XCTAssertFalse(NotificationRoute.direct(conversationID: "dm0000000001")
            .isOpen(spaceID: nil, channelID: nil, directMessageID: "dm0000000002"))
    }

    func testDeletedMessageRetractionsNameTheirOriginal() {
        let original: [AnyHashable: Any] = ["aps": ["alert": ["title": "Maya", "body": "Hi"]], "kind": "direct.message",
                                            "messageId": "dm0000000001m01", "conversationId": "dm0000000001"]
        let retraction: [AnyHashable: Any] = ["aps": ["alert": ["title": "Maya", "body": "This message was deleted."],
                                                      "interruption-level": "passive", "mutable-content": 1] as [String: Any],
                                              "kind": "message.deleted", "deletedMessageId": "dm0000000001m01",
                                              "conversationId": "dm0000000001", "sender": "Maya", "senderId": "maya0000001", "senderAvatarId": 31]
        let channel: [AnyHashable: Any] = ["kind": "message.deleted", "deletedMessageId": "chan00000002m05",
                                           "spaceId": "space0000001", "channelId": "chan00000002"]
        XCTAssertEqual(NotificationRetraction.deletedMessageID(retraction), "dm0000000001m01")
        XCTAssertEqual(NotificationRetraction.deletedMessageID(channel), "chan00000002m05")
        XCTAssertNil(NotificationRetraction.deletedMessageID(original), "an ordinary message push")
        XCTAssertNil(NotificationRetraction.deletedMessageID(["kind": "message.deleted"]))
        XCTAssertNil(NotificationRetraction.deletedMessageID(["kind": "message.deleted", "deletedMessageId": ""]))
        XCTAssertNil(NotificationRetraction.deletedMessageID(["kind": "direct.message", "deletedMessageId": "dm0000000001m01"]))

        XCTAssertTrue(NotificationRetraction.matches(original, messageID: "dm0000000001m01"))
        XCTAssertFalse(NotificationRetraction.matches(original, messageID: "dm0000000001m02"))
        XCTAssertFalse(NotificationRetraction.matches(retraction, messageID: "dm0000000001m01"), "the retraction itself never matches")
        XCTAssertFalse(NotificationRetraction.matches(["kind": "space.invitation", "notificationId": "91"], messageID: ""))
        // Retractions keep routing to their conversation when tapped.
        XCTAssertEqual(NotificationRoute(userInfo: retraction), .direct(conversationID: "dm0000000001"))
    }

    #if os(macOS)
    func testDesktopRetractionsRememberTheNewestMessages() {
        var list = DesktopNotifications.remembering("a", in: [])
        list = DesktopNotifications.remembering("b", in: list)
        list = DesktopNotifications.remembering("a", in: list)
        XCTAssertEqual(list, ["b", "a"], "a repeat moves to the end once")
        for index in 0..<(DesktopNotifications.retractedLimit + 5) { list = DesktopNotifications.remembering("m\(index)", in: list) }
        XCTAssertEqual(list.count, DesktopNotifications.retractedLimit)
        XCTAssertEqual(list.last, "m\(DesktopNotifications.retractedLimit + 4)")
        XCTAssertFalse(list.contains("a"), "the oldest are forgotten")
    }
    #endif

    func testInvitationsOpenReviewRatherThanAnInaccessibleConversation() {
        let space: [AnyHashable: Any] = ["kind": "space.invitation", "notificationId": "91", "spaceId": "space0000001"]
        let channel: [AnyHashable: Any] = ["kind": "channel.invitation", "notificationId": "92",
            "spaceId": "space0000001", "channelId": "chan00000002"]
        XCTAssertEqual(NotificationRoute(userInfo: space), .invitation(spaceID: "space0000001", channelID: nil))
        let route = NotificationRoute(userInfo: channel)
        XCTAssertEqual(route, .invitation(spaceID: "space0000001", channelID: "chan00000002"))
        XCTAssertFalse(route!.isOpen(spaceID: "space0000001", channelID: "chan00000002", directMessageID: nil))
        XCTAssertNil(NotificationRoute(userInfo: ["kind": "channel.invitation", "spaceId": "space0000001"]))
        XCTAssertNil(NotificationRoute(userInfo: ["kind": "space.invitation", "spaceId": "../secret"]))
        XCTAssertNil(NotificationRoute(userInfo: ["kind": "space.invitation", "spaceId": "space0000001", "channelId": "chan00000002"]))
    }
}

// MARK: API and model

private final class NotificationsMockURLProtocol: URLProtocol, @unchecked Sendable {
    private static let lock = NSLock()
    nonisolated(unsafe) private static var storedHandler: ((URLRequest) throws -> (Int, Data))?
    nonisolated(unsafe) private static var current = 0
    static let generationHeader = "X-Caper-Test-Generation"
    static var generation: Int { lock.withLock { current } }
    static var handler: ((URLRequest) throws -> (Int, Data))? {
        get { lock.withLock { storedHandler } }
        set { lock.withLock { storedHandler = newValue } }
    }
    static func reset() { lock.withLock { storedHandler = nil; current += 1 } }

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        do {
            // Channel selection starts an unread snapshot request that can outlive
            // logout and teardown. Never send it to the next test's handler.
            let handler = Self.lock.withLock {
                request.value(forHTTPHeaderField: Self.generationHeader) == String(Self.current)
                    ? Self.storedHandler : nil
            }
            guard let handler else { throw URLError(.cancelled) }
            let (status, data) = try handler(request)
            let response = HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: nil,
                                           headerFields: ["content-type": "application/json"])!
            client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: data)
            client?.urlProtocolDidFinishLoading(self)
        } catch { client?.urlProtocol(self, didFailWithError: error) }
    }
    override func stopLoading() {}
}

private final class NotificationsTokenStore: TokenStore, @unchecked Sendable {
    func load() throws -> String? { "account-secret" }
    func save(_ token: String) throws {}
    func clear() throws {}
}

private func requestJSON(_ request: URLRequest) throws -> NSDictionary? {
    var body = request.httpBody
    if body == nil, let stream = request.httpBodyStream {
        stream.open()
        defer { stream.close() }
        var data = Data()
        var buffer = [UInt8](repeating: 0, count: 4096)
        while true {
            let count = stream.read(&buffer, maxLength: buffer.count)
            if count <= 0 { break }
            data.append(buffer, count: count)
        }
        body = data
    }
    guard let body, !body.isEmpty else { return nil }
    return try JSONSerialization.jsonObject(with: body) as? NSDictionary
}

@MainActor
final class NotificationModelTests: XCTestCase {
    override func tearDown() {
        NotificationsMockURLProtocol.reset()
        super.tearDown()
    }

    private func client() -> APIClient {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [NotificationsMockURLProtocol.self]
        configuration.httpAdditionalHeaders = [NotificationsMockURLProtocol.generationHeader: String(NotificationsMockURLProtocol.generation)]
        return APIClient(baseURL: URL(string: "https://caper.invalid")!, session: URLSession(configuration: configuration),
                         tokenStore: NotificationsTokenStore())
    }

    func testNotificationRoutesAndBodies() async throws {
        let api = client()
        var requests: [(String, NSDictionary?)] = []
        NotificationsMockURLProtocol.handler = { request in
            let line = "\(request.httpMethod ?? "") \(request.url!.path)"
            requests.append((line, try requestJSON(request)))
            XCTAssertEqual(request.value(forHTTPHeaderField: "authorization"), "Bearer account-secret")
            switch line {
            case "GET /api/notifications/settings": return (200, Data(sampleSettings.utf8))
            case "PUT /api/notifications/settings": return (200, Data(#"{"level":"mentions","mobile":"whenInactive","overrides":[]}"#.utf8))
            case "PUT /api/spaces/space0000001/notifications":
                return (200, Data(#"{"spaceId":"space0000001","level":null,"mutedUntil":"forever"}"#.utf8))
            case "PUT /api/spaces/space0000001/channels/chan00000002/notifications":
                return (200, Data(#"{"spaceId":"space0000001","channelId":"chan00000002","level":"nothing","mutedUntil":null}"#.utf8))
            case "PUT /api/dms/dm0000000001/notifications":
                return (200, Data(#"{"conversationId":"dm0000000002","level":"nothing","mutedUntil":null}"#.utf8))
            case "POST /api/push/devices", "DELETE /api/push/devices": return (204, Data())
            default: throw URLError(.badURL)
            }
        }
        let loaded = try await api.notificationSettings()
        XCTAssertEqual(loaded.overrides.count, 3)
        let saved = try await api.updateNotificationSettings(NotificationAccountChange(level: .mentions))
        XCTAssertEqual(saved.level, .mentions)
        let space = try await api.updateNotificationOverride(.space("space0000001"), change: .mute(.forever))
        XCTAssertEqual(space.mutedUntil, .forever)
        let channel = try await api.updateNotificationOverride(.channel(spaceID: "space0000001", channelID: "chan00000002"),
                                                               change: .level(.nothing))
        XCTAssertEqual(channel.level, .nothing)
        do {
            _ = try await api.updateNotificationOverride(.direct("dm0000000001"), change: .level(nil))
            XCTFail("Another conversation's override must be rejected")
        } catch let error as APIError { XCTAssertEqual(error.status, 502) }
        do {
            _ = try await api.updateNotificationOverride(.direct("../account"), change: .level(nil))
            XCTFail("Expected local ID rejection")
        } catch let error as APIError { XCTAssertEqual(error.status, 400) }
        let token = String(repeating: "ab", count: 32)
        try await api.registerPushDevice(platform: "apns", token: token, appID: "chat.caper.ios")
        try await api.unregisterPushDevice(platform: "apns", token: token, appID: "chat.caper.ios")

        XCTAssertEqual(requests.map(\.0), [
            "GET /api/notifications/settings", "PUT /api/notifications/settings", "PUT /api/spaces/space0000001/notifications",
            "PUT /api/spaces/space0000001/channels/chan00000002/notifications", "PUT /api/dms/dm0000000001/notifications",
            "POST /api/push/devices", "DELETE /api/push/devices",
        ])
        XCTAssertNil(requests[0].1)
        XCTAssertEqual(requests[1].1, ["level": "mentions"])
        XCTAssertEqual(requests[2].1, ["mutedUntil": "forever"])
        XCTAssertEqual(requests[3].1, ["level": "nothing"])
        XCTAssertEqual(requests[4].1, ["level": NSNull()])
        XCTAssertEqual(requests[5].1, ["platform": "apns", "token": token, "appId": "chat.caper.ios"])
        XCTAssertEqual(requests[6].1, ["platform": "apns", "token": token, "appId": "chat.caper.ios"])
    }

    func testChangesAreOptimisticRevertOnFailureAndClearOnLogout() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
        var failing = false
        NotificationsMockURLProtocol.handler = { request in
            let line = "\(request.httpMethod ?? "") \(request.url!.path)"
            if failing, request.httpMethod == "PUT" { return (503, Data(#"{"error":"unavailable"}"#.utf8)) }
            switch line {
            case "GET /api/notifications/settings": return (200, Data(sampleSettings.utf8))
            case "PUT /api/notifications/settings": return (200, Data(#"{"level":"mentions","mobile":"always","overrides":[]}"#.utf8))
            case "PUT /api/spaces/space0000001/channels/chan00000001/notifications":
                return (200, Data(#"{"spaceId":"space0000001","channelId":"chan00000001","level":null,"mutedUntil":"forever"}"#.utf8))
            case "PUT /api/dms/dm0000000001/notifications":
                return (200, Data(#"{"conversationId":"dm0000000001","level":null,"mutedUntil":"forever"}"#.utf8))
            case "POST /api/auth/logout": return (204, Data())
            default: throw URLError(.badURL)
            }
        }
        let general = NotificationScope.channel(spaceID: "space0000001", channelID: "chan00000001")
        let direct = NotificationScope.direct("dm0000000001")
        XCTAssertNil(model.notificationSettings, "menus stay disabled until settings load")
        await model.setMute(.forever, for: general)
        XCTAssertNil(model.notificationSettings, "nothing is guessed before the first load")

        await model.loadNotificationSettings()
        XCTAssertEqual(model.notificationSettings?.overrides.count, 3)
        XCTAssertFalse(model.notificationsMuted(general))
        await model.setMute(.forever, for: general)
        XCTAssertEqual(model.notificationMute(general), .forever)
        XCTAssertTrue(model.notificationsMuted(general))

        failing = true
        await model.setMute(nil, for: general)
        XCTAssertEqual(model.notificationMute(general), .forever, "a failed unmute reverts")
        XCTAssertEqual(model.notificationError, NotificationLabels.saveFailed)
        await model.setNotificationLevel(nil, for: direct)
        XCTAssertTrue(model.notificationSettings?.notificationsOff(direct) == true, "a failed turn-on reverts")
        await model.setAccountNotificationLevel(.nothing)
        XCTAssertEqual(model.notificationSettings?.level, .all)

        failing = false
        await model.setAccountNotificationLevel(.mentions)
        XCTAssertNil(model.notificationError, "a new change clears the last error")
        XCTAssertEqual(model.notificationSettings?.level, .mentions)
        XCTAssertEqual(model.notificationSettings?.mobile, .whenInactive, "only the changed field is taken from the response")
        XCTAssertEqual(model.notificationSettings?.overrides.count, 4, "overrides, including the new channel mute, are kept")
        await model.setNotificationLevel(nil, for: direct)
        XCTAssertFalse(model.notificationSettings?.notificationsOff(direct) == true)
        XCTAssertEqual(model.notificationMute(direct), .forever)

        model.selectedSpaceID = "space0000001"
        model.selectedChannelID = "chan00000001"
        XCTAssertTrue(model.isShowing(.channel(spaceID: "space0000001", channelID: "chan00000001")))
        XCTAssertFalse(model.isShowing(.direct(conversationID: "dm0000000001")))

        await model.logout()
        XCTAssertNil(model.notificationSettings)
        XCTAssertNil(model.notificationError)
        XCTAssertFalse(model.notificationsMuted(general))
    }

    func testOverlappingSavesQueueAccountFieldsAndRejectScopesWithoutBlockingOthers() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
        var writes = 0
        let responses = DispatchSemaphore(value: 0)
        defer { for _ in 0..<5 { responses.signal() } }
        NotificationsMockURLProtocol.handler = { request in
            if request.httpMethod == "GET" { return (200, Data(sampleSettings.utf8)) }
            XCTAssertEqual(responses.wait(timeout: .now() + 5), .success)
            writes += 1
            return (503, Data(#"{"error":"unavailable"}"#.utf8))
        }
        await model.loadNotificationSettings()
        let before = model.notificationSettings
        let scope = NotificationScope.space("space0000001")
        let other = NotificationScope.direct("dm0000000001")
        // Main-actor tasks enter their optimistic state before suspending for HTTP.
        let level = Task { await model.setAccountNotificationLevel(.nothing) }
        while !model.accountNotificationsSaving.contains("level") { await Task.yield() }
        // A quick change back shows at once and waits for the save in flight.
        await model.setAccountNotificationLevel(.mentions)
        XCTAssertEqual(model.notificationSettings?.level, .mentions)
        let mobile = Task { await model.setMobilePushPolicy(.always) }
        let mute = Task { await model.setMute(.forever, for: scope) }
        while !model.notificationScopesSaving.contains(scope) { await Task.yield() }
        await model.setNotificationLevel(.nothing, for: scope)
        XCTAssertEqual(model.notificationSettings?.overrideLevel(for: scope), before?.overrideLevel(for: scope))
        let direct = Task { await model.setMute(nil, for: other) }
        while !model.notificationScopesSaving.contains(other) { await Task.yield() }
        XCTAssertTrue(model.accountNotificationsSaving.contains("mobile"))
        for _ in 0..<4 { responses.signal() }
        await level.value; await mobile.value; await mute.value; await direct.value
        XCTAssertEqual(writes, 4, "one request per independent field/scope; a change waiting behind a failed save is dropped")
        XCTAssertEqual(model.notificationSettings, before, "all failures restore confirmed values, not optimistic snapshots")
        XCTAssertTrue(model.accountNotificationsSaving.isEmpty)
        XCTAssertTrue(model.notificationScopesSaving.isEmpty)
        responses.signal()
        await model.setAccountNotificationLevel(.mentions)
        XCTAssertEqual(writes, 5, "failure permits a retry")
    }
}

// MARK: Do Not Disturb

extension NotificationSettingsTests {
    private func pacific() throws -> Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try XCTUnwrap(TimeZone(identifier: "America/Los_Angeles"))
        return calendar
    }

    private func local(_ calendar: Calendar, _ month: Int, _ day: Int, _ hour: Int, _ minute: Int = 0) throws -> Date {
        try XCTUnwrap(calendar.date(from: DateComponents(year: 2026, month: month, day: day, hour: hour, minute: minute)))
    }

    func testDoNotDisturbPresetsEndWhereEveryClientEndsThem() throws {
        let calendar = try pacific()
        let afternoon = try local(calendar, 11, 24, 15, 10)
        XCTAssertEqual(DoNotDisturbPreset.allCases.map(\.title),
                       ["30 minutes", "1 hour", "8 hours", "Until tomorrow morning", "Until I turn it off"])
        XCTAssertEqual(DoNotDisturbPreset.allCases.map { $0.until(from: afternoon, calendar: calendar) }, [
            .date(afternoon.addingTimeInterval(1_800)), .date(afternoon.addingTimeInterval(3_600)),
            .date(afternoon.addingTimeInterval(28_800)), .date(try local(calendar, 11, 25, 8)), .forever,
        ])
        // Between midnight and 4:59 "tomorrow morning" is this morning.
        let morning = DoNotDisturbPreset.tomorrowMorning
        XCTAssertEqual(morning.until(from: try local(calendar, 11, 25, 0), calendar: calendar), .date(try local(calendar, 11, 25, 8)))
        XCTAssertEqual(morning.until(from: try local(calendar, 11, 25, 4, 59), calendar: calendar), .date(try local(calendar, 11, 25, 8)))
        XCTAssertEqual(morning.until(from: try local(calendar, 11, 25, 5), calendar: calendar), .date(try local(calendar, 11, 26, 8)))
        // Late on the last day of a month, it is the next month's first morning.
        XCTAssertEqual(morning.until(from: try local(calendar, 11, 30, 23, 50), calendar: calendar), .date(try local(calendar, 12, 1, 8)))
    }

    func testDoNotDisturbEndLabelsUseLocalDaysAndTimes() throws {
        let calendar = try pacific()
        let locale = Locale(identifier: "en_US")
        let now = try local(calendar, 11, 24, 10) // Tuesday
        func plain(_ text: String) -> String {
            text.replacingOccurrences(of: "\u{202F}", with: " ").replacingOccurrences(of: "\u{00A0}", with: " ")
        }
        func label(_ until: MuteUntil) -> String { plain(DoNotDisturbLabels.endLabel(until, now: now, calendar: calendar, locale: locale)) }
        XCTAssertEqual(label(.date(try local(calendar, 11, 24, 15, 45))), "Until 3:45 PM")
        XCTAssertEqual(label(.date(try local(calendar, 11, 24, 23, 59))), "Until 11:59 PM", "still today")
        XCTAssertEqual(label(.date(try local(calendar, 11, 25, 0))), "Until tomorrow at 12:00 AM", "midnight is tomorrow")
        XCTAssertEqual(label(.date(try local(calendar, 11, 25, 8))), "Until tomorrow at 8:00 AM")
        XCTAssertEqual(label(.date(try local(calendar, 11, 26, 8))), "Until Thu 8:00 AM")
        XCTAssertEqual(label(.forever), "Until you turn it off")
        XCTAssertEqual(DoNotDisturbLabels.status(nil, now: now, calendar: calendar, locale: locale), "Off")
        XCTAssertEqual(plain(DoNotDisturbLabels.status(.date(try local(calendar, 11, 24, 15, 45)), now: now, calendar: calendar, locale: locale)),
                       "On · Until 3:45 PM")
        XCTAssertEqual(DoNotDisturbLabels.menuTitle(.forever, now: now, calendar: calendar, locale: locale),
                       "Do Not Disturb · Until you turn it off")
    }

    func testPausedUntilParsesAndExpiredPausesAreOff() throws {
        let now = Date(timeIntervalSince1970: 1_791_432_000) // 2026-10-08T04:00:00Z
        XCTAssertNil(try decode("{}").pausedUntil)
        XCTAssertNil(try decode(#"{"pausedUntil":null}"#).pausedUntil)
        XCTAssertNil(try decode(#"{"pausedUntil":"soon"}"#).pausedUntil, "an unreadable value is off")
        XCTAssertNil(try decode(#"{"pausedUntil":5}"#).pausedUntil)
        let forever = try decode(#"{"pausedUntil":"forever"}"#)
        XCTAssertEqual(forever.pausedUntil, .forever)
        XCTAssertEqual(forever.activePause(at: now), .forever)
        let timed = try decode(#"{"level":"mentions","pausedUntil":"2026-10-08T05:00:00Z"}"#)
        XCTAssertEqual(timed.level, .mentions)
        XCTAssertEqual(timed.activePause(at: now), .date(Date(timeIntervalSince1970: 1_791_435_600)))
        XCTAssertNil(timed.activePause(at: Date(timeIntervalSince1970: 1_791_435_600)), "a pause ends at its time")
        XCTAssertNil(try decode(#"{"pausedUntil":"2026-10-08T03:00:00Z"}"#).activePause(at: now), "an expired pause is off")
        XCTAssertNil(NotificationSettings().activePause(at: now))
    }

    func testDoNotDisturbChangesSendPausedUntilOnly() throws {
        XCTAssertEqual(try object(NotificationAccountChange.pause(nil)), ["pausedUntil": NSNull()], "null turns it off")
        XCTAssertEqual(try object(NotificationAccountChange.pause(.forever)), ["pausedUntil": "forever"])
        XCTAssertEqual(try object(NotificationAccountChange.pause(.date(Date(timeIntervalSince1970: 1_791_435_600.75)))),
                       ["pausedUntil": "2026-10-08T05:00:00Z"], "whole-second UTC")
        XCTAssertEqual(try object(NotificationAccountChange(level: .all)), ["level": "all"], "other changes leave it out")
        var voice = NotificationAccountChange()
        voice.voiceStarted = false
        XCTAssertEqual(try object(voice), ["voiceStarted": false])
        let paused = NotificationSettings().applying(.pause(.forever))
        XCTAssertEqual(paused.pausedUntil, .forever)
        XCTAssertNil(paused.applying(.pause(nil)).pausedUntil)
        XCTAssertEqual(paused.applying(NotificationAccountChange(level: .nothing)).pausedUntil, .forever)
    }

    func testNotificationsUpdatedEventParsesAccountFields() throws {
        let event = ProfileFeedEvent.parse(["type": "notifications.updated", "settings": [
            "level": "mentions", "mobile": "always", "voiceStarted": false, "pausedUntil": "forever"] as [String: Any]])
        guard case let .notificationsUpdated(settings)? = event else { return XCTFail("expected notification settings") }
        XCTAssertEqual(settings.level, .mentions)
        XCTAssertEqual(settings.mobile, .always)
        XCTAssertFalse(settings.voiceStarted)
        XCTAssertEqual(settings.pausedUntil, .forever)
        let off = ProfileFeedEvent.parse(["type": "notifications.updated", "settings": [
            "level": "all", "mobile": "whenInactive", "voiceStarted": true, "pausedUntil": NSNull()] as [String: Any]])
        guard case let .notificationsUpdated(cleared)? = off else { return XCTFail("expected notification settings") }
        XCTAssertNil(cleared.pausedUntil)
        XCTAssertNil(ProfileFeedEvent.parse(["type": "notifications.updated"]))
        XCTAssertNil(ProfileFeedEvent.parse(["type": "notifications.updated", "settings": "all"]))
        XCTAssertNil(ProfileFeedEvent.parse(["type": "notifications.updated", "settings": [String: Any]()]), "no guessed defaults")

        let mine = try decode(sampleSettings).applyingAccount(settings)
        XCTAssertEqual(mine.overrides.count, 3, "overrides are not part of the event and stay")
        XCTAssertEqual(mine.pausedUntil, .forever)
        let saving = try decode(sampleSettings).applyingAccount(settings, skipping: ["level"])
        XCTAssertEqual(saving.level, .all, "a field with a change in flight keeps it")
        XCTAssertEqual(saving.mobile, .always)
    }
}

extension NotificationModelTests {
    func testDoNotDisturbIsOptimisticRevertsAndFollowsOtherDevices() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
        var failing = false
        var bodies: [NSDictionary] = []
        NotificationsMockURLProtocol.handler = { request in
            if request.httpMethod == "GET" { return (200, Data(sampleSettings.utf8)) }
            if failing { return (503, Data(#"{"error":"unavailable"}"#.utf8)) }
            if let body = try requestJSON(request) { bodies.append(body) }
            return (200, Data(#"{"level":"all","mobile":"whenInactive","voiceStarted":true,"pausedUntil":"forever","overrides":[]}"#.utf8))
        }
        await model.setDoNotDisturb(.forever)
        XCTAssertNil(model.notificationSettings, "nothing is guessed before the first load")
        await model.loadNotificationSettings()
        XCTAssertNil(model.doNotDisturb)
        await model.setDoNotDisturb(.forever)
        XCTAssertEqual(bodies, [["pausedUntil": "forever"]])
        XCTAssertEqual(model.doNotDisturb, .forever)
        XCTAssertEqual(model.notificationSettings?.overrides.count, 3, "only Do Not Disturb is taken from the response")

        failing = true
        await model.setDoNotDisturb(nil)
        XCTAssertEqual(model.doNotDisturb, .forever, "a failed turn-off reverts")
        XCTAssertEqual(model.notificationError, DoNotDisturbLabels.saveFailed)

        model.receiveProfileFeed(["type": "notifications.updated", "settings": [
            "level": "mentions", "mobile": "always", "voiceStarted": false, "pausedUntil": NSNull()] as [String: Any]])
        XCTAssertNil(model.doNotDisturb, "turned off on another device")
        XCTAssertEqual(model.notificationSettings?.level, .mentions)
        XCTAssertEqual(model.notificationSettings?.overrides.count, 3)
        model.receiveProfileFeed(["type": "notifications.updated", "settings": [
            "level": "mentions", "mobile": "always", "voiceStarted": false, "pausedUntil": "2000-01-01T00:00:00Z"] as [String: Any]])
        XCTAssertNil(model.doNotDisturb, "an expired pause is off")
    }
}

// MARK: Status

extension NotificationSettingsTests {
    func testPresenceParsesAndUnknownReadsAsOnline() throws {
        XCTAssertEqual(try decode("{}").presence, .online)
        XCTAssertEqual(try decode(#"{"presence":"idle"}"#).presence, .idle)
        XCTAssertEqual(try decode(#"{"presence":"invisible"}"#).presence, .invisible)
        XCTAssertEqual(try decode(#"{"presence":"busy"}"#).presence, .online, "an unknown presence reads as online")
        XCTAssertEqual(try decode(#"{"presence":5}"#).presence, .online)
        let event = ProfileFeedEvent.parse(["type": "notifications.updated", "settings": [
            "level": "all", "mobile": "whenInactive", "voiceStarted": true, "pausedUntil": NSNull(), "presence": "invisible"] as [String: Any]])
        guard case let .notificationsUpdated(settings)? = event else { return XCTFail("expected notification settings") }
        XCTAssertEqual(settings.presence, .invisible)
        XCTAssertEqual(try decode(sampleSettings).applyingAccount(settings).presence, .invisible)
        XCTAssertEqual(try decode(sampleSettings).applyingAccount(settings, skipping: ["pausedUntil"]).presence, .online,
                       "a status still saving keeps its presence")
    }

    func testStatusPrefersInvisibleThenDoNotDisturb() {
        let now = Date(timeIntervalSince1970: 1_791_432_000)
        XCTAssertEqual(NotificationSettings().status(at: now), .online)
        XCTAssertEqual(NotificationSettings(presence: .idle).status(at: now), .idle)
        XCTAssertEqual(NotificationSettings(pausedUntil: .forever, presence: .idle).status(at: now), .dnd)
        XCTAssertEqual(NotificationSettings(pausedUntil: .forever, presence: .invisible).status(at: now), .invisible)
        XCTAssertEqual(NotificationSettings(pausedUntil: .date(now.addingTimeInterval(-1)), presence: .idle).status(at: now), .idle,
                       "an expired pause is off")
        XCTAssertEqual(AccountStatus.allCases.map(\.title), ["Online", "Idle", "Do Not Disturb", "Invisible"])
    }

    func testStatusChangesSendPresenceAndPausedUntilTogether() throws {
        XCTAssertEqual(try object(NotificationAccountChange.status(.online, pausedUntil: nil)),
                       ["presence": "online", "pausedUntil": NSNull()])
        XCTAssertEqual(try object(NotificationAccountChange.status(.invisible, pausedUntil: nil)),
                       ["presence": "invisible", "pausedUntil": NSNull()])
        XCTAssertEqual(try object(NotificationAccountChange.status(.online, pausedUntil: .forever)),
                       ["presence": "online", "pausedUntil": "forever"])
        XCTAssertEqual(try object(NotificationAccountChange.pause(.forever)), ["pausedUntil": "forever"], "Settings' switch leaves presence out")
        let idle = NotificationSettings(pausedUntil: .forever).applying(.status(.idle, pausedUntil: nil))
        XCTAssertEqual(idle.presence, .idle)
        XCTAssertNil(idle.pausedUntil)
        XCTAssertEqual(idle.applying(.pause(.forever)).presence, .idle, "a pause alone keeps the presence")
    }
}

extension NotificationModelTests {
    func testStatusIsOptimisticAndRevertsTogether() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
        var failing = false
        var bodies: [NSDictionary] = []
        NotificationsMockURLProtocol.handler = { request in
            if request.httpMethod == "GET" { return (200, Data(sampleSettings.utf8)) }
            if failing { return (503, Data(#"{"error":"unavailable"}"#.utf8)) }
            let body = try requestJSON(request)
            if let body { bodies.append(body) }
            let presence = body?["presence"] as? String ?? "online"
            let paused = (body?["pausedUntil"] as? String).map { "\"\($0)\"" } ?? "null"
            return (200, Data(#"{"level":"all","mobile":"whenInactive","presence":"\#(presence)","pausedUntil":\#(paused),"overrides":[]}"#.utf8))
        }
        await model.setStatus(.idle)
        XCTAssertNil(model.accountStatus, "nothing is guessed before the first load")
        await model.loadNotificationSettings()
        XCTAssertEqual(model.accountStatus, .online)
        XCTAssertEqual(model.ownStatusDot, model.ownPresence, "Online shows your live presence")

        await model.setStatus(.online, pausedUntil: .forever)
        XCTAssertEqual(model.accountStatus, .dnd)
        XCTAssertEqual(model.doNotDisturb, .forever)
        await model.setStatus(.invisible)
        XCTAssertEqual(bodies, [["presence": "online", "pausedUntil": "forever"], ["presence": "invisible", "pausedUntil": NSNull()]])
        XCTAssertEqual(model.accountStatus, .invisible)
        XCTAssertNil(model.doNotDisturb, "a status other than Do Not Disturb ends it")
        XCTAssertEqual(model.ownStatusDot, .offline)
        XCTAssertEqual(model.notificationSettings?.overrides.count, 3, "only the status is taken from the response")

        failing = true
        await model.setStatus(.idle)
        XCTAssertEqual(model.accountStatus, .invisible, "a failed change reverts")
        XCTAssertEqual(model.notificationError, StatusLabels.saveFailed)
        failing = false
        await model.setStatus(.idle)
        XCTAssertEqual(model.accountStatus, .idle)
        XCTAssertEqual(model.ownStatusDot, .idle)
        XCTAssertNil(model.notificationError)

        model.receiveProfileFeed(["type": "notifications.updated", "settings": [
            "level": "all", "mobile": "whenInactive", "voiceStarted": true, "pausedUntil": NSNull(), "presence": "online"] as [String: Any]])
        XCTAssertEqual(model.accountStatus, .online, "changed on another device")
    }

    func testOwnMemberRowFollowsTheChosenStatusAtOnce() async throws {
        let model = AppModel(api: client())
        model.account = Account(id: "owner0000001", username: "owner", displayName: "Owner")
        let me = Member(id: "owner0000001", username: "owner", displayName: "Owner", owner: true)
        let other = Member(id: "member000001", username: "other", displayName: "Other", owner: false)
        NotificationsMockURLProtocol.handler = { request in
            if request.httpMethod == "GET" { return (200, Data(sampleSettings.utf8)) }
            let body = try requestJSON(request)
            let presence = body?["presence"] as? String ?? "online"
            let paused = (body?["pausedUntil"] as? String).map { "\"\($0)\"" } ?? "null"
            return (200, Data(#"{"level":"all","mobile":"whenInactive","presence":"\#(presence)","pausedUntil":\#(paused),"overrides":[]}"#.utf8))
        }
        // The server's last snapshot, from while Do Not Disturb was on.
        let members: [[String: Any]] = [["userId": me.id, "status": "online", "doNotDisturb": true],
                                        ["userId": other.id, "status": "idle"]]
        model.presence.receive(["type": "snapshot", "members": members], generation: 0)
        XCTAssertEqual(model.memberStatus(for: me), .dnd, "the server's status until your settings load")
        await model.loadNotificationSettings()
        XCTAssertEqual(model.memberStatus(for: me), .online, "Online drops a stale snapshot's moon")
        await model.setStatus(.idle)
        XCTAssertEqual(model.memberStatus(for: me), .idle)
        await model.setStatus(.online, pausedUntil: .forever)
        XCTAssertEqual(model.memberStatus(for: me), .dnd)
        await model.setStatus(.invisible)
        XCTAssertEqual(model.memberStatus(for: me), .offline, "Invisible lists you under Offline before the next snapshot")
        XCTAssertEqual(model.memberStatus(for: other), .idle, "everyone else keeps their live status")
    }
}
