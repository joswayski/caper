@testable import CaperCore
import XCTest

final class UnreadBannerTests: XCTestCase {
    private let snapshot = UnreadChannel(id: "Aaaaaaaaaaaa", lastSeq: "43", readSeq: "40", unreadCount: 3)

    func testShowsOnlyOnceTheDividerIsAboveTheViewportCountingFromIt() {
        XCTAssertNil(UnreadBanner.make(dividerID: "m7", dividerIndex: 7, rows: 10, above: false, snapshot: snapshot,
                                       hasMore: true, loadingOlder: false, dismissed: nil))
        let shown = UnreadBanner.make(dividerID: "m7", dividerIndex: 7, rows: 10, above: true, snapshot: snapshot,
                                      hasMore: true, loadingOlder: false, dismissed: nil)
        XCTAssertEqual(shown?.target, 7)
        XCTAssertEqual(shown?.text, "3 unread messages")
        XCTAssertEqual(shown?.button, "Jump to unread")
        XCTAssertEqual(UnreadBanner.make(dividerID: "m9", dividerIndex: 9, rows: 10, above: true, snapshot: snapshot,
                                         hasMore: true, loadingOlder: false, dismissed: nil)?.text, "1 unread message")
    }

    func testLoadsOlderHistoryWhileTheDividerIsNotLoaded() {
        var many = snapshot
        many.unreadCount = 120
        let older = UnreadBanner.make(dividerID: nil, dividerIndex: nil, rows: 10, above: false, snapshot: many,
                                      hasMore: true, loadingOlder: false, dismissed: nil)
        XCTAssertEqual(older?.key, "older:40")
        XCTAssertEqual(older?.text, "120 unread messages")
        XCTAssertEqual(older?.button, "Load unread")
        let loading = UnreadBanner.make(dividerID: nil, dividerIndex: nil, rows: 10, above: false, snapshot: snapshot,
                                        hasMore: true, loadingOlder: true, dismissed: nil)
        XCTAssertEqual(loading?.button, "Loading…")
        XCTAssertEqual(loading?.enabled, false)
        XCTAssertNil(UnreadBanner.make(dividerID: nil, dividerIndex: nil, rows: 10, above: false, snapshot: snapshot,
                                       hasMore: false, loadingOlder: false, dismissed: nil), "everything is loaded")
        XCTAssertNil(UnreadBanner.make(dividerID: nil, dividerIndex: nil, rows: 10, above: false, snapshot: nil,
                                       hasMore: true, loadingOlder: false, dismissed: nil), "nothing unread")
    }

    func testDismissingHidesItUntilADifferentDivider() {
        XCTAssertNil(UnreadBanner.make(dividerID: "m7", dividerIndex: 7, rows: 10, above: true, snapshot: snapshot,
                                       hasMore: true, loadingOlder: false, dismissed: "m7"))
        XCTAssertNotNil(UnreadBanner.make(dividerID: "m8", dividerIndex: 8, rows: 10, above: true, snapshot: snapshot,
                                          hasMore: true, loadingOlder: false, dismissed: "m7"))
        XCTAssertNotNil(UnreadBanner.make(dividerID: "m7", dividerIndex: 7, rows: 10, above: true, snapshot: snapshot,
                                          hasMore: true, loadingOlder: false, dismissed: "older:40"))
    }
}
