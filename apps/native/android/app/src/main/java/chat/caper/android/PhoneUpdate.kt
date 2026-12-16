package chat.caper.android

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.text.font.FontWeight
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import chat.caper.android.data.CaperApi
import chat.caper.android.data.isReleaseRevision
import chat.caper.android.data.newestPhoneBuild
import chat.caper.android.ui.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive

private const val PLAY_LISTING = "https://play.google.com/store/apps/details?id=chat.caper.android"
private val SHINE_COLORS = listOf(Color(0xFFA780F2), Color(0xFF68AFEC), Color(0xFF63D2C1), Color(0xFFD7CD82), Color(0xFFE58BB7))
private val GLINT_COLORS = listOf(Color.Transparent, Color.White.copy(alpha = 0.45f), Color.Transparent)
/** One glint: `MOTION_SLOW` × 3, every six seconds, as on desktop. */
private const val SHINE_SWEEP = MOTION_SLOW * 3
private const val SHINE_PERIOD = 6_000L

/**
 * Whether Google Play has a newer build for testers than this one. Release
 * builds installed from Play only: development builds never check, and the
 * GitHub APK cannot update from Play.
 */
internal class PhoneUpdateClient(private val context: Context, private val api: CaperApi) {
    private val mutable = MutableStateFlow(false)
    val available = mutable.asStateFlow()

    /** Each time the app comes to the front. Keeps what is shown when a check fails (offline, API restart). */
    suspend fun check() {
        if (!isReleaseRevision(BuildConfig.SOURCE_REVISION) || !installedFromPlay(context)) return
        try { mutable.value = api.newestPhoneBuild() > BuildConfig.VERSION_CODE }
        catch (error: CancellationException) { throw error }
        catch (_: Exception) {}
    }
}

@Suppress("DEPRECATION")
private fun installedFromPlay(context: Context): Boolean = runCatching {
    val installer = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R)
        context.packageManager.getInstallSourceInfo(context.packageName).installingPackageName
    else context.packageManager.getInstallerPackageName(context.packageName)
    installer == "com.android.vending"
}.getOrDefault(false)

/**
 * "Update available" above the account bar, as on desktop: a still prismatic
 * edge and a quick light glint across the button and its label. It opens
 * Caper on Google Play. Reduced motion keeps the edge still.
 */
@Composable internal fun UpdateAvailableButton(modifier: Modifier = Modifier, still: Boolean = reducedMotion()) {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val covered = LocalSpaceGlowPaused.current
    // Frame time, not an Animatable, so the system animation scale only matters through `still`.
    var sweep by remember { mutableFloatStateOf(-1f) }
    LaunchedEffect(still, covered, lifecycle) {
        sweep = -1f
        if (still || covered) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            try {
                while (isActive) {
                    val start = withFrameMillis { it }
                    do {
                        val elapsed = withFrameMillis { it } - start
                        // Constant speed: an ease-out spends most of it past the right edge.
                        sweep = (elapsed.toFloat() / SHINE_SWEEP).coerceAtMost(1f)
                    } while (elapsed < SHINE_SWEEP)
                    sweep = -1f
                    delay(SHINE_PERIOD - SHINE_SWEEP)
                }
            } finally {
                sweep = -1f
            }
        }
    }
    val open = {
        runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(PLAY_LISTING)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
        Unit
    }
    OutlinedButton(open,
        modifier.fillMaxWidth().heightIn(min = 44.dp)
            .drawWithCache {
                val radius = RadiusControl.toPx() // MaterialTheme.shapes.small
                val borderBrush = Brush.horizontalGradient(SHINE_COLORS, startX = 0f, endX = size.width)
                val glowWidth = 4.dp.toPx()
                val glowInset = glowWidth / 2f
                val glowSize = Size(size.width - glowWidth, size.height - glowWidth)
                val glowCorner = CornerRadius(radius - glowInset)
                val glowStroke = Stroke(glowWidth)
                val lineWidth = 1.dp.toPx()
                val lineInset = lineWidth / 2f
                val lineSize = Size(size.width - lineWidth, size.height - lineWidth)
                val lineCorner = CornerRadius(radius - lineInset)
                val lineStroke = Stroke(lineWidth)
                val band = 56.dp.toPx()
                val travel = 80.dp.toPx()
                val corners = Path().apply { addRoundRect(RoundRect(0f, 0f, size.width, size.height, CornerRadius(radius))) }
                onDrawWithContent {
                    drawContent()
                    // A soft 4dp glow under a 1dp line, inside the edge.
                    drawRoundRect(borderBrush, topLeft = Offset(glowInset, glowInset), size = glowSize, cornerRadius = glowCorner, alpha = 0.12f, style = glowStroke)
                    drawRoundRect(borderBrush, topLeft = Offset(lineInset, lineInset), size = lineSize, cornerRadius = lineCorner, alpha = 0.75f, style = lineStroke)
                    val progress = sweep
                    if (progress < 0f) return@onDrawWithContent
                    // A 56dp band of white (45% at its middle), tilted 18°, from
                    // 80dp before the button to 80dp after it, over the label.
                    val x = -travel + (size.width + 2 * travel) * progress
                    clipPath(corners) {
                        rotate(18f, Offset(x + band / 2, size.height / 2)) {
                            drawRect(Brush.horizontalGradient(GLINT_COLORS, x, x + band),
                                Offset(x, -size.height), Size(band, size.height * 3))
                        }
                    }
                }
            },
        shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border), colors = neutralOutlinedButtonColors()) {
        Text("Update available", fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
    }
}
