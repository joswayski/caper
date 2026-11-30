package chat.caper.android

import android.content.Context
import android.graphics.Bitmap
import android.graphics.RuntimeShader
import android.os.Build
import androidx.annotation.RequiresApi
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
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
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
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
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sign
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * The selected space's liquid glow in the space rail, a line-for-line port of
 * `apps/native/client/src/space_glow.rs` (keep them in step): a plate in the
 * sidebar's colour that melts out of the sidebar around the selected tile,
 * rimmed in the space icon's own colours. Switching spaces flows the plate to
 * the new tile on a spring, coating each tile it passes and picking up its
 * colours; a light sweeps the rim once on arrival. Tiles cast soft shadows on
 * the light.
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

    /** How far from the liquid's ends a plate drains away or swells out, in points. */
    private const val DRAIN = 26f

    /** How wide the gooey necks between the liquid's shapes are, in points. */
    private const val GOO = 16f

    /** How far around the trailing end its body and the plate it drains reach. */
    const val TAIL_REACH = 60f

    /** The share of a glide the trailing end waits before following. */
    private const val TAIL_WAIT = 0.12f

    /** One frame's inputs. */
    class Frame(
        /** The rail's width, its right edge meeting the sidebar. */
        val railWidth: Float,
        /** Half a tile's side and its corner radius. */
        val tileHalf: Float,
        val tileRadius: Float,
        /** Every space tile's centre y, top to bottom; tiles sit centred in the rail. */
        val tiles: FloatArray,
        /**
         * The liquid's leading end and its velocity (points per second), from [Spring]; [tail],
         * [source] and [target] below complete it.
         */
        val y: Float,
        val velocity: Float,
        /** Seconds since the selection changed, for the rim's light sweep. */
        val sinceSelect: Float,
        /** A free-running clock in seconds, for the glow's slow drift and breathing. */
        val time: Float,
        /** The two glow colours where the plate is now, from [colorsAt]. */
        val colors: Pair<Rgb, Rgb>,
        /** The sidebar's colour, which the plate is filled with. */
        val sidebar: Rgb,
        /** The liquid's trailing end: it parts from [y] as the liquid stretches between tiles. */
        val tail: Float = y,
        /** The tiles the liquid drains from and swells into; the same tile at rest. */
        val source: Float = y,
        val target: Float = y,
    )

    /**
     * The liquid's motion toward the selected tile. Its leading end glides eased out: it leaves at
     * speed and settles without overshoot, longer for longer trips (about 0.28 s to the next tile, at
     * most 0.42 s). Its trailing end holds back, then eases in and out behind it, so the liquid
     * stretches out of one tile and gathers into the next. A new target mid-flight starts a new glide
     * from where both ends are, the leading end keeping its speed when it already heads that way.
     */
    class Spring private constructor(start: Float) {
        var y = start
            private set
        var velocity = 0f
            private set
        /** The trailing end. */
        var tail = start
            private set
        /** Where the liquid drains from: where the glide set off at rest, kept through new targets. */
        var source = start
            private set
        /** Where the liquid swells into: the glide's end. */
        val target get() = to
        private var from = start
        private var tailFrom = start
        private var to = start
        private var startVelocity = 0f
        private var elapsed = 0f
        private var duration = 0f

        /** Advances [dt] seconds toward [target]. Returns false once settled. */
        fun step(target: Float, dt: Float): Boolean {
            if (target != to) {
                val span = target - y
                if (duration <= 0f) source = y
                duration = min(0.24f + abs(span) * 0.0008f, 0.42f)
                // Leaves at twice the average speed (an ease-out), or faster if it is already moving
                // that way; three times is the most that never overshoots.
                val average = abs(span / duration)
                val toward = velocity * sign(span)
                startVelocity = sign(span) * toward.coerceIn(2f * average, 3f * average)
                tailFrom = tail
                from = y
                to = target
                elapsed = 0f
            }
            // At most 1/30 s a step, so a frame the app was too busy to draw slows the glide rather
            // than making it jump.
            elapsed = min(elapsed + dt.coerceIn(0f, 1f / 30f), duration)
            val t = if (duration > 0f) elapsed / duration else 1f
            if (t >= 1f) {
                y = target; velocity = 0f; tail = target; source = target; from = target; tailFrom = target
                startVelocity = 0f; elapsed = 0f; duration = 0f
                return false
            }
            // A cubic from (from, startVelocity) to (to, at rest).
            val span = to - from
            val (t2, t3) = t * t to t * t * t
            y = from + span * (3f * t2 - 2f * t3) + startVelocity * duration * (t3 - 2f * t2 + t)
            velocity = span * (6f * t - 6f * t2) / duration + startVelocity * (3f * t2 - 4f * t + 1f)
            // The trailing end waits a moment, then follows eased in and out.
            val u = ((t - TAIL_WAIT) / (1f - TAIL_WAIT)).coerceIn(0f, 1f)
            tail = tailFrom + (to - tailFrom) * u * u * (3f - 2f * u)
            return true
        }

        companion object {
            fun at(y: Float) = Spring(y)
        }
    }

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
        // The line's own falloff, then a long soft halo that is gone by SPILL.
        val x = soft(beyond, pixel)
        val s = edge[4] * (0.45f * exp(-x / 1.3f) + 0.55f * exp(-x / 6f)) * (1f - smoothstep(SPILL - 6f, SPILL, x))
        return floatArrayOf(edge[5] * s, edge[6] * s, edge[7] * s, s)
    }

    /** |x| rounded off within a device pixel of zero, so a line no thinner than a pixel stays smooth. */
    private fun soft(x: Float, pixel: Float) = sqrt(x * x + pixel * pixel) - pixel

    /**
     * A plate around the tile at [t], [a] of the way out of the sidebar: at 0 a sliver past the rail's
     * edge, too far to touch it; at 1 around the tile, running on under the sidebar.
     */
    private fun plateAt(f: Frame, px: Float, py: Float, t: Float, a: Float): Float {
        val left = mix(f.railWidth + 9.5f, 6f, a)
        val right = f.railWidth + 10f
        val halfW = (right - left) * 0.5f
        val halfH = mix(9f, f.tileHalf + 5f, a)
        return sdBox(px - (left + right) * 0.5f, py - t, halfW, halfH, min(min(f.tileRadius + 2f, halfW), halfH))
    }

    /** How far out of the sidebar a plate at [t] is with the liquid's end at [end]. */
    private fun drained(end: Float, t: Float) = smoothstep(DRAIN, 0f, abs(end - t))

    /** The rail's colour at a point, then the rim's strength and the light's colour there. */
    private fun shadeRail(f: Frame, tiles: FloatArray, px: Float, py: Float, pixel: Float): FloatArray {
        val w = f.railWidth
        val h = f.tileHalf
        val cx = w * 0.5f
        val qx = px - cx
        val qy = py - f.y
        // The source's plate drains into the sidebar as the trailing end leaves it, and the target's
        // swells out as the leading end arrives; between the ends the liquid's body runs down the
        // gutter by the rail's edge, thinning as it stretches, joined to both by gooey necks.
        var plate = plateAt(f, px, py, f.target, drained(f.y, f.target))
        if (f.source != f.target) plate = smin(plate, plateAt(f, px, py, f.source, drained(f.tail, f.source)), GOO)
        val length = abs(f.y - f.tail)
        val body = 10f * sqrt(40f / (40f + length))
        plate = smin(plate, sdBox(px - (w - 3f), py - (f.y + f.tail) * 0.5f, body, length * 0.5f + body, body), GOO)
        // Away from the plate and the rail's edge nothing is drawn (exact: every
        // term below is zero there).
        if (plate > 16f && px < w - 12f) return FloatArray(8)
        var shadow = 1f
        for (t in tiles) {
            // Every other tile casts a soft shadow on the light, from slightly above.
            val away = (t - f.y) / 22f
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
        val rim = exp(-soft(d, pixel) / 1.3f) * edge * 0.95f * breathe * mix(1f, shadow, 0.6f) * inner
        val haze = if (d >= 0f) exp(-d / 10f) * nearPlate * 0.45f * breathe * shadow else 0f
        val sweepAt = -(PI.toFloat() / 2f) + f.sinceSelect * 7f
        val off = atan2(sin(angle - sweepAt), cos(angle - sweepAt))
        val sweep = exp(-off * off * 5f) * (1f - smoothstep(0.2f, 1.1f, f.sinceSelect)) * nearPlate
        val light = wash + rim + haze
        val white = sweep * (rim * 1.3f + haze)
        val alpha = (fill + light + sweep * rim).coerceIn(0f, 1f)
        // The light covers the plate rather than adding to it, so it still shows on
        // light themes' near-white sidebars.
        val cover = 1f - min(light, 1f)
        val channel = { i: Int -> min(f.sidebar[i] * fill * cover + c[i] * light + white, alpha) }
        return floatArrayOf(channel(0), channel(1), channel(2), alpha, rim, c[0], c[1], c[2])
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
}

/** Seconds after a selection change when the rim's light sweep has faded out. */
private const val SWEEP_DONE = 1.1f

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
uniform float tail;
uniform float source;
uniform float target;
uniform float sinceSelect;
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

const float DRAIN = 26.0;
const float GOO = 16.0;

float plateAt(float px, float py, float t, float a) {
    float left = mix(railWidth + 9.5, 6.0, a);
    float right = railWidth + 10.0;
    float halfW = (right - left) * 0.5;
    float halfH = mix(9.0, tileHalf + 5.0, a);
    return sdBox(px - (left + right) * 0.5, py - t, halfW, halfH, min(min(tileRadius + 2.0, halfW), halfH));
}

float drained(float end, float t) {
    return smoothstepClamped(DRAIN, 0.0, abs(end - t));
}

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
    float plate = plateAt(px, py, target, drained(plateY, target));
    if (source != target) plate = smin(plate, plateAt(px, py, source, drained(tail, source)), GOO);
    float len = abs(plateY - tail);
    float body = 10.0 * sqrt(40.0 / (40.0 + len));
    plate = smin(plate, sdBox(px - (w - 3.0), py - (plateY + tail) * 0.5, body, len * 0.5 + body, body), GOO);
    if (plate > 16.0 && px < w - 12.0) {
        return half4(0.0);
    }
    float shadow = 1.0;
    for (int i = 0; i < $MAX_TILES; i++) {
        float t = tiles[i];
        float away = (t - plateY) / 22.0;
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
    float rim = exp(-soft(d) / 1.3) * edge * 0.95 * breathe * mix(1.0, shadow, 0.6) * inner;
    float haze = d >= 0.0 ? exp(-d / 10.0) * nearPlate * 0.45 * breathe * shadow : 0.0;
    float sweepAt = -1.5707964 + sinceSelect * 7.0;
    float off = atan(sin(angle - sweepAt), cos(angle - sweepAt));
    float sweep = exp(-off * off * 5.0) * (1.0 - smoothstepClamped(0.2, 1.1, sinceSelect)) * nearPlate;
    if (beyond > 0.0) {
        float x = soft(beyond);
        float s = rim * (0.45 * exp(-x / 1.3) + 0.55 * exp(-x / 6.0)) * (1.0 - smoothstepClamped(SPILL - 6.0, SPILL, x));
        return half4(c * s, s);
    }
    float light = wash + rim + haze;
    float white = sweep * (rim * 1.3 + haze);
    float alpha = clamp(fill + light + sweep * rim, 0.0, 1.0);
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
        shader.setFloatUniform("tail", f.tail)
        shader.setFloatUniform("source", f.source)
        shader.setFloatUniform("target", f.target)
        shader.setFloatUniform("sinceSelect", f.sinceSelect)
        shader.setFloatUniform("time", f.time)
        shader.setFloatUniform("colorA", a.r, a.g, a.b)
        shader.setFloatUniform("colorB", b.r, b.g, b.b)
        shader.setFloatUniform("sidebar", f.sidebar.r, f.sidebar.g, f.sidebar.b)
        // The rail and the spill past its edge, which the rail's zIndex draws over the sidebar.
        // REACH around the leading end, and the trailing end with the plate it drains.
        val top = min(f.y - SpaceGlow.REACH, f.tail - SpaceGlow.TAIL_REACH)
        val bottom = max(f.y + SpaceGlow.REACH, f.tail + SpaceGlow.TAIL_REACH)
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
    var tail by mutableFloatStateOf(0f)
    var source by mutableFloatStateOf(0f)
    var target by mutableFloatStateOf(0f)
    var sinceSelect by mutableFloatStateOf(SWEEP_DONE)
    var time by mutableFloatStateOf(0f)
    private var selection: String? = null
    private var glide = SpaceGlow.Spring.at(0f)

    /**
     * Moves the plate toward [target] (the selected tile's centre, in points). Frames run every vsync
     * while the spring moves or the light sweeps, then at about 20 fps for the [drift] alone. [still]
     * (animations off) jumps the plate and freezes the clocks.
     */
    suspend fun run(target: State<Float?>, selected: State<String?>, still: Boolean, drift: Boolean) {
        var last = withFrameNanos { it }
        while (true) {
            val goal = target.value
            val id = selected.value
            if (goal == null) {
                placed = false
                selection = null
                snapshotFlow { target.value }.first { it != null }
                last = withFrameNanos { it }
                continue
            }
            if (id != selection) {
                // Switching spaces sweeps the rim; the first selection only places the plate.
                if (placed && !still) sinceSelect = 0f
                selection = id
            }
            if (!placed || still) {
                y = goal
                velocity = 0f
                tail = goal; source = goal; this.target = goal
                glide = SpaceGlow.Spring.at(goal)
                placed = true
            }
            val moving = y != goal || velocity != 0f
            val sweeping = sinceSelect < SWEEP_DONE
            if (!moving && !sweeping && (still || !drift)) {
                // Nothing changes until the selection or its tile does.
                snapshotFlow { target.value to selected.value }.first { it != (goal to id) }
                last = withFrameNanos { it }
                continue
            }
            if (!moving && !sweeping) delay(50)
            val now = withFrameNanos { it }
            val dt = (now - last) / 1_000_000_000f
            last = now
            if (moving) {
                glide.step(goal, dt)
                y = glide.y
                velocity = glide.velocity
                tail = glide.tail; source = glide.source; this.target = glide.target
            }
            sinceSelect = min(sinceSelect + dt, SWEEP_DONE)
            time += dt
        }
    }
}

/**
 * Draws the selected space's glow behind the rail's tiles. Apply it inside the rail's scroll, after
 * its padding, so it draws in the coordinates the tiles are placed in: [centres] holds each space
 * tile's centre y there, in pixels, and the tiles sit centred across the rail. Nothing draws while no
 * space is selected.
 */
@Composable internal fun Modifier.spaceGlow(spaces: List<Space>, selectedId: String?, centres: Map<String, Float>, tileHalf: Float, tileRadius: Float): Modifier {
    val pixelsPerPoint = LocalDensity.current.density
    val still = reducedMotion()
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    // A device whose AGSL compiler rejects the shader keeps the static plate instead of crashing.
    val shader = remember {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) runCatching { GlowShader() }.getOrNull() else null
    }
    val motion = remember { SpaceGlowMotion() }
    val latestSpaces = rememberUpdatedState(spaces)
    val selection = rememberUpdatedState(selectedId)
    val target = remember(centres, pixelsPerPoint) { derivedStateOf { selection.value?.let { centres[it] }?.div(pixelsPerPoint) } }
    LaunchedEffect(lifecycle, still, shader, target) {
        // Paused while the app is not in front.
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) { motion.run(target, selection, still, drift = shader != null) }
    }
    return drawBehind {
        if (!motion.placed || selection.value == null) return@drawBehind
        val placed = latestSpaces.value.filter { it.id in centres }
        val tiles = FloatArray(placed.size) { centres.getValue(placed[it].id) / density }
        val y = motion.y
        val frame = SpaceGlow.Frame(
            railWidth = size.width / density, tileHalf = tileHalf, tileRadius = tileRadius, tiles = tiles,
            y = y, velocity = motion.velocity, sinceSelect = motion.sinceSelect, time = motion.time,
            colors = SpaceGlow.colorsAt(tiles, placed.map { SpaceGlowColors[it.iconAsset] }, y),
            sidebar = SpaceGlow.Rgb(SurfaceSidebar.red, SurfaceSidebar.green, SurfaceSidebar.blue),
            tail = motion.tail, source = motion.source, target = motion.target,
        )
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && shader != null) shader.draw(this, frame) else drawStaticGlow(frame)
    }
}
