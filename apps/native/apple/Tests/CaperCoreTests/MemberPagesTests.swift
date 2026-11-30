import XCTest
@testable import CaperCore

@MainActor
final class MemberPagesTests: XCTestCase {
    private func member(_ number: Int, name: String? = nil) -> Member {
        Member(id: "member-\(number)", username: "user\(number)", displayName: name ?? "Person \(number)", owner: number == 0)
    }

    private func page(_ numbers: ClosedRange<Int>, next: String?) -> MemberPage {
        MemberPage(members: numbers.map { member($0) }, next: next, memberCount: 800)
    }

    func testDecodesMemberCountAndMemberPage() throws {
        let detail = try JSONDecoder().decode(SpaceDetail.self, from: Data(#"{"space":{"id":"Space1234567","name":"Big","ownerId":"Owner1234567"},"channels":[],"members":[{"id":"member-0","username":"user0","displayName":"Person 0","owner":true}],"memberCount":800}"#.utf8))
        XCTAssertEqual(detail.memberCount, 800)
        XCTAssertTrue(detail.membersPaged)
        XCTAssertEqual(detail.with(members: []).memberCount, 800, "a partial rebuild keeps the count")

        let old = try JSONDecoder().decode(SpaceDetail.self, from: Data(#"{"space":{"id":"Space1234567","name":"Small","ownerId":"Owner1234567"},"channels":[],"members":[{"id":"member-0","username":"user0","displayName":"Person 0","owner":true}]}"#.utf8))
        XCTAssertNil(old.memberCount)
        XCTAssertFalse(old.membersPaged, "old servers send the whole roster")
        let small = try JSONDecoder().decode(SpaceDetail.self, from: Data(#"{"space":{"id":"Space1234567","name":"Small","ownerId":"Owner1234567"},"channels":[],"members":[{"id":"member-0","username":"user0","displayName":"Person 0","owner":true}],"memberCount":1}"#.utf8))
        XCTAssertFalse(small.membersPaged)
        let demo = try JSONDecoder().decode(SpaceDetail.self, from: Data(#"{"space":{"id":"Space1234567","name":"General","ownerId":"Owner1234567","demo":true},"channels":[],"members":[],"memberCount":5}"#.utf8))
        XCTAssertFalse(demo.membersPaged)

        let next = try JSONDecoder().decode(MemberPage.self, from: Data(#"{"members":[{"id":"member-1","username":"user1","displayName":"Person 1","owner":false}],"next":"user1","memberCount":800}"#.utf8))
        XCTAssertEqual(next.members.map(\.id), ["member-1"])
        XCTAssertEqual(next.next, "user1")
        XCTAssertEqual(next.memberCount, 800)
        let last = try JSONDecoder().decode(MemberPage.self, from: Data(#"{"members":[],"next":null}"#.utf8))
        XCTAssertNil(last.next)
        XCTAssertNil(last.memberCount)
    }

    func testSmallSpacesFilterLocallyAsBefore() {
        let members = (0..<3).map { member($0) }
        XCTAssertEqual(MemberPages.shown(members: members, pages: nil, query: "")?.count, 3)
        XCTAssertEqual(MemberPages.shown(members: members, pages: nil, query: " PERSON 1 ")?.map(\.username), ["user1"])
        XCTAssertEqual(MemberPages.shown(members: members, pages: nil, query: "user2")?.map(\.username), ["user2"])
        XCTAssertEqual(MemberPages.shown(members: members, pages: nil, query: "missing")?.isEmpty, true)
    }

    func testPagesAppendWithoutRepeatsAndFollowTheCursor() {
        let first = (0..<200).map { member($0) }
        let firstPage = Set(first.map(\.id))
        var pages = MemberPages(spaceID: "space-a", next: first.last?.username)
        XCTAssertEqual(pages.next, "user199")
        XCTAssertEqual(MemberPages.shown(members: first, pages: pages, query: "")?.count, 200)
        pages.loading = true
        // A page overlapping the first page and itself adds only new members.
        pages = pages.appended(page(190...310, next: "user310"), firstPage: firstPage)
        XCTAssertFalse(pages.loading)
        XCTAssertEqual(pages.next, "user310")
        XCTAssertEqual(pages.extra.map(\.id), (200...310).map { "member-\($0)" })
        pages = pages.appended(page(300...320, next: nil), firstPage: firstPage)
        XCTAssertNil(pages.next)
        XCTAssertEqual(pages.extra.count, 121)
        let shown = MemberPages.shown(members: first, pages: pages, query: "") ?? []
        XCTAssertEqual(shown.count, 321)
        XCTAssertEqual(Set(shown.map(\.id)).count, 321)
    }

    func testSearchWaitsForTheServerAndMatchesItsKey() {
        let first = (0..<200).map { member($0) }
        var pages = MemberPages(spaceID: "space-a", next: "user199")
        XCTAssertEqual(MemberPages.searchKey("  ZeD "), "zed")
        XCTAssertNil(MemberPages.shown(members: first, pages: pages, query: "zed"), "Searching… until the server answers")
        pages.query = MemberPages.searchKey(" ZED")
        XCTAssertNil(MemberPages.shown(members: first, pages: pages, query: "zed"))
        pages.found = [member(700, name: "Zed")]
        XCTAssertEqual(MemberPages.shown(members: first, pages: pages, query: " Zed ")?.map(\.displayName), ["Zed"])
        XCTAssertNil(MemberPages.shown(members: first, pages: pages, query: "zedd"), "a newer query waits again")
        XCTAssertEqual(MemberPages.shown(members: first, pages: pages, query: "   ")?.count, 200, "a blank query lists everything loaded")
        pages.found = []
        XCTAssertEqual(MemberPages.shown(members: first, pages: pages, query: "zed")?.isEmpty, true, "a failed search shows an empty list")
    }

    func testWatchesAtMostFourHundredExtraMembersInChunksOfOneHundred() {
        let first = (0..<200).map { member($0) }
        let firstPage = Set(first.map(\.id))
        let pages = MemberPages(spaceID: "space-a", next: "user199").appended(page(150...799, next: nil), firstPage: firstPage)
        let watched = pages.watched(firstPage: firstPage)
        XCTAssertEqual(watched.count, MemberPages.extraWatched)
        XCTAssertEqual(watched.first, "member-200")
        XCTAssertEqual(watched.last, "member-599")
        XCTAssertTrue(watched.allSatisfy { !firstPage.contains($0) })
        let chunks = MemberPages.chunks(watched)
        XCTAssertEqual(chunks.count, 4)
        XCTAssertTrue(chunks.allSatisfy { $0.count == MemberPages.chunk })
        XCTAssertEqual(chunks.flatMap { $0 }, watched)
        XCTAssertEqual(MemberPages.chunks(Array(watched.prefix(150))).map(\.count), [100, 50])
        XCTAssertTrue(MemberPages.chunks([]).isEmpty)

        // Appending keeps earlier ids first, so earlier subscriptions stay.
        let fewer = MemberPages(spaceID: "space-a", next: "user199").appended(page(200...210, next: "user210"), firstPage: firstPage)
        let more = fewer.appended(page(211...230, next: "user230"), firstPage: firstPage)
        XCTAssertEqual(Array(more.watched(firstPage: firstPage).prefix(11)), fewer.watched(firstPage: firstPage))

        // An answered search watches its results outside the first page.
        var searching = pages
        searching.query = "person"
        XCTAssertEqual(searching.watched(firstPage: firstPage).count, 400, "the loaded pages until the server answers")
        searching.found = [member(5), member(900), member(900), member(901)]
        XCTAssertEqual(searching.watched(firstPage: firstPage), ["member-900", "member-901"])
    }

    func testPresenceModelPagesOnlyLargeSpaces() async {
        let presence = PresenceModel(api: APIClient(baseURL: URL(string: "https://caper.invalid")!))
        let first = (0..<200).map { member($0) }
        await presence.watch(spaceID: "space-a", members: first)
        XCTAssertFalse(presence.paged)
        XCTAssertFalse(presence.canLoadMore)
        presence.query = "zzz"
        XCTAssertFalse(presence.searching, "small spaces filter locally")
        XCTAssertTrue(presence.visibleMembers.isEmpty)
        presence.query = ""

        await presence.watch(spaceID: "space-b", members: first, memberCount: 800)
        XCTAssertTrue(presence.paged)
        XCTAssertTrue(presence.canLoadMore)
        XCTAssertFalse(presence.loadingMore)
        XCTAssertFalse(presence.isUnwatched(first[0]))
        XCTAssertTrue(presence.isUnwatched(member(900)), "a member past the watched ones")
        presence.query = " Zed "
        XCTAssertTrue(presence.searching)
        XCTAssertFalse(presence.canLoadMore, "Show more members hides while searching")
        XCTAssertTrue(presence.visibleMembers.isEmpty)
        presence.query = ""
        XCTAssertFalse(presence.searching)
        XCTAssertEqual(presence.visibleMembers.count, 200)

        // The same space after a removal fits on one page again: as before.
        await presence.watch(spaceID: "space-b", members: first, memberCount: 200)
        XCTAssertFalse(presence.paged)
        XCTAssertFalse(presence.isUnwatched(member(900)))
        await presence.stop()
        XCTAssertFalse(presence.paged)
    }
}
