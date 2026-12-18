package chat.caper.android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.RenderEffect as AndroidRenderEffect
import android.graphics.Shader
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import androidx.core.content.ContextCompat
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameNanos
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.asComposeRenderEffect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

// shared/design.css motion tokens (web's motion.css uses the same values).
internal val EaseOut = CubicBezierEasing(0.16f, 1f, 0.3f, 1f)
internal const val MOTION_FAST = 140
internal const val MOTION_BASE = 200
internal const val MOTION_SLOW = 260

/** --ease-hover: hover state changes and icon poses fade evenly instead of landing most of the way in two frames. */
internal val EaseHover = CubicBezierEasing(0.25f, 0.1f, 0.25f, 1f)

/** Drawing-only FLIP compensation: FollowLatest still pins immediately, without changing layout. */
internal class TimelineDisplacement {
    var revision by mutableIntStateOf(0)
        private set
    var remaining by mutableFloatStateOf(0f)
    var viewportY by mutableFloatStateOf(0f)
    private var origins: Map<Any, Float> = emptyMap()

    fun offset(list: LazyListState, key: Any): Float {
        if (remaining == 0f) return 0f
        val visible = list.layoutInfo.visibleItemsInfo
        // An incoming row travels with its preceding rows instead of fading
        // underneath them while they are still making room.
        val row = visible.firstOrNull { it.key == key && origins.containsKey(key) }
            ?: visible.lastOrNull { origins.containsKey(it.key) } ?: return 0f
        val origin = origins.getValue(row.key)
        return (origin - row.offset - viewportY) * remaining
    }

    fun capture(list: LazyListState) {
        origins = list.layoutInfo.visibleItemsInfo.associate { it.key to it.offset + viewportY + offset(list, it.key) }
        remaining = 1f
        revision++
    }

    fun clear() {
        if (remaining == 0f) return
        remaining = 0f
        revision++ // Cancel the frame coroutine too; it must not restore the offset.
    }
}

internal fun Modifier.displacement(motion: TimelineDisplacement, list: LazyListState, key: Any): Modifier =
    graphicsLayer { translationY = motion.offset(list, key) }

/**
 * Combines [displacement] and [recede] into a single hardware [graphicsLayer]
 * RenderNode per visible timeline row so scrolling allocates half as many layers.
 */
internal fun Modifier.timelineRowMotion(
    motion: TimelineDisplacement,
    list: LazyListState,
    key: Any,
    recedes: Boolean,
): Modifier = graphicsLayer {
    var ty = motion.offset(list, key)
    if (recedes) {
        val info = list.layoutInfo
        val visible = info.visibleItemsInfo
        if (visible.isNotEmpty()) {
            val rest = info.viewportEndOffset - info.afterContentPadding
            val zoneStart = rest - 16.dp.toPx()
            var item: androidx.compose.foundation.lazy.LazyListItemInfo? = null
            for (i in visible.lastIndex downTo 0) {
                val candidate = visible[i]
                if (candidate.key == key) {
                    item = candidate
                    break
                }
                if (candidate.offset + candidate.size <= zoneStart) break
            }
            if (item != null) {
                val top = item.offset + item.size - size.height
                val t = ((rest + 24.dp.toPx() - top) / 40.dp.toPx()).coerceIn(0f, 1f)
                if (t < 1f) {
                    alpha = 0.7f + 0.3f * t
                    scaleX = 0.98f + 0.02f * t
                    scaleY = scaleX
                    ty += 4.dp.toPx() * (1f - t)
                    transformOrigin = TransformOrigin(0.5f, 1f)
                }
            }
        }
    }
    translationY = ty
}

/**
 * A message recedes a little, dimmer, 2% smaller and 4dp lower, as it slides under the typing row and composer
 * floating over [list]'s end (web's `caper-recede` in motion.css), tracking the scroll: over the 40dp its top edge
 * travels before it reaches 24dp below where the newest row rests at the live end (the viewport's end less the list's
 * bottom content padding). The list keeps its newest row resting there and every row is at least 16dp tall, so at the
 * live end nothing recedes. Read from [list]'s layout while drawing, so scrolling redraws the row without recomposing
 * it; its own layer leaves the row's arrival and other layers as they are. Put it on the node that ends at the bottom
 * of item [key], and pass [enabled] false with Remove animations (web keeps rows still under reduced motion).
 */
internal fun Modifier.recede(list: LazyListState, key: Any, enabled: Boolean): Modifier =
    if (!enabled) this else graphicsLayer {
        val info = list.layoutInfo
        val visible = info.visibleItemsInfo
        if (visible.isEmpty()) return@graphicsLayer
        // Item offsets and the viewport's end share one space (reverseLayout is off): the list's top padding is before 0.
        val rest = info.viewportEndOffset - info.afterContentPadding
        val zoneStart = rest - 16.dp.toPx()
        var item: androidx.compose.foundation.lazy.LazyListItemInfo? = null
        for (i in visible.lastIndex downTo 0) {
            val candidate = visible[i]
            if (candidate.key == key) {
                item = candidate
                break
            }
            if (candidate.offset + candidate.size <= zoneStart) break
        }
        if (item == null) return@graphicsLayer
        val top = item.offset + item.size - size.height
        val t = ((rest + 24.dp.toPx() - top) / 40.dp.toPx()).coerceIn(0f, 1f)
        if (t < 1f) {
            alpha = 0.7f + 0.3f * t
            scaleX = 0.98f + 0.02f * t
            scaleY = scaleX
            translationY = 4.dp.toPx() * (1f - t)
            transformOrigin = TransformOrigin(0.5f, 1f)
        }
    }

// Short bottom-aligned lists can move as a whole; overflowing lists move inside their viewport.
internal fun Modifier.displacementViewport(motion: TimelineDisplacement): Modifier =
    onPlaced { motion.viewportY = it.positionInRoot().y }

/** App-wide reduced-motion value provided once at the root so scrolling rows never register per-row ContentObservers. */
internal val LocalReducedMotion = staticCompositionLocalOf<Boolean?> { null }

/** Observes the system animator duration scale once; install at the app root and provide via [LocalReducedMotion]. */
@Composable internal fun observeReducedMotion(): Boolean {
    val context = LocalContext.current
    val initial = remember(context) { Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f }
    val still by produceState(initial, context) {
        val resolver = context.contentResolver
        val setting = Settings.Global.ANIMATOR_DURATION_SCALE
        fun disabled() = Settings.Global.getFloat(resolver, setting, 1f) == 0f
        val observer = object : android.database.ContentObserver(android.os.Handler(android.os.Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) { value = disabled() }
        }
        resolver.registerContentObserver(Settings.Global.getUriFor(setting), false, observer)
        value = disabled()
        awaitDispose { resolver.unregisterContentObserver(observer) }
    }
    return still
}

/** True when the system's animator duration scale is 0 (Remove animations), web's `prefers-reduced-motion`. */
@Composable internal fun reducedMotion(): Boolean = LocalReducedMotion.current ?: observeReducedMotion()

/** True while Battery Saver is on (Apple's Low Power Mode), following its changes. */
@Composable internal fun powerSaveMode(): Boolean {
    val context = LocalContext.current
    val power = remember(context) { context.getSystemService(PowerManager::class.java) }
    val saving by produceState(power?.isPowerSaveMode == true, context) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) { value = power?.isPowerSaveMode == true }
        }
        ContextCompat.registerReceiver(context, receiver, IntentFilter(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED), ContextCompat.RECEIVER_NOT_EXPORTED)
        value = power?.isPowerSaveMode == true
        awaitDispose { context.unregisterReceiver(receiver) }
    }
    return saving
}

/** A jumped-to row's highlight: full for a second, then (1 - t)² over four (web's cubic-bezier(0.33, 0.67, 0.67, 1)). */
internal fun jumpHighlightStrength(elapsedMillis: Long): Float = when {
    elapsedMillis <= 1_000 -> 1f
    elapsedMillis >= 5_000 -> 0f
    else -> (1f - (elapsedMillis - 1_000) / 4_000f).let { it * it }
}

/** Which row a jump highlights ([id]) and how strongly; rows read [strength] while drawing. */
internal class JumpHighlight {
    var id by mutableStateOf<String?>(null)
    var strength by mutableFloatStateOf(0f)
}

/**
 * The visual highlight of the jump [target], restarted by each jump ([revision]), even to the same row.
 * Only the paint fades: the focused message that steers scrolling and following stays as it is.
 * With Remove animations it holds for five seconds, then goes without fading.
 */
@Composable internal fun rememberJumpHighlight(target: String?, revision: Long): JumpHighlight {
    val highlight = remember { JumpHighlight() }
    val still by rememberUpdatedState(reducedMotion())
    LaunchedEffect(target, revision) {
        highlight.id = target
        highlight.strength = if (target == null) 0f else 1f
        if (target == null) return@LaunchedEffect
        if (still) delay(5_000) else {
            val start = withFrameNanos { it }
            delay(1_000)
            do {
                val elapsed = (withFrameNanos { it } - start) / 1_000_000
                highlight.strength = jumpHighlightStrength(elapsed)
            } while (elapsed < 5_000)
        }
        highlight.id = null
        highlight.strength = 0f
    }
    return highlight
}

/**
 * Fades this in once, on first composition, from [dx]/[dy] away, [scale], and optional vertical
 * motion blur, easing out over [durationMillis]. [elapsedMillis] resumes an entrance already
 * under way (a pending send's row replaced by its confirmed one). Only drawing changes, never
 * layout; nothing animates on the way out.
 */
@Composable internal fun Modifier.entrance(
    durationMillis: Int,
    dx: Dp = 0.dp,
    dy: Dp = 0.dp,
    scale: Float = 1f,
    verticalBlur: Dp = 0.dp,
    elapsedMillis: Long = 0,
): Modifier {
    val still = reducedMotion()
    val progress = remember { Animatable(if (still) 1f else (elapsedMillis.toFloat() / durationMillis).coerceIn(0f, 1f)) }
    val animates = remember { progress.value < 1f }
    if (!animates) return this
    LaunchedEffect(progress, still) {
        if (still) progress.snapTo(1f)
        else progress.animateTo(1f, tween(((1f - progress.value) * durationMillis).roundToInt(), easing = LinearEasing))
    }
    return graphicsLayer {
        val eased = if (still) 1f else EaseOut.transform(progress.value)
        alpha = eased
        translationX = dx.toPx() * (1f - eased)
        translationY = dy.toPx() * (1f - eased)
        if (scale != 1f) { scaleX = scale + (1f - scale) * eased; scaleY = scaleX }
        if (verticalBlur > 0.dp && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            val radius = verticalBlur.toPx() * (1f - eased)
            renderEffect = if (radius >= 0.1f) {
                AndroidRenderEffect.createBlurEffect(0f, radius, Shader.TileMode.CLAMP).asComposeRenderEffect()
            } else {
                null
            }
        }
    }
}

/** Eases this to a new height (staged files arriving or leaving) instead of jumping, clipped while it changes. */
@Composable internal fun Modifier.easedHeight(): Modifier =
    if (reducedMotion()) this else animateContentSize(tween(MOTION_BASE, easing = EaseOut))

/** A message that [arrivals] saw arrive at the live end rises 10dp up into place. */
@Composable internal fun Modifier.arrival(arrivals: Arrivals, clientMessageId: String): Modifier {
    val elapsed = remember(clientMessageId) { arrivals.elapsed(clientMessageId) } ?: return this
    return entrance(MOTION_BASE, dy = 10.dp, elapsedMillis = elapsed)
}
