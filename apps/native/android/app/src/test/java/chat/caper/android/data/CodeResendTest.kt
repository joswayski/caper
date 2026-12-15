package chat.caper.android.data

import org.junit.Assert.assertEquals
import org.junit.Test

class CodeResendTest {
    @Test fun `resend waits a minute after each code, rounding up to whole seconds`() {
        val sentAt = 1_000_000L
        assertEquals(60, resendSecondsLeft(sentAt, sentAt))
        assertEquals(60, resendSecondsLeft(sentAt, sentAt + 1))
        assertEquals(59, resendSecondsLeft(sentAt, sentAt + 1_000))
        assertEquals(1, resendSecondsLeft(sentAt, sentAt + 59_999))
        assertEquals(0, resendSecondsLeft(sentAt, sentAt + 60_000))
        assertEquals(0, resendSecondsLeft(sentAt, sentAt + 3_600_000))
        assertEquals("a clock that went backwards never waits longer", 60, resendSecondsLeft(sentAt, sentAt - 5_000))
    }

    @Test fun `the label counts down in m ss`() {
        assertEquals("Resend code in 1:00", resendLabel(60))
        assertEquals("Resend code in 0:42", resendLabel(42))
        assertEquals("Resend code in 0:05", resendLabel(5))
        assertEquals("Resend code", resendLabel(0))
        assertEquals("Resend code in 12:34", resendLabel(754))
    }

    @Test fun `two resends make three codes, the server's limit`() {
        assertEquals(2, MAX_CODE_RESENDS)
        assertEquals("New code sent. Previous codes are no longer valid.", RESENT_CODE_STATUS)
    }

    @Test fun `waits read m ss under an hour, then hours and minutes`() {
        assertEquals("0:00", formatWait(0))
        assertEquals("0:05", formatWait(5))
        assertEquals("1:00", formatWait(60))
        assertEquals("12:34", formatWait(12 * 60 + 34))
        assertEquals("59:59", formatWait(3_599))
        assertEquals("1h", formatWait(3_600))
        assertEquals("1h 1m", formatWait(3_660))
        assertEquals("4h 12m", formatWait(4 * 3_600 + 11 * 60 + 1))
        assertEquals("4h 1m", formatWait(4 * 3_600 + 30))
        assertEquals("5h", formatWait(4 * 3_600 + 59 * 60 + 30))
        assertEquals("24h", formatWait(86_399))
        assertEquals("0:00", formatWait(-5))
    }

    @Test fun `with no resends left, the hint counts down the server's wait, then the button returns`() {
        val sentAt = 3_000_000L
        val wait = (4 * 3_600 + 12 * 60) * 1_000L
        assertEquals(
            "Still didn’t get it? Check your spam folder. You can request a new code in 4h 12m.",
            resendLimitHint(0, resendSecondsLeft(sentAt, wait, sentAt)),
        )
        assertEquals(
            "Still didn’t get it? Check your spam folder. You can request a new code in 12:34.",
            resendLimitHint(0, resendSecondsLeft(sentAt, wait, sentAt + wait - 754_000L)),
        )
        assertEquals("the wait ended: Resend code again, and the server decides", null, resendLimitHint(0, resendSecondsLeft(sentAt, wait, sentAt + wait)))
        assertEquals("resends left: the usual countdown button, not the hint", null, resendLimitHint(1, 42))
        assertEquals(null, resendLimitHint(0, 0))
    }

    @Test fun `a 429 says how long to wait`() {
        assertEquals("Too many codes requested. Try again in 12:34.", tooManyCodesMessage(754))
        assertEquals("Too many codes requested. Try again in 4h 12m.", tooManyCodesMessage(4 * 3_600 + 12 * 60))
        assertEquals("Too many codes requested. Try again in 2h.", tooManyCodesMessage(7_200))
        assertEquals("Too many codes requested. Try again later.", tooManyCodesMessage(null))
        assertEquals("Too many codes requested. Try again later.", tooManyCodesMessage(0))
    }

    @Test fun `server cooldown and reused notices reflect remaining wait and budget`() {
        val sentAt = 2_000_000L
        assertEquals(38, resendSecondsLeft(sentAt, 38_000L, sentAt))
        assertEquals(0, resendSecondsLeft(sentAt, 0L, sentAt))
        assertEquals(REUSED_CODE_WAIT_STATUS, codeStatusNotice(reused = true, resend = false, resendsRemaining = 2, cooldownMillis = 38_000L))
        assertEquals(REUSED_CODE_STATUS, codeStatusNotice(reused = true, resend = false, resendsRemaining = 0, cooldownMillis = 0L))
        assertEquals(RESENT_CODE_STATUS, codeStatusNotice(reused = false, resend = true, resendsRemaining = 1, cooldownMillis = 60_000L))
        assertEquals(null, codeStatusNotice(reused = false, resend = false, resendsRemaining = 2, cooldownMillis = 60_000L))
    }
}
