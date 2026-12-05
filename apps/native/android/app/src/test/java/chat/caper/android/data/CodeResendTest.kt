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
    }

    @Test fun `two resends make three codes, the server's limit`() {
        assertEquals(2, MAX_CODE_RESENDS)
        assertEquals("New code sent. Previous codes are no longer valid.", RESENT_CODE_STATUS)
        assertEquals("Still didn’t get it? Check your spam folder, or try again in 15 minutes.", RESEND_LIMIT_HINT)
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
