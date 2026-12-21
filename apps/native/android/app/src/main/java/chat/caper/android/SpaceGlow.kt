package chat.caper.android

import android.content.Context
import android.graphics.Bitmap
import android.graphics.RuntimeShader
import android.os.Build
import androidx.annotation.RequiresApi
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import androidx.core.graphics.drawable.toBitmap
import androidx.core.graphics.scale
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import chat.caper.android.model.Picture
import chat.caper.android.model.Space
import chat.caper.android.ui.SurfaceSidebar
import coil3.asDrawable
import coil3.request.SuccessResult
import coil3.request.allowHardware
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.acos
import kotlin.math.atan2
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.sign
import kotlin.math.sin
import kotlin.math.sqrt
import kotlin.random.Random

/**
 * The selected space's liquid glow in the space rail, a line-for-line port of
 * `apps/native/client/src/space_glow.rs` (keep them in step): a plate in the
 * sidebar's colour that melts out of the sidebar around the selected tile,
 * rimmed in the space icon's own colours. Switching spaces flows the plate to
 * the new tile on a spring, coating each tile it passes and picking up its
 * colours; on arrival a faint glint, different every time, flickers along the
 * rim. Tiles cast soft shadows on the light.
 *
 * [shade] is the reference shader; [GLOW_SHADER] runs the same math on the GPU
 * (Android 13+). Coordinates are the rail's points (dp), y down, scrolled with
 * the tiles.
 */
internal object SpaceGlow {
    /** An RGB colour with channels in 0..1. */
    data class Rgb(val r: Float, val g: Float, val b: Float) {
        operator fun get(i: Int) = when (i) { 0 -> r; 1 -> g; else -> b }
    }

    /** Monogram tiles and icons without a clear colour glow in Caper green. */
    val DEFAULT_COLORS: Pair<Rgb, Rgb> = Rgb(0x77 / 255f, 0xa6 / 255f, 0x59 / 255f) to Rgb(0x4c / 255f, 0xc9 / 255f, 0x70 / 255f)

    /** How far above and below the plate the glow reaches, in points: the band drawn. */
    const val REACH = 150f

    /** How far past the rail's edge, into the sidebar, the rim's line spills as a soft halo, in points. */
    const val SPILL = 16f

    /** How far the cell's ends may part beyond its resting length, and how far they may squash together, in points. */
    const val STRETCH = 40f
    const val SQUASH = 9f

    /** How deep and tall the waist a stretched cell pinches is, in points; how far it bulges per point it squashes. */
    private const val WAIST = 12f
    private const val WAIST_SPREAD = 16f
    private const val BULGE = 1f

    /**
     * How far a stretched cell swells out at its middle on a long jump, in points, and the glide spans
     * over which it turns from dividing (a waist, between neighbours) to round (a swelling, further). A
     * waist held all the way down a long jump reads as two lobes, an "M", travelling.
     */
    private const val SWELL = 7f
    private const val ROUND_FROM = 60f
    private const val ROUND_TO = 110f

    /**
     * Momentum: the cell's weight leans toward where it is going. Its lean chases the glide's speed,
     * eased into -1..1 by [LEAN_SPEED] points per second, on a damped spring (angular frequency,
     * damping ratio), so it builds up as the cell sets off, still leans forward as it brakes into the
     * tile, and wobbles back once before resting. Leaning, the swelling moves [LEAN_SHIFT] of the way
     * to the leading end, which swells [HEAD] points more, the waist slides back, and the trailing
     * end tapers in by [TAPER].
     */
    private const val LEAN_W = 16f
    private const val LEAN_Z = 0.5f
    private const val LEAN_SPEED = 300f
    private const val LEAN_SHIFT = 0.45f
    private const val HEAD = 4f
    private const val TAPER = 8f

    /**
     * How the cell's ends chase its centre: angular frequency in radians per second, damping ratio, and
     * seconds ahead. The leading end is quick, chases where the centre will be a moment on, and
     * overshoots a little; the trailing end lags, then snaps in after it. The leading end never
     * reaches more than [REACH_AHEAD] points ahead: on a long jump it would otherwise race ahead early,
     * then stall while the cell folds in behind it.
     */
    private val LEAD = floatArrayOf(34f, 0.35f, 0.06f)
    private const val REACH_AHEAD = 20f
    private val TRAIL = floatArrayOf(14f, 0.42f, 0f)

    /** Balanced seam conduit half-thickness (dp) and band margin (dp). */
    const val VEIN_THICK = 2.2f
    const val NAV_MARGIN = 26f

    /** One frame's inputs for the unified liquid navigation glow across rail, channels, and DMs. */
    class NavFrame(
        val railWidth: Float,
        val totalWidth: Float = railWidth + 220f,
        val stageHeight: Float,
        /** Top of the active row's list: the space header's bottom, or the direct messages' top. */
        val headerHeight: Float,
        /** Bottom of the active row's list, so a row scrolled out of it never glows over the other. */
        val rowBottom: Float = stageHeight,
        val railTop: Float = 0f,
        val railBottom: Float = stageHeight,
        val tileHalf: Float,
        val tileRadius: Float,
        val tiles: FloatArray,
        val spaceX: Float,
        val spaceY: Float,
        val spaceUpper: Float,
        val spaceLower: Float,
        val spaceRound: Float,
        val spaceLean: Float,
        val spacePresence: Float,
        val rowX: Float,
        val rowY: Float,
        val rowHalfW: Float,
        val rowHalfH: Float,
        val rowRadius: Float,
        val rowUpper: Float,
        val rowLower: Float,
        val rowRound: Float,
        val rowLean: Float,
        val rowPresence: Float,
        val sinceSelect: Float,
        val seed: Float,
        val time: Float,
        val colors: Pair<Rgb, Rgb>,
        val sidebar: Rgb,
        val pillFill: Rgb,
    )

    /** One frame's inputs. */
    class Frame(
        /** The rail's width, its right edge meeting the sidebar. */
        val railWidth: Float,
        /** Half a tile's side and its corner radius. */
        val tileHalf: Float,
        val tileRadius: Float,
        /** Every space tile's centre y, top to bottom; tiles sit centred in the rail. */
        val tiles: FloatArray,
        /** The cell's centre and its velocity (points per second), from [Spring]; [upper] and [lower] below complete it. */
        val y: Float,
        val velocity: Float,
        /** Seconds since the selection changed, for the glint that runs along the rim on arrival. */
        val sinceSelect: Float,
        /** A free-running clock in seconds, for the glow's slow drift and breathing. */
        val time: Float,
        /** The two glow colours where the plate is now, from [colorsAt]. */
        val colors: Pair<Rgb, Rgb>,
        /** The sidebar's colour, which the plate is filled with. */
        val sidebar: Rgb,
        /**
         * Where the cell's ends are: its top edge sits a tab's half-height above [upper] and its bottom
         * edge as far below [lower]. Both meet [y] at rest.
         */
        val upper: Float = y,
        val lower: Float = y,
        /** How round the stretched cell is, from [Spring]: 0 pinches a waist, as between neighbours; 1 swells out, as on a long jump. */
        val round: Float = 0f,
        /**
         * A random number in 0..1 drawn at each selection change, so each arrival's glint starts
         * somewhere else, runs its own way and speed, and breaks up differently.
         */
        val seed: Float = 0f,
        /** Which way and how far the cell's weight leans, from [Spring]: -1 fully up the rail, 1 fully down, 0 even. */
        val lean: Float = 0f,
    )

    /**
     * The liquid's motion toward the selected tile. Its centre glides eased out: it leaves at speed and
     * settles without overshoot, longer for longer trips (about 0.28 s to the next tile, at most
     * 0.42 s). A new target mid-flight starts a new glide from where it is, keeping its speed when it
     * already heads that way. Its two ends chase the centre on damped springs ([LEAD] and [TRAIL]), held
     * within [STRETCH] and [SQUASH] of each other, and it settles once they rest on it.
     */
    class Spring private constructor(start: Float) {
        var y = start
            private set
        var velocity = 0f
            private set
        /** The cell's ends: see [Frame.upper]. */
        var upper = start
            private set
        var lower = start
            private set
        /** How round the stretched cell is: see [Frame.round]. */
        var round = 0f
            private set
        /** Its momentum's lean: see [Frame.lean]. */
        var lean = 0f
            private set
        private var leanVelocity = 0f
        private var upperVelocity = 0f
        private var lowerVelocity = 0f
        private var from = start
        var to = start
            private set
        private var startVelocity = 0f
        private var elapsed = 0f
        private var duration = 0f
        private var leadWScale = 1f
        private var trailWScale = 1f
        private var dampScale = 1f
        private var leanBias = 0f

        /** Translates the entire spring by [delta] points (1:1 scroll lock with no lag). */
        fun shift(delta: Float) {
            y += delta
            upper += delta
            lower += delta
            from += delta
            to += delta
        }

        /** Advances [dt] seconds toward [target]. Returns false once settled. */
        fun step(target: Float, dt: Float, seed: Float? = null): Boolean {
            if (target != to) {
                val span = target - y
                val baseDuration = min(0.24f + abs(span) * 0.0008f, 0.42f)
                if (seed != null) {
                    val s1 = hash(seed * 73.1f, 1.3f)
                    val s2 = hash(seed * 41.7f, 5.9f)
                    val s3 = hash(seed * 19.3f, 11.7f)
                    val s4 = hash(seed * 61.9f, 17.1f)
                    val s5 = hash(seed * 29.3f, 23.7f)
                    duration = baseDuration * (0.95f + 0.10f * s1)
                    leadWScale = 0.93f + 0.14f * s2
                    trailWScale = 0.92f + 0.16f * s3
                    dampScale = 0.94f + 0.14f * s4
                    leanBias = (s5 - 0.5f) * 0.14f
                } else {
                    duration = baseDuration
                    leadWScale = 1f
                    trailWScale = 1f
                    dampScale = 1f
                    leanBias = 0f
                }
                // Leaves at twice the average speed (an ease-out), or faster if it is already moving
                // that way; three times is the most that never overshoots.
                val average = abs(span / duration)
                val toward = velocity * sign(span)
                startVelocity = sign(span) * toward.coerceIn(2f * average, 3f * average)
                from = y
                to = target
                // Never less round within a chain of glides, so a waist does not pop in on a cell still stretched.
                round = max(smoothstep(ROUND_FROM, ROUND_TO, abs(span)), round)
                elapsed = 0f
            }
            // At most 1/30 s a step, so a frame the app was too busy to draw slows the glide rather
            // than making it jump.
            val step = dt.coerceIn(0f, 1f / 30f)
            if (elapsed < duration) {
                elapsed = min(elapsed + step, duration)
                val t = elapsed / duration
                // A cubic from (from, startVelocity) to (to, at rest).
                val span = to - from
                val (t2, t3) = t * t to t * t * t
                y = from + span * (3f * t2 - 2f * t3) + startVelocity * duration * (t3 - 2f * t2 + t)
                velocity = span * (6f * t - 6f * t2) / duration + startVelocity * (3f * t2 - 4f * t + 1f)
            }
            // The ends, in steps of at most 1/240 s so every frame rate moves them alike.
            val down = to >= from
            val leadW = LEAD[0] * leadWScale
            val leadZ = LEAD[1] * dampScale
            val trailW = TRAIL[0] * trailWScale
            val trailZ = TRAIL[1] * dampScale
            val upW = if (down) trailW else leadW
            val upZ = if (down) trailZ else leadZ
            val upA = if (down) 0f else LEAD[2]
            val lowW = if (down) leadW else trailW
            val lowZ = if (down) leadZ else trailZ
            val lowA = if (down) LEAD[2] else 0f
            val steps = max(1f, ceil(step * 240f))
            val h = step / steps
            repeat(steps.toInt()) {
                upperVelocity += (upW * upW * (y + (velocity * upA).coerceIn(-REACH_AHEAD, REACH_AHEAD) - upper) - 2f * upZ * upW * upperVelocity) * h
                upper += upperVelocity * h
                lowerVelocity += (lowW * lowW * (y + (velocity * lowA).coerceIn(-REACH_AHEAD, REACH_AHEAD) - lower) - 2f * lowZ * lowW * lowerVelocity) * h
                lower += lowerVelocity * h
                val speedFactor = velocity / (abs(velocity) + LEAN_SPEED)
                val toward = speedFactor + leanBias * abs(speedFactor)
                leanVelocity += (LEAN_W * LEAN_W * (toward - lean) - 2f * LEAN_Z * LEAN_W * leanVelocity) * h
                lean += leanVelocity * h
                // The leading end drags the trailing one along past the stretch it holds, and pushes it
                // back past the squash.
                val length = (lower - upper).coerceIn(-SQUASH, STRETCH)
                if (length != lower - upper) {
                    if (down) { upper = lower - length; upperVelocity = lowerVelocity }
                    else { lower = upper + length; lowerVelocity = upperVelocity }
                }
            }
            val still = { p: Float, v: Float -> abs(p - y) < 0.15f && abs(v) < 4f }
            if (elapsed >= duration && still(upper, upperVelocity) && still(lower, lowerVelocity) &&
                abs(lean) < 0.04f && abs(leanVelocity) < 0.6f
            ) {
                y = target; velocity = 0f; upper = target; lower = target; upperVelocity = 0f; lowerVelocity = 0f
                from = target; startVelocity = 0f; elapsed = 0f; duration = 0f; round = 0f; lean = 0f; leanVelocity = 0f
                leadWScale = 1f; trailWScale = 1f; dampScale = 1f; leanBias = 0f
                return false
            }
            return true
        }

        companion object {
            fun at(y: Float) = Spring(y)
        }
    }

    /** Critically-damped 1D follower for smooth horizontal/size/presence/colour transitions. */
    class Follow private constructor(start: Float) {
        var value = start
            private set
        private var velocity = 0f
        var to = start
            private set

        fun snap(v: Float) {
            value = v
            to = v
            velocity = 0f
        }

        fun step(target: Float, dt: Float, omega: Float, zeta: Float): Boolean {
            to = target
            val step = dt.coerceIn(0f, 1f / 30f)
            val steps = max(1f, ceil(step * 240f))
            val h = step / steps
            repeat(steps.toInt()) {
                velocity += (omega * omega * (target - value) - 2f * zeta * omega * velocity) * h
                value += velocity * h
            }
            if (abs(target - value) < 0.002f && abs(velocity) < 0.02f) {
                snap(target)
                return false
            }
            return true
        }

        companion object {
            fun at(v: Float) = Follow(v)
        }
    }

    /** The rows of the rail a frame draws, in points: [REACH] around the cell. */
    fun band(f: Frame): Pair<Float, Float> = min(f.y, f.upper) - REACH to max(f.y, f.lower) + REACH

    /**
     * The glow colours at plate position [y], blending between the two nearest
     * tiles so a moving plate takes on each icon it passes.
     */
    fun colorsAt(tiles: FloatArray, colors: List<Pair<Rgb, Rgb>>, y: Float): Pair<Rgb, Rgb> {
        val count = min(tiles.size, colors.size)
        if (count == 0) return DEFAULT_COLORS
        if (y <= tiles[0]) return colors[0]
        for (i in 1 until count) {
            if (y <= tiles[i]) {
                val span = max(tiles[i] - tiles[i - 1], 1f)
                val m = smoothstep(0f, 1f, (y - tiles[i - 1]) / span)
                val mix3 = { a: Rgb, b: Rgb -> Rgb(mix(a[0], b[0], m), mix(a[1], b[1], m), mix(a[2], b[2], m)) }
                return mix3(colors[i - 1].first, colors[i].first) to mix3(colors[i - 1].second, colors[i].second)
            }
        }
        return colors[count - 1]
    }

    /**
     * The two strongest hues in an icon's pixels (Android's non-premultiplied
     * ARGB, as `Bitmap.getPixels` returns them; any size, 32x32 or smaller is
     * plenty), brightened to glow. Null for grey icons.
     */
    fun iconColors(argb: IntArray): Pair<Rgb, Rgb>? {
        val bins = 12
        val weight = FloatArray(bins)
        val sum = Array(bins) { FloatArray(3) }
        for (px in argb) {
            if (((px ushr 24) and 0xff) < 128) continue
            val rgb = Rgb(((px shr 16) and 0xff) / 255f, ((px shr 8) and 0xff) / 255f, (px and 0xff) / 255f)
            val (h, s, v) = hsv(rgb)
            if (s < 0.25f || v < 0.2f) continue
            val bin = min((h * bins).toInt(), bins - 1)
            val w = s * v
            weight[bin] += w
            for (c in 0 until 3) sum[bin][c] += rgb[c] * w
        }
        // Like Rust's `max_by`, the last of equal weights wins.
        var top = 0
        for (b in 0 until bins) if (weight[b] >= weight[top]) top = b
        // At least one percent of the icon's pixels must be colourful.
        if (weight[top] < 0.01f * argb.size) return null
        var second = -1
        for (b in 0 until bins) {
            val apart = abs(b - top)
            if (min(apart, bins - apart) >= 2 && weight[b] >= 0.15f * weight[top] && (second < 0 || weight[b] >= weight[second])) second = b
        }
        val glow = { bin: Int, lift: Float ->
            val w = weight[bin]
            val (h, s, v) = hsv(Rgb(sum[bin][0] / w, sum[bin][1] / w, sum[bin][2] / w))
            rgbFromHsv(h, s.coerceIn(0.5f, 0.9f), min(max(v, 0.85f) + lift, 1f))
        }
        val first = glow(top, 0f)
        return first to if (second < 0) glow(top, 0.15f) else glow(second, 0f)
    }

    /**
     * One point's premultiplied colour: the shader. [tiles] are the ones near the plate. Points past the
     * rail's edge (`px > railWidth`) are the spill: the edge's light carried into the sidebar. [pixel] is
     * a device pixel's size in points, which the rim's line never gets thinner than.
     */
    fun shade(f: Frame, tiles: FloatArray, px: Float, py: Float, pixel: Float = 0f): FloatArray {
        val beyond = px - f.railWidth
        if (beyond <= 0f) return shadeRail(f, tiles, px, py, pixel).copyOf(4)
        val edge = shadeRail(f, tiles, f.railWidth, py, pixel)
        // The line's own falloff, then a long soft halo that is gone by SPILL, measured from the line
        // itself so the halo wraps round the tab's corners, where the line curves away from the edge.
        val x = soft(sqrt(beyond * beyond + edge[8] * edge[8]), pixel)
        val s = edge[4] * (0.45f * exp(-x / 1.3f) + 0.55f * exp(-x / 6f)) * (1f - smoothstep(SPILL - 6f, SPILL, x))
        return floatArrayOf(edge[5] * s, edge[6] * s, edge[7] * s, s)
    }

    /** |x| rounded off within a device pixel of zero, so a line no thinner than a pixel stays smooth. */
    private fun soft(x: Float, pixel: Float) = sqrt(x * x + pixel * pixel) - pixel

    /** The rail's colour at a point, then the rim line's strength, the light's colour, and the distance to the line there. */
    private fun shadeRail(f: Frame, tiles: FloatArray, px: Float, py: Float, pixel: Float): FloatArray {
        val w = f.railWidth
        val h = f.tileHalf
        val cx = w * 0.5f
        val qx = px - cx
        val qy = py - f.y
        // The cell: the resting tab, from just inside the rail's left edge out under the sidebar (its
        // right side reaching far under it, so near the rail only its top, bottom and left edges
        // count), spanning its two ends. Stretched, it pinches a waist in at its middle, as a cell does
        // dividing; squashed, it bulges.
        val length = f.lower - f.upper
        val halfW = (w + 44f) * 0.5f
        val halfH = max(h + 5f + length * 0.5f, h)
        val by = (f.upper + f.lower) * 0.5f
        val dy = py - by
        val across = dy / halfH
        // Moving, its weight leans ahead: the swelling peaks toward the leading end, the waist slides
        // back toward the trailing one, and the trailing end tapers in. Leaning never swells the rim
        // further out than a long jump's round drop does.
        val lean = f.lean.coerceIn(-1f, 1f)
        val peak = LEAN_SHIFT * lean
        val u = (across - peak) / if (across > peak) 1f - peak else 1f + peak
        val waistAt = dy + 0.3f * lean * max(halfH - h - 5f, 0f)
        val bulge = BULGE * max(-length, 0f) + min(SWELL * smoothstep(6f, STRETCH, length) * f.round + HEAD * abs(lean), SWELL)
        val plate = sdBox(px - 6f - halfW, dy, halfW, halfH, f.tileRadius + 2f) +
            WAIST * smoothstep(6f, STRETCH, length) * (1f - f.round) * exp(-(waistAt / WAIST_SPREAD) * (waistAt / WAIST_SPREAD)) -
            bulge * max(1f - u * u, 0f) +
            TAPER * abs(lean) * smoothstep(0f, 1f, -across * (if (lean < 0f) -1f else 1f))
        // Away from the plate and the rail's edge nothing is drawn (exact: every
        // term below is zero there).
        if (plate > 16f && px < w - 12f) return FloatArray(9)
        var shadow = 1f
        for (t in tiles) {
            // Every other tile casts a soft shadow on the light, from slightly above; those the cell
            // covers do not.
            val away = max(abs(t - by) - max(halfH - h - 5f, 0f), 0f) / 22f
            val other = 1f - exp(-away * away)
            val s = sdBox(px - cx - 1f, py - t - 3f, h, h, f.tileRadius)
            shadow = min(shadow, 1f - 0.7f * other * exp(-max(s, 0f) / 5f))
        }
        val d = smin(plate, w - px, 9f)
        val fill = 1f - smoothstep(-0.5f, 0.5f, d)
        val t = f.time
        val n = fbm(px * 0.05f + t * 0.14f, py * 0.05f - t * 0.1f)
        val angle = atan2(qy, qx)
        val m = (0.5f + 0.5f * sin(angle + t * 0.5f) + (n - 0.5f) * 1.2f).coerceIn(0f, 1f)
        val (a, b) = f.colors
        val c = Rgb(mix(a[0], b[0], m), mix(a[1], b[1], m), mix(a[2], b[2], m))
        val nearPlate = smoothstep(16f, -2f, plate)
        // The rim keeps glowing along the rail's edge, fading away from the plate.
        val along = abs(py - f.y)
        val trailOff = exp(-along / 70f) * (1f - smoothstep(REACH * 0.6f, REACH, along))
        val edge = max(nearPlate, trailOff * smoothstep(w - 12f, w - 1f, px))
        val breathe = 0.85f + 0.15f * sin(t * 1.3f)
        // The plate's inner light fades out before the rail's edge, so the plate meets the
        // sidebar in its exact colour; the rim's thin line stays.
        val blend = 1f - smoothstep(w - 20f, w - 1f, px)
        val inner = if (d < 0f) max(blend, smoothstep(-2f, 0f, d)) else 1f
        val wash = fill * nearPlate * (0.12f + 0.3f * n) * breathe * shadow * exp(-sqrt(qx * qx + qy * qy) / 52f) * blend
        val strength = edge * 0.95f * breathe * mix(1f, shadow, 0.6f)
        val rim = exp(-soft(d, pixel) / 1.3f) * strength * inner
        val haze = if (d >= 0f) exp(-d / 10f) * nearPlate * 0.45f * breathe * shadow else 0f
        // The arrival glint: from the selection's seed it starts anywhere round the plate and runs
        // either way at its own speed, a soft, wide patch broken up by noise along the rim, so it
        // flickers rather than sliding round as one clean highlight.
        val glintAt = f.seed * 2f * PI.toFloat() +
            (if (f.seed < 0.5f) -1f else 1f) * (2.4f + 2f * fract(f.seed * 7.31f)) * f.sinceSelect
        val off = atan2(sin(angle - glintAt), cos(angle - glintAt))
        val g = py * 0.09f + px * 0.05f + f.seed * 37f + f.sinceSelect * 0.8f
        val gi = floor(g)
        val gt = g - gi
        val grain = mix(hash(gi, 7f), hash(gi + 1f, 7f), gt * gt * (3f - 2f * gt))
        val glint = exp(-off * off * 1.5f) * (0.35f + 0.65f * smoothstep(0.2f, 0.75f, grain)) * smoothstep(0f, 0.15f, f.sinceSelect) *
            (1f - smoothstep(0.3f, GLINT_DONE, f.sinceSelect)) * nearPlate
        // Inside the plate by the rail's edge, the halo the spill carries on past it, so the light wraps
        // round the tab's corners without a seam at the edge.
        val bend = if (d < 0f) {
            val x = soft(d, pixel)
            strength * 0.55f * exp(-x / 6f) * (1f - smoothstep(SPILL - 6f, SPILL, x)) * (1f - blend)
        } else 0f
        // The glint mostly brightens the rim in its own colours, with only a touch of white.
        val light = wash + rim + haze + bend + glint * (rim * 0.5f + haze * 0.4f)
        val white = glint * rim * 0.3f
        val alpha = (fill + light + white).coerceIn(0f, 1f)
        // The light covers the plate rather than adding to it, so it still shows on
        // light themes' near-white sidebars.
        val cover = 1f - min(light, 1f)
        val channel = { i: Int -> min(f.sidebar[i] * fill * cover + c[i] * light + white, alpha) }
        return floatArrayOf(channel(0), channel(1), channel(2), alpha, strength, c[0], c[1], c[2], d)
    }

    private fun sdBox(x: Float, y: Float, halfW: Float, halfH: Float, r: Float): Float {
        val qx = abs(x) - halfW + r
        val qy = abs(y) - halfH + r
        val outside = sqrt(max(qx, 0f) * max(qx, 0f) + max(qy, 0f) * max(qy, 0f))
        return outside + min(max(qx, qy), 0f) - r
    }

    private fun smin(a: Float, b: Float, k: Float): Float {
        val h = (0.5f + 0.5f * (b - a) / k).coerceIn(0f, 1f)
        return mix(b, a, h) - k * h * (1f - h)
    }

    private fun mix(a: Float, b: Float, t: Float) = a + (b - a) * t

    private fun fract(x: Float) = x - floor(x)

    private fun smoothstep(e0: Float, e1: Float, x: Float): Float {
        val t = ((x - e0) / (e1 - e0)).coerceIn(0f, 1f)
        return t * t * (3f - 2f * t)
    }

    private fun hash(x: Float, y: Float): Float {
        val v = sin(x * 127.1f + y * 311.7f) * 43758.547f
        return v - floor(v)
    }

    private fun noise(x: Float, y: Float): Float {
        val ix = floor(x)
        val iy = floor(y)
        val fx = x - ix
        val fy = y - iy
        val ux = fx * fx * (3f - 2f * fx)
        val uy = fy * fy * (3f - 2f * fy)
        val top = mix(hash(ix, iy), hash(ix + 1f, iy), ux)
        val bottom = mix(hash(ix, iy + 1f), hash(ix + 1f, iy + 1f), ux)
        return mix(top, bottom, uy)
    }

    /** Three octaves of value noise: the glow's slow colour drift. */
    private fun fbm(x0: Float, y0: Float): Float {
        var x = x0
        var y = y0
        var v = 0f
        var a = 0.5f
        repeat(3) {
            v += a * noise(x, y)
            x = x * 2.03f + 1.7f
            y = y * 2.03f + 9.2f
            a *= 0.5f
        }
        return v
    }

    private fun hsv(rgb: Rgb): Triple<Float, Float, Float> {
        val (r, g, b) = rgb
        val high = max(max(r, g), b)
        val low = min(min(r, g), b)
        val delta = high - low
        val h = when {
            delta == 0f -> 0f
            high == r -> ((g - b) / delta).mod(6f) / 6f
            high == g -> ((b - r) / delta + 2f) / 6f
            else -> ((r - g) / delta + 4f) / 6f
        }
        return Triple(h, if (high == 0f) 0f else delta / high, high)
    }

    private fun rgbFromHsv(h: Float, s: Float, v: Float): Rgb {
        val k = { n: Float ->
            val k = (n + h * 6f).mod(6f)
            v - v * s * min(k, 4f - k).coerceIn(0f, 1f)
        }
        return Rgb(k(5f), k(3f), k(1f))
    }

    private fun sdSeg(px: Float, py: Float, ax: Float, ay: Float, bx: Float, by: Float): Float {
        val pax = px - ax
        val pay = py - ay
        val bax = bx - ax
        val bay = by - ay
        val h = ((pax * bax + pay * bay) / max(bax * bax + bay * bay, 1e-6f)).coerceIn(0f, 1f)
        val dx = pax - bax * h
        val dy = pay - bay * h
        return sqrt(dx * dx + dy * dy)
    }

    private fun sdQuadCurve(px: Float, py: Float, ax: Float, ay: Float, bx: Float, by: Float, cx: Float, cy: Float): Float {
        val ax2 = bx - ax; val ay2 = by - ay
        val bx2 = ax - 2f * bx + cx; val by2 = ay - 2f * by + cy
        val cx2 = ax2 * 2f; val cy2 = ay2 * 2f
        val dx = ax - px; val dy = ay - py
        val bb = bx2 * bx2 + by2 * by2
        if (bb < 1e-5f) return sdSeg(px, py, ax, ay, cx, cy)
        val kk = 1f / bb
        val kx = kk * (ax2 * bx2 + ay2 * by2)
        val ky = kk * (2f * (ax2 * ax2 + ay2 * ay2) + dx * bx2 + dy * by2) / 3f
        val kz = kk * (dx * ax2 + dy * ay2)
        val p = ky - kx * kx
        val p3 = p * p * p
        val q = kx * (2f * kx * kx - 3f * ky) + kz
        var h = q * q + 4f * p3
        val res = if (h >= 0f) {
            h = sqrt(h)
            val x0 = (h - q) * 0.5f; val x1 = (-h - q) * 0.5f
            val uv0 = sign(x0) * abs(x0).pow(1f / 3f)
            val uv1 = sign(x1) * abs(x1).pow(1f / 3f)
            val t = (uv0 + uv1 - kx).coerceIn(0f, 1f)
            val rx = dx + (cx2 + bx2 * t) * t
            val ry = dy + (cy2 + by2 * t) * t
            rx * rx + ry * ry
        } else {
            val z = sqrt(-p)
            val v = acos((q / (p * z * 2f)).coerceIn(-1f, 1f)) / 3f
            val m = cos(v); val n = sin(v) * 1.7320508f
            val t0 = ((m + m) * z - kx).coerceIn(0f, 1f)
            val t1 = ((-n - m) * z - kx).coerceIn(0f, 1f)
            val rx0 = dx + (cx2 + bx2 * t0) * t0; val ry0 = dy + (cy2 + by2 * t0) * t0
            val rx1 = dx + (cx2 + bx2 * t1) * t1; val ry1 = dy + (cy2 + by2 * t1) * t1
            min(rx0 * rx0 + ry0 * ry0, rx1 * rx1 + ry1 * ry1)
        }
        return sqrt(res)
    }

    private fun deformedBodySDF(
        px: Float, py: Float, cx: Float, baseHW: Float, baseHH: Float,
        upper: Float, lower: Float, round: Float, lean: Float, radius: Float, pinchMax: Float,
    ): Float {
        val len = lower - upper
        val halfH = max(baseHH + len * 0.5f, baseHH * 0.85f)
        val by = (upper + lower) * 0.5f
        val extraH = max(halfH - baseHH, 0f)
        val stretched = smoothstep(6f, STRETCH, len)
        val pinch = pinchMax * stretched * (1f - round)
        val tilt = lean.coerceIn(-1f, 1f)
        val bulgeVal = 0.7f * max(-len, 0f) + min(5f * stretched * round + 3f * abs(tilt), 5f)
        val dy = py - by
        val across = dy / max(halfH, 1f)
        val peak = LEAN_SHIFT * tilt
        val u = (across - peak) / if (across > peak) 1f - peak else 1f + peak
        val sp = (dy + 0.3f * tilt * extraH) / WAIST_SPREAD
        val behind = if (tilt < 0f) across else -across
        val tap = 5.5f * abs(tilt) * smoothstep(0f, 1f, behind)
        return sdBox(px - cx, dy, baseHW, halfH, radius) + pinch * exp(-(sp * sp)) - bulgeVal * max(1f - u * u, 0f) + tap
    }

    /** Tight vertical band `(top, bottom)` in stage dp touched in slice `xStart..xEnd`. */
    fun navBand(f: NavFrame, xStart: Float, xEnd: Float): Pair<Float, Float>? {
        val railTop = f.railTop
        val railBottom = if (f.railBottom > 0f) min(f.railBottom, f.stageHeight) else f.stageHeight
        val rowBottom = if (f.rowBottom > 0f) min(f.rowBottom, f.stageHeight) else f.stageHeight
        val spPres = f.spacePresence.coerceIn(0f, 1f)
        val rowPres = f.rowPresence.coerceIn(0f, 1f)
        val ys = f.spaceY
        val yc = f.rowY
        val offTop = max(railTop + f.tileHalf * 0.25f - ys, 0f)
        val offBot = max(ys - (railBottom - f.tileHalf * 0.25f), 0f)
        val spOff = max(offTop, offBot)
        val spOffBot = offBot > offTop
        val spOffFrac = smoothstep(0f, f.tileHalf * 2f, spOff)
        val spBodyVis = 1f - smoothstep(f.tileHalf * 1.35f, f.tileHalf * 2.45f, spOff)

        val rOffTop = max(f.headerHeight + 8f - yc, 0f)
        val rOffBot = max(yc - (rowBottom - 8f), 0f)
        val rowOff = max(rOffTop, rOffBot)
        val rowOffBot = rOffBot > rOffTop
        val rowOffFrac = smoothstep(0f, 44f, rowOff)
        val rowBodyVis = 1f - smoothstep(22f, 52f, rowOff)
        val activeOffFrac = max(spOffFrac, rowOffFrac)

        var top = Float.POSITIVE_INFINITY
        var bottom = Float.NEGATIVE_INFINITY
        fun include(y0: Float, y1: Float, x0: Float, x1: Float) {
            if (x1 > xStart && x0 < xEnd) { top = min(top, y0); bottom = max(bottom, y1) }
        }
        val hasFooter = railBottom < f.stageHeight - 1f
        if (spPres > 0.005f && spBodyVis > 0.005f) {
            val spHW = mix(6f, f.tileHalf + 2.5f, spPres)
            val spHH = mix(6f, f.tileHalf + 2.5f, spPres)
            val halfH = max(spHH + (f.spaceLower - f.spaceUpper) * 0.5f, spHH * 0.85f)
            val by = (f.spaceUpper + f.spaceLower) * 0.5f
            val y0 = by - halfH - 8f - NAV_MARGIN
            val y1 = if (hasFooter) min(by + halfH + 8f + NAV_MARGIN, railBottom) else by + halfH + 8f + NAV_MARGIN
            if (y0 < y1) {
                include(y0, y1, f.spaceX - spHW - 8f - NAV_MARGIN, f.spaceX + spHW + 8f + NAV_MARGIN)
            }
        }
        if (rowPres > 0.005f && rowBodyVis > 0.005f) {
            val rHW = mix(8f, f.rowHalfW, rowPres)
            val rHH = mix(8f, f.rowHalfH, rowPres)
            val halfH = max(rHH + (f.rowLower - f.rowUpper) * 0.5f, rHH * 0.85f)
            val by = (f.rowUpper + f.rowLower) * 0.5f
            include(max(by - halfH - 8f - NAV_MARGIN, f.headerHeight - 4f), min(by + halfH + 8f + NAV_MARGIN, rowBottom + 4f), f.rowX - rHW - 8f - NAV_MARGIN, f.rowX + rHW + 8f + NAV_MARGIN)
        }
        val pairVis = spPres * rowPres
        val bridgeVis = smoothstep(0.15f, 0.62f, pairVis)
        if (bridgeVis > 0.005f && (spBodyVis > 0.005f || rowBodyVis > 0.005f)) {
            val vDist = abs(ys - yc)
            val dir = if (yc >= ys) 1f else -1f
            val gooU = ((vDist - 4f) / 200f).coerceIn(0f, 1f)
            val goo = 1f - gooU
            val gooSoft = goo * goo
            val farTight = smoothstep(60f, 230f, vDist)
            val baseTurn = min(vDist * 0.45f, mix(14f, 5.5f, farTight))
            val turn = mix(baseTurn, min(max(vDist * 0.45f, 10f), 15f), activeOffFrac)
            val yMidS = ys + dir * turn
            val yMidC = yc - dir * turn

            val spEdgeY = if (spOffBot) railBottom - 2f else railTop + 2f
            val spTailDir = if (spOffBot) 1f else -1f
            val spAvail = max((spEdgeY - yMidC) * spTailDir, 0f)
            val yClampedMidS = if (spOffBot) min(yMidS, spEdgeY) else max(yMidS, spEdgeY)
            val yVeinA = if (spOffFrac > 0.001f) mix(yClampedMidS, yMidC + spTailDir * spAvail, spOffFrac) else yMidS
            val spRoom = if (spOffFrac > 0.001f) mix(1f, smoothstep(4f, 28f, spAvail), spOffFrac) else 1f

            val rowEdgeY = if (rowOffBot) rowBottom - 2f else f.headerHeight + 2f
            val rowTailDir = if (rowOffBot) 1f else -1f
            val rowAvail = max((rowEdgeY - yMidS) * rowTailDir, 0f)
            val yClampedMidC = if (rowOffBot) min(yMidC, rowEdgeY) else max(yMidC, rowEdgeY)
            val yVeinB = if (rowOffFrac > 0.001f) mix(yClampedMidC, yMidS + rowTailDir * rowAvail, rowOffFrac) else yMidC
            val rowRoom = if (rowOffFrac > 0.001f) mix(1f, smoothstep(4f, 28f, rowAvail), rowOffFrac) else 1f

            val spHW = mix(6f, f.tileHalf + 2.5f, spPres)
            val rHW = mix(8f, f.rowHalfW, rowPres)
            val xLeftRaw = f.spaceX + spHW - 4f
            val xRightRaw = f.rowX - rHW + 5f
            val seamX = (f.railWidth - 0.5f).coerceIn(min(xLeftRaw, xRightRaw), max(xLeftRaw, xRightRaw))
            val elbowTuck = smoothstep(0.05f, 0.65f, spOffFrac)
            val xLeft = mix(xLeftRaw, seamX, elbowTuck)
            val yElbowS = if (spOffBot) min(ys, railBottom - 3f) else max(ys, railTop + 3f)
            val yElbowMidS = if (spOffBot) min(yMidS, railBottom - 3f) else max(yMidS, railTop + 3f)
            val rowElbowTuck = smoothstep(0.05f, 0.65f, rowOffFrac)
            val xRight = mix(xRightRaw, seamX, rowElbowTuck)
            val yElbowC = if (rowOffBot) min(yc, rowBottom - 3f) else max(yc, f.headerHeight + 3f)
            val yElbowMidC = if (rowOffBot) min(yMidC, rowBottom - 3f) else max(yMidC, f.headerHeight + 3f)

            val drawSpaceBend = spBodyVis > 0.01f && elbowTuck < 0.99f && rowRoom > 0.01f
            val drawRowBend = rowBodyVis > 0.01f && rowElbowTuck < 0.99f && spRoom > 0.01f
            val drawVein = (vDist > turn * 1.98f || activeOffFrac > 0.01f) && spRoom > 0.01f && rowRoom > 0.01f && abs(yVeinA - yVeinB) > 0.5f
            var by0 = Float.POSITIVE_INFINITY
            var by1 = Float.NEGATIVE_INFINITY
            if (drawVein) { by0 = min(by0, min(yVeinA, yVeinB)); by1 = max(by1, max(yVeinA, yVeinB)) }
            if (drawSpaceBend) { by0 = min(by0, min(yElbowS, yElbowMidS)); by1 = max(by1, max(yElbowS, yElbowMidS)) }
            if (drawRowBend) { by0 = min(by0, min(yElbowC, yElbowMidC)); by1 = max(by1, max(yElbowC, yElbowMidC)) }
            if (by0 <= by1) {
                val pad = mix(VEIN_THICK, 9.2f, gooSoft) * bridgeVis * spRoom * rowRoom + NAV_MARGIN
                include(by0 - pad, by1 + pad, min(xLeft, seamX) - pad, max(xRight, seamX) + pad)
            }
        }
        val minY = if (xStart < f.railWidth) min(railTop, 0f) else 0f
        val maxY = f.stageHeight
        val lo = max(top, minY)
        val hi = min(bottom, maxY)
        return if (hi > lo) lo to hi else null
    }

    /** Reference CPU shade for the unified navigation glow (matches `space_glow.rs::shade_nav`). */
    fun shadeNav(f: NavFrame, px: Float, py: Float, pixel: Float = 0.5f): FloatArray {
        val railTop = f.railTop
        val railBottom = if (f.railBottom > 0f) min(f.railBottom, f.stageHeight) else f.stageHeight
        val rowBottom = if (f.rowBottom > 0f) min(f.rowBottom, f.stageHeight) else f.stageHeight
        val hasFooter = railBottom < f.stageHeight - 1f
        val spPres = f.spacePresence.coerceIn(0f, 1f)
        val rowPres = f.rowPresence.coerceIn(0f, 1f)
        val ys = f.spaceY
        val yc = f.rowY

        // Off-screen progression relative to each element's actual scroll viewport.
        val offTop = max(railTop + f.tileHalf * 0.25f - ys, 0f)
        val offBot = max(ys - (railBottom - f.tileHalf * 0.25f), 0f)
        val spOff = max(offTop, offBot)
        val spOffBot = offBot > offTop
        val spOffFrac = smoothstep(0f, f.tileHalf * 2f, spOff)
        val spExtra = max(spOff - f.tileHalf * 1.5f, 0f)
        val spFar = spExtra / (spExtra + 180f)
        val spBodyVis = 1f - smoothstep(f.tileHalf * 1.35f, f.tileHalf * 2.45f, spOff)
        val spVanish = (1f - spBodyVis).let { g -> (NAV_MARGIN + 8f) * g * g * g }

        val railBotMask = if (hasFooter) {
            1f - smoothstep(railBottom - mix(8f, 16f, spOffFrac), railBottom, py)
        } else {
            mix(1f, 1f - smoothstep(f.stageHeight - 14f, f.stageHeight, py), smoothstep(0f, 12f, offBot))
        }
        val railTopMask = mix(1f, smoothstep(railTop, railTop + 14f, py), smoothstep(0f, 12f, offTop))
        val railViewMask = railTopMask * railBotMask

        val rOffTop = max(f.headerHeight + 8f - yc, 0f)
        val rOffBot = max(yc - (rowBottom - 8f), 0f)
        val rowOff = max(rOffTop, rOffBot)
        val rowOffBot = rOffBot > rOffTop
        val rowOffFrac = smoothstep(0f, 44f, rowOff)
        val rowExtra = max(rowOff - 36f, 0f)
        val rowFar = rowExtra / (rowExtra + 180f)
        val rowBodyVis = 1f - smoothstep(22f, 52f, rowOff)
        val activeOffFrac = max(spOffFrac, rowOffFrac)
        val farMax = max(spFar * spOffFrac, rowFar * rowOffFrac)
        val rowBelowFoot = if (hasFooter) smoothstep(railBottom - 14f, railBottom + 4f, yc) * (1f - spOffFrac) else 0f

        val spHW = mix(6f, f.tileHalf + 2.5f, spPres)
        val spHH = mix(6f, f.tileHalf + 2.5f, spPres)
        val spRad = mix(5f, f.tileRadius + 2f, spPres)
        val rHW = mix(8f, f.rowHalfW, rowPres)
        val rHH = mix(8f, f.rowHalfH, rowPres)
        val rRad = mix(5f, f.rowRadius, rowPres)

        val dRow = if (rowPres > 0.005f) {
            // A retracting pill keeps sinking inward until its haze is gone, rather than popping off.
            val gone = 1f - rowPres * rowBodyVis
            deformedBodySDF(px, py, f.rowX, rHW, rHH, f.rowUpper, f.rowLower, f.rowRound, f.rowLean, rRad, 6.5f * rowPres) +
                (NAV_MARGIN + 8f) * gone * gone * gone
        } else 1e5f
        var dSpace = 1e5f
        var d = dRow
        var dPath = 1e5f
        var hasBridgeHere = false
        var spAlong = 0f; var rowAlong = 0f; var alongMax = 0f
        var tailFade = 1f; var gooSoftVal = 0f
        val xLeftRaw = f.spaceX + spHW - 4f
        val xRightRaw = f.rowX - rHW + 5f
        val seamX = (f.railWidth - 0.5f).coerceIn(min(xLeftRaw, xRightRaw), max(xLeftRaw, xRightRaw))

        if (spPres > 0.005f) {
            dSpace = deformedBodySDF(px, py, f.spaceX, spHW, spHH, f.spaceUpper, f.spaceLower, f.spaceRound, f.spaceLean, spRad, 9f * spPres) +
                spVanish
            d = dSpace
            val pairVis = spPres * rowPres
            if (pairVis > 0.005f) {
                val bridgeVis = smoothstep(0.15f, 0.62f, pairVis)
                if (bridgeVis > 0.005f && (spBodyVis > 0.005f || rowBodyVis > 0.005f)) {
                    hasBridgeHere = true
                    val vDist = abs(ys - yc)
                    val dir = if (yc >= ys) 1f else -1f
                    val gooU = ((vDist - 4f) / 200f).coerceIn(0f, 1f)
                    val goo = 1f - gooU
                    val gooSoft = goo * goo
                    gooSoftVal = gooSoft
                    val farTight = smoothstep(60f, 230f, vDist)
                    val baseTurn = min(vDist * 0.45f, mix(14f, 5.5f, farTight))
                    val turn = mix(baseTurn, min(max(vDist * 0.45f, 10f), 15f), activeOffFrac)
                    val yMidS = ys + dir * turn
                    val yMidC = yc - dir * turn

                    val spEdgeY = if (spOffBot) railBottom - 2f else railTop + 2f
                    val spTailDir = if (spOffBot) 1f else -1f
                    val spAvail = max((spEdgeY - yMidC) * spTailDir, 0f)
                    val yClampedMidS = if (spOffBot) min(yMidS, spEdgeY) else max(yMidS, spEdgeY)
                    val yVeinA = if (spOffFrac > 0.001f) mix(yClampedMidS, yMidC + spTailDir * spAvail, spOffFrac) else yMidS
                    val spRoom = if (spOffFrac > 0.001f) mix(1f, smoothstep(4f, 28f, spAvail), spOffFrac) else 1f

                    val rowEdgeY = if (rowOffBot) rowBottom - 2f else f.headerHeight + 2f
                    val rowTailDir = if (rowOffBot) 1f else -1f
                    val rowAvail = max((rowEdgeY - yMidS) * rowTailDir, 0f)
                    val yClampedMidC = if (rowOffBot) min(yMidC, rowEdgeY) else max(yMidC, rowEdgeY)
                    val yVeinB = if (rowOffFrac > 0.001f) mix(yClampedMidC, yMidS + rowTailDir * rowAvail, rowOffFrac) else yMidC
                    val rowRoom = if (rowOffFrac > 0.001f) mix(1f, smoothstep(4f, 28f, rowAvail), rowOffFrac) else 1f

                    if (spOffFrac > 0.001f && rowBodyVis > 0.01f) {
                        val span = max(abs(yVeinA - yc), 1f)
                        spAlong = ((py - yc) * spTailDir / span).coerceIn(0f, 1f)
                    }
                    if (rowOffFrac > 0.001f && spBodyVis > 0.01f) {
                        val span = max(abs(yVeinB - ys), 1f)
                        rowAlong = ((py - ys) * rowTailDir / span).coerceIn(0f, 1f)
                    }
                    alongMax = max(spAlong * spOffFrac, rowAlong * rowOffFrac)

                    val spWStart = mix(0.50f, 0.12f, spFar)
                    val spW = mix(1f, mix(0.92f, 0.58f, spFar) * max(0f, 1f - smoothstep(spWStart, 1f, spAlong)).pow(mix(0.85f, 1.45f, spFar)), spOffFrac)
                    val rowWStart = mix(0.50f, 0.12f, rowFar)
                    val rowW = mix(1f, mix(0.92f, 0.58f, rowFar) * max(0f, 1f - smoothstep(rowWStart, 1f, rowAlong)).pow(mix(0.85f, 1.45f, rowFar)), rowOffFrac)
                    val conduitThick = mix(VEIN_THICK, 9.2f, gooSoft) * bridgeVis * spW * rowW * spRoom * rowRoom

                    val elbowTuck = smoothstep(0.05f, 0.65f, spOffFrac)
                    val xLeft = mix(xLeftRaw, seamX, elbowTuck)
                    val yElbowS = if (spOffBot) min(ys, railBottom - 3f) else max(ys, railTop + 3f)
                    val yElbowMidS = if (spOffBot) min(yMidS, railBottom - 3f) else max(yMidS, railTop + 3f)

                    val rowElbowTuck = smoothstep(0.05f, 0.65f, rowOffFrac)
                    val xRight = mix(xRightRaw, seamX, rowElbowTuck)
                    val yElbowC = if (rowOffBot) min(yc, rowBottom - 3f) else max(yc, f.headerHeight + 3f)
                    val yElbowMidC = if (rowOffBot) min(yMidC, rowBottom - 3f) else max(yMidC, f.headerHeight + 3f)

                    if (spBodyVis > 0.01f && elbowTuck < 0.99f && rowRoom > 0.01f) {
                        dPath = min(dPath, sdQuadCurve(px, py, xLeft, yElbowS, seamX, yElbowS, seamX, yElbowMidS))
                    }
                    if (rowBodyVis > 0.01f && rowElbowTuck < 0.99f && spRoom > 0.01f) {
                        dPath = min(dPath, sdQuadCurve(px, py, seamX, yElbowMidC, seamX, yElbowC, xRight, yElbowC))
                    }
                    if ((vDist > turn * 1.98f || activeOffFrac > 0.01f) && spRoom > 0.01f && rowRoom > 0.01f && abs(yVeinA - yVeinB) > 0.5f) {
                        dPath = min(dPath, sdSeg(px, py, seamX, yVeinA, seamX, yVeinB))
                    }
                    val dBridge = dPath - conduitThick
                    val kJoin = mix(mix(7.5f, 4.2f, farTight), 12.5f, gooSoft) * pairVis * spRoom * rowRoom + 0.01f
                    val dWithSpace = if (spBodyVis > 0.005f) smin(dSpace, dBridge, kJoin) else dBridge
                    d = smin(dRow, dWithSpace, kJoin)

                    val spFade = if (spOffFrac > 0.001f) {
                        val fadeStart = mix(0.62f, 0.10f, spFar)
                        val tCurve = 1f - smoothstep(fadeStart, 1f, spAlong)
                        val featherSpan = mix(18f, 52f, spFar)
                        val edgeFeather = if (spOffBot) {
                            1f - smoothstep(railBottom - featherSpan, railBottom - 1f, py)
                        } else {
                            smoothstep(railTop + 1f, railTop + featherSpan, py)
                        }
                        val distGain = mix(1f, mix(1f, 0.58f, spFar), smoothstep(0f, 0.35f, spAlong))
                        mix(1f, max(0f, tCurve).pow(mix(0.82f, 1.65f, spFar)) * distGain, spOffFrac) * edgeFeather * spRoom
                    } else 1f
                    val rowFade = if (rowOffFrac > 0.001f) {
                        val fadeStart = mix(0.62f, 0.10f, rowFar)
                        val tCurve = 1f - smoothstep(fadeStart, 1f, rowAlong)
                        val featherSpan = mix(18f, 52f, rowFar)
                        val edgeFeather = if (rowOffBot) {
                            1f - smoothstep(rowBottom - featherSpan, rowBottom - 1f, py)
                        } else {
                            smoothstep(f.headerHeight + 1f, f.headerHeight + featherSpan, py)
                        }
                        val distGain = mix(1f, mix(1f, 0.58f, rowFar), smoothstep(0f, 0.35f, rowAlong))
                        mix(1f, max(0f, tCurve).pow(mix(0.82f, 1.65f, rowFar)) * distGain, rowOffFrac) * edgeFeather * rowRoom
                    } else 1f
                    tailFade = spFade * rowFade
                } else {
                    d = smin(dRow, dSpace, 6f * pairVis + 0.01f)
                }
            } else if (rowPres > 0.005f) {
                d = min(dRow, dSpace)
            }
        }
        if (d > NAV_MARGIN) return FloatArray(4)

        val lum = 0.299f * f.sidebar.r + 0.587f * f.sidebar.g + 0.114f * f.sidebar.b
        val isLight = if (lum > 0.55f) 1f else 0f
        val fill = 1f - smoothstep(-0.5f, 0.5f, d)
        val t = f.time
        val n = fbm(px * 0.042f + t * 0.14f, py * 0.042f - t * 0.1f)

        val nearRow = 1f - smoothstep(0.5f, 10f, dRow)
        val nearSpace = 1f - smoothstep(0.5f, 10f, dSpace)
        val outsideBodies = 1f - max(nearRow * rowBodyVis, nearSpace * spBodyVis)
        val onPath = 1f - smoothstep(2.5f, 11f, dPath)
        val veinCore = if (hasBridgeHere) onPath * outsideBodies * (1f - gooSoftVal) else 0f

        var bridgeMask = 1f
        if (hasBridgeHere && activeOffFrac > 0.001f && tailFade < 0.999f) {
            val onBridge = 1f - smoothstep(4f, 24f, dPath)
            val nearRowBody = 1f - smoothstep(3f, 16f, dRow)
            val nearSpaceBody = 1f - smoothstep(3f, 16f, dSpace)
            val protectBodies = max(
                nearRowBody * rowBodyVis * (1f - rowOffFrac),
                nearSpaceBody * spBodyVis * railViewMask * (1f - spOffFrac),
            )
            bridgeMask = mix(1f, tailFade, onBridge * (1f - protectBodies))
        }
        val pairVis = spPres * rowPres
        val cx = mix(f.rowX, (f.spaceX + f.rowX) * 0.5f, pairVis * 0.5f)
        val cy = mix(f.rowY, (f.spaceY + f.rowY) * 0.5f, pairVis * 0.5f)
        val angle = atan2((py - cy) * 0.9f, (px - cx) * 0.55f)
        val m = (0.5f + 0.5f * sin(angle + t * 0.52f) + (n - 0.5f) * 0.58f).coerceIn(0f, 1f)
        val (a, b) = f.colors
        val c = Rgb(mix(a.r, b.r, m), mix(a.g, b.g, m), mix(a.b, b.b, m))
        val rimColor = if (isLight > 0.5f) {
            val cl = 0.299f * c.r + 0.587f * c.g + 0.114f * c.b
            Rgb(((c.r - cl) * 1.25f + cl * 0.58f).coerceIn(0f, 1f),
                ((c.g - cl) * 1.25f + cl * 0.58f).coerceIn(0f, 1f),
                ((c.b - cl) * 1.25f + cl * 0.58f).coerceIn(0f, 1f))
        } else c

        var shadow = 1f
        if (px < f.railWidth + 12f && spPres > 0.05f) {
            val spBy = (f.spaceUpper + f.spaceLower) * 0.5f
            val spExtra = max(max(spHH + (f.spaceLower - f.spaceUpper) * 0.5f, spHH * 0.85f) - spHH, 0f)
            val rcx = f.railWidth * 0.5f
            for (ty in f.tiles) {
                if (abs(ty - f.spaceY) >= 120f) continue
                val away = max(abs(ty - spBy) - spExtra, 0f) / 22f
                val other = (1f - exp(-away * away)) * spPres
                val s = sdBox(px - rcx - 1f, py - ty - 3f, f.tileHalf, f.tileHalf, f.tileRadius)
                shadow = min(shadow, 1f - 0.55f * other * exp(-max(s, 0f) / 5f))
            }
        }

        val inRail = 1f - smoothstep(f.railWidth - 6f, f.railWidth + 8f, px)
        val baseT = smoothstep(f.railWidth - 4f, f.railWidth + 10f, px)
        val baseFill = Rgb(mix(f.sidebar.r, f.pillFill.r, baseT), mix(f.sidebar.g, f.pillFill.g, baseT), mix(f.sidebar.b, f.pillFill.b, baseT))
        val breathe = 0.86f + 0.14f * sin(t * 1.3f)
        val leftGlow = exp(-max(px - (f.rowX - f.rowHalfW), 0f) / 100f)
        val wash = fill * mix(0.122f + 0.045f * n + 0.10f * leftGlow, 0.215f + 0.11f * n, inRail) * breathe * mix(1f, 0.85f, isLight) * shadow
        val dRim = mix(d, max(d, 0f), veinCore * 0.92f)
        val rim = if (d < -8.5f) 0f else exp(-soft(dRim, pixel) / mix(1.2f, 1.35f, isLight)) * mix(0.94f, 1.0f, isLight) * breathe * mix(1f, shadow, 0.5f)
        val haze = if (d >= 0f) {
            val nSoft = smoothstep(0.18f, 0.82f, n)
            val hazeTaper = mix(1f, 1f - mix(0.58f, 0.80f, farMax) * smoothstep(mix(0.10f, 0f, farMax), 0.9f, alongMax), onPath * outsideBodies)
            val hazeReach = mix(15.5f, 22.0f, nSoft) * hazeTaper
            val hazeWindow = 1f - smoothstep(hazeReach * 0.22f, hazeReach, d)
            val hazeEdge = smoothstep(0f, 8f, px) * (1f - smoothstep(f.totalWidth - 8f, f.totalWidth, px))
            exp(-d / (mix(6.5f, 8.5f, nSoft) * hazeTaper)) * hazeWindow * hazeWindow * mix(0.65f, 1.0f, nSoft) *
                mix(0.36f, 0.30f, isLight) * breathe * shadow * hazeEdge
        } else 0f

        val glintAt = f.seed * 2f * PI.toFloat() + (if (f.seed < 0.5f) -1f else 1f) * (2.4f + 2f * fract(f.seed * 7.31f)) * f.sinceSelect
        val off = atan2(sin(angle - glintAt), cos(angle - glintAt))
        val g = py * 0.08f + px * 0.04f + f.seed * 37f + f.sinceSelect * 0.8f
        val gi = floor(g); val gt = g - gi
        val gn = mix(hash(gi, 7f), hash(gi + 1f, 7f), gt * gt * (3f - 2f * gt))
        val gFade = smoothstep(0f, 0.13f, f.sinceSelect) * (1f - smoothstep(0.3f, GLINT_DONE, f.sinceSelect))
        val glint = exp(-off * off * 1.6f) * (0.35f + 0.65f * smoothstep(0.2f, 0.75f, gn)) * gFade

        val light = wash + rim + haze + glint * (rim * 0.55f + haze * 0.4f)
        val white = glint * rim * mix(0.36f, 0.16f, isLight)
        val alpha = (fill * mix(0.95f, 1f, inRail) + light + white).coerceIn(0f, 1f)
        val cover = 1f - min(light, 1f)
        val railMask = if (railViewMask < 0.999f) {
            val onSidebar = smoothstep(f.railWidth - 2f, f.railWidth + 2f, px)
            val keepRow = if (rowPres > 0.005f) (1f - smoothstep(4f, NAV_MARGIN, dRow)) * onSidebar else 0f
            val onSeam = 1f - smoothstep(4f, 15f, abs(px - seamX))
            val aboveRowFoot = if (rowBelowFoot > 0f) 1f - smoothstep(yc - 2f, yc + 12f, py) else 0f
            val keepDownConduit = if (hasBridgeHere) {
                onSeam * rowBelowFoot * aboveRowFoot * onSidebar * pairVis
            } else 0f
            mix(railViewMask, 1f, max(keepRow, keepDownConduit))
        } else 1f
        // Rows stay inside their own list: nothing glows over the header or a neighbouring list.
        // Beside the rail, a space keeps its seam to the row; a DM, with no seam, clips there too.
        val sidebarMask = if (py < f.headerHeight + 4f || py > rowBottom - 4f) {
            val dSeam = min(dSpace, dPath)
            val rowDominates = 1f - smoothstep(dSeam - 6f, dSeam + 6f, dRow)
            val inSidebar = smoothstep(f.railWidth + 2.5f, f.railWidth + 7f, px)
            val inList = smoothstep(f.headerHeight - 1f, f.headerHeight + 4f, py) * (1f - smoothstep(rowBottom - 4f, rowBottom + 1f, py))
            mix(1f, inList, mix(1f, inSidebar, spPres) * rowDominates)
        } else 1f
        val mask = sidebarMask * bridgeMask * railMask
        if (mask < 0.002f) return FloatArray(4)
        return floatArrayOf(
            min(baseFill.r * fill * cover + rimColor.r * light + white, alpha) * mask,
            min(baseFill.g * fill * cover + rimColor.g * light + white, alpha) * mask,
            min(baseFill.b * fill * cover + rimColor.b * light + white, alpha) * mask,
            alpha * mask,
        )
    }
}

/** Seconds after a selection change when the rim's arrival glint has faded out. */
private const val GLINT_DONE = 0.95f

/** Tiles the GPU shader takes; only tiles within `REACH + 60` of the plate count, which a 58dp tile pitch keeps to eight. */
private const val MAX_TILES = 12

/** Where empty tile slots sit: so far away that they neither coat nor shade. */
private const val FAR = -100_000f

/**
 * [SpaceGlow.shade] for the GPU, in AGSL. Keep it in step with the Kotlin above
 * (and so with `space_glow.rs`): the names follow it, camel-cased.
 */
private val GLOW_SHADER = """
uniform float density;
uniform float railWidth;
uniform float tileHalf;
uniform float tileRadius;
uniform float tiles[$MAX_TILES];
uniform float plateY;
uniform float upper;
uniform float lower;
uniform float roundness;
uniform float lean;
uniform float sinceSelect;
uniform float seed;
uniform float time;
uniform float3 colorA;
uniform float3 colorB;
uniform float3 sidebar;

const float REACH = 150.0;
const float SPILL = 16.0;

// |x| rounded off within a device pixel of zero, so the rim's line never gets thinner than a pixel.
float soft(float x) {
    float p = 1.0 / density;
    return sqrt(x * x + p * p) - p;
}

float smoothstepClamped(float e0, float e1, float x) {
    float t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

float sdBox(float x, float y, float halfW, float halfH, float r) {
    float qx = abs(x) - halfW + r;
    float qy = abs(y) - halfH + r;
    float outside = sqrt(max(qx, 0.0) * max(qx, 0.0) + max(qy, 0.0) * max(qy, 0.0));
    return outside + min(max(qx, qy), 0.0) - r;
}

float smin(float a, float b, float k) {
    float h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
    return mix(b, a, h) - k * h * (1.0 - h);
}

float hash(float x, float y) {
    float v = sin(x * 127.1 + y * 311.7) * 43758.547;
    return v - floor(v);
}

float valueNoise(float x, float y) {
    float ix = floor(x);
    float iy = floor(y);
    float fx = x - ix;
    float fy = y - iy;
    float ux = fx * fx * (3.0 - 2.0 * fx);
    float uy = fy * fy * (3.0 - 2.0 * fy);
    float top = mix(hash(ix, iy), hash(ix + 1.0, iy), ux);
    float bottom = mix(hash(ix, iy + 1.0), hash(ix + 1.0, iy + 1.0), ux);
    return mix(top, bottom, uy);
}

float fbm(float x0, float y0) {
    float x = x0;
    float y = y0;
    float v = 0.0;
    float a = 0.5;
    for (int i = 0; i < 3; i++) {
        v += a * valueNoise(x, y);
        x = x * 2.03 + 1.7;
        y = y * 2.03 + 9.2;
        a *= 0.5;
    }
    return v;
}

const float STRETCH = 40.0;
const float WAIST = 12.0;
const float WAIST_SPREAD = 16.0;
const float BULGE = 1.0;
const float SWELL = 7.0;
const float LEAN_SHIFT = 0.45;
const float HEAD = 4.0;
const float TAPER = 8.0;

half4 main(float2 fragCoord) {
    float w = railWidth;
    // Past the rail's edge is the spill: the edge's light, carried into the sidebar.
    float beyond = max(fragCoord.x / density - w, 0.0);
    float px = min(fragCoord.x / density, w);
    float py = fragCoord.y / density;
    float h = tileHalf;
    float cx = w * 0.5;
    float qx = px - cx;
    float qy = py - plateY;
    float len = lower - upper;
    float halfW = (w + 44.0) * 0.5;
    float halfH = max(h + 5.0 + len * 0.5, h);
    float by = (upper + lower) * 0.5;
    float dy = py - by;
    float across = dy / halfH;
    float tilt = clamp(lean, -1.0, 1.0);
    float peak = LEAN_SHIFT * tilt;
    float u = (across - peak) / (across > peak ? 1.0 - peak : 1.0 + peak);
    float waistAt = dy + 0.3 * tilt * max(halfH - h - 5.0, 0.0);
    float bulge = BULGE * max(-len, 0.0) + min(SWELL * smoothstepClamped(6.0, STRETCH, len) * roundness + HEAD * abs(tilt), SWELL);
    float plate = sdBox(px - 6.0 - halfW, dy, halfW, halfH, tileRadius + 2.0)
        + WAIST * smoothstepClamped(6.0, STRETCH, len) * (1.0 - roundness) * exp(-(waistAt / WAIST_SPREAD) * (waistAt / WAIST_SPREAD))
        - bulge * max(1.0 - u * u, 0.0)
        + TAPER * abs(tilt) * smoothstepClamped(0.0, 1.0, -across * (tilt < 0.0 ? -1.0 : 1.0));
    if (plate > 16.0 && px < w - 12.0) {
        return half4(0.0);
    }
    float shadow = 1.0;
    for (int i = 0; i < $MAX_TILES; i++) {
        float t = tiles[i];
        float away = max(abs(t - by) - max(halfH - h - 5.0, 0.0), 0.0) / 22.0;
        float other = 1.0 - exp(-away * away);
        float s = sdBox(px - cx - 1.0, py - t - 3.0, h, h, tileRadius);
        shadow = min(shadow, 1.0 - 0.7 * other * exp(-max(s, 0.0) / 5.0));
    }
    float d = smin(plate, w - px, 9.0);
    float fill = 1.0 - smoothstepClamped(-0.5, 0.5, d);
    float n = fbm(px * 0.05 + time * 0.14, py * 0.05 - time * 0.1);
    float angle = atan(qy, qx);
    float m = clamp(0.5 + 0.5 * sin(angle + time * 0.5) + (n - 0.5) * 1.2, 0.0, 1.0);
    float3 c = mix(colorA, colorB, m);
    float nearPlate = smoothstepClamped(16.0, -2.0, plate);
    float along = abs(py - plateY);
    float trailOff = exp(-along / 70.0) * (1.0 - smoothstepClamped(REACH * 0.6, REACH, along));
    float edge = max(nearPlate, trailOff * smoothstepClamped(w - 12.0, w - 1.0, px));
    float breathe = 0.85 + 0.15 * sin(time * 1.3);
    float blend = 1.0 - smoothstepClamped(w - 20.0, w - 1.0, px);
    float inner = d < 0.0 ? max(blend, smoothstepClamped(-2.0, 0.0, d)) : 1.0;
    float wash = fill * nearPlate * (0.12 + 0.3 * n) * breathe * shadow * exp(-sqrt(qx * qx + qy * qy) / 52.0)
        * blend;
    float strength = edge * 0.95 * breathe * mix(1.0, shadow, 0.6);
    float rim = exp(-soft(d) / 1.3) * strength * inner;
    float haze = d >= 0.0 ? exp(-d / 10.0) * nearPlate * 0.45 * breathe * shadow : 0.0;
    float glintAt = seed * 6.2831855 + (seed < 0.5 ? -1.0 : 1.0) * (2.4 + 2.0 * fract(seed * 7.31)) * sinceSelect;
    float off = atan(sin(angle - glintAt), cos(angle - glintAt));
    float g = py * 0.09 + px * 0.05 + seed * 37.0 + sinceSelect * 0.8;
    float gi = floor(g);
    float gt = g - gi;
    float grain = mix(hash(gi, 7.0), hash(gi + 1.0, 7.0), gt * gt * (3.0 - 2.0 * gt));
    float glint = exp(-off * off * 1.5) * (0.35 + 0.65 * smoothstepClamped(0.2, 0.75, grain)) * smoothstepClamped(0.0, 0.15, sinceSelect)
        * (1.0 - smoothstepClamped(0.3, 0.95, sinceSelect)) * nearPlate;
    if (beyond > 0.0) {
        float x = soft(sqrt(beyond * beyond + d * d));
        float s = strength * (0.45 * exp(-x / 1.3) + 0.55 * exp(-x / 6.0)) * (1.0 - smoothstepClamped(SPILL - 6.0, SPILL, x));
        return half4(c * s, s);
    }
    float bend = d < 0.0
        ? strength * 0.55 * exp(-soft(d) / 6.0) * (1.0 - smoothstepClamped(SPILL - 6.0, SPILL, soft(d))) * (1.0 - blend)
        : 0.0;
    float light = wash + rim + haze + bend + glint * (rim * 0.5 + haze * 0.4);
    float white = glint * rim * 0.3;
    float alpha = clamp(fill + light + white, 0.0, 1.0);
    float cover = 1.0 - min(light, 1.0);
    float3 rgb = min(sidebar * fill * cover + c * light + white, float3(alpha));
    return half4(rgb, alpha);
}
"""

/** The GPU glow: one [RuntimeShader] whose uniforms each frame updates. */
@RequiresApi(Build.VERSION_CODES.TIRAMISU)
private class GlowShader {
    private val shader = RuntimeShader(GLOW_SHADER)
    private val brush = ShaderBrush(shader)
    private val near = FloatArray(MAX_TILES)

    fun draw(scope: DrawScope, f: SpaceGlow.Frame) = with(scope) {
        // Only tiles near the plate shape it or shade its light.
        near.fill(FAR)
        var count = 0
        for (t in f.tiles) if (abs(t - f.y) < SpaceGlow.REACH + 60f && count < MAX_TILES) near[count++] = t
        val (a, b) = f.colors
        shader.setFloatUniform("density", density)
        shader.setFloatUniform("railWidth", f.railWidth)
        shader.setFloatUniform("tileHalf", f.tileHalf)
        shader.setFloatUniform("tileRadius", f.tileRadius)
        shader.setFloatUniform("tiles", near)
        shader.setFloatUniform("plateY", f.y)
        shader.setFloatUniform("upper", f.upper)
        shader.setFloatUniform("lower", f.lower)
        shader.setFloatUniform("roundness", f.round)
        shader.setFloatUniform("lean", f.lean)
        shader.setFloatUniform("sinceSelect", f.sinceSelect)
        shader.setFloatUniform("seed", f.seed)
        shader.setFloatUniform("time", f.time)
        shader.setFloatUniform("colorA", a.r, a.g, a.b)
        shader.setFloatUniform("colorB", b.r, b.g, b.b)
        shader.setFloatUniform("sidebar", f.sidebar.r, f.sidebar.g, f.sidebar.b)
        // The rail and the spill past its edge, which the rail's zIndex draws over the sidebar.
        val (top, bottom) = SpaceGlow.band(f)
        drawRect(brush, Offset(0f, top * density), Size(size.width + SpaceGlow.SPILL * density, (bottom - top) * density))
    }
}

/** Below Android 13: the resting plate in the sidebar's colour with a rim in the first glow colour, without noise or light. */
private fun DrawScope.drawStaticGlow(f: SpaceGlow.Frame) {
    val cx = f.railWidth * 0.5f
    val halfHeight = f.tileHalf + 5f
    // The plate's box from shade: centred at cx + 8, cx + 2 wide each way, so it runs on under the sidebar.
    val topLeft = Offset((cx + 8f - (cx + 2f)) * density, (f.y - halfHeight) * density)
    val plate = Size(2 * (cx + 2f) * density, 2 * halfHeight * density)
    val radius = CornerRadius((f.tileRadius + 2f) * density)
    val stroke = 1.5.dp.toPx()
    // The rail's own width only: the sidebar beside it hides the rest.
    clipRect(top = topLeft.y - stroke, bottom = topLeft.y + plate.height + stroke) {
        drawRoundRect(Color(f.sidebar.r, f.sidebar.g, f.sidebar.b), topLeft, plate, radius)
        val rim = f.colors.first
        drawRoundRect(Color(rim.r, rim.g, rim.b), topLeft, plate, radius, style = Stroke(stroke))
    }
}

/** Each space icon's glow colours, sampled once per icon asset; spaces without one glow in [SpaceGlow.DEFAULT_COLORS]. */
internal object SpaceGlowColors {
    /** Null: the icon has no clear colour. */
    private val sampled = mutableStateMapOf<String, Pair<SpaceGlow.Rgb, SpaceGlow.Rgb>?>()
    private val pending = mutableSetOf<String>()

    operator fun get(asset: String?): Pair<SpaceGlow.Rgb, SpaceGlow.Rgb> = asset?.let { sampled[it] } ?: SpaceGlow.DEFAULT_COLORS

    /** Once [picture] has loaded in its tile: a copy at most 32px on a side, from the disk cache, gives its colours. Main thread. */
    suspend fun sample(context: Context, picture: Picture) {
        if (picture.asset in sampled || !pending.add(picture.asset)) return
        try {
            val request = pictureRequest(context, picture, 32, animate = false).newBuilder()
                .memoryCacheKey("picture:${picture.asset}:glow").allowHardware(false).build()
            val result = AttachmentImages.loader(context).execute(request) as? SuccessResult ?: return
            if (sampled.size >= 128) {
                sampled.keys.firstOrNull()?.let { sampled.remove(it) }
            }
            sampled[picture.asset] = withContext(Dispatchers.Default) {
                val decoded = result.image.asDrawable(context.resources).toBitmap()
                val side = max(decoded.width, decoded.height)
                val bitmap: Bitmap = if (side <= 32) decoded else decoded.scale(
                    max(1, (decoded.width * 32f / side).roundToInt()), max(1, (decoded.height * 32f / side).roundToInt()))
                val pixels = IntArray(bitmap.width * bitmap.height)
                bitmap.getPixels(pixels, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
                SpaceGlow.iconColors(pixels)
            }
        } finally {
            pending.remove(picture.asset)
        }
    }
}

/** The plate's motion and clocks, which the frame loop advances and drawing reads. */
private class SpaceGlowMotion {
    var placed by mutableStateOf(false)
    var y by mutableFloatStateOf(0f)
    var velocity by mutableFloatStateOf(0f)
    var upper by mutableFloatStateOf(0f)
    var lower by mutableFloatStateOf(0f)
    var round by mutableFloatStateOf(0f)
    var lean by mutableFloatStateOf(0f)
    var sinceSelect by mutableFloatStateOf(GLINT_DONE)
    var time by mutableFloatStateOf(0f)
    /** The arrival glint's seed, drawn at each selection change. */
    var seed by mutableFloatStateOf(0f)
    private var selection: String? = null
    private var glide = SpaceGlow.Spring.at(0f)

    /**
     * Moves the plate toward [target] (the selected tile's centre, in points). Frames run every vsync
     * while the spring moves or the rim glints; at rest the glow keeps its last frame and draws nothing
     * until something changes, as on Apple and web. [still] (animations off or Battery Saver) jumps the plate and
     * freezes the clocks.
     */
    suspend fun run(target: State<Float?>, selected: State<String?>, still: Boolean) = coroutineScope {
        val changes = Channel<Unit>(Channel.CONFLATED)
        val watcher = launch {
            snapshotFlow { target.value to selected.value }.collect { changes.trySend(Unit) }
        }
        try {
            var last = withFrameNanos { it }
            var wokeFromIdle = false
            while (true) {
                val goal = target.value
                val id = selected.value
                if (goal == null) {
                    placed = false
                    selection = null
                    while (target.value == null) changes.receive()
                    last = withFrameNanos { it }
                    continue
                }
                if (id != selection) {
                    // Switching spaces glints the rim; the first selection only places the plate.
                    if (placed && !still) {
                        sinceSelect = 0f
                        seed = Random.nextFloat()
                    }
                    selection = id
                }
                if (!placed || still) {
                    y = goal
                    velocity = 0f
                    upper = goal
                    lower = goal
                    round = 0f
                    lean = 0f
                    glide = SpaceGlow.Spring.at(goal)
                    placed = true
                }
                val moving = y != goal || velocity != 0f || upper != goal || lower != goal
                val glinting = sinceSelect < GLINT_DONE
                if (!moving && !glinting) {
                    // Nothing changes until the selection or its tile does.
                    while (target.value == goal && selected.value == id) changes.receive()
                    wokeFromIdle = true
                    continue
                }
                val now = withFrameNanos { it }
                val dt = if (wokeFromIdle) {
                    wokeFromIdle = false
                    1f / 120f
                } else {
                    (now - last) / 1_000_000_000f
                }
                last = now
                if (moving) {
                    glide.step(goal, dt)
                    y = glide.y
                    velocity = glide.velocity
                    upper = glide.upper
                    lower = glide.lower
                    round = glide.round
                    lean = glide.lean
                }
                sinceSelect = min(sinceSelect + dt, GLINT_DONE)
                time += dt
            }
        } finally {
            watcher.cancel()
        }
    }
}

/** True while Settings covers Home: the space glow, the Squishy Caper mascot and linked-message cards beneath it pause. */
internal val LocalSpaceGlowPaused = androidx.compose.runtime.compositionLocalOf { false }

/** The glow holds still with Remove animations or in Battery Saver, as Apple's does in Low Power Mode. */
@Composable private fun glowStill(): Boolean {
    val saving = powerSaveMode()
    return reducedMotion() || saving
}

/**
 * Draws the selected space's glow behind the rail's tiles. Apply it inside the rail's scroll, after
 * its padding, so it draws in the coordinates the tiles are placed in: [centres] holds each space
 * tile's centre y there, in pixels, and the tiles sit centred across the rail. Nothing draws while no
 * space is selected.
 */
@Composable internal fun Modifier.spaceGlow(
    spaces: List<Space>,
    selectedId: String?,
    centres: Map<String, Float>,
    tileHalf: Float,
    tileRadius: Float,
    paused: Boolean = false,
): Modifier {
    val pixelsPerPoint = LocalDensity.current.density
    val still = glowStill()
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val isPaused = paused || LocalSpaceGlowPaused.current
    // A device whose AGSL compiler rejects the shader keeps the static plate instead of crashing.
    val shader = remember {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) runCatching { GlowShader() }.getOrNull() else null
    }
    val motion = remember { SpaceGlowMotion() }
    val latestSpaces = rememberUpdatedState(spaces)
    val selection = rememberUpdatedState(selectedId)
    val target = remember(centres, pixelsPerPoint) { derivedStateOf { selection.value?.let { centres[it] }?.div(pixelsPerPoint) } }
    val tileLayout = remember(centres, pixelsPerPoint) {
        derivedStateOf {
            val placed = latestSpaces.value.filter { it.id in centres }
            val tiles = FloatArray(placed.size) { centres.getValue(placed[it].id) / pixelsPerPoint }
            val colors = placed.map { SpaceGlowColors[it.iconAsset] }
            tiles to colors
        }
    }
    LaunchedEffect(lifecycle, still, shader, target, isPaused) {
        if (isPaused) return@LaunchedEffect
        // Paused while the app is not in front or covered by an opaque screen.
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) { motion.run(target, selection, still) }
    }
    return drawBehind {
        if (!motion.placed || selection.value == null) return@drawBehind
        val (tiles, colors) = tileLayout.value
        val y = motion.y
        val frame = SpaceGlow.Frame(
            railWidth = size.width / density, tileHalf = tileHalf, tileRadius = tileRadius, tiles = tiles,
            y = y, velocity = motion.velocity, sinceSelect = motion.sinceSelect, time = motion.time,
            colors = SpaceGlow.colorsAt(tiles, colors, y),
            sidebar = SpaceGlow.Rgb(SurfaceSidebar.red, SurfaceSidebar.green, SurfaceSidebar.blue),
            upper = motion.upper,
            lower = motion.lower,
            round = motion.round,
            lean = motion.lean,
            seed = motion.seed,
        )
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && shader != null) shader.draw(this, frame) else drawStaticGlow(frame)
    }
}

/**
 * Unified liquid navigation glow AGSL shader (Android 13+), matching
 * `apps/native/client/src/space_glow.rs::NavScene` line-for-line.
 */
private val NAV_GLOW_SHADER = """
uniform float density;
uniform float leftOffset;
uniform float topOffset;
uniform float railWidth;
uniform float totalWidth;
uniform float stageHeight;
uniform float headerHeight;
uniform float rowBottom;
uniform float railTop;
uniform float railBottom;
uniform float tileHalf;
uniform float tileRadius;
uniform float tiles[$MAX_TILES];
uniform float spaceX;
uniform float spaceY;
uniform float spaceUpper;
uniform float spaceLower;
uniform float spaceRound;
uniform float spaceLean;
uniform float spacePresence;
uniform float rowX;
uniform float rowY;
uniform float rowHalfW;
uniform float rowHalfH;
uniform float rowRadius;
uniform float rowUpper;
uniform float rowLower;
uniform float rowRound;
uniform float rowLean;
uniform float rowPresence;
uniform float sinceSelect;
uniform float seed;
uniform float time;
uniform float3 colorA;
uniform float3 colorB;
uniform float3 sidebar;
uniform float3 pillFill;

const float NAV_STRETCH = 40.0;
const float NAV_WAIST_SPREAD = 16.0;
const float NAV_LEAN_SHIFT = 0.45;
const float NAV_VEIN_THICK = 2.2;
const float NAV_MARGIN = 26.0;

float soft(float x) {
    float p = 1.0 / density;
    return sqrt(x * x + p * p) - p;
}

float smoothstepClamped(float e0, float e1, float x) {
    float t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

float sdBox(float x, float y, float halfW, float halfH, float r) {
    float qx = abs(x) - halfW + r;
    float qy = abs(y) - halfH + r;
    float outside = sqrt(max(qx, 0.0) * max(qx, 0.0) + max(qy, 0.0) * max(qy, 0.0));
    return outside + min(max(qx, qy), 0.0) - r;
}

float smin(float a, float b, float k) {
    float h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
    return mix(b, a, h) - k * h * (1.0 - h);
}

float sdSeg(float2 p, float2 a, float2 b) {
    float2 pa = p - a;
    float2 ba = b - a;
    float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h);
}

float sdQuad(float2 pos, float2 A, float2 B, float2 C) {
    float2 a = B - A;
    float2 b = A - 2.0 * B + C;
    float2 c = a * 2.0;
    float2 d = A - pos;
    float bb = dot(b, b);
    if (bb < 1e-5) return sdSeg(pos, A, C);
    float kk = 1.0 / bb;
    float kx = kk * dot(a, b);
    float ky = kk * (2.0 * dot(a, a) + dot(d, b)) / 3.0;
    float kz = kk * dot(d, a);
    float p = ky - kx * kx;
    float p3 = p * p * p;
    float q = kx * (2.0 * kx * kx - 3.0 * ky) + kz;
    float h = q * q + 4.0 * p3;
    float res;
    if (h >= 0.0) {
        h = sqrt(h);
        float2 x = (float2(h, -h) - q) * 0.5;
        float2 uv = sign(x) * pow(abs(x), float2(1.0 / 3.0));
        float t = clamp(uv.x + uv.y - kx, 0.0, 1.0);
        float2 r = d + (c + b * t) * t;
        res = dot(r, r);
    } else {
        float z = sqrt(-p);
        float v = acos(clamp(q / (p * z * 2.0), -1.0, 1.0)) / 3.0;
        float m = cos(v);
        float n = sin(v) * 1.7320508;
        float t0 = clamp((m + m) * z - kx, 0.0, 1.0);
        float t1 = clamp((-n - m) * z - kx, 0.0, 1.0);
        float2 r0 = d + (c + b * t0) * t0;
        float2 r1 = d + (c + b * t1) * t1;
        res = min(dot(r0, r0), dot(r1, r1));
    }
    return sqrt(res);
}

float hash(float x, float y) {
    float v = sin(x * 127.1 + y * 311.7) * 43758.547;
    return v - floor(v);
}

float valueNoise(float x, float y) {
    float ix = floor(x);
    float iy = floor(y);
    float fx = x - ix;
    float fy = y - iy;
    float ux = fx * fx * (3.0 - 2.0 * fx);
    float uy = fy * fy * (3.0 - 2.0 * fy);
    float top = mix(hash(ix, iy), hash(ix + 1.0, iy), ux);
    float bottom = mix(hash(ix, iy + 1.0), hash(ix + 1.0, iy + 1.0), ux);
    return mix(top, bottom, uy);
}

float fbm(float x0, float y0) {
    float x = x0;
    float y = y0;
    float v = 0.0;
    float a = 0.5;
    for (int i = 0; i < 3; i++) {
        v += a * valueNoise(x, y);
        x = x * 2.03 + 1.7;
        y = y * 2.03 + 9.2;
        a *= 0.5;
    }
    return v;
}

float deformedBody(float px, float py, float cx, float baseHW, float baseHH,
                   float upper, float lower, float roundness, float leanVal, float radius, float pinchMax) {
    float len = lower - upper;
    float halfH = max(baseHH + len * 0.5, baseHH * 0.85);
    float by = (upper + lower) * 0.5;
    float extraH = max(halfH - baseHH, 0.0);
    float stretched = smoothstepClamped(6.0, NAV_STRETCH, len);
    float pinch = pinchMax * stretched * (1.0 - roundness);
    float tilt = clamp(leanVal, -1.0, 1.0);
    float bulge = 0.7 * max(-len, 0.0) + min(5.0 * stretched * roundness + 3.0 * abs(tilt), 5.0);
    float dy = py - by;
    float across = dy / max(halfH, 1.0);
    float peak = NAV_LEAN_SHIFT * tilt;
    float u = (across - peak) / (across > peak ? 1.0 - peak : 1.0 + peak);
    float sp = (dy + 0.3 * tilt * extraH) / NAV_WAIST_SPREAD;
    float behind = tilt < 0.0 ? across : -across;
    float tap = 5.5 * abs(tilt) * smoothstepClamped(0.0, 1.0, behind);
    return sdBox(px - cx, dy, baseHW, halfH, radius) + pinch * exp(-(sp * sp)) - bulge * max(1.0 - u * u, 0.0) + tap;
}

half4 main(float2 fragCoord) {
    float px = leftOffset + fragCoord.x / density;
    float py = topOffset + fragCoord.y / density;

    float railBot = railBottom > 0.0 ? min(railBottom, stageHeight) : stageHeight;
    bool hasFooter = railBot < stageHeight - 1.0;
    float rowBot = rowBottom > 0.0 ? min(rowBottom, stageHeight) : stageHeight;
    float spPres = clamp(spacePresence, 0.0, 1.0);
    float rPres = clamp(rowPresence, 0.0, 1.0);

    // Off-screen progression relative to each element's actual scroll viewport.
    float offTop = max(railTop + tileHalf * 0.25 - spaceY, 0.0);
    float offBot = max(spaceY - (railBot - tileHalf * 0.25), 0.0);
    float spOff = max(offTop, offBot);
    bool spOffBot = offBot > offTop;
    float spOffFrac = smoothstepClamped(0.0, tileHalf * 2.0, spOff);
    float spExtra = max(spOff - tileHalf * 1.5, 0.0);
    float spFar = spExtra / (spExtra + 180.0);
    float spBodyVis = 1.0 - smoothstepClamped(tileHalf * 1.35, tileHalf * 2.45, spOff);
    float spVanish = (NAV_MARGIN + 8.0) * (1.0 - spBodyVis) * (1.0 - spBodyVis) * (1.0 - spBodyVis);

    float railBotMask = hasFooter
        ? (1.0 - smoothstepClamped(railBot - mix(8.0, 16.0, spOffFrac), railBot, py))
        : mix(1.0, 1.0 - smoothstepClamped(stageHeight - 14.0, stageHeight, py), smoothstepClamped(0.0, 12.0, offBot));
    float railTopMask = mix(1.0, smoothstepClamped(railTop, railTop + 14.0, py), smoothstepClamped(0.0, 12.0, offTop));
    float railViewMask = railTopMask * railBotMask;

    float rOffTop = max(headerHeight + 8.0 - rowY, 0.0);
    float rOffBot = max(rowY - (rowBot - 8.0), 0.0);
    float rowOff = max(rOffTop, rOffBot);
    bool rowOffBot = rOffBot > rOffTop;
    float rowOffFrac = smoothstepClamped(0.0, 44.0, rowOff);
    float rowExtra = max(rowOff - 36.0, 0.0);
    float rowFar = rowExtra / (rowExtra + 180.0);
    float rowBodyVis = 1.0 - smoothstepClamped(22.0, 52.0, rowOff);
    float activeOffFrac = max(spOffFrac, rowOffFrac);
    float farMax = max(spFar * spOffFrac, rowFar * rowOffFrac);
    float rowBelowFoot = hasFooter
        ? smoothstepClamped(railBot - 14.0, railBot + 4.0, rowY) * (1.0 - spOffFrac)
        : 0.0;

    float spHW = mix(6.0, tileHalf + 2.5, spPres);
    float spHH = mix(6.0, tileHalf + 2.5, spPres);
    float spRad = mix(5.0, tileRadius + 2.0, spPres);
    float rHW = mix(8.0, rowHalfW, rPres);
    float rHH = mix(8.0, rowHalfH, rPres);
    float rRad = mix(5.0, rowRadius, rPres);

    float rowGone = 1.0 - rPres * rowBodyVis;
    float dRow = rPres > 0.005
        ? deformedBody(px, py, rowX, rHW, rHH, rowUpper, rowLower, rowRound, rowLean, rRad, 6.5 * rPres)
            + (NAV_MARGIN + 8.0) * rowGone * rowGone * rowGone
        : 1e5;
    float dSpace = 1e5;
    float d = dRow;
    float dPath = 1e5;
    bool hasBridgeHere = false;
    float spAlong = 0.0;
    float rowAlong = 0.0;
    float alongMax = 0.0;
    float tailFade = 1.0;
    float gooSoftVal = 0.0;
    float xLeftRaw = spaceX + spHW - 4.0;
    float xRightRaw = rowX - rHW + 5.0;
    float seamX = clamp(railWidth - 0.5, min(xLeftRaw, xRightRaw), max(xLeftRaw, xRightRaw));

    if (spPres > 0.005) {
        dSpace = deformedBody(px, py, spaceX, spHW, spHH, spaceUpper, spaceLower, spaceRound, spaceLean, spRad, 9.0 * spPres)
            + spVanish;
        d = dSpace;
        float pairVis = spPres * rPres;
        if (pairVis > 0.005) {
            float bridgeVis = smoothstepClamped(0.15, 0.62, pairVis);
            if (bridgeVis > 0.005 && (spBodyVis > 0.005 || rowBodyVis > 0.005)) {
                hasBridgeHere = true;
                float vDist = abs(spaceY - rowY);
                float dir = rowY >= spaceY ? 1.0 : -1.0;
                float gooU = clamp((vDist - 4.0) / 200.0, 0.0, 1.0);
                float goo = 1.0 - gooU;
                float gooSoft = goo * goo;
                gooSoftVal = gooSoft;
                float farTight = smoothstepClamped(60.0, 230.0, vDist);
                float baseTurn = min(vDist * 0.45, mix(14.0, 5.5, farTight));
                float turn = mix(baseTurn, min(max(vDist * 0.45, 10.0), 15.0), activeOffFrac);
                float yMidS = spaceY + dir * turn;
                float yMidC = rowY - dir * turn;

                float spEdgeY = spOffBot ? (railBot - 2.0) : (railTop + 2.0);
                float spTailDir = spOffBot ? 1.0 : -1.0;
                float spAvail = max((spEdgeY - yMidC) * spTailDir, 0.0);
                float yClampedMidS = spOffBot ? min(yMidS, spEdgeY) : max(yMidS, spEdgeY);
                float yVeinA = spOffFrac > 0.001
                    ? mix(yClampedMidS, yMidC + spTailDir * spAvail, spOffFrac)
                    : yMidS;
                float spRoom = spOffFrac > 0.001 ? mix(1.0, smoothstepClamped(4.0, 28.0, spAvail), spOffFrac) : 1.0;

                float rowEdgeY = rowOffBot ? (rowBot - 2.0) : (headerHeight + 2.0);
                float rowTailDir = rowOffBot ? 1.0 : -1.0;
                float rowAvail = max((rowEdgeY - yMidS) * rowTailDir, 0.0);
                float yClampedMidC = rowOffBot ? min(yMidC, rowEdgeY) : max(yMidC, rowEdgeY);
                float yVeinB = rowOffFrac > 0.001
                    ? mix(yClampedMidC, yMidS + rowTailDir * rowAvail, rowOffFrac)
                    : yMidC;
                float rowRoom = rowOffFrac > 0.001 ? mix(1.0, smoothstepClamped(4.0, 28.0, rowAvail), rowOffFrac) : 1.0;

                if (spOffFrac > 0.001 && rowBodyVis > 0.01) {
                    float span = max(abs(yVeinA - rowY), 1.0);
                    spAlong = clamp((py - rowY) * spTailDir / span, 0.0, 1.0);
                }
                if (rowOffFrac > 0.001 && spBodyVis > 0.01) {
                    float span = max(abs(yVeinB - spaceY), 1.0);
                    rowAlong = clamp((py - spaceY) * rowTailDir / span, 0.0, 1.0);
                }
                alongMax = max(spAlong * spOffFrac, rowAlong * rowOffFrac);

                float spWStart = mix(0.50, 0.12, spFar);
                float spW = mix(1.0, mix(0.92, 0.58, spFar) * pow(max(0.0, 1.0 - smoothstepClamped(spWStart, 1.0, spAlong)), mix(0.85, 1.45, spFar)), spOffFrac);
                float rowWStart = mix(0.50, 0.12, rowFar);
                float rowW = mix(1.0, mix(0.92, 0.58, rowFar) * pow(max(0.0, 1.0 - smoothstepClamped(rowWStart, 1.0, rowAlong)), mix(0.85, 1.45, rowFar)), rowOffFrac);
                float conduitThick = mix(NAV_VEIN_THICK, 9.2, gooSoft) * bridgeVis * spW * rowW * spRoom * rowRoom;

                float elbowTuck = smoothstepClamped(0.05, 0.65, spOffFrac);
                float xLeft = mix(xLeftRaw, seamX, elbowTuck);
                float yElbowS = spOffBot ? min(spaceY, railBot - 3.0) : max(spaceY, railTop + 3.0);
                float yElbowMidS = spOffBot ? min(yMidS, railBot - 3.0) : max(yMidS, railTop + 3.0);

                float rowElbowTuck = smoothstepClamped(0.05, 0.65, rowOffFrac);
                float xRight = mix(xRightRaw, seamX, rowElbowTuck);
                float yElbowC = rowOffBot ? min(rowY, rowBot - 3.0) : max(rowY, headerHeight + 3.0);
                float yElbowMidC = rowOffBot ? min(yMidC, rowBot - 3.0) : max(yMidC, headerHeight + 3.0);

                float2 p = float2(px, py);
                if (spBodyVis > 0.01 && elbowTuck < 0.99 && rowRoom > 0.01) {
                    dPath = min(dPath, sdQuad(p, float2(xLeft, yElbowS), float2(seamX, yElbowS), float2(seamX, yElbowMidS)));
                }
                if (rowBodyVis > 0.01 && rowElbowTuck < 0.99 && spRoom > 0.01) {
                    dPath = min(dPath, sdQuad(p, float2(seamX, yElbowMidC), float2(seamX, yElbowC), float2(xRight, yElbowC)));
                }
                if ((vDist > turn * 1.98 || activeOffFrac > 0.01) && spRoom > 0.01 && rowRoom > 0.01 && abs(yVeinA - yVeinB) > 0.5) {
                    dPath = min(dPath, sdSeg(p, float2(seamX, yVeinA), float2(seamX, yVeinB)));
                }
                float dBridge = dPath - conduitThick;
                float kJoin = mix(mix(7.5, 4.2, farTight), 12.5, gooSoft) * pairVis * spRoom * rowRoom + 0.01;
                float dWithSpace = spBodyVis > 0.005 ? smin(dSpace, dBridge, kJoin) : dBridge;
                d = smin(dRow, dWithSpace, kJoin);

                float spFade = 1.0;
                if (spOffFrac > 0.001) {
                    float fadeStart = mix(0.62, 0.10, spFar);
                    float tCurve = 1.0 - smoothstepClamped(fadeStart, 1.0, spAlong);
                    float featherSpan = mix(18.0, 52.0, spFar);
                    float edgeFeather = spOffBot
                        ? (1.0 - smoothstepClamped(railBot - featherSpan, railBot - 1.0, py))
                        : smoothstepClamped(railTop + 1.0, railTop + featherSpan, py);
                    float distGain = mix(1.0, mix(1.0, 0.58, spFar), smoothstepClamped(0.0, 0.35, spAlong));
                    spFade = mix(1.0, pow(max(0.0, tCurve), mix(0.82, 1.65, spFar)) * distGain, spOffFrac) * edgeFeather * spRoom;
                }
                float rowFade = 1.0;
                if (rowOffFrac > 0.001) {
                    float fadeStart = mix(0.62, 0.10, rowFar);
                    float tCurve = 1.0 - smoothstepClamped(fadeStart, 1.0, rowAlong);
                    float featherSpan = mix(18.0, 52.0, rowFar);
                    float edgeFeather = rowOffBot
                        ? (1.0 - smoothstepClamped(rowBot - featherSpan, rowBot - 1.0, py))
                        : smoothstepClamped(headerHeight + 1.0, headerHeight + featherSpan, py);
                    float distGain = mix(1.0, mix(1.0, 0.58, rowFar), smoothstepClamped(0.0, 0.35, rowAlong));
                    rowFade = mix(1.0, pow(max(0.0, tCurve), mix(0.82, 1.65, rowFar)) * distGain, rowOffFrac) * edgeFeather * rowRoom;
                }
                tailFade = spFade * rowFade;
            } else {
                d = smin(dRow, dSpace, 6.0 * pairVis + 0.01);
            }
        } else if (rPres > 0.005) {
            d = min(dRow, dSpace);
        }
    }
    if (d > NAV_MARGIN) return half4(0.0);

    float lum = 0.299 * sidebar.r + 0.587 * sidebar.g + 0.114 * sidebar.b;
    float isLight = lum > 0.55 ? 1.0 : 0.0;
    float fill = 1.0 - smoothstepClamped(-0.5, 0.5, d);
    float n = fbm(px * 0.042 + time * 0.14, py * 0.042 - time * 0.1);

    float nearRow = 1.0 - smoothstepClamped(0.5, 10.0, dRow);
    float nearSpace = 1.0 - smoothstepClamped(0.5, 10.0, dSpace);
    float outsideBodies = 1.0 - max(nearRow * rowBodyVis, nearSpace * spBodyVis);
    float onPath = 1.0 - smoothstepClamped(2.5, 11.0, dPath);
    float veinCore = hasBridgeHere ? onPath * outsideBodies * (1.0 - gooSoftVal) : 0.0;

    float bridgeMask = 1.0;
    if (hasBridgeHere && activeOffFrac > 0.001 && tailFade < 0.999) {
        float onBridge = 1.0 - smoothstepClamped(4.0, 24.0, dPath);
        float nearRowBody = 1.0 - smoothstepClamped(3.0, 16.0, dRow);
        float nearSpaceBody = 1.0 - smoothstepClamped(3.0, 16.0, dSpace);
        float protectBodies = max(
            nearRowBody * rowBodyVis * (1.0 - rowOffFrac),
            nearSpaceBody * spBodyVis * railViewMask * (1.0 - spOffFrac)
        );
        bridgeMask = mix(1.0, tailFade, onBridge * (1.0 - protectBodies));
    }
    float pairVis = spPres * rPres;
    float cx = mix(rowX, (spaceX + rowX) * 0.5, pairVis * 0.5);
    float cy = mix(rowY, (spaceY + rowY) * 0.5, pairVis * 0.5);
    float angle = atan((py - cy) * 0.9, (px - cx) * 0.55);
    float m = clamp(0.5 + 0.5 * sin(angle + time * 0.52) + (n - 0.5) * 0.58, 0.0, 1.0);
    float3 c = mix(colorA, colorB, m);
    float3 rimColor = c;
    if (isLight > 0.5) {
        float cl = 0.299 * c.r + 0.587 * c.g + 0.114 * c.b;
        rimColor = clamp((c - float3(cl)) * 1.25 + float3(cl * 0.58), float3(0.0), float3(1.0));
    }

    float shadow = 1.0;
    if (px < railWidth + 12.0 && spPres > 0.05) {
        float spBy = (spaceUpper + spaceLower) * 0.5;
        float spExtra = max(max(spHH + (spaceLower - spaceUpper) * 0.5, spHH * 0.85) - spHH, 0.0);
        float rcx = railWidth * 0.5;
        for (int i = 0; i < $MAX_TILES; i++) {
            float ty = tiles[i];
            float away = max(abs(ty - spBy) - spExtra, 0.0) / 22.0;
            float other = (1.0 - exp(-away * away)) * spPres;
            float s = sdBox(px - rcx - 1.0, py - ty - 3.0, tileHalf, tileHalf, tileRadius);
            shadow = min(shadow, 1.0 - 0.55 * other * exp(-max(s, 0.0) / 5.0));
        }
    }

    float inRail = 1.0 - smoothstepClamped(railWidth - 6.0, railWidth + 8.0, px);
    float baseT = smoothstepClamped(railWidth - 4.0, railWidth + 10.0, px);
    float3 baseFill = mix(sidebar, pillFill, baseT);
    float breathe = 0.86 + 0.14 * sin(time * 1.3);
    float leftGlow = exp(-max(px - (rowX - rowHalfW), 0.0) / 100.0);
    float wash = fill * mix(0.122 + 0.045 * n + 0.10 * leftGlow, 0.215 + 0.11 * n, inRail)
        * breathe * mix(1.0, 0.85, isLight) * shadow;
    float dRim = mix(d, max(d, 0.0), veinCore * 0.92);
    float rim = d < -8.5 ? 0.0 : exp(-soft(dRim) / mix(1.2, 1.35, isLight)) * mix(0.94, 1.0, isLight) * breathe * mix(1.0, shadow, 0.5);
    float haze = 0.0;
    if (d >= 0.0) {
        float nSoft = smoothstepClamped(0.18, 0.82, n);
        float hazeTaper = mix(1.0, 1.0 - mix(0.58, 0.80, farMax) * smoothstepClamped(mix(0.10, 0.0, farMax), 0.9, alongMax), onPath * outsideBodies);
        float hazeReach = mix(15.5, 22.0, nSoft) * hazeTaper;
        float hazeWindow = 1.0 - smoothstepClamped(hazeReach * 0.22, hazeReach, d);
        float tw = totalWidth > 0.0 ? totalWidth : (railWidth + 220.0);
        float hazeEdge = smoothstepClamped(0.0, 8.0, px) * (1.0 - smoothstepClamped(tw - 8.0, tw, px));
        haze = exp(-d / (mix(6.5, 8.5, nSoft) * hazeTaper)) * hazeWindow * hazeWindow * mix(0.65, 1.0, nSoft)
            * mix(0.36, 0.30, isLight) * breathe * shadow * hazeEdge;
    }

    float glintAt = seed * 6.2831855 + (seed < 0.5 ? -1.0 : 1.0) * (2.4 + 2.0 * fract(seed * 7.31)) * sinceSelect;
    float off = atan(sin(angle - glintAt), cos(angle - glintAt));
    float g = py * 0.08 + px * 0.04 + seed * 37.0 + sinceSelect * 0.8;
    float gi = floor(g);
    float gt = g - gi;
    float gn = mix(hash(gi, 7.0), hash(gi + 1.0, 7.0), gt * gt * (3.0 - 2.0 * gt));
    float gFade = smoothstepClamped(0.0, 0.13, sinceSelect) * (1.0 - smoothstepClamped(0.3, 0.95, sinceSelect));
    float glint = exp(-off * off * 1.6) * (0.35 + 0.65 * smoothstepClamped(0.2, 0.75, gn)) * gFade;

    float light = wash + rim + haze + glint * (rim * 0.55 + haze * 0.4);
    float white = glint * rim * mix(0.36, 0.16, isLight);
    float alpha = clamp(fill * mix(0.95, 1.0, inRail) + light + white, 0.0, 1.0);
    float cover = 1.0 - min(light, 1.0);
    float railMask = 1.0;
    if (railViewMask < 0.999) {
        float onSidebar = smoothstepClamped(railWidth - 2.0, railWidth + 2.0, px);
        float keepRow = rPres > 0.005 ? (1.0 - smoothstepClamped(4.0, NAV_MARGIN, dRow)) * onSidebar : 0.0;
        float onSeam = 1.0 - smoothstepClamped(4.0, 15.0, abs(px - seamX));
        float aboveRowFoot = rowBelowFoot > 0.0 ? (1.0 - smoothstepClamped(rowY - 2.0, rowY + 12.0, py)) : 0.0;
        float keepDownConduit = hasBridgeHere
            ? onSeam * rowBelowFoot * aboveRowFoot * onSidebar * pairVis
            : 0.0;
        railMask = mix(railViewMask, 1.0, max(keepRow, keepDownConduit));
    }
    float sidebarMask = 1.0;
    // Rows stay inside their own list: nothing glows over the header or a neighbouring list.
    // Beside the rail, a space keeps its seam to the row; a DM, with no seam, clips there too.
    if (py < headerHeight + 4.0 || py > rowBot - 4.0) {
        float dSeam = min(dSpace, dPath);
        float rowDominates = 1.0 - smoothstepClamped(dSeam - 6.0, dSeam + 6.0, dRow);
        float inSidebar = smoothstepClamped(railWidth + 2.5, railWidth + 7.0, px);
        float inList = smoothstepClamped(headerHeight - 1.0, headerHeight + 4.0, py)
            * (1.0 - smoothstepClamped(rowBot - 4.0, rowBot + 1.0, py));
        sidebarMask = mix(1.0, inList, mix(1.0, inSidebar, spPres) * rowDominates);
    }
    float mask = sidebarMask * bridgeMask * railMask;
    if (mask < 0.002) return half4(0.0);
    float3 rgb = min(baseFill * fill * cover + rimColor * light + white, float3(alpha));
    return half4(rgb * mask, alpha * mask);
}
"""

@RequiresApi(Build.VERSION_CODES.TIRAMISU)
private class NavGlowShader {
    private val shader = RuntimeShader(NAV_GLOW_SHADER)
    private val brush = ShaderBrush(shader)
    private val near = FloatArray(MAX_TILES)

    fun drawSlice(scope: DrawScope, f: SpaceGlow.NavFrame, leftOffset: Float, topOffset: Float) = with(scope) {
        val xEnd = leftOffset + size.width / density
        val band = SpaceGlow.navBand(f, leftOffset, xEnd) ?: return
        near.fill(FAR)
        var count = 0
        for (t in f.tiles) if (abs(t - f.spaceY) < 120f && count < MAX_TILES) near[count++] = t
        val (a, b) = f.colors
        shader.setFloatUniform("density", density)
        shader.setFloatUniform("leftOffset", leftOffset)
        shader.setFloatUniform("topOffset", topOffset)
        shader.setFloatUniform("railWidth", f.railWidth)
        shader.setFloatUniform("totalWidth", f.totalWidth)
        shader.setFloatUniform("stageHeight", f.stageHeight)
        shader.setFloatUniform("headerHeight", f.headerHeight)
        shader.setFloatUniform("rowBottom", f.rowBottom)
        shader.setFloatUniform("railTop", f.railTop)
        shader.setFloatUniform("railBottom", f.railBottom)
        shader.setFloatUniform("tileHalf", f.tileHalf)
        shader.setFloatUniform("tileRadius", f.tileRadius)
        shader.setFloatUniform("tiles", near)
        shader.setFloatUniform("spaceX", f.spaceX)
        shader.setFloatUniform("spaceY", f.spaceY)
        shader.setFloatUniform("spaceUpper", f.spaceUpper)
        shader.setFloatUniform("spaceLower", f.spaceLower)
        shader.setFloatUniform("spaceRound", f.spaceRound)
        shader.setFloatUniform("spaceLean", f.spaceLean)
        shader.setFloatUniform("spacePresence", f.spacePresence)
        shader.setFloatUniform("rowX", f.rowX)
        shader.setFloatUniform("rowY", f.rowY)
        shader.setFloatUniform("rowHalfW", f.rowHalfW)
        shader.setFloatUniform("rowHalfH", f.rowHalfH)
        shader.setFloatUniform("rowRadius", f.rowRadius)
        shader.setFloatUniform("rowUpper", f.rowUpper)
        shader.setFloatUniform("rowLower", f.rowLower)
        shader.setFloatUniform("rowRound", f.rowRound)
        shader.setFloatUniform("rowLean", f.rowLean)
        shader.setFloatUniform("rowPresence", f.rowPresence)
        shader.setFloatUniform("sinceSelect", f.sinceSelect)
        shader.setFloatUniform("seed", f.seed)
        shader.setFloatUniform("time", f.time)
        shader.setFloatUniform("colorA", a.r, a.g, a.b)
        shader.setFloatUniform("colorB", b.r, b.g, b.b)
        shader.setFloatUniform("sidebar", f.sidebar.r, f.sidebar.g, f.sidebar.b)
        shader.setFloatUniform("pillFill", f.pillFill.r, f.pillFill.g, f.pillFill.b)

        val topPx = ((band.first - topOffset) * density).coerceIn(0f, size.height)
        val botPx = ((band.second - topOffset) * density).coerceIn(topPx, size.height)
        if (botPx > topPx) {
            drawRect(brush, Offset(0f, topPx), Size(size.width, botPx - topPx))
        }
    }
}

/** Shared geometry + animation state coordinating the rail and sidebar glow slices. */
internal class NavGlowHostState {
    var rootBounds by mutableStateOf(Rect.Zero)
    var sidebarTopInRoot by mutableFloatStateOf(0f)
    var railWidthPx by mutableFloatStateOf(0f)
    var headerBottomInRoot by mutableFloatStateOf(0f)
    /** The channel and direct-message lists' viewports: the active row's glow stays inside its own. */
    var channelsListInRoot by mutableStateOf(Rect.Zero)
    var directsListInRoot by mutableStateOf(Rect.Zero)
    private var rowInDirect by mutableStateOf(false)
    var railViewportBottomInRoot by mutableFloatStateOf(0f)
    var hasRailFooter by mutableStateOf(false)
    /** False while the active channel row is hidden (collapsed section/category or filtered out). */
    var activeRowShown by mutableStateOf(true)
    val spaceCentersInRoot = mutableStateMapOf<String, Float>()
    val rowRectsInRoot = mutableStateMapOf<String, Rect>()
    val dmCentersInRoot = mutableStateMapOf<String, Pair<Float, String?>>()

    // Animated values read by both rail & sidebar drawBehind modifiers.
    var active by mutableStateOf(false)
    var spaceX by mutableFloatStateOf(30f)
    var spaceY by mutableFloatStateOf(37f)
    var spaceUpper by mutableFloatStateOf(37f)
    var spaceLower by mutableFloatStateOf(37f)
    var spaceRound by mutableFloatStateOf(0f)
    var spaceLean by mutableFloatStateOf(0f)
    var spacePresence by mutableFloatStateOf(0f)
    var rowX by mutableFloatStateOf(180f)
    var rowY by mutableFloatStateOf(120f)
    var rowHalfW by mutableFloatStateOf(100f)
    var rowHalfH by mutableFloatStateOf(24f)
    var rowUpper by mutableFloatStateOf(120f)
    var rowLower by mutableFloatStateOf(120f)
    var rowRound by mutableFloatStateOf(0f)
    var rowLean by mutableFloatStateOf(0f)
    var rowPresence by mutableFloatStateOf(0f)
    var colorA by mutableStateOf(SpaceGlow.DEFAULT_COLORS.first)
    var colorB by mutableStateOf(SpaceGlow.DEFAULT_COLORS.second)
    var sinceSelect by mutableFloatStateOf(GLINT_DONE)
    var seed by mutableFloatStateOf(0.4f)
    var time by mutableFloatStateOf(0f)

    internal var spaces: List<Space> = emptyList()
    internal var hasShader by mutableStateOf(false)
    internal var sharedShader: Any? = null

    private var spSpring = SpaceGlow.Spring.at(37f)
    private var spX = SpaceGlow.Follow.at(30f)
    private var spPres = SpaceGlow.Follow.at(0f)
    private var rSpring = SpaceGlow.Spring.at(120f)
    private var rX = SpaceGlow.Follow.at(180f)
    private var rHW = SpaceGlow.Follow.at(100f)
    private var rHH = SpaceGlow.Follow.at(24f)
    private var rPres = SpaceGlow.Follow.at(0f)
    private var colA = arrayOf(
        SpaceGlow.Follow.at(SpaceGlow.DEFAULT_COLORS.first.r),
        SpaceGlow.Follow.at(SpaceGlow.DEFAULT_COLORS.first.g),
        SpaceGlow.Follow.at(SpaceGlow.DEFAULT_COLORS.first.b),
    )
    private var colB = arrayOf(
        SpaceGlow.Follow.at(SpaceGlow.DEFAULT_COLORS.second.r),
        SpaceGlow.Follow.at(SpaceGlow.DEFAULT_COLORS.second.g),
        SpaceGlow.Follow.at(SpaceGlow.DEFAULT_COLORS.second.b),
    )
    private var prevSpaceId: String? = null
    private var prevRowKey: String? = null
    private var prevDirect = false
    private var prevSpaceTargetY: Float? = null
    private var prevRowTargetY: Float? = null

    fun stageOriginY(): Float = rootBounds.top
    fun stageHeight(density: Float): Float = (rootBounds.height / density).coerceAtLeast(1f)
    fun railWidthDp(density: Float): Float = (railWidthPx / density).coerceAtLeast(60f)
    fun headerHeightDp(density: Float): Float = ((headerBottomInRoot - rootBounds.top) / density).coerceAtLeast(0f)
    fun railBottomDp(density: Float): Float {
        val stageH = stageHeight(density)
        if (!hasRailFooter || railViewportBottomInRoot <= rootBounds.top) return stageH
        return ((railViewportBottomInRoot - rootBounds.top) / density).coerceIn(0f, stageH)
    }
    fun sidebarTopOffsetDp(density: Float): Float = (sidebarTopInRoot - rootBounds.top) / density

    fun currentFrame(density: Float): SpaceGlow.NavFrame {
        val railW = railWidthDp(density)
        val originY = stageOriginY()
        val tiles = FloatArray(spaces.size) { i ->
            val y = spaceCentersInRoot[spaces[i].id]
            if (y != null) (y - originY) / density else FAR
        }
        val sb = SpaceGlow.Rgb(SurfaceSidebar.red, SurfaceSidebar.green, SurfaceSidebar.blue)
        val lum = 0.299f * sb.r + 0.587f * sb.g + 0.114f * sb.b
        val pillFill = if (lum > 0.55f) SpaceGlow.Rgb(1f, 1f, 1f)
        else SpaceGlow.Rgb(min(sb.r + 0.032f, 1f), min(sb.g + 0.035f, 1f), min(sb.b + 0.050f, 1f))
        val list = if (rowInDirect) directsListInRoot else channelsListInRoot
        val totalW = if (rootBounds.width > 0f) (rootBounds.width / density).coerceAtLeast(railW + 1f) else (railW + 220f)
        return SpaceGlow.NavFrame(
            railWidth = railW,
            totalWidth = totalW,
            stageHeight = stageHeight(density),
            headerHeight = if (list.height > 0f) max(headerHeightDp(density), (list.top - originY) / density) else headerHeightDp(density),
            rowBottom = if (list.height > 0f) (list.bottom - originY) / density else stageHeight(density),
            railTop = 0f,
            railBottom = railBottomDp(density),
            tileHalf = 24f,
            tileRadius = 14.4f,
            tiles = tiles,
            spaceX = spaceX,
            spaceY = spaceY,
            spaceUpper = spaceUpper,
            spaceLower = spaceLower,
            spaceRound = spaceRound,
            spaceLean = spaceLean,
            spacePresence = spacePresence,
            rowX = rowX,
            rowY = rowY,
            rowHalfW = rowHalfW,
            rowHalfH = rowHalfH,
            rowRadius = 10f,
            rowUpper = rowUpper,
            rowLower = rowLower,
            rowRound = rowRound,
            rowLean = rowLean,
            rowPresence = rowPresence,
            sinceSelect = sinceSelect,
            seed = seed,
            time = time,
            colors = colorA to colorB,
            sidebar = sb,
            pillFill = pillFill,
        )
    }

    private fun publish() {
        spaceX = spX.value
        spaceY = spSpring.y
        spaceUpper = spSpring.upper
        spaceLower = spSpring.lower
        spaceRound = spSpring.round
        spaceLean = spSpring.lean
        spacePresence = spPres.value
        rowX = rX.value
        rowY = rSpring.y
        rowHalfW = rHW.value
        rowHalfH = rHH.value
        rowUpper = rSpring.upper
        rowLower = rSpring.lower
        rowRound = rSpring.round
        rowLean = rSpring.lean
        rowPresence = rPres.value
        colorA = SpaceGlow.Rgb(colA[0].value, colA[1].value, colA[2].value)
        colorB = SpaceGlow.Rgb(colB[0].value, colB[1].value, colB[2].value)
    }

    suspend fun run(
        density: Float,
        spacesState: State<List<Space>>,
        selectedSpaceState: State<String?>,
        activeRowKeyState: State<String?>,
        inDirectState: State<Boolean>,
        activeDirectAssetState: State<String?>,
        coveredState: State<Boolean>,
        still: Boolean,
    ) {
        var last = withFrameNanos { it }
        var wokeFromIdle = false
        while (true) {
            spaces = spacesState.value
            val inDirect = inDirectState.value
            rowInDirect = inDirect
            val selSpace = if (inDirect) null else selectedSpaceState.value
            val rowShown = inDirect || activeRowShown
            val rowKey = if (rowShown) activeRowKeyState.value else null
            // The phone's conversation slides over Browse faster than a glide lands, so a covered
            // glow lands at once and rests rather than being cut off mid-flight (Apple's `covered`).
            val covered = coveredState.value
            val originX = rootBounds.left
            val originY = rootBounds.top
            val railW = railWidthDp(density)

            val spTargetY = selSpace?.let { spaceCentersInRoot[it] }?.let { (it - originY) / density }
            val rawRowRect = rowKey?.let { rowRectsInRoot[it] }
            val rowRect = rawRowRect?.let {
                Rect(
                    left = (it.left - originX) / density,
                    top = (it.top - originY) / density,
                    right = (it.right - originX) / density,
                    bottom = (it.bottom - originY) / density,
                )
            }

            if (spTargetY == null && rowRect == null) {
                active = false
                prevSpaceId = null; prevRowKey = null; prevDirect = false
                prevSpaceTargetY = null; prevRowTargetY = null
                snapshotFlow {
                    Triple(selectedSpaceState.value, activeRowKeyState.value, spaceCentersInRoot.size + rowRectsInRoot.size)
                }.first {
                    val sId = if (inDirectState.value) null else selectedSpaceState.value
                    (sId != null && sId in spaceCentersInRoot) || (activeRowKeyState.value != null && activeRowKeyState.value in rowRectsInRoot)
                }
                last = withFrameNanos { it }
                continue
            }

            val first = !active
            val selectionChanged = selSpace != prevSpaceId || rowKey != prevRowKey || inDirect != prevDirect

            // 1:1 scroll lock when the same item moves without a selection change.
            if (!first && !selectionChanged) {
                val prevSpY = prevSpaceTargetY
                if (prevSpY != null && spTargetY != null && spTargetY != prevSpY) {
                    if (abs(spSpring.y - prevSpY) < 0.5f && abs(spSpring.velocity) < 1f) {
                        spSpring = SpaceGlow.Spring.at(spTargetY)
                    } else {
                        spSpring.shift(spTargetY - prevSpY)
                    }
                }
                val prevRY = prevRowTargetY
                val newRowCY = rowRect?.center?.y
                if (prevRY != null && newRowCY != null && newRowCY != prevRY) {
                    if (abs(rSpring.y - prevRY) < 0.5f && abs(rSpring.velocity) < 1f) {
                        rSpring = SpaceGlow.Spring.at(newRowCY)
                    } else {
                        rSpring.shift(newRowCY - prevRY)
                    }
                }
            }
            prevSpaceTargetY = spTargetY
            prevRowTargetY = rowRect?.center?.y

            if (selectionChanged) {
                if (!first && !still && !covered) {
                    sinceSelect = 0f
                    seed = Random.nextFloat()
                }
                if (prevDirect && !inDirect && spPres.value < 0.08f && !still) {
                    spSpring = SpaceGlow.Spring.at(rSpring.y)
                    spX.snap(rX.value - rHW.value + 12f)
                }
                prevSpaceId = selSpace
                prevRowKey = rowKey
                prevDirect = inDirect
            }

            val targetSpPres = if (!inDirect && spTargetY != null) 1f else 0f
            val targetSpX = if (targetSpPres > 0.5f) railW * 0.5f else (rowRect?.let { it.left + 14f } ?: (railW * 0.5f))
            val targetSpY = spTargetY ?: rowRect?.center?.y ?: 37f
            // Hold the existing row target while a newly selected row awaits its first
            // layout measurement, and never fly vertically toward the space tile when absent.
            val awaitingRowMeasure = !first && rowKey != null && rowRect == null
            val targetRowPres = when {
                rowRect != null -> 1f
                awaitingRowMeasure -> if (rPres.to > 0.5f) 1f else 0f
                else -> 0f
            }
            val targetRowX = when {
                rowRect != null -> rowRect.center.x
                awaitingRowMeasure -> rX.to
                else -> railW + 8f
            }
            val targetRowY = rowRect?.center?.y ?: if (first) targetSpY else rSpring.y
            val targetRowHW = when {
                rowRect != null -> rowRect.width * 0.5f
                awaitingRowMeasure -> rHW.to
                else -> 10f
            }
            val targetRowHH = when {
                rowRect != null -> rowRect.height * 0.5f
                awaitingRowMeasure -> rHH.to
                else -> 24f
            }

            val targetColors = if (inDirect) {
                SpaceGlowColors[activeDirectAssetState.value]
            } else {
                val asset = spaces.firstOrNull { it.id == selSpace }?.iconAsset
                SpaceGlowColors[asset]
            }

            if (first || still || covered) {
                spSpring = SpaceGlow.Spring.at(targetSpY)
                spX.snap(targetSpX)
                spPres.snap(targetSpPres)
                rSpring = SpaceGlow.Spring.at(targetRowY)
                rX.snap(targetRowX)
                rHW.snap(targetRowHW)
                rHH.snap(targetRowHH)
                rPres.snap(targetRowPres)
                colA[0].snap(targetColors.first.r); colA[1].snap(targetColors.first.g); colA[2].snap(targetColors.first.b)
                colB[0].snap(targetColors.second.r); colB[1].snap(targetColors.second.g); colB[2].snap(targetColors.second.b)
                if (covered) sinceSelect = GLINT_DONE
                active = true
                publish()
                if (still || covered) {
                    val savedSpY = selSpace?.let { spaceCentersInRoot[it] }
                    val savedRoot = rootBounds
                    val savedFooterBot = railViewportBottomInRoot
                    val savedHasFooter = hasRailFooter
                    snapshotFlow {
                        listOf(
                            selectedSpaceState.value,
                            activeRowKeyState.value,
                            inDirectState.value,
                            activeRowShown,
                            selSpace?.let { spaceCentersInRoot[it] },
                            rowKey?.let { rowRectsInRoot[it] },
                            activeDirectAssetState.value,
                            coveredState.value,
                            rootBounds,
                            railViewportBottomInRoot,
                            hasRailFooter,
                        )
                    }.first {
                        val nextSp = if (inDirectState.value) null else selectedSpaceState.value
                        val nextRowKey = if (inDirectState.value || activeRowShown) activeRowKeyState.value else null
                        nextSp != selSpace || nextRowKey != rowKey ||
                            inDirectState.value != inDirect || coveredState.value != covered ||
                            (selSpace?.let { spaceCentersInRoot[it] }) != savedSpY ||
                            (nextRowKey?.let { rowRectsInRoot[it] }) != rawRowRect ||
                            rootBounds != savedRoot ||
                            railViewportBottomInRoot != savedFooterBot ||
                            hasRailFooter != savedHasFooter
                    }
                    last = withFrameNanos { it }
                    continue
                }
            }

            val now = withFrameNanos { it }
            val dt = if (wokeFromIdle) {
                wokeFromIdle = false
                1f / 120f
            } else {
                ((now - last) / 1_000_000_000f).coerceIn(0f, 0.1f)
            }
            last = now

            // Seed once: below the 0.05 seed only, or a 120 Hz frame never grows past the bar.
            if (targetRowPres > 0.5f && rPres.value < 0.05f && !inDirect && rowRect != null) {
                rSpring = SpaceGlow.Spring.at(rowRect.center.y)
                rX.snap(railW + 12f)
                rHW.snap(14f)
                rHH.snap(targetRowHH * 0.85f)
                rPres.snap(0.05f)
            }

            var moving = false
            moving = spSpring.step(targetSpY, dt, seed) || moving
            moving = spX.step(targetSpX, dt, 16f, 0.74f) || moving
            moving = spPres.step(targetSpPres, dt, 13f, 0.78f) || moving
            moving = rSpring.step(targetRowY, dt, seed + 0.37f) || moving
            moving = rX.step(targetRowX, dt, 18f, 0.78f) || moving
            moving = rHW.step(targetRowHW, dt, 18f, 0.78f) || moving
            moving = rHH.step(targetRowHH, dt, 18f, 0.78f) || moving
            moving = rPres.step(targetRowPres, dt, 15f, 0.80f) || moving

            val cols = if (inDirect && spPres.value < 0.08f && abs(rSpring.velocity) > 10f && dmCentersInRoot.isNotEmpty()) {
                val sorted = dmCentersInRoot.values.sortedBy { it.first }
                val ys = FloatArray(sorted.size) { (sorted[it].first - originY) / density }
                val cs = sorted.map { SpaceGlowColors[it.second] }
                SpaceGlow.colorsAt(ys, cs, rSpring.y)
            } else if (!inDirect && abs(spSpring.velocity) > 10f && spaces.isNotEmpty()) {
                val placed = spaces.filter { it.id in spaceCentersInRoot }
                if (placed.isNotEmpty()) {
                    val ys = FloatArray(placed.size) { (spaceCentersInRoot.getValue(placed[it].id) - originY) / density }
                    SpaceGlow.colorsAt(ys, placed.map { SpaceGlowColors[it.iconAsset] }, spSpring.y)
                } else targetColors
            } else targetColors

            moving = colA[0].step(cols.first.r, dt, 11f, 0.90f) || moving
            moving = colA[1].step(cols.first.g, dt, 11f, 0.90f) || moving
            moving = colA[2].step(cols.first.b, dt, 11f, 0.90f) || moving
            moving = colB[0].step(cols.second.r, dt, 11f, 0.90f) || moving
            moving = colB[1].step(cols.second.g, dt, 11f, 0.90f) || moving
            moving = colB[2].step(cols.second.b, dt, 11f, 0.90f) || moving

            sinceSelect = min(sinceSelect + dt, GLINT_DONE)
            time = (time + dt) % 3600f
            active = true
            publish()

            val glinting = sinceSelect < GLINT_DONE
            if (!moving && !glinting) {
                // At rest, park with zero CPU/GPU wakeups until selection, scroll, or layout changes
                // (matching Web, Apple, Windows, and Linux).
                val savedSpY = selSpace?.let { spaceCentersInRoot[it] }
                val savedRoot = rootBounds
                val savedFooterBot = railViewportBottomInRoot
                val savedHasFooter = hasRailFooter
                snapshotFlow {
                    listOf(
                        selectedSpaceState.value,
                        activeRowKeyState.value,
                        inDirectState.value,
                        activeRowShown,
                        selSpace?.let { spaceCentersInRoot[it] },
                        rowKey?.let { rowRectsInRoot[it] },
                        coveredState.value,
                        rootBounds,
                        railViewportBottomInRoot,
                        hasRailFooter,
                    )
                }.first {
                    val nextSp = if (inDirectState.value) null else selectedSpaceState.value
                    val nextRowKey = if (inDirectState.value || activeRowShown) activeRowKeyState.value else null
                    nextSp != selSpace || nextRowKey != rowKey ||
                        inDirectState.value != inDirect || coveredState.value != covered ||
                        (selSpace?.let { spaceCentersInRoot[it] }) != savedSpY ||
                        (nextRowKey?.let { rowRectsInRoot[it] }) != rawRowRect ||
                        rootBounds != savedRoot ||
                        railViewportBottomInRoot != savedFooterBot ||
                        hasRailFooter != savedHasFooter
                }
                wokeFromIdle = true
            }
        }
    }
}

internal val LocalNavGlow = compositionLocalOf<NavGlowHostState?> { null }

@Composable internal fun rememberNavGlowHostState(
    spaces: List<Space>,
    selectedSpaceId: String?,
    activeRowKey: String?,
    inDirect: Boolean,
    activeDirectAsset: String?,
    /** The phone's conversation covers Browse, or is sliding over it. */
    covered: Boolean = false,
): NavGlowHostState {
    val density = LocalDensity.current.density
    val still = glowStill()
    val paused = covered || LocalSpaceGlowPaused.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val host = remember { NavGlowHostState() }
    val shader = remember {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) runCatching { NavGlowShader() }.getOrNull() else null
    }
    host.sharedShader = shader
    host.hasShader = shader != null
    val spacesState = rememberUpdatedState(spaces)
    val spaceState = rememberUpdatedState(selectedSpaceId)
    val rowKeyState = rememberUpdatedState(activeRowKey)
    val directState = rememberUpdatedState(inDirect)
    val dmAssetState = rememberUpdatedState(activeDirectAsset)
    val coveredState = rememberUpdatedState(paused)
    LaunchedEffect(lifecycle, still, density) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            host.run(density, spacesState, spaceState, rowKeyState, directState, dmAssetState, coveredState, still)
        }
    }
    return host
}

/** Draws the rail slice (`0..railWidth`) of the unified nav glow behind the rail tiles. */
@Composable internal fun Modifier.navGlowRail(host: NavGlowHostState?): Modifier {
    if (host == null) return this
    return this
        .onGloballyPositioned { coords ->
            host.railWidthPx = coords.size.width.toFloat()
        }
        .drawBehind {
            if (!host.active) return@drawBehind
            val frame = host.currentFrame(density)
            val shader = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) host.sharedShader as? NavGlowShader else null
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && shader != null) {
                shader.drawSlice(this, frame, leftOffset = 0f, topOffset = 0f)
            } else if (frame.spacePresence > 0.2f && frame.spaceY - frame.tileHalf < frame.railBottom) {
                val r = (frame.tileRadius + 2f) * density
                val hw = (frame.tileHalf + 2.5f) * density
                val topLeft = Offset((frame.spaceX - frame.tileHalf - 2.5f) * density, (frame.spaceY - frame.tileHalf - 2.5f) * density)
                val rim = frame.colors.first
                clipRect(bottom = frame.railBottom * density) {
                    drawRoundRect(Color(frame.sidebar.r, frame.sidebar.g, frame.sidebar.b), topLeft, Size(hw * 2f, hw * 2f), CornerRadius(r))
                    drawRoundRect(Color(rim.r, rim.g, rim.b), topLeft, Size(hw * 2f, hw * 2f), CornerRadius(r), style = Stroke(1.5.dp.toPx()))
                }
            }
        }
}

/** Draws the sidebar slice (`railWidth..railWidth + sidebarWidth`) behind channel & DM rows. */
@Composable internal fun Modifier.navGlowSidebar(host: NavGlowHostState?): Modifier {
    if (host == null) return this
    return this
        .onGloballyPositioned { coords ->
            host.sidebarTopInRoot = coords.boundsInRoot().top
        }
        .drawBehind {
            if (!host.active) return@drawBehind
            val frame = host.currentFrame(density)
            val topOff = host.sidebarTopOffsetDp(density)
            val shader = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) host.sharedShader as? NavGlowShader else null
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && shader != null) {
                shader.drawSlice(this, frame, leftOffset = frame.railWidth, topOffset = topOff)
            } else if (frame.rowPresence > 0.2f) {
                val r = frame.rowRadius * density
                val topLeft = Offset((frame.rowX - frame.rowHalfW - frame.railWidth) * density, (frame.rowY - frame.rowHalfH - topOff) * density)
                val sz = Size(frame.rowHalfW * 2f * density, frame.rowHalfH * 2f * density)
                val rim = frame.colors.first
                drawRoundRect(Color(frame.pillFill.r, frame.pillFill.g, frame.pillFill.b), topLeft, sz, CornerRadius(r))
                drawRoundRect(Color(rim.r, rim.g, rim.b), topLeft, sz, CornerRadius(r), style = Stroke(1.5.dp.toPx()))
            }
        }
}

/** Reports a channel or DM row's bounds in root coordinates to [LocalNavGlow]. */
internal fun Modifier.navGlowRowBounds(host: NavGlowHostState?, key: String, dmAvatarAsset: String? = null, isDm: Boolean = false): Modifier {
    if (host == null) return this
    return this.onGloballyPositioned { coords ->
        val b = coords.boundsInRoot()
        if (b.width > 0f && b.height > 0f) {
            if (host.rowRectsInRoot[key] != b) host.rowRectsInRoot[key] = b
            if (isDm) {
                val center = b.center.y to dmAvatarAsset
                if (host.dmCentersInRoot[key] != center) host.dmCentersInRoot[key] = center
            }
        }
    }
}

