package chat.caper.android

import android.Manifest
import android.content.Context
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.media.MediaRecorder
import android.os.Build
import android.os.SystemClock
import android.util.Log
import android.view.HapticFeedbackConstants
import android.view.View
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.OptIn
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.fadeIn
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.Crossfade
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.EaseInOut
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.keyframes
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.indication
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.State
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.HttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import chat.caper.android.data.LiveDictation
import chat.caper.android.data.LiveLevels
import chat.caper.android.data.VoiceMessages
import chat.caper.android.data.VoiceTranscript
import chat.caper.android.data.seekPosition
import chat.caper.android.data.transcriptState
import chat.caper.android.data.voiceMicBlockedReason
import chat.caper.android.model.ChatAttachment
import chat.caper.android.model.DraftAttachmentUi
import chat.caper.android.ui.*
import chat.caper.android.voice.VoiceCallService
import chat.caper.android.voice.VoiceNoteCapture
import chat.caper.android.voice.VoiceState
import chat.caper.android.voice.startWithFallback
import java.io.File
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

// --- Preference -----------------------------------------------------------------------------------

/**
 * "Send voice messages as soon as I stop recording": a per-device setting stored with the other
 * audio preferences, off by default (stopping stages the recording in the composer).
 */
internal object VoicePreferences {
    private var preferences: SharedPreferences? = null
    private var sendOnStop by mutableStateOf(VoiceMessages.SEND_ON_STOP_DEFAULT)

    private fun load(context: Context) {
        if (preferences != null) return
        val loaded = context.applicationContext.getSharedPreferences("audio", Context.MODE_PRIVATE)
        preferences = loaded
        sendOnStop = loaded.getBoolean(VoiceMessages.SEND_ON_STOP_KEY, VoiceMessages.SEND_ON_STOP_DEFAULT)
    }

    fun sendOnStop(context: Context): Boolean { load(context); return sendOnStop }

    fun setSendOnStop(context: Context, value: Boolean) {
        load(context)
        sendOnStop = value
        preferences?.edit()?.putBoolean(VoiceMessages.SEND_ON_STOP_KEY, value)?.apply()
    }
}

/** The settings row: the switch for [VoicePreferences.sendOnStop]. */
@Composable internal fun VoiceSendOnStopSetting() {
    val context = LocalContext.current
    val on = VoicePreferences.sendOnStop(context)
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f).padding(end = 8.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(VoiceMessages.SEND_ON_STOP_LABEL, fontSize = 13.sp)
            Text(VoiceMessages.SEND_ON_STOP_DETAIL, color = TextMuted, fontSize = 11.sp)
        }
        androidx.compose.material3.Switch(on, { VoicePreferences.setSendOnStop(context, it) },
            Modifier.semantics { contentDescription = VoiceMessages.SEND_ON_STOP_LABEL }, colors = caperSwitchColors())
    }
}

// --- Playback -----------------------------------------------------------------------------------

/**
 * The one voice message playing anywhere in the app (sent ones and staged ones): starting another
 * stops the first, and the end resets to idle. A re-signed URL doesn't restart playback; only a
 * failure reloads the newest URL from the same spot, and a failure with nothing newer reports it
 * (fresh signatures) once.
 */
@OptIn(UnstableApi::class)
internal object VoicePlayback {
    data class Status(val id: String? = null, val playing: Boolean = false, val failed: Boolean = false)

    var status by mutableStateOf(Status())
        private set
    private var player: ExoPlayer? = null
    private var source: String? = null
    private var savedPositionMs: Long = 0L
    private var latestUrl: () -> String? = { null }
    private var failure: (Int?) -> Unit = {}

    private fun player(context: Context): ExoPlayer = player ?: ExoPlayer.Builder(context.applicationContext).build().apply {
        setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_SPEECH).build(), true)
        addListener(object : Player.Listener {
            override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
                if (status.id != null) status = status.copy(playing = playWhenReady)
            }
            override fun onPlaybackStateChanged(playbackState: Int) {
                if (playbackState == Player.STATE_ENDED) this@VoicePlayback.stop()
            }
            override fun onPlayerError(error: PlaybackException) {
                val fresh = latestUrl()
                if (fresh != null && fresh != source) this@VoicePlayback.load(fresh, currentPosition, play = playWhenReady)
                else {
                    source = null
                    status = status.copy(playing = false, failed = true)
                    failure((error.cause as? HttpDataSource.InvalidResponseCodeException)?.responseCode)
                }
            }
        })
    }.also { player = it }

    private fun load(url: String, positionMs: Long, play: Boolean) {
        val current = player ?: return
        source = url
        current.setMediaItem(MediaItem.fromUri(url), positionMs)
        current.prepare()
        current.playWhenReady = play
    }

    /** Re-attaches fresh URL/failure callbacks when a playing player re-enters composition. */
    fun attach(id: String, latest: () -> String?, onFailure: (Int?) -> Unit) {
        if (status.id == id) {
            latestUrl = latest
            failure = onFailure
        }
    }

    /** Clears captured composable callbacks when a player leaves composition. */
    fun detach(id: String) {
        if (status.id == id) {
            latestUrl = { null }
            failure = {}
        }
    }

    /**
     * Plays [id] from [positionMs] (its current spot when null). [latest] gives the newest signed
     * URL; [onFailure] asks for new signatures with the HTTP status, if any.
     */
    fun play(context: Context, id: String, latest: () -> String?, positionMs: Long? = null, onFailure: (Int?) -> Unit) {
        val url = latest() ?: return
        val resume = if (status.id == id) (player?.currentPosition ?: savedPositionMs) else 0L
        val current = player(context)
        latestUrl = latest
        failure = onFailure
        if (status.id == id && source != null && !status.failed) {
            positionMs?.let { current.seekTo(it) }
            current.play()
        } else {
            val startAt = positionMs ?: resume
            savedPositionMs = startAt
            status = Status(id, playing = true)
            load(url, startAt, play = true)
        }
        status = Status(id, playing = true)
    }

    fun toggle(context: Context, id: String, latest: () -> String?, onFailure: (Int?) -> Unit) {
        if (status.id == id && status.playing) pause() else play(context, id, latest, onFailure = onFailure)
    }

    /** Seeks [id] when it is the current message (keeping play or pause), or starts it there. */
    fun seek(context: Context, id: String, latest: () -> String?, positionMs: Long, onFailure: (Int?) -> Unit) {
        val current = player
        if (current != null && status.id == id && source != null && !status.failed) {
            savedPositionMs = positionMs
            current.seekTo(positionMs)
        } else if (status.id == id && !status.playing && !status.failed) {
            savedPositionMs = positionMs
            play(context, id, latest, positionMs, onFailure)
        } else play(context, id, latest, positionMs, onFailure)
    }

    fun position(id: String): Long? = if (status.id != id) null else player?.currentPosition ?: savedPositionMs

    fun pause() {
        player?.let { savedPositionMs = it.currentPosition.coerceAtLeast(0L); it.pause() }
    }

    /** Releases the underlying ExoPlayer when backgrounded while preserving the active ID and spot. */
    fun releaseOnStop() {
        val current = player ?: return
        savedPositionMs = current.currentPosition.coerceAtLeast(0L)
        current.run { pause(); stop(); clearMediaItems(); release() }
        player = null
        source = null
        if (status.id != null) status = status.copy(playing = false)
    }

    /** Back to idle: nothing selected, the next play starts from the beginning. */
    fun stop() {
        player?.run { pause(); stop(); clearMediaItems(); release() }
        player = null
        source = null
        savedPositionMs = 0L
        latestUrl = { null }
        failure = {}
        status = Status()
    }

    /** Stops [id] if it is the one playing (a staged recording that is being removed). */
    fun stop(id: String) { if (status.id == id) stop() }
}

/**
 * Where [id] is in its playback (ms), returned as a [State] so callers can read `.value` inside
 * draw/derived scopes without recomposing at 60–120 fps.
 */
@Composable private fun playbackPosition(id: String, seeked: MutableState<Long?>? = null): State<Long> {
    val status = VoicePlayback.status
    val active = status.id == id
    val playing = active && status.playing
    val position = remember(id) { mutableLongStateOf(0L) }
    LaunchedEffect(id, active, playing) {
        if (!active) {
            position.longValue = 0L
            seeked?.value = null
            return@LaunchedEffect
        }
        val initial = VoicePlayback.position(id) ?: 0L
        if (initial != position.longValue) {
            position.longValue = initial
            seeked?.value = null
        }
        while (playing && isActive) {
            withFrameMillis {
                val next = VoicePlayback.position(id) ?: position.longValue
                if (next != position.longValue) {
                    position.longValue = next
                    seeked?.value = null
                }
            }
        }
    }
    // Leaving the app releases the player while keeping the playback position; it isn't background media.
    if (active) LifecycleEventEffect(Lifecycle.Event.ON_STOP) { VoicePlayback.releaseOnStop() }
    return position
}

// --- Waveform drawing ------------------------------------------------------------------------------

private val BarWidth = 3.dp
private val BarGap = 2.dp
private val BarMinHeight = 3.dp

/** One bar: fully rounded caps, vertically centred, at least [BarMinHeight] tall so silence is a neat line. */
private fun DrawScope.waveformBar(x: Float, level: Float, color: Color) {
    val width = BarWidth.toPx()
    val height = maxOf(BarMinHeight.toPx(), level.coerceIn(0f, 1f) * size.height)
    drawRoundRect(color, Offset(x, (size.height - height) / 2), Size(width, height), CornerRadius(width / 2))
}

/**
 * The stored waveform as evenly spaced bars across the width (linear interpolation of the 64
 * levels), the played part in the text colour and the rest muted; the bar at [progress] is
 * partly filled.
 */
private fun Modifier.waveform(levels: FloatArray?, progress: () -> Float, unplayed: Color): Modifier = drawWithCache {
    val bar = BarWidth.toPx()
    val gap = BarGap.toPx()
    val count = maxOf(1, ((size.width + gap) / (bar + gap)).toInt())
    val heights = VoiceMessages.interpolate(levels, count)
    // Centre the bar run in the width.
    val inset = (size.width - (count * bar + (count - 1) * gap)) / 2
    onDrawBehind {
        val played = progress()
        heights.forEachIndexed { index, level ->
            val x = inset + index * (bar + gap)
            val fill = VoiceMessages.playedFraction(x / size.width, (x + bar) / size.width, played)
            if (fill < 1f) waveformBar(x, level, unplayed)
            if (fill > 0f) clipRect(left = x, right = x + bar * fill) { waveformBar(x, level, Text) }
        }
    }
}

// --- Message: voice player and transcript ----------------------------------------------------------

/** A `voice: true` attachment: the player, then its transcript. [pending] (a local copy while sending) can't be played. */
@Composable internal fun VoiceMessage(attachment: ChatAttachment, pending: Boolean, onLoadFailed: (ChatAttachment, Int?) -> Unit, modifier: Modifier = Modifier) {
    Column(modifier.widthIn(max = 340.dp).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        VoicePlayer(attachment, enabled = !pending && attachment.url != null, onLoadFailed)
        VoiceTranscriptBlock(attachment)
    }
}

/** The eggshell circular play/pause button shared by the player and staged recordings. */
@Composable private fun PlayPauseButton(playing: Boolean, enabled: Boolean, size: Dp, toggle: () -> Unit) {
    val label = if (playing) "Pause voice message" else "Play voice message"
    val view = LocalView.current
    Box(
        Modifier.size(size).clip(CircleShape).background(if (enabled) Action else SurfaceRaised)
            .then(if (enabled) Modifier.clickable(role = Role.Button, onClickLabel = label) { Haptics.tap(view); toggle() } else Modifier)
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        Icon(painterResource(if (playing) R.drawable.media_pause else R.drawable.media_play), null, Modifier.size(size * 0.55f), tint = if (enabled) OnAction else TextMuted)
    }
}

@Composable private fun VoiceClockText(failed: Boolean, clock: State<String>) {
    Text(
        if (failed) "Can’t play" else clock.value,
        color = if (failed) ErrorText else TextMuted, fontSize = 12.sp, style = TabularNumbers, maxLines = 1,
    )
}

@Composable private fun VoicePlayer(attachment: ChatAttachment, enabled: Boolean, onLoadFailed: (ChatAttachment, Int?) -> Unit) {
    val context = LocalContext.current
    val latest by rememberUpdatedState(attachment)
    val reportFailure by rememberUpdatedState(onLoadFailed)
    val status = VoicePlayback.status
    val active = status.id == attachment.id
    val playing = active && status.playing
    val duration = attachment.durationMs ?: 0L
    val dragging = remember(attachment.id) { mutableStateOf<Float?>(null) }
    val seeked = remember(attachment.id) { mutableStateOf<Long?>(null) }
    val positionState = playbackPosition(attachment.id, seeked)
    val failure: (Int?) -> Unit = remember(attachment.id) { { code -> reportFailure(latest, code) } }
    val urlOf: () -> String? = remember(attachment.id) { { latest.url } }
    DisposableEffect(attachment.id, active) {
        if (active) VoicePlayback.attach(attachment.id, urlOf, failure)
        onDispose { VoicePlayback.detach(attachment.id) }
    }
    val progressOf: () -> Float = remember(attachment.id, active, duration) {
        {
            val drag = dragging.value
            if (drag != null) drag
            else if (active && duration > 0) {
                val shown = seeked.value ?: positionState.value
                (shown.toFloat() / duration).coerceIn(0f, 1f)
            } else 0f
        }
    }
    val seekTo: (Float) -> Unit = { fraction ->
        val target = seekPosition(fraction, duration)
        seeked.value = target
        VoicePlayback.seek(context, attachment.id, urlOf, target, failure)
    }
    val clock = remember(attachment.id, duration, active) {
        derivedStateOf {
            val drag = dragging.value
            val shown = drag?.let { seekPosition(it, duration) } ?: (seeked.value?.takeIf { active } ?: positionState.value)
            VoiceMessages.playerClock(duration, shown, active || drag != null)
        }
    }
    val semanticsProgress = remember(attachment.id, duration, active) {
        derivedStateOf {
            val drag = dragging.value
            if (drag != null) drag
            else if (active && duration > 0) {
                val shown = seeked.value ?: positionState.value
                (((shown / 1000L) * 1000L).toFloat() / duration).coerceIn(0f, 1f)
            } else 0f
        }
    }
    Row(
        Modifier.fillMaxWidth().heightIn(min = 52.dp).background(Surface, CardShape)
            .border(1.dp, Border, CardShape).padding(horizontal = 8.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        PlayPauseButton(playing, enabled, 36.dp) { VoicePlayback.toggle(context, attachment.id, urlOf, failure) }
        val levels = remember(attachment.waveform) { VoiceMessages.decodeWaveform(attachment.waveform) }
        Spacer(
            Modifier.weight(1f).height(32.dp)
                .semantics(mergeDescendants = true) {
                    contentDescription = "Voice message, ${VoiceMessages.clock(duration)}"
                    progressBarRangeInfo = ProgressBarRangeInfo(semanticsProgress.value, 0f..1f)
                    if (enabled && duration > 0) setProgress("Seek") { seekTo(it.coerceIn(0f, 1f)); true }
                }
                .then(if (enabled && duration > 0) Modifier
                    .pointerInput(attachment.id) { detectTapGestures { seekTo((it.x / size.width).coerceIn(0f, 1f)) } }
                    .pointerInput(attachment.id) {
                        detectHorizontalDragGestures(
                            onDragStart = { dragging.value = (it.x / size.width).coerceIn(0f, 1f) },
                            onDragEnd = { dragging.value?.let(seekTo); dragging.value = null },
                            onDragCancel = { dragging.value = null },
                        ) { change, _ ->
                            change.consume()
                            dragging.value = (change.position.x / size.width).coerceIn(0f, 1f)
                        }
                    } else Modifier)
                .waveform(levels, progressOf, TextMuted.copy(alpha = 0.42f)),
        )
        VoiceClockText(active && status.failed, clock)
    }
}

/** Slack-style: "Transcribing…" while pending, the text clamped to three lines once ready, nothing otherwise. */
@Composable private fun VoiceTranscriptBlock(attachment: ChatAttachment) {
    val transcript = attachment.transcriptState
    // Only a transcript that arrives while this message is on screen fades in; history is instant.
    val awaited = remember(attachment.id) { transcript is VoiceTranscript.Pending }
    val indent = Modifier.padding(start = 2.dp).drawBehind {
        drawLine(Border, Offset(1.dp.toPx(), 0f), Offset(1.dp.toPx(), size.height), strokeWidth = 2.dp.toPx())
    }.padding(start = 12.dp)
    when (transcript) {
        VoiceTranscript.None -> Unit
        VoiceTranscript.Pending -> Text(
            "Transcribing…", indent.semantics { liveRegion = LiveRegionMode.Polite }.breathing(), color = TextMuted, fontSize = 12.sp,
        )
        is VoiceTranscript.Ready -> {
            var expanded by remember(attachment.id) { mutableStateOf(false) }
            var clamped by remember(attachment.id, transcript.text) { mutableStateOf(false) }
            Column(indent.then(if (awaited) Modifier.entrance(MOTION_BASE) else Modifier)) {
                SelectionContainer {
                    Text(
                        transcript.text, color = TextMuted, fontSize = 13.sp, lineHeight = 19.sp,
                        maxLines = if (expanded) Int.MAX_VALUE else 3, overflow = TextOverflow.Ellipsis,
                        onTextLayout = { if (!expanded) clamped = it.hasVisualOverflow },
                    )
                }
                if (clamped || expanded) TextButton(
                    { expanded = !expanded }, Modifier.heightIn(min = 36.dp), shape = MaterialTheme.shapes.small,
                    contentPadding = PaddingValues(horizontal = 0.dp, vertical = 4.dp), colors = neutralTextButtonColors(),
                ) { Text(if (expanded) "Hide transcript" else "View transcript", fontSize = 12.sp, fontWeight = FontWeight.Bold) }
            }
        }
    }
}

/** "Transcribing…" breathes (opacity 1 → 0.4 → 1, ease-in-out, every 2 s) until the text arrives; still under Remove animations. */
@Composable private fun Modifier.breathing(): Modifier {
    if (reducedMotion()) return this
    val breath = rememberInfiniteTransition(label = "transcribing")
        .animateFloat(1f, 0.4f, infiniteRepeatable(tween(1_000, easing = EaseInOut), RepeatMode.Reverse), label = "breath")
    return graphicsLayer { alpha = breath.value }
}

// --- Composer: staged recording ---------------------------------------------------------------------

/**
 * A recording staged in the composer (sent with the message's text and files): play/pause of
 * the local copy, its waveform and length, its upload status (Retry when it failed and the
 * composer retries from the chip) and Remove, which cancels the upload and deletes it.
 */
@Composable internal fun StagedVoiceChip(
    draft: DraftAttachmentUi, remove: (String) -> Unit, retry: ((String) -> Unit)?, enabled: Boolean, busy: Boolean,
) {
    val context = LocalContext.current
    val id = "draft:${draft.key}"
    val status = VoicePlayback.status
    val active = status.id == id
    val playing = active && status.playing
    val duration = draft.durationMs ?: 0L
    val positionState = playbackPosition(id)
    val progressOf: () -> Float = remember(id, active, duration) {
        { if (active && duration > 0) (positionState.value.toFloat() / duration).coerceIn(0f, 1f) else 0f }
    }
    val clock = remember(id, duration, active) {
        derivedStateOf { VoiceMessages.playerClock(duration, positionState.value, active) }
    }
    val levels = remember(draft.waveform) { VoiceMessages.decodeWaveform(draft.waveform) }
    DisposableEffect(id) { onDispose { VoicePlayback.stop(id) } }
    Row(
        // One capsule, as on web and iPhone: play, waveform and length on one line (a status
        // under the waveform only while uploading or failed), a quiet round Remove inside it.
        Modifier.entrance(MOTION_BASE, dy = 6.dp, scale = 0.98f).widthIn(max = 320.dp).fillMaxWidth().heightIn(min = 52.dp)
            .background(SurfaceComposer, RoundedCornerShape(percent = 50))
            .border(1.dp, if (draft.error != null) ErrorText.copy(alpha = 0.6f) else Border, RoundedCornerShape(percent = 50))
            .padding(start = 8.dp, top = 6.dp, bottom = 6.dp)
            .semantics { contentDescription = "${VoiceMessages.LABEL}, ${VoiceMessages.clock(duration)}" },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        PlayPauseButton(playing, draft.localUrl != null, 32.dp) {
            VoicePlayback.toggle(context, id, { draft.localUrl }) {}
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Spacer(Modifier.fillMaxWidth().height(22.dp).waveform(levels, progressOf, TextMuted.copy(alpha = 0.42f)))
            val detail = when {
                draft.error != null -> draft.error
                busy && draft.attachment == null -> "Uploading ${(draft.progress * 100).toInt()}%"
                else -> null
            }
            detail?.let { Text(it, color = if (draft.error != null) ErrorText else TextMuted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
        }
        VoiceClockText(failed = false, clock = clock)
        if (draft.error != null && retry != null) TextButton({ retry(draft.key) }, enabled = enabled, shape = MaterialTheme.shapes.small,
            contentPadding = PaddingValues(horizontal = 6.dp), colors = neutralTextButtonColors()) { Text("Retry", fontSize = 12.sp) }
        val interactions = remember { MutableInteractionSource() }
        IconButton({ VoicePlayback.stop(id); remove(draft.key) }, Modifier.size(44.dp).padding(end = 4.dp), enabled = enabled, interactionSource = interactions) {
            Icon(painterResource(R.drawable.lucide_x), "Remove voice message", Modifier.size(16.dp).iconMotion(IconMotion.Close, interactions), tint = if (enabled) TextMuted else TextMuted.copy(alpha = 0.4f))
        }
    }
}

// --- Composer: recording ----------------------------------------------------------------------------

/** A finished recording ready to upload: AAC in MP4, its length and its base64 waveform. */
internal data class VoiceRecording(val file: File, val durationMs: Long, val waveform: String)

/**
 * One active recording to a cache file (AAC/MPEG-4, mono, 64 kbps) through the call's microphone
 * processing ([VoiceNoteCapture]: 48 kHz, denoiser and voice DSP at the saved strength), or, when
 * that can't start, plain MediaRecorder (44.1 kHz). Created and finalized on [Dispatchers.IO];
 * [sample] and [snapshotSamples] run on Main.
 */
private class ActiveVoiceRecording(
    private val processed: VoiceNoteCapture?,
    private val recorder: MediaRecorder?,
    private val file: File,
    private val startedAt: Long,
    private val plainLostFlag: () -> Boolean,
) {
    private var samples = IntArray(512)
    private var count = 0
    @Volatile private var closed = false

    val elapsedMs: Long get() = SystemClock.elapsedRealtime() - startedAt
    /** The microphone went away under the recording, which has stopped taking audio. */
    val inputLost: Boolean get() = processed?.inputLost == true || plainLostFlag()
    /** The recording's audio reaches `onPcm` (not on the MediaRecorder fallback). */
    val streams: Boolean get() = processed != null

    /** The input amplitude now (0..32767); it also joins the waveform. Main thread only. */
    fun sample(): Int {
        if (closed) return 0
        val amplitude = processed?.takePeak() ?: runCatching { recorder?.maxAmplitude ?: 0 }.getOrDefault(0)
        if (count == samples.size) samples = samples.copyOf(samples.size * 2)
        samples[count++] = amplitude
        return amplitude
    }

    /** Copies the plain-recorder samples on Main before [finish] runs off-Main. */
    fun snapshotSamples(): IntArray = samples.copyOf(count)

    /** Stops, pushes the tail through, encodes the waveform and returns the finished file, or null (deleted). IO thread. */
    fun finishBlocking(durationMs: Long, fallbackSamples: IntArray): VoiceRecording? {
        if (closed) return null
        closed = true
        val capture = processed
        val currentRecorder = recorder
        val stopped = when {
            capture != null -> capture.finish()
            // stop() throws when no audio arrived yet (a very short recording).
            currentRecorder != null -> runCatching { currentRecorder.stop() }.isSuccess.also { runCatching { currentRecorder.release() } }
            else -> false
        }
        if (!stopped || file.length() == 0L) {
            file.delete()
            return null
        }
        val envelope = capture?.envelope() ?: fallbackSamples
        return VoiceRecording(file, durationMs, VoiceMessages.encodeWaveform(VoiceMessages.waveform(envelope)))
    }

    /** Stops and deletes the recording without keeping anything. IO thread. */
    fun cancelBlocking() {
        if (closed) return
        closed = true
        processed?.cancel()
        recorder?.let { current ->
            runCatching { current.stop() }
            runCatching { current.release() }
        }
        file.delete()
    }
}

private class VoiceNoteRecorder(context: Context) {
    private val appContext = context.applicationContext

    /** Opens the microphone and encoder on [Dispatchers.IO]. [onPcm] runs on the capture's worker. */
    suspend fun start(onPcm: (ShortArray) -> Unit): ActiveVoiceRecording = withContext(Dispatchers.IO) {
        // One recording at a time: anything left here is an abandoned one.
        val directory = File(appContext.cacheDir, "voice-recordings").apply { mkdirs(); listFiles()?.forEach { it.delete() } }
        val output = File(directory, "${UUID.randomUUID()}.m4a")
        var processed: VoiceNoteCapture? = null
        var recorder: MediaRecorder? = null
        val plainLost = java.util.concurrent.atomic.AtomicBoolean(false)
        startWithFallback(
            processed = { processed = VoiceNoteCapture.start(appContext, output, onPcm) },
            plain = { recorder = plainRecorder(output) { plainLost.set(true) } },
        ) { Log.w("CaperVoice", "Voice message processing could not start; recording with MediaRecorder", it) }
        ActiveVoiceRecording(processed, recorder, output, SystemClock.elapsedRealtime()) { plainLost.get() }
    }

    private fun plainRecorder(output: File, onError: () -> Unit): MediaRecorder {
        val next = if (Build.VERSION.SDK_INT >= 31) MediaRecorder(appContext) else @Suppress("DEPRECATION") MediaRecorder()
        try {
            next.setAudioSource(MediaRecorder.AudioSource.MIC)
            next.setOutputFormat(MediaRecorder.OutputFormat.MPEG_4)
            next.setAudioEncoder(MediaRecorder.AudioEncoder.AAC)
            next.setAudioChannels(1)
            next.setAudioSamplingRate(44_100)
            next.setAudioEncodingBitRate(64_000)
            next.setOutputFile(output.absolutePath)
            next.setOnErrorListener { failed, _, _ -> if (next === failed) onError() }
            next.prepare()
            next.start()
        } catch (error: Throwable) {
            next.release()
            output.delete()
            throw error
        }
        return next
    }
}

/**
 * The composer's recording: dictation after a tap (Done transcribes it into the draft at the
 * caret; "Voice note" keeps it as a voice message), or a voice message held (release stops,
 * slide up locks), with its timer and live meter, and the hint or error under the field. A voice
 * message goes to [onRecorded], which stages or sends it. A failed transcription keeps the audio
 * for Retry or "Keep as voice note".
 */
@Stable internal class VoiceRecorderState(context: Context, private val view: View, private val scope: CoroutineScope) {
    /** A finished dictation: transcribing (no [error]) or failed. */
    data class Dictation(val recording: VoiceRecording, val error: String? = null)
    private val recorder = VoiceNoteRecorder(context)
    /** Background cleanup scope that outlives composition disposal so onDispose never blocks Main. */
    private val cleanupScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val live = LiveLevels()
    private var activeRecording: ActiveVoiceRecording? = null
    private var provisionalStartedAt = 0L
    private var finishing by mutableStateOf(false)
    private var disposed = false
    var recording by mutableStateOf(false)
        private set
    /** Started by a tap or locked: the bar offers Stop and discard; releasing does nothing. */
    var handsFree by mutableStateOf(false)
        private set
    /** A finger has held the mic past a tap's length: the release hint and the lock show. */
    var holding by mutableStateOf(false)
        private set
    /** When the finger holding the mic went down (`SystemClock.uptimeMillis`), or null. */
    var pressedAt: Long? = null
    var elapsedMs by mutableLongStateOf(0L)
        private set
    /** The live bars, oldest first, and when the newest arrived (`SystemClock.elapsedRealtime`). */
    var bars by mutableStateOf(emptyList<Float>())
        private set
    var lastBarAt by mutableLongStateOf(0L)
        private set
    /** The bar still forming, drawn at the right edge so speech shows at once. */
    var pending by mutableFloatStateOf(0f)
        private set
    /** How far a hold has slid up (negative px); the lock follows it. */
    var lift by mutableFloatStateOf(0f)
    var notice by mutableStateOf<String?>(null)
        private set
    var noticeIsError by mutableStateOf(false)
        private set
    /** Bumped by every start, so a release after an automatic 10:00 stop does nothing. */
    var session = 0
        private set
    var onRecorded: (VoiceRecording) -> Unit = {}
    /** Dictation: the recording's words, and putting them at the draft's caret (false: too long). */
    var transcribe: (suspend (File) -> String)? = null
    var insert: ((String) -> Boolean)? = null
    val dictates get() = transcribe != null && insert != null
    /** Why this composer can't take a voice message now (a staged one): holds and "Voice note" wait. */
    var noteBlocked by mutableStateOf<String?>(null)
    /** This recording is dictation (a tap); a hold, the lock or "Voice note" makes it a voice message. */
    var dictating by mutableStateOf(false)
        private set
    var dictation by mutableStateOf<Dictation?>(null)
        private set
    /** Live dictation: opens a socket that sends the words so far (on any thread); null without one. */
    var listen: (((String) -> Unit) -> LiveDictation?)? = null
    /** The words so far while dictating, from live dictation. */
    var words by mutableStateOf("")
        private set
    /** Done while live words showed: the bar stays, still and showing them, until they land in the
     * draft (or fail), so the bar and the draft swap once. */
    data class Settling(val words: String, val elapsedMs: Long)
    var settling by mutableStateOf<Settling?>(null)
    /** Dictation that heard no words: the microphone shakes once per increment and is ready again. */
    var nudges by mutableStateOf(0)
        private set
    /** The recording bar shows: recording, or holding Done's words until they land. */
    val showsBar get() = recording || settling != null
    /** This recording's live dictation; the capture's worker sends it audio. */
    @Volatile private var listening: LiveDictation? = null
    private var transcription: Job? = null

    fun hint(text: String) { notice = text; noticeIsError = false }
    fun error(text: String) { notice = text; noticeIsError = true }
    fun clearHint() { if (!noticeIsError) notice = null }

    fun start(): Boolean {
        if (recording) return true
        if (dictation != null || finishing || disposed) return false
        VoicePlayback.stop()
        val id = ++session
        provisionalStartedAt = SystemClock.elapsedRealtime()
        recording = true
        dictating = dictates
        handsFree = false
        holding = false
        elapsedMs = 0L
        lift = 0f
        live.clear()
        bars = emptyList()
        notice = null
        view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
        scope.launch {
            val started = try {
                withContext(NonCancellable) { recorder.start { pcm -> listening?.send(pcm) } }
            } catch (_: Throwable) {
                if (!disposed && recording && session == id) {
                    reset()
                    error("Couldn’t start recording. Check that no other app is using the microphone.")
                }
                return@launch
            }
            if (disposed || !recording || session != id) {
                cleanupScope.launch { started.cancelBlocking() }
                return@launch
            }
            activeRecording = started
            // The words appear as they are spoken; without the processed audio (MediaRecorder)
            // or a socket, Done sends the recording instead.
            if (dictating && started.streams) {
                listening = listen?.invoke { text -> scope.launch { if (session == id && dictating) words = text } }
            }
        }
        return true
    }

    /** A tap (not a hold), or a hold slid up to the lock, keeps recording hands-free until Stop or discard. */
    fun keepRecordingHandsFree() { if (recording) { handsFree = true; holding = false; lift = 0f; pressedAt = null } }

    /** A hold slid up to the lock: a voice message, hands-free. */
    fun lock() { if (recording) { keepRecordingHandsFree(); dictating = false; stopListening() } }

    /** A voice message, not dictation (or nothing): stop transcribing it. */
    private fun stopListening() {
        listening?.close()
        listening = null
        words = ""
    }

    /** Samples the input and the clock; returns how long to wait before the next sample (ms). */
    fun tick(): Long {
        if (!recording) return VoiceMessages.LIVE_SAMPLE_MS
        val now = SystemClock.elapsedRealtime()
        val active = activeRecording
        if (active != null) {
            if (live.sample(VoiceMessages.meterLevel(active.sample()), now)) bars = live.values
            lastBarAt = live.lastBarAt ?: now
            pending = live.pending
        }
        // Still down after a tap's length: show what releasing and sliding do.
        val down = pressedAt
        // A hold is a voice message; without room for one it stays dictation.
        if (!handsFree && !holding && down != null && SystemClock.uptimeMillis() - down >= VoiceMessages.TAP_MS &&
            (!dictating || noteBlocked == null)) {
            holding = true
            if (dictating) { dictating = false; stopListening(); view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY) }
        }
        elapsedMs = active?.elapsedMs ?: (now - provisionalStartedAt)
        if (elapsedMs >= VoiceMessages.MAX_DURATION_MS) stop()
        else if (active?.inputLost == true) {
            // As at the limit (web's onLimit): what was captured is kept; say why it ended early.
            stop()
            error("The microphone disconnected, so the recording stopped.")
        }
        return if (active != null) live.nextSampleIn(now) else VoiceMessages.LIVE_SAMPLE_MS
    }

    /**
     * Done, Stop, release or 10:00: a dictation is transcribed into the draft; a voice message
     * (or [asVoice], the bar's "Voice note") goes to [onRecorded]. Under a second is discarded.
     */
    fun stop(asVoice: Boolean = false) {
        if (!recording) return
        val active = activeRecording
        activeRecording = null
        val elapsed = active?.elapsedMs ?: (SystemClock.elapsedRealtime() - provisionalStartedAt)
        val duration = VoiceMessages.recordedDuration(elapsed)
        val dictated = dictating && !asVoice && dictates
        val spoken = listening
        listening = null
        val currentWords = words
        val currentElapsed = elapsedMs
        // Invalidate any still-starting session so it cancels off-Main once opened.
        session++
        if (duration == null || active == null) {
            reset()
            spoken?.close()
            if (active != null) cleanupScope.launch { active.cancelBlocking() }
            hint(VoiceMessages.TOO_SHORT)
            return
        }
        val fallbackSamples = active.snapshotSamples()
        // Set before reset, so the bar never blinks out before the words land.
        if (dictated && spoken != null && currentWords.isNotBlank()) settling = Settling(currentWords, currentElapsed)
        finishing = true
        reset()
        scope.launch {
            val finished = withContext(Dispatchers.IO + NonCancellable) { active.finishBlocking(duration, fallbackSamples) }
            if (disposed || !isActive) {
                spoken?.close()
                if (finished != null) cleanupScope.launch { finished.file.delete() }
                return@launch
            }
            finishing = false
            when {
                finished == null -> { spoken?.close(); settling = null; hint(VoiceMessages.TOO_SHORT) }
                dictated -> transcribe(finished, spoken)
                else -> { spoken?.close(); onRecorded(finished) }
            }
        }
    }

    /**
     * Inserts the words at the caret: live dictation's [spoken] words when they come back,
     * otherwise the recording, transcribed (Retry always is); a failure keeps the audio. No words
     * heard just shakes the microphone: there is nothing worth keeping or retrying.
     */
    fun transcribe(recording: VoiceRecording, spoken: LiveDictation? = null) {
        val post = transcribe
        if (post == null) { spoken?.close(); settling = null; return }
        transcription?.cancel()
        dictation = Dictation(recording)
        transcription = scope.launch {
            var heard = true
            val failure = try {
                val text = spoken?.finish() ?: post(recording.file)
                heard = text.isNotBlank()
                if (!heard || insert?.invoke(text) == true) null else "Messages must be 4,000 characters or fewer."
            } catch (error: kotlinx.coroutines.CancellationException) { throw error }
            catch (error: Exception) { error.message ?: VoiceMessages.dictationError(null) }
            if (dictation?.recording != recording) return@launch
            settling = null
            if (failure == null) {
                val gone = recording.file
                cleanupScope.launch { gone.delete() }
                dictation = null
            } else dictation = Dictation(recording, failure)
            if (!heard) {
                nudges++
                view.performHapticFeedback(if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS)
            }
        }.also { job -> if (spoken != null) job.invokeOnCompletion { spoken.close() } }
    }

    /** Cancel (while transcribing) or Discard (after a failure): the audio goes. */
    fun dropDictation() {
        settling = null
        val current = dictation ?: return
        transcription?.cancel()
        dictation = null
        val gone = current.recording.file
        cleanupScope.launch { gone.delete() }
    }

    /** A failed dictation becomes a voice message after all. */
    fun keepDictationAsVoice() {
        val current = dictation ?: return
        dictation = null
        onRecorded(current.recording)
    }

    fun discard(haptic: Boolean) {
        if (!recording) return
        session++
        val active = activeRecording
        activeRecording = null
        stopListening()
        reset()
        if (active != null) cleanupScope.launch { active.cancelBlocking() }
        if (haptic) view.performHapticFeedback(if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS)
    }

    fun dispose() {
        disposed = true
        discard(haptic = false)
        dropDictation()
    }

    private fun reset() {
        recording = false
        dictating = false
        handsFree = false
        holding = false
        pressedAt = null
        pending = 0f
        lift = 0f
        words = ""
        live.clear()
        bars = emptyList()
        elapsedMs = 0L
    }
}

/**
 * One recorder per composer ([key]): it samples while recording, and a recording in progress is
 * discarded when the composer goes away or the app leaves the foreground.
 */
@Composable internal fun rememberVoiceRecorder(
    key: Any, onRecorded: (VoiceRecording) -> Unit,
    transcribe: (suspend (File) -> String)? = null, insert: ((String) -> Boolean)? = null,
    listen: (((String) -> Unit) -> LiveDictation?)? = null,
): VoiceRecorderState {
    val context = LocalContext.current
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    val state = remember(key) { VoiceRecorderState(context, view, scope) }
    state.onRecorded = onRecorded
    state.transcribe = transcribe
    state.listen = listen
    state.insert = insert
    LaunchedEffect(state, state.recording) {
        while (state.recording && isActive) delay(state.tick())
    }
    LaunchedEffect(state.notice, state.noticeIsError) {
        if (state.notice != null && !state.noticeIsError) { delay(2_500); state.clearHint() }
    }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { state.discard(haptic = false) }
    DisposableEffect(state) { onDispose { state.dispose() } }
    return state
}

/** Kept for the reason tests: no staged voice message, so a pending message or an old Android in a call. */
internal fun voiceRecordBlockedReason(pendingMessage: Boolean, inVoiceCall: Boolean, sdk: Int = Build.VERSION.SDK_INT): String? =
    voiceMicBlockedReason(stagedVoice = false, pendingMessage = pendingMessage, inVoiceCall = inVoiceCall, sdk = sdk)

/**
 * Why the mic can't record right now, or null, following the voice call as it starts and ends.
 * [stagedVoice]: the composer already holds one; [pendingMessage]: only blocks when stopping
 * would send at once.
 */
@Composable internal fun voiceRecordBlocked(pendingMessage: Boolean, stagedVoice: Boolean = false): String? {
    val call by VoiceCallService.state.collectAsStateWithLifecycle()
    val sendOnStop = VoicePreferences.sendOnStop(LocalContext.current)
    return voiceMicBlockedReason(stagedVoice, pendingMessage && sendOnStop,
        call.phase != VoiceState.Phase.IDLE && call.phase != VoiceState.Phase.FAILED, Build.VERSION.SDK_INT)
}

/**
 * Stages (the default) or sends a finished recording, by the "send as soon as I stop" setting.
 * [stage] and [send] take the recording over.
 */
@Composable internal fun rememberVoiceStop(stage: (VoiceRecording) -> Unit, send: (VoiceRecording) -> Unit): (VoiceRecording) -> Unit {
    val context = LocalContext.current
    val latestStage by rememberUpdatedState(stage)
    val latestSend by rememberUpdatedState(send)
    return remember(context) {
        { recording ->
            when (VoiceMessages.stopAction(VoicePreferences.sendOnStop(context))) {
                VoiceMessages.StopAction.STAGE -> latestStage(recording)
                VoiceMessages.StopAction.SEND -> latestSend(recording)
            }
        }
    }
}

/**
 * The composer's microphone ("Dictate"), a tool button like Emoji: a tap dictates hands-free
 * (Done in the bar inserts the words); a press and hold records a voice message until release,
 * and sliding up locks it hands-free. The bar rises above the field, which stays editable with
 * the keyboard up. While the words come back the microphone spins (there is nothing to cancel).
 * The first press asks for the microphone. [blocked] explains why it can't record now.
 */
@Composable internal fun VoiceRecordButton(state: VoiceRecorderState, enabled: Boolean, voiceBlocked: String?) {
    // A staged voice message only blocks another one: dictation still works.
    state.noteBlocked = voiceBlocked
    val blocked = if (state.dictates) voiceRecordBlocked(pendingMessage = false) else voiceBlocked
    val label = if (state.dictates) VoiceMessages.DICTATE_LABEL else "Record voice message"
    val context = LocalContext.current
    val view = LocalView.current
    val lockDistance = with(LocalDensity.current) { VoiceMessages.LOCK_DP.dp.toPx() }
    // The field stays editable beside the bar, so the keyboard stays as it was.
    val handsFree = { state.keepRecordingHandsFree() }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) { if (state.start()) handsFree() } else state.error(VoiceMessages.PERMISSION_ERROR)
    }
    val currentBlocked by rememberUpdatedState(blocked)
    val interactions = remember { MutableInteractionSource() }
    val allowed = { ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED }
    // Screen readers activate it with a tap: hands-free recording.
    val activate = {
        val reason = currentBlocked
        when {
            reason != null -> state.hint(reason)
            state.dictation != null -> {}
            !allowed() -> permission.launch(Manifest.permission.RECORD_AUDIO)
            state.start() -> handsFree()
        }
    }
    val usable = enabled && blocked == null && state.dictation == null
    val transcribing = state.dictation?.error == null && state.dictation != null
    val tint = when { state.recording -> Terracotta; usable -> TextMuted; else -> TextMuted.copy(alpha = 0.4f) }
    val still = reducedMotion()
    val nudge = remember { Animatable(0f) }
    LaunchedEffect(state.nudges) {
        if (state.nudges == 0 || still) return@LaunchedEffect
        nudge.snapTo(0f)
        nudge.animateTo(0f, keyframes {
            durationMillis = MOTION_SLOW
            -4f at 52; 4f at 104; -4f at 156; 4f at 208
        })
    }
    Box(
        Modifier.size(48.dp)
            .graphicsLayer { translationX = nudge.value.dp.toPx() }
            .semantics {
                contentDescription = label
                role = Role.Button
                stateDescription = blocked ?: when {
                    transcribing -> VoiceMessages.TRANSCRIBING
                    state.recording -> "Recording"
                    state.dictates -> "Tap to dictate, or hold to record a voice message"
                    else -> "Tap to record, or press and hold"
                }
                if (!enabled) disabled()
                if (enabled) onClick(label) { activate(); true }
            }
            .indication(interactions, ripple(bounded = false, radius = 24.dp))
            .then(if (!enabled) Modifier else Modifier.pointerInput(state) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    down.consume()
                    val press = PressInteraction.Press(down.position)
                    interactions.tryEmit(press)
                    val reason = currentBlocked
                    val started = when {
                        reason != null -> { state.hint(reason); false }
                        state.dictation != null -> false
                        !allowed() -> { permission.launch(Manifest.permission.RECORD_AUDIO); false }
                        else -> state.start()
                    }
                    val session = state.session
                    if (started) state.pressedAt = SystemClock.uptimeMillis()
                    var lifted = false
                    var heldFor = 0L
                    var locked = false
                    try {
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            change.consume()
                            heldFor = change.uptimeMillis - down.uptimeMillis
                            if (!change.pressed) { lifted = true; break }
                            if (started && !locked && state.recording && state.session == session && !state.handsFree) {
                                val dy = (change.position.y - down.position.y).coerceAtMost(0f)
                                state.lift = dy
                                if (dy < -lockDistance) {
                                    locked = true
                                    state.lock()
                                    view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                                }
                            }
                        }
                    } finally {
                        interactions.tryEmit(PressInteraction.Release(press))
                        if (started && state.recording && state.session == session) {
                            when {
                                // A tap or a lock records hands-free; a hold stops on release. If
                                // the system took the touch, keep recording rather than lose it.
                                locked || !lifted || heldFor < VoiceMessages.TAP_MS -> handsFree()
                                !state.handsFree -> state.stop(asVoice = !state.dictating)
                            }
                        }
                    }
                }
            }),
        contentAlignment = Alignment.Center,
    ) {
        if (transcribing) CircularProgressIndicator(Modifier.size(18.dp), color = TextMuted, strokeWidth = 2.dp)
        else Icon(painterResource(R.drawable.lucide_mic), null, Modifier.size(20.dp), tint = tint)
    }
}

/** Hands-free recording from a hardware keyboard: Enter stops, Escape discards. */
internal fun Modifier.voiceRecordingKeys(state: VoiceRecorderState): Modifier = onPreviewKeyEvent { event ->
    if (!state.recording || !state.handsFree || event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
    when (event.key) {
        Key.Enter, Key.NumPadEnter -> { state.stop(); true }
        Key.Escape -> { state.discard(haptic = false); true }
        else -> false
    }
}

/**
 * Above the composer's field while recording: `[trash] ● 0:07 ⋯live⋯ [Done]` while dictating,
 * `[Stop]` for a voice message, Done or Stop chalk pulsing once a second. A voice message is a
 * hold of the mic, so there is no "Voice note" button. While held, a live mic takes Stop's
 * place with the lock above it and discard steps out (releasing stops), while the mic in the
 * field keeps the gesture. While dictating, the words so far sit above the controls.
 */
@Composable internal fun VoiceRecordingBar(state: VoiceRecorderState, modifier: Modifier = Modifier) {
    val still = reducedMotion()
    val lockDistance = with(LocalDensity.current) { VoiceMessages.LOCK_DP.dp.toPx() }
    Column(modifier.background(SurfaceComposer, ComposerShape).border(1.dp, Border, ComposerShape)) {
        // After Done the bar holds still with the words until they reach the draft.
        val settling = state.settling
        val words = settling?.words ?: state.words.takeIf { state.dictating }.orEmpty()
        AnimatedVisibility(
            words.isNotEmpty(),
            enter = if (still) EnterTransition.None else fadeIn(tween(VOICE_OPEN_MS, easing = VoiceEase)) + expandVertically(tween(VOICE_OPEN_MS, easing = VoiceEase), Alignment.Bottom),
            exit = ExitTransition.None,
        ) { LiveWords(words) }
        Row(
            Modifier.fillMaxWidth().height(48.dp).padding(start = 2.dp, end = 4.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            val interactions = remember { MutableInteractionSource() }
            // While a finger is on the mic it is the control (releasing a hold stops), so discard
            // keeps its place but stays out of sight, also in a press's first moments before it
            // is known to be a tap or a hold, so it never appears only to vanish. A tap or the
            // lock eases it in.
            val offersDiscard = state.handsFree || settling != null
            val discardShown by animateFloatAsState(
                if (offersDiscard) 1f else 0f,
                if (still || !offersDiscard) snap() else tween(MOTION_BASE, easing = VoiceEase), label = "discard",
            )
            IconButton({ if (settling != null) state.dropDictation() else state.discard(haptic = true) }, Modifier.size(44.dp).graphicsLayer { alpha = discardShown; scaleX = 0.8f + 0.2f * discardShown; scaleY = scaleX }, enabled = offersDiscard, interactionSource = interactions) {
                Icon(painterResource(R.drawable.lucide_trash_2), if (state.dictating || settling != null) "Discard dictation" else "Discard voice message", Modifier.size(18.dp).iconMotion(IconMotion.Trash, interactions), tint = TextMuted)
            }
            // The live dot breathes while recording; steady without animations.
            val breath = if (still || settling != null) null else rememberInfiniteTransition(label = "dot")
                .animateFloat(1f, 0.35f, infiniteRepeatable(tween(900, easing = EaseInOut), RepeatMode.Reverse), label = "breathe")
            Box(Modifier.size(8.dp).graphicsLayer { alpha = breath?.value ?: 1f }.background(TerracottaBright, CircleShape))
            // Closing keeps the last time shown while the bar fades and folds away.
            val shownElapsed = remember { mutableLongStateOf(0L) }
            if (state.showsBar) shownElapsed.longValue = settling?.elapsedMs ?: state.elapsedMs
            val elapsed = shownElapsed.longValue
            Text(
                VoiceMessages.clock(elapsed), Modifier.semantics { contentDescription = "Recording, ${VoiceMessages.clock(elapsed)}" },
                color = Text, fontSize = 14.sp, fontWeight = FontWeight.Medium, style = TabularNumbers,
            )
            LiveBars(state, still, Modifier.weight(1f).height(28.dp))
            // The trailing control cross-fades: nothing during a press's first moments (a tap
            // or a hold, not known yet), the live mic and lock while held, Done or Stop once
            // hands-free, a spinner while Done's words land. Closing keeps the last one.
            val slot = when {
                state.holding -> TrailingSlot.Hold
                settling != null -> TrailingSlot.Settling
                state.handsFree -> if (state.dictating) TrailingSlot.Done else TrailingSlot.Stop
                else -> TrailingSlot.Press
            }
            val shownSlot = remember { mutableStateOf(slot) }
            if (state.showsBar) shownSlot.value = slot
            Crossfade(shownSlot.value, Modifier.size(40.dp), if (still) snap() else tween(MOTION_BASE, easing = VoiceEase), label = "trailing") { current ->
                Box(Modifier.size(40.dp), contentAlignment = Alignment.Center) {
                    when (current) {
                        TrailingSlot.Press -> {}
                        TrailingSlot.Hold -> {
                            Box(Modifier.size(36.dp).background(Terracotta, CircleShape), contentAlignment = Alignment.Center) {
                                Icon(painterResource(R.drawable.lucide_mic), null, Modifier.size(18.dp), tint = Text)
                            }
                            LockHint((-state.lift / lockDistance).coerceIn(0f, 1f), Modifier.align(Alignment.BottomCenter)
                                // Taller than the bar: drawn above it, over the conversation.
                                .wrapContentHeight(Alignment.Bottom, unbounded = true).offset(y = (-56).dp))
                        }
                        TrailingSlot.Settling -> CircularProgressIndicator(Modifier.size(18.dp), color = TextMuted, strokeWidth = 2.dp)
                        TrailingSlot.Done, TrailingSlot.Stop -> LiveStopButton(still, done = current == TrailingSlot.Done) { state.stop() }
                    }
                }
            }
        }
    }
}

private enum class TrailingSlot { Press, Hold, Done, Stop, Settling }

/** Eases in and out, so the bar's changes feel gradual rather than snapping (web's --ease-in-out). */
private val VoiceEase = CubicBezierEasing(0.45f, 0f, 0.2f, 1f)
private const val VOICE_OPEN_MS = 280
private const val VOICE_CLOSE_MS = 200

/**
 * Live dictation's words so far, muted italics above the bar's controls: the newest line in
 * view, at most three, older ones clipped and fading out of the top.
 */
@Composable private fun LiveWords(words: String) {
    val lineHeight = LiveWordsSize * 1.45f
    val tallest = with(LocalDensity.current) { lineHeight.toDp() } * 3 + 10.dp
    Box(
        Modifier.fillMaxWidth().heightIn(max = tallest).clipToBounds()
            .graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen)
            .drawWithContent {
                drawContent()
                drawRect(Brush.verticalGradient(0f to Color.Transparent, 12.dp.toPx() / size.height to Color.Black), blendMode = BlendMode.DstIn)
            }
            .padding(start = 12.dp, end = 12.dp, top = 8.dp, bottom = 2.dp)
            .semantics { liveRegion = LiveRegionMode.Polite },
    ) {
        Text(
            words, Modifier.fillMaxWidth().wrapContentHeight(Alignment.Bottom, unbounded = true),
            color = TextMuted, fontSize = LiveWordsSize, fontStyle = FontStyle.Italic, lineHeight = lineHeight,
        )
    }
}

private val LiveWordsSize = 15.sp

/** The hands-free Done or Stop: a chalk circle with obsidian ink, and a botanical ring that grows and fades from it every second. */
@Composable private fun LiveStopButton(still: Boolean, done: Boolean = false, stop: () -> Unit) {
    val pulse = if (still) null else {
        val transition = rememberInfiniteTransition(label = "live")
        transition.animateFloat(0f, 1f, infiniteRepeatable(tween(1_000, easing = { 1 - (1 - it) * (1 - it) * (1 - it) })), label = "ring")
    }
    FilledIconButton(
        stop, Modifier.size(40.dp).drawBehind {
            val p = pulse?.value ?: return@drawBehind
            val grow = 7.dp.toPx() * p
            drawCircle(
                TerracottaBright.copy(alpha = 0.55f * (1 - p)), size.minDimension / 2 + grow,
                style = androidx.compose.ui.graphics.drawscope.Stroke(2.dp.toPx()),
            )
        }.semantics { contentDescription = if (done) VoiceMessages.DONE_LABEL else "Stop recording" }, shape = CircleShape,
        colors = IconButtonDefaults.filledIconButtonColors(containerColor = Action, contentColor = OnAction),
    ) {
        if (done) Icon(painterResource(R.drawable.lucide_check), null, Modifier.size(18.dp))
        else Box(Modifier.size(11.dp).background(OnAction, RoundedCornerShape(2.5.dp)))
    }
}

/** Above a held mic: a lock with an arrow under it; sliding up lifts the lock and fades the arrow. */
@Composable private fun LockHint(progress: Float, modifier: Modifier) {
    Column(
        modifier.background(SurfaceRaised, CircleShape).border(1.dp, Border, CircleShape)
            .width(34.dp).padding(vertical = 12.dp),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(painterResource(R.drawable.lucide_lock_keyhole), null, Modifier.size(14.dp).offset(y = (-6 * progress).dp), tint = Text)
        Icon(painterResource(R.drawable.lucide_chevron_up), null, Modifier.size(14.dp).alpha(1 - progress), tint = TextMuted)
    }
}

/**
 * The live meter ("pinch bars"): a pill per bar, newest at the right, scrolling left at a
 * constant rate (shifted per display frame between new bars; without animations they step).
 * The bar still forming sits at the right edge at full size from the first sample, so speech
 * shows at once. Bars brighten from the bar's muted text toward its text as they get louder, and shrink and fade over the
 * last [LivePinchReach] on the left. Silence shows small dots.
 */
@Composable private fun LiveBars(state: VoiceRecorderState, still: Boolean, modifier: Modifier) {
    var frame by remember { mutableLongStateOf(0L) }
    LaunchedEffect(still) { if (!still) while (isActive) withFrameMillis { frame = it } }
    Spacer(modifier.fillMaxHeight().drawBehind {
        // Read every frame, so the bars glide between new ones.
        if (frame < 0L) return@drawBehind
        val bars = state.bars
        if (state.lastBarAt == 0L || size.width <= 0f) return@drawBehind
        val w = size.width
        val h = size.height
        val bar = LiveBarWidth.toPx()
        val step = LiveBarStep.toPx()
        val minHeight = LiveBarMinHeight.toPx()
        val reach = minOf(LivePinchReach.toPx(), 0.8f * w)
        // Keeps sliding past one step while a bar is late instead of pausing; the
        // late bar lands where the slide has got to (the cadence restarts at 3).
        val frac = if (still) 0f
            else ((SystemClock.elapsedRealtime() - state.lastBarAt).toFloat() / VoiceMessages.LIVE_BAR_MS).coerceIn(0f, 3f)
        clipRect {
            // k = 0 is the forming bar; then the finished ones, newest first.
            for (k in 0..bars.size) {
                val x = w - bar - frac * step - k * step
                if (x < -step) break
                val cx = x + bar / 2
                val scale = 1 - LivePinch * (1 - smoothstep(0f, reach, cx))
                val alpha = smoothstep(0f, 0.1f * w, cx)
                if (alpha < 0.02f) continue
                val level = VoiceMessages.liveShape(if (k == 0) state.pending else bars[bars.size - k])
                val height = maxOf(minHeight * maxOf(0.6f, scale), level * scale * h * 0.94f)
                val width = bar * (scale + 0.4f).coerceIn(0.6f, 1f)
                drawRoundRect(
                    mixRgb(TextMuted, Text, minOf(1f, 0.25f + 0.9f * level), alpha),
                    Offset(x + (bar - width) / 2, (h - height) / 2), Size(width, height),
                    CornerRadius(minOf(width, height) / 2),
                )
            }
        }
    })
}

private val LiveBarWidth = 3.dp
/** A 3 dp bar and a 3 dp gap. */
private val LiveBarStep = 6.dp
private val LiveBarMinHeight = 3.dp
/** How small bars get at the left edge (70% smaller), over this distance (at most 80% of the meter). */
private const val LivePinch = 0.7f
private val LivePinchReach = 40.dp

private fun smoothstep(from: Float, to: Float, t: Float): Float {
    val u = ((t - from) / (to - from)).coerceIn(0f, 1f)
    return u * u * (3 - 2 * u)
}

/** A straight sRGB mix, as the web meter draws it, at [alpha]. */
private fun mixRgb(from: Color, to: Color, t: Float, alpha: Float) = Color(
    from.red + (to.red - from.red) * t, from.green + (to.green - from.green) * t, from.blue + (to.blue - from.blue) * t, alpha,
)

/**
 * Above the composer's field: a failed dictation's card; while holding, what release does,
 * otherwise a short hint or the permission error; then the recording bar, which opens and folds
 * away with an ease in and out while the field under it stays editable.
 */
@kotlin.OptIn(ExperimentalLayoutApi::class)
@Composable internal fun VoiceRecordingNotice(state: VoiceRecorderState) {
    val sendOnStop = VoicePreferences.sendOnStop(LocalContext.current)
    // While transcribing the mic spins instead: the audio is already sent, so nothing to cancel.
    state.dictation?.takeIf { it.error != null }?.let { dictation ->
        val border = androidx.compose.foundation.BorderStroke(1.dp, Border)
        // Keeping the recording is the chalk primary; Retry stays a neutral capsule.
        @Composable fun Pill(label: String, icon: Int? = null, primary: Boolean = false, onClick: () -> Unit) =
            OutlinedButton(
                onClick, Modifier.height(40.dp), shape = CircleShape, border = if (primary) null else border,
                contentPadding = PaddingValues(start = if (icon == null) 14.dp else 12.dp, end = 14.dp),
                colors = ButtonDefaults.outlinedButtonColors(containerColor = if (primary) Action else SurfaceComposer, contentColor = if (primary) OnAction else Text),
            ) {
                if (icon != null) { Icon(painterResource(icon), null, Modifier.size(14.dp)); Spacer(Modifier.width(6.dp)) }
                Text(label, fontSize = 13.sp, fontWeight = FontWeight.Bold, maxLines = 1)
            }
        Column(
            Modifier.fillMaxWidth().padding(bottom = 8.dp).background(SurfaceRaised, CardShape)
                .border(1.dp, Border, CardShape).padding(12.dp)
                .semantics(mergeDescendants = false) { liveRegion = LiveRegionMode.Polite },
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Box(Modifier.size(30.dp).background(ErrorText.copy(alpha = 0.14f), CircleShape), contentAlignment = Alignment.Center) {
                    Text("!", color = ErrorText, fontSize = 15.sp, fontWeight = FontWeight.Bold)
                }
                Column(Modifier.weight(1f).semantics(mergeDescendants = true) {}) {
                    Text("Couldn’t insert your words", color = Text, fontSize = 13.sp, fontWeight = FontWeight.Bold)
                    Text(dictation.error.orEmpty(), color = TextMuted, fontSize = 12.sp)
                }
            }
            // Wraps on a narrow phone or at large text sizes instead of clipping.
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (state.noteBlocked == null) Pill(if (sendOnStop) "Send as voice note" else "Keep as voice note", R.drawable.lucide_audio_lines, primary = true) { state.keepDictationAsVoice() }
                Pill("Retry", R.drawable.lucide_rotate_ccw) { state.transcribe(dictation.recording) }
                val interactions = remember { MutableInteractionSource() }
                IconButton({ state.dropDictation() }, Modifier.size(40.dp).border(1.dp, Border, CircleShape), interactionSource = interactions) {
                    Icon(painterResource(R.drawable.lucide_trash_2), "Discard", Modifier.size(16.dp).iconMotion(IconMotion.Trash, interactions), tint = TextMuted)
                }
            }
        }
    }
    val text = when {
        state.recording && state.holding -> (if (sendOnStop) "Release to send" else "Release to add") + " · Slide up to lock"
        state.recording -> null
        else -> state.notice
    }
    if (text != null) Text(
        text, Modifier.fillMaxWidth().padding(bottom = 6.dp).semantics { liveRegion = LiveRegionMode.Polite },
        color = if (!state.recording && state.noticeIsError) ErrorText else TextMuted, fontSize = 12.sp,
    )
    val still = reducedMotion()
    AnimatedVisibility(
        state.showsBar,
        enter = if (still) EnterTransition.None else
            expandVertically(tween(VOICE_OPEN_MS, easing = VoiceEase), Alignment.Bottom) +
                fadeIn(tween(VOICE_OPEN_MS, easing = VoiceEase)) + slideInVertically(tween(VOICE_OPEN_MS, easing = VoiceEase)) { it / 8 },
        exit = if (still) ExitTransition.None else
            shrinkVertically(tween(VOICE_CLOSE_MS, easing = VoiceEase), Alignment.Top) + fadeOut(tween(VOICE_CLOSE_MS, easing = VoiceEase)),
    ) {
        VoiceRecordingBar(state, Modifier.padding(bottom = 8.dp).fillMaxWidth())
    }
}
