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
import androidx.compose.foundation.BorderStroke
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
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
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
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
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
import androidx.compose.ui.semantics.selected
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
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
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
import kotlin.math.abs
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
    data class Status(val id: String? = null, val playing: Boolean = false, val failed: Boolean = false, val speed: Float = 1f)

    var status by mutableStateOf(Status())
        private set

    fun speedLabel(speed: Float = status.speed): String = VoiceMessages.playbackSpeedLabel(speed)

    fun setSpeed(speed: Float) {
        val next = VoiceMessages.normalizePlaybackSpeed(speed)
        status = status.copy(speed = next)
        player?.setPlaybackSpeed(next)
    }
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
        current.setPlaybackSpeed(status.speed)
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
            current.setPlaybackSpeed(status.speed)
            current.play()
        } else {
            val startAt = positionMs ?: resume
            savedPositionMs = startAt
            status = status.copy(id = id, playing = true, failed = false)
            load(url, startAt, play = true)
        }
        status = status.copy(id = id, playing = true, failed = false)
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
        status = Status(speed = status.speed)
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
        var lastFrameMs = 0L
        while (playing && isActive) {
            withFrameMillis { frameMs ->
                if (frameMs - lastFrameMs < 33L) return@withFrameMillis
                lastFrameMs = frameMs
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

/**
 * Multi-strata prismatic waveform for sent voice messages, staged voice chips, and
 * inline voice-note previews, split at [progress] with a chalk playhead.
 */
private fun Modifier.waveform(
    levels: FloatArray?,
    progress: () -> Float,
    unplayed: Color,
    seed: VoiceStrataSeed? = null,
): Modifier = drawWithCache {
    val activeSeed = seed ?: VoiceStrataSeed.fromWaveform(levels)
    val cached = buildCachedPreviewStrata(size.width, size.height, density, activeSeed, levels)
    @Suppress("UNUSED_VARIABLE")
    val ignored = unplayed
    onDrawBehind {
        if (cached != null) drawCachedPreviewStrata(cached, progress())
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
        if (enabled) {
            val view = LocalView.current
            val label = VoicePlayback.speedLabel(status.speed)
            var speedMenuOpen by remember(attachment.id) { mutableStateOf(false) }
            Box {
                Box(
                    Modifier
                        .width(46.dp)
                        .clip(RoundedCornerShape(999.dp))
                        .border(1.dp, Border, RoundedCornerShape(999.dp))
                        .clickable(role = Role.Button, onClickLabel = "Choose playback speed") {
                            Haptics.tap(view)
                            speedMenuOpen = true
                        }
                        .padding(vertical = 3.dp)
                        .semantics { contentDescription = "Playback speed $label" },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        label,
                        color = TextMuted,
                        fontSize = 11.sp,
                        fontWeight = FontWeight.SemiBold,
                        style = TabularNumbers,
                        maxLines = 1,
                    )
                }
                DropdownMenu(
                    expanded = speedMenuOpen,
                    onDismissRequest = { speedMenuOpen = false },
                    containerColor = SurfaceRaised,
                    shape = PopoverShape,
                    border = BorderStroke(1.dp, Border),
                ) {
                    VoiceMessages.PLAYBACK_SPEEDS.forEach { rate ->
                        val activeSpeed = abs(status.speed - rate) < 0.01f
                        DropdownMenuItem(
                            text = {
                                Text(
                                    VoiceMessages.playbackSpeedLabel(rate),
                                    color = if (activeSpeed) chat.caper.android.ui.Text else TextMuted,
                                    fontSize = 13.sp,
                                    fontWeight = if (activeSpeed) FontWeight.SemiBold else FontWeight.Normal,
                                    style = TabularNumbers,
                                )
                            },
                            leadingIcon = {
                                if (activeSpeed) {
                                    Icon(
                                        painterResource(R.drawable.lucide_check),
                                        null,
                                        Modifier.size(16.dp),
                                        tint = Terracotta,
                                    )
                                } else {
                                    Spacer(Modifier.size(16.dp))
                                }
                            },
                            onClick = {
                                Haptics.tap(view)
                                VoicePlayback.setSpeed(rate)
                                speedMenuOpen = false
                            },
                            modifier = Modifier.semantics { selected = activeSpeed },
                        )
                    }
                }
            }
        }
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

/** "Transcribing…" breathes (opacity 1 → 0.4 → 1, ease-in-out, every 2 s) until the text arrives; still under Remove animations or when covered. */
@Composable private fun Modifier.breathing(): Modifier {
    if (reducedMotion() || LocalSpaceGlowPaused.current) return this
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
        // The saved audio's own length and shape, so the playhead meets the words it draws;
        // the clock and the meter's samples only when the file can't be read back.
        val (savedMs, envelope) = (if (capture != null) capture.durationMs() to capture.envelope() else VoiceNoteCapture.measure(file))
            ?.takeIf { it.first > 0 } ?: (durationMs to fallbackSamples)
        val duration = savedMs.coerceAtMost(VoiceMessages.MAX_DURATION_MS)
        return VoiceRecording(file, duration, VoiceMessages.encodeWaveform(VoiceMessages.waveform(envelope)))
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
@Stable internal class VoiceRecorderState(private val appContext: Context, private val view: View, private val scope: CoroutineScope) {
    /** A finished dictation: transcribing (no [error]) or failed. */
    data class Dictation(val recording: VoiceRecording, val error: String? = null)
    private val recorder = VoiceNoteRecorder(appContext)
    /** Background cleanup scope that outlives composition disposal so onDispose never blocks Main. */
    private val cleanupScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val live = LiveLevels()
    val strataMeter = VoiceStrataMeter(VoiceStrataTheme.PRISMATIC)
    private var activeRecording: ActiveVoiceRecording? = null
    private var provisionalStartedAt = 0L
    private var prefixDurationMs = 0L
    private var resumingFrom: VoiceRecording? = null
    private var finishing by mutableStateOf(false)
    private var disposed = false
    var recording by mutableStateOf(false)
        private set
    /** Stopped voice note awaiting inline botanical preview, `+ Resume`, Discard, or `↑ Send`. */
    var preview by mutableStateOf<VoiceRecording?>(null)
        private set
    /** Started by a tap: the bar offers Stop and Send. */
    var handsFree by mutableStateOf(false)
        private set
    var holding by mutableStateOf(false)
        private set
    var pressedAt: Long? = null
    var elapsedMs by mutableLongStateOf(0L)
        private set
    var bars by mutableStateOf(emptyList<Float>())
        private set
    var lastBarAt by mutableLongStateOf(0L)
        private set
    var pending by mutableFloatStateOf(0f)
        private set
    var lift by mutableFloatStateOf(0f)
    var notice by mutableStateOf<String?>(null)
        private set
    var noticeIsError by mutableStateOf(false)
        private set
    var session = 0
        private set
    var onRecorded: (VoiceRecording) -> Unit = {}
    /** Direct send for `↑ Send` on the inline voice-note preview pill. */
    var onSendVoiceDirect: ((VoiceRecording) -> Unit)? = null
    /** Sends the composer draft immediately after `↑` dictation inserts words. */
    var onSendDraft: (() -> Unit)? = null
    /** Dictation: the recording's words, and putting them at the draft's caret (false: too long). */
    var transcribe: (suspend (File) -> String)? = null
    var insert: ((String) -> Boolean)? = null
    val dictates get() = transcribe != null && insert != null
    var noteBlocked by mutableStateOf<String?>(null)
    var dictating by mutableStateOf(false)
        private set
    var dictation by mutableStateOf<Dictation?>(null)
        private set
    /** Timestamp (`elapsedRealtime`) when transcription began; delays spinner by 250ms. */
    var dictationStartedAt by mutableLongStateOf(0L)
        private set
    /** Live dictation: opens a socket that streams silently in the background. */
    var listen: (((String) -> Unit) -> LiveDictation?)? = null
    var words by mutableStateOf("")
        private set
    data class Settling(val words: String, val elapsedMs: Long)
    var settling by mutableStateOf<Settling?>(null)
    var nudges by mutableStateOf(0)
        private set
    /** The inline bar shows while recording or previewing a voice note. */
    val showsBar get() = recording || preview != null
    /** Permission requester hooked up by [VoiceRecordButton] so `+ → Voice note` can ask too. */
    var requestMicPermission: ((asVoiceNote: Boolean) -> Unit)? = null
    @Volatile private var listening: LiveDictation? = null
    private var transcription: Job? = null

    fun hint(text: String) { notice = text; noticeIsError = false }
    fun error(text: String) { notice = text; noticeIsError = true }
    fun clearHint() { if (!noticeIsError) notice = null }

    fun startVoiceNote() {
        val allowed = ContextCompat.checkSelfPermission(appContext, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        if (!allowed) {
            requestMicPermission?.invoke(true)
            return
        }
        start(asVoiceNote = true)
    }

    fun start(asVoiceNote: Boolean = false, resuming: VoiceRecording? = null): Boolean {
        if (recording) return true
        if (dictation != null || finishing || disposed) return false
        VoicePlayback.stop()
        val existingPreview = preview
        if (existingPreview != null && existingPreview != resuming) {
            cleanupScope.launch { existingPreview.file.delete() }
        }
        preview = null
        val id = ++session
        val dictate = !asVoiceNote && resuming == null && dictates
        resumingFrom = resuming
        prefixDurationMs = resuming?.durationMs ?: 0L
        provisionalStartedAt = SystemClock.elapsedRealtime()
        recording = true
        dictating = dictate
        handsFree = true
        holding = false
        elapsedMs = prefixDurationMs
        lift = 0f
        live.clear()
        strataMeter.reset(VoiceStrataTheme.PRISMATIC)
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
            // Stream silently to live dictation so stopping is near-instant (no live italic text shown).
            if (dictating && started.streams) {
                listening = listen?.invoke { text -> scope.launch { if (session == id && dictating) words = text } }
            }
        }
        return true
    }

    fun resumePreview() {
        val current = preview ?: return
        start(asVoiceNote = true, resuming = current)
    }

    fun discardPreview() {
        val current = preview ?: return
        VoicePlayback.stop("voice-preview:${current.file.absolutePath}")
        preview = null
        cleanupScope.launch { current.file.delete() }
    }

    fun sendPreview() {
        val current = preview ?: return
        VoicePlayback.stop("voice-preview:${current.file.absolutePath}")
        preview = null
        val direct = onSendVoiceDirect
        if (direct != null) direct(current) else onRecorded(current)
    }

    fun keepRecordingHandsFree() { if (recording) { handsFree = true; holding = false; lift = 0f; pressedAt = null } }

    fun lock() { if (recording) { keepRecordingHandsFree(); dictating = false; stopListening() } }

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
            val level = VoiceMessages.meterLevel(active.sample())
            strataMeter.sample(level)
            if (live.sample(level, now)) bars = live.values
            lastBarAt = live.lastBarAt ?: now
            pending = live.pending
        }
        elapsedMs = (prefixDurationMs + (active?.elapsedMs ?: (now - provisionalStartedAt))).coerceAtMost(VoiceMessages.MAX_DURATION_MS)
        if (elapsedMs >= VoiceMessages.MAX_DURATION_MS) stop(asVoice = !dictating)
        else if (active?.inputLost == true) {
            stop(asVoice = !dictating)
            error("The microphone disconnected, so the recording stopped.")
        }
        return if (active != null) live.nextSampleIn(now) else VoiceMessages.LIVE_SAMPLE_MS
    }

    /**
     * Stops recording:
     * - Dictation: silently transcribes into the draft (and sends immediately when [sendAfter] is true).
     * - Voice note: enters the inline botanical preview pill (with `+ Resume`, `×`, `↑ Send`).
     */
    fun stop(asVoice: Boolean = false, sendAfter: Boolean = false) {
        if (!recording) return
        val active = activeRecording
        activeRecording = null
        val takeElapsed = active?.elapsedMs ?: (SystemClock.elapsedRealtime() - provisionalStartedAt)
        val duration = VoiceMessages.recordedDuration(takeElapsed)
        val dictated = dictating && !asVoice && dictates
        val spoken = listening
        val prior = resumingFrom
        listening = null
        resumingFrom = null
        prefixDurationMs = 0L
        session++
        if (duration == null || active == null) {
            reset()
            spoken?.close()
            if (active != null) cleanupScope.launch { active.cancelBlocking() }
            if (prior != null) preview = prior
            else hint(VoiceMessages.TOO_SHORT)
            return
        }
        val fallbackSamples = active.snapshotSamples()
        finishing = true
        reset()
        scope.launch {
            val finished = withContext(Dispatchers.IO + NonCancellable) { active.finishBlocking(duration, fallbackSamples) }
            if (disposed || !isActive) {
                spoken?.close()
                if (finished != null) cleanupScope.launch { finished.file.delete() }
                if (prior != null) cleanupScope.launch { prior.file.delete() }
                return@launch
            }
            finishing = false
            when {
                finished == null -> {
                    spoken?.close()
                    if (prior != null) preview = prior else hint(VoiceMessages.TOO_SHORT)
                }
                dictated -> transcribe(finished, spoken, sendAfter = sendAfter)
                else -> {
                    spoken?.close()
                    val combined = if (prior != null) {
                        val merged = withContext(Dispatchers.IO + NonCancellable) {
                            mergeVoiceRecordingsBlocking(appContext, prior, finished)
                        }
                        if (merged != null) {
                            cleanupScope.launch { prior.file.delete(); finished.file.delete() }
                            merged
                        } else {
                            cleanupScope.launch { finished.file.delete() }
                            prior
                        }
                    } else {
                        finished
                    }
                    if (sendAfter) {
                        val direct = onSendVoiceDirect
                        if (direct != null) direct(combined) else onRecorded(combined)
                    } else {
                        preview = combined
                    }
                }
            }
        }
    }

    fun transcribe(recording: VoiceRecording, spoken: LiveDictation? = null, sendAfter: Boolean = false) {
        val post = transcribe
        if (post == null) { spoken?.close(); settling = null; return }
        transcription?.cancel()
        dictationStartedAt = SystemClock.elapsedRealtime()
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
            dictationStartedAt = 0L
            if (failure == null) {
                val gone = recording.file
                cleanupScope.launch { gone.delete() }
                dictation = null
                if (heard && sendAfter) onSendDraft?.invoke()
            } else dictation = Dictation(recording, failure)
            if (!heard) {
                nudges++
                view.performHapticFeedback(if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS)
            }
        }.also { job -> if (spoken != null) job.invokeOnCompletion { spoken.close() } }
    }

    fun dropDictation() {
        settling = null
        dictationStartedAt = 0L
        val current = dictation ?: return
        transcription?.cancel()
        dictation = null
        val gone = current.recording.file
        cleanupScope.launch { gone.delete() }
    }

    fun keepDictationAsVoice() {
        val current = dictation ?: return
        dictation = null
        onRecorded(current.recording)
    }

    fun discard(haptic: Boolean) {
        if (preview != null) {
            discardPreview()
            if (haptic) view.performHapticFeedback(if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS)
            return
        }
        if (!recording) return
        session++
        val active = activeRecording
        activeRecording = null
        val prior = resumingFrom
        resumingFrom = null
        prefixDurationMs = 0L
        stopListening()
        reset()
        if (active != null) cleanupScope.launch { active.cancelBlocking() }
        if (prior != null) cleanupScope.launch { prior.file.delete() }
        if (haptic) view.performHapticFeedback(if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS)
    }

    fun dispose() {
        disposed = true
        discard(haptic = false)
        discardPreview()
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

@Composable internal fun rememberVoiceRecorder(
    key: Any, onRecorded: (VoiceRecording) -> Unit,
    transcribe: (suspend (File) -> String)? = null, insert: ((String) -> Boolean)? = null,
    listen: (((String) -> Unit) -> LiveDictation?)? = null,
    onSendDraft: (() -> Unit)? = null,
    onSendVoiceDirect: ((VoiceRecording) -> Unit)? = null,
): VoiceRecorderState {
    val context = LocalContext.current
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    val state = remember(key) { VoiceRecorderState(context, view, scope) }
    state.onRecorded = onRecorded
    state.transcribe = transcribe
    state.listen = listen
    state.insert = insert
    state.onSendDraft = onSendDraft
    state.onSendVoiceDirect = onSendVoiceDirect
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
 * Plain microphone tap button for inline Multi-strata dictation (voice notes live in `+ → Voice note`).
 */
@Composable internal fun VoiceRecordButton(state: VoiceRecorderState, enabled: Boolean, voiceBlocked: String?) {
    state.noteBlocked = voiceBlocked
    val blocked = if (state.dictates) voiceRecordBlocked(pendingMessage = false) else voiceBlocked
    val label = if (state.dictates) VoiceMessages.DICTATE_LABEL else "Record voice note"
    val context = LocalContext.current
    var pendingVoiceNote by remember { mutableStateOf(false) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        val asNote = pendingVoiceNote
        pendingVoiceNote = false
        if (granted) state.start(asVoiceNote = asNote) else state.error(VoiceMessages.PERMISSION_ERROR)
    }
    DisposableEffect(state, permission) {
        state.requestMicPermission = { asNote ->
            pendingVoiceNote = asNote
            permission.launch(Manifest.permission.RECORD_AUDIO)
        }
        onDispose { state.requestMicPermission = null }
    }
    val currentBlocked by rememberUpdatedState(blocked)
    val allowed = { ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED }
    val activate = {
        val reason = currentBlocked
        when {
            state.recording -> state.stop(asVoice = !state.dictating, sendAfter = false)
            reason != null -> state.hint(reason)
            state.dictation != null -> {}
            !allowed() -> {
                pendingVoiceNote = false
                permission.launch(Manifest.permission.RECORD_AUDIO)
            }
            else -> state.start(asVoiceNote = false)
        }
    }
    val usable = enabled && blocked == null && state.dictation == null
    val transcribing = state.dictation?.error == null && state.dictation != null
    // Suppress sub-250ms spinner flash when live streaming returns immediately.
    var showSpinner by remember { mutableStateOf(false) }
    LaunchedEffect(transcribing, state.dictationStartedAt) {
        if (!transcribing) {
            showSpinner = false
        } else {
            val elapsed = SystemClock.elapsedRealtime() - state.dictationStartedAt
            val wait = (250L - elapsed).coerceAtLeast(0L)
            if (wait > 0L) delay(wait)
            showSpinner = true
        }
    }
    val tint = if (usable || state.recording) TextMuted else TextMuted.copy(alpha = 0.4f)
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
            .clip(CircleShape)
            .clickable(enabled = enabled, role = Role.Button, onClickLabel = label) { activate() }
            .semantics {
                contentDescription = label
                stateDescription = blocked ?: when {
                    showSpinner -> VoiceMessages.TRANSCRIBING
                    state.recording -> "Recording"
                    else -> ""
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        if (showSpinner) CircularProgressIndicator(Modifier.size(18.dp), color = TextMuted, strokeWidth = 2.dp)
        else Icon(painterResource(R.drawable.lucide_mic), null, Modifier.size(20.dp), tint = tint)
    }
}

/** Hardware keyboard shortcuts: Enter stops to draft (or sends preview), Escape discards. */
internal fun Modifier.voiceRecordingKeys(state: VoiceRecorderState): Modifier = onPreviewKeyEvent { event ->
    if (!state.showsBar || event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
    when (event.key) {
        Key.Enter, Key.NumPadEnter -> {
            if (state.preview != null) state.sendPreview()
            else state.stop(asVoice = !state.dictating, sendAfter = false)
            true
        }
        Key.Escape -> { state.discard(haptic = false); true }
        else -> false
    }
}

private val BotanicalFill = Color(0x24638E46)
private val BotanicalBorder = Color(0x6177A659)
private val BotanicalAccent = Color(0xFF77A659)
private val BotanicalInk = Color(0xFF090A0C)

/**
 * Full-width composer voice bar (replaces the composer pill in-place):
 * - Dictation: `[×] [Prismatic Multi-strata waveform] [■ Stop] [↑ Send]`
 * - Voice note recording: botanical pill `[×] [Live Multi-strata waveform] [■ Stop] [↑ Send]`
 * - Voice note preview: botanical pill `[×] [▶/❚❚] [Scrubbable waveform] [↑ Send]`
 */
@Composable internal fun VoiceRecordingBar(state: VoiceRecorderState, modifier: Modifier = Modifier) {
    val still = reducedMotion()
    val preview = state.preview
    val isVoiceNote = preview != null || !state.dictating
    val containerBg = if (isVoiceNote) BotanicalFill else SurfaceComposer
    val containerBorder = if (isVoiceNote) BotanicalBorder else Border

    Row(
        modifier
            .height(48.dp)
            .background(containerBg, ComposerShape)
            .border(1.dp, containerBorder, ComposerShape)
            .padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (preview != null) {
            val context = LocalContext.current
            val previewId = "voice-preview:${preview.file.absolutePath}"
            val playback = VoicePlayback.status
            val playing = playback.id == previewId && playback.playing
            val position by playbackPosition(previewId)
            val progress = if (preview.durationMs > 0L && playback.id == previewId) {
                (position.toFloat() / preview.durationMs.toFloat()).coerceIn(0f, 1f)
            } else 0f
            val levels = remember(preview.waveform) { VoiceMessages.decodeWaveform(preview.waveform) }

            Box(
                Modifier.size(32.dp).clip(CircleShape)
                    .clickable(role = Role.Button, onClickLabel = "Discard voice note") { state.discardPreview() },
                contentAlignment = Alignment.Center,
            ) {
                Icon(painterResource(R.drawable.lucide_x), "Discard voice note", Modifier.size(16.dp), tint = TextMuted)
            }

            Box(
                Modifier.size(30.dp).clip(CircleShape).background(BotanicalAccent)
                    .clickable(role = Role.Button, onClickLabel = if (playing) "Pause preview" else "Play preview") {
                        VoicePlayback.toggle(context, previewId, { preview.file.toURI().toString() }) {}
                    },
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    painterResource(if (playing) R.drawable.media_pause else R.drawable.media_play),
                    null, Modifier.size(15.dp), tint = BotanicalInk,
                )
            }

            Box(
                Modifier.weight(1f).height(26.dp)
                    .pointerInput(preview) {
                        detectTapGestures { offset ->
                            val frac = (offset.x / size.width.coerceAtLeast(1)).coerceIn(0f, 1f)
                            val targetMs = (frac * preview.durationMs).toLong()
                            VoicePlayback.seek(context, previewId, { preview.file.toURI().toString() }, targetMs) {}
                        }
                    }
                    .waveform(levels, { progress }, BotanicalAccent.copy(alpha = 0.32f), seed = state.strataMeter.seed),
            )

            Box(
                Modifier.size(34.dp).clip(CircleShape).background(Action)
                    .clickable(role = Role.Button, onClickLabel = "Send voice note") { state.sendPreview() },
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    painterResource(R.drawable.lucide_arrow_down), "Send voice note",
                    Modifier.size(16.dp).graphicsLayer { rotationZ = 180f }, tint = OnAction,
                )
            }
        } else if (state.dictating) {
            Box(
                Modifier.size(32.dp).clip(CircleShape)
                    .clickable(role = Role.Button, onClickLabel = "Cancel dictation") { state.discard(haptic = true) },
                contentAlignment = Alignment.Center,
            ) {
                Icon(painterResource(R.drawable.lucide_x), "Cancel dictation", Modifier.size(16.dp), tint = TextMuted)
            }

            LiveStrataWave(state, still, Modifier.weight(1f).height(28.dp))

            Box(
                Modifier.size(34.dp).clip(CircleShape).background(SurfaceRaised).border(1.dp, Border, CircleShape)
                    .clickable(role = Role.Button, onClickLabel = "Stop and insert into draft") {
                        state.stop(asVoice = false, sendAfter = false)
                    },
                contentAlignment = Alignment.Center,
            ) {
                Box(Modifier.size(10.dp).background(Text, RoundedCornerShape(2.dp)))
            }

            Box(
                Modifier.size(34.dp).clip(CircleShape).background(Action)
                    .clickable(role = Role.Button, onClickLabel = "Finish and send") {
                        state.stop(asVoice = false, sendAfter = true)
                    },
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    painterResource(R.drawable.lucide_arrow_down), "Finish and send",
                    Modifier.size(16.dp).graphicsLayer { rotationZ = 180f }, tint = OnAction,
                )
            }
        } else {
            Box(
                Modifier.size(32.dp).clip(CircleShape)
                    .clickable(role = Role.Button, onClickLabel = "Discard voice note") { state.discard(haptic = true) },
                contentAlignment = Alignment.Center,
            ) {
                Icon(painterResource(R.drawable.lucide_x), "Discard voice note", Modifier.size(16.dp), tint = TextMuted)
            }

            LiveStrataWave(state, still, Modifier.weight(1f).height(28.dp))

            Box(
                Modifier.size(34.dp).clip(CircleShape).background(SurfaceRaised).border(1.dp, Border, CircleShape)
                    .clickable(role = Role.Button, onClickLabel = "Stop and preview voice note") {
                        state.stop(asVoice = true, sendAfter = false)
                    },
                contentAlignment = Alignment.Center,
            ) {
                Box(Modifier.size(10.dp).background(Text, RoundedCornerShape(2.dp)))
            }

            Box(
                Modifier.size(34.dp).clip(CircleShape).background(Action)
                    .clickable(role = Role.Button, onClickLabel = "Send voice note") {
                        state.stop(asVoice = true, sendAfter = true)
                    },
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    painterResource(R.drawable.lucide_arrow_down), "Send voice note",
                    Modifier.size(16.dp).graphicsLayer { rotationZ = 180f }, tint = OnAction,
                )
            }
        }
    }
}

/** 60+ fps Multi-strata Signal Drift canvas driven by [withFrameMillis]. */
@Composable private fun LiveStrataWave(state: VoiceRecorderState, still: Boolean, modifier: Modifier) {
    var frameMs by remember { mutableLongStateOf(0L) }
    val paused = LocalSpaceGlowPaused.current
    val lifecycleOwner = LocalLifecycleOwner.current
    LaunchedEffect(still, paused, state.recording, lifecycleOwner) {
        if (!still && !paused && state.recording) {
            lifecycleOwner.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
                var lastMs = 0L
                while (isActive) withFrameMillis { now ->
                    if (now - lastMs >= 33L) {
                        lastMs = now
                        frameMs = now
                    }
                }
            }
        }
    }
    Spacer(modifier.fillMaxHeight().drawBehind {
        if (frameMs < 0L) return@drawBehind
        val frac = if (still || state.lastBarAt == 0L) 0.0
        else ((SystemClock.elapsedRealtime() - state.lastBarAt).toDouble() / VoiceMessages.LIVE_BAR_MS).coerceIn(0.0, 1.0)
        val phase = if (still) 0.0 else frameMs.toDouble() * 0.0024
        drawStrataWave(state.strataMeter, frac, phase)
    })
}

@kotlin.OptIn(ExperimentalLayoutApi::class)
@Composable internal fun VoiceRecordingNotice(state: VoiceRecorderState) {
    val sendOnStop = VoicePreferences.sendOnStop(LocalContext.current)
    state.dictation?.takeIf { it.error != null }?.let { dictation ->
        val border = androidx.compose.foundation.BorderStroke(1.dp, Border)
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
    val text = if (state.recording) null else state.notice
    if (text != null) Text(
        text, Modifier.fillMaxWidth().padding(bottom = 6.dp).semantics { liveRegion = LiveRegionMode.Polite },
        color = if (state.noticeIsError) ErrorText else TextMuted, fontSize = 12.sp,
    )
}
