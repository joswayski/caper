import XCTest
@testable import CaperCore

final class SpaceOrderTests: XCTestCase {
    private let tops: [CGFloat] = [9, 59, 109, 159]

    func testMovingPlacesTheItemAtItsTarget() {
        XCTAssertEqual(SpaceOrder.moving(["a", "b", "c", "d"], from: 0, to: 2), ["b", "c", "a", "d"])
        XCTAssertEqual(SpaceOrder.moving(["a", "b", "c", "d"], from: 3, to: 1), ["a", "d", "b", "c"])
        XCTAssertEqual(SpaceOrder.moving(["a", "b"], from: 0, to: 5), ["a", "b"], "out of range leaves the order")
    }

    func testTargetIsTheNearestSlot() {
        XCTAssertEqual(SpaceOrder.target(tops: tops, index: 0, delta: 0), 0)
        XCTAssertEqual(SpaceOrder.target(tops: tops, index: 0, delta: 24), 0)
        XCTAssertEqual(SpaceOrder.target(tops: tops, index: 0, delta: 26), 1)
        XCTAssertEqual(SpaceOrder.target(tops: tops, index: 3, delta: -140), 0)
        XCTAssertEqual(SpaceOrder.target(tops: tops, index: 1, delta: 500), 3, "past the end lands last")
    }

    func testTilesBetweenStepIntoTheGap() {
        // Dragging the first tile down to the third slot lifts the second and third up a slot.
        XCTAssertEqual((0..<4).map { SpaceOrder.shift(tops: tops, index: 0, target: 2, slot: $0) }, [0, -50, -50, 0])
        // Dragging the last tile up to the second slot pushes the second and third down.
        XCTAssertEqual((0..<4).map { SpaceOrder.shift(tops: tops, index: 3, target: 1, slot: $0) }, [0, 50, 50, 0])
    }

    func testFetchedListKeepsTheLocalOrder() {
        let space = { (id: String) in Space(id: id, name: id, ownerId: "o") }
        let fetched = [space("a"), space("b"), space("new"), space("c")]
        XCTAssertEqual(SpaceOrder.keeping(fetched, orderOf: ["c", "gone", "a", "b"]).map(\.id), ["c", "a", "b", "new"])
    }
}
