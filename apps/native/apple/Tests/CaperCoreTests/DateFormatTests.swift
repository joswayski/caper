import XCTest
@testable import CaperCore

/// The reader's date format (`caper.dateFormat.v1`): numeric dates follow the
/// chosen order, written dates put the day first only for Day/Month/Year, and
/// names stay in the device language.
final class DateFormatTests: XCTestCase {
    private let us = Locale(identifier: "en_US")

    private func calendar(_ zone: String = "America/New_York") throws -> Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try XCTUnwrap(TimeZone(identifier: zone))
        return calendar
    }

    /// Newer ICU puts a narrow no-break space before AM/PM.
    private func plain(_ text: String) -> String {
        text.replacingOccurrences(of: "\u{202F}", with: " ").replacingOccurrences(of: "\u{00A0}", with: " ")
    }

    func testNumericDatesFollowTheChosenOrder() throws {
        let calendar = try calendar()
        let monday = try XCTUnwrap(ChatTimestamp.date("2026-11-30T15:00:00Z")) // 10:00 AM EST
        let march = try XCTUnwrap(ChatTimestamp.date("2026-03-05T15:00:00Z"))
        func numeric(_ date: Date, _ format: CaperDateFormat) -> String {
            CaperDates.numericDate(date, format: format, locale: us, timeZone: calendar.timeZone)
        }
        XCTAssertEqual(numeric(monday, .auto), "11/30/26")
        XCTAssertEqual(numeric(monday, .mdy), "11/30/26")
        XCTAssertEqual(numeric(monday, .dmy), "30/11/26")
        XCTAssertEqual(numeric(monday, .ymd), "2026-11-30")
        XCTAssertEqual(numeric(march, .mdy), "3/5/26")
        XCTAssertEqual(numeric(march, .dmy), "5/3/26")
        XCTAssertEqual(numeric(march, .ymd), "2026-03-05")
        // Settings shows each choice with today in it.
        XCTAssertEqual(CaperDateFormat.dmy.example(monday, locale: us, timeZone: calendar.timeZone), "31/12/26")
        XCTAssertEqual(CaperDateFormat.auto.example(monday, locale: us, timeZone: calendar.timeZone), "12/31/26")
        XCTAssertEqual(CaperDateFormat.automaticOrder(locale: us), .mdy)
        XCTAssertEqual(CaperDateFormat.automaticOrder(locale: Locale(identifier: "en_GB")), .dmy)
        XCTAssertEqual(CaperDateFormat.automaticOrder(locale: Locale(identifier: "ja_JP")), .ymd)
    }

    /// Headers keep "today" and "Yesterday at" times; older ones use the chosen order.
    func testMessageHeadersUseTheChosenOrderAfterYesterday() throws {
        let calendar = try calendar()
        let now = try XCTUnwrap(ChatTimestamp.date("2026-11-30T15:00:00Z"))
        func time(_ value: String, _ format: CaperDateFormat, includingDate: Bool = false) -> String {
            plain(NativePresentation.time(value, includingDate: includingDate, now: now, calendar: calendar, locale: us, format: format))
        }
        let older = "2026-11-28T17:05:00Z" // 12:05 PM EST, Nov 28
        XCTAssertEqual(time(older, .auto), "11/28/26, 12:05 PM")
        XCTAssertEqual(time(older, .mdy), "11/28/26, 12:05 PM")
        XCTAssertEqual(time(older, .dmy), "28/11/26, 12:05 PM")
        XCTAssertEqual(time(older, .ymd), "2026-11-28, 12:05 PM")
        XCTAssertEqual(time("2026-11-30T14:16:00Z", .dmy), "9:16 AM")
        XCTAssertEqual(time("2026-11-29T23:43:00Z", .ymd), "Yesterday at 6:43 PM")
        // Pins always say the date, written.
        XCTAssertEqual(time(older, .dmy, includingDate: true), "28 Nov 2026, 12:05 PM")
        XCTAssertEqual(time(older, .mdy, includingDate: true), "Nov 28, 2026, 12:05 PM")
    }

    func testWrittenDatesPutTheDayFirstOnlyForDayMonthYear() throws {
        let calendar = try calendar()
        let monday = try XCTUnwrap(ChatTimestamp.date("2026-11-30T15:00:00Z"))
        func written(_ style: CaperDates.Written, _ format: CaperDateFormat, locale: Locale? = nil) -> String {
            CaperDates.written(monday, style, format: format, locale: locale ?? us, calendar: calendar)
        }
        XCTAssertEqual(written(.full, .auto), "Monday, November 30, 2026")
        XCTAssertEqual(written(.full, .dmy), "Monday, 30 November 2026")
        XCTAssertEqual(written(.full, .mdy), "Monday, November 30, 2026")
        XCTAssertEqual(written(.full, .ymd), "Monday, November 30, 2026")
        XCTAssertEqual(written(.long, .dmy), "30 November 2026")
        XCTAssertEqual(written(.abbreviated, .auto), "Nov 30, 2026")
        XCTAssertEqual(written(.abbreviated, .dmy), "30 Nov 2026")
        XCTAssertEqual(written(.abbreviated, .ymd), "Nov 30, 2026")
        XCTAssertEqual(written(.yearMonthDay, .dmy), "30 Nov 2026")
        XCTAssertEqual(written(.monthDay, .dmy), "30 Nov")
        XCTAssertEqual(written(.monthDay, .mdy), "Nov 30")
        // A day-first locale choosing month first, and names in the device language.
        XCTAssertEqual(written(.abbreviated, .mdy, locale: Locale(identifier: "en_GB")), "Nov 30, 2026")
        XCTAssertEqual(written(.full, .mdy, locale: Locale(identifier: "de_DE")), "Montag, November 30, 2026")
        // The divider's full date takes the format too.
        XCTAssertEqual(ChatDateDivider.fullDateLabel("2026-11-30T15:00:00Z", locale: us, timeZone: calendar.timeZone, format: .dmy),
                       "Monday, 30 November 2026")
    }

    func testDayOrderIgnoresQuotedLiterals() {
        XCTAssertEqual(CaperDates.dayPrecedesMonth("d 'de' MMMM 'de' y"), true)
        XCTAssertEqual(CaperDates.dayPrecedesMonth("EEEE, MMMM d, y"), false)
        XCTAssertEqual(CaperDates.dayPrecedesMonth("'day' LLL d"), false)
        XCTAssertNil(CaperDates.dayPrecedesMonth("y"))
    }
}
