package chat.caper.android

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.os.SystemClock
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeoutOrNull
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import chat.caper.android.ui.CaperGreen
import chat.caper.android.ui.PinGold
import chat.caper.android.ui.TerracottaBright
import chat.caper.android.ui.Text
import chat.caper.android.ui.TextMuted
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.math.sqrt
import kotlin.math.tanh

internal enum class SquishyMood {
    Idle, Squished, Stretched, Happy, Blep, Dizzy, Worried,
    Love, Starry, Smug, Shy, Giggle, Surprised, Sleepy,
    Yay, Wink, Cool,
}
internal enum class SquishyParticleKind { Bubble, Star, Heart }

internal data class SquishyPt(val x: Float, val y: Float)
internal data class SquishyCubic(val c1: SquishyPt, val c2: SquishyPt, val to: SquishyPt)

internal data class SquishyParticle(
    val kind: SquishyParticleKind,
    var x: Float,
    var y: Float,
    var vx: Float,
    var vy: Float,
    val size: Float,
    var age: Float,
    val maxAge: Float,
    var rotation: Float,
    val spin: Float,
    /** An idle sparkle, part of the gentle idle loop rather than a squish's burst. */
    val ambient: Boolean = false,
)

internal data class SquishyCallout(
    val text: String,
    val x: Float,
    val y: Float,
    var age: Float,
    val maxAge: Float,
)

/**
 * Shared spring-physics and malleable Bezier deformation engine for the
 * interactive Squishy Caper loading screen (parity with web, Apple, Windows and Linux).
 */
/** [restsWhenIdle] is false for loading indicators, whose idle play never rests. */
internal class SquishyCaperEngine(var reducedMotion: Boolean = false, private val restsWhenIdle: Boolean = true) {
    companion object {
        const val FAST_LOAD_CALM_SEC = 0.22f
        const val IDLE_RAMP_DURATION_SEC = 0.35f
        /** After this long without a touch or reaction, the idle play winds down until touched. */
        const val IDLE_REST_SEC = 8f
        const val HINT_DELAY_SEC = 2.0f
        const val QUIP_DELAY_SEC = 2.6f
        /** Final window of a dizzy spin where spirals slow down and blend smoothly back into normal eyes and smile. */
        const val DIZZY_RECOVER_SEC = 0.55f
        /** Window over which dizzy spiral spin decelerates smoothly before recovery finishes. */
        const val DIZZY_SLOWDOWN_SEC = 0.85f

        val WAITING_QUIPS = listOf(
            "waking up the capers…",
            "polishing the brine jar…",
            "tuning the voice pipes…",
            "rounding up your channels…",
            "still going — squish away",
        )

        val POKE_CALLOUTS = listOf(
            "boing!", "squish!", "bloop!", "plop!", "bonk!", "giggle!", "extra briny!", "sparkly!",
        )

        private val RELEASE_MOOD_CYCLE = arrayOf(
            SquishyMood.Happy, SquishyMood.Giggle, SquishyMood.Surprised, SquishyMood.Shy,
            SquishyMood.Blep, SquishyMood.Love, SquishyMood.Smug, SquishyMood.Starry,
            SquishyMood.Happy, SquishyMood.Shy, SquishyMood.Giggle, SquishyMood.Sleepy,
            SquishyMood.Starry, SquishyMood.Blep, SquishyMood.Love, SquishyMood.Smug,
        )
        /** Faces for a real pull that wasn't hard enough to fling. */
        private val PULL_MOOD_CYCLE = arrayOf(
            SquishyMood.Yay, SquishyMood.Wink, SquishyMood.Cool, SquishyMood.Giggle, SquishyMood.Starry,
            SquishyMood.Yay, SquishyMood.Surprised, SquishyMood.Wink, SquishyMood.Love, SquishyMood.Cool,
        )

        /**
         * Release thresholds in caper radii, matching web: a pull must travel past [PULL_TRAVEL],
         * and only a big stretch or a long drag flings.
         */
        const val STRETCHED_FACE_STRETCH = 0.6f
        const val PULL_TRAVEL = 0.4f
        const val FLING_STRETCH = 0.95f
        const val FLING_TRAVEL = 1.6f
        private val FLING_CALLOUTS = listOf("wheee!", "spinny!", "woozy!", "weee!")
        private val RAPID_DIZZY_CALLOUTS = listOf("whoaaa!", "too fast!", "so dizzy!")

        /**
         * How hard a squish was, 0 to 1: how far it was stretched (full at 1.2 caper radii) or how long it
         * was held (full at 2 s), whichever is more. A quick tap is 0. Mirrors web's `squishPower`.
         */
        fun squishPower(stretch: Float, holdSec: Float): Float {
            val power = max(stretch / 1.2f, (holdSec - 0.25f) / 1.75f)
            return if (power.isFinite()) power.coerceIn(0f, 1f) else 0f
        }

        private fun pickWord(words: List<String>, pokes: Int): String =
            words[(pokes - 1).coerceAtLeast(0) % words.size]

        private fun calloutForMood(mood: SquishyMood, pokes: Int): String = when (mood) {
            SquishyMood.Happy -> pickWord(listOf("boing!", "squish!", "bloop!", "plop!"), pokes)
            SquishyMood.Giggle -> pickWord(listOf("hehehe!", "giggle!", "tickles!"), pokes)
            SquishyMood.Surprised -> pickWord(listOf("oh!", "boop!", "bonk!", "huh?!"), pokes)
            SquishyMood.Shy -> pickWord(listOf("eep!", "heehee", "stahp~"), pokes)
            SquishyMood.Blep -> pickWord(listOf("blep!", "mlem!", "extra briny!"), pokes)
            SquishyMood.Love -> pickWord(listOf("aww ♥", "luv u!", "sweet!"), pokes)
            SquishyMood.Smug -> pickWord(listOf("heh.", "smooth.", "nice."), pokes)
            SquishyMood.Starry -> pickWord(listOf("sparkly!", "ooh!", "shiny!"), pokes)
            SquishyMood.Sleepy -> pickWord(listOf("yawn…", "cozy…", "zzz"), pokes)
            SquishyMood.Yay -> pickWord(listOf("yay!", "sproing!", "again!"), pokes)
            SquishyMood.Wink -> pickWord(listOf("wink!", "gotcha~", "hehe ;)"), pokes)
            SquishyMood.Cool -> pickWord(listOf("cool.", "chill.", "no sweat."), pokes)
            SquishyMood.Dizzy -> pickWord(FLING_CALLOUTS, pokes)
            else -> pickWord(POKE_CALLOUTS, pokes)
        }

        val BODY_START = SquishyPt(-0.1499f, -0.7697f)
        val BODY_SEGMENTS = listOf(
            SquishyCubic(SquishyPt(-0.2009f, -0.7586f), SquishyPt(-0.3038f, -0.7198f), SquishyPt(-0.3785f, -0.6835f)),
            SquishyCubic(SquishyPt(-0.4429f, -0.6529f), SquishyPt(-0.4629f, -0.5729f), SquishyPt(-0.5300f, -0.5657f)),
            SquishyCubic(SquishyPt(-0.5943f, -0.5586f), SquishyPt(-0.6186f, -0.5800f), SquishyPt(-0.6957f, -0.5057f)),
            SquishyCubic(SquishyPt(-0.9529f, -0.2800f), SquishyPt(-1.0100f, 0.0486f), SquishyPt(-0.8514f, 0.3271f)),
            SquishyCubic(SquishyPt(-0.7314f, 0.6329f), SquishyPt(-0.3957f, 0.8014f), SquishyPt(0.0200f, 0.7900f)),
            SquishyCubic(SquishyPt(0.3171f, 0.8014f), SquishyPt(0.5709f, 0.6866f), SquishyPt(0.7647f, 0.4931f)),
            SquishyCubic(SquishyPt(0.9256f, 0.3325f), SquishyPt(0.9923f, 0.1859f), SquishyPt(0.9927f, -0.0077f)),
            SquishyCubic(SquishyPt(0.9934f, -0.3826f), SquishyPt(0.7260f, -0.6918f), SquishyPt(0.3327f, -0.7707f)),
            SquishyCubic(SquishyPt(0.1988f, -0.7976f), SquishyPt(-0.0243f, -0.7972f), BODY_START),
        )

        val LEFT_EYE = SquishyPt(-0.286f, 0.071f)
        val RIGHT_EYE = SquishyPt(0.448f, -0.143f)
        val MOUTH = SquishyPt(0.095f, 0.150f)
        val LEFT_CHEEK = SquishyPt(-0.450f, 0.250f)
        val RIGHT_CHEEK = SquishyPt(0.560f, 0.050f)
        val SHINE_START = SquishyPt(0.803f, 0.226f)
        val SHINE_CUBIC = SquishyCubic(SquishyPt(0.759f, 0.311f), SquishyPt(0.674f, 0.403f), SquishyPt(0.582f, 0.467f))
        val TOP_SHINE_START = SquishyPt(-0.340f, -0.560f)
        val TOP_SHINE_CUBIC = SquishyCubic(SquishyPt(-0.120f, -0.660f), SquishyPt(0.180f, -0.640f), SquishyPt(0.380f, -0.520f))

        private fun smoothstep(t: Float): Float {
            val c = t.coerceIn(0f, 1f)
            return c * c * (3f - 2f * c)
        }

        private fun rubberBand(value: Float, limit: Float): Float {
            val sign = if (value < 0f) -1f else 1f
            return sign * limit * tanh((abs(value) / limit).toDouble()).toFloat()
        }
    }

    var elapsed = 0f
    var error = false
    var pressed = false
    private var dragTargetX = 0f
    private var dragTargetY = 0f
    private var dragStartX = 0f
    private var dragStartY = 0f
    private var dragTravel = 0f
    private var pressedAt = 0f
    /** How hard the last released squish was, 0 (a tap) to 1; see [squishPower]. */
    var lastPower = 0f
        private set

    var pullX = 0f
    var pullY = 0f
    private var pullVx = 0f
    private var pullVy = 0f
    var squish = 0f
    private var squishV = 0f
    var spin = 0f
    private var spinV = 0f

    private var hopPhase = 0f
    var hopY = 0f
    var idleSquish = 0f
    var lookX = 0f
    var lookY = 0f
    private var blinkTimer = 2.2f
    var blinkProgress = 0f

    var pokes = 0
    private var rapidPokes = 0
    private var lastPokeElapsed = -10f
    var mood = SquishyMood.Idle
    private var moodTimer = 0f
    /** Monotonically integrated dizzy eye spiral angle (degrees) so spin decelerates smoothly without reversing. */
    var dizzySpin = 0f
    private var ambientSparkleTimer = 0.72f
    private var nextId = 1
    val particles = mutableListOf<SquishyParticle>()
    var callout: SquishyCallout? = null
    /** [elapsed] at the last touch or reaction. */
    private var activeAt = 0f

    val totalSquish: Float get() = squish + idleSquish
    /** Nothing moves: with reduced motion once a reaction ends, otherwise once a resting caper's idle play has wound down. */
    val isIdleAtRest: Boolean
        get() = !pressed && mood == SquishyMood.Idle &&
            particles.isEmpty() && callout == null &&
            abs(squish) < 0.002f && abs(squishV) < 0.002f &&
            (reducedMotion || woundDown)
    private val woundDown: Boolean
        get() = restRamp() == 0f && blinkProgress == 0f &&
            floatArrayOf(hopY, idleSquish, lookX, lookY, spin, spinV, pullX, pullY, pullVx, pullVy).all { abs(it) < 0.002f }

    /** 1 while the idle play runs; winds to 0 once a resting caper has gone [IDLE_REST_SEC] without interaction. */
    private fun restRamp(): Float =
        if (restsWhenIdle) 1f - smoothstep((elapsed - activeAt - IDLE_REST_SEC) / IDLE_RAMP_DURATION_SEC) else 1f
    /**
     * A press, drag, squish, burst or callout is still playing, so frames run at the display's rate (web's
     * isActiveMotion). Otherwise only the gentle idle bounce, peek, blink and sparkles play, at about 30 fps.
     * The peek's lean stays under 0.1 rad and 1 rad/s; a squish's spin settles before its face does.
     */
    val isActiveMotion: Boolean
        get() = pressed || mood != (if (error) SquishyMood.Worried else SquishyMood.Idle) ||
            callout != null || particles.any { !it.ambient } ||
            abs(squish) > 0.002f || abs(squishV) > 0.002f ||
            abs(pullX) > 0.002f || abs(pullY) > 0.002f || abs(pullVx) > 0.002f || abs(pullVy) > 0.002f ||
            abs(spin) > 0.1f || abs(spinV) > 1f
    /** Smooth 0..1 recovery blend during the tail of a dizzy mood so spiral eyes, wavy mouth, and blush ease back to idle. */
    val dizzyRecovery: Float
        get() = if (mood != SquishyMood.Dizzy || error || moodTimer >= DIZZY_RECOVER_SEC) {
            0f
        } else {
            smoothstep(1f - moodTimer / DIZZY_RECOVER_SEC)
        }
    val showBlush: Boolean
        get() = mood == SquishyMood.Squished || mood == SquishyMood.Happy || mood == SquishyMood.Blep ||
            mood == SquishyMood.Dizzy || mood == SquishyMood.Love || mood == SquishyMood.Starry ||
            mood == SquishyMood.Shy || mood == SquishyMood.Giggle || mood == SquishyMood.Yay ||
            mood == SquishyMood.Wink
    val blushOpacity: Float
        get() {
            if (error) return 0f
            if (mood == SquishyMood.Shy || mood == SquishyMood.Love) return 0.78f
            val idleBlush = 0.28f * idleRamp()
            if (mood == SquishyMood.Dizzy) {
                val recover = dizzyRecovery
                return 0.62f + (idleBlush - 0.62f) * recover
            }
            if (showBlush) return 0.62f
            return idleBlush
        }

    fun idleRamp(): Float = if (error || reducedMotion) 0f else smoothstep((elapsed - FAST_LOAD_CALM_SEC) / IDLE_RAMP_DURATION_SEC)

    fun hintOpacity(): Float = if (error || pokes > 0 || pressed) 0f else smoothstep((elapsed - HINT_DELAY_SEC) / 0.45f)

    fun subCaption(): String? {
        if (error) return null
        if (pokes > 0) {
            return when {
                mood == SquishyMood.Dizzy -> "whoaaa—dizzy!!"
                mood == SquishyMood.Blep -> "blep."
                mood == SquishyMood.Love -> "aww, thanks!"
                mood == SquishyMood.Starry -> "oooh, shiny!"
                mood == SquishyMood.Smug -> "too smooth."
                mood == SquishyMood.Shy -> "heehee, stop it~"
                mood == SquishyMood.Giggle -> "hey, that tickles!"
                mood == SquishyMood.Surprised -> "whoa, boop!"
                mood == SquishyMood.Sleepy -> "five more minutes…"
                mood == SquishyMood.Yay -> "again, again!"
                mood == SquishyMood.Wink -> "you're fun ;)"
                mood == SquishyMood.Cool -> "stretched, not stirred."
                pokes >= 10 -> "$pokes squishes! new record?"
                pokes >= 6 -> "okay okay, still loading!"
                pokes >= 3 -> "hey, that tickles!"
                pokes == 2 -> "squishy, right?"
                else -> "boing!"
            }
        }
        if (elapsed < QUIP_DELAY_SEC) return null
        val idx = ((elapsed - QUIP_DELAY_SEC) / 3.4f).toInt() % WAITING_QUIPS.size
        return WAITING_QUIPS[idx.coerceAtLeast(0)]
    }

    fun press(nx: Float, ny: Float) {
        pressed = true
        dragStartX = nx.coerceIn(-1.5f, 1.5f)
        dragStartY = ny.coerceIn(-1.5f, 1.5f)
        dragTargetX = (nx * 0.25f).coerceIn(-0.35f, 0.35f)
        dragTargetY = (ny * 0.25f).coerceIn(-0.35f, 0.35f)
        dragTravel = 0f
        pressedAt = elapsed

        if (reducedMotion) {
            pokes += 1
            val cycle = arrayOf(
                SquishyMood.Happy, SquishyMood.Giggle, SquishyMood.Blep, SquishyMood.Love,
                SquishyMood.Starry, SquishyMood.Shy, SquishyMood.Smug, SquishyMood.Surprised, SquishyMood.Sleepy,
                SquishyMood.Yay, SquishyMood.Wink, SquishyMood.Cool,
            )
            mood = cycle[(pokes - 1) % cycle.size]
            moodTimer = 1.6f
            callout = SquishyCallout(calloutForMood(mood, pokes), 0f, -0.95f, 0f, 0.95f)
            return
        }

        squishV += 4.2f
        mood = SquishyMood.Squished
        moodTimer = 0f
    }

    fun move(nx: Float, ny: Float) {
        if (!pressed || reducedMotion) return
        val dx = nx - dragStartX
        val dy = ny - dragStartY
        val nextX = rubberBand(dx * 0.95f, 1.15f)
        val nextY = rubberBand(dy * 0.95f, 1.15f)
        dragTravel = max(dragTravel, hypot(dx, dy))
        dragTargetX = nextX
        dragTargetY = nextY
        mood = if (hypot(nextX, nextY) > STRETCHED_FACE_STRETCH) SquishyMood.Stretched else SquishyMood.Squished
    }

    fun release(): Boolean {
        if (!pressed) return false
        pressed = false
        val stretch = hypot(pullX, pullY)
        lastPower = squishPower(max(stretch, dragTravel * 0.8f), elapsed - pressedAt)
        if (reducedMotion) return false

        val flung = stretch > FLING_STRETCH || dragTravel > FLING_TRAVEL
        val pulled = dragTravel > PULL_TRAVEL

        val sinceLast = elapsed - lastPokeElapsed
        rapidPokes = if (sinceLast < 0.85f) rapidPokes + 1 else 1
        lastPokeElapsed = elapsed
        pokes += 1

        squishV -= if (flung) 9.5f else 7.4f
        pullVx -= pullX * 5.2f
        pullVy -= pullY * 5.2f

        val rapidBurst = !flung && rapidPokes >= 9
        if (flung || rapidBurst) {
            rapidPokes = 0
            val dir = if (pullX >= 0f) 1f else -1f
            spinV += dir * (if (flung) 14.5f else 12.0f)
            mood = SquishyMood.Dizzy
            moodTimer = 2.1f
            spawnParticles(8, SquishyParticleKind.Star)
            val word = if (flung) pickWord(FLING_CALLOUTS, pokes) else pickWord(RAPID_DIZZY_CALLOUTS, pokes)
            callout = SquishyCallout(word, (pullX * 0.4f).coerceIn(-0.5f, 0.5f), -0.95f, 0f, 0.95f)
        } else {
            val dir = if (pokes % 2 == 0) 1f else -1f
            val cycle = if (pulled) PULL_MOOD_CYCLE else RELEASE_MOOD_CYCLE
            val nextMood = cycle[(pokes - 1) % cycle.size]
            val spinBoost = when {
                pulled -> 5.2f
                else -> when (nextMood) {
                    SquishyMood.Blep, SquishyMood.Starry -> 4.5f
                    SquishyMood.Sleepy -> 1.8f
                    else -> 3.2f
                }
            }
            spinV += dir * spinBoost
            mood = nextMood
            moodTimer = when {
                pulled -> 1.9f
                nextMood == SquishyMood.Blep || nextMood == SquishyMood.Love || nextMood == SquishyMood.Starry -> 1.9f
                else -> 1.6f
            }
            val bias = when (nextMood) {
                SquishyMood.Love, SquishyMood.Shy -> SquishyParticleKind.Heart
                SquishyMood.Starry, SquishyMood.Yay, SquishyMood.Wink -> SquishyParticleKind.Star
                else -> null
            }
            val count = if (nextMood == SquishyMood.Love || nextMood == SquishyMood.Starry || nextMood == SquishyMood.Yay) 6 else 4
            spawnParticles(count, bias)
            callout = SquishyCallout(calloutForMood(nextMood, pokes), dir * 0.18f, -0.92f, 0f, 0.95f)
        }
        dragTargetX = 0f
        dragTargetY = 0f
        return flung
    }

    fun step(rawDt: Float) {
        val dt = if (rawDt.isFinite()) rawDt.coerceIn(0f, 0.05f) else 0f
        if (dt <= 0f) return
        elapsed += dt

        if (!pressed && mood == SquishyMood.Dizzy) {
            val slowdown = if (moodTimer < DIZZY_SLOWDOWN_SEC) smoothstep(1f - moodTimer / DIZZY_SLOWDOWN_SEC) else 0f
            val speedFactor = 0.12f + 0.88f * (1f - slowdown)
            dizzySpin = (dizzySpin + dt * 320f * speedFactor) % 360f
        }
        if (!pressed && moodTimer > 0f) {
            moodTimer = max(0f, moodTimer - dt)
            if (moodTimer == 0f) mood = if (error) SquishyMood.Worried else SquishyMood.Idle
        }

        callout?.let { c ->
            c.age += dt
            if (c.age >= c.maxAge) callout = null
        }

        if (pressed || moodTimer > 0f || callout != null) activeAt = elapsed

        if (reducedMotion) {
            hopY = 0f; idleSquish = 0f; blinkProgress = 0f; lookX = 0f; lookY = 0f
            return
        }

        var remaining = dt
        val maxStep = 1f / 60f
        while (remaining > 1e-5f) {
            val h = min(remaining, maxStep)
            stepSub(h)
            remaining -= h
        }
    }

    private fun stepSub(dt: Float) {
        val rest = restRamp()
        val ramp = idleRamp() * rest

        val pullK = if (pressed) 340f else 250f
        val pullC = if (pressed) 24f else 11.2f
        val tx = if (pressed) dragTargetX else 0f
        val ty = if (pressed) dragTargetY else 0f
        pullVx += ((tx - pullX) * pullK - pullVx * pullC) * dt
        pullVy += ((ty - pullY) * pullK - pullVy * pullC) * dt
        pullX = (pullX + pullVx * dt).coerceIn(-1.45f, 1.45f)
        pullY = (pullY + pullVy * dt).coerceIn(-1.45f, 1.45f)

        val squishTarget = if (pressed) max(0.14f, 0.44f - hypot(dragTargetX, dragTargetY) * 0.25f) else 0f
        val squishK = if (pressed) 310f else 285f
        val squishC = if (pressed) 22f else 11.6f
        squishV += ((squishTarget - squish) * squishK - squishV * squishC) * dt
        squish = (squish + squishV * dt).coerceIn(-0.65f, 0.72f)

        val sneaky = if (!pressed && !error) sneakyPeekGaze(elapsed) else null
        val spinTarget = when {
            pressed -> (pullX * 0.28f).coerceIn(-0.35f, 0.35f)
            sneaky != null -> sneaky.third * ramp
            else -> 0f
        }
        val spinK = if (pressed) 180f else 125f
        val spinC = if (pressed) 18f else 8.4f
        spinV += ((spinTarget - spin) * spinK - spinV * spinC) * dt
        spin = (spin + spinV * dt).coerceIn(-PI.toFloat() * 3f, PI.toFloat() * 3f)

        if (!pressed && !error && ramp > 0f) {
            hopPhase += dt * 4.35f
            val raw = sin(hopPhase)
            val bounce = max(0f, raw)
            val land = max(0f, -raw)
            val targetHop = -bounce * bounce * 0.24f * ramp
            val targetSquish = (land * 0.14f - bounce * 0.09f) * ramp
            val blend = min(1f, dt * 12f)
            hopY += (targetHop - hopY) * blend
            idleSquish += (targetSquish - idleSquish) * blend

            ambientSparkleTimer -= dt
            if (ambientSparkleTimer <= 0f) {
                ambientSparkleTimer = 1.05f + ((nextId * 23) % 5) * 0.14f
                if (particles.size < 4) spawnAmbientSparkle()
            }
        } else {
            val blend = min(1f, dt * 14f)
            hopY += (0f - hopY) * blend
            idleSquish += (0f - idleSquish) * blend
        }

        val targetLookX = when {
            pressed -> (pullX * 0.95f).coerceIn(-1.2f, 1.2f)
            sneaky != null && ramp > 0f -> sneaky.first * ramp
            else -> 0f
        }
        val targetLookY = when {
            pressed -> (pullY * 0.95f).coerceIn(-1f, 1f)
            sneaky != null && ramp > 0f -> sneaky.second * ramp
            else -> 0f
        }
        val gazeBlend = min(1f, dt * 14f)
        lookX += (targetLookX - lookX) * gazeBlend
        lookY += (targetLookY - lookY) * gazeBlend

        // Resting eyes stay open: a blink in progress finishes, the next waits.
        if (rest > 0f || blinkTimer < 0.14f) {
            blinkTimer -= dt
            if (blinkTimer <= 0f) {
                blinkTimer = 2.6f + ((elapsed * 13f).toInt() % 7) * 0.28f
            }
        }
        blinkProgress = if (blinkTimer < 0.14f) sin((blinkTimer / 0.14f) * PI.toFloat()) else 0f

        val dragDecay = 0.25f.pow(dt)
        val iter = particles.listIterator()
        while (iter.hasNext()) {
            val p = iter.next()
            p.age += dt
            if (p.age >= p.maxAge) {
                iter.remove()
            } else {
                p.vy += 1.65f * dt
                p.x += p.vx * dt
                p.y += p.vy * dt
                p.vx *= dragDecay
                p.rotation += p.spin * dt
            }
        }
    }

    private fun sneakyPeekGaze(tElapsed: Float): Triple<Float, Float, Float> {
        if (tElapsed <= FAST_LOAD_CALM_SEC) return Triple(0f, 0f, 0f)
        val t = (tElapsed - FAST_LOAD_CALM_SEC) % 3.5f
        return when {
            t < 0.14f -> Triple(0f, -0.04f, 0f)
            t < 0.68f -> Triple(-1.18f, -0.08f, -0.038f)
            t < 1.24f -> Triple(1.18f, -0.08f, 0.038f)
            t < 1.60f -> Triple(-0.92f, -0.05f, -0.028f)
            t < 2.02f -> Triple(0f, 0.04f, 0f)
            else -> {
                val rest = t - 2.02f
                Triple(sin(rest * 2.1f) * 0.34f, cos(rest * 1.6f) * 0.14f, 0f)
            }
        }
    }

    private fun spawnAmbientSparkle() {
        val kinds = arrayOf(SquishyParticleKind.Star, SquishyParticleKind.Bubble, SquishyParticleKind.Heart, SquishyParticleKind.Bubble)
        nextId++
        val side = if (nextId % 2 == 0) 1f else -1f
        val angle = -PI.toFloat() / 2f + side * (0.45f + ((nextId * 17) % 5) * 0.12f)
        particles.add(
            SquishyParticle(
                kind = kinds[nextId % kinds.size],
                x = side * (0.62f + ((nextId * 13) % 4) * 0.08f),
                y = -0.35f + ((nextId * 11) % 4) * 0.12f,
                vx = cos(angle) * 0.62f,
                vy = sin(angle) * 0.78f - 0.25f,
                size = 0.072f + ((nextId * 7) % 3) * 0.014f,
                age = 0f,
                maxAge = 0.85f,
                rotation = angle,
                spin = side * 2.4f,
                ambient = true,
            ),
        )
        while (particles.size > 16) particles.removeAt(0)
    }

    private fun spawnParticles(count: Int, bias: SquishyParticleKind?) {
        val kinds = when (bias) {
            SquishyParticleKind.Heart -> arrayOf(SquishyParticleKind.Heart, SquishyParticleKind.Heart, SquishyParticleKind.Bubble, SquishyParticleKind.Star)
            SquishyParticleKind.Star -> arrayOf(SquishyParticleKind.Star, SquishyParticleKind.Bubble, SquishyParticleKind.Star, SquishyParticleKind.Bubble, SquishyParticleKind.Heart)
            else -> arrayOf(SquishyParticleKind.Bubble, SquishyParticleKind.Bubble, SquishyParticleKind.Star, SquishyParticleKind.Heart)
        }
        val denom = max(1, count - 1).toFloat()
        for (i in 0 until count) {
            nextId += 1
            val jitter = (((nextId * 37) % 10) - 5) * 0.04f
            val angle = (-PI.toFloat() * 0.88f) + (PI.toFloat() * 0.76f * i) / denom + jitter
            val speed = 1.45f + ((nextId * 53) % 10) * 0.12f
            particles.add(
                SquishyParticle(
                    kind = kinds[(nextId + i) % kinds.size],
                    x = pullX * 0.35f + cos(angle) * 0.55f,
                    y = pullY * 0.35f + sin(angle) * 0.45f,
                    vx = cos(angle) * speed,
                    vy = sin(angle) * speed - 0.55f,
                    size = 0.085f + ((nextId * 19) % 5) * 0.018f,
                    age = 0f,
                    maxAge = 0.65f + ((nextId * 29) % 5) * 0.08f,
                    rotation = angle,
                    spin = if (i % 2 == 0) 3.8f else -3.8f,
                ),
            )
        }
        while (particles.size > 16) particles.removeAt(0)
    }

    fun deform(p: SquishyPt, faceParallax: Float = 0f): SquishyPt {
        val s = totalSquish.coerceIn(-0.58f, 0.65f)
        val sy = (1f - s * 0.4f).coerceIn(0.58f, 1.45f)
        var sx = 1f / sqrt(sy)
        if (s > 0f && p.y > 0f) sx += p.y * s * 0.18f

        var x = p.x * sx
        var y = p.y * sy

        val pullMag = hypot(pullX, pullY)
        if (pullMag > 0.001f) {
            val ux = pullX / pullMag
            val uy = pullY / pullMag
            val along = p.x * ux + p.y * uy
            val perp = -p.x * uy + p.y * ux
            val pullWeight = 0.42f + 0.58f * along.coerceIn(-0.45f, 1f)
            val cinch = 1f - 0.14f * min(pullMag, 1.15f)
            val stretchAlong = along + pullMag * 0.56f * pullWeight
            val cinchedPerp = perp * cinch
            val pulledX = stretchAlong * ux - cinchedPerp * uy
            val pulledY = stretchAlong * uy + cinchedPerp * ux
            val blend = min(1f, pullMag * 1.4f)
            x += (pulledX - p.x) * blend
            y += (pulledY - p.y) * blend
        }

        if (faceParallax > 0f) {
            x += pullX * faceParallax
            y += pullY * faceParallax
        }

        if (abs(spin) > 0.0005f) {
            val c = cos(spin)
            val sn = sin(spin)
            val rx = x * c - y * sn
            val ry = x * sn + y * c
            x = rx; y = ry
        }

        val settleY = if (s > 0f) s * 0.14f else 0f
        y += hopY + settleY
        return SquishyPt(x, y)
    }
}

internal enum class SquishySoundKind { Squish, Boing, Blep, Dizzy }

/**
 * Tiny, subtle procedural sound effects for Squishy Caper interactions on Android.
 * Respects ringer/silent mode and never takes audio focus away from media playback.
 */
internal object SquishyCaperSounds {
    private const val SAMPLE_RATE = 24_000
    private val PITCH_VARIATIONS = doubleArrayOf(1.0, 1.06, 1.12, 1.19, 0.94)
    @Volatile private var lastPlayedMs = 0L

    fun releaseKind(mood: SquishyMood): SquishySoundKind = when (mood) {
        SquishyMood.Dizzy -> SquishySoundKind.Dizzy
        SquishyMood.Blep -> SquishySoundKind.Blep
        else -> SquishySoundKind.Boing
    }

    private val pcmCache = ConcurrentHashMap<Long, ShortArray>()
    private val queue = LinkedBlockingQueue<ShortArray>(2)
    @Volatile private var workerStarted = false

    fun synthesizePcm(kind: SquishySoundKind, pokeIndex: Int): ShortArray {
        val pitchIdx = ((pokeIndex % PITCH_VARIATIONS.size) + PITCH_VARIATIONS.size) % PITCH_VARIATIONS.size
        val cacheKey = (kind.ordinal.toLong() shl 32) or pitchIdx.toLong()
        return pcmCache.computeIfAbsent(cacheKey) {
            val pitch = PITCH_VARIATIONS[pitchIdx]
            val duration = when (kind) {
                SquishySoundKind.Squish -> 0.075
                SquishySoundKind.Boing -> 0.145
                SquishySoundKind.Blep -> 0.135
                SquishySoundKind.Dizzy -> 0.21
            }
            val count = (SAMPLE_RATE * duration).toInt()
            val out = ShortArray(count)
            var phase = 0.0
            var phase2 = 0.0

            for (i in 0 until count) {
                val t = i.toDouble() / SAMPLE_RATE
                val sample = when (kind) {
                    SquishySoundKind.Squish -> {
                        val u = min(1.0, t / 0.068)
                        val freq = (275.0 * (148.0 / 275.0).pow(u)) * pitch
                        phase += 2.0 * PI * freq / SAMPLE_RATE
                        val env = min(1.0, t / 0.008) * exp(-t * 48.0)
                        sin(phase) * env * 0.11
                    }
                    SquishySoundKind.Boing -> {
                        val u = min(1.0, t / 0.09)
                        val baseFreq = (if (u < 1.0) 210.0 * (415.0 / 210.0).pow(u) else 415.0 * (340.0 / 415.0).pow(min(1.0, (t - 0.09) / 0.055))) * pitch
                        val wobble = sin(2.0 * PI * 24.0 * t) * 16.0 * pitch * exp(-t * 16.0)
                        phase += 2.0 * PI * (baseFreq + wobble) / SAMPLE_RATE
                        val env = min(1.0, t / 0.01) * exp(-t * 26.0)
                        sin(phase) * env * 0.12
                    }
                    SquishySoundKind.Blep -> {
                        val s1 = if (t < 0.055) {
                            val freq = 345.0 * pitch * (1.0 + 0.12 * (t / 0.055))
                            phase += 2.0 * PI * freq / SAMPLE_RATE
                            sin(phase) * min(1.0, t / 0.007) * exp(-t * 42.0) * 0.10
                        } else 0.0
                        val s2 = if (t >= 0.048) {
                            val t2 = t - 0.048
                            val freq = 520.0 * pitch * (1.0 + 0.12 * min(1.0, t2 / 0.06))
                            phase2 += 2.0 * PI * freq / SAMPLE_RATE
                            sin(phase2) * min(1.0, t2 / 0.007) * exp(-t2 * 30.0) * 0.115
                        } else 0.0
                        s1 + s2
                    }
                    SquishySoundKind.Dizzy -> {
                        val u = min(1.0, t / 0.16)
                        val baseFreq = (260.0 * (585.0 / 260.0).pow(u)) * pitch
                        val wobble = sin(2.0 * PI * 30.0 * t) * 28.0 * pitch * exp(-t * 11.0)
                        phase += 2.0 * PI * (baseFreq + wobble) / SAMPLE_RATE
                        phase2 += 2.0 * PI * (baseFreq * 2.0) / SAMPLE_RATE
                        val env = min(1.0, t / 0.012) * exp(-t * 18.0)
                        (sin(phase) * 0.115 + sin(phase2) * 0.025) * env
                    }
                }
                out[i] = (sample.coerceIn(-1.0, 1.0) * Short.MAX_VALUE).toInt().toShort()
            }
            out
        }
    }

    private fun ensureWorker() {
        if (workerStarted) return
        synchronized(this) {
            if (workerStarted) return
            workerStarted = true
            Thread({
                var track: AudioTrack? = null
                val minBytes = max(
                    AudioTrack.getMinBufferSize(SAMPLE_RATE, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_16BIT),
                    (SAMPLE_RATE * 0.22).toInt() * 2,
                )
                fun releaseTrack() {
                    val current = track ?: return
                    track = null
                    runCatching { current.pause() }
                    runCatching { current.flush() }
                    runCatching { current.stop() }
                    runCatching { current.release() }
                }
                while (true) {
                    val pcm = try {
                        if (track != null) queue.poll(2_000L, TimeUnit.MILLISECONDS) ?: run {
                            releaseTrack()
                            queue.take()
                        } else {
                            queue.take()
                        }
                    } catch (_: InterruptedException) {
                        releaseTrack()
                        return@Thread
                    }
                    runCatching {
                        val active = track ?: AudioTrack.Builder()
                            .setAudioAttributes(
                                AudioAttributes.Builder()
                                    .setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION)
                                    .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                                    .build(),
                            )
                            .setAudioFormat(
                                AudioFormat.Builder()
                                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                                    .setSampleRate(SAMPLE_RATE)
                                    .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                                    .build(),
                            )
                            .setBufferSizeInBytes(minBytes)
                            .setTransferMode(AudioTrack.MODE_STREAM)
                            .build()
                            .also {
                                it.play()
                                track = it
                            }
                        active.write(pcm, 0, pcm.size)
                    }.onFailure {
                        releaseTrack()
                    }
                }
            }, "squishy-sfx").apply { isDaemon = true }.start()
        }
    }

    fun play(context: Context, kind: SquishySoundKind, pokeIndex: Int) {
        val now = SystemClock.elapsedRealtime()
        if (now - lastPlayedMs < 42L) return
        val audio = context.getSystemService(Context.AUDIO_SERVICE) as? AudioManager ?: return
        if (audio.ringerMode != AudioManager.RINGER_MODE_NORMAL) return
        lastPlayedMs = now
        val pcm = synthesizePcm(kind, pokeIndex)
        ensureWorker()
        while (!queue.offer(pcm)) {
            queue.poll()
        }
    }
}

@Composable
internal fun SquishyCaperMascot(
    size: Dp = 160.dp,
    error: Boolean = false,
    modifier: Modifier = Modifier,
    onReportSquishes: ((Int, Int) -> Unit)? = null,
    /** Each released squish: whether it was flung, and its [SquishyCaperEngine.lastPower]. */
    onSquish: ((Boolean, Float) -> Unit)? = null,
    engine: SquishyCaperEngine = remember { SquishyCaperEngine() },
) {
    val reduce = reducedMotion()
    val view = LocalView.current
    val context = LocalContext.current
    var frameTick by remember { mutableIntStateOf(0) }
    val latestReport by rememberUpdatedState(onReportSquishes)
    val latestSquish by rememberUpdatedState(onSquish)
    val pending = remember { intArrayOf(0, 0) }
    var reportSignal by remember { mutableIntStateOf(0) }

    fun flushPending() {
        val squishes = pending[0]
        val flings = pending[1]
        pending[0] = 0
        pending[1] = 0
        if (squishes > 0 || flings > 0) latestReport?.invoke(squishes, flings)
    }

    fun recordEvent(squishes: Int, flings: Int) {
        if (latestReport == null || (squishes == 0 && flings == 0)) return
        pending[0] += squishes
        pending[1] += flings
        if (pending[0] >= 200 || pending[1] >= 200) {
            flushPending()
        } else {
            reportSignal++
        }
    }

    LaunchedEffect(reportSignal) {
        if (reportSignal == 0) return@LaunchedEffect
        delay(2_000L)
        flushPending()
    }

    DisposableEffect(Unit) {
        onDispose { flushPending() }
    }

    val wake = remember(engine) { Channel<Unit>(Channel.CONFLATED) }
    val scratchPath = remember { Path() }

    LaunchedEffect(reduce) {
        engine.reducedMotion = reduce
        wake.trySend(Unit)
    }
    LaunchedEffect(error) {
        if (engine.error != error) {
            engine.error = error
            engine.mood = if (error) SquishyMood.Worried else SquishyMood.Idle
            wake.trySend(Unit)
        }
    }

    val lifecycle = LocalLifecycleOwner.current.lifecycle
    // Parked while Settings covers it, like the space glow; the engine carries on from the same spot.
    val covered = LocalSpaceGlowPaused.current
    LaunchedEffect(engine, lifecycle, wake, covered) {
        if (covered) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            var lastNanos = 0L
            while (true) {
                if (engine.isIdleAtRest) {
                    lastNanos = 0L
                    wake.receive()
                    continue
                }
                if (lastNanos != 0L && !engine.isActiveMotion) {
                    // Only the gentle idle bounce is playing: draw about every 33 ms (web's ~30 fps idle) instead of
                    // every display frame, by taking the first frame due 25 ms or more after the last (frame times
                    // share System.nanoTime's clock). A touch wakes it at once, and dt still comes from frame times.
                    val waitMs = (25L - (System.nanoTime() - lastNanos) / 1_000_000L).coerceAtMost(25L)
                    if (waitMs > 0L) withTimeoutOrNull(waitMs) { wake.receive() }
                }
                withFrameNanos { now ->
                    val dt = if (lastNanos == 0L) 1f / 60f else (now - lastNanos) / 1_000_000_000f
                    lastNanos = now
                    engine.step(dt)
                    frameTick++
                }
            }
        }
    }

    Box(
        modifier = modifier
            .size(size)
            .semantics { contentDescription = "Squishy Caper mascot, touch or drag to squish" }
            .pointerInput(engine, wake) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    val scale = min(this.size.width, this.size.height) / 200f
                    val cx = this.size.width / 2f
                    val cy = this.size.height / 2f + 4f * scale
                    val radius = max(1f, 52f * scale)
                    engine.press((down.position.x - cx) / radius, (down.position.y - cy) / radius)
                    wake.trySend(Unit)
                    Haptics.tap(view)
                    SquishyCaperSounds.play(context, SquishySoundKind.Squish, engine.pokes)
                    frameTick++
                    try {
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: event.changes.firstOrNull() ?: break
                            if (!change.pressed) {
                                break
                            }
                            engine.move((change.position.x - cx) / radius, (change.position.y - cy) / radius)
                            wake.trySend(Unit)
                            change.consume()
                        }
                    } finally {
                        if (engine.pressed) {
                            val flung = engine.release()
                            wake.trySend(Unit)
                            // A squish counts when it is let go, so a press-and-drag is one squish.
                            recordEvent(1, if (engine.mood == SquishyMood.Dizzy) 1 else 0)
                            latestSquish?.invoke(flung, engine.lastPower)
                            Haptics.tap(view)
                            SquishyCaperSounds.play(context, SquishyCaperSounds.releaseKind(engine.mood), engine.pokes)
                            frameTick++
                        }
                    }
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        // Read frameTick inside Canvas so each frame redraws without recomposing outer chrome
        Canvas(Modifier.size(size)) {
            @Suppress("UNUSED_EXPRESSION")
            frameTick
            drawSquishyCaper(engine, scratchPath)
        }

        val calloutScale = size / 160.dp
        engine.callout?.let { callout ->
            val progress = (callout.age / callout.maxAge).coerceIn(0f, 1f)
            val alpha = (1f - progress.pow(1.8f)).coerceIn(0f, 1f)
            Text(
                text = callout.text,
                color = Text,
                fontSize = 13.sp,
                fontWeight = FontWeight.ExtraBold,
                modifier = Modifier
                    .offset {
                        IntOffset(
                            x = (callout.x * 42.dp.toPx() * calloutScale).roundToInt(),
                            y = ((callout.y * 42.dp.toPx() - progress * 24.dp.toPx()) * calloutScale).roundToInt(),
                        )
                    }
                    .alpha(alpha),
            )
        }
    }
}

@Composable
internal fun SquishyCaperLoader(
    modifier: Modifier = Modifier,
    onReportSquishes: ((Int, Int) -> Unit)? = null,
) {
    val reduce = reducedMotion()
    val engine = remember { SquishyCaperEngine(reducedMotion = reduce, restsWhenIdle = false) }
    var captionTick by remember { mutableIntStateOf(0) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle


    LaunchedEffect(engine, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            while (true) {
                delay(120L)
                captionTick++
            }
        }
    }

    Column(
        modifier = modifier,
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        SquishyCaperMascot(
            size = 160.dp,
            onReportSquishes = onReportSquishes,
            engine = engine,
        )

        Text(
            text = "Loading your spaces…",
            color = TextMuted,
            fontSize = 12.sp,
            modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        )

        @Suppress("UNUSED_EXPRESSION")
        captionTick
        val caption = engine.subCaption()
        val hintAlpha = engine.hintOpacity()
        Text(
            text = caption ?: "psst — squish me",
            color = if (caption != null) TerracottaBright else TextMuted,
            fontSize = 12.sp,
            modifier = Modifier.alpha(if (caption != null) 1f else hintAlpha),
        )
    }
}

private fun DrawScope.drawSquishyCaper(engine: SquishyCaperEngine, scratch: Path) {
    val scale = min(size.width, size.height) / 200f
    val cx = size.width / 2f
    val cy = size.height / 2f + 4f * scale
    val radius = 52f * scale

    fun mapBody(pt: SquishyPt): Offset {
        val d = engine.deform(pt, 0f)
        return Offset(cx + d.x * radius, cy + d.y * radius)
    }

    fun mapFace(pt: SquishyPt, ex: Float = 0f, ey: Float = 0f): Offset {
        val d = engine.deform(SquishyPt(pt.x + ex, pt.y + ey), 0.09f)
        return Offset(cx + d.x * radius, cy + d.y * radius)
    }

    // 1. Soft ground shadow
    val totalSquish = engine.totalSquish
    val shadowRx = max(20f, (44f + totalSquish * 14f) * (1f + engine.hopY * 0.85f)) * scale
    val shadowRy = max(4f, (8.5f + totalSquish * 2f) * (1f + engine.hopY * 0.65f)) * scale
    val shadowCx = cx + engine.pullX * radius * 0.24f
    val shadowCy = cy + 54f * scale
    val shadowAlpha = max(0.10f, 0.28f + engine.hopY * 0.4f)
    drawOval(
        color = Color.Black.copy(alpha = shadowAlpha),
        topLeft = Offset(shadowCx - shadowRx, shadowCy - shadowRy),
        size = Size(shadowRx * 2f, shadowRy * 2f),
    )

    // 2. Malleable Caper body
    scratch.rewind()
    val bodyStart = mapBody(SquishyCaperEngine.BODY_START)
    scratch.moveTo(bodyStart.x, bodyStart.y)
    for (seg in SquishyCaperEngine.BODY_SEGMENTS) {
        val c1 = mapBody(seg.c1)
        val c2 = mapBody(seg.c2)
        val to = mapBody(seg.to)
        scratch.cubicTo(c1.x, c1.y, c2.x, c2.y, to.x, to.y)
    }
    scratch.close()
    drawPath(scratch, color = CaperGreen)
    drawPath(
        scratch,
        color = Color(0xFF375426),
        style = Stroke(width = 1.5f * scale, join = StrokeJoin.Round),
    )

    // 3. Soft highlights
    scratch.rewind()
    run {
        val s = mapBody(SquishyCaperEngine.TOP_SHINE_START)
        val c1 = mapBody(SquishyCaperEngine.TOP_SHINE_CUBIC.c1)
        val c2 = mapBody(SquishyCaperEngine.TOP_SHINE_CUBIC.c2)
        val to = mapBody(SquishyCaperEngine.TOP_SHINE_CUBIC.to)
        scratch.moveTo(s.x, s.y)
        scratch.cubicTo(c1.x, c1.y, c2.x, c2.y, to.x, to.y)
    }
    drawPath(scratch, color = Color(0x8C7AA85C), style = Stroke(width = 4.2f * scale, cap = StrokeCap.Round))

    scratch.rewind()
    run {
        val s = mapBody(SquishyCaperEngine.SHINE_START)
        val c1 = mapBody(SquishyCaperEngine.SHINE_CUBIC.c1)
        val c2 = mapBody(SquishyCaperEngine.SHINE_CUBIC.c2)
        val to = mapBody(SquishyCaperEngine.SHINE_CUBIC.to)
        scratch.moveTo(s.x, s.y)
        scratch.cubicTo(c1.x, c1.y, c2.x, c2.y, to.x, to.y)
    }
    drawPath(scratch, color = Color(0x6BC0E0A8), style = Stroke(width = 3.1f * scale, cap = StrokeCap.Round))

    // 4. Face
    val tiltDeg = engine.spin * (180f / PI.toFloat()) - 16f
    val gazeX = engine.lookX * 0.165f
    val gazeY = engine.lookY * 0.115f
    val leftEye = mapFace(SquishyCaperEngine.LEFT_EYE, gazeX, gazeY)
    val rightEye = mapFace(SquishyCaperEngine.RIGHT_EYE, gazeX, gazeY)
    val mouth = mapFace(SquishyCaperEngine.MOUTH, gazeX * 0.52f, gazeY * 0.42f)

    val blushAlpha = engine.blushOpacity
    if (blushAlpha > 0.02f) {
        val blush = Color(0xFFEA8383).copy(alpha = blushAlpha)
        val leftCheek = mapFace(SquishyCaperEngine.LEFT_CHEEK, gazeX * 0.3f, gazeY * 0.25f)
        val rightCheek = mapFace(SquishyCaperEngine.RIGHT_CHEEK, gazeX * 0.3f, gazeY * 0.25f)
        withTransform({ rotate(tiltDeg, pivot = leftCheek) }) {
            drawOval(blush, Offset(leftCheek.x - 6.4f * scale, leftCheek.y - 4f * scale), Size(12.8f * scale, 8f * scale))
        }
        withTransform({ rotate(tiltDeg, pivot = rightCheek) }) {
            drawOval(blush, Offset(rightCheek.x - 6.4f * scale, rightCheek.y - 4f * scale), Size(12.8f * scale, 8f * scale))
        }
    }

    val ink = Color(0xFF162111)
    val glint = Color(0xFFF4F4F6)
    val isBlinking = engine.mood == SquishyMood.Idle && engine.blinkProgress > 0.35f
    val eyeScaleY = if (isBlinking) max(0.14f, 1f - engine.blinkProgress * 0.9f) else 1f

    if (engine.mood == SquishyMood.Cool) {
        drawLine(ink, leftEye, rightEye, strokeWidth = 2.3f * scale, cap = StrokeCap.Round)
    }
    val dizzyRecover = engine.dizzyRecovery
    drawSquishyEye(leftEye, engine.mood, true, scale, eyeScaleY, engine.elapsed, engine.dizzySpin, dizzyRecover, tiltDeg, ink, glint, scratch)
    drawSquishyEye(rightEye, engine.mood, false, scale, eyeScaleY, engine.elapsed, engine.dizzySpin, dizzyRecover, tiltDeg, ink, glint, scratch)
    drawSquishyMouth(mouth, engine.mood, scale, tiltDeg, dizzyRecover, ink, scratch)

    // 5. Floating particles
    for (p in engine.particles) {
        val life = (1f - p.age / p.maxAge).coerceIn(0f, 1f)
        val px = cx + p.x * radius
        val py = cy + p.y * radius
        val r = p.size * radius * (0.65f + 0.5f * sin(life * PI.toFloat()))
        withTransform({
            translate(px, py)
            rotate(p.rotation * (180f / PI.toFloat()), pivot = Offset.Zero)
        }) {
            when (p.kind) {
                SquishyParticleKind.Bubble -> drawCircle(
                    color = Color(0xFF7AA85C).copy(alpha = life * 0.85f),
                    radius = r,
                    center = Offset.Zero,
                )
                SquishyParticleKind.Star -> {
                    scratch.rewind()
                    for (i in 0 until 8) {
                        val rad = if (i % 2 == 0) r * 1.15f else r * 0.48f
                        val a = i * (PI.toFloat() / 4f) - PI.toFloat() / 2f
                        if (i == 0) scratch.moveTo(cos(a) * rad, sin(a) * rad) else scratch.lineTo(cos(a) * rad, sin(a) * rad)
                    }
                    scratch.close()
                    drawPath(scratch, color = PinGold.copy(alpha = life))
                }
                SquishyParticleKind.Heart -> {
                    scratch.rewind()
                    scratch.moveTo(0f, r * 0.75f)
                    scratch.cubicTo(-r * 1.2f, 0f, -r * 0.85f, -r * 0.95f, 0f, -r * 0.25f)
                    scratch.cubicTo(r * 0.85f, -r * 0.95f, r * 1.2f, 0f, 0f, r * 0.75f)
                    scratch.close()
                    drawPath(scratch, color = Color(0xFFEB8090).copy(alpha = life))
                }
            }
        }
    }
}

private fun smoothstepUnit(t: Float): Float {
    val c = t.coerceIn(0f, 1f)
    return c * c * (3f - 2f * c)
}

private fun lerpFloat(a: Float, b: Float, t: Float): Float = a + (b - a) * t

private fun DrawScope.drawSquishyEye(
    pt: Offset,
    mood: SquishyMood,
    isLeft: Boolean,
    scale: Float,
    eyeScaleY: Float,
    elapsed: Float,
    dizzySpin: Float,
    dizzyRecover: Float,
    tiltDeg: Float,
    ink: Color,
    glint: Color,
    scratch: Path,
) {
    val stroke = Stroke(width = 3.2f * scale, cap = StrokeCap.Round, join = StrokeJoin.Round)
    val thin = Stroke(width = 2.2f * scale, cap = StrokeCap.Round, join = StrokeJoin.Round)
    withTransform({ translate(pt.x, pt.y) }) {
        when (mood) {
            SquishyMood.Squished -> withTransform({ rotate(tiltDeg, Offset.Zero) }) {
                val dir = if (isLeft) 1f else -1f
                scratch.rewind()
                scratch.moveTo(-4.5f * dir * scale, -3.8f * scale)
                scratch.lineTo(3.2f * dir * scale, 0f)
                scratch.lineTo(-4.5f * dir * scale, 3.8f * scale)
                drawPath(scratch, ink, style = stroke)
            }
            SquishyMood.Happy -> withTransform({ rotate(tiltDeg, Offset.Zero) }) {
                scratch.rewind()
                scratch.moveTo(-4.8f * scale, 1.5f * scale)
                scratch.quadraticTo(0f, -5.5f * scale, 4.8f * scale, 1.5f * scale)
                drawPath(scratch, ink, style = stroke)
            }
            SquishyMood.Stretched -> {
                drawCircle(ink, radius = 5.4f * scale, center = Offset.Zero)
                drawCircle(glint, radius = 1.8f * scale, center = Offset(-1.7f * scale, -1.8f * scale))
            }
            SquishyMood.Dizzy -> {
                val spinDeg = (dizzySpin * (if (isLeft) 1f else -1f)) % 360f
                val spiralAlpha = 1f - smoothstepUnit(dizzyRecover / 0.82f)
                val spiralScale = 1f - 0.35f * dizzyRecover
                if (spiralAlpha > 0.01f) {
                    withTransform({
                        rotate(spinDeg, Offset.Zero)
                        scale(spiralScale, spiralScale, pivot = Offset.Zero)
                    }) {
                        scratch.rewind()
                        val steps = 20
                        for (i in 0..steps) {
                            val t = i.toFloat() / steps
                            val a = t * PI.toFloat() * 3.8f
                            val r = t * 5f * scale
                            if (i == 0) scratch.moveTo(cos(a) * r, sin(a) * r) else scratch.lineTo(cos(a) * r, sin(a) * r)
                        }
                        drawPath(scratch, ink.copy(alpha = spiralAlpha), style = thin)
                    }
                }
                val normalAlpha = smoothstepUnit((dizzyRecover - 0.22f) / 0.78f)
                if (normalAlpha > 0.01f) {
                    withTransform({ rotate(tiltDeg, Offset.Zero) }) {
                        val ry = 4.4f * (0.45f + 0.55f * normalAlpha) * scale
                        drawOval(
                            ink.copy(alpha = normalAlpha),
                            topLeft = Offset(-4.4f * scale, -ry),
                            size = Size(8.8f * scale, ry * 2f),
                        )
                    }
                }
            }
            SquishyMood.Yay -> withTransform({ rotate(tiltDeg, Offset.Zero) }) {
                drawCircle(ink, radius = 5.8f * scale, center = Offset(0f, 0.2f * scale))
                drawCircle(glint, radius = 2f * scale, center = Offset(-1.9f * scale, -1.8f * scale))
                drawCircle(glint, radius = 1f * scale, center = Offset(1.9f * scale, 1.7f * scale))
            }
            SquishyMood.Cool -> withTransform({ rotate(tiltDeg, Offset.Zero) }) {
                // Sunglasses lens; the bridge between the lenses is drawn with the face.
                scratch.rewind()
                scratch.moveTo(-6.4f * scale, -3.2f * scale)
                scratch.lineTo(6.4f * scale, -3.2f * scale)
                scratch.cubicTo(6.4f * scale, 2.4f * scale, 4.2f * scale, 4.6f * scale, 0f, 4.6f * scale)
                scratch.cubicTo(-4.2f * scale, 4.6f * scale, -6.4f * scale, 2.4f * scale, -6.4f * scale, -3.2f * scale)
                scratch.close()
                drawPath(scratch, ink)
                scratch.rewind()
                scratch.moveTo(-4.2f * scale, -1.8f * scale)
                scratch.lineTo(-2.4f * scale, -1.8f * scale)
                scratch.lineTo(-3.6f * scale, 1.6f * scale)
                scratch.lineTo(-4.8f * scale, 1.6f * scale)
                scratch.close()
                drawPath(scratch, glint)
            }
            SquishyMood.Blep, SquishyMood.Wink -> if (isLeft) {
                drawCircle(ink, radius = 5f * scale, center = Offset.Zero)
                drawCircle(glint, radius = 1.5f * scale, center = Offset(-1.4f * scale, -1.5f * scale))
            } else {
                withTransform({ rotate(tiltDeg, Offset.Zero) }) {
                    scratch.rewind()
                    scratch.moveTo(-4.5f * scale, 0.5f * scale)
                    scratch.quadraticTo(0f, -4.5f * scale, 4.5f * scale, 0.5f * scale)
                    drawPath(scratch, ink, style = stroke)
                }
            }
            SquishyMood.Worried -> withTransform({ rotate(tiltDeg, Offset.Zero) }) {
                drawCircle(ink, radius = 3.6f * scale, center = Offset(0f, 0.8f * scale))
                scratch.rewind()
                if (isLeft) {
                    scratch.moveTo(-5f * scale, -4.5f * scale); scratch.lineTo(3.5f * scale, -6.8f * scale)
                } else {
                    scratch.moveTo(-3.5f * scale, -6.8f * scale); scratch.lineTo(5f * scale, -4.5f * scale)
                }
                drawPath(scratch, ink, style = thin)
            }
            SquishyMood.Love -> withTransform({ rotate(tiltDeg, Offset.Zero) }) {
                val r = 5.6f * scale
                val cy = 0.4f * scale
                scratch.rewind()
                scratch.moveTo(0f, cy + r * 0.75f)
                scratch.cubicTo(-r * 1.2f, cy, -r * 0.85f, cy - r * 0.95f, 0f, cy - r * 0.25f)
                scratch.cubicTo(r * 0.85f, cy - r * 0.95f, r * 1.2f, cy, 0f, cy + r * 0.75f)
                scratch.close()
                drawPath(scratch, Color(0xFFEB8090))
                drawPath(scratch, ink, style = Stroke(width = 1.2f * scale, join = StrokeJoin.Round))
            }
            SquishyMood.Starry -> withTransform({
                rotate(tiltDeg + sin(elapsed * 8f) * 10f, Offset.Zero)
            }) {
                scratch.rewind()
                for (i in 0 until 8) {
                    val rad = if (i % 2 == 0) 6.2f * scale else 2.7f * scale
                    val a = i * (PI.toFloat() / 4f) - PI.toFloat() / 2f
                    if (i == 0) scratch.moveTo(cos(a) * rad, sin(a) * rad) else scratch.lineTo(cos(a) * rad, sin(a) * rad)
                }
                scratch.close()
                drawPath(scratch, PinGold)
                drawPath(scratch, ink, style = Stroke(width = 1.2f * scale, join = StrokeJoin.Round))
            }
            SquishyMood.Smug -> withTransform({ rotate(tiltDeg, Offset.Zero) }) {
                scratch.rewind()
                scratch.moveTo(-4.8f * scale, -1.2f * scale)
                scratch.lineTo(4.8f * scale, -1.2f * scale)
                scratch.quadraticTo(0f, 7.2f * scale, -4.8f * scale, -1.2f * scale)
                scratch.close()
                drawPath(scratch, ink)
                scratch.rewind()
                scratch.moveTo(-5.4f * scale, -1.4f * scale)
                scratch.lineTo(5.4f * scale, -1.4f * scale)
                drawPath(scratch, ink, style = thin)
            }
            SquishyMood.Shy -> withTransform({ rotate(tiltDeg, Offset.Zero) }) {
                scratch.rewind()
                scratch.moveTo(-4.2f * scale, -0.8f * scale)
                scratch.quadraticTo(0f, 3.6f * scale, 4.2f * scale, -0.8f * scale)
                drawPath(scratch, ink, style = stroke)
            }
            SquishyMood.Giggle -> withTransform({ rotate(tiltDeg, Offset.Zero) }) {
                val dir = if (isLeft) 1f else -1f
                scratch.rewind()
                scratch.moveTo(-4.6f * dir * scale, -3.2f * scale)
                scratch.lineTo(3.2f * dir * scale, 0.4f * scale)
                scratch.lineTo(-4.6f * dir * scale, 3.8f * scale)
                drawPath(scratch, ink, style = stroke)
            }
            SquishyMood.Surprised -> withTransform({ rotate(tiltDeg, Offset.Zero) }) {
                drawCircle(ink, radius = 5.2f * scale, center = Offset(0f, 0.6f * scale))
                drawCircle(glint, radius = 1.9f * scale, center = Offset(-1.6f * scale, -1.1f * scale))
                scratch.rewind()
                scratch.moveTo(-4.4f * scale, -6.6f * scale)
                scratch.quadraticTo(0f, -9.2f * scale, 4.4f * scale, -6.6f * scale)
                drawPath(scratch, ink, style = thin)
            }
            SquishyMood.Sleepy -> withTransform({ rotate(tiltDeg, Offset.Zero) }) {
                scratch.rewind()
                scratch.moveTo(-4.6f * scale, 0.2f * scale)
                scratch.quadraticTo(0f, 4.4f * scale, 4.6f * scale, 0.2f * scale)
                drawPath(scratch, ink, style = thin)
                scratch.rewind()
                scratch.moveTo(-4.4f * scale, -2.6f * scale)
                scratch.lineTo(4.4f * scale, -2.6f * scale)
                drawPath(scratch, ink, style = thin)
            }
            SquishyMood.Idle -> withTransform({ rotate(tiltDeg, Offset.Zero) }) {
                val ry = 4.4f * eyeScaleY * scale
                drawOval(ink, topLeft = Offset(-4.4f * scale, -ry), size = Size(8.8f * scale, ry * 2f))
            }
        }
    }
}

private fun DrawScope.drawSquishyMouth(
    pt: Offset,
    mood: SquishyMood,
    scale: Float,
    tiltDeg: Float,
    dizzyRecover: Float,
    ink: Color,
    scratch: Path,
) {
    val stroke = Stroke(width = 3.2f * scale, cap = StrokeCap.Round, join = StrokeJoin.Round)
    val thin = Stroke(width = 2.3f * scale, cap = StrokeCap.Round, join = StrokeJoin.Round)
    withTransform({
        translate(pt.x, pt.y)
        rotate(tiltDeg, Offset.Zero)
    }) {
        when (mood) {
            SquishyMood.Squished -> drawOval(
                ink,
                topLeft = Offset(-3.1f * scale, -1.4f * scale),
                size = Size(6.2f * scale, 4.8f * scale),
            )
            SquishyMood.Stretched -> drawOval(
                ink,
                topLeft = Offset(-4.2f * scale, -3.9f * scale),
                size = Size(8.4f * scale, 10.8f * scale),
            )
            SquishyMood.Happy, SquishyMood.Love, SquishyMood.Starry -> {
                scratch.rewind()
                scratch.moveTo(-7.5f * scale, -1.2f * scale)
                scratch.quadraticTo(0f, 8.5f * scale, 7.5f * scale, -1.2f * scale)
                drawPath(scratch, ink, style = stroke)
            }
            SquishyMood.Blep -> {
                scratch.rewind()
                scratch.moveTo(-6.5f * scale, -0.5f * scale)
                scratch.quadraticTo(0f, 4.5f * scale, 6.5f * scale, -0.5f * scale)
                drawPath(scratch, ink, style = stroke)
                scratch.rewind()
                scratch.moveTo(-2.6f * scale, 1.8f * scale)
                scratch.cubicTo(-3.2f * scale, 8.8f * scale, 3.8f * scale, 8.8f * scale, 3.2f * scale, 1.8f * scale)
                scratch.close()
                drawPath(scratch, Color(0xFFE87282))
                drawPath(scratch, ink, style = Stroke(width = 1.8f * scale, join = StrokeJoin.Round))
            }
            SquishyMood.Dizzy -> {
                scratch.rewind()
                scratch.moveTo(lerpFloat(-7.5f, -6.4f, dizzyRecover) * scale, lerpFloat(1f, -0.4f, dizzyRecover) * scale)
                scratch.quadraticTo(
                    lerpFloat(-3.8f, -3.2f, dizzyRecover) * scale,
                    lerpFloat(-3f, 2.4f, dizzyRecover) * scale,
                    0f,
                    lerpFloat(1f, 2.2f, dizzyRecover) * scale,
                )
                scratch.quadraticTo(
                    lerpFloat(3.8f, 3.2f, dizzyRecover) * scale,
                    lerpFloat(5f, 2.0f, dizzyRecover) * scale,
                    lerpFloat(7.5f, 6.4f, dizzyRecover) * scale,
                    lerpFloat(1f, -1.2f, dizzyRecover) * scale,
                )
                val mouthStyle = Stroke(
                    width = lerpFloat(2.3f, 3.2f, dizzyRecover) * scale,
                    cap = StrokeCap.Round,
                    join = StrokeJoin.Round,
                )
                drawPath(scratch, ink, style = mouthStyle)
            }
            SquishyMood.Worried -> {
                scratch.rewind()
                scratch.moveTo(-5.5f * scale, 3.2f * scale)
                scratch.quadraticTo(0f, -2.5f * scale, 5.5f * scale, 3.2f * scale)
                drawPath(scratch, ink, style = thin)
            }
            SquishyMood.Yay -> {
                scratch.rewind()
                scratch.moveTo(-7.8f * scale, -1.6f * scale)
                scratch.lineTo(7.8f * scale, -1.6f * scale)
                scratch.quadraticTo(0f, 12.4f * scale, -7.8f * scale, -1.6f * scale)
                scratch.close()
                drawPath(scratch, ink)
                drawOval(
                    Color(0xFFE87282),
                    topLeft = Offset(-3.2f * scale, 2f * scale),
                    size = Size(6.4f * scale, 3.2f * scale),
                )
            }
            SquishyMood.Wink -> {
                scratch.rewind()
                scratch.moveTo(-6.6f * scale, -1.2f * scale)
                scratch.lineTo(7.2f * scale, -2.6f * scale)
                scratch.quadraticTo(1.6f * scale, 9.6f * scale, -6.6f * scale, -1.2f * scale)
                scratch.close()
                drawPath(scratch, ink)
            }
            SquishyMood.Smug, SquishyMood.Cool -> {
                scratch.rewind()
                scratch.moveTo(-5.5f * scale, 1.6f * scale)
                scratch.quadraticTo(1.2f * scale, 3.8f * scale, 6.8f * scale, -2.2f * scale)
                drawPath(scratch, ink, style = stroke)
            }
            SquishyMood.Shy -> {
                scratch.rewind()
                scratch.moveTo(-5.4f * scale, 0.4f * scale)
                scratch.quadraticTo(-2.7f * scale, 3.8f * scale, 0f, 0.6f * scale)
                scratch.quadraticTo(2.7f * scale, 3.8f * scale, 5.4f * scale, 0.4f * scale)
                drawPath(scratch, ink, style = thin)
            }
            SquishyMood.Giggle -> {
                scratch.rewind()
                scratch.moveTo(-7.2f * scale, -1.2f * scale)
                scratch.lineTo(7.2f * scale, -1.2f * scale)
                scratch.quadraticTo(0f, 10.2f * scale, -7.2f * scale, -1.2f * scale)
                scratch.close()
                drawPath(scratch, ink)
            }
            SquishyMood.Surprised -> drawOval(
                ink,
                topLeft = Offset(-3.4f * scale, -2.5f * scale),
                size = Size(6.8f * scale, 8.2f * scale),
            )
            SquishyMood.Sleepy -> drawOval(
                ink,
                topLeft = Offset(-2.8f * scale, -1.5f * scale),
                size = Size(5.6f * scale, 6.6f * scale),
                style = thin,
            )
            SquishyMood.Idle -> {
                scratch.rewind()
                scratch.moveTo(-6.4f * scale, -0.4f * scale)
                scratch.quadraticTo(0f, 5.2f * scale, 6.4f * scale, -1.2f * scale)
                drawPath(scratch, ink, style = stroke)
            }
        }
    }
}
