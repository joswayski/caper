import Foundation
import Observation

/// The reader's date order, a per-device preference (`caper.dateFormat.v1`)
/// every client shares. `auto` follows the system locale.
public enum CaperDateFormat: String, CaseIterable, Identifiable, Sendable {
    case auto, mdy, dmy, ymd

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .auto: return "Automatic"
        case .mdy: return "Month/Day/Year"
        case .dmy: return "Day/Month/Year"
        case .ymd: return "Year-Month-Day"
        }
    }

    /// December 31 of `date`'s year in this choice's numeric form, for the
    /// settings rows, so day and month can't be mistaken for each other: the
    /// system's short date for Automatic, else "12/31/26", "31/12/26" or "2026-12-31".
    public func example(_ date: Date = Date(), locale: Locale = .current, timeZone: TimeZone = .current) -> String {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        let year = calendar.component(.year, from: date)
        let sample = calendar.date(from: DateComponents(year: year, month: 12, day: 31, hour: 12)) ?? date
        return CaperDates.numericDate(sample, format: self, locale: locale, timeZone: timeZone)
    }

    /// The order Automatic resolves to: where the locale's short date puts its
    /// year, month and day.
    public static func automaticOrder(locale: Locale = .current) -> CaperDateFormat {
        let formatter = DateFormatter()
        formatter.locale = locale
        formatter.dateStyle = .short
        formatter.timeStyle = .none
        let pattern = Array(formatter.dateFormat ?? "")
        let at = { (letters: Set<Character>) in pattern.firstIndex(where: letters.contains) ?? Int.max }
        let year = at(["y", "u"]), month = at(["M", "L"]), day = at(["d"])
        if year < month { return .ymd }
        return day < month ? .dmy : .mdy
    }

    /// Where Automatic gets its order, shown under it in Settings.
    public static let automaticNote = "Follows your device’s Language & Region settings."

    /// What Automatic uses, shown under it in Settings: "Using Day/Month/Year".
    public static func automaticUsing(locale: Locale = .current) -> String {
        "Using \(automaticOrder(locale: locale).title)"
    }

    /// A settings row's detail: the sample date in this choice, plus which
    /// order Automatic uses and where it gets it.
    public func settingsDetail(_ date: Date = Date()) -> String {
        self == .auto ? "\(Self.automaticUsing())\n\(example(date))\n\(Self.automaticNote)" : example(date)
    }

    /// Whether Settings lists this choice: not the order Automatic already
    /// uses, unless it is the saved choice.
    public func isListed(selected: CaperDateFormat, locale: Locale = .current) -> Bool {
        self == selected || self != Self.automaticOrder(locale: locale)
    }
}

/// The reader's clock, a per-device preference (`caper.timeFormat.v1`) every
/// client shares. `auto` follows the system's 12/24-hour setting.
public enum CaperTimeFormat: String, CaseIterable, Identifiable, Sendable {
    case auto
    case h12 = "12h"
    case h24 = "24h"

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .auto: return "Automatic"
        case .h12: return "12-hour"
        case .h24: return "24-hour"
        }
    }

    /// 12-hour or 24-hour: Automatic resolves to the system's clock.
    public func resolved(locale: Locale = .current) -> CaperTimeFormat {
        self == .auto ? Self.automaticClock(locale: locale) : self
    }

    /// The clock Automatic resolves to: 12-hour when the locale's preferred
    /// hour ("j") comes with a day period (AM/PM) or a 1–12 hour.
    public static func automaticClock(locale: Locale = .current) -> CaperTimeFormat {
        let pattern = DateFormatter.dateFormat(fromTemplate: "j", options: 0, locale: locale) ?? ""
        var quoted = false
        for character in pattern {
            if character == "'" { quoted.toggle(); continue }
            if !quoted, character == "a" || character == "h" || character == "K" { return .h12 }
        }
        return .h24
    }

    /// 1:45 PM on `date`'s day in this choice, for the settings rows:
    /// "1:45 PM" or "13:45", the system's short time for Automatic.
    public func example(_ date: Date = Date(), locale: Locale = .current, timeZone: TimeZone = .current) -> String {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        let sample = calendar.date(bySettingHour: 13, minute: 45, second: 0, of: date) ?? date
        return CaperDates.time(sample, format: self, locale: locale, calendar: calendar)
    }

    /// Where Automatic gets its clock, shown under it in Settings.
    public static let automaticNote = CaperDateFormat.automaticNote

    /// What Automatic uses, shown under it in Settings: "Using 24-hour".
    public static func automaticUsing(locale: Locale = .current) -> String {
        "Using \(automaticClock(locale: locale).title)"
    }

    /// A settings row's detail: the sample time in this choice, plus which
    /// clock Automatic uses and where it gets it.
    public func settingsDetail(_ date: Date = Date()) -> String {
        self == .auto ? "\(Self.automaticUsing())\n\(example(date))\n\(Self.automaticNote)" : example(date)
    }

    /// Whether Settings lists this choice: not the clock Automatic already
    /// uses, unless it is the saved choice.
    public func isListed(selected: CaperTimeFormat, locale: Locale = .current) -> Bool {
        self == selected || self != Self.automaticClock(locale: locale)
    }

    /// Settings' description of the choice.
    public static let settingsNote = "Choose how times appear across Caper on this device."
}

/// Every user-visible date and time goes through here, so the reader's date
/// order and clock apply everywhere. Month and weekday names stay in the device
/// language; times use the chosen 12/24-hour clock (the system's under
/// Automatic). ISO parsing and internal stamps don't use it.
public enum CaperDates {
    public static let defaultsKey = "caper.dateFormat.v1"
    public static let timeDefaultsKey = "caper.timeFormat.v1"

    /// The saved choice, readable from any thread. Views that should redraw
    /// when it changes read `CaperDateFormatStore.shared.format` instead.
    public static var current: CaperDateFormat { preference.get() }
    static func setCurrent(_ format: CaperDateFormat) { preference.set(format) }

    /// The saved clock, readable from any thread. Views that should redraw
    /// when it changes read `CaperDateFormatStore.shared.timeFormat` instead.
    public static var timeFormat: CaperTimeFormat { timePreference.get() }
    static func setTimeFormat(_ format: CaperTimeFormat) { timePreference.set(format) }

    /// A clock time: "1:45 PM" (12-hour) or "13:45" (24-hour), with the
    /// locale's AM/PM markers; Automatic is the system's short time in its
    /// own 12/24-hour clock.
    public static func time(_ date: Date, format: CaperTimeFormat = timeFormat,
                            locale: Locale = .current, calendar: Calendar = .current) -> String {
        switch format {
        case .auto:
            return formatters.string(date, key: "time|\(locale.identifier)|\(calendar.identifier)|\(calendar.timeZone.identifier)") {
                let formatter = DateFormatter()
                formatter.locale = locale
                formatter.calendar = calendar
                formatter.timeZone = calendar.timeZone
                formatter.dateStyle = .none
                formatter.timeStyle = .short
                return formatter
            }
        case .h12: return patterned(date, "h:mm a", locale: clockLocale(.h12, locale: locale), timeZone: calendar.timeZone)
        case .h24: return patterned(date, "HH:mm", locale: clockLocale(.h24, locale: locale), timeZone: calendar.timeZone)
        }
    }

    /// A narrow gutter's time without AM/PM: "1:45" (12-hour) or "13:45" (24-hour).
    public static func compactTime(_ date: Date, format: CaperTimeFormat = timeFormat,
                                   locale: Locale = .current, calendar: Calendar = .current) -> String {
        switch format {
        case .auto:
            return formatters.string(date, key: "compact|\(locale.identifier)|\(calendar.identifier)|\(calendar.timeZone.identifier)") {
                let clock = CaperTimeFormat.automaticClock(locale: locale)
                let formatter = DateFormatter()
                formatter.locale = clockLocale(clock, locale: locale)
                formatter.calendar = calendar
                formatter.timeZone = calendar.timeZone
                formatter.dateFormat = clock == .h12 ? "h:mm" : "HH:mm"
                return formatter
            }
        case .h12: return patterned(date, "h:mm", locale: clockLocale(.h12, locale: locale), timeZone: calendar.timeZone)
        case .h24: return patterned(date, "HH:mm", locale: clockLocale(.h24, locale: locale), timeZone: calendar.timeZone)
        }
    }

    private static let clockLocaleLock = NSLock()
    nonisolated(unsafe) private static var clockLocaleCache: [String: Locale] = [:]

    /// The locale a time picker, or an explicit clock pattern, uses: the
    /// device's own under Automatic, else one forcing the chosen 12- or
    /// 24-hour cycle while keeping the language and region, so a system
    /// 12/24-hour override can't rewrite "h:mm a" or "HH:mm" (QA1480).
    public static func clockLocale(_ format: CaperTimeFormat = timeFormat, locale: Locale = .current) -> Locale {
        guard format != .auto else { return locale }
        let key = "\(format.rawValue)|\(locale.identifier)"
        return clockLocaleLock.withLock {
            if let cached = clockLocaleCache[key] { return cached }
            var components = Locale.Components(locale: locale)
            components.hourCycle = format == .h12 ? .oneToTwelve : .zeroToTwentyThree
            let built = Locale(components: components)
            if clockLocaleCache.count >= 64 { clockLocaleCache.removeAll(keepingCapacity: true) }
            clockLocaleCache[key] = built
            return built
        }
    }

    /// A written date, with names: what each style shows in en_US under
    /// Automatic, Month/Day/Year and Year-Month-Day, and under Day/Month/Year.
    public enum Written: Sendable {
        /// The full date style: "Monday, November 30, 2026" / "Monday, 30 November 2026".
        case full
        /// The long date style: "November 30, 2026" / "30 November 2026".
        case long
        /// `Date.FormatStyle`'s abbreviated date: "Nov 30, 2026" / "30 Nov 2026".
        case abbreviated
        /// The "MMMd" template: "Nov 30" / "30 Nov".
        case monthDay
        /// The "yMMMd" template: "Nov 30, 2026" / "30 Nov 2026".
        case yearMonthDay
    }

    /// A numeric date: the system's short date under Automatic, else
    /// "11/28/26" (mdy), "28/11/26" (dmy) or "2026-11-28" (ymd).
    public static func numericDate(_ date: Date, format: CaperDateFormat = current,
                                   locale: Locale = .current, timeZone: TimeZone = .current) -> String {
        guard let pattern = numericPattern(format) else {
            return formatters.string(date, key: "short|\(locale.identifier)|\(timeZone.identifier)") {
                let formatter = DateFormatter()
                formatter.locale = locale
                formatter.timeZone = timeZone
                formatter.dateStyle = .short
                formatter.timeStyle = .none
                return formatter
            }
        }
        return patterned(date, pattern, locale: locale, timeZone: timeZone)
    }

    /// A message header's date and time once it is older than yesterday:
    /// "3/21/26, 8:02 PM" under Automatic in en_US (two-digit years, as
    /// Discord), else the chosen numeric date, a comma and the chosen clock.
    public static func numericDateTime(_ date: Date, format: CaperDateFormat = current, timeFormat: CaperTimeFormat = CaperDates.timeFormat,
                                       locale: Locale = .current, calendar: Calendar = .current) -> String {
        guard format != .auto || timeFormat != .auto else {
            return formatters.string(date, key: "shortDT|\(locale.identifier)|\(calendar.identifier)|\(calendar.timeZone.identifier)") {
                let formatter = DateFormatter()
                formatter.locale = locale
                formatter.calendar = calendar
                formatter.timeZone = calendar.timeZone
                formatter.dateStyle = .short
                formatter.timeStyle = .short
                return formatter
            }
        }
        return "\(numericDate(date, format: format, locale: locale, timeZone: calendar.timeZone)), \(time(date, format: timeFormat, locale: locale, calendar: calendar))"
    }

    /// A written date, optionally followed by the time. Automatic is exactly the
    /// system style it names; Day/Month/Year puts the day before the month, and
    /// Month/Day/Year and Year-Month-Day put the month first. A locale whose own
    /// order already matches keeps its own pattern. The time is in the chosen clock.
    public static func written(_ date: Date, _ style: Written, time: Bool = false, format: CaperDateFormat = current,
                               timeFormat: CaperTimeFormat = CaperDates.timeFormat,
                               locale: Locale = .current, calendar: Calendar = .current) -> String {
        let timeZone = calendar.timeZone
        let day: String
        if format == .auto {
            switch style {
            case .abbreviated:
                // As `formatted(date: .abbreviated, time:)`, the time included
                // when it follows the system's clock.
                if time && timeFormat == .auto {
                    return formatters.string(date, key: "abbrT|\(locale.identifier)|\(calendar.identifier)|\(timeZone.identifier)") {
                        let formatter = DateFormatter()
                        formatter.locale = locale
                        formatter.calendar = calendar
                        formatter.timeZone = timeZone
                        formatter.dateStyle = .medium
                        formatter.timeStyle = .short
                        return formatter
                    }
                }
                day = formatters.string(date, key: "abbr|\(locale.identifier)|\(calendar.identifier)|\(timeZone.identifier)") {
                    let formatter = DateFormatter()
                    formatter.locale = locale
                    formatter.calendar = calendar
                    formatter.timeZone = timeZone
                    formatter.dateStyle = .medium
                    formatter.timeStyle = .none
                    return formatter
                }
            case .full, .long:
                day = formatters.string(date, key: "\(style)|\(locale.identifier)|\(timeZone.identifier)") {
                    let formatter = DateFormatter()
                    formatter.locale = locale
                    formatter.timeZone = timeZone
                    formatter.dateStyle = style == .full ? .full : .long
                    formatter.timeStyle = .none
                    return formatter
                }
            case .monthDay, .yearMonthDay:
                let template = style == .monthDay ? "MMMd" : "yMMMd"
                day = formatters.string(date, key: "\(template)|\(locale.identifier)|\(timeZone.identifier)") {
                    let formatter = DateFormatter()
                    formatter.locale = locale
                    formatter.timeZone = timeZone
                    formatter.setLocalizedDateFormatFromTemplate(template)
                    return formatter
                }
            }
        } else {
            day = patterned(date, writtenPattern(style, dayFirst: format == .dmy, locale: locale), locale: locale, timeZone: timeZone)
        }
        return time ? "\(day), \(Self.time(date, format: timeFormat, locale: locale, calendar: calendar))" : day
    }

    /// The explicit numeric patterns; nil for Automatic.
    static func numericPattern(_ format: CaperDateFormat) -> String? {
        switch format {
        case .auto: return nil
        case .mdy: return "M/d/yy"
        case .dmy: return "d/M/yy"
        case .ymd: return "yyyy-MM-dd"
        }
    }

    private static let writtenPatternLock = NSLock()
    nonisolated(unsafe) private static var writtenPatternCache: [String: String] = [:]

    /// The locale's own pattern for the style when its order already matches,
    /// else an explicit one in the wanted order. Month-first patterns use the
    /// stand-alone month (L), which isn't governed by a following day number.
    static func writtenPattern(_ style: Written, dayFirst: Bool, locale: Locale) -> String {
        let key = "\(style)|\(dayFirst ? 1 : 0)|\(locale.identifier)"
        return writtenPatternLock.withLock {
            if let cached = writtenPatternCache[key] { return cached }
            let template: String, dayFirstPattern: String, monthFirstPattern: String
            switch style {
            case .full: template = "yMMMMEEEEd"; dayFirstPattern = "EEEE, d MMMM y"; monthFirstPattern = "EEEE, LLLL d, y"
            case .long: template = "yMMMMd"; dayFirstPattern = "d MMMM y"; monthFirstPattern = "LLLL d, y"
            case .abbreviated, .yearMonthDay: template = "yMMMd"; dayFirstPattern = "d MMM y"; monthFirstPattern = "LLL d, y"
            case .monthDay: template = "MMMd"; dayFirstPattern = "d MMM"; monthFirstPattern = "LLL d"
            }
            let pattern: String
            if let localized = DateFormatter.dateFormat(fromTemplate: template, options: 0, locale: locale),
               dayPrecedesMonth(localized) == dayFirst {
                pattern = localized
            } else {
                pattern = dayFirst ? dayFirstPattern : monthFirstPattern
            }
            if writtenPatternCache.count >= 64 { writtenPatternCache.removeAll(keepingCapacity: true) }
            writtenPatternCache[key] = pattern
            return pattern
        }
    }

    /// Whether a date pattern's day field comes before its month field, outside
    /// quoted literals (Spanish "d 'de' MMMM" quotes a "d"); nil without both.
    static func dayPrecedesMonth(_ pattern: String) -> Bool? {
        var quoted = false
        for character in pattern {
            if character == "'" { quoted.toggle(); continue }
            if quoted { continue }
            if character == "d" { return true }
            if character == "M" || character == "L" { return false }
        }
        return nil
    }

    static func patterned(_ date: Date, _ pattern: String, locale: Locale, timeZone: TimeZone) -> String {
        formatters.string(date, key: "=\(pattern)|\(locale.identifier)|\(timeZone.identifier)") {
            let formatter = DateFormatter()
            formatter.locale = locale
            formatter.timeZone = timeZone
            formatter.dateFormat = pattern
            return formatter
        }
    }

    private static let preference = PreferenceBox<CaperDateFormat>(key: CaperDates.defaultsKey, fallback: .auto)
    private static let timePreference = PreferenceBox<CaperTimeFormat>(key: CaperDates.timeDefaultsKey, fallback: .auto)
    /// Creating a DateFormatter per call is expensive and timelines format
    /// every visible row. Keys carry the pattern or style, locale and time
    /// zone, so another choice or locale gets its own formatter.
    private static let formatters = DateFormatterCache()
    private static let isoLock = NSLock()
    nonisolated(unsafe) private static let isoFractional: ISO8601DateFormatter = {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return formatter
    }()
    nonisolated(unsafe) private static let isoWhole: ISO8601DateFormatter = {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime]
        return formatter
    }()

    /// Parses an RFC 3339 timestamp with or without fractional seconds without
    /// allocating new ICU formatters per call.
    public static func parseISO8601(_ text: String) -> Date? {
        isoLock.withLock {
            isoFractional.date(from: text) ?? isoWhole.date(from: text)
        }
    }

    /// Formats a UTC whole-second RFC 3339 timestamp without allocating a new formatter.
    public static func formatISO8601(_ date: Date) -> String {
        isoLock.withLock {
            isoWhole.string(from: date)
        }
    }

    /// Formats `date` using a cached localized template (`"EEE"`, `"EEEE"`, `"MMMd"`, `"yMMMd"`).
    static func localizedTemplate(_ date: Date, template: String, locale: Locale, timeZone: TimeZone) -> String {
        formatters.string(date, key: "t|\(template)|\(locale.identifier)|\(timeZone.identifier)") {
            let formatter = DateFormatter()
            formatter.locale = locale
            formatter.timeZone = timeZone
            formatter.setLocalizedDateFormatFromTemplate(template)
            return formatter
        }
    }

    private static let utcDateLock = NSLock()
    nonisolated(unsafe) private static let utcDateFormatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(secondsFromGMT: 0)
        formatter.dateFormat = "yyyy-MM-dd"
        return formatter
    }()

    /// Formats a UTC `yyyy-MM-dd` calendar date without allocating a new formatter.
    static func utcDateString(_ date: Date) -> String {
        utcDateLock.withLock { utcDateFormatter.string(from: date) }
    }

    /// Parses a UTC `yyyy-MM-dd` calendar date without allocating a new formatter.
    static func parseUTCDate(_ text: String) -> Date? {
        utcDateLock.withLock { utcDateFormatter.date(from: text) }
    }

    /// Formats a UTC RFC 3339 timestamp with fractional seconds without allocating a new formatter.
    public static func formatISO8601Fractional(_ date: Date) -> String {
        isoLock.withLock {
            isoFractional.string(from: date)
        }
    }
}

/// A saved choice behind a lock, so formatting on any thread reads it.
private final class PreferenceBox<Value: RawRepresentable & Sendable>: @unchecked Sendable where Value.RawValue == String {
    private let lock = NSLock()
    private var value: Value

    init(key: String, fallback: Value) {
        value = UserDefaults.standard.string(forKey: key).flatMap(Value.init(rawValue:)) ?? fallback
    }

    func get() -> Value {
        lock.lock(); defer { lock.unlock() }
        return value
    }

    func set(_ next: Value) {
        lock.lock(); defer { lock.unlock() }
        value = next
    }
}

private final class DateFormatterCache: @unchecked Sendable {
    private let lock = NSLock()
    private var formatters: [String: DateFormatter] = [:]

    func string(_ date: Date, key: String, make: () -> DateFormatter) -> String {
        lock.lock(); defer { lock.unlock() }
        if let formatter = formatters[key] { return formatter.string(from: date) }
        if formatters.count >= 64 { formatters.removeAll(keepingCapacity: true) }
        let formatter = make()
        formatters[key] = formatter
        return formatter.string(from: date)
    }
}

/// The observable side of the date and time format preferences, like
/// `CaperThemeStore`: SwiftUI views and UIKit's observed renders read `format`
/// and `timeFormat`, and AppKit views listen for `didChangeNotification`,
/// posted when either changes.
@MainActor @Observable public final class CaperDateFormatStore {
    public static let shared = CaperDateFormatStore()
    public static let didChangeNotification = Notification.Name("CaperDateFormatDidChange")

    public private(set) var format: CaperDateFormat
    public private(set) var timeFormat: CaperTimeFormat

    private init() {
        format = CaperDates.current
        timeFormat = CaperDates.timeFormat
    }

    public func select(_ next: CaperDateFormat) {
        guard next != format else { return }
        UserDefaults.standard.set(next.rawValue, forKey: CaperDates.defaultsKey)
        // Formatting reads the box; update it before observers redraw.
        CaperDates.setCurrent(next)
        format = next
        NotificationCenter.default.post(name: Self.didChangeNotification, object: self)
    }

    public func selectTime(_ next: CaperTimeFormat) {
        guard next != timeFormat else { return }
        UserDefaults.standard.set(next.rawValue, forKey: CaperDates.timeDefaultsKey)
        CaperDates.setTimeFormat(next)
        timeFormat = next
        NotificationCenter.default.post(name: Self.didChangeNotification, object: self)
    }
}
