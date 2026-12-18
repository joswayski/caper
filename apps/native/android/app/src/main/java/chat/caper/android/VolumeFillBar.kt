package chat.caper.android

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.hoverable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import chat.caper.android.ui.BorderSubtle
import chat.caper.android.ui.CaperThemeStore
import chat.caper.android.ui.ItemShape
import chat.caper.android.ui.TabularNumbers
import kotlin.math.abs
import kotlin.math.roundToInt

internal const val VOLUME_MAX = 200
internal const val VOLUME_DEFAULT = 100
internal const val VOLUME_STEP = 5

/** A pointer within this many percent of 100 snaps to it. */
private const val VOLUME_SNAP = 6

/** The prismatic voice palette (web's strata.ts), spanning the whole bar. */
private val FillBarStops = arrayOf(
    0f to Color(0xFFA780F2),
    0.28f to Color(0xFF68AFEC),
    0.52f to Color(0xFF63D2C1),
    0.76f to Color(0xFFD7CD82),
    1f to Color(0xFFE58BB7),
)

/** One row of the fill gradient, [width] pixels wide (mirrored right to left), stretched to the bar's height. */
private fun fillBarStrip(width: Int, rtl: Boolean): ImageBitmap {
    val pixels = IntArray(width) { x ->
        val along = (x + 0.5f) / width
        val t = if (rtl) 1f - along else along
        val end = FillBarStops.indexOfFirst { (stop, _) -> stop >= t }.coerceAtLeast(1)
        val (from, start) = FillBarStops[end - 1]
        val (to, finish) = FillBarStops[end]
        // Blend in sRGB like the browser's linear-gradient, so the bar matches web.
        val f = ((t - from) / (to - from)).coerceIn(0f, 1f)
        Color(start.red + (finish.red - start.red) * f, start.green + (finish.green - start.green) * f,
            start.blue + (finish.blue - start.blue) * f).toArgb()
    }
    return android.graphics.Bitmap.createBitmap(pixels, width, 1, android.graphics.Bitmap.Config.ARGB_8888).asImageBitmap()
}

/** The volume a press or drag at [fraction] of the bar's width sets: 100 within ±6 of it, otherwise steps of 5. */
internal fun fillBarValueAt(fraction: Float): Int {
    val raw = fraction.coerceIn(0f, 1f) * VOLUME_MAX
    if (abs(raw - VOLUME_DEFAULT) <= VOLUME_SNAP) return VOLUME_DEFAULT
    return ((raw / VOLUME_STEP).roundToInt() * VOLUME_STEP).coerceIn(0, VOLUME_MAX)
}

/** A keyboard or accessibility step from [value], clamped to 0–200. */
internal fun fillBarStep(value: Int, delta: Int): Int = (value + delta).coerceIn(0, VOLUME_MAX)

/**
 * Caper's volume control (0–200%, 100 by default): the whole bar is the control. The label sits
 * at its start and the percentage at its end; the prismatic gradient spans the full width and
 * shows up to the value, so 100% reveals its first half. A hairline marks 100%.
 *
 * Press, tap or drag anywhere to set it; a double tap resets it to 100%. Keys step by 5 (Home
 * and End go to the ends), and TalkBack adjusts it like any slider. [onValueChangeFinished]
 * follows each gesture, key or accessibility change, for persisting.
 */
@Composable internal fun VolumeFillBar(
    label: String,
    value: Int,
    onValueChange: (Int) -> Unit,
    modifier: Modifier = Modifier,
    /** The accessible name: "Input volume", "Maya volume". */
    accessibilityLabel: String = "$label volume",
    enabled: Boolean = true,
    height: Dp = 32.dp,
    onValueChangeFinished: (() -> Unit)? = null,
) {
    val palette = CaperThemeStore.active
    val shown = value.coerceIn(0, VOLUME_MAX)
    val latestChange by rememberUpdatedState(onValueChange)
    val latestFinished by rememberUpdatedState(onValueChangeFinished)
    val latestValue by rememberUpdatedState(shown)
    val update: (Int) -> Unit = { next -> if (next != latestValue) latestChange(next) }
    val finish: () -> Unit = { latestFinished?.invoke() }
    val interactions = remember { MutableInteractionSource() }
    val hovered by interactions.collectIsHoveredAsState()
    val focused by interactions.collectIsFocusedAsState()
    var dragging by remember { mutableStateOf(false) }
    val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    val still = reducedMotion()
    val fillAlpha by animateFloatAsState(
        when {
            dragging || focused -> 0.56f
            hovered -> 0.50f
            else -> 0.42f
        },
        if (still) snap<Float>() else tween<Float>(MOTION_FAST, easing = EaseOut),
        label = "volume fill",
    )
    val mark = palette.text.copy(alpha = 0.32f)
    Row(
        modifier.fillMaxWidth().height(height)
            .then(if (enabled) Modifier else Modifier.alpha(0.5f))
            .semantics {
                contentDescription = accessibilityLabel
                stateDescription = "$shown%"
                // The visible percent, for UI automation; screen readers speak the name and state instead.
                text = AnnotatedString("$shown%")
                // 39 steps between 0 and 200: TalkBack's adjustments move by 5.
                progressBarRangeInfo = ProgressBarRangeInfo(shown.toFloat(), 0f..VOLUME_MAX.toFloat(), steps = VOLUME_MAX / VOLUME_STEP - 1)
                if (enabled) setProgress { target ->
                    val next = target.roundToInt().coerceIn(0, VOLUME_MAX)
                    update(next); finish()
                    true
                } else disabled()
            }
            .onKeyEvent { event ->
                if (!enabled || event.type != KeyEventType.KeyDown) return@onKeyEvent false
                val forward = if (rtl) -VOLUME_STEP else VOLUME_STEP
                val next = when (event.key) {
                    Key.DirectionRight -> fillBarStep(latestValue, forward)
                    Key.DirectionLeft -> fillBarStep(latestValue, -forward)
                    Key.DirectionUp -> fillBarStep(latestValue, VOLUME_STEP)
                    Key.DirectionDown -> fillBarStep(latestValue, -VOLUME_STEP)
                    Key.MoveHome -> 0
                    Key.MoveEnd -> VOLUME_MAX
                    else -> return@onKeyEvent false
                }
                update(next); finish()
                true
            }
            .hoverable(interactions, enabled)
            .focusable(enabled, interactions)
            .pointerInput(enabled, rtl) {
                if (!enabled) return@pointerInput
                fun valueAt(x: Float): Int {
                    val fraction = if (size.width > 0) x / size.width else 0f
                    return fillBarValueAt(if (rtl) 1f - fraction else fraction)
                }
                var lastTapUp = 0L
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    val slop = viewConfiguration.touchSlop
                    var moving = false
                    try {
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            if (!change.pressed) {
                                if (moving) finish()
                                else {
                                    // A tap sets the value where it lands; a second tap soon after resets it to 100%.
                                    val double = change.uptimeMillis - lastTapUp <= viewConfiguration.doubleTapTimeoutMillis
                                    update(if (double) VOLUME_DEFAULT else valueAt(change.position.x))
                                    finish()
                                    lastTapUp = if (double) 0L else change.uptimeMillis
                                }
                                change.consume()
                                break
                            }
                            if (change.isConsumed) break
                            val travel = change.position - down.position
                            if (!moving) {
                                // A vertical move belongs to the list or sheet around the bar.
                                if (abs(travel.y) > slop && abs(travel.y) > abs(travel.x)) break
                                if (abs(travel.x) > slop) { moving = true; dragging = true }
                            }
                            if (moving) {
                                update(valueAt(change.position.x))
                                change.consume()
                            }
                        }
                    } finally {
                        dragging = false
                    }
                }
            }
            .clip(ItemShape)
            .background(palette.surfaceComposer)
            .border(1.dp, if (palette.isLight) palette.border else BorderSubtle, ItemShape)
            .drawWithCache {
                // A stretched 1px bitmap, not a gradient shader: the shader took down the test
                // emulator's software GPU when a dialog opened over the output menu.
                val width = size.width.roundToInt().coerceAtLeast(1)
                val strip = fillBarStrip(width, rtl)
                val stretched = IntSize(width, size.height.roundToInt().coerceAtLeast(1))
                onDrawBehind {
                    val revealed = size.width * shown / VOLUME_MAX
                    if (rtl) clipRect(left = size.width - revealed) { drawImage(strip, dstSize = stretched, alpha = fillAlpha) }
                    else clipRect(right = revealed) { drawImage(strip, dstSize = stretched, alpha = fillAlpha) }
                    val inset = 6.dp.toPx()
                    val x = size.width / 2
                    drawLine(mark, Offset(x, inset), Offset(x, size.height - inset), strokeWidth = 1.dp.toPx())
                }
            }
            .padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(label, Modifier.weight(1f, fill = false).clearAndSetSemantics {}, color = palette.text, fontSize = 12.sp,
            fontWeight = FontWeight.Medium, maxLines = 1)
        Text("$shown%", Modifier.padding(start = 8.dp).clearAndSetSemantics {}, color = palette.text, fontSize = 12.sp,
            fontWeight = FontWeight.Medium, maxLines = 1, style = TabularNumbers)
    }
}
