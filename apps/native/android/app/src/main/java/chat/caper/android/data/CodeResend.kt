package chat.caper.android.data

/**
 * Resends per email entry. With the first code that is three, the server's limit per
 * 15 minutes: it silently stops sending after that, so a fourth code could never verify.
 */
internal const val MAX_CODE_RESENDS = 2

/** "Resend code" waits this long after each code is sent, the first included. */
internal const val RESEND_COOLDOWN_MILLIS = 60_000L

/** Whole seconds until "Resend code" enables, rounded up; 0 once it can be pressed. */
internal fun resendSecondsLeft(sentAt: Long, now: Long): Int =
    resendSecondsLeft(sentAt, RESEND_COOLDOWN_MILLIS, now)

/** Whole seconds until "Resend code" enables for a specific server-reported cooldown. */
internal fun resendSecondsLeft(sentAt: Long, cooldownMillis: Long, now: Long): Int {
    val safeCooldown = cooldownMillis.coerceAtLeast(0L)
    if (safeCooldown == 0L) return 0
    val left = (sentAt + safeCooldown - now).coerceIn(0, safeCooldown)
    return ((left + 999) / 1_000).toInt()
}

/** `Resend code in 0:42` (m:ss) while waiting, then `Resend code`. */
internal fun resendLabel(secondsLeft: Int): String =
    if (secondsLeft <= 0) "Resend code" else "Resend code in ${secondsLeft / 60}:${(secondsLeft % 60).toString().padStart(2, '0')}"

internal const val RESENT_CODE_STATUS = "New code sent. Previous codes are no longer valid."
internal const val REUSED_CODE_WAIT_STATUS = "We already sent a code to this email. Enter it below, or wait a moment to request a new one."
internal const val REUSED_CODE_STATUS = "We already sent a code to this email. Enter it below."
internal const val RESEND_LIMIT_HINT = "Still didn’t get it? Check your spam folder, or try again in 15 minutes."

internal fun codeStatusNotice(reused: Boolean, resend: Boolean, resendsRemaining: Int, cooldownMillis: Long): String? =
    when {
        reused && resendsRemaining > 0 && cooldownMillis > 0L -> REUSED_CODE_WAIT_STATUS
        reused -> REUSED_CODE_STATUS
        resend -> RESENT_CODE_STATUS
        else -> null
    }
