package chat.caper.android

import android.app.Activity
import android.media.projection.MediaProjectionManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.VisibleForTesting
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import chat.caper.android.model.Account
import chat.caper.android.ui.*
import chat.caper.android.voice.ScreenVideo
import chat.caper.android.voice.VoiceCallService
import chat.caper.android.voice.VoiceState
import chat.caper.android.voice.sharers
import kotlinx.coroutines.delay
import org.webrtc.RendererCommon
import org.webrtc.SurfaceViewRenderer
import org.webrtc.VideoTrack

/**
 * Whether this build offers Share your screen. Off until the Play Console's Foreground Service
 * declaration lists media projection: Google Play refuses a release whose manifest asks for
 * `FOREGROUND_SERVICE_MEDIA_PROJECTION` without it. To turn sharing on, file that declaration, add
 * the permission and the service's `mediaProjection` type back to the manifest, and set this true.
 * Watching other people's shares works either way.
 */
@VisibleForTesting internal var screenSharingOffered = false

/** Asks Android which screen to share, then shares it in your call. */
@Composable internal fun rememberScreenShareStarter(): () -> Unit {
    val context = LocalContext.current
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        val data = result.data
        // Closing the prompt is not an error.
        if (result.resultCode == Activity.RESULT_OK && data != null) VoiceCallService.startScreenShare(data)
    }
    return { launcher.launch(context.getSystemService(MediaProjectionManager::class.java).createScreenCaptureIntent()) }
}

/** Share toggle's label: what it does, or why it can't (web's tooltip). */
internal fun screenShareToggleLabel(sharing: Boolean, full: Boolean, maxShares: Int) = when {
    sharing -> "Stop sharing"
    full -> if (maxShares == 1) "Someone is already sharing" else "$maxShares people are already sharing"
    else -> "Share your screen"
}

/** The screen badge on a call face: this person is sharing. */
@Composable internal fun ScreenShareBadge(modifier: Modifier = Modifier, size: Dp = 17.dp, ring: Color) {
    Box(
        modifier.size(size).border(2.dp, ring, CircleShape).padding(2.dp).clip(CircleShape).background(SurfaceRaised),
        contentAlignment = Alignment.Center,
    ) { Icon(painterResource(R.drawable.lucide_screen_share), null, Modifier.size(size * 10 / 17), tint = VoiceSessionGreen) }
}

/**
 * Above the call's own channel: why your share ended or runs without sound, then a card per share
 * (Watch, or Stop sharing for yours) or its viewer while you watch it. Leaving this view stops
 * watching, so unwatched shares cost no bandwidth.
 */
@Composable internal fun ScreenShares(voice: VoiceState, account: Account?, modifier: Modifier = Modifier) {
    DisposableEffect(Unit) {
        onDispose { VoiceCallService.state.value.watching.forEach(VoiceCallService::unwatchScreen) }
    }
    var hideOwnPreview by remember { mutableStateOf(false) }
    Column(modifier.fillMaxWidth().padding(start = 18.dp, end = 18.dp, top = 12.dp).semantics { contentDescription = "Screen shares" },
        verticalArrangement = Arrangement.spacedBy(10.dp)) {
        voice.screenShareNotice?.let { Text(it, color = TextMuted, fontSize = 12.sp) }
        voice.sharers().forEach { person ->
            key(person.id) {
                val self = person.id == voice.selfId
                val name = if (self) account?.displayName ?: person.name else person.name
                val ownTrack = remember(self, voice.screenVideoRevision, voice.screenShare) {
                    if (self) VoiceCallService.ownScreenVideo() else null
                }
                if (self && ownTrack != null && !hideOwnPreview) {
                    ScreenView(
                        name = "Your screen",
                        participantId = person.id,
                        revision = voice.screenVideoRevision,
                        self = true,
                        overrideTrack = ownTrack,
                        onHidePreview = { hideOwnPreview = true },
                        close = { VoiceCallService.stopScreenShare() },
                    )
                } else if (!self && person.id in voice.watching) {
                    ScreenView(name, person.id, voice.screenVideoRevision) { VoiceCallService.unwatchScreen(person.id) }
                } else {
                    WatchCard(
                        name = name,
                        self = self,
                        onShowPreview = if (self && ownTrack != null) ({ hideOwnPreview = false }) else null,
                    ) { if (self) VoiceCallService.stopScreenShare() else VoiceCallService.watchScreen(person.id) }
                }
            }
        }
    }
}

@Composable private fun WatchCard(name: String, self: Boolean, onShowPreview: (() -> Unit)? = null, action: () -> Unit) {
    Row(
        Modifier.entrance(MOTION_BASE, dy = 6.dp).fillMaxWidth().clip(CardShape).background(SurfaceRaised)
            .border(1.dp, Border, CardShape).padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(Modifier.size(30.dp).background(VoiceSessionGreen.copy(alpha = 0.14f), ControlShape), contentAlignment = Alignment.Center) {
            Icon(painterResource(R.drawable.lucide_screen_share), null, Modifier.size(16.dp), tint = VoiceSessionGreen)
        }
        Text(buildAnnotatedString {
            withStyle(SpanStyle(color = Text, fontWeight = FontWeight.Bold)) { append(if (self) "You" else name) }
            append(if (self) " are sharing your screen" else " is sharing their screen")
        }, Modifier.weight(1f), color = TextMuted, fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
        if (onShowPreview != null) {
            OutlinedButton(onShowPreview, Modifier.heightIn(min = 40.dp), shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border),
                colors = neutralOutlinedButtonColors(), contentPadding = PaddingValues(horizontal = 12.dp)) { Text("Show preview", fontSize = 13.sp) }
        }
        if (self) OutlinedButton(action, Modifier.heightIn(min = 40.dp), shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border),
            colors = neutralOutlinedButtonColors(), contentPadding = PaddingValues(horizontal = 14.dp)) { Text("Stop sharing", fontSize = 13.sp) }
        else Button(action, Modifier.heightIn(min = 40.dp).semantics { contentDescription = "Watch $name’s screen" }, shape = MaterialTheme.shapes.small,
            colors = primaryButtonColors(), contentPadding = PaddingValues(horizontal = 14.dp)) { Text("Watch", fontSize = 13.sp, fontWeight = FontWeight.SemiBold) }
    }
}

/** Someone's shared screen (or your own local preview), muted: its sound plays with the call's audio. */
@Composable private fun ScreenView(
    name: String,
    participantId: String,
    revision: Int,
    self: Boolean = false,
    overrideTrack: VideoTrack? = null,
    onHidePreview: (() -> Unit)? = null,
    close: () -> Unit,
) {
    val track = overrideTrack ?: remember(participantId, revision) { VoiceCallService.screenVideo(participantId) }
    var full by remember { mutableStateOf(false) }
    val stageBg = Color(0xFF090A0C)
    Box(Modifier.entrance(MOTION_BASE, dy = 6.dp).fillMaxWidth().aspectRatio(16f / 9f).clip(CardShape).background(stageBg)
        .border(1.dp, Border, CardShape).semantics { contentDescription = if (self) "Your shared screen preview" else "$name’s screen" }) {
        // One surface at a time: full screen takes the video while it is open.
        if (track != null && !full) ScreenSurface(track, Modifier.fillMaxSize())
        if (track == null) Text(
            if (self) "Starting your screen preview…" else "Connecting to $name’s screen…",
            Modifier.align(Alignment.Center).padding(16.dp),
            color = TextMuted,
            fontSize = 13.sp,
            textAlign = TextAlign.Center,
        )
        ScreenCaption(name, self = self, full = false, onHidePreview = onHidePreview, toggleFull = { full = true }, close = close, Modifier.align(Alignment.BottomCenter).padding(10.dp))
    }
    if (full) Dialog({ full = false }, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        var showHud by remember { mutableStateOf(true) }
        Box(
            Modifier.fillMaxSize().background(stageBg)
                .clickable(remember { MutableInteractionSource() }, indication = null) { showHud = !showHud }
                .semantics { paneTitle = if (self) "Your screen preview" else "$name’s screen" },
        ) {
            if (track != null) ScreenSurface(track, Modifier.fillMaxSize())
            if (showHud) {
                ScreenCaption(
                    name,
                    self = self,
                    full = true,
                    onHidePreview = null,
                    toggleFull = { full = false },
                    close = { full = false; close() },
                    Modifier.align(Alignment.BottomCenter).windowInsetsPadding(WindowInsets.safeDrawing).padding(14.dp),
                )
            }
        }
    }
}

@Composable private fun ScreenCaption(
    name: String,
    self: Boolean,
    full: Boolean,
    onHidePreview: (() -> Unit)?,
    toggleFull: () -> Unit,
    close: () -> Unit,
    modifier: Modifier,
) {
    val dockShape = RoundedCornerShape(13.dp)
    Row(
        modifier
            .widthIn(max = 460.dp)
            .clip(dockShape)
            .background(Color(0xE0121317))
            .border(1.dp, Color.White.copy(alpha = 0.12f), dockShape)
            .padding(start = 12.dp, end = 4.dp, top = 2.dp, bottom = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Box(Modifier.size(7.dp).clip(CircleShape).background(VoiceSessionGreen))
        Text(name, Modifier.weight(1f, fill = false).padding(start = 4.dp, end = 4.dp), color = Color(0xFFF4F4F6), fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (self && onHidePreview != null) {
            TextButton(onHidePreview) { Text("Hide", color = Color(0xFFF4F4F6), fontSize = 12.sp) }
        }
        val fullLabel = if (full) "Exit full screen" else "Full screen"
        LabelTooltip(fullLabel) {
            IconButton(toggleFull, Modifier.size(40.dp)) {
                Icon(painterResource(if (full) R.drawable.lucide_minimize else R.drawable.lucide_maximize),
                    if (full) "Exit full screen" else if (self) "Show your screen preview full screen" else "Show $name’s screen full screen", Modifier.size(18.dp), tint = Color(0xFFF4F4F6))
            }
        }
        LabelTooltip(if (self) "Stop sharing" else "Stop watching") {
            IconButton(close, Modifier.size(40.dp)) {
                Icon(painterResource(R.drawable.lucide_x), if (self) "Stop sharing" else "Stop watching $name’s screen", Modifier.size(18.dp), tint = Color(0xFFF4F4F6))
            }
        }
    }
}

/** A WebRTC video surface showing [track] whole, in the shared EGL context. */
@Composable private fun ScreenSurface(track: VideoTrack, modifier: Modifier) {
    var renderer by remember { mutableStateOf<SurfaceViewRenderer?>(null) }
    var heldEgl by remember { mutableStateOf(false) }
    val latestTrack by rememberUpdatedState(track)
    AndroidView(
        factory = { context ->
            SurfaceViewRenderer(context).apply {
                val egl = ScreenVideo.acquire()
                if (egl != null) {
                    try {
                        init(egl.eglBaseContext, null)
                        heldEgl = true
                    } catch (error: Throwable) {
                        ScreenVideo.release()
                        throw error
                    }
                }
                setScalingType(RendererCommon.ScalingType.SCALE_ASPECT_FIT)
                setEnableHardwareScaler(true)
                renderer = this
            }
        },
        modifier,
        onRelease = { view ->
            runCatching { latestTrack.removeSink(view) }
            view.release()
            if (heldEgl) {
                heldEgl = false
                ScreenVideo.release()
            }
        },
    )
    DisposableEffect(track, renderer) {
        val sink = renderer ?: return@DisposableEffect onDispose {}
        // The call can end (and dispose the track) before this view goes.
        runCatching { track.addSink(sink) }
        onDispose { runCatching { track.removeSink(sink) } }
    }
}

/** "Still sharing?": answer within the time left, or the share stops. */
@Composable internal fun ShareCheckDialog(deadline: Long) {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(deadline, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                now = System.currentTimeMillis()
                if (now >= deadline) break
                delay(1_000)
            }
        }
    }
    val seconds = ((deadline - now + 999) / 1_000).coerceAtLeast(0)
    Dialog({}, DialogProperties(dismissOnBackPress = false, dismissOnClickOutside = false)) {
        Surface(Modifier.widthIn(max = 380.dp).semantics { paneTitle = "Still sharing your screen?" }, color = SurfaceRaised, shape = CardShape, border = BorderStroke(1.dp, Border)) {
            Column(Modifier.padding(horizontal = 16.dp, vertical = 14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text("Still sharing your screen?", Modifier.semantics { heading() }, color = Text, fontSize = 15.sp, fontWeight = FontWeight.Bold)
                Text("Your share stops in $seconds ${if (seconds == 1L) "second" else "seconds"} unless you keep it going.", color = TextMuted, fontSize = 13.sp)
                Row(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
                    OutlinedButton(VoiceCallService::stopScreenShare, shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border),
                        colors = neutralOutlinedButtonColors()) { Text("Stop sharing") }
                    Button(VoiceCallService::confirmScreenShare, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) { Text("Keep sharing") }
                }
            }
        }
    }
}
