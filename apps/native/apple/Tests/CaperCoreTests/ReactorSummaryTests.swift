import XCTest
import ImageIO
@testable import CaperCore

final class ReactorSummaryTests: XCTestCase {
    private let alice = ReactorPerson(id: "alice", username: "alice", displayName: "Alice A", avatarId: 100)
    private let bob = ReactorPerson(id: "bob", username: "bob", displayName: "Bob B", avatarId: 101)
    private let carol = ReactorPerson(id: "carol", username: "carol", displayName: "Carol C")
    private let dave = ReactorPerson(id: "dave", username: "dave", displayName: "Dave D")
    private let me = ReactorPerson(id: "me", username: "me", displayName: "Me Myself")

    func testSharedSpecExamples() {
        XCTAssertEqual(ReactionSummary.text(authors: [me], selfID: "me", emojiName: "thumbs-up", emoji: "👍"),
                       "You reacted with :thumbs-up:")
        XCTAssertEqual(ReactionSummary.text(authors: [bob, me], selfID: "me", emojiName: "thumbs-up", emoji: "👍"),
                       "You and Bob B reacted with :thumbs-up:")
        XCTAssertEqual(ReactionSummary.text(authors: [alice, bob, carol], selfID: "me", emojiName: "party-popper", emoji: "🎉"),
                       "Alice A, Bob B and Carol C reacted with :party-popper:")
        XCTAssertEqual(ReactionSummary.text(authors: [alice, bob, me, carol, dave], selfID: "me", emojiName: "thumbs-up", emoji: "👍"),
                       "You, Alice A, Bob B and 2 others reacted with :thumbs-up:")
    }

    func testOthersKeepReactionOrderAndOneOtherIsSingular() {
        XCTAssertEqual(ReactionSummary.text(authors: [bob, alice], selfID: nil, emojiName: "thumbs-up", emoji: "👍"),
                       "Bob B and Alice A reacted with :thumbs-up:")
        XCTAssertEqual(ReactionSummary.text(authors: [alice, bob, carol, dave], selfID: "someone-else", emojiName: "thumbs-up", emoji: "👍"),
                       "Alice A, Bob B, Carol C and 1 other reacted with :thumbs-up:")
    }

    func testNamesFallBackToUsernameThenSomeoneAndUnnamedEmojiShowTheGlyph() {
        let usernameOnly = ReactorPerson(id: "u", username: "user_only")
        let blankName = ReactorPerson(id: "b", username: "blank_name", displayName: "  ")
        let anonymous = ReactorPerson(id: "x")
        XCTAssertEqual(blankName.name, "blank_name")
        XCTAssertEqual(ReactionSummary.text(authors: [usernameOnly, anonymous], selfID: nil, emojiName: nil, emoji: "🫠"),
                       "user_only and Someone reacted with 🫠")
        XCTAssertEqual(ReactionSummary.emojiLabel(emojiName: "", emoji: "🫠"), "🫠")
        XCTAssertEqual(ReactionSummary.emojiLabel(emojiName: "thumbs-up", emoji: "👍"), ":thumbs-up:")
    }

    func testSnapshotFallbackBeforeNamesLoad() {
        XCTAssertEqual(ReactionSummary.fallback(authorIDs: ["me"], selfID: "me", emojiName: "thumbs-up", emoji: "👍"),
                       "You reacted with :thumbs-up:")
        XCTAssertEqual(ReactionSummary.fallback(authorIDs: ["alice"], selfID: "me", emojiName: "thumbs-up", emoji: "👍"),
                       "1 person reacted with :thumbs-up:")
        XCTAssertEqual(ReactionSummary.fallback(authorIDs: ["me", "alice", "bob"], selfID: "me", emojiName: "red-heart", emoji: "\u{2764}\u{FE0F}"),
                       "3 people reacted with :red-heart:")
        XCTAssertEqual(ReactionSummary.fallback(authorIDs: ["me"], selfID: nil, emojiName: nil, emoji: "🫠"),
                       "1 person reacted with 🫠")
        XCTAssertEqual(ReactionSummary.text(authors: [], selfID: "me", emojiName: "thumbs-up", emoji: "👍"),
                       "0 people reacted with :thumbs-up:")
    }

    func testCatalogNamesIgnorePresentationSelectors() {
        XCTAssertEqual(EmojiArtwork.name(for: "\u{1F44D}"), "thumbs-up")
        XCTAssertEqual(EmojiArtwork.name(for: "\u{1F602}"), "face-with-tears-of-joy")
        XCTAssertEqual(EmojiArtwork.name(for: "\u{1F389}"), "party-popper")
        XCTAssertEqual(EmojiArtwork.name(for: "\u{1F440}"), "eyes")
        XCTAssertEqual(EmojiArtwork.name(for: "\u{1F525}"), "fire", "CLDR names, not the picker package's longest alias")
        XCTAssertEqual(EmojiArtwork.name(for: "\u{2764}\u{FE0F}"), "red-heart", "stored fully qualified, catalogued without U+FE0F")
        XCTAssertEqual(EmojiArtwork.name(for: "\u{2764}"), "red-heart")
        XCTAssertEqual(EmojiArtwork.name(for: "\u{2764}\u{FE0F}\u{200D}\u{1F525}"), "heart-on-fire")
        XCTAssertNil(EmojiArtwork.name(for: "\u{1F44D}\u{1F3FD}"), "unnamed variants show their glyph")
        XCTAssertNil(EmojiArtwork.name(for: "not an emoji"))
    }

    /// Each emoji bitmap is its sheet's cell, byte for byte, including cells on
    /// a sheet's last row and column.
    func testEmojiImagesAreTheirSheetCells() throws {
        var bySheet: [Int: [EmojiCatalogEntry]] = [:]
        var index = 0
        while let entry = EmojiArtwork.entry(at: index) { bySheet[entry.sheet, default: []].append(entry); index += 1 }
        XCTAssertGreaterThan(bySheet.count, 1)
        for (sheet, entries) in bySheet {
            let url = try XCTUnwrap(EmojiArtwork.resourceURL(name: "sheet-\(sheet)", extension: "webp"))
            let source = try XCTUnwrap(CGImageSourceCreateWithURL(url as CFURL, nil))
            let reference = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, nil))
            let pixels = try XCTUnwrap(reference.dataProvider?.data as Data?)
            let bytesPerPixel = reference.bitsPerPixel / 8, edge = EmojiArtwork.cellEdge
            let corners = [entries.min { ($0.x + $0.y) < ($1.x + $1.y) }, entries.max { ($0.x + $0.y) < ($1.x + $1.y) }]
            for entry in corners.compactMap({ $0 }) {
                let image = try XCTUnwrap(EmojiArtwork.image(for: entry), entry.id)
                XCTAssertEqual([image.width, image.height, image.bitsPerPixel], [edge, edge, reference.bitsPerPixel], entry.id)
                let cell = (0..<edge).reduce(into: Data()) { data, row in
                    let start = (entry.y + row) * reference.bytesPerRow + entry.x * bytesPerPixel
                    data.append(pixels[start..<start + edge * bytesPerPixel])
                }
                XCTAssertEqual(image.dataProvider?.data as Data?, cell, "\(entry.id) on sheet \(sheet)")
            }
        }
    }

    func testReactorListDecodesTheServerShapeAndNullNames() throws {
        let json = """
        {"messageId":"Message00000001","reactionSeq":"12","reactions":[
          {"emoji":"👍","authors":[{"id":"bob","username":"bob","displayName":"Bob B","avatarId":101},
                                  {"id":"alice","username":"alice","displayName":"Alice A","avatarId":100}]},
          {"emoji":"🎉","authors":[{"id":"ghost","username":null,"displayName":null,"avatarId":null}]}
        ]}
        """
        let list = try JSONDecoder().decode(ReactorList.self, from: Data(json.utf8))
        XCTAssertEqual(list.messageId, "Message00000001")
        XCTAssertEqual(list.reactionSeq, "12")
        XCTAssertEqual(list.reactions.map(\.emoji), ["👍", "🎉"])
        XCTAssertEqual(list.reactions[0].authors, [bob, alice], "first person to react comes first")
        XCTAssertEqual(list.reactions[1].authors[0], ReactorPerson(id: "ghost"))
        XCTAssertEqual(list.reactions[1].authors[0].name, "Someone")
        XCTAssertTrue(list.isValid(messageID: "Message00000001"))
        XCTAssertFalse(list.isValid(messageID: "Message00000002"))
    }

    func testReactorListValidationRejectsMalformedLists() {
        let duplicateEmoji = ReactorList(messageId: "m", reactionSeq: "3", reactions: [
            ReactorGroup(emoji: "👍", authors: [alice]), ReactorGroup(emoji: "👍", authors: [bob]),
        ])
        let duplicatePerson = ReactorList(messageId: "m", reactionSeq: "3", reactions: [ReactorGroup(emoji: "👍", authors: [alice, alice])])
        let badSequence = ReactorList(messageId: "m", reactionSeq: "03", reactions: [])
        XCTAssertFalse(duplicateEmoji.isValid(messageID: "m"))
        XCTAssertFalse(duplicatePerson.isValid(messageID: "m"))
        XCTAssertFalse(badSequence.isValid(messageID: "m"))
        XCTAssertTrue(ReactorList(messageId: "m", reactionSeq: "0", reactions: []).isValid(messageID: "m"))
    }

    func testPeopleFollowTheCurrentSnapshot() {
        let list = ReactorList(messageId: "m", reactionSeq: "4", reactions: [
            ReactorGroup(emoji: "👍", authors: [bob, alice]),
            ReactorGroup(emoji: "🎉", authors: [me]),
        ])
        XCTAssertEqual(list.people(for: MessageReaction(emoji: "👍", authorIds: ["alice", "bob"]), viewer: nil), [bob, alice],
                       "reaction order comes from the list")
        XCTAssertEqual(list.people(for: MessageReaction(emoji: "👍", authorIds: ["alice"]), viewer: nil), [alice],
                       "a removed reaction is no longer named")
        XCTAssertEqual(list.people(for: MessageReaction(emoji: "👍", authorIds: ["bob", "alice", "me"]), viewer: ReactorPerson(id: "me")),
                       [bob, alice, me], "the viewer's newer reaction is named from elsewhere in the list")
        let newViewer = ReactorPerson(id: "new", displayName: "New Viewer")
        XCTAssertEqual(list.people(for: MessageReaction(emoji: "🎉", authorIds: ["me", "new"]), viewer: newViewer), [me, newViewer])
        XCTAssertNil(list.people(for: MessageReaction(emoji: "👍", authorIds: ["bob", "carol"]), viewer: ReactorPerson(id: "me")),
                     "anyone else unnamed needs a fresh list")
        XCTAssertNil(list.people(for: MessageReaction(emoji: "🚀", authorIds: ["carol"]), viewer: nil))
        XCTAssertEqual(ReactionSummary.text(authors: [bob, alice, me], selfID: "me", emojiName: "thumbs-up", emoji: "👍"),
                       "You, Bob B and Alice A reacted with :thumbs-up:")
    }

    func testCustomReactionsDecodeTheirPictureAndAMissingOneStillShows() throws {
        let json = Data("""
        [{"emoji":"custom:Parrot000001","authorIds":["alice"],
          "custom":{"id":"Parrot000001","name":"party_parrot","emojiAsset":"Asset0000000000000001","emojiUrl":"https://cdn.caper.chat/e?sig=1"}},
         {"emoji":"custom:Missing00001","authorIds":["bob"]},
         {"emoji":"custom:Broken000001","authorIds":["bob"],"custom":{"id":"","name":1}},
         {"emoji":"👍","authorIds":["me"],"custom":{"id":"x","name":"y","emojiAsset":"z"}}]
        """.utf8)
        let reactions = try JSONDecoder().decode([MessageReaction].self, from: json)
        XCTAssertEqual(reactions.map(\.emoji), ["custom:Parrot000001", "custom:Missing00001", "custom:Broken000001", "👍"])
        let parrot = try XCTUnwrap(reactions[0].custom)
        XCTAssertEqual(parrot.name, "party_parrot")
        XCTAssertEqual(parrot.picture?.asset, "Asset0000000000000001")
        XCTAssertEqual(parrot.key, "custom:Parrot000001")
        XCTAssertNil(reactions[1].custom); XCTAssertNil(reactions[2].custom, "a malformed custom never fails the message")
        XCTAssertNil(reactions[3].custom, "standard emoji ignore it")
        XCTAssertEqual(try JSONDecoder().decode(MessageReaction.self, from: JSONEncoder().encode(reactions[0])), reactions[0],
                       "cached snapshots keep the details")

        XCTAssertEqual(CustomEmojiRules.label("custom:Parrot000001", custom: parrot), ":party_parrot:")
        XCTAssertEqual(CustomEmojiRules.label("custom:Missing00001", custom: nil), ":custom emoji:")
        XCTAssertEqual(CustomEmojiRules.label("🎉", custom: nil), "🎉")
        XCTAssertEqual(ReactionSummary.text(authors: [me, alice], selfID: "me",
                                            emojiName: CustomEmojiRules.summaryName("custom:Parrot000001", custom: parrot), emoji: "custom:Parrot000001"),
                       "You and Alice A reacted with :party_parrot:")
        XCTAssertEqual(ReactionSummary.fallback(authorIDs: ["a", "b"], selfID: nil,
                                                emojiName: CustomEmojiRules.summaryName("custom:Missing00001", custom: nil), emoji: "custom:Missing00001"),
                       "2 people reacted with :custom emoji:")
        XCTAssertTrue(CustomEmojiRules.matches(parrot, term: "party parrot"), "underscores match spaces")
        XCTAssertTrue(CustomEmojiRules.matches(parrot, term: "parrot"))
        XCTAssertFalse(CustomEmojiRules.matches(parrot, term: "cat"))

        let group = try JSONDecoder().decode(ReactorGroup.self, from: Data("""
        {"emoji":"custom:Parrot000001","authors":[{"id":"alice"}],"custom":{"id":"Parrot000001","name":"parrot_v2","emojiAsset":"Asset0000000000000001"}}
        """.utf8))
        XCTAssertEqual(group.custom?.name, "parrot_v2", "the who-reacted list carries the current name")
    }

    func testEmojiCatalogAndSpaceListsSkipMalformedEntries() throws {
        let catalog = try JSONDecoder().decode(EmojiCatalogResponse.self, from: Data("""
        {"spaces":[{"id":"Space0000001","name":"Studio","iconAsset":null,"canCreate":true,
                    "emojis":[{"id":"Parrot000001","name":"party_parrot","emojiAsset":"Asset0000000000000001"},{"id":"bad"}]},
                   {"id":"Space0000002","name":"Old"}]}
        """.utf8))
        XCTAssertEqual(catalog.spaces.map(\.id), ["Space0000001"])
        XCTAssertEqual(catalog.spaces[0].emojis.map(\.name), ["party_parrot"])
        XCTAssertNil(catalog.spaces[0].iconPicture)

        let list = try JSONDecoder().decode(SpaceEmojiList.self, from: Data("""
        {"emojis":[{"id":"Parrot000001","spaceId":"Space0000001","name":"party_parrot","emojiAsset":"Asset0000000000000001",
                    "createdAt":"2026-11-30T12:00:00Z","creator":{"id":"alice","username":"alice","displayName":null}},
                   {"id":"Cat000000001","spaceId":"Space0000001","name":"cat","emojiAsset":"Asset0000000000000002",
                    "createdAt":"2026-11-30T12:00:00Z","creator":{"id":"gone","username":null,"displayName":null}}],
         "canCreate":true,"canManage":false}
        """.utf8))
        XCTAssertEqual(list.emojis.map(\.addedBy), ["Added by alice", "Added by a former member"])
        XCTAssertTrue(list.editable(list.emojis[0], accountID: "alice"), "your own with canCreate")
        XCTAssertFalse(list.editable(list.emojis[1], accountID: "alice"), "someone else's needs canManage")
        XCTAssertTrue(SpaceEmojiList(emojis: list.emojis, canCreate: false, canManage: true).editable(list.emojis[1], accountID: "alice"))
    }
}
