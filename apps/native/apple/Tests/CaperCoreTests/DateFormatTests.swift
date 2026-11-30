import XCTest
@testable import CaperCore

/// The reader's date format (`caper.dateFormat.v1`): numeric dates follow the
/// chosen order, written dates put the day first only for Day/Month/Year, and
/// names stay in the device language. The time format (`caper.timeFormat.v1`)
/// picks the 12- or 24-hour clock every time is shown in.
final class DateFormatTests: XCTestCase {
    private let us = Locale(identifier: "en_US")
    private let gb = Locale(identifier: "en_GB")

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

    func testTimeFormatStoredValuesRoundTrip() {
        XCTAssertEqual(CaperDates.timeDefaultsKey, "caper.timeFormat.v1")
        XCTAssertEqual(CaperTimeFormat.allCases.map(\.rawValue), ["auto", "12h", "24h"])
        for format in CaperTimeFormat.allCases { XCTAssertEqual(CaperTimeFormat(rawValue: format.rawValue), format) }
        XCTAssertNil(CaperTimeFormat(rawValue: "13h"))
        XCTAssertEqual(CaperTimeFormat.allCases.map(\.title), ["Automatic", "12-hour", "24-hour"])
    }

    func testTimesFollowTheChosenClock() throws {
        let calendar = try calendar()
        let morning = try XCTUnwrap(ChatTimestamp.date("2026-11-30T14:05:00Z")) // 9:05 AM EST
        let afternoon = try XCTUnwrap(ChatTimestamp.date("2026-11-30T18:45:00Z")) // 1:45 PM EST
        func time(_ date: Date, _ format: CaperTimeFormat, _ locale: Locale) -> String {
            plain(CaperDates.time(date, format: format, locale: locale, calendar: calendar))
        }
        func compact(_ date: Date, _ format: CaperTimeFormat) -> String {
            plain(CaperDates.compactTime(date, format: format, locale: us, calendar: calendar))
        }
        XCTAssertEqual(time(morning, .h12, us), "9:05 AM")
        XCTAssertEqual(time(afternoon, .h12, us), "1:45 PM")
        XCTAssertEqual(time(morning, .h24, us), "09:05")
        XCTAssertEqual(time(afternoon, .h24, us), "13:45")
        // A 24-hour locale choosing 12-hour keeps its own day period markers.
        XCTAssertEqual(time(afternoon, .h12, gb).lowercased(), "1:45 pm")
        XCTAssertEqual(time(morning, .h24, gb), "09:05")
        // Automatic is the locale's own clock.
        XCTAssertEqual(time(afternoon, .auto, us), "1:45 PM")
        XCTAssertEqual(time(afternoon, .auto, gb), "13:45")
        // The narrow gutter drops AM/PM.
        XCTAssertEqual(compact(afternoon, .h12), "1:45")
        XCTAssertEqual(compact(morning, .h12), "9:05")
        XCTAssertEqual(compact(afternoon, .h24), "13:45")
        XCTAssertEqual(compact(morning, .h24), "09:05")
        // Settings shows 1:45 PM in each choice.
        XCTAssertEqual(plain(CaperTimeFormat.h12.example(morning, locale: us, timeZone: calendar.timeZone)), "1:45 PM")
        XCTAssertEqual(CaperTimeFormat.h24.example(morning, locale: us, timeZone: calendar.timeZone), "13:45")
        XCTAssertEqual(CaperTimeFormat.auto.example(morning, locale: gb, timeZone: calendar.timeZone), "13:45")
    }

    func testAutomaticTimeFormatResolvesToTheLocalesClock() {
        XCTAssertEqual(CaperTimeFormat.automaticClock(locale: us), .h12)
        XCTAssertEqual(CaperTimeFormat.automaticClock(locale: gb), .h24)
        XCTAssertEqual(CaperTimeFormat.auto.resolved(locale: gb), .h24)
        XCTAssertEqual(CaperTimeFormat.h12.resolved(locale: gb), .h12)
        XCTAssertEqual(CaperTimeFormat.automaticUsing(locale: us), "Using 12-hour")
        XCTAssertEqual(CaperTimeFormat.automaticUsing(locale: gb), "Using 24-hour")
        // Time pickers get a locale with the chosen hour cycle.
        XCTAssertEqual(CaperDates.clockLocale(.h24, locale: us).hourCycle, .zeroToTwentyThree)
        XCTAssertEqual(CaperDates.clockLocale(.h12, locale: gb).hourCycle, .oneToTwelve)
        XCTAssertEqual(CaperDates.clockLocale(.auto, locale: us), us)
    }

    /// Headers, pins and mute labels use the chosen clock; the date order is unaffected.
    func testMessageTimesUseTheChosenClock() throws {
        let calendar = try calendar()
        let now = try XCTUnwrap(ChatTimestamp.date("2026-11-30T15:00:00Z"))
        func time(_ value: String, _ format: CaperDateFormat, _ clock: CaperTimeFormat, includingDate: Bool = false) -> String {
            plain(NativePresentation.time(value, includingDate: includingDate, now: now, calendar: calendar, locale: us,
                                          format: format, timeFormat: clock))
        }
        let older = "2026-11-28T17:05:00Z" // 12:05 PM EST, Nov 28
        XCTAssertEqual(time("2026-11-30T14:05:00Z", .auto, .h24), "09:05")
        XCTAssertEqual(time("2026-11-29T23:43:00Z", .auto, .h24), "Yesterday at 18:43")
        XCTAssertEqual(time(older, .auto, .h24), "11/28/26, 12:05")
        XCTAssertEqual(time(older, .dmy, .h24), "28/11/26, 12:05")
        XCTAssertEqual(time(older, .dmy, .h12), "28/11/26, 12:05 PM")
        XCTAssertEqual(time(older, .auto, .h24, includingDate: true), "Nov 28, 2026, 12:05")
        XCTAssertEqual(time(older, .dmy, .h24, includingDate: true), "28 Nov 2026, 12:05")
        let five = try XCTUnwrap(ChatTimestamp.date("2026-11-30T22:00:00Z")) // 5:00 PM EST
        let mute = MuteUntil.date(five)
        XCTAssertEqual(plain(NotificationLabels.mutedStatus(mute, now: now, calendar: calendar, locale: us, timeFormat: .h24)),
                       "Muted until 17:00")
        XCTAssertEqual(plain(DoNotDisturbLabels.endLabel(mute, now: now, calendar: calendar, locale: gb, timeFormat: .h12)).lowercased(),
                       "until 5:00 pm")
    }
}
