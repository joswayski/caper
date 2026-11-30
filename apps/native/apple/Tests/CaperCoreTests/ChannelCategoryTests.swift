import Foundation
import XCTest
@testable import CaperCore

final class ChannelCategoryTests: XCTestCase {
    private let json = Data(#"""
    {"space":{"id":"Space1234567","name":"Studio","ownerId":"Owner1234567"},"members":[],
     "categories":[{"id":"Work12345678","name":"Work","emoji":"💼"},{"id":"Empty1234567","name":"Empty"}],
     "channels":[
      {"id":"Stand1234567","spaceId":"Space1234567","name":"standup","private":false,"categoryId":"Work12345678"},
      {"id":"General12345","spaceId":"Space1234567","name":"general","private":false},
      {"id":"Gone12345678","spaceId":"Space1234567","name":"gone","private":false,"categoryId":"Deleted12345"},
      {"id":"Unjoined1234","spaceId":"Space1234567","name":"unjoined","private":false,"joined":false,"categoryId":"Work12345678"}]}
    """#.utf8)

    private func names(_ groups: [ChannelGroup]) -> [String] {
        groups.map { "\($0.category?.title ?? "Channels"): \($0.channels.map(\.name).joined(separator: ","))" }
    }

    func testGroupsListUncategorizedFirstThenEachCategoryAndOwnersSeeEmptyOnes() throws {
        let detail = try JSONDecoder().decode(SpaceDetail.self, from: json)
        XCTAssertEqual(detail.categories.map(\.title), ["💼 Work", "Empty"])
        XCTAssertEqual(detail.channels.first?.categoryId, "Work12345678")
        // A channel whose category is gone lists with the uncategorized ones;
        // channels you haven't joined aren't listed at all.
        XCTAssertEqual(names(detail.channelGroups(includeEmpty: false)), ["Channels: general,gone", "💼 Work: standup"])
        XCTAssertEqual(names(detail.channelGroups(includeEmpty: true)), ["Channels: general,gone", "💼 Work: standup", "Empty: "])
        XCTAssertNil(detail.category(of: detail.channels[2]))
        XCTAssertEqual(detail.category(of: detail.channels[0])?.name, "Work")
    }

    func testOlderServersDecodeWithoutCategoriesAndTheStartupCacheKeepsThem() throws {
        let older = try JSONDecoder().decode(SpaceDetail.self, from: Data(#"""
        {"space":{"id":"Space1234567","name":"Studio","ownerId":"Owner1234567"},"members":[],
         "channels":[{"id":"General12345","spaceId":"Space1234567","name":"general","private":false}]}
        """#.utf8))
        XCTAssertEqual(older.categories, [])
        XCTAssertNil(older.channels[0].categoryId)
        XCTAssertEqual(names(older.channelGroups(includeEmpty: true)), ["Channels: general"])

        let detail = try JSONDecoder().decode(SpaceDetail.self, from: json)
        let cached = try JSONDecoder().decode(SpaceDetail.self, from: JSONEncoder().encode(detail))
        XCTAssertEqual(cached.categories, detail.categories)
        XCTAssertEqual(cached.channels.map(\.categoryId), detail.channels.map(\.categoryId))
        // A partial rebuild keeps the categories.
        XCTAssertEqual(detail.with(channels: []).categories, detail.categories)
    }

    func testCategoryNamesAndPickerChoicesMatchWeb() {
        XCTAssertEqual(ChannelCategories.nameError("   "), "Enter a category name.")
        XCTAssertNil(ChannelCategories.nameError(" Projects "))
        XCTAssertNil(ChannelCategories.nameError(String(repeating: "a", count: 50)))
        XCTAssertNotNil(ChannelCategories.nameError(String(repeating: "a", count: 51)))
        let choices = ChannelCategories.choices([ChannelCategory(id: "Work12345678", name: "Work", emoji: "💼"), ChannelCategory(id: "Fun123456789", name: "Fun")])
        XCTAssertEqual(choices.map { $0.title }, ["No category", "💼 Work", "Fun"])
        XCTAssertEqual(choices.map { $0.id }, [nil, "Work12345678", "Fun123456789"])
    }

    func testCollapsedCategoriesPersist() throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "ChannelCategoryTests"))
        defer { defaults.removePersistentDomain(forName: "ChannelCategoryTests") }
        XCTAssertEqual(ChannelCategories.savedCollapsed(defaults), [])
        ChannelCategories.saveCollapsed(["Work12345678", "Fun123456789"], defaults)
        XCTAssertEqual(ChannelCategories.savedCollapsed(defaults), ["Work12345678", "Fun123456789"])
    }
}
