package chat.caper.android

import chat.caper.android.model.ConversationTimeZones
import chat.caper.android.model.ScheduledForward
import chat.caper.android.model.ScheduledMessage
import chat.caper.android.model.ScheduledReply
import chat.caper.android.model.TimeZoneMembers
import chat.caper.android.model.TimeZoneRecipient
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.ZonedDateTime
import java.util.Locale
import org.junit.Assert.*
import org.junit.Test

class ScheduledMessagesTest {
    private val newYork = ZoneId.of("America/New_York")
    private fun at(text: String, zone: ZoneId = newYork) = ZonedDateTime.of(java.time.LocalDateTime.parse(text), zone)
    @Test fun `the dialog starts at the next whole hour, strictly after now, in the zone's own hours`() {
        assertEquals(at("2026-12-02T21:00"), nextWholeHour(at("2026-12-02T20:45")))
        // Exactly on the hour is not after now: the hour after.
        assertEquals(at("2026-12-02T22:00"), nextWholeHour(at("2026-12-02T21:00")))
        assertEquals(at("2026-12-03T00:00"), nextWholeHour(at("2026-12-02T23:30")))
        // Asia/Kolkata (UTC+5:30) uses its own :00, not UTC's.
        val kolkata = ZoneId.of("Asia/Kolkata")
        val next = nextWholeHour(Instant.parse("2026-12-02T15:10:00Z").atZone(kolkata))
        assertEquals(at("2026-12-02T21:00", kolkata), next)
        assertEquals(Instant.parse("2026-12-02T15:30:00Z"), next.toInstant())
    }

    @Test fun `reschedule starts at the message's time while it is ahead, else the next whole hour`() {
        val now = at("2026-12-02T20:45").toInstant()
        assertEquals(at("2026-12-03T09:00"), scheduleDialogStart(at("2026-12-03T09:00").toInstant(), now, newYork))
        assertEquals(at("2026-12-02T21:00"), scheduleDialogStart(at("2026-12-02T20:00").toInstant(), now, newYork))
        assertEquals(at("2026-12-02T21:00"), scheduleDialogStart(null, now, newYork))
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

    @Test fun `the day hint counts calendar days in the picked zone`() {
        fun day(text: String) = LocalDate.parse(text)
        assertEquals("Today", dayHint(day("2026-12-02"), day("2026-12-02")))
        assertEquals("Tomorrow", dayHint(day("2026-12-03"), day("2026-12-02")))
        assertEquals("In 2 days", dayHint(day("2026-12-04"), day("2026-12-02")))
        assertEquals("In 4 days", dayHint(day("2027-01-04"), day("2026-12-31")))
        // Across the March DST change in New York (Mar 14, 2027): 9:00 AM Mar 13 to 9:00 AM Mar 15 is 47 hours, still 2 days.
        val today = at("2027-03-13T09:00").toLocalDate()
        assertEquals("In 2 days", dayHint(at("2027-03-15T09:00").toLocalDate(), today))
        // 11:30 PM Monday in New York is already Tuesday in Tokyo: the picked zone's today decides.
        val now = at("2026-11-23T23:30").toInstant()
        val tuesday = day("2026-11-24")
        assertEquals("Tomorrow", dayHint(tuesday, now.atZone(newYork).toLocalDate()))
        assertEquals("Today", dayHint(tuesday, now.atZone(ZoneId.of("Asia/Tokyo")).toLocalDate()))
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
