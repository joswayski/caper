import Foundation
import XCTest
@testable import CaperCore

/// The Swift permission constants must match shared/permissions/permissions.json,
/// which every client and the API share (docs/media.md, "Space permissions").
final class SpacePermissionsTests: XCTestCase {
    /// Tests/CaperCoreTests sits five directories below the repository root.
    private func shared() throws -> [String: Any] {
        var root = URL(fileURLWithPath: #filePath)
        for _ in 0..<6 { root.deleteLastPathComponent() }
        let data = try Data(contentsOf: root.appendingPathComponent("shared/permissions/permissions.json"))
        return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    func testConstantsMatchSharedPermissionsJSON() throws {
        let json = try shared()
        let permissions = try XCTUnwrap(json["permissions"] as? [[String: Any]])
        XCTAssertEqual(permissions.count, SpacePermissions.permissions.count)
        for (entry, swift) in zip(permissions, SpacePermissions.permissions) {
            XCTAssertEqual(entry["key"] as? String, swift.key)
            XCTAssertEqual(entry["bit"] as? Int, swift.bit, swift.key)
            XCTAssertEqual(entry["scope"] as? String, swift.scope.rawValue, swift.key)
            XCTAssertEqual(entry["label"] as? String, swift.label, swift.key)
            XCTAssertEqual(entry["description"] as? String, swift.description, swift.key)
        }
        let templates = try XCTUnwrap(json["templates"] as? [[String: Any]])
        XCTAssertEqual(templates.count, SpacePermissions.templates.count)
        for (entry, swift) in zip(templates, SpacePermissions.templates) {
            XCTAssertEqual(entry["key"] as? String, swift.key)
            XCTAssertEqual(entry["name"] as? String, swift.name, swift.key)
            XCTAssertEqual(entry["description"] as? String, swift.description, swift.key)
            XCTAssertEqual(SpacePermissions.parse(entry["permissions"] as? String), swift.permissions, swift.key)
        }
        XCTAssertEqual(SpacePermissions.parse(json["everyoneDefault"] as? String), SpacePermissions.everyoneDefault)
        XCTAssertEqual(SpacePermissions.parse(json["channelMask"] as? String), SpacePermissions.channelMask)
        // The named constants are the same bits.
        let byKey = Dictionary(uniqueKeysWithValues: SpacePermissions.permissions.map { ($0.key, $0.value) })
        XCTAssertEqual(byKey["SEND_MESSAGES"], Permission.sendMessages)
        XCTAssertEqual(byKey["MANAGE_MESSAGES"], Permission.manageMessages)
        XCTAssertEqual(byKey["SPEAK"], Permission.speak)
        XCTAssertEqual(byKey["MANAGE_ROLES"], Permission.manageRoles)
        XCTAssertEqual(byKey["VIEW_AUDIT_LOG"], Permission.viewAuditLog)
        XCTAssertEqual(byKey["MANAGE_EXPRESSIONS"], Permission.manageExpressions)
        XCTAssertEqual(SpacePermissions.channelPermissions.reduce(0) { $0 | $1.value }, SpacePermissions.channelMask)
    }

    func testDecimalStringsParseBelow2To53() {
        XCTAssertEqual(SpacePermissions.parse("9007199254740991"), SpacePermissions.all)
        XCTAssertEqual(SpacePermissions.parse("0"), 0)
        XCTAssertNil(SpacePermissions.parse(nil))
        XCTAssertNil(SpacePermissions.parse(""))
        XCTAssertNil(SpacePermissions.parse("-1"))
        XCTAssertNil(SpacePermissions.parse("12a"))
        XCTAssertEqual(SpacePermissions.string(Permission.sendMessages | Permission.viewChannel), "3")
    }

    func testSpacePayloadCarriesRolesBitsAndMemberRoles() throws {
        let json = """
        {"space":{"id":"Space1234567","name":"Friends","ownerId":"Owner0000001","permissions":"262144"},
         "channels":[{"id":"Chan00000001","spaceId":"Space1234567","name":"general","private":false,"joined":true,"permissions":"1"}],
         "members":[{"id":"Maya00000001","username":"maya","displayName":"Maya","owner":false,"roleIds":["Role00000002","Role00000001"]}],
         "roles":[{"id":"Role00000002","name":"Mods","color":6524486,"position":2,"permissions":"64","everyone":false},
                  {"id":"Role00000001","name":"Helpers","color":null,"position":1,"permissions":"0","everyone":false},
                  {"id":"Role00000000","name":"@everyone","color":null,"position":0,"permissions":"33555391","everyone":true}]}
        """
        let detail = try JSONDecoder().decode(SpaceDetail.self, from: Data(json.utf8))
        XCTAssertEqual(SpacePermissions.parse(detail.space.permissions), Permission.manageRoles)
        XCTAssertEqual(detail.channels.first?.permissions, "1")
        XCTAssertEqual(detail.roles.count, 3)
        XCTAssertEqual(detail.everyoneRole?.id, "Role00000000")
        XCTAssertEqual(detail.roleColor(of: detail.members[0]), 6524486)
        XCTAssertEqual(detail.rank(roleIds: detail.members[0].roleIds), 2)

        // A space.updated summary without bits keeps the ones the viewer had.
        let summary = Space(id: "Space1234567", name: "Renamed", ownerId: "Owner0000001")
        XCTAssertEqual(detail.space.applying(summary).permissions, "262144")
        let older = SpaceDetail(space: summary, channels: [Channel(id: "Chan00000001", spaceId: "Space1234567", name: "general", private: false)], members: [])
        let kept = older.keepingPermissions(of: detail)
        XCTAssertEqual(kept.space.permissions, "262144")
        XCTAssertEqual(kept.channels.first?.permissions, "1")
        XCTAssertEqual(kept.roles.count, 3)
    }

    func testOverwriteStatesNeverHoldABitInBothLists() {
        let row = ChannelOverwrite(type: .role, id: "Role00000000", name: "@everyone")
        let denied = row.setting(Permission.sendMessages, to: .deny)
        XCTAssertEqual(denied.state(Permission.sendMessages), .deny)
        XCTAssertEqual(denied.deny, "2")
        let allowed = denied.setting(Permission.sendMessages, to: .allow)
        XCTAssertEqual(allowed.allow, "2"); XCTAssertEqual(allowed.deny, "0")
        XCTAssertEqual(allowed.setting(Permission.sendMessages, to: .inherit).state(Permission.sendMessages), .inherit)
    }

    func testPermissionsEventAndAuditEntries() throws {
        XCTAssertEqual(ProfileFeedEvent.parse(["type": "space.permissions", "spaceId": "Space1234567"]), .spacePermissions(spaceID: "Space1234567"))
        XCTAssertNil(ProfileFeedEvent.parse(["type": "space.permissions"]))
        let json = """
        {"entries":[{"id":"7","action":"role.update","actor":{"id":"Alice0000001","username":"alice","displayName":"Alice"},
          "targetId":"Role00000002","targetName":"Moderator","changes":[{"key":"name","old":"Mods","new":"Moderator"},{"key":"color","old":null,"new":6524486}],
          "createdAt":"2026-11-30T10:00:00Z"}],"next":"7"}
        """
        let page = try JSONDecoder().decode(AuditLogPage.self, from: Data(json.utf8))
        XCTAssertEqual(page.next, "7")
        XCTAssertEqual(page.entries.first?.summary, "Alice updated role Moderator")
        XCTAssertEqual(page.entries.first?.changeLines, ["Name: Mods → Moderator", "Color: none → #638E46"])
        let sharing = AuditEntry(
            id: "8", action: "space.update",
            actor: AuditEntry.ActorInfo(id: "Alice0000001", username: "alice", displayName: "Alice"),
            targetId: "Space1234567", targetName: "Home",
            changes: [AuditEntry.Change(key: "emojiSharing", old: "off", new: "on")],
            createdAt: "2026-12-16T10:00:00Z"
        )
        XCTAssertEqual(sharing.summary, "Alice changed Emoji sharing from Off to On")
        XCTAssertEqual(sharing.changeLines, ["Emoji sharing: Off → On"])
    }
}
