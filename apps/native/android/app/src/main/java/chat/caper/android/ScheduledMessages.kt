package chat.caper.android

import chat.caper.android.data.clockTime
import chat.caper.android.model.ConversationTimeZones
import chat.caper.android.model.TimeZoneMembers
import chat.caper.android.model.ScheduledMessage
import java.time.DayOfWeek
import java.time.Duration
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.format.TextStyle
import java.time.temporal.ChronoUnit
import java.time.temporal.TemporalAdjusters
import java.util.Locale

// Scheduled messages (docs/media.md "Scheduled messages"): the Schedule menu's presets, times in a zone, who a
// message reaches, and the account's pending and failed scheduled messages kept live from the profiles feed.

/** A message can be scheduled up to this many days ahead (the API's limit). */
internal const val SCHEDULE_MAX_DAYS = 120L

/** One of the Schedule menu's choices: its words and the moment it means. */
internal data class SchedulePreset(val label: String, val at: ZonedDateTime)

/** "9:00 AM", or "09:00" with the 24-hour time format, as message times are written. */
internal fun scheduleClock(at: ZonedDateTime, hour24: Boolean, locale: Locale = Locale.getDefault()): String =
    clockTime(at, hour24, locale)

/**
 * Up to three presets in [now]'s zone: Later today at the first of 9:00 AM, 1:00 PM and 6:00 PM at least an hour
 * away (if any), Tomorrow at 9:00 AM, and Monday at 9:00 AM unless Monday is tomorrow. A time a daylight-saving jump
 * skips moves forward by the jump, as clocks do; one shown twice is its first.
 */
internal fun schedulePresets(now: ZonedDateTime, hour24: Boolean, locale: Locale = Locale.getDefault()): List<SchedulePreset> {
    val today = now.toLocalDate()
    fun at(date: LocalDate, hour: Int) = ZonedDateTime.of(date, LocalTime.of(hour, 0), now.zone)
    val soonest = now.toInstant().plus(Duration.ofHours(1))
    val presets = mutableListOf<SchedulePreset>()
    listOf(9, 13, 18).map { at(today, it) }.firstOrNull { !it.toInstant().isBefore(soonest) }
        ?.let { presets += SchedulePreset("Later today at ${scheduleClock(it, hour24, locale)}", it) }
    val tomorrow = at(today.plusDays(1), 9)
    presets += SchedulePreset("Tomorrow at ${scheduleClock(tomorrow, hour24, locale)}", tomorrow)
    val monday = today.with(TemporalAdjusters.next(DayOfWeek.MONDAY))
    // On a Monday it is a week away: "Next Monday".
    val mondayLabel = if (today.dayOfWeek == DayOfWeek.MONDAY) "Next Monday" else "Monday"
    if (monday != today.plusDays(1)) at(monday, 9).let { presets += SchedulePreset("$mondayLabel at ${scheduleClock(it, hour24, locale)}", it) }
    return presets
}

/** The confirmation: "Scheduled for tomorrow at 9:00 AM.", today/tomorrow lower-cased mid-sentence; weekdays and dates keep their capitals. */
internal fun scheduledConfirmation(at: Instant, zone: ZoneId, hour24: Boolean, now: Instant = Instant.now(), locale: Locale = Locale.getDefault()): String =
    "Scheduled for ${scheduleWhenInSentence(at, zone, hour24, now, locale)}."

/** [scheduleWhen] inside a sentence: "tomorrow at 9:00 AM", today/tomorrow lower-cased; weekdays and dates keep their capitals. */
internal fun scheduleWhenInSentence(at: Instant, zone: ZoneId, hour24: Boolean, now: Instant = Instant.now(), locale: Locale = Locale.getDefault()): String {
    val whenText = scheduleWhen(at, zone, hour24, now, locale)
    return listOf("Today ", "Tomorrow ").firstOrNull { whenText.startsWith(it) }?.let { whenText.replaceFirstChar { c -> c.lowercaseChar() } } ?: whenText
}

/** "Today at 9:00 AM", "Tomorrow at …", "Friday at …" within a week, else "Dec 14 at …" (with the year when another). */
internal fun scheduleWhen(at: Instant, zone: ZoneId, hour24: Boolean, now: Instant = Instant.now(), locale: Locale = Locale.getDefault()): String {
    val time = at.atZone(zone)
    val today = now.atZone(zone).toLocalDate()
    val clock = scheduleClock(time, hour24, locale)
    return when (val days = ChronoUnit.DAYS.between(today, time.toLocalDate())) {
        0L -> "Today at $clock"
        1L -> "Tomorrow at $clock"
        in 2L..6L -> "${time.dayOfWeek.getDisplayName(TextStyle.FULL, locale)} at $clock"
        else -> "${DateTimeFormatter.ofPattern(if (time.year == today.year) "MMM d" else "MMM d, yyyy", locale).format(time)} at $clock"
    }
}

/** "Eastern Time" for `America/New_York`, else the ID with spaces. */
internal fun zoneLongName(zone: ZoneId, locale: Locale = Locale.getDefault()): String =
    zone.getDisplayName(TextStyle.FULL, locale).takeIf { it.isNotBlank() && it != zone.id } ?: zone.id.replace('_', ' ')

/** This device's zone as the API takes it: an IANA name (`Europe/Paris`, `UTC`), never a bare offset. */
internal fun deviceTimeZone(zone: ZoneId = ZoneId.systemDefault()): String? =
    zone.id.takeIf { zone !is ZoneOffset && ('/' in it || it == "UTC") }

private fun zoneOrNull(id: String?): ZoneId? = id?.let { runCatching { ZoneId.of(it) }.getOrNull() }

/** How many different UTC offsets [zones] have at [now]; unknown names are skipped. */
internal fun offsetCount(zones: Collection<String>, now: Instant): Int =
    zones.mapNotNullTo(HashSet()) { zoneOrNull(it)?.rules?.getOffset(now) }.size

/** Distinct UTC offsets among other readers that differ from [own]'s offset at [now]. */
internal fun otherOffsetCount(zones: List<TimeZoneMembers>, own: ZoneId, now: Instant): Int {
    val mine = own.rules.getOffset(now)
    return zones.mapNotNullTo(HashSet()) { zoneOrNull(it.timeZone)?.rules?.getOffset(now)?.takeIf { offset -> offset != mine } }.size
}

/** A group of other readers sharing one UTC offset, represented by one full display name. */
internal data class ZoneExample(val name: String, val members: Int, val zone: ZoneId) {
    val label: String get() = when (val extra = members - 1) {
        in Int.MIN_VALUE..0 -> name
        1 -> "$name & 1 other"
        else -> "$name & $extra others"
    }
}

/** Local clock time in [target] for [at], prepending the short weekday and date ("Wed, Jan 20, 3:00 AM") when its calendar date differs from [reference]. */
internal fun localTimeForOther(at: Instant, target: ZoneId, reference: ZoneId, hour24: Boolean, locale: Locale = Locale.getDefault()): String {
    val t = at.atZone(target)
    val r = at.atZone(reference)
    val clock = scheduleClock(t, hour24, locale)
    return if (t.toLocalDate() == r.toLocalDate()) clock
    else "${t.dayOfWeek.getDisplayName(TextStyle.SHORT, locale)}, ${t.month.getDisplayName(TextStyle.SHORT, locale)} ${t.dayOfMonth}, $clock"
}

/**
 * Up to [limit] groups of readers on other clocks than [own]'s, one per UTC offset, the offsets with the most
 * people first: "7:00 AM for Dr. Backwood" gives a feel for who is asleep. Zones sharing an offset count as one.
 */
internal fun zoneExamples(zones: List<TimeZoneMembers>, own: ZoneId, now: Instant, limit: Int): List<ZoneExample> {
    class Group(var members: Int = 0, var example: Pair<String, ZoneId>? = null)
    val mine = own.rules.getOffset(now)
    val groups = LinkedHashMap<ZoneOffset, Group>()
    for (entry in zones) {
        val zone = zoneOrNull(entry.timeZone) ?: continue
        val offset = zone.rules.getOffset(now)
        if (offset == mine) continue
        val group = groups.getOrPut(offset) { Group() }
        group.members += entry.members
        val fullName = entry.example?.trim()?.takeIf { it.isNotEmpty() }
        if (group.example == null && fullName != null) group.example = fullName to zone
    }
    return groups.entries.mapNotNull { (offset, group) ->
        group.example?.let { (name, zone) -> Triple(offset.totalSeconds, group.members, ZoneExample(name, group.members, zone)) }
    }
        .sortedWith(compareByDescending<Triple<Int, Int, ZoneExample>> { it.second }.thenBy { it.first })
        .take(limit).map { it.third }
}

/**
 * Who a message reaches, for the Schedule menu and dialog: in a one-to-one DM whose recipient reported a zone
 * with another offset than [own], their [recipientName] and [recipientZone]; elsewhere, how many distinct other
 * UTC offsets ([otherZoneCount], excluding [own]) the readers span now, and groups on those clocks ([examples]).
 */
internal data class ScheduleAudience(
    val recipientName: String? = null, val recipientZone: ZoneId? = null, val otherZoneCount: Int = 0,
    val examples: List<ZoneExample> = emptyList(),
) {
    /** "Reaches N other time zones" when 2+ other offsets exist, or 1 other offset with no named example. */
    val notice: String? get() = when {
        recipientZone != null -> null
        otherZoneCount >= 2 -> "Reaches $otherZoneCount other time zones"
        otherZoneCount == 1 && examples.isEmpty() -> "Reaches 1 other time zone"
        else -> null
    }
}

internal fun scheduleAudience(zones: ConversationTimeZones?, own: ZoneId, now: Instant): ScheduleAudience {
    zones ?: return ScheduleAudience()
    zones.recipient?.let { recipient ->
        val theirs = zoneOrNull(recipient.timeZone)?.takeIf { it.rules.getOffset(now) != own.rules.getOffset(now) }
        val name = recipient.name.trim().takeIf { it.isNotEmpty() }
        return ScheduleAudience(name.takeIf { theirs != null }, theirs, otherZoneCount = if (theirs != null) 1 else 0)
    }
    return ScheduleAudience(
        otherZoneCount = otherOffsetCount(zones.zones, own, now),
        examples = zoneExamples(zones.zones, own, now, 5),
    )
}

/** Pending and failed messages are listed; sent and canceled ones leave. */
internal fun ScheduledMessage.listed() = status == "pending" || status == "failed"

private fun ScheduledMessage.sendInstant(): Instant = runCatching { Instant.parse(sendAt) }.getOrDefault(Instant.MAX)

/** Soonest first, as the API lists them. */
private fun List<ScheduledMessage>.ordered() = sortedWith(compareBy<ScheduledMessage>({ it.sendInstant() }, { it.id }))

/**
 * [item] (a `scheduled.updated` event or a change made here) replaces the message with its id. A listed one is
 * kept in order; one that was [finished] (sent or canceled, which never come back) stays out.
 */
internal fun upsertScheduled(list: List<ScheduledMessage>, item: ScheduledMessage, finished: Set<String> = emptySet()): List<ScheduledMessage> {
    val rest = list.filter { it.id != item.id }
    return if (item.listed() && item.id !in finished) (rest + item).ordered() else rest
}

/** `GET /api/scheduled-messages` replaces the list; changes [heard] while it was on its way apply over it. */
internal fun mergeScheduledReload(fetched: List<ScheduledMessage>, heard: List<ScheduledMessage>, finished: Set<String>): List<ScheduledMessage> =
    heard.fold(fetched.filter { it.listed() && it.id !in finished }.ordered()) { list, item -> upsertScheduled(list, item, finished) }

/**
 * The bar above a conversation's composer: `1 scheduled message · Tomorrow at 9:00 AM`, or `N scheduled
 * messages`, with `Not sent` when one failed. Null without any.
 */
internal fun scheduledSummary(items: List<ScheduledMessage>, zone: ZoneId, hour24: Boolean, now: Instant = Instant.now(), locale: Locale = Locale.getDefault()): String? {
    val first = items.firstOrNull() ?: return null
    val failed = items.any { it.status == "failed" }
    return if (items.size == 1) "1 scheduled message · ${if (failed) "Not sent" else scheduleWhen(first.sendInstant(), zone, hour24, now, locale)}"
        else "${items.size} scheduled messages" + if (failed) " · Not sent" else ""
}

/**
 * A list row's when: `Tomorrow at 9:00 AM` in your [zone], with the picked zone's time when its offset differs
 * (`Tomorrow at 9:00 AM (3:00 PM Central European Time)`), or `Not sent: <failure>`.
 */
internal fun scheduledRowWhen(item: ScheduledMessage, zone: ZoneId, hour24: Boolean, now: Instant = Instant.now(), locale: Locale = Locale.getDefault()): String {
    if (item.status == "failed") return "Not sent: ${item.failure ?: "Try again."}"
    val at = item.sendInstant()
    if (at == Instant.MAX) return item.sendAt
    val mine = scheduleWhen(at, zone, hour24, now, locale)
    val picked = zoneOrNull(item.timeZone)?.takeIf { it.rules.getOffset(at) != zone.rules.getOffset(at) } ?: return mine
    return "$mine (${scheduleClock(at.atZone(picked), hour24, locale)} ${zoneLongName(picked, locale)})"
}

/** A list row shows at most this many characters of a message's text. */
internal const val SCHEDULED_PREVIEW_CHARS = 100

/** [text]'s first [SCHEDULED_PREVIEW_CHARS] characters, never splitting an emoji, with `…` after the trimmed rest when cut. */
internal fun clipScheduledText(text: String): String {
    if (text.length <= SCHEDULED_PREVIEW_CHARS) return text
    val end = if (text[SCHEDULED_PREVIEW_CHARS - 1].isHighSurrogate()) SCHEDULED_PREVIEW_CHARS - 1 else SCHEDULED_PREVIEW_CHARS
    return text.take(end).trimEnd() + "…"
}

/** A list row's text, clipped; without any, its file count, or nothing for a forward without a note. */
internal fun scheduledPreview(item: ScheduledMessage): String? = item.text.trim().ifEmpty {
    if (item.forward != null) return null
    when (val count = item.attachments.size) { 0 -> "Empty message"; 1 -> "1 file"; else -> "$count files" }
}.let(::clipScheduledText)

/** Above a list row's text: `Reply to <name>` or `Forward of <name>'s message` (`Reply` / `Forward` once it is deleted). */
internal fun scheduledContext(item: ScheduledMessage): String? = when {
    item.forward != null -> item.forward.authorName?.let { "Forward of $it's message" } ?: "Forward"
    item.replyTo != null -> item.replyTo.authorName?.let { "Reply to $it" } ?: "Reply"
    else -> null
}

/** Edit can save [text] in place: blank text needs files, except as a forward's note. */
internal fun ScheduledMessage.canSaveText(text: String) = text.isNotBlank() || attachments.isNotEmpty() || forward != null

/** The full display name of a one-to-one DM's recipient while their Do Not Disturb is on; null otherwise. */
internal fun pausedRecipient(zones: ConversationTimeZones?): String? =
    zones?.recipient?.takeIf { it.paused }?.name?.trim()?.takeIf { it.isNotEmpty() }

/** Send now's question when the recipient has Do Not Disturb on. */
internal fun sendNowNotice(name: String, item: ScheduledMessage, zone: ZoneId, hour24: Boolean, now: Instant = Instant.now(), locale: Locale = Locale.getDefault()): String {
    val at = item.sendInstant()
    val whenText = if (at == Instant.MAX) item.sendAt else scheduleWhenInSentence(at, zone, hour24, now, locale)
    return "$name has Do Not Disturb on, so they won’t be notified until it ends. It was going to send $whenText."
}

/** Delete's question: when a pending one was going to send, and that it can't be undone. */
internal fun deleteNotice(item: ScheduledMessage, zone: ZoneId, hour24: Boolean, now: Instant = Instant.now(), locale: Locale = Locale.getDefault()): String {
    val at = item.sendInstant()
    val whenText = if (item.status != "pending" || at == Instant.MAX) "" else "It was going to send ${scheduleWhenInSentence(at, zone, hour24, now, locale)}. "
    return "${whenText}This can’t be undone."
}

/** The account's pending and failed scheduled messages, and what is in flight for them. */
internal data class ScheduledState(
    val items: List<ScheduledMessage> = emptyList(),
    /** Ids whose Send now, Reschedule, Edit or Delete is on its way. */
    val busy: Set<String> = emptySet(),
    /** A composer's message is being scheduled. */
    val scheduling: Boolean = false,
    val error: String? = null,
)
