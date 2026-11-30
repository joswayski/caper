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
    public static let automaticNote = "From your device’s Language & Region settings."

    /// What Automatic uses, shown under it in Settings: "Using Day/Month/Year".
    public static func automaticUsing(locale: Locale = .current) -> String {
        "Using \(automaticOrder(locale: locale).title)"
    }

    /// A settings row's detail: the sample date in this choice, plus which
    /// order Automatic uses and where it gets it.
    public func settingsDetail(_ date: Date = Date()) -> String {
        self == .auto ? "\(Self.automaticUsing())\n\(example(date))\n\(Self.automaticNote)" : example(date)
    }
}

/// Every user-visible date goes through here, so the reader's date order
/// applies everywhere. Month and weekday names stay in the device language and
/// times keep the system's 12/24-hour clock; only the date part's order changes.
/// ISO parsing and internal stamps don't use it.
public enum CaperDates {
    public static let defaultsKey = "caper.dateFormat.v1"

    /// The saved choice, readable from any thread. Views that should redraw
    /// when it changes read `CaperDateFormatStore.shared.format` instead.
    public static var current: CaperDateFormat { preference.get() }
    static func setCurrent(_ format: CaperDateFormat) { preference.set(format) }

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
    /// Discord), else the chosen numeric date, a comma and the system's time.
    public static func numericDateTime(_ date: Date, format: CaperDateFormat = current,
                                       locale: Locale = .current, calendar: Calendar = .current) -> String {
        guard format != .auto else {
            return date.formatted(Date.FormatStyle(locale: locale, calendar: calendar, timeZone: calendar.timeZone)
                .year(.twoDigits).month(.defaultDigits).day().hour().minute())
        }
        return "\(numericDate(date, format: format, locale: locale, timeZone: calendar.timeZone)), \(clock(date, locale: locale, calendar: calendar))"
    }

    /// A written date, optionally followed by the time. Automatic is exactly the
    /// system style it names; Day/Month/Year puts the day before the month, and
    /// Month/Day/Year and Year-Month-Day put the month first. A locale whose own
    /// order already matches keeps its own pattern.
    public static func written(_ date: Date, _ style: Written, time: Bool = false, format: CaperDateFormat = current,
                               locale: Locale = .current, calendar: Calendar = .current) -> String {
        let timeZone = calendar.timeZone
        let day: String
        if format == .auto {
            switch style {
            case .abbreviated:
                // As `formatted(date: .abbreviated, time:)`, the time included.
                return date.formatted(Date.FormatStyle(date: .abbreviated, time: time ? .shortened : .omitted,
                                                       locale: locale, calendar: calendar, timeZone: timeZone))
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
        return time ? "\(day), \(clock(date, locale: locale, calendar: calendar))" : day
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

    /// The locale's own pattern for the style when its order already matches,
    /// else an explicit one in the wanted order. Month-first patterns use the
    /// stand-alone month (L), which isn't governed by a following day number.
    static func writtenPattern(_ style: Written, dayFirst: Bool, locale: Locale) -> String {
        let template: String, dayFirstPattern: String, monthFirstPattern: String
        switch style {
        case .full: template = "yMMMMEEEEd"; dayFirstPattern = "EEEE, d MMMM y"; monthFirstPattern = "EEEE, LLLL d, y"
        case .long: template = "yMMMMd"; dayFirstPattern = "d MMMM y"; monthFirstPattern = "LLLL d, y"
        case .abbreviated, .yearMonthDay: template = "yMMMd"; dayFirstPattern = "d MMM y"; monthFirstPattern = "LLL d, y"
        case .monthDay: template = "MMMd"; dayFirstPattern = "d MMM"; monthFirstPattern = "LLL d"
        }
        if let localized = DateFormatter.dateFormat(fromTemplate: template, options: 0, locale: locale),
           dayPrecedesMonth(localized) == dayFirst {
            return localized
        }
        return dayFirst ? dayFirstPattern : monthFirstPattern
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

    /// The system's short time, in its 12/24-hour clock: "8:02 PM", "20:02".
    private static func clock(_ date: Date, locale: Locale, calendar: Calendar) -> String {
        date.formatted(Date.FormatStyle(locale: locale, calendar: calendar, timeZone: calendar.timeZone).hour().minute())
    }

    private static func patterned(_ date: Date, _ pattern: String, locale: Locale, timeZone: TimeZone) -> String {
        formatters.string(date, key: "=\(pattern)|\(locale.identifier)|\(timeZone.identifier)") {
            let formatter = DateFormatter()
            formatter.locale = locale
            formatter.timeZone = timeZone
            formatter.dateFormat = pattern
            return formatter
        }
    }

    private static let preference = DateFormatPreferenceBox()
    /// Creating a DateFormatter per call is expensive and timelines format
    /// every visible row. Keys carry the pattern or style, locale and time
    /// zone, so another choice or locale gets its own formatter.
    private static let formatters = DateFormatterCache()
}

/// The saved choice behind a lock, so formatting on any thread reads it.
private final class DateFormatPreferenceBox: @unchecked Sendable {
    private let lock = NSLock()
    private var value: CaperDateFormat

    init() {
        value = UserDefaults.standard.string(forKey: CaperDates.defaultsKey).flatMap(CaperDateFormat.init(rawValue:)) ?? .auto
    }

    func get() -> CaperDateFormat {
        lock.lock(); defer { lock.unlock() }
        return value
    }

    func set(_ next: CaperDateFormat) {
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

/// The observable side of the preference, like `CaperThemeStore`: SwiftUI
/// views and UIKit's observed renders read `format`, and AppKit views listen
/// for `didChangeNotification`.
@MainActor @Observable public final class CaperDateFormatStore {
    public static let shared = CaperDateFormatStore()
    public static let didChangeNotification = Notification.Name("CaperDateFormatDidChange")

    public private(set) var format: CaperDateFormat

    private init() { format = CaperDates.current }

    public func select(_ next: CaperDateFormat) {
        guard next != format else { return }
        UserDefaults.standard.set(next.rawValue, forKey: CaperDates.defaultsKey)
        // Formatting reads the box; update it before observers redraw.
        CaperDates.setCurrent(next)
        format = next
        NotificationCenter.default.post(name: Self.didChangeNotification, object: self)
    }
}
