package chat.caper.android

import android.content.Context
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMuxer
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import chat.caper.android.data.VoiceMessages
import chat.caper.android.voice.VoiceNoteCapture
import java.io.File
import java.nio.ByteBuffer
import kotlin.math.PI
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.random.Random

internal enum class VoiceStrataTheme { PRISMATIC, BOTANICAL }

internal data class VoiceStrataSeed(
    val colors: List<Color>,
    val freqA: Double,
    val freqB: Double,
    val phaseA: Double,
    val phaseB: Double,
    val jitter: Double,
) {
    companion object {
        val PRISMATIC_PALETTE = listOf(
            Color(0xFFA780F2),
            Color(0xFF68AFEC),
            Color(0xFF63D2C1),
            Color(0xFFD7CD82),
            Color(0xFFE58BB7),
        )
        val BOTANICAL_PALETTE = listOf(
            Color(0xFF4CC970),
            Color(0xFF77A659),
            Color(0xFFB9D9A3),
            Color(0xFF638E46),
            Color(0xFFD8ECCB),
        )

        fun random(theme: VoiceStrataTheme): VoiceStrataSeed {
            val base = if (theme == VoiceStrataTheme.PRISMATIC) PRISMATIC_PALETTE else BOTANICAL_PALETTE
            return VoiceStrataSeed(
                colors = base.shuffled(Random),
                freqA = 2.3 + Random.nextDouble() * 2.1,
                freqB = 5.5 + Random.nextDouble() * 3.5,
                phaseA = Random.nextDouble() * PI * 2.0,
                phaseB = Random.nextDouble() * PI * 2.0,
                jitter = 0.72 + Random.nextDouble() * 0.60,
            )
        }

        /** Deterministic prismatic seed hashed from waveform levels so each sent voice note
         * keeps its own randomized prismatic palette across recompositions. */
        fun fromWaveform(levels: FloatArray?): VoiceStrataSeed {
            var h = -3750763034362895579L // 0xcbf29ce484222325
            if (levels != null) {
                for (v in levels) {
                    val b = (v.coerceIn(0f, 1f) * 255f).roundToInt().toLong()
                    h = (h xor b) * 1099511628211L
                }
            }
            val rng = Random(if (h == 0L) 0x9e3779b9L else h)
            return VoiceStrataSeed(
                colors = PRISMATIC_PALETTE.shuffled(rng),
                freqA = 2.3 + rng.nextDouble() * 2.1,
                freqB = 5.5 + rng.nextDouble() * 3.5,
                phaseA = rng.nextDouble() * PI * 2.0,
                phaseB = rng.nextDouble() * PI * 2.0,
                jitter = 0.72 + rng.nextDouble() * 0.60,
            )
        }
    }
}

/** 4-layer Multi-strata Signal Drift ring buffer with organic turbulence and wide 38% left fade. */
internal class VoiceStrataMeter(theme: VoiceStrataTheme = VoiceStrataTheme.PRISMATIC) {
    var theme: VoiceStrataTheme = theme
        private set
    var seed: VoiceStrataSeed = VoiceStrataSeed.random(theme)
        private set

    private val rings = Array(LAYER_COUNT) { DoubleArray(HISTORY_COUNT) { 0.04 } }
    private var head = 0
    private val smoothed = doubleArrayOf(0.06, 0.05, 0.04, 0.03)
    private var time = 0.0

    fun reset(theme: VoiceStrataTheme) {
        this.theme = theme
        this.seed = VoiceStrataSeed.random(theme)
        for (l in 0 until LAYER_COUNT) rings[l].fill(0.04)
        head = 0
        smoothed[0] = 0.06
        smoothed[1] = 0.05
        smoothed[2] = 0.04
        smoothed[3] = 0.03
        time = 0.0
    }

    fun sample(level: Float) {
        // Stretch -43..-24 dBFS to full height so conversational speech
        // (about -30 dBFS) already reaches three-quarters height.
        val shaped = ((level.toDouble() - 0.14) / 0.38).coerceIn(0.0, 1.0).pow(0.7)
        time += 0.16
        head = (head + 1) % HISTORY_COUNT
        for (layer in 0 until LAYER_COUNT) {
            val rate = if (shaped > smoothed[layer]) LAYER_ATTACK[layer] else LAYER_DECAY[layer]
            smoothed[layer] += (shaped - smoothed[layer]) * rate
            val turb = 1.0 +
                0.16 * seed.jitter * sin(time * (seed.freqA * 0.45) + seed.phaseA + layer * 1.15) +
                0.09 * seed.jitter * cos(time * (seed.freqB * 0.28) + seed.phaseB + layer * 2.05)
            val floor = 0.055 - layer * 0.008
            rings[layer][head] = (smoothed[layer] * LAYER_GAIN[layer] * turb + floor).coerceIn(floor, 1.0)
        }
    }

    fun level(layer: Int, u: Double, scrollFraction: Double): Double {
        val ring = rings[layer]
        val span = (HISTORY_COUNT - 2).toDouble()
        val pos = (u * span + scrollFraction.coerceIn(0.0, 1.0)).coerceIn(0.0, span)
        val idx0 = pos.toInt()
        val frac = pos - idx0
        val oldest = (head + 1) % HISTORY_COUNT
        val a = ring[(oldest + idx0) % HISTORY_COUNT]
        val b = ring[(oldest + min(HISTORY_COUNT - 1, idx0 + 1)) % HISTORY_COUNT]
        val base = a + (b - a) * frac
        val env = envelope(u)
        val ripple = 1.0 + 0.08 * seed.jitter * sin(u * seed.freqA * 3.1 + seed.phaseA + layer * 0.9)
        return (base * env * ripple).coerceIn(0.02, 1.0)
    }

    companion object {
        const val HISTORY_COUNT = 68
        const val LAYER_COUNT = 4
        val LAYER_ATTACK = doubleArrayOf(0.68, 0.44, 0.28, 0.16)
        val LAYER_DECAY = doubleArrayOf(0.46, 0.26, 0.16, 0.10)
        val LAYER_GAIN = doubleArrayOf(1.0, 0.74, 0.50, 0.30)
        val LAYER_STROKE_DP = floatArrayOf(1.85f, 1.45f, 1.15f, 0.9f)
        val LAYER_ALPHA = floatArrayOf(0.95f, 0.62f, 0.38f, 0.20f)
        val LAYER_FILL = floatArrayOf(0.22f, 0.11f, 0.05f, 0.02f)

        /** Wide 38% smooth left fade + gentle right-edge feather. */
        fun envelope(u: Double): Double {
            val c = u.coerceIn(0.0, 1.0)
            val lt = min(1.0, c / 0.38)
            val left = lt * lt * (3.0 - 2.0 * lt)
            val rt = min(1.0, (1.0 - c) / 0.08)
            val right = rt * rt * (3.0 - 2.0 * rt)
            return left * right
        }
    }
}

internal fun DrawScope.drawStrataWave(
    meter: VoiceStrataMeter,
    scrollFraction: Double,
    phaseShift: Double,
) {
    val w = size.width
    val h = size.height
    if (w <= 4f || h <= 4f) return
    val midY = h * 0.5f
    val maxAmp = max(3f, h * 0.44f)
    val points = (w / (5f * density)).toInt().coerceIn(24, 72)
    val colors = meter.seed.colors

    fun gradientBrush(alpha: Float): Brush {
        val count = max(2, colors.size)
        val stops = Array(count) { i ->
            val u = i.toFloat() / (count - 1).toFloat()
            val edgeAlpha = alpha * VoiceStrataMeter.envelope(max(0.04, u.toDouble())).toFloat()
            u to colors[i % colors.size].copy(alpha = edgeAlpha.coerceIn(0f, 1f))
        }
        return Brush.horizontalGradient(colorStops = stops, startX = 0f, endX = w)
    }

    for (layer in VoiceStrataMeter.LAYER_COUNT - 1 downTo 0) {
        val upperX = FloatArray(points + 1)
        val upperY = FloatArray(points + 1)
        val lowerY = FloatArray(points + 1)
        for (i in 0..points) {
            val u = i.toDouble() / points.toDouble()
            val x = (u * w).toFloat()
            val amp = (meter.level(layer, u, scrollFraction) * maxAmp).toFloat()
            val drift = (sin(u * meter.seed.freqB * 1.4 + phaseShift + layer * 1.3) * min(1.5, amp * 0.14)).toFloat()
            upperX[i] = x
            upperY[i] = midY - amp + drift
            lowerY[i] = midY + amp + drift
        }

        val fillPath = Path().apply {
            moveTo(upperX[0], upperY[0])
            for (i in 1..points) lineTo(upperX[i], upperY[i])
            for (i in points downTo 0) lineTo(upperX[i], lowerY[i])
            close()
        }
        drawPath(fillPath, brush = gradientBrush(VoiceStrataMeter.LAYER_FILL[layer]))

        val strokePath = Path().apply {
            moveTo(upperX[0], upperY[0])
            for (i in 1..points) lineTo(upperX[i], upperY[i])
            moveTo(upperX[0], lowerY[0])
            for (i in 1..points) lineTo(upperX[i], lowerY[i])
        }
        drawPath(
            strokePath,
            brush = gradientBrush(VoiceStrataMeter.LAYER_ALPHA[layer]),
            style = Stroke(
                width = VoiceStrataMeter.LAYER_STROKE_DP[layer] * density,
                cap = StrokeCap.Round,
                join = StrokeJoin.Round,
            ),
        )
    }
}

/** Precomputed static waveform paths, brushes, and strokes cached per (size, density, seed, levels). */
internal class CachedPreviewStrata(
    val width: Float,
    val height: Float,
    val density: Float,
    val fillPaths: Array<Path>,
    val topPaths: Array<Path>,
    val botPaths: Array<Path>,
    val topStrokes: Array<Stroke>,
    val botStrokes: Array<Stroke>,
    val idleFillBrushes: Array<Brush>,
    val idleTopBrushes: Array<Brush>,
    val idleBotBrushes: Array<Brush>,
    val unplayedFillBrushes: Array<Brush>,
    val unplayedTopBrushes: Array<Brush>,
    val unplayedBotBrushes: Array<Brush>,
    val playedFillBrushes: Array<Brush>,
    val playedTopBrushes: Array<Brush>,
    val playedBotBrushes: Array<Brush>,
)

internal fun buildCachedPreviewStrata(
    width: Float,
    height: Float,
    density: Float,
    seed: VoiceStrataSeed,
    levels: FloatArray?,
): CachedPreviewStrata? {
    if (width <= 4f || height <= 4f) return null
    val midY = height * 0.5f
    val points = (width / (4.5f * density)).roundToInt().coerceIn(28, 88)
    val dx = width / (points - 1).toFloat()
    val peaks = VoiceMessages.interpolate(levels, 56)
    val colors = seed.colors

    fun gradientBrush(opacity: Float): Brush {
        val stops = arrayOf(
            0.00f to colors[0 % colors.size].copy(alpha = (opacity * 0.72f).coerceIn(0f, 1f)),
            0.25f to colors[1 % colors.size].copy(alpha = opacity.coerceIn(0f, 1f)),
            0.55f to colors[2 % colors.size].copy(alpha = opacity.coerceIn(0f, 1f)),
            0.82f to colors[3 % colors.size].copy(alpha = opacity.coerceIn(0f, 1f)),
            1.00f to colors[4 % colors.size].copy(alpha = (opacity * 0.80f).coerceIn(0f, 1f)),
        )
        return Brush.horizontalGradient(colorStops = stops, startX = 0f, endX = width)
    }

    val radii = doubleArrayOf(2.6, 1.5, 0.7, 0.25)
    val scales = floatArrayOf(1.08f, 0.90f, 0.68f, 0.42f)

    fun samplePeak(u: Double, radius: Double): Double {
        if (peaks.isEmpty()) return 0.18
        val center = u * (peaks.size - 1)
        val span = ceil(radius * 2.0).toInt()
        val base = center.roundToInt()
        val last = peaks.size - 1
        var sum = 0.0
        var weight = 0.0
        for (d in -span..span) {
            val idx = (base + d).coerceIn(0, last)
            val wt = exp(-(d * d).toDouble() / (2.0 * radius * radius))
            sum += peaks[idx].toDouble() * wt
            weight += wt
        }
        return if (weight > 0.0) sum / weight else 0.18
    }

    val profiles = Array(4) { layer ->
        val maxAmp = height * 0.45f * scales[layer]
        val r = radii[layer]
        FloatArray(points) { i ->
            val u = i.toDouble() / (points - 1).toDouble()
            val edgeL = sin(min(1.0, u / 0.08) * (PI / 2.0))
            val edgeR = sin(min(1.0, (1.0 - u) / 0.08) * (PI / 2.0))
            val env = max(0.18, edgeL * edgeR)
            val v = samplePeak(u, r).pow(0.78).coerceIn(0.06, 1.0)
            val ripple = 1.0 + 0.09 * seed.jitter * sin(u * seed.freqA * 3.1 + seed.phaseA + layer * 0.9)
            max(0.8 * env, v * ripple * maxAmp * env).toFloat()
        }
    }

    val fillPaths = Array(2) { idx ->
        val prof = profiles[idx]
        Path().apply {
            moveTo(0f, midY - prof[0])
            for (i in 1 until points) lineTo(i * dx, midY - prof[i])
            for (i in points - 1 downTo 0) lineTo(i * dx, midY + prof[i])
            close()
        }
    }
    val topPaths = Array(4) { idx ->
        val prof = profiles[idx]
        Path().apply {
            moveTo(0f, midY - prof[0])
            for (i in 1 until points) lineTo(i * dx, midY - prof[i])
        }
    }
    val botPaths = Array(4) { idx ->
        val prof = profiles[idx]
        Path().apply {
            moveTo(0f, midY + prof[0])
            for (i in 1 until points) lineTo(i * dx, midY + prof[i])
        }
    }
    val strokeWidths = floatArrayOf(1.0f, 1.55f, 1.15f, 1.0f)
    val strokeAlphas = floatArrayOf(0.50f, 0.94f, 0.72f, 0.66f)
    val fillAlphas = floatArrayOf(0.17f, 0.22f)
    val topStrokes = Array(4) { idx ->
        Stroke(width = strokeWidths[idx] * density, cap = StrokeCap.Round, join = StrokeJoin.Round)
    }
    val botStrokes = Array(4) { idx ->
        Stroke(width = strokeWidths[idx] * 0.82f * density, cap = StrokeCap.Round, join = StrokeJoin.Round)
    }
    fun buildFills(intensity: Float) = Array(2) { idx -> gradientBrush(fillAlphas[idx] * intensity) }
    fun buildTops(intensity: Float) = Array(4) { idx -> gradientBrush(strokeAlphas[idx] * intensity) }
    fun buildBots(intensity: Float) = Array(4) { idx -> gradientBrush(strokeAlphas[idx] * intensity * 0.58f) }

    return CachedPreviewStrata(
        width = width,
        height = height,
        density = density,
        fillPaths = fillPaths,
        topPaths = topPaths,
        botPaths = botPaths,
        topStrokes = topStrokes,
        botStrokes = botStrokes,
        idleFillBrushes = buildFills(0.92f),
        idleTopBrushes = buildTops(0.92f),
        idleBotBrushes = buildBots(0.92f),
        unplayedFillBrushes = buildFills(0.42f),
        unplayedTopBrushes = buildTops(0.42f),
        unplayedBotBrushes = buildBots(0.42f),
        playedFillBrushes = buildFills(1.0f),
        playedTopBrushes = buildTops(1.0f),
        playedBotBrushes = buildBots(1.0f),
    )
}

internal fun DrawScope.drawCachedPreviewStrata(
    cached: CachedPreviewStrata,
    progress: Float,
    showPlayhead: Boolean = false,
) {
    val w = cached.width
    val h = cached.height
    val d = cached.density
    val clamped = progress.coerceIn(0f, 1f)

    fun paint(fills: Array<Brush>, tops: Array<Brush>, bots: Array<Brush>) {
        for (i in 0 until 2) drawPath(cached.fillPaths[i], brush = fills[i])
        for (i in 0 until 4) {
            drawPath(cached.topPaths[i], brush = tops[i], style = cached.topStrokes[i])
            drawPath(cached.botPaths[i], brush = bots[i], style = cached.botStrokes[i])
        }
    }

    if (!showPlayhead && clamped <= 0.002f) {
        clipRect(0f, 0f, w, h) {
            paint(cached.idleFillBrushes, cached.idleTopBrushes, cached.idleBotBrushes)
        }
        return
    }

    val splitX = clamped * w
    clipRect(splitX, 0f, w, h) {
        paint(cached.unplayedFillBrushes, cached.unplayedTopBrushes, cached.unplayedBotBrushes)
    }
    if (splitX > 0f) {
        clipRect(0f, 0f, splitX, h) {
            paint(cached.playedFillBrushes, cached.playedTopBrushes, cached.playedBotBrushes)
        }
    }

    if (showPlayhead || clamped < 0.998f) {
        val lineX = splitX.coerceIn(1.5f * d, w - 1.5f * d)
        drawLine(
            color = Color(0xFFF4F4F6).copy(alpha = 0.92f),
            start = Offset(lineX, 3f * d),
            end = Offset(lineX, h - 3f * d),
            strokeWidth = 1.5f * d,
            cap = StrokeCap.Round,
        )
    }
}

/** Static scrubbable Multi-strata prismatic waveform for voice-note previews and sent voice notes. */
internal fun DrawScope.drawPreviewStrataWave(
    seed: VoiceStrataSeed,
    levels: FloatArray?,
    progress: Float,
    showPlayhead: Boolean = false,
) {
    val w = size.width
    val h = size.height
    if (w <= 4f || h <= 4f) return
    val midY = h * 0.5f
    val points = (w / (4.5f * density)).roundToInt().coerceIn(28, 88)
    val dx = w / (points - 1).toFloat()
    val peaks = VoiceMessages.interpolate(levels, 56)
    val clamped = progress.coerceIn(0f, 1f)
    val colors = seed.colors

    fun gradientBrush(opacity: Float): Brush {
        val stops = arrayOf(
            0.00f to colors[0 % colors.size].copy(alpha = (opacity * 0.72f).coerceIn(0f, 1f)),
            0.25f to colors[1 % colors.size].copy(alpha = opacity.coerceIn(0f, 1f)),
            0.55f to colors[2 % colors.size].copy(alpha = opacity.coerceIn(0f, 1f)),
            0.82f to colors[3 % colors.size].copy(alpha = opacity.coerceIn(0f, 1f)),
            1.00f to colors[4 % colors.size].copy(alpha = (opacity * 0.80f).coerceIn(0f, 1f)),
        )
        return Brush.horizontalGradient(colorStops = stops, startX = 0f, endX = w)
    }

    val radii = doubleArrayOf(2.6, 1.5, 0.7, 0.25)
    val scales = floatArrayOf(1.08f, 0.90f, 0.68f, 0.42f)

    fun samplePeak(u: Double, radius: Double): Double {
        if (peaks.isEmpty()) return 0.18
        val center = u * (peaks.size - 1)
        val span = ceil(radius * 2.0).toInt()
        val base = center.roundToInt()
        val last = peaks.size - 1
        var sum = 0.0
        var weight = 0.0
        for (d in -span..span) {
            val idx = (base + d).coerceIn(0, last)
            val wt = exp(-(d * d).toDouble() / (2.0 * radius * radius))
            sum += peaks[idx].toDouble() * wt
            weight += wt
        }
        return if (weight > 0.0) sum / weight else 0.18
    }

    val profiles = Array(4) { layer ->
        val maxAmp = h * 0.45f * scales[layer]
        val r = radii[layer]
        FloatArray(points) { i ->
            val u = i.toDouble() / (points - 1).toDouble()
            val edgeL = sin(min(1.0, u / 0.08) * (PI / 2.0))
            val edgeR = sin(min(1.0, (1.0 - u) / 0.08) * (PI / 2.0))
            val env = max(0.18, edgeL * edgeR)
            val v = samplePeak(u, r).pow(0.78).coerceIn(0.06, 1.0)
            val ripple = 1.0 + 0.09 * seed.jitter * sin(u * seed.freqA * 3.1 + seed.phaseA + layer * 0.9)
            max(0.8 * env, v * ripple * maxAmp * env).toFloat()
        }
    }

    fun paintStrata(intensity: Float) {
        for ((idx, alpha) in listOf(0 to 0.17f * intensity, 1 to 0.22f * intensity)) {
            val prof = profiles[idx]
            val fillPath = Path().apply {
                moveTo(0f, midY - prof[0])
                for (i in 1 until points) lineTo(i * dx, midY - prof[i])
                for (i in points - 1 downTo 0) lineTo(i * dx, midY + prof[i])
                close()
            }
            drawPath(fillPath, brush = gradientBrush(alpha))
        }

        val specs = listOf(
            Triple(0, 1.0f, 0.50f),
            Triple(1, 1.55f, 0.94f),
            Triple(2, 1.15f, 0.72f),
            Triple(3, 1.0f, 0.66f),
        )
        for ((idx, lw, alpha) in specs) {
            val prof = profiles[idx]
            val topPath = Path().apply {
                moveTo(0f, midY - prof[0])
                for (i in 1 until points) lineTo(i * dx, midY - prof[i])
            }
            drawPath(
                topPath,
                brush = gradientBrush(alpha * intensity),
                style = Stroke(width = lw * density, cap = StrokeCap.Round, join = StrokeJoin.Round),
            )
            val botPath = Path().apply {
                moveTo(0f, midY + prof[0])
                for (i in 1 until points) lineTo(i * dx, midY + prof[i])
            }
            drawPath(
                botPath,
                brush = gradientBrush(alpha * intensity * 0.58f),
                style = Stroke(width = lw * 0.82f * density, cap = StrokeCap.Round, join = StrokeJoin.Round),
            )
        }
    }

    if (!showPlayhead && clamped <= 0.002f) {
        clipRect(0f, 0f, w, h) { paintStrata(0.92f) }
        return
    }

    val splitX = clamped * w
    clipRect(splitX, 0f, w, h) { paintStrata(0.42f) }
    if (splitX > 0f) {
        clipRect(0f, 0f, splitX, h) { paintStrata(1.0f) }
    }

    if (showPlayhead || clamped < 0.998f) {
        val lineX = splitX.coerceIn(1.5f * density, w - 1.5f * density)
        drawLine(
            color = Color(0xFFF4F4F6).copy(alpha = 0.92f),
            start = Offset(lineX, 3f * density),
            end = Offset(lineX, h - 3f * density),
            strokeWidth = 1.5f * density,
            cap = StrokeCap.Round,
        )
    }
}

/** Stitches two recorded AAC/M4A takes into one seamless voice note for `+ Resume`. */
internal fun mergeVoiceRecordingsBlocking(
    context: Context,
    first: VoiceRecording,
    second: VoiceRecording,
): VoiceRecording? {
    val outFile = File(context.cacheDir, "voice-merged-${System.nanoTime()}.m4a")
    var muxer: MediaMuxer? = null
    return try {
        val inputs = listOf(first.file, second.file)
        var trackIndex = -1
        var timeOffsetUs = 0L
        val buffer = ByteBuffer.allocate(256 * 1024)
        val info = MediaCodec.BufferInfo()

        for (file in inputs) {
            val extractor = MediaExtractor()
            try {
                extractor.setDataSource(file.absolutePath)
                var audioTrack = -1
                var format: MediaFormat? = null
                for (i in 0 until extractor.trackCount) {
                    val f = extractor.getTrackFormat(i)
                    val mime = f.getString(MediaFormat.KEY_MIME) ?: continue
                    if (mime.startsWith("audio/")) {
                        audioTrack = i
                        format = f
                        break
                    }
                }
                if (audioTrack < 0 || format == null) continue
                extractor.selectTrack(audioTrack)
                if (muxer == null) {
                    muxer = MediaMuxer(outFile.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
                    trackIndex = muxer.addTrack(format)
                    muxer.start()
                }
                var lastPtsUs = 0L
                while (true) {
                    val sampleSize = extractor.readSampleData(buffer, 0)
                    if (sampleSize < 0) break
                    val sampleTime = extractor.sampleTime.coerceAtLeast(0L)
                    lastPtsUs = max(lastPtsUs, sampleTime)
                    info.offset = 0
                    info.size = sampleSize
                    info.presentationTimeUs = timeOffsetUs + sampleTime
                    // Extractor and codec flags are different sets; a sync sample is a key frame.
                    info.flags = if (extractor.sampleFlags and MediaExtractor.SAMPLE_FLAG_SYNC != 0) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0
                    muxer.writeSampleData(trackIndex, buffer, info)
                    extractor.advance()
                }
                timeOffsetUs += lastPtsUs + 22_000L
            } finally {
                extractor.release()
            }
        }
        muxer?.stop()
        muxer?.release()
        muxer = null

        // Measured from the stitched file, so each take gets the share of the waveform it plays for.
        VoiceNoteCapture.measure(outFile)?.let { (durationMs, envelope) ->
            return VoiceRecording(
                outFile,
                durationMs.coerceAtMost(VoiceMessages.MAX_DURATION_MS),
                VoiceMessages.encodeWaveform(VoiceMessages.waveform(envelope)),
            )
        }
        val combinedDurationMs = (first.durationMs + second.durationMs).coerceAtMost(VoiceMessages.MAX_DURATION_MS)
        val waveA = VoiceMessages.decodeWaveform(first.waveform)
        val waveB = VoiceMessages.decodeWaveform(second.waveform)
        val mergedPeaks = if (waveA != null && waveB != null) {
            val all = FloatArray(waveA.size + waveB.size)
            waveA.copyInto(all, 0)
            waveB.copyInto(all, waveA.size)
            val out = ByteArray(64) { i ->
                val pos = i.toFloat() * (all.size - 1).coerceAtLeast(0) / 63f
                val lo = pos.toInt().coerceIn(0, all.lastIndex)
                val hi = (lo + 1).coerceAtMost(all.lastIndex)
                val frac = pos - lo
                val v = all[lo] + (all[hi] - all[lo]) * frac
                (v * 255f).toInt().coerceIn(0, 255).toByte()
            }
            VoiceMessages.encodeWaveform(out)
        } else {
            second.waveform
        }
        VoiceRecording(outFile, combinedDurationMs, mergedPeaks)
    } catch (_: Throwable) {
        runCatching { muxer?.release() }
        outFile.delete()
        null
    }
}
