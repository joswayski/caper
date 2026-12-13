import XCTest
@testable import CaperCore

/// Quick switcher matching and conversation stepping: every case in
/// shared/shortcuts/switcher-cases.json, which every client runs.
final class KeyboardNavigationTests: XCTestCase {
    private struct Cases: Decodable {
        struct Match: Decodable { let query: String; let text: String; let score: Int? }
        struct Item: Decodable { let name: String; let alternates: [String]; let unread: Bool }
        struct Rank: Decodable { let note: String; let query: String; let items: [Item]; let order: [Int] }
        struct Adjacent: Decodable { let unread: [Bool]; let current: Int?; let forward: Bool; let unreadOnly: Bool; let result: Int? }
        let match: [Match]
        let rank: [Rank]
        let adjacent: [Adjacent]
    }

    private func cases() throws -> Cases {
        var root = URL(fileURLWithPath: #filePath)
        for _ in 0..<6 { root.deleteLastPathComponent() }
        let url = root.appendingPathComponent("shared/shortcuts/switcher-cases.json")
        return try JSONDecoder().decode(Cases.self, from: Data(contentsOf: url))
    }

    func testMatchingFollowsTheSharedCases() throws {
        let cases = try cases()
        for item in cases.match {
            XCTAssertEqual(KeyboardNavigation.score(item.query, item.text), item.score, "\(item.query) ~ \(item.text)")
        }
        for item in cases.rank {
            let ranked = KeyboardNavigation.rank(item.items.map { ([$0.name] + $0.alternates, $0.unread) }, query: item.query)
            XCTAssertEqual(ranked, item.order, item.note)
        }
    }

    func testSteppingFollowsTheSharedCases() throws {
        for item in try cases().adjacent {
            XCTAssertEqual(KeyboardNavigation.adjacent(unread: item.unread, current: item.current, forward: item.forward,
                                                       unreadOnly: item.unreadOnly), item.result, "\(item)")
        }
    }

    func testInterfaceZoomStepsAndWheelAccumulation() {
        var factor = 1.0
        var seen: [Int] = []
        for step in [1, 1, -1, 0, -1] {
            factor = InterfaceZoom.stepped(factor, steps: step)
            seen.append(Int((factor * 100).rounded()))
        }
        XCTAssertEqual(seen, [110, 120, 110, 100, 90])
        XCTAssertEqual(InterfaceZoom.stepped(0.2, steps: -1), 0.2)
        XCTAssertEqual(InterfaceZoom.stepped(5.0, steps: 1), 5.0)
        XCTAssertEqual(InterfaceZoom.valid(.nan), 1.0)
        XCTAssertEqual(InterfaceZoom.valid(9.0), 5.0)

        var accum = 0.0
        XCTAssertEqual(InterfaceZoom.wheelSteps(accum: &accum, notches: 1.0), 1)
        XCTAssertEqual(accum, 0.0)
        XCTAssertEqual(InterfaceZoom.wheelSteps(accum: &accum, notches: -1.0), -1)
        XCTAssertEqual(InterfaceZoom.wheelSteps(accum: &accum, notches: 0.25), 0)
        XCTAssertEqual(InterfaceZoom.wheelSteps(accum: &accum, notches: 0.25), 0)
        XCTAssertEqual(InterfaceZoom.wheelSteps(accum: &accum, notches: 0.25), 0)
        XCTAssertEqual(InterfaceZoom.wheelSteps(accum: &accum, notches: 0.25), 1)
        XCTAssertEqual(accum, 0.0)
        // Reversing mid-notch discards the leftover opposite fraction.
        XCTAssertEqual(InterfaceZoom.wheelSteps(accum: &accum, notches: 0.5), 0)
        XCTAssertEqual(InterfaceZoom.wheelSteps(accum: &accum, notches: -0.5), 0)
        XCTAssertEqual(InterfaceZoom.wheelSteps(accum: &accum, notches: -0.5), -1)
        XCTAssertEqual(InterfaceZoom.wheelSteps(accum: &accum, notches: .nan), 0)
    }
}
