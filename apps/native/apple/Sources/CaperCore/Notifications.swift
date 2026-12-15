import Foundation

/// What notifies you: the account level, or a space or channel override.
/// The server may add values later; an unknown one reads as `mentions`.
public enum NotificationLevel: String, Codable, CaseIterable, Identifiable, Sendable {
    case all, mentions, nothing

    public var id: String { rawValue }

    public init(from decoder: Decoder) throws {
        let raw = try decoder.singleValueContainer().decode(String.self)
        self = NotificationLevel(rawValue: raw) ?? .mentions
    }

    /// "Notify me about" in account settings.
    public var accountTitle: String {
        switch self {
        case .all: return "All messages"
        case .mentions: return "Only @mentions and DMs"
        case .nothing: return "Nothing"
        }
    }

    /// A choice in a space or channel menu.
    public var overrideTitle: String {
        switch self {
        case .all: return "All messages"
        case .mentions: return "Only @mentions"
        case .nothing: return "Nothing"
        }
    }

    /// The menu's inherit choice names what it inherits: "Default (Only @mentions)".
    public static func defaultTitle(inheriting level: NotificationLevel) -> String {
        "Default (\(level.overrideTitle))"
    }
}

/// `mobile`: whether phone push waits while you are active on another sign-in.
public enum MobilePushPolicy: String, Codable, CaseIterable, Identifiable, Sendable {
    case whenInactive, always

    public var id: String { rawValue }

    public init(from decoder: Decoder) throws {
        let raw = try decoder.singleValueContainer().decode(String.self)
        self = MobilePushPolicy(rawValue: raw) ?? .whenInactive
    }

    public var title: String {
        switch self {
        case .whenInactive: return "When I'm not active elsewhere"
        case .always: return "Always"
        }
    }
}

/// `presence`: the status you chose. `online` follows your activity (online
/// or idle), `idle` always shows idle, and `invisible` shows you offline to
/// everyone. The server may add values later; an unknown one reads as `online`.
public enum ChosenPresence: String, Sendable {
    case online, idle, invisible
}

/// Your status as the account bar and its status menu show it.
public enum AccountStatus: CaseIterable, Sendable {
    case online, idle, dnd, invisible

    /// For accessibility identifiers.
    public var key: String {
        switch self {
        case .online: return "online"
        case .idle: return "idle"
        case .dnd: return "dnd"
        case .invisible: return "invisible"
        }
    }

    public var title: String {
        switch self {
        case .online: return "Online"
        case .idle: return "Idle"
        case .dnd: return DoNotDisturbLabels.title
        case .invisible: return "Invisible"
        }
    }
}

/// Status menu copy shared by iOS and macOS.
public enum StatusLabels {
    public static let title = "Status"
    /// Invisible's second line.
    public static let appearOffline = "Appear offline"
    public static let saveFailed = "Couldn’t change your status. Try again."
    /// The Mac account button's tooltip while Do Not Disturb is off.
    public static let accountHelp = "Set status or edit profile"
}

/// A mute's end: a time, or `"forever"` (until you turn it back on).
public enum MuteUntil: Hashable, Sendable {
    case forever
    case date(Date)

    /// `"forever"` or an RFC 3339 timestamp, with or without fractional seconds.
    public init?(serverValue: String) {
        if serverValue == "forever" { self = .forever; return }
        guard let date = CaperDates.parseISO8601(serverValue) else { return nil }
        self = .date(date)
    }

    /// Whole-second UTC, as the API stores it.
    public var serverValue: String {
        switch self {
        case .forever: return "forever"
        case let .date(date): return CaperDates.formatISO8601(date)
        }
    }

    public func isActive(at now: Date) -> Bool {
        switch self {
        case .forever: return true
        case let .date(date): return date > now
        }
    }
}

/// The mute choices every menu offers, in order.
public enum MutePreset: CaseIterable, Identifiable, Sendable {
    case fifteenMinutes, oneHour, eightHours, twentyFourHours, forever

    public var id: Self { self }

    public var title: String {
        switch self {
        case .fifteenMinutes: return "For 15 minutes"
        case .oneHour: return "For 1 hour"
        case .eightHours: return "For 8 hours"
        case .twentyFourHours: return "For 24 hours"
        case .forever: return "Until I turn it back on"
        }
    }

    private var seconds: TimeInterval? {
        switch self {
        case .fifteenMinutes: return 900
        case .oneHour: return 3_600
        case .eightHours: return 28_800
        case .twentyFourHours: return 86_400
        case .forever: return nil
        }
    }

    public func until(from now: Date) -> MuteUntil {
        guard let seconds else { return .forever }
        return .date(now.addingTimeInterval(seconds))
    }
}

/// What an override applies to.
public enum NotificationScope: Hashable, Sendable {
    case space(String)
    case channel(spaceID: String, channelID: String)
    case direct(String)

    /// The word in "Mute space", "Mute channel" and "Mute conversation".
    public var noun: String {
        switch self {
        case .space: return "space"
        case .channel: return "channel"
        case .direct: return "conversation"
        }
    }
}

/// One space, channel or DM override. A null level inherits; a null mute is unmuted.
public struct NotificationOverride: Decodable, Hashable, Sendable {
    public let scope: NotificationScope
    public var level: NotificationLevel?
    public var mutedUntil: MuteUntil?
    public var voiceStarted: Bool? = nil
    /// A space's "Hide muted channels"; nil (or an older server's missing field) is off.
    public var hideMutedChannels: Bool? = nil

    /// Neither a level nor a mute: the server omits these.
    public var isEmpty: Bool { level == nil && mutedUntil == nil && voiceStarted == nil && hideMutedChannels == nil }

    public init(scope: NotificationScope, level: NotificationLevel? = nil, mutedUntil: MuteUntil? = nil) {
        self.scope = scope; self.level = level; self.mutedUntil = mutedUntil
    }

    private enum CodingKeys: String, CodingKey { case spaceId, channelId, conversationId, level, mutedUntil, voiceStarted, hideMutedChannels }

    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        let spaceID = try values.decodeIfPresent(String.self, forKey: .spaceId)
        let channelID = try values.decodeIfPresent(String.self, forKey: .channelId)
        let conversationID = try values.decodeIfPresent(String.self, forKey: .conversationId)
        if let conversationID {
            scope = .direct(conversationID)
        } else if let spaceID, let channelID {
            scope = .channel(spaceID: spaceID, channelID: channelID)
        } else if let spaceID {
            scope = .space(spaceID)
        } else {
            throw DecodingError.dataCorrupted(DecodingError.Context(codingPath: decoder.codingPath,
                                                                   debugDescription: "A notification override needs a scope."))
        }
        let rawLevel: NotificationLevel? = try? values.decodeIfPresent(NotificationLevel.self, forKey: .level)
        level = rawLevel
        voiceStarted = try values.decodeIfPresent(Bool.self, forKey: .voiceStarted)
        hideMutedChannels = try? values.decodeIfPresent(Bool.self, forKey: .hideMutedChannels)
        let rawMute: String? = try? values.decodeIfPresent(String.self, forKey: .mutedUntil)
        mutedUntil = rawMute.flatMap { MuteUntil(serverValue: $0) }
    }
}

/// A `PUT .../notifications` body. A field left out stays as it is; `null` resets it.
public struct NotificationOverrideChange: Encodable, Equatable, Sendable {
    public var level: NotificationLevel??
    public var mutedUntil: MuteUntil??
    public var voiceStarted: Bool?? = .none
    /// `true` turns a space's "Hide muted channels" on; `.some(nil)` resets it (off).
    public var hideMutedChannels: Bool?? = .none

    public init(level: NotificationLevel?? = .none, mutedUntil: MuteUntil?? = .none) {
        self.level = level; self.mutedUntil = mutedUntil
    }

    public static func level(_ level: NotificationLevel?) -> NotificationOverrideChange {
        NotificationOverrideChange(level: .some(level))
    }

    public static func mute(_ until: MuteUntil?) -> NotificationOverrideChange {
        NotificationOverrideChange(mutedUntil: .some(until))
    }

    private enum CodingKeys: String, CodingKey { case level, mutedUntil, voiceStarted, hideMutedChannels }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        if let voiceStarted {
            if let value = voiceStarted { try container.encode(value, forKey: .voiceStarted) }
            else { try container.encodeNil(forKey: .voiceStarted) }
        }
        if let hideMutedChannels {
            if let value = hideMutedChannels { try container.encode(value, forKey: .hideMutedChannels) }
            else { try container.encodeNil(forKey: .hideMutedChannels) }
        }
        if let level {
            if let value = level { try container.encode(value.rawValue, forKey: .level) }
            else { try container.encodeNil(forKey: .level) }
        }
        if let mutedUntil {
            if let value = mutedUntil { try container.encode(value.serverValue, forKey: .mutedUntil) }
            else { try container.encodeNil(forKey: .mutedUntil) }
        }
    }
}

/// A `PUT /api/notifications/settings` body; nil fields are left out.
/// `pausedUntil` is Do Not Disturb: `.some(nil)` sends `null` (turn it off).
public struct NotificationAccountChange: Encodable, Equatable, Sendable {
    public var level: NotificationLevel?
    public var mobile: MobilePushPolicy?
    public var voiceStarted: Bool? = nil
    public var pausedUntil: MuteUntil?? = .none
    /// The status you chose; sent with `pausedUntil` when a status is picked.
    public var presence: ChosenPresence? = nil

    public init(level: NotificationLevel? = nil, mobile: MobilePushPolicy? = nil) {
        self.level = level; self.mobile = mobile
    }

    /// Do Not Disturb until a time or `forever`; nil turns it off.
    public static func pause(_ until: MuteUntil?) -> NotificationAccountChange {
        var change = NotificationAccountChange()
        change.pausedUntil = .some(until)
        return change
    }

    /// A status menu choice: the presence and Do Not Disturb, saved together.
    public static func status(_ presence: ChosenPresence, pausedUntil: MuteUntil?) -> NotificationAccountChange {
        var change = NotificationAccountChange.pause(pausedUntil)
        change.presence = presence
        return change
    }

    private enum CodingKeys: String, CodingKey { case level, mobile, voiceStarted, pausedUntil, presence }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encodeIfPresent(level?.rawValue, forKey: .level)
        try container.encodeIfPresent(mobile?.rawValue, forKey: .mobile)
        try container.encodeIfPresent(voiceStarted, forKey: .voiceStarted)
        try container.encodeIfPresent(presence?.rawValue, forKey: .presence)
        if let pausedUntil {
            if let value = pausedUntil { try container.encode(value.serverValue, forKey: .pausedUntil) }
            else { try container.encodeNil(forKey: .pausedUntil) }
        }
    }
}

/// `GET /api/notifications/settings`.
public struct NotificationSettings: Decodable, Equatable, Sendable {
    public var level: NotificationLevel
    public var mobile: MobilePushPolicy
    public var voiceStarted: Bool = true
    /// Do Not Disturb: nil (off), `forever`, or when it ends. A time that has
    /// passed is off; read it through `activePause(at:)`.
    public var pausedUntil: MuteUntil?
    /// The status you chose; `online` when missing or unknown.
    public var presence: ChosenPresence = .online
    public var overrides: [NotificationOverride]

    public init(level: NotificationLevel = .all, mobile: MobilePushPolicy = .whenInactive, overrides: [NotificationOverride] = [],
                pausedUntil: MuteUntil? = nil, presence: ChosenPresence = .online) {
        self.level = level; self.mobile = mobile; self.overrides = overrides; self.pausedUntil = pausedUntil
        self.presence = presence
    }

    private enum CodingKeys: String, CodingKey { case level, mobile, overrides, voiceStarted, pausedUntil, presence }

    public init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        let decodedLevel: NotificationLevel? = try? values.decodeIfPresent(NotificationLevel.self, forKey: .level)
        level = decodedLevel ?? .all
        let decodedMobile: MobilePushPolicy? = try? values.decodeIfPresent(MobilePushPolicy.self, forKey: .mobile)
        mobile = decodedMobile ?? .whenInactive
        voiceStarted = try values.decodeIfPresent(Bool.self, forKey: .voiceStarted) ?? true
        let rawPause: String? = try? values.decodeIfPresent(String.self, forKey: .pausedUntil)
        pausedUntil = rawPause.flatMap { MuteUntil(serverValue: $0) }
        let rawPresence: String? = try? values.decodeIfPresent(String.self, forKey: .presence)
        presence = rawPresence.flatMap { ChosenPresence(rawValue: $0) } ?? .online
        let entries: [LossyOverride] = try values.decodeIfPresent([LossyOverride].self, forKey: .overrides) ?? []
        overrides = entries.compactMap(\.value)
    }

    /// An override with a shape this client does not know is skipped, not fatal.
    private struct LossyOverride: Decodable {
        let value: NotificationOverride?
        init(from decoder: Decoder) throws { value = try? NotificationOverride(from: decoder) }
    }

    // MARK: Reading

    /// Do Not Disturb while it lasts: `forever` or a time after `now`, else nil.
    public func activePause(at now: Date) -> MuteUntil? {
        guard let pausedUntil, pausedUntil.isActive(at: now) else { return nil }
        return pausedUntil
    }

    /// Your status: Invisible wins over a pause set in Settings, since
    /// everyone sees you offline; then Do Not Disturb while it lasts.
    public func status(at now: Date) -> AccountStatus {
        if presence == .invisible { return .invisible }
        if activePause(at: now) != nil { return .dnd }
        return presence == .idle ? .idle : .online
    }

    public func override(for scope: NotificationScope) -> NotificationOverride? {
        overrides.first { $0.scope == scope }
    }

    /// The scope's own level; nil inherits.
    public func overrideLevel(for scope: NotificationScope) -> NotificationLevel? {
        override(for: scope)?.level
    }

    /// The level a null override inherits: a channel takes its space's, a space the account's.
    public func inheritedLevel(for scope: NotificationScope) -> NotificationLevel {
        guard case let .channel(spaceID, _) = scope else { return level }
        return overrideLevel(for: .space(spaceID)) ?? level
    }

    /// The scope's own mute while it lasts. Expired mutes read as nil.
    public func ownMute(for scope: NotificationScope, now: Date) -> MuteUntil? {
        guard let mute = override(for: scope)?.mutedUntil, mute.isActive(at: now) else { return nil }
        return mute
    }

    /// A channel whose space is muted ("Muted with the space").
    public func isMutedWithSpace(_ scope: NotificationScope, now: Date) -> Bool {
        guard case let .channel(spaceID, _) = scope else { return false }
        return ownMute(for: .space(spaceID), now: now) != nil
    }

    /// Muted itself or, for a channel, through its space. Rows dim and show a bell-slash.
    public func isMuted(_ scope: NotificationScope, now: Date) -> Bool {
        ownMute(for: scope, now: now) != nil || isMutedWithSpace(scope, now: now)
    }

    /// A space's "Hide muted channels".
    public func hidesMutedChannels(spaceID: String) -> Bool {
        override(for: .space(spaceID))?.hideMutedChannels == true
    }

    /// The channels a space's sidebar lists. With "Hide muted channels" on,
    /// a channel muted on its own (not only through its space) is left out,
    /// unless it is open or the voice channel this device is in. An expired
    /// timed mute no longer hides.
    public func visibleChannels<Item>(_ channels: [Item], spaceID: String, keeping kept: Set<String> = [], now: Date,
                                      id: (Item) -> String) -> [Item] {
        guard hidesMutedChannels(spaceID: spaceID) else { return channels }
        return channels.filter { channel in
            let channelID = id(channel)
            return kept.contains(channelID) || ownMute(for: .channel(spaceID: spaceID, channelID: channelID), now: now) == nil
        }
    }

    /// A DM's "Turn off notifications" (its level `nothing`).
    public func notificationsOff(_ scope: NotificationScope) -> Bool {
        overrideLevel(for: scope) == .nothing
    }

    /// When the next timed mute ends, so the sidebar can redraw then.
    public func nextMuteExpiry(after now: Date) -> Date? {
        var next: Date?
        for entry in overrides {
            guard case let .date(date)? = entry.mutedUntil, date > now else { continue }
            if let earliest = next, earliest <= date { continue }
            next = date
        }
        return next
    }

    // MARK: Changing

    /// Replaces the scope's override in place (or clears it when `override` is
    /// nil or empty), so a restored override never moves and lists keep their order.
    public func replacing(_ override: NotificationOverride?, for scope: NotificationScope) -> NotificationSettings {
        var copy = self
        let index = copy.overrides.firstIndex { $0.scope == scope }
        copy.overrides.removeAll { $0.scope == scope }
        if let override, override.scope == scope, !override.isEmpty {
            copy.overrides.insert(override, at: min(index ?? copy.overrides.count, copy.overrides.count))
        }
        return copy
    }

    /// The optimistic result of an override change.
    public func applying(_ change: NotificationOverrideChange, to scope: NotificationScope) -> NotificationSettings {
        var next = override(for: scope) ?? NotificationOverride(scope: scope)
        if let level = change.level { next.level = level }
        if let mute = change.mutedUntil { next.mutedUntil = mute }
        if let voice = change.voiceStarted { next.voiceStarted = voice }
        if let hide = change.hideMutedChannels { next.hideMutedChannels = hide }
        return replacing(next, for: scope)
    }

    /// The optimistic result of an account change.
    public func applying(_ change: NotificationAccountChange) -> NotificationSettings {
        var copy = self
        if let level = change.level { copy.level = level }
        if let mobile = change.mobile { copy.mobile = mobile }
        if let voice = change.voiceStarted { copy.voiceStarted = voice }
        if let pause = change.pausedUntil { copy.pausedUntil = pause }
        if let presence = change.presence { copy.presence = presence }
        return copy
    }

    /// The account fields of a `notifications.updated` event over this copy;
    /// overrides stay. `skipping` names fields with a change still in flight;
    /// `pausedUntil` covers the presence too, as a status saves both together.
    public func applyingAccount(_ settings: NotificationSettings, skipping saving: Set<String> = []) -> NotificationSettings {
        var copy = self
        if !saving.contains("level") { copy.level = settings.level }
        if !saving.contains("mobile") { copy.mobile = settings.mobile }
        if !saving.contains("voiceStarted") { copy.voiceStarted = settings.voiceStarted }
        if !saving.contains("pausedUntil") {
            copy.pausedUntil = settings.pausedUntil
            copy.presence = settings.presence
        }
        return copy
    }
}

/// Do Not Disturb's choices, in order, on every client.
public enum DoNotDisturbPreset: CaseIterable, Identifiable, Sendable {
    case thirtyMinutes, oneHour, eightHours, tomorrowMorning, forever

    public var id: Self { self }

    public var title: String {
        switch self {
        case .thirtyMinutes: return "30 minutes"
        case .oneHour: return "1 hour"
        case .eightHours: return "8 hours"
        case .tomorrowMorning: return "Until tomorrow morning"
        case .forever: return "Until I turn it off"
        }
    }

    /// For accessibility identifiers.
    public var key: String {
        switch self {
        case .thirtyMinutes: return "30m"
        case .oneHour: return "1h"
        case .eightHours: return "8h"
        case .tomorrowMorning: return "tomorrow"
        case .forever: return "forever"
        }
    }

    /// When the pause ends. Tomorrow morning is 8:00 local time on the next
    /// day, or today between midnight and 4:59.
    public func until(from now: Date, calendar: Calendar = .current) -> MuteUntil {
        switch self {
        case .thirtyMinutes: return .date(now.addingTimeInterval(1_800))
        case .oneHour: return .date(now.addingTimeInterval(3_600))
        case .eightHours: return .date(now.addingTimeInterval(28_800))
        case .forever: return .forever
        case .tomorrowMorning:
            let today = calendar.startOfDay(for: now)
            let day = calendar.component(.hour, from: now) < 5 ? today : calendar.date(byAdding: .day, value: 1, to: today) ?? today
            guard let morning = calendar.date(bySettingHour: 8, minute: 0, second: 0, of: day) else {
                return .date(now.addingTimeInterval(28_800))
            }
            return .date(morning)
        }
    }
}

/// Do Not Disturb copy shared by iOS and macOS.
public enum DoNotDisturbLabels {
    public static let title = "Do Not Disturb"
    public static let pause = "Pause notifications"
    /// Under the settings Do Not Disturb overrides while it is on.
    public static let pausedNote = "Paused while Do Not Disturb is on."
    public static let off = "Off"
    public static let saveFailed = "Couldn’t save your changes. Try again."

    /// "Until 3:45 PM" today, "Until tomorrow at 8:00 AM", "Until Thu 8:00 AM"
    /// later, or "Until you turn it off", in the reader's clock.
    public static func endLabel(_ until: MuteUntil, now: Date = Date(), calendar: Calendar = .current,
                                locale: Locale = .current, timeFormat: CaperTimeFormat = CaperDates.timeFormat) -> String {
        guard case let .date(date) = until else { return "Until you turn it off" }
        let clock = CaperDates.time(date, format: timeFormat, locale: locale, calendar: calendar)
        if calendar.isDate(date, inSameDayAs: now) { return "Until \(clock)" }
        if let tomorrow = calendar.date(byAdding: .day, value: 1, to: now), calendar.isDate(date, inSameDayAs: tomorrow) {
            return "Until tomorrow at \(clock)"
        }
        let day = CaperDates.localizedTemplate(date, template: "EEE", locale: locale, timeZone: calendar.timeZone)
        return "Until \(day) \(clock)"
    }

    /// Settings' status line: "Off" or "On · Until 3:45 PM".
    public static func status(_ pause: MuteUntil?, now: Date = Date(), calendar: Calendar = .current, locale: Locale = .current) -> String {
        guard let pause else { return off }
        return "On · \(endLabel(pause, now: now, calendar: calendar, locale: locale))"
    }

    /// The quick menu's heading while on: "Do Not Disturb · Until 3:45 PM".
    public static func menuTitle(_ pause: MuteUntil, now: Date = Date(), calendar: Calendar = .current, locale: Locale = .current) -> String {
        "\(title) · \(endLabel(pause, now: now, calendar: calendar, locale: locale))"
    }
}

/// Menu and settings copy shared by iOS and macOS.
public enum NotificationLabels {
    public static let notifications = "Notifications"
    public static let notifyMeAbout = "Notify me about"
    public static let sendToThisPhone = "Send to this phone"
    public static let mutedWithSpace = "Muted with the space"
    public static let saveFailed = "Couldn't save your notification settings. Try again."
    public static let loadFailed = "Couldn't load your notification settings."

    /// "Mute space" / "Unmute channel" / "Mute conversation".
    public static func muteTitle(for scope: NotificationScope, muted: Bool) -> String {
        "\(muted ? "Unmute" : "Mute") \(scope.noun)"
    }

    /// A DM's on/off item.
    public static func directNotificationsTitle(off: Bool) -> String {
        off ? "Turn on notifications" : "Turn off notifications"
    }

    /// "Muted" with no end, else "Muted until 5:00 PM" in local time, with the
    /// date when it isn't today and the year when it isn't this year.
    public static func mutedStatus(_ mute: MuteUntil, now: Date = Date(), calendar: Calendar = .current,
                                   locale: Locale = .current, format: CaperDateFormat = CaperDates.current,
                                   timeFormat: CaperTimeFormat = CaperDates.timeFormat) -> String {
        guard case let .date(date) = mute else { return "Muted" }
        let clock = CaperDates.time(date, format: timeFormat, locale: locale, calendar: calendar)
        if calendar.isDate(date, inSameDayAs: now) { return "Muted until \(clock)" }
        let sameYear = calendar.component(.year, from: date) == calendar.component(.year, from: now)
        let day = CaperDates.written(date, sameYear ? .monthDay : .yearMonthDay, format: format, locale: locale, calendar: calendar)
        return "Muted until \(day), \(clock)"
    }
}

/// Where a tapped push leads, from the APNs payload's custom keys.
public enum NotificationRoute: Equatable, Sendable {
    case channel(spaceID: String, channelID: String)
    case direct(conversationID: String)
    case invitation(spaceID: String, channelID: String?)
    /// A `feedback` notification: visit the conversation at the reported
    /// message, in its thread (`threadRootId`, else the message's own).
    case feedback(FeedbackTarget)

    /// The notification kind that opens a feedback visit.
    public static let feedbackKind = "feedback"
    /// The server's badge-only push after reads on another device
    /// (`{"aps":{"badge":N},"kind":"badge.sync"}`). iOS sets the badge itself;
    /// it is never a message, never shown and never opened.
    public static let badgeSyncKind = "badge.sync"

    public static func isBadgeSync(_ userInfo: [AnyHashable: Any]) -> Bool {
        userInfo["kind"] as? String == badgeSyncKind
    }

    /// DMs carry `conversationId`; channels carry `spaceId` and `channelId`.
    /// Kind `feedback` also needs `messageId`; `threadRootId` is optional.
    /// `voice.started` opens its space channel, or, for a DM call (a
    /// `conversationId` and no `spaceId`), the DM.
    public init?(userInfo: [AnyHashable: Any]) {
        if Self.isBadgeSync(userInfo) { return nil }
        func value(_ key: String) -> String? {
            guard let string = userInfo[key] as? String, !string.isEmpty else { return nil }
            return string
        }
        let conversationID = value("conversationId")
        if value("kind") == "voice.started" {
            if let conversationID {
                guard value("spaceId") == nil, value("channelId") == nil else { return nil }
                self = .direct(conversationID: conversationID)
                return
            }
            guard let spaceID = value("spaceId"), let channelID = value("channelId") else { return nil }
            self = .channel(spaceID: spaceID, channelID: channelID)
            return
        }
        // `feedback` first, then invitations, then the conversation fallback.
        if value("kind") == Self.feedbackKind, let messageID = value("messageId"),
           let channelID = conversationID ?? value("channelId") {
            self = .feedback(FeedbackTarget(channelID: channelID, spaceID: conversationID == nil ? value("spaceId") : nil,
                                            messageID: messageID, threadRootID: value("threadRootId")))
            return
        }
        if let kind = value("kind"), kind == "space.invitation" || kind == "channel.invitation" {
            func valid(_ id: String) -> Bool { id.range(of: "^[A-Za-z0-9]{12}$", options: .regularExpression) != nil }
            guard value("conversationId") == nil, let spaceID = value("spaceId"), valid(spaceID) else { return nil }
            let channelID = value("channelId")
            if kind == "space.invitation" && channelID != nil { return nil }
            if kind == "channel.invitation" && (channelID == nil || !valid(channelID!)) { return nil }
            self = .invitation(spaceID: spaceID, channelID: channelID)
            return
        }
        if let conversationID {
            self = .direct(conversationID: conversationID)
        } else if let spaceID = value("spaceId"), let channelID = value("channelId") {
            self = .channel(spaceID: spaceID, channelID: channelID)
        } else {
            return nil
        }
    }

    /// Whether this is the conversation on screen, so a foreground banner is
    /// redundant. `visitChannelID` is an open feedback visit's conversation.
    public func isOpen(spaceID: String?, channelID: String?, directMessageID: String?, visitChannelID: String? = nil) -> Bool {
        switch self {
        case let .direct(conversationID):
            return directMessageID == conversationID
        case let .channel(routeSpaceID, routeChannelID):
            return directMessageID == nil && spaceID == routeSpaceID && channelID == routeChannelID
        case .invitation: return false
        case let .feedback(target):
            if visitChannelID == target.channelID || directMessageID == target.channelID { return true }
            return directMessageID == nil && channelID == target.channelID
        }
    }
}
