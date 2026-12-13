import Foundation

// Scheduled messages (docs/media.md, "Scheduled messages"): the API's shapes,
// and the pure rules every composer follows (the picker's starting time,
// labels, time zones and the list's upserts). `ChatModel` holds the account's
// list and schedules the composer's draft; the dialogs only present these.

/// A message written now and sent later by the API: `GET /api/scheduled-messages`,
/// what scheduling, moving and cancelling return, and `scheduled.updated`.
public struct ScheduledMessage: Decodable, Equatable, Sendable, Identifiable {
    /// The message it replies to; `authorName` is nil once that is deleted.
    public struct ReplyTo: Decodable, Equatable, Sendable {
        public let id: String
        public let authorName: String?
    }
    /// The message it forwards; `authorName` is nil once that is deleted.
    public struct Forward: Decodable, Equatable, Sendable {
        public let channelId: String
        public let messageId: String
        public let authorName: String?
    }

    public let id: String
    public let channelId: String
    public let spaceId: String?
    /// The channel's name, the other person's display name or the group's title.
    public let conversationName: String
    public let text: String
    /// The still-staged files, signed like a draft's.
    public let attachments: [ChatAttachment]
    public let suppressEmbeds: Bool
    /// RFC 3339, UTC.
    public let sendAt: String
    /// The IANA zone the time was picked in.
    public let timeZone: String
    /// `pending`, `sent`, `failed` or `canceled`.
    public let status: String
    /// Why a failed one was not sent.
    public let failure: String?
    public let messageId: String?
    /// A reply to a message in the same conversation.
    public let replyTo: ReplyTo?
    /// A forward of another message; `text` is its note.
    public let forward: Forward?

    private enum CodingKeys: String, CodingKey {
        case id, channelId, spaceId, conversationName, text, attachments, suppressEmbeds, sendAt, timeZone, status, failure, messageId
        case replyTo, forward
    }

    /// A malformed file is skipped, never the message.
    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decode(String.self, forKey: .id)
        channelId = try values.decode(String.self, forKey: .channelId)
        spaceId = try values.decodeIfPresent(String.self, forKey: .spaceId)
        conversationName = try values.decodeIfPresent(String.self, forKey: .conversationName) ?? ""
        text = try values.decodeIfPresent(String.self, forKey: .text) ?? ""
        attachments = values.decodeLossyAttachments(forKey: .attachments) ?? []
        suppressEmbeds = try values.decodeIfPresent(Bool.self, forKey: .suppressEmbeds) ?? false
        sendAt = try values.decode(String.self, forKey: .sendAt)
        timeZone = try values.decodeIfPresent(String.self, forKey: .timeZone) ?? ""
        status = try values.decode(String.self, forKey: .status)
        failure = try values.decodeIfPresent(String.self, forKey: .failure)
        messageId = try values.decodeIfPresent(String.self, forKey: .messageId)
        replyTo = try values.decodeIfPresent(ReplyTo.self, forKey: .replyTo)
        forward = try values.decodeIfPresent(Forward.self, forKey: .forward)
    }

    public var isFailed: Bool { status == "failed" }
    /// Pending and failed ones are listed; sent and canceled ones leave the list.
    public var isListed: Bool { status == "pending" || isFailed }
    public var sendDate: Date? { ScheduleTime.parse(sendAt) }
    /// The zone it was picked in, when this device knows it.
    public var pickedZone: TimeZone? { TimeZone(identifier: timeZone) }

    /// Whether Edit's Save can send `text`: a blank text needs files, or is a forward's note.
    public func canSave(text: String) -> Bool {
        !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !attachments.isEmpty || forward != nil
    }
}

struct ScheduledMessageList: Decodable { let scheduled: [ScheduledMessage] }

/// `GET /api/conversations/{channelId}/time-zones`: who a message there
/// reaches, not counting the viewer.
public struct ConversationTimeZones: Decodable, Equatable, Sendable {
    public struct Recipient: Decodable, Equatable, Sendable {
        public let name: String
        public let timeZone: String?
        /// Their Do Not Disturb is on.
        public let paused: Bool

        private enum CodingKeys: String, CodingKey { case name, timeZone, paused }

        public init(from decoder: Decoder) throws {
            let values = try decoder.container(keyedBy: CodingKeys.self)
            name = try values.decode(String.self, forKey: .name)
            timeZone = try values.decodeIfPresent(String.self, forKey: .timeZone)
            paused = try values.decodeIfPresent(Bool.self, forKey: .paused) ?? false
        }
    }
    public struct Zone: Decodable, Equatable, Sendable {
        public let timeZone: String
        public let members: Int
        /// One of them, whoever posted there most recently.
        public let example: String?
    }
    /// Someone (and any others in the same offset) a channel message reaches on another clock than yours.
    public struct Example: Equatable, Sendable {
        /// Full display name (never chopped at whitespace).
        public let name: String
        /// Total readers sharing this UTC offset.
        public let members: Int
        public let zone: TimeZone

        public init(name: String, members: Int = 1, zone: TimeZone) {
            self.name = name
            self.members = members
            self.zone = zone
        }

        /// "Dr. Backwood" for 1 person, "Dr. Backwood & 1 other" for 2, "Dr. Backwood & 3 others" for 4.
        public var label: String {
            let extra = members - 1
            if extra <= 0 { return name }
            return "\(name) & \(extra) \(extra == 1 ? "other" : "others")"
        }
    }
    /// The other person of a one-to-one DM.
    public let recipient: Recipient?
    /// Everyone else who can read the conversation, largest first.
    public let zones: [Zone]
    /// Readers whose devices have not reported a zone.
    public let unknown: Int

    private enum CodingKeys: String, CodingKey { case recipient, zones, unknown }

    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        recipient = try values.decodeIfPresent(Recipient.self, forKey: .recipient)
        zones = try values.decodeIfPresent([Zone].self, forKey: .zones) ?? []
        unknown = try values.decodeIfPresent(Int.self, forKey: .unknown) ?? 0
    }

    /// The one-to-one DM recipient's display name while their Do Not Disturb
    /// is on, so Send now asks first; nil otherwise.
    public var pausedRecipient: String? {
        guard let recipient, recipient.paused else { return nil }
        let trimmed = recipient.name.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    /// The one-to-one DM recipient's zone, when they reported one whose
    /// offset differs from yours right now.
    public func recipientZone(viewer: TimeZone, now: Date) -> TimeZone? {
        guard let id = recipient?.timeZone, let zone = TimeZone(identifier: id),
              zone.secondsFromGMT(for: now) != viewer.secondsFromGMT(for: now) else { return nil }
        return zone
    }

    /// Distinct UTC offsets right now among readers with a known zone, you
    /// included: New York and Toronto count once.
    public func offsetCount(viewer: TimeZone, now: Date) -> Int {
        var offsets: Set<Int> = [viewer.secondsFromGMT(for: now)]
        for zone in zones {
            if let known = TimeZone(identifier: zone.timeZone) { offsets.insert(known.secondsFromGMT(for: now)) }
        }
        return offsets.count
    }

    /// Distinct UTC offsets right now among other readers that differ from
    /// yours: New York and Toronto count as your own (0).
    public func otherOffsetCount(viewer: TimeZone, now: Date) -> Int {
        let mine = viewer.secondsFromGMT(for: now)
        var others: Set<Int> = []
        for zone in zones {
            if let known = TimeZone(identifier: zone.timeZone) {
                let offset = known.secondsFromGMT(for: now)
                if offset != mine { others.insert(offset) }
            }
        }
        return others.count
    }

    /// Up to `limit` groups of readers a channel message reaches on other
    /// clocks than yours, one per UTC offset, the offsets with the most people
    /// first: "7:00 AM for Dr. Backwood" gives a feel for who is asleep.
    public func examples(viewer: TimeZone, now: Date, limit: Int) -> [Example] {
        guard recipient == nil else { return [] }
        let mine = viewer.secondsFromGMT(for: now)
        var order: [Int] = [], members: [Int: Int] = [:], named: [Int: (String, TimeZone)] = [:]
        for entry in zones {
            guard let zone = TimeZone(identifier: entry.timeZone) else { continue }
            let offset = zone.secondsFromGMT(for: now)
            guard offset != mine else { continue }
            if members[offset] == nil { order.append(offset) }
            members[offset, default: 0] += entry.members
            let fullName = entry.example?.trimmingCharacters(in: .whitespacesAndNewlines)
            if named[offset] == nil, let fullName, !fullName.isEmpty { named[offset] = (fullName, zone) }
        }
        return order.filter { named[$0] != nil }
            .sorted { (members[$0] ?? 0, -$0) > (members[$1] ?? 0, -$1) }
            .prefix(limit).compactMap { offset in
                guard let (name, zone) = named[offset] else { return nil }
                return Example(name: name, members: members[offset] ?? 1, zone: zone)
            }
    }

    /// Channels and group DMs spanning 2+ other UTC offsets (excluding yours),
    /// or 1 other offset with no named example.
    public func spreadNotice(viewer: TimeZone, now: Date) -> String? {
        guard recipient == nil else { return nil }
        let count = otherOffsetCount(viewer: viewer, now: now)
        if count >= 2 { return "Reaches \(count) other time zones" }
        if count == 1 && examples(viewer: viewer, now: now, limit: 1).isEmpty { return "Reaches 1 other time zone" }
        return nil
    }
}

/// Times and wording for scheduling, in a given zone and locale.
public enum ScheduleTime {
    /// The latest a message can be scheduled, in days from now.
    public static let maxDays = 365

    public static func parse(_ text: String) -> Date? { CaperDates.parseISO8601(text) }
    /// RFC 3339 in UTC with milliseconds, as `sendAt` is sent.
    public static func format(_ date: Date) -> String { CaperDates.formatISO8601Fractional(date) }

    static func calendar(_ zone: TimeZone) -> Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = zone
        return calendar
    }

    /// Where the picker starts: the next whole hour on `zone`'s clock,
    /// strictly after `now` (8:45 PM and 9:00 PM both start at the hour after:
    /// 9:00 PM and 10:00 PM). A zone half an hour off UTC uses its own hours.
    public static func nextHour(now: Date, zone: TimeZone) -> Date {
        calendar(zone).dateInterval(of: .hour, for: now)?.end ?? now.addingTimeInterval(3600)
    }

    /// One moment from a date picker's day and a time picker's hour and
    /// minute, both read in `zone`.
    public static func combine(day: Date, time: Date, in zone: TimeZone) -> Date? {
        let calendar = Self.calendar(zone)
        var parts = calendar.dateComponents([.year, .month, .day], from: day)
        let clock = calendar.dateComponents([.hour, .minute], from: time)
        parts.hour = clock.hour; parts.minute = clock.minute; parts.second = 0
        return calendar.date(from: parts)
    }

    /// "9:00 AM" or "09:00", in the reader's clock (the device's 12- or
    /// 24-hour setting under Automatic).
    public static func clock(_ date: Date, in zone: TimeZone, locale: Locale = .current,
                             timeFormat: CaperTimeFormat = CaperDates.timeFormat) -> String {
        CaperDates.time(date, format: timeFormat, locale: locale, calendar: calendar(zone))
    }

    /// Local clock time in `target` for `date`, prepending the short weekday
    /// and date ("Wed, Jan 20, 3:00 AM") when its calendar date differs from `reference`.
    public static func localTime(_ date: Date, in target: TimeZone, relativeTo reference: TimeZone,
                                 locale: Locale = .current, timeFormat: CaperTimeFormat = CaperDates.timeFormat) -> String {
        let time = clock(date, in: target, locale: locale, timeFormat: timeFormat)
        let targetParts = calendar(target).dateComponents([.year, .month, .day], from: date)
        let refParts = calendar(reference).dateComponents([.year, .month, .day], from: date)
        if targetParts.year == refParts.year && targetParts.month == refParts.month && targetParts.day == refParts.day {
            return time
        }
        let day = DateFormatter()
        day.locale = locale
        day.timeZone = target
        day.dateFormat = "EEE, MMM d"
        return "\(day.string(from: date)), \(time)"
    }

    /// "Today at 1:00 PM", "Tomorrow at 9:00 AM", "Friday at 9:00 AM" within
    /// the week, then "Dec 14 at 9:00 AM" (with the year when it differs).
    public static func when(_ date: Date, now: Date, in zone: TimeZone, locale: Locale = .current) -> String {
        let calendar = Self.calendar(zone)
        let clock = Self.clock(date, in: zone, locale: locale)
        if calendar.isDate(date, inSameDayAs: now) { return "Today at \(clock)" }
        if let tomorrow = calendar.date(byAdding: .day, value: 1, to: now), calendar.isDate(date, inSameDayAs: tomorrow) {
            return "Tomorrow at \(clock)"
        }
        let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: now), to: calendar.startOfDay(for: date)).day ?? 0
        let day = DateFormatter()
        day.locale = locale
        day.timeZone = zone
        let sameYear = calendar.component(.year, from: date) == calendar.component(.year, from: now)
        day.setLocalizedDateFormatFromTemplate(days > 1 && days < 7 ? "EEEE" : sameYear ? "MMMd" : "yMMMd")
        return "\(day.string(from: date)) at \(clock)"
    }

    /// How far the picked day is from today, in calendar days on `zone`'s
    /// clock: "Today", "Tomorrow", "In 4 days" (a past day reads "Today").
    public static func dayHint(_ date: Date, now: Date, zone: TimeZone) -> String {
        let calendar = Self.calendar(zone)
        let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: now), to: calendar.startOfDay(for: date)).day ?? 0
        if days <= 0 { return "Today" }
        if days == 1 { return "Tomorrow" }
        return "In \(days) days"
    }

    /// "Scheduled for tomorrow at 9:00 AM.", shown briefly after scheduling a forward:
    /// today and tomorrow are lower case mid-sentence; weekdays and dates keep their capitals.
    public static func scheduledNotice(_ date: Date, now: Date, in zone: TimeZone, locale: Locale = .current) -> String {
        "Scheduled for \(whenInSentence(date, now: now, in: zone, locale: locale))."
    }

    /// `when` mid-sentence: "tomorrow at 9:00 AM"; weekdays and dates keep their capitals.
    public static func whenInSentence(_ date: Date, now: Date, in zone: TimeZone, locale: Locale = .current) -> String {
        var text = when(date, now: now, in: zone, locale: locale)
        for word in ["Today", "Tomorrow"] where text.hasPrefix(word) { text = word.lowercased() + text.dropFirst(word.count) }
        return text
    }

    /// Send now's question in a one-to-one DM whose recipient (`name`, by
    /// first name) has Do Not Disturb on.
    public static func sendNowNotice(name: String, message: ScheduledMessage, now: Date, in zone: TimeZone,
                                     locale: Locale = .current) -> String {
        let notice = "\(name) has Do Not Disturb on, so they won’t be notified until it ends."
        guard let date = message.sendDate else { return notice }
        return notice + " It was going to send \(whenInSentence(date, now: now, in: zone, locale: locale))."
    }

    /// Delete's question, as web's: a pending message says when it was going
    /// to send; a failed one only that this can't be undone.
    public static func deleteNotice(_ message: ScheduledMessage, now: Date, in zone: TimeZone, locale: Locale = .current) -> String {
        let undone = "This can’t be undone."
        guard message.status == "pending", let date = message.sendDate else { return undone }
        return "It was going to send \(whenInSentence(date, now: now, in: zone, locale: locale)). " + undone
    }

    /// The picker's subtitle: "Time zone: Pacific Standard Time".
    public static func zoneSubtitle(_ zone: TimeZone, at date: Date, locale: Locale = .current) -> String {
        let style: NSTimeZone.NameStyle = zone.isDaylightSavingTime(for: date) ? .daylightSaving : .standard
        return "Time zone: \(zone.localizedName(for: style, locale: locale) ?? zone.identifier)"
    }

    /// Why `date` can't be scheduled, said in place; nil when it can.
    public static func problem(_ date: Date, now: Date) -> String? {
        if date <= now { return "Pick a time in the future." }
        if date > latest(from: now) { return "Schedule up to a year ahead." }
        return nil
    }

    /// The IANA name a device reports (`PUT /api/account/time-zone`), or nil
    /// for one without: offsets such as "GMT+0300" and odd names are not sent.
    public static func reportableZone(_ identifier: String) -> String? {
        guard !identifier.isEmpty, identifier.count <= 64,
              identifier.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || "/_+-".contains($0)) }),
              !(identifier.hasPrefix("GMT") && identifier.count > 3), TimeZone(identifier: identifier) != nil else { return nil }
        return identifier
    }

    public static func latest(from now: Date) -> Date { now.addingTimeInterval(TimeInterval(maxDays) * 86_400) }

    /// The bar above the composer: "1 scheduled message · Tomorrow at 9:00 AM"
    /// or "3 scheduled messages", ending "· Not sent" when one failed. Nil
    /// without any.
    public static func barTitle(_ list: [ScheduledMessage], now: Date, in zone: TimeZone, locale: Locale = .current) -> String? {
        guard let first = list.first else { return nil }
        let failed = list.contains(where: \.isFailed)
        if list.count == 1 {
            if failed { return "1 scheduled message · Not sent" }
            return "1 scheduled message" + (first.sendDate.map { " · \(when($0, now: now, in: zone, locale: locale))" } ?? "")
        }
        return "\(list.count) scheduled messages" + (failed ? " · Not sent" : "")
    }

    /// How many characters of a scheduled message its row shows.
    public static let previewLength = 100

    /// The first `previewLength` characters of `text` (whole characters, so
    /// an emoji is never split), with trailing whitespace trimmed and `…`
    /// appended when it was cut.
    public static func clip(_ text: String) -> String {
        guard text.count > previewLength else { return text }
        var head = text.prefix(previewLength)
        while let last = head.last, last.isWhitespace { head = head.dropLast() }
        return String(head) + "…"
    }

    /// A row's text, shown on up to two lines: its first 100 characters
    /// (with the file count after them when it has both), its file count,
    /// or nil for a reply or forward with neither (its context says what it is).
    public static func rowText(_ message: ScheduledMessage) -> String? {
        let text = message.text.trimmingCharacters(in: .whitespacesAndNewlines)
        let count = message.attachments.count
        let files: String? = count == 0 ? nil : count == 1 ? "1 file" : "\(count) files"
        if !text.isEmpty { return files.map { "\(clip(text)) · \($0)" } ?? clip(text) }
        if let files { return files }
        return rowContext(message) == nil ? "Message" : nil
    }

    /// What a reply or forward is, shown above its text: "Reply to Bob" or
    /// "Forward of Bob's message" ("Reply" / "Forward" once that message is
    /// deleted). Nil for a plain message.
    public static func rowContext(_ message: ScheduledMessage) -> String? {
        if let forward = message.forward { return forward.authorName.map { "Forward of \($0)'s message" } ?? "Forward" }
        if let reply = message.replyTo { return reply.authorName.map { "Reply to \($0)" } ?? "Reply" }
        return nil
    }

    /// A row's second line: when it sends in your time, with the picked
    /// zone's time when that differs ("Tomorrow at 9:00 AM · 3:00 PM in
    /// London"), or "Not sent: <failure>".
    public static func rowDetail(_ message: ScheduledMessage, now: Date, in zone: TimeZone, locale: Locale = .current) -> String {
        if message.isFailed { return message.failure.map { "Not sent: \($0)" } ?? "Not sent" }
        guard let date = message.sendDate else { return "" }
        var detail = when(date, now: now, in: zone, locale: locale)
        if let picked = message.pickedZone, picked.secondsFromGMT(for: date) != zone.secondsFromGMT(for: date) {
            detail += " · \(clock(date, in: picked, locale: locale)) in \(place(picked))"
        }
        return detail
    }

    /// "London" for Europe/London, "New York" for America/New_York.
    static func place(_ zone: TimeZone) -> String {
        (zone.identifier.split(separator: "/").last.map(String.init) ?? zone.identifier).replacingOccurrences(of: "_", with: " ")
    }
}

/// What the Schedule message picker shows for one conversation, now: the DM
/// recipient's time and the Your time / their time switch, the notice for
/// conversations spanning several offsets, and the zone it picks in.
public struct ScheduleMenu: Equatable {
    public struct LocalTimeEntry: Equatable, Sendable {
        public let label: String
        public let time: String
    }

    /// "It's 3:12 PM for Bob".
    public let heading: String?
    /// "Reaches 2 other time zones" (only when 2+ other offsets exist, or 1 unnamed).
    public let notice: String?
    /// Distinct UTC offsets among other readers that differ from yours.
    public let otherZoneCount: Int
    /// The DM recipient across zones; the Your time / their time switch shows with one.
    public let recipientName: String?
    public let recipientZone: TimeZone?
    /// The switch's choice: true picks the recipient's zone.
    public let usesRecipientZone: Bool
    /// In a channel or group DM: groups of readers on other clocks, busiest first.
    public let examples: [ConversationTimeZones.Example]
    /// The zone the picker uses, and the one stored.
    public let zone: TimeZone

    public var yourTimeLabel: String { "Your time" }
    public var recipientTimeLabel: String? { recipientName.map { "\($0)’s time" } }

    public static func build(now: Date, viewer: TimeZone, zones: ConversationTimeZones?, recipientTime: Bool,
                             locale: Locale = .current) -> ScheduleMenu {
        let recipientZone = zones?.recipientZone(viewer: viewer, now: now)
        let name = recipientZone == nil ? nil : zones?.recipient?.name.trimmingCharacters(in: .whitespacesAndNewlines)
        let usesRecipient = recipientTime && recipientZone != nil
        let picked = usesRecipient ? recipientZone ?? viewer : viewer
        let heading = recipientZone.flatMap { zone in name.map { "It’s \(ScheduleTime.clock(now, in: zone, locale: locale)) for \($0)" } }
        let examples = zones?.examples(viewer: viewer, now: now, limit: 5) ?? []
        let otherZoneCount = recipientZone != nil ? 1 : (zones?.otherOffsetCount(viewer: viewer, now: now) ?? 0)
        return ScheduleMenu(heading: heading, notice: zones?.spreadNotice(viewer: viewer, now: now),
                            otherZoneCount: otherZoneCount, recipientName: name,
                            recipientZone: name == nil ? nil : recipientZone, usesRecipientZone: usesRecipient,
                            examples: examples, zone: picked)
    }

    /// Structured local-time rows for the custom-time dialog's preview card.
    public func localTimes(for date: Date, viewer: TimeZone, locale: Locale = .current) -> [LocalTimeEntry] {
        if let recipientZone, let recipientName {
            if usesRecipientZone {
                return [LocalTimeEntry(label: "Your time",
                                       time: ScheduleTime.localTime(date, in: viewer, relativeTo: zone, locale: locale))]
            }
            return [LocalTimeEntry(label: recipientName,
                                   time: ScheduleTime.localTime(date, in: recipientZone, relativeTo: zone, locale: locale))]
        }
        return examples.map {
            LocalTimeEntry(label: $0.label,
                           time: ScheduleTime.localTime(date, in: $0.zone, relativeTo: zone, locale: locale))
        }
    }
}

/// The account's scheduled-message list, kept from `GET` and `scheduled.updated`.
public enum ScheduledList {
    /// Soonest first; a time this device can't read goes last.
    public static func sorted(_ list: [ScheduledMessage]) -> [ScheduledMessage] {
        list.sorted { a, b in
            let left = a.sendDate ?? Date.distantFuture, right = b.sendDate ?? Date.distantFuture
            return left == right ? a.id < b.id : left < right
        }
    }

    /// Upserts by `id`: pending and failed ones replace or join, sent and canceled ones leave.
    public static func upsert(_ message: ScheduledMessage, into list: [ScheduledMessage]) -> [ScheduledMessage] {
        var next = list.filter { $0.id != message.id }
        if message.isListed { next.append(message) }
        return sorted(next)
    }
}
