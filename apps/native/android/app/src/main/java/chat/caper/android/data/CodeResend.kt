package chat.caper.android.data

/**
 * Resends per email entry before the server reports its own budget. With the first code that is
 * three, the server's limit per 15 minutes. Past its limits the server sends no code: it answers
 * with `resendsRemaining` 0 and the real wait in `resendAfterSeconds`, or with a 429 and
 * `retryAfterSeconds` (see [tooManyCodesMessage]).
 */
internal const val MAX_CODE_RESENDS = 2

/**
 * "Resend code" waits this long after each code is sent, the first included, unless the server
 * reports its own wait. With no resends left that wait can be many hours.
 */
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
    if (secondsLeft <= 0) "Resend code" else "Resend code in ${formatWait(secondsLeft)}"

internal const val RESENT_CODE_STATUS = "New code sent. Previous codes are no longer valid."
internal const val REUSED_CODE_WAIT_STATUS = "We already sent a code to this email. Enter it below, or wait a moment to request a new one."
internal const val REUSED_CODE_STATUS = "We already sent a code to this email. Enter it below."

/** A wait the person reads: `12:34` (m:ss) under an hour, then `4h 12m`, or `4h` on the hour. */
internal fun formatWait(seconds: Int): String {
    val safe = seconds.coerceAtLeast(0)
    if (safe < 3_600) return "${safe / 60}:${(safe % 60).toString().padStart(2, '0')}"
    // Rounds up to the minute so the wait shown is never shorter than the real one.
    val totalMinutes = (safe + 59) / 60
    val hours = totalMinutes / 60
    val minutes = totalMinutes % 60
    return if (minutes == 0) "${hours}h" else "${hours}h ${minutes}m"
}

/**
 * With no resends left, what replaces "Resend code" and "Email me a new code" while the server's
 * wait runs; null once it has ended (or resends remain), so the button shows and the server decides.
 */
internal fun resendLimitHint(resendsRemaining: Int, secondsLeft: Int): String? =
    if (resendsRemaining <= 0 && secondsLeft > 0)
        "Still didn’t get it? Check your spam folder. You can request a new code in ${formatWait(secondsLeft)}."
    else null

/** A 429 from `POST /api/auth/email/request`: no code was sent, so the current step stays. */
internal fun tooManyCodesMessage(retryAfterSeconds: Int?): String =
    retryAfterSeconds?.takeIf { it > 0 }?.let { "Too many codes requested. Try again in ${formatWait(it)}." }
        ?: "Too many codes requested. Try again later."

internal fun codeStatusNotice(reused: Boolean, resend: Boolean, resendsRemaining: Int, cooldownMillis: Long): String? =
    when {
        reused && resendsRemaining > 0 && cooldownMillis > 0L -> REUSED_CODE_WAIT_STATUS
        reused -> REUSED_CODE_STATUS
        resend -> RESENT_CODE_STATUS
        else -> null
    }
