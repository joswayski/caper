package chat.caper.android

import chat.caper.android.model.ConversationTimeZones
import chat.caper.android.model.ScheduledForward
import chat.caper.android.model.ScheduledMessage
import chat.caper.android.model.ScheduledReply
import chat.caper.android.model.TimeZoneMembers
import chat.caper.android.model.TimeZoneRecipient
import java.time.Instant
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.ZonedDateTime
import java.util.Locale
import org.junit.Assert.*
import org.junit.Test

class ScheduledMessagesTest {
    private val newYork = ZoneId.of("America/New_York")
    private fun at(text: String, zone: ZoneId = newYork) = ZonedDateTime.of(java.time.LocalDateTime.parse(text), zone)
    private fun labels(now: ZonedDateTime, hour24: Boolean = false) = schedulePresets(now, hour24, Locale.US).map { it.label }

    @Test fun `later today is the first of 9, 13 and 18 at least an hour away, if any`() {
        // Wednesday 2026-12-02.
        assertEquals("Later today at 9:00 AM", labels(at("2026-12-02T07:59")).first())
        // 8:01 is less than an hour before 9:00: 1:00 PM instead.
        assertEquals("Later today at 1:00 PM", labels(at("2026-12-02T08:01")).first())
        assertEquals("Later today at 1:00 PM", labels(at("2026-12-02T12:00")).first())
        assertEquals("Later today at 6:00 PM", labels(at("2026-12-02T12:30")).first())
        // Past 5:00 PM: no Later today.
        assertEquals(listOf("Tomorrow at 9:00 AM", "Monday at 9:00 AM"), labels(at("2026-12-02T17:01")))
        // The device's 24-hour setting.
        assertEquals(listOf("Later today at 13:00", "Tomorrow at 09:00", "Monday at 09:00"), labels(at("2026-12-02T10:00"), hour24 = true))
    }

    @Test fun `Monday is skipped when it is tomorrow and is Next Monday on a Monday`() {
        val sunday = schedulePresets(at("2026-12-06T20:00"), false, Locale.US)
        assertEquals(listOf("Tomorrow at 9:00 AM"), sunday.map { it.label })
        assertEquals(at("2026-12-07T09:00"), sunday.single().at)
        val monday = schedulePresets(at("2026-12-07T20:00"), false, Locale.US)
        assertEquals(listOf("Tomorrow at 9:00 AM", "Next Monday at 9:00 AM"), monday.map { it.label })
        assertEquals(at("2026-12-14T09:00"), monday.last().at)
        val friday = schedulePresets(at("2026-12-04T20:00"), false, Locale.US)
        assertEquals("Monday at 9:00 AM", friday.last().label)
        assertEquals(at("2026-12-07T09:00"), friday.last().at)
    }

    @Test fun `9 AM is the chosen zone's wall clock across a daylight-saving change`() {
        // Saturday 2027-03-13, the night New York springs forward: Monday 9:00 AM is EDT (UTC-4), tomorrow's too.
        val presets = schedulePresets(at("2027-03-13T20:00"), false, Locale.US)
        assertEquals(Instant.parse("2027-03-14T13:00:00Z"), presets[0].at.toInstant())
        assertEquals(Instant.parse("2027-03-15T13:00:00Z"), presets[1].at.toInstant())
        // The same moment picked in Paris (still on winter time): 9:00 CET is 08:00 UTC.
        val paris = schedulePresets(Instant.parse("2027-03-14T01:00:00Z").atZone(ZoneId.of("Europe/Paris")), false, Locale.US)
        assertEquals("Later today at 9:00 AM", paris[0].label)
        assertEquals(Instant.parse("2027-03-14T08:00:00Z"), paris[0].at.toInstant())
    }

    @Test fun `when words and the confirmation lower-case only today and tomorrow`() {
        val now = Instant.parse("2026-12-02T15:00:00Z")
        fun confirm(at: String) = scheduledConfirmation(Instant.parse(at), newYork, false, now, Locale.US)
        assertEquals("Scheduled for today at 6:00 PM.", confirm("2026-12-02T23:00:00Z"))
        assertEquals("Scheduled for tomorrow at 9:00 AM.", confirm("2026-12-03T14:00:00Z"))
        assertEquals("Scheduled for Monday at 9:00 AM.", confirm("2026-12-07T14:00:00Z"))
        assertEquals("Scheduled for Dec 14 at 9:00 AM.", confirm("2026-12-14T14:00:00Z"))
        assertEquals("Scheduled for Jan 4, 2027 at 9:00 AM.", confirm("2027-01-04T14:00:00Z"))
    }

    @Test fun `audience counts distinct other offsets excluding yours, and a DM recipient only across offsets`() {
        val now = Instant.parse("2026-12-02T15:00:00Z")
        // New York and Toronto share an offset: 0 other zones, no notice.
        val same = scheduleAudience(ConversationTimeZones(zones = listOf(TimeZoneMembers("America/Toronto", 3))), newYork, now)
        assertNull(same.notice)
        assertEquals(0, same.otherZoneCount)
        val oneNamed = scheduleAudience(ConversationTimeZones(zones = listOf(
            TimeZoneMembers("America/Toronto", 3, "Tom"), TimeZoneMembers("America/Denver", 1, "Dr. Backwood"),
        )), newYork, now)
        assertEquals(1, oneNamed.otherZoneCount)
        assertNull(oneNamed.notice)
        val oneUnnamed = scheduleAudience(ConversationTimeZones(zones = listOf(
            TimeZoneMembers("America/Toronto", 3), TimeZoneMembers("Europe/Paris", 1),
            TimeZoneMembers("Europe/Berlin", 1), TimeZoneMembers("Not/AZone", 1),
        ), unknown = 2), newYork, now)
        assertEquals(1, oneUnnamed.otherZoneCount)
        assertEquals("Reaches 1 other time zone", oneUnnamed.notice)
        val multi = scheduleAudience(ConversationTimeZones(zones = listOf(
            TimeZoneMembers("Europe/Paris", 1, "Bob"), TimeZoneMembers("Asia/Tokyo", 1, "Carol"),
        )), newYork, now)
        assertEquals(2, multi.otherZoneCount)
        assertEquals("Reaches 2 other time zones", multi.notice)
        val bob = scheduleAudience(ConversationTimeZones(recipient = TimeZoneRecipient("Bob", "Europe/Paris")), newYork, now)
        assertEquals("Bob", bob.recipientName)
        assertEquals(ZoneId.of("Europe/Paris"), bob.recipientZone)
        assertNull(bob.notice)
        assertNull(scheduleAudience(ConversationTimeZones(recipient = TimeZoneRecipient("Bob", "America/Toronto")), newYork, now).recipientZone)
        assertNull(scheduleAudience(ConversationTimeZones(recipient = TimeZoneRecipient("Bob", null)), newYork, now).recipientZone)
    }

    @Test fun `a channel keeps full display names and member counts per other offset, busiest first`() {
        val now = Instant.parse("2026-12-02T12:00:00Z")
        val zones = listOf(
            TimeZoneMembers("Europe/Madrid", 3, "Dr. Backwood"), TimeZoneMembers("Asia/Kolkata", 2, "Raj"),
            // Toronto shares New York's clock, so it is never an example.
            TimeZoneMembers("America/Toronto", 5, "Tom"), TimeZoneMembers("Europe/Paris", 2, "Eve"),
            TimeZoneMembers("Asia/Tokyo", 1, "Carol"), TimeZoneMembers("Pacific/Auckland", 4),
        )
        // Madrid and Paris are one offset of 5, named after Madrid with its full display name; Auckland names nobody.
        assertEquals(listOf(ZoneExample("Dr. Backwood", 5, ZoneId.of("Europe/Madrid")), ZoneExample("Raj", 2, ZoneId.of("Asia/Kolkata"))), zoneExamples(zones, newYork, now, 2))
        assertEquals(listOf("Dr. Backwood & 4 others", "Raj & 1 other", "Carol"), zoneExamples(zones, newYork, now, 3).map { it.label })
        assertEquals(listOf("Tom", "Raj", "Carol"), zoneExamples(zones, ZoneId.of("Europe/Madrid"), now, 3).map { it.name })
        assertEquals(listOf("Dr. Backwood & 4 others", "Raj & 1 other", "Carol"),
            scheduleAudience(ConversationTimeZones(zones = zones), newYork, now).examples.map { it.label })
        // Local time includes short weekday and date when calendar date differs.
        assertEquals("7:00 AM", localTimeForOther(Instant.parse("2026-12-02T14:00:00Z"), ZoneId.of("America/Denver"), newYork, false, Locale.US))
        assertEquals("Wed, Jan 20, 10:00 PM", localTimeForOther(Instant.parse("2027-01-21T06:00:00Z"), ZoneId.of("America/Los_Angeles"), newYork, false, Locale.US))
        assertEquals("Thu, Dec 3, 3:00 AM", localTimeForOther(Instant.parse("2026-12-03T03:00:00Z"), ZoneId.of("Europe/London"), newYork, false, Locale.US))
    }

    @Test fun `device zones are IANA names, never bare offsets`() {
        assertEquals("America/New_York", deviceTimeZone(newYork))
        assertEquals("UTC", deviceTimeZone(ZoneId.of("UTC")))
        assertNull(deviceTimeZone(ZoneOffset.ofHours(3)))
    }

    private fun item(id: String, sendAt: String, status: String = "pending", failure: String? = null) =
        ScheduledMessage(id, "channel00001", text = id, sendAt = sendAt, timeZone = "America/New_York", status = status, failure = failure)

    @Test fun `the list upserts by id in send order, and sent or canceled ones leave for good`() {
        val a = item("aaaaaaaaaaaaaaa", "2026-12-03T14:00:00.000Z")
        val b = item("bbbbbbbbbbbbbbb", "2026-12-02T14:00:00.000Z")
        var list = upsertScheduled(upsertScheduled(emptyList(), a), b)
        assertEquals(listOf(b, a), list)
        val moved = a.copy(sendAt = "2026-12-01T14:00:00.000Z")
        list = upsertScheduled(list, moved)
        assertEquals(listOf(moved, b), list)
        list = upsertScheduled(list, b.copy(status = "sent"), setOf(b.id))
        assertEquals(listOf(moved), list)
        // A reload read before b was sent does not bring it back; a change heard meanwhile applies over it.
        val failed = moved.copy(status = "failed", failure = "You left this space.")
        assertEquals(listOf(failed), mergeScheduledReload(listOf(moved, b), listOf(failed), setOf(b.id)))
    }

    @Test fun `bar and row words`() {
        val now = Instant.parse("2026-12-02T15:00:00Z")
        val tomorrow = item("aaaaaaaaaaaaaaa", "2026-12-03T14:00:00.000Z")
        assertEquals("1 scheduled message · Tomorrow at 9:00 AM", scheduledSummary(listOf(tomorrow), newYork, false, now, Locale.US))
        val failed = item("bbbbbbbbbbbbbbb", "2026-12-02T14:00:00.000Z", "failed", "You were blocked.")
        assertEquals("2 scheduled messages · Not sent", scheduledSummary(listOf(failed, tomorrow), newYork, false, now, Locale.US))
        assertNull(scheduledSummary(emptyList(), newYork, false, now, Locale.US))
        assertEquals("Not sent: You were blocked.", scheduledRowWhen(failed, newYork, false, now, Locale.US))
        assertEquals("Tomorrow at 9:00 AM", scheduledRowWhen(tomorrow, newYork, false, now, Locale.US))
        val paris = scheduledRowWhen(tomorrow.copy(timeZone = "Europe/Paris"), newYork, false, now, Locale.US)
        assertTrue(paris, paris.startsWith("Tomorrow at 9:00 AM (3:00 PM "))
        assertEquals("2 files", scheduledPreview(tomorrow.copy(text = "", attachments = List(2) { chat.caper.android.model.ChatAttachment(id = "file000000000000$it", kind = "image", contentType = "image/png", name = "a", size = 1) })))
    }

    @Test fun `a row previews the first 100 characters, trimmed before the ellipsis`() {
        val plain = item("aaaaaaaaaaaaaaa", "2026-12-03T14:00:00.000Z")
        val exact = "a".repeat(100)
        assertEquals(exact, scheduledPreview(plain.copy(text = exact)))
        assertEquals("a".repeat(100) + "…", scheduledPreview(plain.copy(text = "a".repeat(101))))
        // Whitespace where the cut falls goes before the ellipsis.
        assertEquals("a".repeat(97) + "…", scheduledPreview(plain.copy(text = "a".repeat(97) + "   bbb")))
        // An emoji straddling the cut is left out whole rather than split.
        assertEquals("a".repeat(99) + "…", clipScheduledText("a".repeat(99) + "😀" + "b"))
        assertEquals("hi", scheduledPreview(plain.copy(text = "  hi \n")))
    }

    @Test fun `send now asks first only when a DM's recipient has Do Not Disturb on`() {
        val now = Instant.parse("2026-12-02T15:00:00Z")
        assertNull(pausedRecipient(null))
        assertNull(pausedRecipient(ConversationTimeZones(recipient = TimeZoneRecipient("Bob Smith", "Europe/Paris"))))
        assertNull(pausedRecipient(ConversationTimeZones(zones = listOf(TimeZoneMembers("Europe/Paris", 2)))))
        assertEquals("Dr. Backwood", pausedRecipient(ConversationTimeZones(recipient = TimeZoneRecipient("Dr. Backwood", null, paused = true))))
        val tomorrow = item("aaaaaaaaaaaaaaa", "2026-12-03T14:00:00.000Z")
        assertEquals("Bob has Do Not Disturb on, so they won’t be notified until it ends. It was going to send tomorrow at 9:00 AM.",
            sendNowNotice("Bob", tomorrow, newYork, false, now, Locale.US))
        assertEquals("Bob has Do Not Disturb on, so they won’t be notified until it ends. It was going to send Monday at 09:00.",
            sendNowNotice("Bob", tomorrow.copy(sendAt = "2026-12-07T14:00:00.000Z"), newYork, true, now, Locale.US))
        assertEquals("It was going to send tomorrow at 9:00 AM. This can’t be undone.",
            deleteNotice(tomorrow, newYork, false, now, Locale.US))
        assertEquals("This can’t be undone.", deleteNotice(tomorrow.copy(status = "failed"), newYork, false, now, Locale.US))
    }

    @Test fun `replies and forwards say what they are and every row's text can be edited`() {
        val plain = item("aaaaaaaaaaaaaaa", "2026-12-03T14:00:00.000Z")
        assertNull(scheduledContext(plain)); assertTrue(plain.canSaveText("new")); assertFalse(plain.canSaveText("  "))
        val reply = plain.copy(replyTo = ScheduledReply("message00000001", "Bob"))
        assertEquals("Reply to Bob", scheduledContext(reply))
        assertEquals("Reply", scheduledContext(reply.copy(replyTo = ScheduledReply("message00000001", null))))
        val forward = plain.copy(text = "", forward = ScheduledForward("channel00002", "message00000002", "Dana"))
        assertEquals("Forward of Dana's message", scheduledContext(forward))
        assertEquals("Forward", scheduledContext(forward.copy(forward = ScheduledForward("channel00002", "message00000002", null))))
        // A forward without a note shows no text; with one, the note.
        assertNull(scheduledPreview(forward))
        assertEquals("FYI", scheduledPreview(forward.copy(text = "FYI")))
        // Replies, forwards and files are edited too; a forward's note may be blank, and files stand without text.
        assertTrue(reply.canSaveText("yes")); assertFalse(reply.canSaveText(""))
        assertTrue(forward.canSaveText(""))
        assertTrue(plain.copy(attachments = listOf(chat.caper.android.model.ChatAttachment(id = "file0000000000001", kind = "image", contentType = "image/png", name = "a", size = 1))).canSaveText(""))
    }
}
