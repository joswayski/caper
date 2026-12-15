package chat.caper.android

import android.Manifest
import android.content.pm.PackageManager
import android.media.AudioDeviceInfo
import android.os.Build
import androidx.core.content.ContextCompat
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalView
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import chat.caper.android.model.AppUiState
import chat.caper.android.ui.*
import chat.caper.android.voice.MicComparison
import chat.caper.android.voice.MicComparisonBinding
import chat.caper.android.voice.PrejoinMicTest
import chat.caper.android.voice.SpeakerTest
import chat.caper.android.voice.VoiceCallService
import chat.caper.android.voice.VoiceDiagnostics
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.text.AnnotatedString
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import chat.caper.android.voice.VoiceState
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

internal enum class AudioPanel { Test, Connection, Diagnostics }

/**
 * Settings → Voice & audio: unified devices, volumes, speaker test, microphone studio,
 * voice-message send-on-stop toggle, and in-call connection details & diagnostics.
 */
@Composable internal fun VoiceAudioSettings(state: AppUiState, voice: VoiceState, open: (AudioPanel) -> Unit) {
    VoiceAudioStudioContent(voice)
    HorizontalDivider(color = Border)
    VoiceSendOnStopSetting()
    val sampled by VoiceCallService.diagnostics.collectAsStateWithLifecycle()
    if (voice.phase == VoiceState.Phase.CONNECTED && sampled.diagnostics != null) MenuButton("Connection details") { open(AudioPanel.Connection) }
    if (state.account?.debugEnabled == true && voice.phase == VoiceState.Phase.CONNECTED && sampled.processing.size == 5)
        MenuButton("Audio diagnostics") { open(AudioPanel.Diagnostics) }
}

/** Settings → About: the installed version (a tap copies it), What’s new, and a hidden Caper Clicker Easter egg. */
@Composable internal fun AboutSettings(
    openWhatsNew: () -> Unit,
    onReportSquishes: (Int, Int) -> Unit,
) {
    val context = LocalContext.current
    var unlocked by remember { mutableStateOf(CaperClickerEngine.isEasterEggUnlocked(context)) }
    var taps by remember { mutableIntStateOf(0) }
    var showClicker by remember { mutableStateOf(false) }

    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f)) { InstalledVersionControl() }
        if (taps > 0 && !unlocked) {
            Text(
                if (taps == 1) "psst…" else "one more…",
                fontSize = 11.sp,
                color = chat.caper.android.ui.TerracottaBright,
                modifier = Modifier.padding(end = 6.dp),
            )
        }
        Box(
            Modifier
                .size(32.dp)
                .clip(MaterialTheme.shapes.small)
                .clickable(
                    role = Role.Button,
                    onClickLabel = if (unlocked) "Open Caper Clicker" else "Suspicious caper",
                ) {
                    if (unlocked) {
                        showClicker = true
                    } else {
                        taps++
                        if (taps >= 3) {
                            taps = 0
                            unlocked = true
                            CaperClickerEngine.setEasterEggUnlocked(context, true)
                            showClicker = true
                        }
                    }
                },
            contentAlignment = Alignment.Center,
        ) {
            Text(
                "●",
                fontSize = 11.sp,
                color = chat.caper.android.ui.CaperGreen.copy(alpha = if (unlocked) 0.72f else 0.34f),
            )
        }
    }
    MenuButton("What’s new", action = openWhatsNew)
    if (showClicker) {
        CaperClickerDialog(onReportSquishes = onReportSquishes, onDismiss = { showClicker = false })
    }
}

/**
 * The account bar's mute (or deafen, when not [input]) and its options chevron as one joined control, web's split
 * control: flush, the outer corners item-rounded and the seam square. The part under the pointer or finger takes the
 * hover fill and its sibling a lighter one; muted or deafened, both keep the red wash and hover deepens it. Each part
 * keeps its own tooltip, name and keyboard focus ring.
 */
@Composable internal fun AudioSplitControl(input: Boolean, voice: VoiceState) {
    val context = LocalContext.current
    val view = LocalView.current
    val on = if (input) voice.muted else voice.deafened
    val device = remember { MutableInteractionSource() }
    val options = remember { MutableInteractionSource() }
    Row {
        LabelTooltip(when { input && on -> "Unmute"; input -> "Mute"; on -> "Undeafen"; else -> "Deafen" }) {
            Box(
                Modifier.size(40.dp).splitPart(device, options, on, start = true)
                    .semantics { if (voice.monitoring) stateDescription = if (input) "Stop mic test to change mute" else "Stop mic test to change deafen" }
                    .clickable(device, null, enabled = !voice.monitoring, role = Role.Button) {
                        Haptics.toggle(view, on = !on)
                        if (input) VoiceCallService.toggleMute(context) else VoiceCallService.toggleDeafen(context)
                    },
                contentAlignment = Alignment.Center,
            ) {
                val icon = when { input && on -> R.drawable.lucide_mic_off; input -> R.drawable.lucide_mic; on -> R.drawable.lucide_volume_x; else -> R.drawable.lucide_headphones }
                val label = when { input && on -> "Unmute microphone"; input -> "Mute microphone"; on -> "Undeafen audio"; else -> "Deafen audio" }
                val tint = (if (on) VoiceOff else TextMuted).copy(alpha = if (voice.monitoring) 0.38f else 1f)
                Icon(painterResource(icon), label, Modifier.size(18.dp).iconMotion(if (input) IconMotion.Mic else IconMotion.Headphones, device, toggled = on), tint = tint)
            }
        }
        AudioOptionsMenu(input, voice, options, device, on)
    }
}

/**
 * One part of a split control: [own]'s hover (8% white) or press (12%) fills it, [sibling]'s lights it at 4%,
 * fading over the short motion token; [washed] (muted, deafened) keeps the red wash under it. A keyboard focus
 * ring wraps this part only.
 */
@Composable private fun Modifier.splitPart(own: InteractionSource, sibling: InteractionSource, washed: Boolean, start: Boolean): Modifier {
    val hovered by own.collectIsHoveredAsState()
    val pressed by own.collectIsPressedAsState()
    val focused by own.collectIsFocusedAsState()
    val siblingHovered by sibling.collectIsHoveredAsState()
    val siblingPressed by sibling.collectIsPressedAsState()
    val lift = when { pressed -> 0.12f; hovered -> 0.08f; siblingPressed || siblingHovered -> 0.04f; else -> 0f }
    val fill by animateColorAsState(
        if (washed) VoiceOff.copy(alpha = 0.16f + lift) else Text.copy(alpha = lift),
        tween(MOTION_FAST, easing = EaseOut), label = "split part",
    )
    val shape = if (start) RoundedCornerShape(topStart = RadiusItem, bottomStart = RadiusItem)
        else RoundedCornerShape(topEnd = RadiusItem, bottomEnd = RadiusItem)
    return clip(shape).background(fill).then(if (focused) Modifier.border(2.dp, TerracottaBright, shape) else Modifier)
}

/** Web's Input Options / Output Options menus beside mute and deafen: the chevron half of [AudioSplitControl]. */
@Composable internal fun AudioOptionsMenu(
    input: Boolean,
    voice: VoiceState,
    interactions: MutableInteractionSource = remember { MutableInteractionSource() },
    sibling: InteractionSource = remember { MutableInteractionSource() },
    washed: Boolean = false,
) {
    val context = LocalContext.current
    val preferences = remember(context) { context.getSharedPreferences("audio", android.content.Context.MODE_PRIVATE) }
    var open by remember { mutableStateOf(false) }
    Box {
        LabelTooltip(if (input) "Input options" else "Output options") {
            Box(
                Modifier.size(width = 32.dp, height = 40.dp).splitPart(interactions, sibling, washed, start = false)
                    .clickable(interactions, null, role = Role.Button) { open = true },
                contentAlignment = Alignment.Center,
            ) {
                Icon(painterResource(R.drawable.lucide_chevron_down), if (input) "Input Options" else "Output Options",
                    Modifier.size(12.dp).iconMotion(IconMotion.Chevron, interactions), tint = TextMuted)
            }
        }
        DropdownMenu(open, { open = false }, Modifier.width(280.dp), containerColor = SurfaceRaised, shape = PopoverShape, border = BorderStroke(1.dp, Border)) {
            Column(Modifier.padding(horizontal = 14.dp, vertical = 6.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                AudioDeviceSelector(input, voice)
                if (input) {
                    var gain by remember { mutableIntStateOf(preferences.getInt("inputGain", 100)) }
                    VolumeRow("Input volume", gain)
                    DefaultSlider(gain.toFloat(), { gain = it.toInt(); VoiceCallService.setInputGain(context, gain, persist = false) },
                        Modifier.semantics { contentDescription = "Input volume" }, valueRange = 0f..200f, defaultValue = 100f,
                        onValueChangeFinished = { VoiceCallService.setInputGain(context, gain, persist = true) })
                } else {
                    var volume by remember { mutableIntStateOf(preferences.getInt("outputVolume", 100)) }
                    VolumeRow("Output volume", volume)
                    DefaultSlider(volume.toFloat(), { volume = it.toInt(); VoiceCallService.setOutputVolume(context, volume, persist = false) },
                        Modifier.semantics { contentDescription = "Output volume" }, valueRange = 0f..200f, defaultValue = 100f,
                        onValueChangeFinished = { VoiceCallService.setOutputVolume(context, volume, persist = true) })
                }
            }
        }
    }
}

/**
 * Your own Input volume and Output volume (0–200%), as in the mute/deafen menus: Settings → Voice & audio and your
 * row in your call's people list. They apply to the call at once and persist for the next one.
 */
@Composable internal fun OwnVolumeSliders(voice: VoiceState) {
    val context = LocalContext.current
    val preferences = remember(context) { context.getSharedPreferences("audio", android.content.Context.MODE_PRIVATE) }
    var gain by remember { mutableIntStateOf(preferences.getInt("inputGain", 100)) }
    var volume by remember { mutableIntStateOf(preferences.getInt("outputVolume", 100)) }
    // Follow changes made elsewhere (the Audio test over Settings) while these stay on screen.
    var seenGain by remember { mutableIntStateOf(voice.inputGain) }
    var seenVolume by remember { mutableIntStateOf(voice.outputVolume) }
    LaunchedEffect(voice.inputGain) { if (voice.inputGain != seenGain) { seenGain = voice.inputGain; gain = voice.inputGain } }
    LaunchedEffect(voice.outputVolume) { if (voice.outputVolume != seenVolume) { seenVolume = voice.outputVolume; volume = voice.outputVolume } }
    Column {
        OwnVolumeRow("Input volume", gain)
        DefaultSlider(gain.toFloat(), { gain = it.toInt(); VoiceCallService.setInputGain(context, gain, persist = false) },
            Modifier.semantics { contentDescription = "Input volume" }, valueRange = 0f..200f, defaultValue = 100f,
            onValueChangeFinished = { VoiceCallService.setInputGain(context, gain, persist = true) })
    }
    Column {
        OwnVolumeRow("Output volume", volume)
        DefaultSlider(volume.toFloat(), { volume = it.toInt(); VoiceCallService.setOutputVolume(context, volume, persist = false) },
            Modifier.semantics { contentDescription = "Output volume" }, valueRange = 0f..200f, defaultValue = 100f,
            onValueChangeFinished = { VoiceCallService.setOutputVolume(context, volume, persist = true) })
    }
}

/** Like the people list's User volume: the label stays primary on surfaces that tint content muted. */
@Composable private fun OwnVolumeRow(label: String, value: Int) = Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
    Text(label, fontSize = 12.sp, fontWeight = FontWeight.Bold, color = Text); Text("$value%", fontSize = 11.sp, color = TextMuted, style = TabularNumbers)
}

/** Android exposes one communication route, not independently selectable microphones. */
@Composable internal fun AudioDeviceSelector(input: Boolean, voice: VoiceState, select: ((Int) -> Unit)? = null) {
    val context = LocalContext.current
    var picking by remember { mutableStateOf(false) }
    val selected = voice.routes.firstOrNull { it.id == voice.selectedRouteId }
    val label = if (input) "Microphone" else "Audio output"
    val summary = selected?.name ?: "System default"
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(MaterialTheme.shapes.small)
        .clickable(role = Role.Button, onClickLabel = "Choose audio device") { picking = true }
        .padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Icon(painterResource(audioRouteIcon(selected?.type ?: 0, input)), null, Modifier.size(20.dp), tint = TextMuted)
        Column(Modifier.weight(1f)) {
            Text(label, fontSize = 11.sp, color = TextMuted)
            Text(summary, maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 13.sp)
        }
        Icon(painterResource(R.drawable.lucide_chevron_down), null, Modifier.size(14.dp), tint = TextMuted)
    }
    if (input) Text("Uses the same device as audio output.", color = TextMuted, fontSize = 11.sp)
    if (picking) CaperDialog("Audio device", { picking = false }) {
        Text("Calls use one device for your microphone and speaker, so changing it changes both. Outside a call, audio tests may use the system default.", color = TextMuted, fontSize = 12.sp)
        if (Build.VERSION.SDK_INT < 31) Text("Choose audio devices in system settings on this Android version.", color = TextMuted, fontSize = 12.sp)
        else if (voice.routes.isEmpty()) Text("No audio devices to choose from. Join voice to choose one, or use system settings.", color = TextMuted, fontSize = 12.sp)
        else Column(Modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            voice.routes.forEach { route ->
                val active = route.id == voice.selectedRouteId
                Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(MaterialTheme.shapes.small)
                    .selectable(active, role = Role.RadioButton) {
                        if (select != null) select(route.id) else VoiceCallService.selectRoute(context, route.id)
                        picking = false
                    }.padding(horizontal = 12.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Icon(painterResource(audioRouteIcon(route.type)), null, Modifier.size(20.dp), tint = TextMuted)
                    Text(route.name, Modifier.weight(1f), fontSize = 13.sp)
                    RadioButton(active, onClick = null)
                }
            }
        }
    }
}

internal fun audioRouteIcon(type: Int, input: Boolean = false): Int = when (type) {
    AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_BLUETOOTH_A2DP,
    AudioDeviceInfo.TYPE_BLE_HEADSET, AudioDeviceInfo.TYPE_BLE_SPEAKER -> R.drawable.audio_bluetooth
    AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_USB_HEADSET -> R.drawable.audio_headset
    AudioDeviceInfo.TYPE_WIRED_HEADPHONES -> R.drawable.lucide_headphones
    AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, AudioDeviceInfo.TYPE_BUILTIN_SPEAKER_SAFE -> R.drawable.lucide_volume_2
    AudioDeviceInfo.TYPE_BUILTIN_EARPIECE -> R.drawable.audio_earpiece
    AudioDeviceInfo.TYPE_BUILTIN_MIC -> R.drawable.lucide_mic
    else -> if (input) R.drawable.lucide_mic else R.drawable.lucide_audio_lines
}

/**
 * The installed version, as caper_client::updates::InstalledVersion on desktop: a tap copies one
 * line for bug reports ("Caper 2026.11.19.3 for Android (5c00469)") and the label reads "Copied" for 2 s
 * in a polite live region. A development build's is plain text.
 */
@Composable private fun InstalledVersionControl() {
    val revision = BuildConfig.SOURCE_REVISION
    if (!chat.caper.android.data.isReleaseRevision(revision)) {
        Text("Development build", fontSize = 13.sp)
        return
    }
    val version = BuildConfig.VERSION_NAME
    val clipboard = LocalClipboardManager.current
    var copies by remember { mutableIntStateOf(0) }
    var copied by remember { mutableStateOf(false) }
    LaunchedEffect(copies) { if (copies > 0) { delay(2_000); copied = false } }
    OutlinedButton(
        {
            copied = runCatching { clipboard.setText(AnnotatedString("Caper $version for Android (${revision.take(7)})")) }.isSuccess
            copies++
        },
        Modifier.fillMaxWidth().semantics {
            contentDescription = if (copied) "Copied" else "Version $version, copy"
            liveRegion = LiveRegionMode.Polite
        },
        shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border),
    ) {
        Text(if (copied) "Copied" else "Version $version", Modifier.fillMaxWidth(), color = Text)
    }
}

@Composable private fun MenuButton(label: String, enabled: Boolean = true, action: () -> Unit) =
    OutlinedButton(action, Modifier.fillMaxWidth(), enabled = enabled, shape = MaterialTheme.shapes.small, border = BorderStroke(1.dp, Border)) {
        Text(label, Modifier.fillMaxWidth(), color = if (enabled) Text else TextMuted)
    }

@Composable private fun VolumeRow(label: String, value: Int) = Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
    Text(label, fontWeight = FontWeight.Bold, fontSize = 12.sp); Text("$value%", color = TextMuted, fontSize = 11.sp, style = TabularNumbers)
}

private const val MAX_RECORDING_SECONDS = 30

private fun formatAudioClock(seconds: Float): String {
    val whole = kotlin.math.max(0, kotlin.math.round(seconds).toInt())
    return "%d:%02d".format(whole / 60, whole % 60)
}

@Composable private fun AudioTestElapsedBadge(elapsed: Float) {
    Box(Modifier.size(7.dp).clip(CircleShape).background(TerracottaBright))
    Spacer(Modifier.width(5.dp))
    Text("%.1fs".format(elapsed), color = TextMuted, fontSize = 11.sp, style = TabularNumbers)
}

/** Standalone dialog wrapper when opened from an active call. */
@Composable internal fun AudioTestDialog(voice: VoiceState, close: () -> Unit) {
    CaperDialog("Voice & audio", close) {
        VoiceAudioStudioContent(voice)
    }
}

/**
 * Unified Voice & audio studio: device routing, input/output volumes, speaker test,
 * voice enhancement, and a single Multi-strata waveform shared between live recording
 * and Natural/Enhanced scrubbable playback.
 */
@Composable internal fun VoiceAudioStudioContent(voice: VoiceState) {
    val context = LocalContext.current
    val preferences = remember(context) { context.getSharedPreferences("audio", android.content.Context.MODE_PRIVATE) }
    var inputGain by remember { mutableIntStateOf(preferences.getInt("inputGain", 100)) }
    var strength by remember { mutableIntStateOf(preferences.getInt("strength", 25)) }
    var outputVolume by remember { mutableIntStateOf(preferences.getInt("outputVolume", 100)) }
    val currentOutputVolume by rememberUpdatedState(outputVolume)
    var seenGain by remember { mutableIntStateOf(voice.inputGain) }
    var seenVolume by remember { mutableIntStateOf(voice.outputVolume) }
    LaunchedEffect(voice.inputGain) { if (voice.inputGain != seenGain) { seenGain = voice.inputGain; inputGain = voice.inputGain } }
    LaunchedEffect(voice.outputVolume) { if (voice.outputVolume != seenVolume) { seenVolume = voice.outputVolume; outputVolume = voice.outputVolume } }

    var speakerPlaying by remember { mutableStateOf(false) }
    var speakerError by remember { mutableStateOf(false) }
    val inCall = voice.phase != VoiceState.Phase.IDLE && voice.phase != VoiceState.Phase.FAILED
    LaunchedEffect(speakerPlaying) {
        if (!speakerPlaying) return@LaunchedEffect
        try { SpeakerTest.loop(context, inCall) { currentOutputVolume } }
        catch (error: CancellationException) { throw error }
        catch (_: Throwable) { speakerPlaying = false; speakerError = true }
    }

    val cleanupScope = remember { CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate) }
    var generation by remember { mutableLongStateOf(0L) }
    var permissionGeneration by remember { mutableLongStateOf(0L) }
    var testing by remember { mutableStateOf(false) }
    var finishing by remember { mutableStateOf(false) }
    var dialogActive by remember { mutableStateOf(true) }
    var prejoin by remember { mutableStateOf<PrejoinMicTest?>(null) }
    var binding by remember { mutableStateOf<MicComparisonBinding?>(null) }
    var recording by remember { mutableStateOf<MicComparison?>(null) }
    var playback by remember { mutableStateOf<Job?>(null) }
    var playingEnhanced by remember { mutableStateOf<Boolean?>(null) }
    var playbackModeEnhanced by remember { mutableStateOf(false) }
    var playbackProgress by remember { mutableFloatStateOf(0f) }
    var scrubFraction by remember { mutableStateOf<Float?>(null) }
    var elapsed by remember { mutableFloatStateOf(0f) }
    var timeout by remember { mutableStateOf<Job?>(null) }
    var testError by remember { mutableStateOf<String?>(null) }
    var deviceError by remember { mutableStateOf(false) }

    val strataMeter = remember { VoiceStrataMeter(VoiceStrataTheme.PRISMATIC) }
    var waveFrameTick by remember { mutableLongStateOf(0L) }

    val recordingHasSignal = remember(recording) { recording?.hasSignal() == true }
    val naturalWave = remember(recording, recordingHasSignal) { if (recordingHasSignal) recording?.waveformLevels(false) else null }
    val enhancedWave = remember(recording, recordingHasSignal) { if (recordingHasSignal) recording?.waveformLevels(true) else null }
    val activeWave = if (playbackModeEnhanced) enhancedWave else naturalWave
    val previewSeed = remember(activeWave) { VoiceStrataSeed.fromWaveform(activeWave) }

    fun stopPlayback() {
        playback?.cancel()
        recording?.stopPlayback()
        playback = null
        playingEnhanced = null
        playbackProgress = 0f
    }

    fun playClip(clip: MicComparison, enhanced: Boolean, startFraction: Float = 0f, thenEnhanced: Boolean = false) {
        if (!clip.hasSignal()) return
        stopPlayback()
        playbackModeEnhanced = enhanced
        playbackProgress = startFraction.coerceIn(0f, 0.99f)
        val ticket = generation
        val next = cleanupScope.launch(start = CoroutineStart.LAZY) {
            if (!dialogActive || ticket != generation || recording !== clip) return@launch
            playingEnhanced = enhanced
            var completed = false
            try { clip.play(enhanced, { currentOutputVolume }, startFraction); completed = true }
            catch (error: CancellationException) { throw error }
            catch (_: Throwable) { deviceError = true }
            finally {
                if (playback === coroutineContext[Job]) {
                    playback = null
                    playingEnhanced = null
                    playbackProgress = 0f
                }
            }
            if (completed && thenEnhanced && playback == null && dialogActive && ticket == generation && recording === clip) {
                playClip(clip, true, startFraction = 0f)
            }
        }
        playback = next
        next.start()
    }

    fun teardownTest() {
        generation++
        timeout?.cancel(); timeout = null
        testing = false
        finishing = false
        scrubFraction = null
        prejoin?.let { local ->
            local.stopNow()
            cleanupScope.launch { local.finish() }
        }
        prejoin = null
        stopPlayback()
        recording = null
        binding?.let { VoiceCallService.resumeMicPublication(it) }
        binding = null
    }

    fun finished(result: MicComparison?) {
        recording = result
        playbackModeEnhanced = false
        scrubFraction = null
        if (result != null && result.frames > 0 && result.hasSignal()) {
            playClip(result, false, startFraction = 0f, thenEnhanced = true)
        }
    }

    fun stopTest() {
        if (!testing) return
        testing = false
        finishing = true
        timeout?.cancel(); timeout = null
        val ticket = generation
        val local = prejoin
        prejoin = null
        if (local != null) cleanupScope.launch {
            try {
                val result = local.finish()
                if (ticket == generation && dialogActive) { finishing = false; finished(result) }
            } catch (error: Throwable) {
                if (ticket == generation && dialogActive) testError = error.message ?: "Audio recording failed."
            } finally { if (ticket == generation && dialogActive) finishing = false }
        } else {
            val result = binding?.let { VoiceCallService.finishMicComparison(it) }
            finishing = false
            finished(result)
        }
    }

    fun armTimeout() {
        val ticket = generation
        timeout = cleanupScope.launch { delay(MAX_RECORDING_SECONDS * 1_000L); if (ticket == generation) stopTest() }
    }

    fun beginRecordingAfterPermission() {
        testError = null
        deviceError = false
        scrubFraction = null
        stopPlayback()
        recording = null
        val ticket = generation
        val existing = binding
        val call = if (existing != null) existing.takeIf { VoiceCallService.restartMicComparison(it) } else VoiceCallService.beginMicComparison()
        if (call != null) {
            binding = call
            finishing = false
            testing = true
            armTimeout()
        } else if (existing != null || !VoiceCallService.canPreparePrejoinMicTest()) {
            finishing = false
            testError = "Wait for the current call to connect or leave it before testing the microphone."
        } else {
            finishing = true
            cleanupScope.launch {
                try {
                    val local = PrejoinMicTest.prepare(context)
                    if (!dialogActive || ticket != generation || !VoiceCallService.canPreparePrejoinMicTest()) {
                        local.stopNow(); local.finish()
                    } else {
                        prejoin = local
                        finishing = false
                        testing = true
                        armTimeout()
                    }
                } catch (error: Throwable) {
                    if (dialogActive && ticket == generation) {
                        finishing = false
                        testError = error.message ?: "Audio recording failed."
                    }
                }
            }
        }
    }

    val microphonePermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (!dialogActive || permissionGeneration != generation) Unit
        else if (!granted) {
            finishing = false
            testError = "Microphone permission is required to test audio."
        } else {
            beginRecordingAfterPermission()
        }
    }

    LaunchedEffect(testing, playingEnhanced) {
        if (testing) {
            strataMeter.reset(VoiceStrataTheme.PRISMATIC)
            val started = android.os.SystemClock.elapsedRealtime()
            elapsed = 0f
            while (isActive && testing) {
                val now = android.os.SystemClock.elapsedRealtime()
                elapsed = ((now - started) / 1_000f).coerceAtMost(MAX_RECORDING_SECONDS.toFloat())
                val rms = prejoin?.level() ?: binding?.let { VoiceCallService.micComparisonLevel(it) } ?: 0f
                val perceptual = if (rms <= 1e-6f) 0f else (((20.0 * kotlin.math.log10(rms.toDouble())) + 50.0) / 50.0).coerceIn(0.0, 1.0).toFloat()
                strataMeter.sample(perceptual)
                waveFrameTick = now
                delay(33)
            }
        } else if (playingEnhanced != null) {
            while (isActive && playingEnhanced != null) {
                if (scrubFraction == null) {
                    playbackProgress = recording?.livePlaybackProgress() ?: 0f
                }
                waveFrameTick = android.os.SystemClock.elapsedRealtime()
                delay(33)
            }
        }
    }

    DisposableEffect(Unit) {
        onDispose {
            dialogActive = false
            teardownTest()
        }
    }
    DisposableEffect(voice.channelId, voice.phase, voice.selectedRouteId) {
        onDispose {
            if (dialogActive) teardownTest()
        }
    }

    Text("Only you can hear audio tests.", color = TextMuted, fontSize = 12.sp)
    Surface(color = SurfaceRaised, shape = CardShape, border = BorderStroke(1.dp, Border)) {
        Column(Modifier.fillMaxWidth().padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            AudioDeviceSelector(true, voice)
            VolumeRow("Microphone volume", inputGain)
            DefaultSlider(
                inputGain.toFloat(),
                { inputGain = it.toInt(); VoiceCallService.setInputGain(context, inputGain, persist = false); prejoin?.gain(inputGain) },
                modifier = Modifier.semantics { contentDescription = "Input volume" },
                valueRange = 0f..200f,
                defaultValue = 100f,
                onValueChangeFinished = { VoiceCallService.setInputGain(context, inputGain, persist = true) },
            )
            HorizontalDivider(color = Border)
            AudioDeviceSelector(false, voice)
            VolumeRow("Speaker volume", outputVolume)
            DefaultSlider(
                outputVolume.toFloat(),
                { outputVolume = it.toInt(); VoiceCallService.setOutputVolume(context, outputVolume, persist = false) },
                modifier = Modifier.semantics { contentDescription = "Output volume" },
                valueRange = 0f..200f,
                defaultValue = 100f,
                onValueChangeFinished = { VoiceCallService.setOutputVolume(context, outputVolume, persist = true) },
            )
        }
    }

    // Unified Sound check card (Speaker test + Microphone check + Voice enhancement)
    val clip = recording
    val hasPlayable = !testing && clip != null && clip.frames > 0 && recordingHasSignal
    val isSilent = !testing && clip != null && !recordingHasSignal
    val showPlayhead = scrubFraction != null || playingEnhanced != null
    val displayProgress = scrubFraction ?: if (playingEnhanced != null) playbackProgress else 0f

    Surface(color = SurfaceRaised, shape = CardShape, border = BorderStroke(1.dp, Border)) {
        Column(Modifier.fillMaxWidth().padding(14.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Sound check", Modifier.weight(1f), fontWeight = FontWeight.Bold, fontSize = 14.sp)
                OutlinedButton(
                    { speakerError = false; speakerPlaying = !speakerPlaying },
                    shape = MaterialTheme.shapes.small,
                    colors = neutralOutlinedButtonColors(),
                    modifier = Modifier.semantics { stateDescription = if (speakerPlaying) "On" else "Off" },
                ) {
                    Icon(
                        painterResource(if (speakerPlaying) R.drawable.media_stop else R.drawable.lucide_volume_2),
                        null,
                        Modifier.size(14.dp),
                    )
                    Spacer(Modifier.width(6.dp))
                    Text(if (speakerPlaying) "Stop test" else "Test speakers")
                }
            }
            Text("Only you can hear this. Test your speakers or compare Natural and Enhanced mic audio.", color = TextMuted, fontSize = 12.sp)
            if (speakerError) Text("Couldn’t play test audio. Check your output device and try again.", color = ErrorText, fontSize = 11.sp)

            HorizontalDivider(color = Border)

            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("Microphone check", Modifier.weight(1f), fontWeight = FontWeight.SemiBold, fontSize = 12.sp, color = TextMuted)
                if (testing) {
                    AudioTestElapsedBadge(elapsed)
                } else if (hasPlayable && clip != null) {
                    val total = formatAudioClock(clip.durationSeconds)
                    val label = if (showPlayhead) {
                        "${formatAudioClock(displayProgress * clip.durationSeconds)} / $total"
                    } else {
                        total
                    }
                    Text(
                        label,
                        color = TextMuted,
                        fontSize = 11.sp,
                        style = TabularNumbers,
                    )
                }
            }

            // Unified Multi-strata waveform canvas (live while recording, scrubbable preview when recorded)
            val borderCol = Border
            Box(
                Modifier
                    .fillMaxWidth()
                    .height(60.dp)
                    .clip(MaterialTheme.shapes.small)
                    .background(SurfaceComposer)
                    .border(1.dp, borderCol, MaterialTheme.shapes.small)
                    .pointerInput(hasPlayable, clip, playbackModeEnhanced) {
                        if (!hasPlayable || clip == null) return@pointerInput
                        val padPx = 8.dp.toPx()
                        detectTapGestures { offset ->
                            val usable = (size.width - padPx * 2f).coerceAtLeast(1f)
                            val frac = ((offset.x - padPx) / usable).coerceIn(0f, 0.99f)
                            scrubFraction = null
                            playClip(clip, playbackModeEnhanced, startFraction = frac)
                        }
                    }
                    .pointerInput(hasPlayable, clip, playbackModeEnhanced) {
                        if (!hasPlayable || clip == null) return@pointerInput
                        val padPx = 8.dp.toPx()
                        var dragFrac = 0f
                        detectHorizontalDragGestures(
                            onDragStart = { offset ->
                                val usable = (size.width - padPx * 2f).coerceAtLeast(1f)
                                dragFrac = ((offset.x - padPx) / usable).coerceIn(0f, 0.99f)
                                if (playingEnhanced != null) stopPlayback()
                                scrubFraction = dragFrac
                            },
                            onHorizontalDrag = { change, _ ->
                                change.consume()
                                val usable = (size.width - padPx * 2f).coerceAtLeast(1f)
                                dragFrac = ((change.position.x - padPx) / usable).coerceIn(0f, 0.99f)
                                scrubFraction = dragFrac
                            },
                            onDragEnd = {
                                scrubFraction = null
                                playClip(clip, playbackModeEnhanced, startFraction = dragFrac)
                            },
                            onDragCancel = {
                                scrubFraction = null
                                playClip(clip, playbackModeEnhanced, startFraction = dragFrac)
                            },
                        )
                    }
                    .semantics {
                        contentDescription = when {
                            testing -> "Received microphone level"
                            hasPlayable -> "Recorded audio waveform"
                            else -> "Microphone level inactive"
                        }
                    },
            ) {
                Canvas(Modifier.fillMaxSize().padding(horizontal = 8.dp, vertical = 4.dp)) {
                    val tick = waveFrameTick
                    if (testing) {
                        drawStrataWave(strataMeter, scrollFraction = 0.0, phaseShift = (tick % 100_000L) / 420.0)
                    } else if (hasPlayable && activeWave != null && activeWave.isNotEmpty()) {
                        drawPreviewStrataWave(previewSeed, activeWave, displayProgress, showPlayhead = showPlayhead)
                    } else {
                        val y = size.height * 0.5f
                        drawLine(
                            color = borderCol,
                            start = Offset(0f, y),
                            end = Offset(size.width, y),
                            strokeWidth = 1.5f * density,
                            cap = StrokeCap.Round,
                        )
                    }
                }
                if (isSilent) {
                    Text(
                        "No audio detected. Check your microphone and try again.",
                        color = ErrorText,
                        fontSize = 11.sp,
                        modifier = Modifier.align(Alignment.Center).padding(horizontal = 12.dp),
                    )
                }
            }

            val testable = voice.phase == VoiceState.Phase.IDLE || voice.phase == VoiceState.Phase.FAILED || voice.phase == VoiceState.Phase.CONNECTED
            Button(
                {
                    if (testing) {
                        stopTest()
                    } else if (ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
                        beginRecordingAfterPermission()
                    } else {
                        finishing = true
                        permissionGeneration = generation
                        microphonePermission.launch(Manifest.permission.RECORD_AUDIO)
                    }
                },
                Modifier.fillMaxWidth(),
                enabled = testing || (!finishing && testable),
                shape = MaterialTheme.shapes.small,
                colors = primaryButtonColors(),
            ) {
                val micIcon = when {
                    testing -> R.drawable.media_stop
                    finishing -> null
                    recording != null -> R.drawable.lucide_rotate_ccw
                    else -> R.drawable.lucide_mic
                }
                if (micIcon != null) {
                    Icon(painterResource(micIcon), null, Modifier.size(14.dp))
                    Spacer(Modifier.width(6.dp))
                }
                Text(
                    when {
                        testing -> "Stop recording"
                        finishing -> "Connecting…"
                        recording != null -> "Record again"
                        else -> "Mic test"
                    },
                    maxLines = 1,
                )
            }

            testError?.let { Text(it, color = ErrorText, fontSize = 11.sp) }
            if (deviceError) Text("Audio output unavailable. Choose another device.", color = ErrorText, fontSize = 11.sp)

            if (hasPlayable && clip != null) {
                Row(
                    Modifier.fillMaxWidth().semantics { contentDescription = "Recorded samples" },
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    val isPlaying = playingEnhanced != null
                    OutlinedButton(
                        {
                            scrubFraction = null
                            if (isPlaying) stopPlayback()
                            else playClip(clip, playbackModeEnhanced, startFraction = 0f)
                        },
                        enabled = clip.frames > 0,
                        shape = MaterialTheme.shapes.small,
                        colors = neutralOutlinedButtonColors(),
                        modifier = Modifier.semantics {
                            contentDescription = if (isPlaying) "Stop playback" else "Play recording"
                            stateDescription = if (isPlaying) "Playing" else "Paused"
                        },
                    ) {
                        Icon(
                            painterResource(if (isPlaying) R.drawable.media_stop else R.drawable.media_play),
                            null,
                            Modifier.size(14.dp),
                        )
                        Spacer(Modifier.width(6.dp))
                        Text(if (isPlaying) "Stop" else "Play")
                    }
                    Spacer(Modifier.weight(1f))
                    // Segmented Natural | Enhanced selector
                    Row(
                        Modifier
                            .clip(MaterialTheme.shapes.small)
                            .background(Surface)
                            .border(1.dp, Border, MaterialTheme.shapes.small)
                            .padding(2.dp),
                        horizontalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        listOf(false to "Natural", true to "Enhanced").forEach { (enh, label) ->
                            val selected = playbackModeEnhanced == enh
                            Box(
                                Modifier
                                    .clip(MaterialTheme.shapes.extraSmall)
                                    .background(if (selected) SurfaceRaised else androidx.compose.ui.graphics.Color.Transparent)
                                    .clickable(role = Role.RadioButton) {
                                        playbackModeEnhanced = enh
                                        if (playingEnhanced != null) {
                                            val cur = playbackProgress
                                            playClip(clip, enh, startFraction = if (cur >= 0.98f) 0f else cur)
                                        }
                                    }
                                    .padding(horizontal = 12.dp, vertical = 7.dp),
                                contentAlignment = Alignment.Center,
                            ) {
                                Text(
                                    label,
                                    fontSize = 12.sp,
                                    fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                                    color = if (selected) Text else TextMuted,
                                )
                            }
                        }
                    }
                }
            }

            HorizontalDivider(color = Border)

            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    Text("Voice enhancement", fontWeight = FontWeight.Bold, fontSize = 12.sp)
                    Text("$strength%", color = TextMuted, fontSize = 11.sp, style = TabularNumbers)
                }
                Text("Cuts low rumble, evens out volume, and boosts vocal clarity.", color = TextMuted, fontSize = 11.sp)
                DefaultSlider(
                    strength.toFloat(),
                    { strength = it.toInt(); VoiceCallService.setProcessingStrength(context, strength, persist = false); prejoin?.processingStrength(strength) },
                    modifier = Modifier.semantics { contentDescription = "Voice processing" },
                    enabled = !testing,
                    valueRange = 0f..100f,
                    defaultValue = 25f,
                    onValueChangeFinished = { VoiceCallService.setProcessingStrength(context, strength, persist = true) },
                )
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    Text("Natural", color = TextMuted, fontSize = 10.sp)
                    Text("Enhanced", color = TextMuted, fontSize = 10.sp)
                }
            }
        }
    }
}

/** Debug accounts only: the native processing report of the connected call. */
@Composable internal fun AudioDiagnosticsDialog(close: () -> Unit) = CaperDialog("Audio diagnostics", close) {
    val clipboard = LocalClipboardManager.current
    var copyStatus by remember { mutableStateOf("") }
    Text("Local diagnostics only. No audio, device identifiers, or credentials are included. Nothing is uploaded.", color = TextMuted, fontSize = 11.sp)
    val report = VoiceCallService.diagnostics.collectAsStateWithLifecycle().value.processing
    if (report.size == 5) {
        val rows = listOf(
            "Microphone processing" to when (report[0]) { 1L -> "DPDFNet-8"; 2L -> "RNNoise fallback"; else -> "Unavailable" },
            "Processed frames" to (report[1] * 480).toString(),
            "Mean processing" to if (report[1] == 0L) "Not sampled" else "%.1f ms".format(report[2] / report[1] / 1000.0),
            "Maximum processing" to "%.1f ms".format(report[3] / 1000.0),
            "Queued microphone" to "%.1f ms".format(report[4] / 48.0),
        )
        rows.forEach { (label, value) -> DiagnosticRow(label, value) }
        // Web's Copy diagnostics, with only what Android measures.
        OutlinedButton({
            val json = detailsJson.encodeToString(JsonObject.serializer(), buildJsonObject { rows.forEach { (label, value) -> put(label, value) } })
            copyStatus = try { clipboard.setText(AnnotatedString(json)); "Copied diagnostics" } catch (_: Throwable) { "Copy failed; try again." }
        }, shape = MaterialTheme.shapes.small, colors = neutralOutlinedButtonColors()) {
            Icon(painterResource(R.drawable.lucide_copy), null, Modifier.size(16.dp))
            Spacer(Modifier.width(8.dp))
            Text("Copy diagnostics")
        }
        if (copyStatus.isNotEmpty()) Text(copyStatus, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = TextMuted, fontSize = 11.sp)
    } else Text("No microphone capture started. Open Mic Test or join voice first.", color = TextMuted, fontSize = 12.sp)
}

/** Web's ConnectionDiagnostics, limited to the join phases Android measures. */
@Composable internal fun ConnectionDetailsDialog(voice: VoiceState, close: () -> Unit) = CaperDialog("Connection details", close) {
    // Web samples stats every second; sample while this dialog is open and visible.
    val lifecycleOwner = LocalLifecycleOwner.current
    LaunchedEffect(lifecycleOwner) {
        lifecycleOwner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (isActive) { VoiceCallService.refreshDiagnostics(); delay(2_000) }
        }
    }
    val clipboard = LocalClipboardManager.current
    var copyStatus by remember { mutableStateOf("") }
    val sampled by VoiceCallService.diagnostics.collectAsStateWithLifecycle()
    val diagnostics = sampled.diagnostics.takeIf { voice.phase == VoiceState.Phase.CONNECTED || voice.phase == VoiceState.Phase.RECONNECTING }
    if (diagnostics == null) Text("Join voice to see connection details.", color = TextMuted, fontSize = 12.sp)
    else {
        Column(Modifier.semantics { contentDescription = "Connection statistics" }) {
            connectionDetailRows(diagnostics).forEach { (label, value) -> DiagnosticRow(label, value) }
        }
        OutlinedButton({
            copyStatus = try { clipboard.setText(AnnotatedString(connectionDetailsJson(diagnostics))); "Copied connection details" }
            catch (_: Throwable) { "Copy failed; try again." }
        }, shape = MaterialTheme.shapes.small, colors = neutralOutlinedButtonColors()) {
            Icon(painterResource(R.drawable.lucide_copy), null, Modifier.size(16.dp))
            Spacer(Modifier.width(8.dp))
            Text("Copy connection details")
        }
        if (copyStatus.isNotEmpty()) Text(copyStatus, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = TextMuted, fontSize = 11.sp)
    }
}

internal fun connectionDetailRows(diagnostics: VoiceDiagnostics): List<Pair<String, String>> = buildList {
    diagnostics.timing?.let { timing ->
        add("Joined" to "Joined in ${timing.joinedMs} ms")
        add("Session + publish" to "${timing.sessionMs} ms")
        add("Transport + state" to "${timing.transportMs} ms" + (timing.iceMs?.let { " (ICE $it ms)" } ?: ""))
        add("Connectivity checks" to (diagnostics.checks ?: "Not observed yet"))
        add("Roster" to "${timing.rosterMs} ms")
    }
    add("Received" to formatMegabytes(diagnostics.receivedBytes))
    add("Live receive" to formatKbps(diagnostics.receiveBitrate))
    add("Sent" to formatMegabytes(diagnostics.sentBytes))
    add("Live send" to formatKbps(diagnostics.sendBitrate))
    add("Packets lost" to diagnostics.packetsLost.toString())
    add("Max jitter" to "${diagnostics.maxJitterMs} ms")
    add("RTT" to "${diagnostics.roundTripMs} ms")
    add("Route" to when (diagnostics.route) { "relay" -> "TURN relay"; "direct" -> "Direct"; else -> "Not observed yet" })
}

@OptIn(ExperimentalSerializationApi::class)
private val detailsJson = Json { prettyPrint = true; prettyPrintIndent = "  " }

/** Web's copied shape, with only the fields Android measured. */
internal fun connectionDetailsJson(diagnostics: VoiceDiagnostics): String = detailsJson.encodeToString(JsonObject.serializer(), buildJsonObject {
    diagnostics.timing?.let { timing ->
        put("join", "Joined in ${timing.joinedMs} ms")
        put("sessionMs", timing.sessionMs)
        put("transportMs", timing.transportMs)
        timing.iceMs?.let { put("iceMs", it) }
        put("rosterMs", timing.rosterMs)
        diagnostics.checks?.let { put("checks", it) }
    }
    put("receivedBytes", diagnostics.receivedBytes)
    put("sentBytes", diagnostics.sentBytes)
    put("receiveBitrate", diagnostics.receiveBitrate)
    put("sendBitrate", diagnostics.sendBitrate)
    put("packetsLost", diagnostics.packetsLost)
    put("maxJitterMs", diagnostics.maxJitterMs)
    put("roundTripMs", diagnostics.roundTripMs)
    put("route", diagnostics.route)
})

internal fun formatMegabytes(bytes: Long) = String.format(java.util.Locale.US, "%.2f MB", bytes / 1e6)
internal fun formatKbps(bitsPerSecond: Long) = "${Math.round(bitsPerSecond / 1_000.0)} kbps"

@Composable private fun DiagnosticRow(label: String, value: String) = Row(Modifier.fillMaxWidth().padding(vertical = 3.dp), horizontalArrangement = Arrangement.SpaceBetween) {
    Text(label, color = TextMuted, fontSize = 11.sp); Text(value, fontSize = 11.sp, style = TabularNumbers)
}
