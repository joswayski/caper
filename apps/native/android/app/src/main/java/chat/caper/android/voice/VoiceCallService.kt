package chat.caper.android.voice

import android.app.*
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import chat.caper.android.MainActivity
import chat.caper.android.BuildConfig
import chat.caper.android.R
import chat.caper.android.data.CaperApi
import chat.caper.android.data.ApiException
import chat.caper.android.data.TokenStore
import chat.caper.android.model.Participant
import chat.caper.android.model.AudioRoute
import chat.caper.android.model.ScreenShareSettings
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import java.io.IOException

/**
 * The call's sampled connection stats and native processing report (empty until sampled). Kept apart from
 * [VoiceState] so each sample recomposes only the audio settings and dialogs that show them.
 */
data class VoiceCallDiagnostics(val diagnostics: VoiceDiagnostics? = null, val processing: List<Long> = emptyList())

data class VoiceState(
    val phase: Phase = Phase.IDLE,
    val channelId: String? = null,
    val spaceId: String? = null,
    val channelName: String? = null,
    val spaceName: String? = null,
    val participants: List<Participant> = emptyList(),
    val sessionStartedAt: Long? = null,
    val selfId: String? = null,
    val muted: Boolean = false,
    val deafened: Boolean = false,
    val inputGain: Int = 100,
    val processingStrength: Int = 25,
    val outputVolume: Int = 100,
    val participantVolumes: Map<String, Int> = emptyMap(),
    val locallyMutedParticipants: Set<String> = emptySet(),
    val routes: List<AudioRoute> = emptyList(),
    val selectedRouteId: Int? = null,
    val error: String? = null,
    /** People currently speaking, from WebRTC audio levels (web's VoiceActivity). */
    val speakingParticipants: Set<String> = emptySet(),
    /** The Audio test holds the microphone; web disables mute and deafen meanwhile. */
    val monitoring: Boolean = false,
    /** The input went away and none could be reopened: muted until an unmute opens one (web's "Microphone disconnected"). */
    val microphoneLost: Boolean = false,
    /** Your DM call while nobody has joined it, when you started it: see [ringing]. */
    val ring: CallRing? = null,
    /** Whether this call's [ring] was decided: it rings only when you joined it empty, and stops for good once someone joins. */
    val ringDecided: Boolean = false,
    /** What this call may share; null before joining and from APIs without screen sharing. */
    val screenShareSettings: ScreenShareSettings? = null,
    /** Your screen share while it runs. */
    val screenShare: OwnScreenShare? = null,
    /** Participants whose share this phone pulls (click to watch). */
    val watching: Set<String> = emptySet(),
    /** Why your share ended without you stopping it, or that it has no sound. */
    val screenShareNotice: String? = null,
    /** Changes when a watched share's video arrives or ends, so viewers pick it up. */
    val screenVideoRevision: Int = 0,
    /** Stream in the call's channel: without it there is no share button, and a running share stops. */
    val streamAllowed: Boolean = true,
) {
    enum class Phase { IDLE, CONNECTING, CONNECTED, RECONNECTING, FAILED }
    /** A DM's call: its [channelId] is the conversation's, it has no space, and [channelName] is the DM's name. */
    val direct: Boolean get() = channelId != null && spaceId == null
}

/** Your screen share: [published] once the server accepted it; [checkDeadline] (wall clock ms) while "Still sharing?" waits. */
data class OwnScreenShare(val published: Boolean, val checkDeadline: Long? = null)

/** People sharing in [this] call; you count once your share is live. */
internal fun VoiceState.sharers() = participants.filter { isSharing(it) }
internal fun VoiceState.isSharing(person: Participant) =
    if (person.id == selfId) screenShare?.published == true else person.sharingScreen

/** A DM call you started: [CALLING] until someone joins, then [NO_ANSWER] once it stops ringing them; hang up or keep waiting. */
enum class CallRing(val label: String) { CALLING("Calling…"), NO_ANSWER("No answer") }

/**
 * [state] with its ring decided once your own roster arrives (so joining a call someone is already
 * in never shows "Calling…"): a DM call you joined empty rings, until anyone joins it.
 */
internal fun ringing(state: VoiceState): VoiceState {
    if (state.phase == VoiceState.Phase.IDLE || state.phase == VoiceState.Phase.FAILED) return state.copy(ring = null, ringDecided = false)
    val others = state.participants.count { it.id != state.selfId }
    return when {
        !state.ringDecided && state.direct && state.phase == VoiceState.Phase.CONNECTED && state.participants.any { it.id == state.selfId } ->
            state.copy(ringDecided = true, ring = if (others == 0) CallRing.CALLING else null)
        state.ring != null && others > 0 -> state.copy(ring = null)
        else -> state
    }
}

/** Web: RMS >= 0.004 is speech, released 180 ms after the last loud sample; muted people never light up. */
object SpeakingActivity {
    const val THRESHOLD = 0.004
    const val RELEASE_MS = 180L
    fun update(levels: Map<String, Double>, muted: Set<String>, lastLoud: MutableMap<String, Long>, nowMs: Long): Set<String> {
        levels.forEach { (id, level) -> if (level >= THRESHOLD && id !in muted) lastLoud[id] = nowMs }
        lastLoud.entries.removeAll { (id, at) -> id in muted || nowMs - at >= RELEASE_MS }
        return lastLoud.keys.toSet()
    }
}

internal data class MicComparisonBinding(val service: VoiceCallService, val attempt: Long)

class VoiceCallService : Service() {
    // Android service lifecycle and explicit stop run on Main. Resume all
    // asynchronous results here too, so ownership checks and state commits
    // cannot interleave with a synchronous stop/replacement.
    // An exception escaping a launch here would crash the whole app; end the
    // call instead, as web does when a voice operation fails.
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate + CoroutineExceptionHandler { _, error ->
        Log.e("CaperVoice", "Voice task failed", error)
        engine?.let { failCall(it, error) }
    })
    private val attempts = CallAttemptGate()
    private var engine: VoiceEngine? = null
    private var activeAttempt: Long? = null
    private var connectJob: Job? = null
    private var heartbeat: Job? = null
    private var speaking: Job? = null
    private var turnRenewal: Job? = null
    private var recovery: Job? = null
    private var pullRetry: Job? = null
    /** "Still sharing?": asks after the check period, then stops the share if nobody answers. */
    private var shareCheck: Job? = null
    /** The foreground service also holds the media projection type while you share. */
    private var projecting = false
    private var mutedForFocus = false
    private var routeChosenByUser = false
    /** The route [selectRoute] chose, so its removal can hand routing back to the default. */
    private var chosenRouteId: Int? = null
    private var microphoneRecovery = MicrophoneRecovery()
    /** One reopen at a time: [VoiceEngine.reopenCapture] waits for the input's first audio. */
    private var reopeningMicrophone = false
    private var mediaEvents: MediaEventClient? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private lateinit var audio: AudioManager
    private var focus: AudioFocusRequest? = null
    private val deviceCallback = object : AudioDeviceCallback() {
        override fun onAudioDevicesAdded(addedDevices: Array<out AudioDeviceInfo>?) { scope.launch { devicesChanged() } }
        override fun onAudioDevicesRemoved(removedDevices: Array<out AudioDeviceInfo>?) { scope.launch { devicesChanged() } }
    }

    /** A headset plugged in or removed mid-call moves the call there (or back to the speaker). */
    private fun devicesChanged() {
        engine?.invalidateCapture()
        // A chosen route that is gone is no longer a choice: the default takes over again.
        if (routeChosenByUser && Build.VERSION.SDK_INT >= 31 && audio.availableCommunicationDevices.none { it.id == chosenRouteId }) routeChosenByUser = false
        if (engine != null && !routeChosenByUser) chooseDefaultRoute()
        updateRoutes()
    }

    override fun onCreate() {
        super.onCreate()
        active = this
        sharedSounds(applicationContext)
        createNotificationChannel()
        audio = getSystemService(AudioManager::class.java)
        audio.registerAudioDeviceCallback(deviceCallback, null)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // startForegroundService() requires startForeground() before any stop,
        // or Android kills the app. Satisfy it before every early exit.
        if (intent?.action == ACTION_START && !startForegroundSafely()) {
            mutableSpeaking.value = emptySet()
            update { it.copy(phase = VoiceState.Phase.FAILED, error = "Voice could not start.", speakingParticipants = emptySet()) }
            stopSelf()
            return START_NOT_STICKY
        }
        if (!BuildConfig.ENABLE_NATIVE_VOICE) {
            stopForegroundAndSelf()
            return START_NOT_STICKY
        }
        when (intent?.action) {
            ACTION_START -> if (joinAuthorizationCurrent(intent.getLongExtra(EXTRA_CONTROL_EPOCH, -1))) startCall(
                requireNotNull(intent.getStringExtra(EXTRA_CHANNEL_ID)),
                intent.getStringExtra(EXTRA_SPACE_ID),
                requireNotNull(intent.getStringExtra(EXTRA_CHANNEL_NAME)),
                requireNotNull(intent.getStringExtra(EXTRA_SPACE_NAME)),
                requireNotNull(intent.getStringExtra(EXTRA_DISPLAY_NAME)),
                intent.getBooleanExtra(EXTRA_DEMO, false),
                joinStartedAt = intent.getLongExtra(EXTRA_JOIN_STARTED_AT, System.currentTimeMillis()),
                sessionStartedAt = if (intent.hasExtra(EXTRA_SESSION_STARTED_AT)) intent.getLongExtra(EXTRA_SESSION_STARTED_AT, 0) else null,
            ) else if (engine == null && connectJob?.isActive != true) stopForegroundAndSelf()
            ACTION_MUTE -> scope.launch {
                if (state.value.monitoring) return@launch
                val (current, attempt) = currentCall() ?: return@launch
                // Without Speak a toggle only ever mutes.
                if (!speakAllowed && current.muted) return@launch
                mutedForFocus = false
                // Unmuting a lost microphone means opening one again first (web's setMuted).
                if (state.value.microphoneLost && current.muted) {
                    if (reopeningMicrophone) return@launch
                    val reopened = reopenMicrophone(current)
                    if (!callResultIsCurrent(current, engine, attempt, attempts)) return@launch
                    if (!reopened) {
                        commitCallResult(current, attempt) { it.copy(error = MicrophoneRecovery.DISCONNECTED) }
                        return@launch
                    }
                    commitCallResult(current, attempt) { it.copy(microphoneLost = false) }
                }
                runCatching { current.setMuted(!current.muted) {
                    commitCallResult(current, attempt) { it.copy(muted = current.muted, deafened = current.deafened) }
                } }
                    .onSuccess { commitCallResult(current, attempt) { it.copy(muted = current.muted, deafened = current.deafened, error = null) } }
                    .onFailure { localControlFailed(current, attempt, it, "Couldn’t share your mute status. Trying again.") }
            }
            ACTION_DEAFEN -> scope.launch {
                if (state.value.monitoring) return@launch
                val (current, attempt) = currentCall() ?: return@launch
                mutedForFocus = false
                runCatching { current.setDeafened(!current.deafened) {
                    commitCallResult(current, attempt) { it.copy(deafened = current.deafened, muted = current.muted) }
                } }
                    .onSuccess { commitCallResult(current, attempt) { it.copy(deafened = current.deafened, muted = current.muted, error = null) } }
                    .onFailure { localControlFailed(current, attempt, it, "Couldn’t share your deafen status. Trying again.") }
            }
            ACTION_STOP -> stopCall()
            ACTION_SHARE_CONFIRM -> confirmShare()
            ACTION_SHARE_STOP -> currentCall()?.let { (current, attempt) -> endScreenShare(current, attempt, null) }
            ACTION_ROUTE -> selectRoute(intent.getIntExtra(EXTRA_ROUTE_ID, -1))
            ACTION_OUTPUT_VOLUME -> setOutputVolume(this, intent.getIntExtra(EXTRA_VOLUME, 100))
            ACTION_PARTICIPANT_VOLUME -> scope.launch {
                val id = intent.getStringExtra(EXTRA_PARTICIPANT_ID) ?: return@launch
                val value = intent.getIntExtra(EXTRA_VOLUME, 100).coerceIn(0, 200)
                val (current, attempt) = currentCall() ?: return@launch
                current.setParticipantVolume(id, value)
                commitCallResult(current, attempt) { it.copy(participantVolumes = it.participantVolumes + (id to value)) }
            }
            ACTION_PARTICIPANT_MUTE -> scope.launch {
                val id = intent.getStringExtra(EXTRA_PARTICIPANT_ID) ?: return@launch
                val muted = id !in state.value.locallyMutedParticipants
                val (current, attempt) = currentCall() ?: return@launch
                current.setParticipantLocallyMuted(id, muted)
                commitCallResult(current, attempt) { value -> value.copy(locallyMutedParticipants = if (muted) value.locallyMutedParticipants + id else value.locallyMutedParticipants - id) }
            }
        }
        return START_NOT_STICKY
    }

    private fun startCall(channelId: String, spaceId: String?, channelName: String, spaceName: String, displayName: String, demo: Boolean, previous: VoiceEngine? = null,
                          joinStartedAt: Long = System.currentTimeMillis(), sessionStartedAt: Long? = null) {
        if (engine != null || connectJob?.isActive == true) return
        invalidateJoinAuthorization()
        val attempt = attempts.begin()
        activeAttempt = attempt
        mutableSpeaking.value = emptySet()
        mutableDiagnostics.value = VoiceCallDiagnostics()
        update { VoiceState(VoiceState.Phase.CONNECTING, channelId, spaceId, channelName, spaceName,
            muted = !speakAllowed || (previous?.muted ?: prejoin.muted), deafened = previous?.deafened ?: prejoin.deafened,
            inputGain = it.inputGain, processingStrength = it.processingStrength,
            outputVolume = it.outputVolume, sessionStartedAt = sessionStartedAt ?: joinStartedAt) }
        try {
            startForegroundNotification()
        } catch (error: Throwable) {
            attempts.end()
            activeAttempt = null
            ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
            update { it.copy(phase = VoiceState.Phase.FAILED, sessionStartedAt = null, error = error.message ?: "Voice could not start.", speakingParticipants = emptySet()) }
            stopSelf()
            return
        }
        connectJob = scope.launch {
            val (token, inputGain, processingStrength, outputVolume) = withContext(Dispatchers.IO) {
                val readToken = TokenStore(this@VoiceCallService).read()
                val preferences = getSharedPreferences("audio", MODE_PRIVATE)
                AudioStartupConfig(
                    token = readToken,
                    inputGain = preferences.getInt("inputGain", 100),
                    processingStrength = preferences.getInt("strength", 25),
                    outputVolume = preferences.getInt("outputVolume", 100),
                )
            }
            if (!attempts.isCurrent(attempt)) return@launch
            if (!demo && token == null) {
                attempts.end()
                activeAttempt = null
                mutableDiagnostics.value = VoiceCallDiagnostics()
                update { VoiceState(inputGain = inputGain, processingStrength = processingStrength, outputVolume = outputVolume, muted = prejoin.muted, deafened = prejoin.deafened) }
                stopForegroundAndSelf()
                return@launch
            }
            update { it.copy(inputGain = inputGain, processingStrength = processingStrength, outputVolume = outputVolume) }
            val current = try {
                acquireAudio()
                lateinit var created: VoiceEngine
                created = VoiceEngine(this@VoiceCallService, CaperApi(), token, channelId, displayName, demo, joinStartedAt,
                    onTransportState = { transport -> scope.launch { transportState(created, attempt, transport) } },
                    onScreenChange = { ended -> scope.launch { screenChanged(created, attempt, ended) } },
                )
                if (previous != null) created.copyAudioIntentFrom(previous) else created.presetAudioIntent(prejoin)
                // Without Speak in this channel you join muted (the server refuses the microphone track).
                if (!speakAllowed) created.presetAudioIntent(created.audioIntent().copy().also { it.setMuted(true) })
                created.also { engine = it }
            } catch (error: Throwable) {
                if (error is CancellationException) throw error
                attempts.end()
                activeAttempt = null
                releaseAudio()
                ServiceCompat.stopForeground(this@VoiceCallService, ServiceCompat.STOP_FOREGROUND_REMOVE)
                mutableSpeaking.value = emptySet()
                update { it.copy(phase = VoiceState.Phase.FAILED, sessionStartedAt = null, error = error.message ?: "Voice could not start.", speakingParticipants = emptySet()) }
                stopSelf()
                return@launch
            }
            try {
                current.connect { value -> scope.launch { participants(current, attempt, value) } }
                if (engine !== current || !attempts.isCurrent(attempt)) { current.disconnect(); return@launch }
                val eventToken = current.eventToken() ?: error("Couldn’t connect to the call. Try again.")
                mediaEvents = MediaEventClient(
                    CaperApi().baseUrl, token, channelId.takeUnless { demo }, eventToken,
                    onSnapshot = { snapshot -> scope.launch {
                        if (engine === current && attempts.isCurrent(attempt)) runCatching {
                            current.applySnapshot(snapshot) { value -> scope.launch { participants(current, attempt, value) } }
                            schedulePullRetry(current, attempt)
                        }.onFailure { error ->
                            if (error is CancellationException) return@onFailure
                            if (error is ApiException && error.status == 503 && error.code == "api_draining") {
                                schedulePullRetry(current, attempt)
                            } else {
                                failCall(current, error)
                            }
                        }
                    } },
                    onTerminal = { error -> scope.launch { failCall(current, error) } },
                ).also { it.start() }
                commitCallResult(current, attempt) { it.copy(phase = VoiceState.Phase.CONNECTED, selfId = current.selfParticipantId(), screenShareSettings = current.screenShareSettings) }
                schedulePullRetry(current, attempt)
                launch { sampleDiagnostics(current, attempt) }
                speaking = launch {
                    val lastLoud = mutableMapOf<String, Long>()
                    while (isActive) {
                        val uiObserving = foregroundFlow.value && mutableSpeaking.subscriptionCount.value > 0
                        if (uiObserving) delay(100)
                        else if (!foregroundFlow.value) withTimeoutOrNull(1_000) { foregroundFlow.first { it } }
                        else delay(500)
                        val call = state.value
                        // Not while another app holds the audio: the input comes back with the focus.
                        if (call.phase == VoiceState.Phase.CONNECTED && !call.microphoneLost && !reopeningMicrophone && !mutedForFocus && current.captureStalled()) scope.launch { microphoneStalled(current, attempt) }
                        if (!foregroundFlow.value || mutableSpeaking.subscriptionCount.value == 0) {
                            if (lastLoud.isNotEmpty() || mutableSpeaking.value.isNotEmpty()) {
                                lastLoud.clear()
                                applyCurrentCallResult(current, engine, attempt, attempts) { mutableSpeaking.value = emptySet() }
                            }
                            continue
                        }
                        val muted = call.participants.filter { if (it.id == call.selfId) call.muted else it.muted }.map { it.id }.toSet()
                        // Nobody can light up while everyone is muted, so skip the stats read.
                        val anyoneAudible = call.participants.any { it.id !in muted }
                        val levels = if (call.phase == VoiceState.Phase.CONNECTED && anyoneAudible) runCatching { withTimeout(1_000) { current.audioLevels() } }.getOrNull() ?: continue else emptyMap()
                        val next = SpeakingActivity.update(levels, muted, lastLoud, android.os.SystemClock.elapsedRealtime())
                        if (next != mutableSpeaking.value) applyCurrentCallResult(current, engine, attempt, attempts) { mutableSpeaking.value = next }
                    }
                }
                heartbeat = launch {
                    try {
                        while (isActive) {
                            delay(15_000)
                            if (state.value.phase != VoiceState.Phase.RECONNECTING) {
                                heartbeatWithRecovery(current, attempt)
                                sampleDiagnostics(current, attempt)
                            }
                        }
                    } catch (error: Throwable) {
                        if (error is CancellationException) throw error
                        failCall(current, error)
                    }
                }
                turnRenewal = launch {
                    try {
                        var wait = current.turnRefreshAfterMs() ?: return@launch
                        while (isActive) {
                            delay(wait.coerceAtLeast(1_000))
                            // A dropped request, timeout, or 5xx retries; the current TURN credentials stay valid for hours.
                            wait = try { current.refreshTurn() ?: return@launch }
                            catch (error: TimeoutCancellationException) {
                                5_000
                            } catch (error: Throwable) {
                                if (error is CancellationException || !transientVoiceControlError(error)) throw error
                                5_000
                            }
                        }
                    } catch (error: Throwable) {
                        if (error is CancellationException) throw error
                        failCall(current, error)
                    }
                }
            } catch (error: Throwable) {
                if (error !is CancellationException) failCall(current, error)
            }
        }
    }

    /** Web PULL_RETRY_DELAYS_MS: a newcomer's microphone is heard within a second, not at the next 15 s heartbeat. */
    private fun schedulePullRetry(current: VoiceEngine, attempt: Long) {
        if (!current.hasUnavailableTracks || pullRetry?.isActive == true) return
        pullRetry = scope.launch {
            for (wait in longArrayOf(250, 250, 500, 500, 1_000, 2_000, 4_000, 8_000)) {
                delay(wait)
                if (engine !== current || !attempts.isCurrent(attempt)) return@launch
                runCatching { current.retryUnavailable { value -> scope.launch { participants(current, attempt, value) } } }
                    .onFailure { if (it is CancellationException) throw it }
                if (!current.hasUnavailableTracks) return@launch
            }
        }
    }

    private suspend fun heartbeatWithRecovery(current: VoiceEngine, attempt: Long) {
        val started = System.currentTimeMillis()
        while (engine === current && attempts.isCurrent(attempt)) {
            try {
                // Bound each attempt to 10s so one wedged socket during a pod
                // restart cannot consume the whole 30s recovery budget at once.
                try {
                    withTimeout(10_000) {
                        current.heartbeat { value -> scope.launch { participants(current, attempt, value) } }
                    }
                } catch (timeout: TimeoutCancellationException) {
                    throw IOException("Couldn’t keep the call connected. Join again.", timeout)
                }
                schedulePullRetry(current, attempt)
                commitCallResult(current, attempt) { it.copy(error = null) }
                return
            } catch (error: Throwable) {
                if (error is CancellationException) throw error
                if (!transientVoiceControlError(error) || System.currentTimeMillis() - started >= 30_000) throw error
                commitCallResult(current, attempt) { it.copy(error = "Reconnecting to the call…") }
                delay(3_000)
            }
        }
    }

    private suspend fun sampleDiagnostics(current: VoiceEngine, attempt: Long) {
        runCatching { withTimeout(3_000) { current.diagnostics() } }
            .onSuccess { diagnostics -> applyCurrentCallResult(current, engine, attempt, attempts) {
                mutableDiagnostics.value = VoiceCallDiagnostics(diagnostics, current.processingReport().toList())
            } }
    }

    private suspend fun reopenMicrophone(current: VoiceEngine): Boolean {
        reopeningMicrophone = true
        return try { current.reopenCapture() } finally { reopeningMicrophone = false }
    }

    /**
     * The input stopped delivering audio (web's recoverMicrophone): reopen the system's current
     * input once and keep publishing. If none opens, or one reopened this way within the last ten
     * seconds is gone again, the call stays connected but muted, and says so.
     */
    private suspend fun microphoneStalled(current: VoiceEngine, attempt: Long) {
        if (reopeningMicrophone || state.value.microphoneLost || !callResultIsCurrent(current, engine, attempt, attempts)) return
        if (microphoneRecovery.mayReopen(android.os.SystemClock.elapsedRealtime()) && reopenMicrophone(current)) {
            microphoneRecovery.reopened(android.os.SystemClock.elapsedRealtime())
            // Audio queued from the lost input is not published through the new one.
            current.invalidateCapture()
            return
        }
        if (!callResultIsCurrent(current, engine, attempt, attempts)) return
        // An audio focus gain must not unmute a dead input.
        mutedForFocus = false
        commitCallResult(current, attempt) { it.copy(microphoneLost = true) }
        current.closeCapture()
        runCatching { current.muteLostMicrophone {
            commitCallResult(current, attempt) { it.copy(muted = current.muted, deafened = current.deafened, error = MicrophoneRecovery.DISCONNECTED) }
        } }.onFailure { localControlFailed(current, attempt, it, MicrophoneRecovery.DISCONNECTED) }
    }

    private fun transportState(current: VoiceEngine, attempt: Long, transport: org.webrtc.PeerConnection.PeerConnectionState) {
        if (!callResultIsCurrent(current, engine, attempt, attempts)) return
        when (transport) {
            org.webrtc.PeerConnection.PeerConnectionState.DISCONNECTED -> recover(current, attempt)
            org.webrtc.PeerConnection.PeerConnectionState.FAILED -> recover(current, attempt)
            org.webrtc.PeerConnection.PeerConnectionState.CONNECTED -> if (state.value.phase == VoiceState.Phase.RECONNECTING) {
                // Transport may reconnect before the API acknowledges the ICE
                // transaction. Do not cancel the job or lose its pending ACK.
                if (recovery?.isActive != true) {
                    update { it.copy(phase = VoiceState.Phase.CONNECTED, error = null) }; notifyState()
                }
            }
            else -> Unit
        }
    }

    private fun recover(current: VoiceEngine, attempt: Long) {
        if (recovery?.isActive == true) return
        update { it.copy(phase = VoiceState.Phase.RECONNECTING, error = null) }; notifyState()
        recovery = scope.launch {
            try {
                withTimeout(20_000) { current.recoverIce() }
                commitCallResult(current, attempt) { it.copy(phase = VoiceState.Phase.CONNECTED) }
            } catch (error: TimeoutCancellationException) {
                failCall(current, IOException("Couldn’t reconnect the call.", error))
            } catch (error: Throwable) {
                if (error !is CancellationException) failCall(current, error)
            }
        }
    }

    private fun failCall(current: VoiceEngine, error: Throwable) {
        if (engine !== current) return
        invalidateJoinAuthorization()
        if (comparisonEngine === current) { comparisonEngine = null; comparisonAttempt = null }
        engine = null
        activeAttempt = null
        heartbeat?.cancel(); speaking?.cancel(); turnRenewal?.cancel(); recovery?.cancel(); pullRetry?.cancel(); recovery = null; mediaEvents?.close(); mediaEvents = null
        shareCheck?.cancel(); shareCheck = null; projecting = false; cancelShareCheckNotice()
        val token = current.closeLocal()
        mutableSpeaking.value = emptySet()
        update { it.copy(
            screenShareSettings = null, screenShare = null, watching = emptySet(), screenShareNotice = null,
            phase = VoiceState.Phase.FAILED,
            participants = emptyList(),
            sessionStartedAt = null,
            error = error.message ?: "Voice connection failed.",
            speakingParticipants = emptySet(),
            monitoring = false,
        ) }
        notifyState(); releaseAudio(); stopSelf()
        if (token != null) CoroutineScope(SupervisorJob() + Dispatchers.IO).launch { current.leave(token) }
    }

    private fun participants(current: VoiceEngine, attempt: Long, value: chat.caper.android.model.MediaSnapshot) {
        commitCallResult(current, attempt) { it.copy(participants = value.participants, sessionStartedAt = value.sessionStartedAt) }
    }

    private fun localControlFailed(current: VoiceEngine, attempt: Long, error: Throwable, warning: String) {
        handleVoiceControlError(error,
            terminal = { failCall(current, error) },
            transient = { commitCallResult(current, attempt) { it.copy(muted = current.muted, deafened = current.deafened, error = warning) } },
        )
    }

    private fun stopCall(stopService: Boolean = true) {
        invalidateJoinAuthorization()
        attempts.end()
        activeAttempt = null
        val current = engine
        if (comparisonEngine === current) { comparisonEngine = null; comparisonAttempt = null }
        engine = null
        val joining = connectJob
        connectJob = null
        heartbeat?.cancel(); speaking?.cancel(); heartbeat = null; turnRenewal?.cancel(); turnRenewal = null; recovery?.cancel(); pullRetry?.cancel(); recovery = null; mediaEvents?.close(); mediaEvents = null
        shareCheck?.cancel(); shareCheck = null; projecting = false; cancelShareCheckNotice()
        joining?.cancel()
        val token = current?.closeLocal()
        // Web keeps mute and deafen after leaving; the next join starts from them.
        if (current != null) prejoin = current.audioIntent()
        mutableSpeaking.value = emptySet()
        mutableDiagnostics.value = VoiceCallDiagnostics()
        update { VoiceState(inputGain = it.inputGain, processingStrength = it.processingStrength, outputVolume = it.outputVolume,
            muted = prejoin.muted, deafened = prejoin.deafened) }
        releaseAudio()
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        if (stopService) stopSelf()
        if (current != null && token != null) CoroutineScope(SupervisorJob() + Dispatchers.IO).launch { current.leave(token) }
    }

    private fun acquireAudio() {
        mutedForFocus = false
        routeChosenByUser = false
        microphoneRecovery = MicrophoneRecovery()
        audio.mode = AudioManager.MODE_IN_COMMUNICATION
        val attributes = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
        if (Build.VERSION.SDK_INT >= 26) {
            focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_EXCLUSIVE).setAudioAttributes(attributes)
                .setOnAudioFocusChangeListener { change -> scope.launch { audioFocusChanged(change) } }.build().also { request ->
                    check(audio.requestAudioFocus(request) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED) { "Audio focus unavailable." }
                }
        }
        wakeLock = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Caper:voice").apply { acquire() }
        chooseDefaultRoute()
        updateRoutes()
    }

    /** Communication mode starts on the earpiece; like iPhone, use a headset when
     * one is connected and otherwise the loudspeaker. */
    private fun chooseDefaultRoute() {
        val headsets = setOf(AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_BLE_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADSET,
            AudioDeviceInfo.TYPE_WIRED_HEADPHONES, AudioDeviceInfo.TYPE_USB_HEADSET)
        runCatching {
            if (Build.VERSION.SDK_INT >= 31) {
                val devices = audio.availableCommunicationDevices
                val choice = devices.firstOrNull { it.type in headsets } ?: devices.firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER }
                if (choice != null && audio.communicationDevice?.id != choice.id) audio.setCommunicationDevice(choice)
            } else {
                @Suppress("DEPRECATION")
                audio.isSpeakerphoneOn = audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS).none { it.type in headsets }
            }
        }.onFailure { Log.w("CaperVoice", "Could not choose an audio route", it) }
    }

    /** Another app took the audio (a phone call, an alarm). A notification that
     * only asks to duck is ignored, and a temporary loss unmutes again when the
     * focus comes back, so the user is not left silently muted. */
    private suspend fun audioFocusChanged(change: Int) {
        val (current, attempt) = currentCall() ?: return
        val restore = when (change) {
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> return
            AudioManager.AUDIOFOCUS_LOSS, AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
                if (change == AudioManager.AUDIOFOCUS_LOSS) mutedForFocus = false
                else if (!current.muted) mutedForFocus = true
                true
            }
            AudioManager.AUDIOFOCUS_GAIN -> if (mutedForFocus) { mutedForFocus = false; false } else return
            else -> return
        }
        if (!restore && !speakAllowed) return
        runCatching { current.setMuted(restore) {
            commitCallResult(current, attempt) { it.copy(muted = current.muted) }
        } }.onSuccess { commitCallResult(current, attempt) { it.copy(muted = current.muted) } }
            .onFailure { localControlFailed(current, attempt, it, "Audio focus changed; voice status will retry.") }
    }

    private fun updateRoutes() {
        if (Build.VERSION.SDK_INT < 31) return
        val routes = audio.availableCommunicationDevices.map { AudioRoute(it.id, it.productName?.toString()?.takeIf(String::isNotBlank) ?: routeName(it.type), it.type) }
        val selected = audio.communicationDevice?.id
        update { it.copy(routes = routes, selectedRouteId = selected) }
    }

    private fun selectRoute(id: Int) {
        if (Build.VERSION.SDK_INT < 31 || id < 0) return
        val device = audio.availableCommunicationDevices.firstOrNull { it.id == id } ?: return
        routeChosenByUser = true
        chosenRouteId = id
        engine?.invalidateCapture()
        if (!audio.setCommunicationDevice(device)) {
            update { it.copy(error = "That audio route is unavailable.") }
        }
        updateRoutes(); notifyState()
    }

    private fun routeName(type: Int) = when (type) {
        AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_BLE_HEADSET -> "Bluetooth"
        AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES, AudioDeviceInfo.TYPE_USB_HEADSET -> "Headset"
        AudioDeviceInfo.TYPE_BUILTIN_SPEAKER -> "Speaker"
        AudioDeviceInfo.TYPE_BUILTIN_EARPIECE -> "Earpiece"
        else -> "System audio"
    }

    private fun releaseAudio() {
        focus?.let(audio::abandonAudioFocusRequest); focus = null
        if (Build.VERSION.SDK_INT >= 31) audio.clearCommunicationDevice()
        else {
            @Suppress("DEPRECATION")
            audio.isSpeakerphoneOn = false
        }
        audio.mode = AudioManager.MODE_NORMAL
        wakeLock?.takeIf { it.isHeld }?.release(); wakeLock = null
    }

    private fun startForegroundSafely(): Boolean = try { startForegroundNotification(); true }
        catch (error: Exception) { Log.e("CaperVoice", "Could not start the call notification", error); false }

    private fun stopForegroundAndSelf() {
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    private fun startForegroundNotification() {
        val notification = notification()
        val type = when {
            Build.VERSION.SDK_INT < 30 -> 0
            // Needs the manifest's mediaProjection type (see screenSharingOffered).
            projecting -> ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
            else -> ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
        }
        ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, type)
    }
    private fun notifyState() { getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification()) }
    private fun notification(): Notification {
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val mute = PendingIntent.getService(this, 1, Intent(this, VoiceCallService::class.java).setAction(ACTION_MUTE), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val stop = PendingIntent.getService(this, 2, Intent(this, VoiceCallService::class.java).setAction(ACTION_STOP), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val deafen = PendingIntent.getService(this, 3, Intent(this, VoiceCallService::class.java).setAction(ACTION_DEAFEN), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_caper_notification)
            .setContentTitle(state.value.channelName?.let { if (state.value.direct) "Call · $it" else "Voice · #$it" } ?: "Caper voice")
            .setContentText(listOfNotNull(
                if (state.value.microphoneLost) "Microphone disconnected" else if (state.value.muted) "Muted" else "Microphone active",
                "Sharing your screen".takeIf { state.value.screenShare?.published == true },
            ).joinToString(" · "))
            .setOngoing(true).setCategory(NotificationCompat.CATEGORY_CALL).setContentIntent(open)
            .addAction(0, if (state.value.muted) "Unmute" else "Mute", mute)
            .addAction(0, if (state.value.deafened) "Undeafen" else "Deafen", deafen)
            .addAction(0, "Disconnect", stop).build()
    }
    private fun createNotificationChannel() {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, "Ongoing voice calls", NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) },
        )
        // Sharing usually puts another app in front, so "Still sharing?" also asks here.
        manager.createNotificationChannel(
            NotificationChannel(SHARE_CHECK_CHANNEL, "Screen sharing checks", NotificationManager.IMPORTANCE_HIGH).apply { setShowBadge(false) },
        )
    }

    /**
     * Shares the screen Android's capture prompt granted ([projection] is its result). The share
     * has no sound: Caper's WebRTC sends one audio source, the microphone, so the screen's sound
     * could not reach only the people watching. Refusals (the call is full, sharing is off, no
     * Stream permission) show their message and leave the call as it was.
     */
    private fun shareScreen(projection: Intent) {
        val (current, attempt) = currentCall() ?: return
        val settings = state.value.screenShareSettings
        if (state.value.phase != VoiceState.Phase.CONNECTED || settings == null || state.value.screenShare != null) return
        // Android 14 captures only while a media projection service runs, started after consent.
        projecting = true
        if (!startForegroundSafely()) {
            projecting = false
            commitCallResult(current, attempt) { it.copy(error = "Your screen could not be shared.") }
            return
        }
        commitCallResult(current, attempt) { it.copy(screenShare = OwnScreenShare(published = false), screenShareNotice = SHARED_WITHOUT_SOUND, error = null) }
        scope.launch {
            val (width, height) = screenSize(settings)
            try {
                current.startScreenShare(projection, width, height) {
                    scope.launch { if (callResultIsCurrent(current, engine, attempt, attempts)) endScreenShare(current, attempt, null) }
                }
                if (!callResultIsCurrent(current, engine, attempt, attempts)) return@launch
                if (current.screenSharePublished != true) return@launch shareStopped(current, attempt, state.value.screenShareNotice)
                commitCallResult(current, attempt) { it.copy(screenShare = OwnScreenShare(published = true)) }
                scheduleShareCheck(current, attempt)
            } catch (error: Throwable) {
                if (error is CancellationException) throw error
                if (!callResultIsCurrent(current, engine, attempt, attempts)) return@launch
                shareStopped(current, attempt, null)
                // A refused share was rolled back; any other failure ended this participant at the server.
                if (error is ScreenShareRefused || (error is ApiException && shareRefused(error)))
                    commitCallResult(current, attempt) { it.copy(error = error.message ?: "Your screen could not be shared.") }
                else failCall(current, error)
            }
        }
    }

    /** The whole screen at its current size, within the call's quality cap. */
    private fun screenSize(settings: ScreenShareSettings): Pair<Int, Int> {
        @Suppress("DEPRECATION")
        val metrics = android.util.DisplayMetrics().also {
            getSystemService(android.hardware.display.DisplayManager::class.java).getDisplay(android.view.Display.DEFAULT_DISPLAY).getRealMetrics(it)
        }
        return screenShareSize(metrics.widthPixels, metrics.heightPixels, settings.maxHeight)
    }

    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        // A turned phone keeps sharing its whole screen, now the other way round.
        val settings = state.value.screenShareSettings ?: return
        if (state.value.screenShare == null) return
        val (width, height) = screenSize(settings)
        engine?.resizeScreenShare(width, height)
    }

    /** Stops your share here and at the server; the call and microphone carry on. */
    private fun endScreenShare(current: VoiceEngine, attempt: Long, notice: String?) {
        shareStopped(current, attempt, notice)
        scope.launch {
            runCatching { current.stopScreenShare() }.onFailure {
                if (it is CancellationException) throw it
                Log.w("CaperVoice", "Screen share stop failed; the next roster asks again", it)
            }
        }
    }

    /** The share is over locally: timers, the projection service type and its notices go. */
    private fun shareStopped(current: VoiceEngine, attempt: Long, notice: String?) {
        shareCheck?.cancel(); shareCheck = null
        cancelShareCheckNotice()
        if (projecting) {
            projecting = false
            if (engine != null) runCatching { startForegroundNotification() }
        }
        commitCallResult(current, attempt) { it.copy(screenShare = null, screenShareNotice = notice) }
    }

    /** The engine's share or watched video changed outside a request. */
    private fun screenChanged(current: VoiceEngine, attempt: Long, ended: String?) {
        if (!callResultIsCurrent(current, engine, attempt, attempts)) return
        if (ended != null && state.value.screenShare != null) shareStopped(current, attempt, ended)
        update { it.copy(watching = current.watching, screenVideoRevision = it.screenVideoRevision + 1) }
    }

    /** "Still sharing?" after [ScreenShareSettings.checkAfterSeconds]; no answer within the next period stops the share. */
    private fun scheduleShareCheck(current: VoiceEngine, attempt: Long) {
        val settings = current.screenShareSettings ?: return
        shareCheck?.cancel()
        cancelShareCheckNotice()
        commitCallResult(current, attempt) { it.copy(screenShare = it.screenShare?.copy(checkDeadline = null)) }
        shareCheck = scope.launch {
            delay(settings.checkAfterSeconds * 1_000)
            val deadline = System.currentTimeMillis() + settings.answerWithinSeconds * 1_000
            commitCallResult(current, attempt) { it.copy(screenShare = it.screenShare?.copy(checkDeadline = deadline)) }
            showShareCheckNotice()
            delay(settings.answerWithinSeconds * 1_000)
            shareCheck = null
            endScreenShare(current, attempt, NOBODY_ANSWERED)
        }
    }

    private fun confirmShare() {
        val (current, attempt) = currentCall() ?: return
        if (state.value.screenShare?.published != true) return
        scope.launch {
            runCatching { current.confirmScreenShare() }
                .onSuccess { if (callResultIsCurrent(current, engine, attempt, attempts) && state.value.screenShare != null) scheduleShareCheck(current, attempt) }
                .onFailure {
                    if (it is CancellationException) throw it
                    commitCallResult(current, attempt) { value -> value.copy(error = it.message ?: "Your screen share could not be kept going.") }
                }
        }
    }

    private fun showShareCheckNotice() {
        fun action(id: Int, action: String) = PendingIntent.getService(this, id, Intent(this, VoiceCallService::class.java).setAction(action), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val notification = NotificationCompat.Builder(this, SHARE_CHECK_CHANNEL)
            .setSmallIcon(R.drawable.ic_caper_notification)
            .setContentTitle("Still sharing your screen?")
            .setContentText("Your share stops in a minute unless you keep it going.")
            .setCategory(NotificationCompat.CATEGORY_REMINDER).setPriority(NotificationCompat.PRIORITY_HIGH)
            .setContentIntent(open).setAutoCancel(true)
            .setTimeoutAfter((state.value.screenShareSettings?.answerWithinSeconds ?: 60) * 1_000)
            .addAction(0, "Stop sharing", action(4, ACTION_SHARE_STOP))
            .addAction(0, "Keep sharing", action(5, ACTION_SHARE_CONFIRM))
            .build()
        runCatching { getSystemService(NotificationManager::class.java).notify(SHARE_CHECK_NOTIFICATION_ID, notification) }
    }

    private fun cancelShareCheckNotice() { getSystemService(NotificationManager::class.java).cancel(SHARE_CHECK_NOTIFICATION_ID) }

    override fun onDestroy() {
        val wasActive = active === this
        if (wasActive) {
            active = null
            invalidateJoinAuthorization()
        }
        attempts.end()
        connectJob?.cancel(); heartbeat?.cancel(); speaking?.cancel(); turnRenewal?.cancel(); recovery?.cancel(); pullRetry?.cancel(); mediaEvents?.close(); mediaEvents = null
        shareCheck?.cancel(); cancelShareCheckNotice()
        ringTimeout?.cancel(); ringTimeout = null; stopRingPulse()
        val current = engine; engine = null
        if (comparisonEngine === current) { comparisonEngine = null; comparisonAttempt = null }
        activeAttempt = null
        val token = current?.closeLocal() // synchronous safety: mic and peer are closed before cancellation
        if (current != null) prejoin = current.audioIntent()
        if (wasActive) {
            mutableSpeaking.value = emptySet()
            mutableDiagnostics.value = VoiceCallDiagnostics()
            mutableState.update {
                // A failed call has already ended: keep why, so its error shows until it is dismissed.
                if (it.phase == VoiceState.Phase.FAILED) it
                else VoiceState(
                    inputGain = it.inputGain,
                    processingStrength = it.processingStrength,
                    outputVolume = it.outputVolume,
                    muted = prejoin.muted,
                    deafened = prejoin.deafened,
                )
            }
        }
        if (current != null && token != null) CoroutineScope(SupervisorJob() + Dispatchers.IO).launch { current.leave(token) }
        audio.unregisterAudioDeviceCallback(deviceCallback)
        releaseAudio(); scope.cancel(); super.onDestroy()
    }
    override fun onBind(intent: Intent?): IBinder? = null

    private data class AudioStartupConfig(
        val token: String?,
        val inputGain: Int,
        val processingStrength: Int,
        val outputVolume: Int,
    )

    private fun currentCall(): Pair<VoiceEngine, Long>? {
        val current = engine ?: return null
        val attempt = activeAttempt ?: return null
        return if (callResultIsCurrent(current, engine, attempt, attempts)) current to attempt else null
    }

    private fun commitCallResult(current: VoiceEngine, attempt: Long, block: (VoiceState) -> VoiceState) {
        applyCurrentCallResult(current, engine, attempt, attempts) {
            val before = state.value
            update(block)
            val after = state.value
            if (notificationChanged(before, after)) notifyState()
        }
    }

    private fun notificationChanged(before: VoiceState, after: VoiceState): Boolean =
        before.channelName != after.channelName ||
            before.direct != after.direct ||
            before.microphoneLost != after.microphoneLost ||
            before.muted != after.muted ||
            before.deafened != after.deafened ||
            before.screenShare?.published != after.screenShare?.published

    companion object {
        const val ACTION_START = "chat.caper.android.voice.START"
        const val ACTION_STOP = "chat.caper.android.voice.STOP"
        const val ACTION_MUTE = "chat.caper.android.voice.MUTE"
        const val ACTION_DEAFEN = "chat.caper.android.voice.DEAFEN"
        const val ACTION_ROUTE = "chat.caper.android.voice.ROUTE"
        const val ACTION_OUTPUT_VOLUME = "chat.caper.android.voice.OUTPUT_VOLUME"
        const val ACTION_PARTICIPANT_VOLUME = "chat.caper.android.voice.PARTICIPANT_VOLUME"
        const val ACTION_PARTICIPANT_MUTE = "chat.caper.android.voice.PARTICIPANT_MUTE"
        const val ACTION_SHARE_CONFIRM = "chat.caper.android.voice.SHARE_CONFIRM"
        const val ACTION_SHARE_STOP = "chat.caper.android.voice.SHARE_STOP"
        const val SHARED_WITHOUT_SOUND = "Your screen is shared without sound: this phone can’t send it apart from your microphone."
        const val NOBODY_ANSWERED = "Your screen share stopped because nobody answered “Still sharing?”."
        private const val SHARE_CHECK_CHANNEL = "caper_share_check"
        private const val SHARE_CHECK_NOTIFICATION_ID = 7402
        const val EXTRA_CHANNEL_ID = "channelId"
        const val EXTRA_SPACE_ID = "spaceId"
        const val EXTRA_CHANNEL_NAME = "channelName"
        const val EXTRA_SPACE_NAME = "spaceName"
        const val EXTRA_DISPLAY_NAME = "displayName"
        const val EXTRA_DEMO = "demo"
        const val EXTRA_ROUTE_ID = "routeId"
        const val EXTRA_PARTICIPANT_ID = "participantId"
        const val EXTRA_VOLUME = "volume"
        const val EXTRA_CONTROL_EPOCH = "controlEpoch"
        const val EXTRA_JOIN_STARTED_AT = "joinStartedAt"
        const val EXTRA_SESSION_STARTED_AT = "sessionStartedAt"
        private const val CHANNEL = "caper_voice"
        private const val NOTIFICATION_ID = 7401
        private val mutableState = MutableStateFlow(VoiceState())
        private val foregroundFlow = MutableStateFlow(true)
        private val mutableSpeaking = MutableStateFlow<Set<String>>(emptySet())
        private val mutableDiagnostics = MutableStateFlow(VoiceCallDiagnostics())
        private val controlEpoch = CallAttemptGate()
        @Volatile private var active: VoiceCallService? = null
        /** Mute and deafen while no call exists; web joins unmuted by default. */
        @Volatile private var prejoin = VoiceMuteIntent(initiallyMuted = false)
        val state: StateFlow<VoiceState> = mutableState
        /** High-frequency speaking activity isolated from [state] so speaking rings don't recompose the whole app. */
        val speakingParticipants: StateFlow<Set<String>> = mutableSpeaking
        /** Sampled every 15 s in a call; cleared wherever [state] starts over from a fresh [VoiceState]. */
        val diagnostics: StateFlow<VoiceCallDiagnostics> = mutableDiagnostics
        fun setForeground(visible: Boolean) {
            foregroundFlow.value = visible
            if (!visible) mutableSpeaking.value = emptySet()
        }
        /** Outlives the service briefly so Leave still chimes, then releases native SoundPool buffers once idle. */
        @Volatile private var sounds: VoiceSounds? = null
        @Volatile private var incomingRinging = false
        private val soundsIdleHandler: android.os.Handler? by lazy {
            runCatching { android.os.Looper.getMainLooper()?.let { android.os.Handler(it) } }.getOrNull()
        }
        private val releaseIdleSoundsTask = Runnable { releaseIdleSoundsNow() }
        private const val SOUNDS_IDLE_RELEASE_MS = 4_000L

        internal fun existingSounds(): VoiceSounds? = sounds
        internal fun sharedSounds(context: Context): VoiceSounds? {
            soundsIdleHandler?.removeCallbacks(releaseIdleSoundsTask)
            return sounds ?: synchronized(this) {
                sounds ?: runCatching { VoiceSounds(context.applicationContext) }.getOrNull()?.also { sounds = it }
            }
        }
        internal fun setIncomingRinging(active: Boolean) {
            incomingRinging = active
            if (active) soundsIdleHandler?.removeCallbacks(releaseIdleSoundsTask)
            else scheduleIdleSoundsRelease()
        }
        internal fun scheduleIdleSoundsRelease() {
            if (sounds == null || incomingRinging) return
            val phase = state.value.phase
            if (phase != VoiceState.Phase.IDLE && phase != VoiceState.Phase.FAILED) return
            soundsIdleHandler?.removeCallbacks(releaseIdleSoundsTask)
            soundsIdleHandler?.postDelayed(releaseIdleSoundsTask, SOUNDS_IDLE_RELEASE_MS)
        }
        internal fun releaseIdleSoundsNow() {
            soundsIdleHandler?.removeCallbacks(releaseIdleSoundsTask)
            val phase = state.value.phase
            if (incomingRinging || (phase != VoiceState.Phase.IDLE && phase != VoiceState.Phase.FAILED)) return
            val toRelease = synchronized(this) {
                val currentPhase = state.value.phase
                if (incomingRinging || (currentPhase != VoiceState.Phase.IDLE && currentPhase != VoiceState.Phase.FAILED)) null
                else sounds.also { sounds = null }
            }
            toRelease?.release()
        }
        /** Turns your call's "Calling…" into "No answer" once it stops ringing the others. */
        private var ringTimeout: Job? = null
        private var ringPulse: Job? = null
        private var ringStream: Int = 0
        private fun stopRingPulse() {
            ringPulse?.cancel()
            ringPulse = null
            sounds?.stop(ringStream, VoiceSound.RING)
            ringStream = 0
        }
        private fun update(block: (VoiceState) -> VoiceState) {
            var change: Pair<VoiceState, VoiceState>? = null
            mutableState.update { before -> ringing(block(before)).also { change = before to it } }
            change?.let { (before, after) ->
                voiceSound(before, after)?.let { sounds?.play(it, after.outputVolume) }
                if (after.phase == VoiceState.Phase.IDLE || after.phase == VoiceState.Phase.FAILED) {
                    scheduleIdleSoundsRelease()
                } else {
                    soundsIdleHandler?.removeCallbacks(releaseIdleSoundsTask)
                }
                if (after.ring == CallRing.CALLING && before.ring != CallRing.CALLING) {
                    val call = after.channelId
                    ringTimeout?.cancel()
                    ringTimeout = active?.scope?.launch {
                        delay(chat.caper.android.push.IncomingCall.RING_MS)
                        update { if (it.ring == CallRing.CALLING && it.channelId == call) it.copy(ring = CallRing.NO_ANSWER) else it }
                    }
                    stopRingPulse()
                    ringPulse = active?.scope?.launch {
                        delay(1_000L)
                        while (isActive && state.value.ring == CallRing.CALLING && state.value.channelId == call) {
                            val current = state.value
                            if (!current.deafened && current.phase == VoiceState.Phase.CONNECTED) {
                                sounds?.stop(ringStream, VoiceSound.RING)
                                ringStream = sounds?.playStream(VoiceSound.RING, (current.outputVolume * 3) / 4) ?: 0
                            }
                            delay(3_200L)
                        }
                    }
                } else if (after.ring != CallRing.CALLING && before.ring == CallRing.CALLING) {
                    ringTimeout?.cancel()
                    ringTimeout = null
                    stopRingPulse()
                } else if (after.deafened && !before.deafened) {
                    sounds?.stop(ringStream, VoiceSound.RING)
                    ringStream = 0
                }
            }
        }
        internal fun beginJoinAuthorization(): Long = controlEpoch.begin()
        internal fun joinAuthorizationCurrent(epoch: Long): Boolean = controlEpoch.isCurrent(epoch)
        internal fun navigationEpoch(): Long = controlEpoch.snapshot()
        internal fun invalidateJoinAuthorization() = controlEpoch.end()

        /** A space channel's voice, or with a null [spaceId] a DM's call (its conversation ID as [channelId]). */
        fun start(context: Context, channelId: String, spaceId: String?, channelName: String, spaceName: String, displayName: String, demo: Boolean = false, expectedControlEpoch: Long,
                  joinStartedAt: Long = System.currentTimeMillis(), sessionStartedAt: Long? = null) {
            if (!BuildConfig.ENABLE_NATIVE_VOICE || !joinAuthorizationCurrent(expectedControlEpoch)) return
            val current = active
            if (current != null && state.value.channelId != channelId) {
                val previous = current.engine
                current.stopCall(stopService = false)
                current.startCall(channelId, spaceId, channelName, spaceName, displayName, demo, previous, joinStartedAt, sessionStartedAt)
                return
            }
            val intent = Intent(context, VoiceCallService::class.java).setAction(ACTION_START)
                .putExtra(EXTRA_CHANNEL_ID, channelId).apply { if (spaceId != null) putExtra(EXTRA_SPACE_ID, spaceId) }
                .putExtra(EXTRA_CHANNEL_NAME, channelName).putExtra(EXTRA_SPACE_NAME, spaceName)
                .putExtra(EXTRA_DISPLAY_NAME, displayName).putExtra(EXTRA_DEMO, demo)
                .putExtra(EXTRA_CONTROL_EPOCH, expectedControlEpoch)
                .putExtra(EXTRA_JOIN_STARTED_AT, joinStartedAt)
            if (sessionStartedAt != null) intent.putExtra(EXTRA_SESSION_STARTED_AT, sessionStartedAt)
            context.startForegroundService(intent)
        }
        fun stop(context: Context) {
            invalidateJoinAuthorization()
            val current = active
            if (current != null) current.stopCall()
            else if (state.value.phase != VoiceState.Phase.IDLE) context.startService(Intent(context, VoiceCallService::class.java).setAction(ACTION_STOP))
        }
        fun stopIfChannel(context: Context, channelId: String) { if (state.value.belongsToChannel(channelId)) stop(context) }
        fun stopIfSpace(context: Context, spaceId: String) { if (state.value.belongsToSpace(spaceId)) stop(context) }
        fun clearError() { update { it.copy(error = null) } }
        /** Connection details sample while open, like web's 1 s stats timer. */
        fun refreshDiagnostics() {
            val service = active ?: return
            service.scope.launch {
                val (current, attempt) = service.currentCall() ?: return@launch
                if (state.value.phase == VoiceState.Phase.CONNECTED) service.sampleDiagnostics(current, attempt)
            }
        }
        /** Speak in the call's channel (docs/media.md "Space permissions"); without it calls stay muted. Set from the channel's bits. */
        @Volatile var speakAllowed: Boolean = true
            private set
        fun setSpeakAllowed(context: Context, allowed: Boolean) {
            if (speakAllowed == allowed) return
            speakAllowed = allowed
            // Lost mid-call: mute now.
            if (!allowed && active?.engine != null && !state.value.muted) context.startService(Intent(context, VoiceCallService::class.java).setAction(ACTION_MUTE))
        }
        fun toggleMute(context: Context) {
            // Without Speak, unmuting waits for the permission.
            if (!speakAllowed && state.value.muted) return
            if (active?.engine == null && state.value.phase.let { it == VoiceState.Phase.IDLE || it == VoiceState.Phase.FAILED }) return updatePrejoin { it.setMuted(!it.muted) }
            context.startService(Intent(context, VoiceCallService::class.java).setAction(ACTION_MUTE))
        }
        fun toggleDeafen(context: Context) {
            if (active?.engine == null && state.value.phase.let { it == VoiceState.Phase.IDLE || it == VoiceState.Phase.FAILED }) return updatePrejoin { it.setDeafened(!it.deafened) }
            context.startService(Intent(context, VoiceCallService::class.java).setAction(ACTION_DEAFEN))
        }
        private fun updatePrejoin(change: (VoiceMuteIntent) -> Unit) {
            val next = prejoin.copy().also(change)
            prejoin = next
            update { it.copy(muted = next.muted, deafened = next.deafened) }
        }
        fun selectRoute(context: Context, id: Int) { context.startService(Intent(context, VoiceCallService::class.java).setAction(ACTION_ROUTE).putExtra(EXTRA_ROUTE_ID, id)) }
        fun setOutputVolume(context: Context, value: Int, persist: Boolean = true) {
            val next = value.coerceIn(0, 200)
            if (persist) context.applicationContext.getSharedPreferences("audio", Context.MODE_PRIVATE).edit().putInt("outputVolume", next).apply()
            active?.engine?.setOutputVolume(next)
            update { it.copy(outputVolume = next) }
        }
        fun setInputGain(context: Context, value: Int, persist: Boolean = true) {
            val next = value.coerceIn(0, 200)
            if (persist) context.applicationContext.getSharedPreferences("audio", Context.MODE_PRIVATE).edit().putInt("inputGain", next).apply()
            active?.engine?.setInputGain(next)
            update { it.copy(inputGain = next) }
        }
        fun setProcessingStrength(context: Context, value: Int, persist: Boolean = true) {
            val next = value.coerceIn(0, 100)
            if (persist) context.applicationContext.getSharedPreferences("audio", Context.MODE_PRIVATE).edit().putInt("strength", next).apply()
            active?.engine?.setProcessingStrength(next)
            update { it.copy(processingStrength = next) }
        }
        private var comparisonEngine: VoiceEngine? = null
        private var comparisonAttempt: Long? = null
        internal fun canPreparePrejoinMicTest(): Boolean = state.value.phase == VoiceState.Phase.IDLE && active?.engine == null
        internal fun beginMicComparison(): MicComparisonBinding? {
            val service = active ?: return null
            val (current, attempt) = service.currentCall() ?: return null
            // A lost microphone has nothing to test; unmuting opens one first.
            if (state.value.phase != VoiceState.Phase.CONNECTED || state.value.microphoneLost || comparisonEngine != null) return null
            current.beginMicComparison()
            comparisonEngine = current
            comparisonAttempt = attempt
            update { it.copy(monitoring = true) }
            return MicComparisonBinding(service, attempt)
        }
        /** Records again within the same test; publication stays paused. */
        internal fun restartMicComparison(binding: MicComparisonBinding): Boolean {
            if (!comparisonContextMatches(binding.service, binding.attempt, active, comparisonAttempt) ||
                active?.engine !== comparisonEngine) return false
            comparisonEngine?.beginMicComparison()
            return comparisonEngine != null
        }
        internal fun micComparisonLevel(binding: MicComparisonBinding): Float =
            if (comparisonContextMatches(binding.service, binding.attempt, active, comparisonAttempt)) comparisonEngine?.micComparisonLevel() ?: 0f else 0f
        internal fun finishMicComparison(binding: MicComparisonBinding): MicComparison? =
            if (comparisonContextMatches(binding.service, binding.attempt, active, comparisonAttempt) &&
                active?.engine === comparisonEngine) comparisonEngine?.finishMicComparison() else null
        internal fun resumeMicPublication(binding: MicComparisonBinding) {
            if (!comparisonContextMatches(binding.service, binding.attempt, active, comparisonAttempt)) return
            val current = comparisonEngine
            comparisonEngine = null
            comparisonAttempt = null
            update { it.copy(monitoring = false) }
            if (active?.engine === current && active?.activeAttempt == binding.attempt) current?.resumeAfterMicComparison()
        }
        /** Shares the screen granted by Android's capture prompt, whose result is [projection]. */
        fun startScreenShare(projection: Intent) { active?.shareScreen(projection) }
        fun setStreamAllowed(allowed: Boolean) {
            if (state.value.streamAllowed == allowed) return
            update { it.copy(streamAllowed = allowed) }
            if (!allowed) stopScreenShare()
        }
        fun stopScreenShare() { active?.let { service -> service.currentCall()?.let { (current, attempt) -> service.endScreenShare(current, attempt, null) } } }
        fun confirmScreenShare() { active?.confirmShare() }
        /** Starts pulling [id]'s screen and its sound; [unwatchScreen] stops. */
        fun watchScreen(id: String) = watchChange(id, watch = true)
        fun unwatchScreen(id: String) = watchChange(id, watch = false)
        private fun watchChange(id: String, watch: Boolean) {
            val service = active ?: return
            service.scope.launch {
                val (current, attempt) = service.currentCall() ?: return@launch
                val pulled: (chat.caper.android.model.MediaSnapshot) -> Unit = { value -> service.scope.launch { service.participants(current, attempt, value) } }
                runCatching { if (watch) current.watchScreen(id, pulled) else current.unwatchScreen(id, pulled) }
                    .onSuccess { if (watch) service.schedulePullRetry(current, attempt) }
                    .onFailure { error ->
                        if (error is CancellationException) throw error
                        // A refused or dropped request leaves the call as it was; a failed negotiation does not.
                        if (error is IOException) service.commitCallResult(current, attempt) { it.copy(error = error.message ?: "That screen share could not be opened.") }
                        else service.failCall(current, error)
                    }
            }
        }
        /** [id]'s shared screen once its video arrives. */
        fun screenVideo(id: String): org.webrtc.VideoTrack? = active?.engine?.screenVideo(id)
        fun ownScreenVideo(): org.webrtc.VideoTrack? = active?.engine?.ownScreenVideo()
        fun setParticipantVolume(context: Context, id: String, value: Int) { context.startService(Intent(context, VoiceCallService::class.java).setAction(ACTION_PARTICIPANT_VOLUME).putExtra(EXTRA_PARTICIPANT_ID, id).putExtra(EXTRA_VOLUME, value)) }
        fun toggleParticipantMute(context: Context, id: String) { context.startService(Intent(context, VoiceCallService::class.java).setAction(ACTION_PARTICIPANT_MUTE).putExtra(EXTRA_PARTICIPANT_ID, id)) }
    }
}

internal fun VoiceState.belongsToChannel(id: String) = channelId == id && phase != VoiceState.Phase.IDLE
internal fun VoiceState.belongsToSpace(id: String) = spaceId == id && phase != VoiceState.Phase.IDLE
internal fun comparisonContextMatches(expectedService: Any, expectedAttempt: Long, service: Any?, attempt: Long?): Boolean =
    service === expectedService && attempt == expectedAttempt
internal fun callResultIsCurrent(expected: Any, current: Any?, attempt: Long, attempts: CallAttemptGate) =
    expected === current && attempts.isCurrent(attempt)
internal inline fun applyCurrentCallResult(expected: Any, current: Any?, attempt: Long, attempts: CallAttemptGate, block: () -> Unit) {
    if (callResultIsCurrent(expected, current, attempt, attempts)) block()
}

data class VoiceDiagnostics(
    val receivedBytes: Long,
    val receiveBitrate: Long,
    val sentBytes: Long,
    val sendBitrate: Long,
    val packetsLost: Long,
    val maxJitterMs: Long,
    val roundTripMs: Long,
    val route: String,
    val timing: JoinTiming? = null,
    val checks: String? = null,
)

internal fun transientVoiceControlError(error: Throwable): Boolean = when (error) {
    is ApiException -> error.code == "ice_restart_retry" || error.status == 408 || error.status == 429 ||
        (error.status >= 500 && error.code != "ice_restart_invalid")
    is IOException -> true
    else -> false
}

internal fun handleVoiceControlError(error: Throwable, terminal: () -> Unit, transient: () -> Unit) {
    if (error is CancellationException) throw error
    if (transientVoiceControlError(error)) transient() else terminal()
}
