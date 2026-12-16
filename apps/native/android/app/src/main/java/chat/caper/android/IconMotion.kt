package chat.caper.android

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.PI
import kotlin.math.sin

/**
 * The glyph's small move when its button is hovered (mouse or stylus) or pressed (touch), web's `data-icon-motion`.
 * A pose ([pose]) eases in and holds while hovered; a swing ([swing]) plays once per hover or press.
 */
internal enum class IconMotion(
    val pose: (t: Float, dp: Float) -> Pose = { _, _ -> Pose() },
    val swing: Swing? = null,
) {
    Gear({ t, _ -> Pose(rotation = 40f * t) }),
    Bell(swing = Swing(8f, 2, 320, pivotTop = true)),
    Phone(swing = Swing(8f, 2, 320, pivotTop = true)),
    Mic({ t, dp -> Pose(y = -1f * dp * t) }),
    Headphones(swing = Swing(5f, 1, 260)),
    Chevron({ t, dp -> Pose(y = 1f * dp * t) }),
    Emoji({ t, _ -> Pose(rotation = -5f * t, scale = 1f + 0.06f * t) }),
    Plus({ t, _ -> Pose(rotation = 90f * t) }),
    Gif({ t, _ -> Pose(scale = 1f + 0.05f * t) }),
    Reply({ t, dp -> Pose(x = -1.25f * dp * t) }),
    Forward({ t, dp -> Pose(x = 1.25f * dp * t) }),
    Lift({ t, dp -> Pose(y = -1f * dp * t) }), // Thread, copy, link, external link.
    Pin({ t, _ -> Pose(rotation = -10f * t) }),
    Members({ t, _ -> Pose(scale = 1f + 0.04f * t) }),
    Search({ t, _ -> Pose(rotation = -6f * t, scale = 1f + 0.04f * t) }),
    Moon({ t, _ -> Pose(rotation = -12f * t) }),
    Send({ t, dp -> Pose(x = 1.25f * dp * t, y = -1.25f * dp * t) }),
    Close({ t, _ -> Pose(rotation = 90f * t) }),
    Trash(swing = Swing(4f, 1, 240)),
    More({ t, _ -> Pose(scale = 1f + 0.05f * t) }),
}

/** The move for a lucide drawable, for controls that take their icon as a parameter; null for icons that stay still. */
internal fun iconMotionOf(icon: Int): IconMotion? = when (icon) {
    R.drawable.lucide_settings -> IconMotion.Gear
    R.drawable.lucide_bell, R.drawable.lucide_bell_off -> IconMotion.Bell
    R.drawable.lucide_phone, R.drawable.lucide_phone_off -> IconMotion.Phone
    R.drawable.lucide_mic, R.drawable.lucide_mic_off -> IconMotion.Mic
    R.drawable.lucide_headphones, R.drawable.lucide_headphone_off, R.drawable.lucide_volume_x -> IconMotion.Headphones
    R.drawable.lucide_smile, R.drawable.lucide_smile_plus -> IconMotion.Emoji
    R.drawable.lucide_plus -> IconMotion.Plus
    R.drawable.lucide_reply -> IconMotion.Reply
    R.drawable.lucide_forward -> IconMotion.Forward
    R.drawable.lucide_thread, R.drawable.lucide_copy, R.drawable.lucide_link, R.drawable.lucide_external_link -> IconMotion.Lift
    R.drawable.lucide_pin, R.drawable.lucide_pin_off -> IconMotion.Pin
    R.drawable.lucide_users, R.drawable.lucide_user_plus -> IconMotion.Members
    R.drawable.lucide_search -> IconMotion.Search
    R.drawable.lucide_moon -> IconMotion.Moon
    R.drawable.lucide_send -> IconMotion.Send
    R.drawable.lucide_x -> IconMotion.Close
    R.drawable.lucide_trash_2 -> IconMotion.Trash
    R.drawable.lucide_ellipsis -> IconMotion.More
    else -> null
}

internal data class Pose(val rotation: Float = 0f, val x: Float = 0f, val y: Float = 0f, val scale: Float = 1f)

/** A decaying rock of ±[degrees], [swings] times over [durationMillis], about the glyph's center or its top (a bell). */
internal class Swing(val degrees: Float, val swings: Int, val durationMillis: Int, val pivotTop: Boolean = false) {
    fun angle(progress: Float): Float = degrees * sin(progress * swings * 2 * PI.toFloat()) * (1f - progress)
}

private const val POSE_IN = 180
private const val POSE_OUT = 140
// A tap is shorter than the pose's entrance: touch holds it this long after release so it reads, then lets it go.
private const val PRESS_HOLD = 160L

/**
 * Moves this icon glyph (not its button) as [kind] when [interactions] (its button's) report a hover or press.
 * A change of [toggled] (mute, deafen) squashes it 0.92 → 1. Still with Remove animations, or without a [kind].
 */
@Composable internal fun Modifier.iconMotion(kind: IconMotion?, interactions: InteractionSource, toggled: Any? = null): Modifier {
    if (kind == null || reducedMotion()) return this
    val hovered by interactions.collectIsHoveredAsState()
    val pressed by interactions.collectIsPressedAsState()
    var held by remember { mutableStateOf(false) }
    LaunchedEffect(pressed) { if (pressed) held = true else { delay(PRESS_HOLD); held = false } }
    val active = hovered || pressed || held
    val pose = remember { Animatable(0f) }
    val swing = remember { Animatable(1f) }
    LaunchedEffect(active) {
        val shake = kind.swing
        if (shake != null) {
            if (active) { swing.snapTo(0f); swing.animateTo(1f, tween(shake.durationMillis, easing = LinearEasing)) }
        } else {
            pose.animateTo(if (active) 1f else 0f, tween(if (active) POSE_IN else POSE_OUT, easing = EaseHover))
        }
    }
    val squash = remember { Animatable(1f) }
    var seen by remember { mutableStateOf(toggled) }
    LaunchedEffect(toggled) {
        if (toggled == seen) return@LaunchedEffect
        seen = toggled
        launch { squash.snapTo(0.92f); squash.animateTo(1f, tween(POSE_IN, easing = EaseOut)) }
    }
    return graphicsLayer {
        val shape = kind.swing
        val p = kind.pose(pose.value, density)
        rotationZ = p.rotation + (shape?.angle(swing.value) ?: 0f)
        translationX = p.x
        translationY = p.y
        scaleX = p.scale * squash.value
        scaleY = scaleX
        if (shape?.pivotTop == true) transformOrigin = TransformOrigin(0.5f, 0f)
    }
}
