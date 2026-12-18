package chat.caper.android.voice

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.projection.MediaProjection
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.util.Log
import chat.caper.android.data.CaperApi
import chat.caper.android.data.ApiException
import chat.caper.android.model.*
import java.util.concurrent.Executor
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.coroutines.cancellation.CancellationException
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import org.webrtc.*
import org.webrtc.audio.JavaAudioDeviceModule
import org.webrtc.SessionDescription as RtcSessionDescription

class VoiceEngine(
    context: Context,
    private val api: CaperApi,
    private val accountToken: String?,
    private val channelId: String,
    private val displayName: String,
    private val demo: Boolean = false,
    private val joinStartedAt: Long = System.currentTimeMillis(),
    private val onTransportState: (PeerConnection.PeerConnectionState) -> Unit = {},
    /**
     * Screen sharing changed outside a request: a watched share's video arrived or ended, or your
     * own share ended with [ended] as the reason to show.
     */
    private val onScreenChange: (ended: String?) -> Unit = {},
) {
    private val appContext = context.applicationContext
    private val lock = Mutex()
    private val resources = VoiceResourceGate()
    private val connected = AtomicBoolean(false)
    private val holdsEgl = AtomicBoolean(false)
    private var factory: PeerConnectionFactory? = null
    private var peer: PeerConnection? = null
    private lateinit var rtcConfiguration: PeerConnection.RTCConfiguration
    private var source: AudioSource? = null
    private var microphone: AudioTrack? = null
    private var capture: AudioCapture? = null
    /** When the input last delivered audio ([monotonicMs]); 0 until it has. */
    @Volatile private var capturedAt = 0L
    /** WebRTC's recorder did not start again after a loss; see [reopenCapture]. */
    @Volatile private var captureUnusable = false
    private val audioPreferences = appContext.getSharedPreferences("audio", Context.MODE_PRIVATE)
    private var mediaToken: String? = null
    private var selfId: String? = null
    private val remoteLock = Any()
    private val subscriptions = mutableMapOf<String, String>()
    private val participantForTrack = mutableMapOf<String, String>()
    private val remoteAudio = mutableSetOf<AudioTrack>()
    private val remoteAudioByMid = mutableMapOf<String, MutableSet<AudioTrack>>()
    private val remoteAudioByParticipant = mutableMapOf<String, MutableSet<AudioTrack>>()
    private val remoteParticipantForAudio = mutableMapOf<AudioTrack, String>()
    /** Each listed track's kind: microphone, screen or screenAudio. */
    private val kindForTrack = mutableMapOf<String, String>()
    /** Cached microphone subscription MID -> participant ID map, rebuilt under [remoteLock]. */
    @Volatile private var cachedParticipantByMid: Map<String, String> = emptyMap()
    /** Watched shares' video, by subscription MID. */
    private val remoteVideoByMid = mutableMapOf<String, VideoTrack>()
    /** What this call may share ([JoinResponse.screenShare]); null from APIs without sharing. */
    @Volatile var screenShareSettings: ScreenShareSettings? = null
        private set
    /** Participants whose share this device pulls; changed under [lock]. */
    @Volatile var watching: Set<String> = emptySet()
        private set
    /** The last roster, so Watch can pull a share without waiting for the next one. */
    private var lastSnapshot: MediaSnapshot? = null
    private var share: LocalShare? = null
    /** Your screen share: null, starting (false) or live (true). */
    val screenSharePublished: Boolean? get() = share?.published
    // Written under remoteLock; onTrack reads it on WebRTC's signaling thread, which never takes that lock.
    @Volatile private var peerDisposing = false
    /** Maps new remote tracks off WebRTC's signaling thread ([onRemoteTrack]); its one thread ends when idle. */
    private val remoteTracks = ThreadPoolExecutor(0, 1, 1, TimeUnit.SECONDS, LinkedBlockingQueue()) { task ->
        Thread(task, "caper-voice-tracks").apply { isDaemon = true }
    }
    private val participantVolumes = mutableMapOf<String, Int>()
    private val locallyMutedParticipants = mutableSetOf<String>()
    private var outputVolume = audioPreferences.getInt("outputVolume", 100).coerceIn(0, 200)
    private val localMute = VoiceLocalMute(lock, { syncStateLocked() }) { muted, _ ->
        resources.use {
            capture?.publication(connected.get() && !muted)
            microphone?.setEnabled(connected.get() && !muted && capture?.isTesting != true)
        }
        applyRemoteAudioPreferences()
    }
    private var previousStats: Triple<Long, Long, Long>? = null
    /** Measured once per join; see [JoinTiming]. */
    @Volatile private var joinTiming: JoinTiming? = null
    @Volatile private var checks: String? = null
    @Volatile private var iceConnectedAt: Long? = null
    private val connectionState = MutableStateFlow(PeerConnection.PeerConnectionState.NEW)
    private var turn: TurnGeneration? = null
    private var stateSequence = 0L
    private var snapshotRevision: Long? = null
    private val restarts = IceRestartLedger()
    val muted get() = localMute.muted
    val deafened get() = localMute.deafened

    internal fun copyAudioIntentFrom(previous: VoiceEngine) { localMute.copyFrom(previous.localMute) }
    /** The mute and deafen chosen before joining, as web carries them into the call. */
    internal fun presetAudioIntent(intent: VoiceMuteIntent) { localMute.preset(intent) }
    internal fun audioIntent(): VoiceMuteIntent = localMute.snapshot()
    fun setInputGain(value: Int) { capture?.gain(value) }
    fun setProcessingStrength(value: Int) { capture?.processingStrength(value) }
    fun processingReport(): LongArray = capture?.report() ?: longArrayOf()
    fun invalidateCapture() { localMute.withCurrent { muted ->
        // Device callbacks can race a failing join's teardown; a closed call has nothing to gate.
        if (resources.isOpen) runCatching { resources.use { capture?.publication(connected.get() && !muted) } }
    } }
    fun beginMicComparison() { if (resources.isOpen) resources.use {
        capture?.beginComparison()
        microphone?.setEnabled(false)
    } }
    fun micComparisonLevel(): Float = if (resources.isOpen) runCatching { resources.use { capture?.inputLevel } }.getOrNull() ?: 0f else 0f
    internal fun finishMicComparison(): MicComparison? = if (!resources.isOpen) null else runCatching { resources.use {
        capture?.endComparison()
    } }.getOrNull()
    fun resumeAfterMicComparison() { localMute.withCurrent { muted ->
        resources.use {
            capture?.resumePublication()
            capture?.publication(connected.get() && !muted)
            microphone?.setEnabled(connected.get() && !muted)
        }
    } }

    suspend fun connect(onParticipants: (MediaSnapshot) -> Unit) = withContext(Dispatchers.IO) {
        val started = monotonicMs()
        try {
            // Model copy/warmup can take seconds and must not hold the resource
            // gate needed by synchronous stop on Main.
            val processor = AudioCapture.prepare(appContext)
            try { resources.use {
                PeerConnectionFactory.initialize(
                    PeerConnectionFactory.InitializationOptions.builder(appContext).createInitializationOptions(),
                )
                processor.gain(audioPreferences.getInt("inputGain", 100))
                processor.processingStrength(audioPreferences.getInt("strength", 25))
                capture = processor
                // Caper runs DPDFNet-8/RNNoise in AudioCapture; disable redundant
                // hardware noise suppression in the audio module.
                val audioModule = JavaAudioDeviceModule.builder(appContext)
                    .setInputSampleRate(48000)
                    .setUseHardwareNoiseSuppressor(false)
                    .setAudioBufferCallback { buffer, format, channels, rate, read, time ->
                        // Runs on WebRTC's capture thread: a throw here aborts the app,
                        // so fail closed to silence instead.
                        if (read > 0) capturedAt = monotonicMs()
                        try { processor.onBuffer(buffer, format, channels, rate, read) }
                        catch (error: Throwable) {
                            Log.e("CaperVoice", "Capture processing failed", error)
                            for (index in 0 until buffer.capacity()) buffer.put(index, 0)
                        }
                        time
                    }.createAudioDeviceModule()
                // Screens travel as video; without EGL the call stays audio-only and cannot share or watch.
                val acquiredEgl = if (holdsEgl.compareAndSet(false, true)) {
                    ScreenVideo.acquire().also { if (it == null) holdsEgl.set(false) }
                } else ScreenVideo.egl
                val egl = acquiredEgl?.eglBaseContext
                try {
                    factory = PeerConnectionFactory.builder().setAudioDeviceModule(audioModule).apply {
                        if (egl != null) {
                            setVideoEncoderFactory(DefaultVideoEncoderFactory(egl, true, true))
                            setVideoDecoderFactory(DefaultVideoDecoderFactory(egl))
                        }
                    }.createPeerConnectionFactory()
                }
                finally { audioModule.release() }
            } } catch (error: Throwable) {
                if (capture !== processor) processor.close()
                if (factory == null && holdsEgl.compareAndSet(true, false)) ScreenVideo.release()
                throw error
            }
            // A canceled HTTP join can have committed at the server without
            // delivering its token. Wait for the bounded call to finish, then
            // either publish the token or leave it after a local stop.
            val sessionStarted = monotonicMs()
            val joined: JoinResponse? = withContext(NonCancellable) {
                val result: JoinResponse = media("join", buildJsonObject { put("name", displayName); put("muted", muted); put("deafened", deafened); put("joinStartedAt", joinStartedAt) })
                if (resources.acceptToken(result.token) { mediaToken = it; selfId = result.id; turn = result.turn
                        screenShareSettings = result.screenShare?.takeIf { ScreenVideo.egl != null } }) result
                else {
                    // Stop preceded response: closeLocal never saw this token.
                    leave(result.token)
                    null
                }
            }
            if (joined == null) return@withContext
            val servers = joined.iceServers.map { server ->
                PeerConnection.IceServer.builder(server.urls)
                    .apply { if (server.username != null) setUsername(server.username); if (server.credential != null) setPassword(server.credential) }
                    .createIceServer()
            }
            val (current, transceiver) = resources.use {
                rtcConfiguration = PeerConnection.RTCConfiguration(servers).apply {
                    // Web: bundlePolicy "max-bundle"; every SFU pull shares one transport.
                    bundlePolicy = PeerConnection.BundlePolicy.MAXBUNDLE
                }
                val connection = factory!!.createPeerConnection(rtcConfiguration, observer)
                    ?: error("Couldn’t connect to the call. Try again.")
                peer = connection
                // Disable redundant WebRTC software NS; DPDFNet-8/RNNoise already runs in AudioCapture.
                val audioConstraints = MediaConstraints().apply {
                    optional.add(MediaConstraints.KeyValuePair("googNoiseSuppression", "false"))
                    optional.add(MediaConstraints.KeyValuePair("googNoiseSuppression2", "false"))
                }
                source = factory!!.createAudioSource(audioConstraints)
                // Capture begins silent and stays disabled until connected.
                microphone = factory!!.createAudioTrack("caper-microphone", source).apply { setEnabled(false) }
                connection to connection.addTransceiver(
                    microphone,
                    RtpTransceiver.RtpTransceiverInit(RtpTransceiver.RtpTransceiverDirection.SEND_ONLY, listOf("caper")),
                )
            }
            current.setLocalDescriptionAwait(current.createOfferAwait(resources), resources)
            val mid = resources.use { transceiver.mid ?: error("WebRTC did not assign a microphone MID.") }
            val localSdp = current.currentLocalSdp(RtcSessionDescription.Type.OFFER, resources)
            val published: SignalResponse = media(
                "publish",
                buildJsonObject {
                    put("kind", "microphone"); put("mid", mid)
                    putJsonObject("sessionDescription") { put("type", "offer"); put("sdp", localSdp) }
                }, joined.token,
            )
            val answer = published.sessionDescription ?: error("Couldn’t connect to the call. Try again.")
            current.setRemoteDescriptionAwait(RtcSessionDescription(RtcSessionDescription.Type.ANSWER, answer.sdp), resources)
            val signaled = monotonicMs()
            withTimeout(20_000) {
                connectionState.first { it == PeerConnection.PeerConnectionState.CONNECTED || it == PeerConnection.PeerConnectionState.FAILED }
            }
            check(connectionState.value == PeerConnection.PeerConnectionState.CONNECTED) { "Couldn’t connect to the call. Try again." }
            val transportConnected = monotonicMs()
            // The SFU session must be connected before requesting remote tracks.
            reconcile(onParticipants)
            val rostered = monotonicMs()
            lock.withLock {
                localMute.withCurrent { currentMute ->
                    resources.use {
                        connected.set(true)
                        capture?.publication(!currentMute)
                        microphone?.setEnabled(!currentMute)
                    }
                }
                syncStateLocked()
            }
            joinTiming = JoinTiming(
                joinedMs = monotonicMs() - started,
                sessionMs = signaled - sessionStarted,
                transportMs = transportConnected - signaled,
                iceMs = iceConnectedAt?.let { (it - signaled).coerceIn(0, transportConnected - signaled) },
                rosterMs = rostered - transportConnected,
            )
        } catch (error: Throwable) {
            withContext(NonCancellable) {
                if (withTimeoutOrNull(3_000) { disconnect() } == null) closeLocal()
            }
            throw error
        }
    }

    suspend fun heartbeat(onParticipants: (MediaSnapshot) -> Unit) = lock.withLock {
        // A heartbeat that lands during a transport blip waits for recovery;
        // throwing here ended the whole call.
        if (connectionState.value != PeerConnection.PeerConnectionState.CONNECTED) return@withLock
        reconcile(onParticipants)
    }

    private suspend fun reconcile(onParticipants: (MediaSnapshot) -> Unit) {
        val token = mediaToken ?: return
        val snapshot: MediaSnapshot = media("snapshot", mediaToken = token)
        reconcile(snapshot, onParticipants, token)
    }

    suspend fun applySnapshot(snapshot: MediaSnapshot, onParticipants: (MediaSnapshot) -> Unit) = lock.withLock {
        reconcile(snapshot, onParticipants, mediaToken ?: return@withLock)
    }

    /**
     * [roster] is false when Watch or Stop watching re-applies the last roster: only the pulls
     * change, and your own share is checked against fresh rosters only.
     */
    private suspend fun reconcile(snapshot: MediaSnapshot, onParticipants: (MediaSnapshot) -> Unit, token: String, roster: Boolean = true) {
        check(resources.isOpen) { "Voice call ended." }
        // HTTP lease refreshes and gateway events share one per-engine cursor.
        // Equal snapshots still retry tracks that were not ready at the SFU.
        snapshotRevision?.let { latest ->
            if (snapshot.revision == null || snapshot.revision < latest) return
        }
        snapshotRevision = snapshot.revision
        lastSnapshot = snapshot
        onParticipants(snapshot)
        synchronized(remoteLock) {
            check(resources.isOpen) { "Voice call ended." }
            participantForTrack.clear()
            kindForTrack.clear()
            snapshot.participants.forEach { participant -> participant.tracks.forEach {
                participantForTrack[it.id] = participant.id
                kindForTrack[it.id] = it.kind
            } }
            subscriptions.forEach { (trackId, mid) -> associateRemoteLocked(trackId, mid) }
            rebuildParticipantByMidLocked()
        }
        if (roster) reconcileScreenShare(snapshot, token)
        // A share that ended is not watched again when its sharer shares later.
        val sharers = snapshot.participants.filter { person -> person.tracks.any { it.kind == "screen" } }.map { it.id }.toSet()
        if (!sharers.containsAll(watching)) {
            watching = watching intersect sharers
            onScreenChange(null)
        }
        // Every microphone plays at once; a share only for someone who opens it.
        val wanted = snapshot.participants
            .filter { it.id != selfId }
            .flatMap { person -> person.tracks.filter { it.kind == "microphone" || person.id in watching } }
            .map { it.id }
            .toSet()
        val currentSubscriptions = synchronized(remoteLock) { subscriptions.toMap() }
        for ((track, mid) in currentSubscriptions) {
            if (track !in wanted) {
                closeDepartedSubscription(
                    silence = { synchronized(remoteLock) { if (resources.isOpen) silenceSubscriptionLocked(mid) } },
                    close = { media<Unit>("close", buildJsonObject { put("mid", mid) }, token) },
                    forget = { synchronized(remoteLock) { if (resources.isOpen) removeSubscriptionLocked(track, mid) } },
                )
            }
        }
        val subscribedTracks = synchronized(remoteLock) { subscriptions.keys.toSet() }
        var unavailable = false
        for (track in wanted - subscribedTracks) if (!subscribe(track, token)) unavailable = true
        hasUnavailableTracks = unavailable
    }

    /** A listed track the SFU could not pull yet (web: retried on PULL_RETRY_DELAYS_MS). */
    @Volatile var hasUnavailableTracks = false
        private set

    /** Re-read the roster to pull tracks that were not ready at the last reconcile. */
    suspend fun retryUnavailable(onParticipants: (MediaSnapshot) -> Unit) = lock.withLock {
        if (hasUnavailableTracks && resources.isOpen) reconcile(onParticipants)
    }

    fun eventToken(): String? = resources.use { mediaToken }
    fun selfParticipantId(): String? = selfId

    /** False when the source is listed but not pullable yet (track_gone). */
    private suspend fun subscribe(trackId: String, token: String): Boolean {
        val response: SignalResponse = try {
            media("subscribe", buildJsonObject { put("trackId", trackId) }, token)
        } catch (error: ApiException) {
            // A newcomer's track is listed at publication but pullable only once its media flows.
            if (departedTrack(error)) return false
            // Another negotiation (an ICE restart for TURN renewal) or explicit
            // pre-mutation API drain; pull this track on the next retry.
            if (error.status == 409 || (error.status == 503 && error.code == "api_draining")) return false
            throw error
        }
        val mid = subscriptionMid(response)
        synchronized(remoteLock) {
            check(resources.isOpen) { "Voice call ended during subscription." }
            subscriptions[trackId] = mid
            associateRemoteLocked(trackId, mid)
            rebuildParticipantByMidLocked()
        }
        response.sessionDescription?.let { offer ->
            val current = resources.use { peer ?: error("Voice transport is unavailable.") }
            current.setRemoteDescriptionAwait(RtcSessionDescription(RtcSessionDescription.Type.OFFER, offer.sdp), resources)
            current.setLocalDescriptionAwait(current.createAnswerAwait(resources), resources)
            val localSdp = current.currentLocalSdp(RtcSessionDescription.Type.ANSWER, resources)
            media<Unit>(
                "negotiate",
                buildJsonObject { putJsonObject("sessionDescription") { put("type", "answer"); put("sdp", localSdp) } }, token,
            )
        }
        return true
    }

    /**
     * Shares the screen Android's capture prompt granted ([projection], its result data) at
     * [width]×[height], without sound: this WebRTC build feeds every local audio track from the
     * microphone, so the screen's sound could not travel as its own track. [onProjectionStopped]
     * runs when Android ends the capture (the system's Stop sharing, or another app capturing).
     * A refused share (limit, permission) is rolled back without touching the microphone; any
     * other failure leaves the server without this participant, as a failed publication does.
     */
    suspend fun startScreenShare(projection: Intent, width: Int, height: Int, onProjectionStopped: () -> Unit) = lock.withLock {
        val settings = screenShareSettings ?: throw ScreenShareRefused("This phone can’t share its screen.")
        if (settings.maxShares == 0) throw ScreenShareRefused("Screen sharing is turned off.")
        check(connected.get()) { "Voice is not connected." }
        if (share != null) return@withLock
        val token = mediaToken ?: error("Not connected to the call.")
        val local = resources.use {
            val egl = ScreenVideo.egl ?: throw ScreenShareRefused("This phone can’t share its screen.")
            val currentFactory = factory ?: error("Voice transport is unavailable.")
            val helper = SurfaceTextureHelper.create("caper-screen", egl.eglBaseContext) ?: throw ScreenShareRefused("This phone can’t share its screen.")
            var videoSource: org.webrtc.VideoSource? = null
            var track: org.webrtc.VideoTrack? = null
            var capturer: ScreenCapturerAndroid? = null
            val created = try {
                videoSource = currentFactory.createVideoSource(true)
                capturer = ScreenCapturerAndroid(projection, object : MediaProjection.Callback() {
                    override fun onStop() = guardCallback { onProjectionStopped() }
                })
                track = currentFactory.createVideoTrack("caper-screen", videoSource)
                LocalShare(capturer, helper, videoSource, track)
            } catch (error: Throwable) {
                runCatching { capturer?.dispose() }
                runCatching { track?.dispose() }
                runCatching { videoSource?.dispose() }
                runCatching { helper.dispose() }
                throw error
            }
            share = created
            try {
                created.capturer.initialize(helper, appContext, created.source.capturerObserver)
                created.capturer.startCapture(width, height, settings.maxFrameRate)
                val encoding = RtpParameters.Encoding(null, true, null).apply {
                    maxBitrateBps = settings.maxBitrateKbps * 1000
                    maxFramerate = settings.maxFrameRate
                    scaleResolutionDownBy = 1.0
                }
                created.transceiver = peer!!.addTransceiver(created.track, RtpTransceiver.RtpTransceiverInit(
                    RtpTransceiver.RtpTransceiverDirection.SEND_ONLY, listOf("caper-screen"), listOf(encoding),
                ))
                // Prefer preserving resolution over frame rate so shared text stays legible.
                created.transceiver?.sender?.let { sender ->
                    val params = sender.parameters
                    params.degradationPreference = RtpParameters.DegradationPreference.MAINTAIN_RESOLUTION
                    sender.setParameters(params)
                }
            } catch (error: Throwable) {
                endShareLocked()
                throw error
            }
            created
        }
        try {
            val current = resources.use { peer ?: error("Voice transport is unavailable.") }
            current.setLocalDescriptionAwait(current.createOfferAwait(resources), resources)
            val mid = resources.use { local.transceiver?.mid } ?: error("WebRTC did not assign a screen MID.")
            val offer = current.currentLocalSdp(RtcSessionDescription.Type.OFFER, resources)
            val response: SignalResponse = try {
                media("share", buildJsonObject {
                    put("mid", mid)
                    putJsonObject("sessionDescription") { put("type", "offer"); put("sdp", offer) }
                }, token)
            } catch (error: ApiException) {
                // Refused before reaching the provider: the offer was never answered.
                if (shareRefused(error)) runCatching {
                    current.setLocalDescriptionAwait(RtcSessionDescription(RtcSessionDescription.Type.ROLLBACK, ""), resources)
                }
                throw error
            }
            val answer = response.sessionDescription ?: error("Couldn’t start screen sharing. Try again.")
            current.setRemoteDescriptionAwait(RtcSessionDescription(RtcSessionDescription.Type.ANSWER, answer.sdp), resources)
            if (share !== local) return@withLock
            local.published = true
            local.publishedAt = monotonicMs()
        } catch (error: Throwable) {
            if (share === local && resources.isOpen) runCatching { resources.use { endShareLocked(stopTransceiver = error is ApiException && shareRefused(error)) } }
            throw error
        }
    }

    /** Stops your share; the call and microphone carry on. A lost stop is asked again by the next roster. */
    suspend fun stopScreenShare() = lock.withLock {
        val published = resources.use { endShareLocked() }?.published ?: return@withLock
        val token = mediaToken ?: return@withLock
        if (published) try { media<Unit>("share-stop", mediaToken = token) } catch (error: Throwable) {
            if (error is CancellationException || !transientVoiceControlError(error)) throw error
        }
    }

    /** Answers "Still sharing?": the share runs another check period. */
    suspend fun confirmScreenShare() {
        val current = share ?: return
        if (!current.published) return
        val token = mediaToken ?: return
        for (attempt in 0..4) {
            try {
                media<Unit>("share-confirm", mediaToken = token)
                return
            } catch (error: Throwable) {
                if (error is CancellationException) throw error
                if (attempt >= 4 || !transientVoiceControlError(error) || share !== current) throw error
                delay(1_000L shl attempt)
            }
        }
    }

    /** Starts pulling [participantId]'s share (video, and sound when it has some). */
    suspend fun watchScreen(participantId: String, onParticipants: (MediaSnapshot) -> Unit) = lock.withLock {
        val snapshot = lastSnapshot ?: return@withLock
        val token = mediaToken ?: return@withLock
        if (participantId == selfId || snapshot.participants.none { it.id == participantId && it.sharingScreen }) return@withLock
        watching = watching + participantId
        onScreenChange(null)
        try { reconcile(snapshot, onParticipants, token, roster = false) } catch (error: Throwable) {
            watching = watching - participantId
            onScreenChange(null)
            throw error
        }
    }

    /** Stops pulling [participantId]'s share. */
    suspend fun unwatchScreen(participantId: String, onParticipants: (MediaSnapshot) -> Unit) = lock.withLock {
        if (participantId !in watching) return@withLock
        watching = watching - participantId
        onScreenChange(null)
        reconcile(lastSnapshot ?: return@withLock, onParticipants, mediaToken ?: return@withLock, roster = false)
    }

    /** The screen turned: keep capturing it whole at the new size. */
    fun resizeScreenShare(width: Int, height: Int) {
        val settings = screenShareSettings ?: return
        if (resources.isOpen) runCatching { resources.use { share?.capturer?.changeCaptureFormat(width, height, settings.maxFrameRate) } }
    }

    /** Keeps your share and the roster in agreement after missed responses. */
    private suspend fun reconcileScreenShare(snapshot: MediaSnapshot, token: String) {
        val listed = snapshot.participants.firstOrNull { it.id == selfId }?.tracks?.any { it.kind == "screen" } == true
        val current = share
        if (listed && current == null) {
            // A stop whose response was lost.
            runCatching { media<Unit>("share-stop", mediaToken = token) }.onFailure { if (it is CancellationException) throw it }
        } else if (!listed && current?.published == true && monotonicMs() - current.publishedAt > SHARE_ROSTER_GRACE_MS) {
            // A roster sent just before the share committed can arrive after it; this one is newer.
            resources.use { endShareLocked() }
            onScreenChange("Your screen share ended.")
        }
    }

    /**
     * Stops capture and retires the share's sender without renegotiating: the server closed its
     * MID, so later offers list it inactive, never sending. [stopTransceiver] drops a sender whose
     * offer was rolled back instead.
     */
    private fun endShareLocked(stopTransceiver: Boolean = false): LocalShare? {
        val current = share ?: return null
        share = null
        runCatching { current.capturer.stopCapture() }
        runCatching { current.capturer.dispose() }
        current.transceiver?.let { transceiver ->
            runCatching { transceiver.sender.setTrack(null, false) }
            runCatching { if (stopTransceiver) transceiver.stopStandard() else transceiver.setDirection(RtpTransceiver.RtpTransceiverDirection.INACTIVE) }
        }
        runCatching { current.track.dispose() }
        runCatching { current.source.dispose() }
        runCatching { current.helper.dispose() }
        return current
    }

    suspend fun setMuted(value: Boolean, onLocalApplied: () -> Unit = {}) = localMute.setMuted(value, onLocalApplied)

    suspend fun setDeafened(value: Boolean, onLocalApplied: () -> Unit = {}) = localMute.setDeafened(value, onLocalApplied)

    /**
     * The connected call's input, which had been delivering audio, stopped. Android moves capture
     * to another input by itself when one is unplugged, so this is an input that is gone with
     * none to take over, or a capture that failed.
     */
    fun captureStalled(): Boolean = capturedAt.let { it != 0L && connected.get() && MicrophoneRecovery.stalled(it, monotonicMs()) }

    /**
     * Closes the input and opens the system's current one for the same publication; false (left
     * closed) when there is none or no audio arrives from it. WebRTC's recorder cannot be started
     * again after a start of its own failed (it rejects or aborts on the next one), so it is only
     * started when an input opens right now, and never again in this call once that still failed.
     */
    suspend fun reopenCapture(): Boolean = withContext(Dispatchers.IO) {
        if (captureUnusable) return@withContext false
        val before = capturedAt
        setRecording(false)
        if (!inputOpens()) return@withContext false
        setRecording(true)
        val reopened = withTimeoutOrNull(MicrophoneRecovery.REOPEN_WAIT_MS) { while (capturedAt == before) delay(20) } != null
        if (!reopened) {
            setRecording(false)
            captureUnusable = true
        }
        reopened
    }

    /** Stops reading a lost input; the publication stays for [reopenCapture]. */
    suspend fun closeCapture() = withContext(Dispatchers.IO) { setRecording(false) }

    private fun setRecording(enabled: Boolean) {
        if (resources.isOpen) runCatching { resources.use { peer?.setAudioRecording(enabled) } }
    }

    /** Whether the system has an input for the call's capture (WebRTC's source and format) now. */
    private fun inputOpens(): Boolean {
        if (appContext.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) return false
        var record: AudioRecord? = null
        return try {
            val size = AudioRecord.getMinBufferSize(48000, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
            record = AudioRecord.Builder().setAudioSource(MediaRecorder.AudioSource.VOICE_COMMUNICATION)
                .setAudioFormat(AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT).setSampleRate(48000).setChannelMask(AudioFormat.CHANNEL_IN_MONO).build())
                .setBufferSizeInBytes(size.coerceAtLeast(48000 / 5 * 2)).build()
            record.startRecording()
            record.recordingState == AudioRecord.RECORDSTATE_RECORDING
        } catch (error: Throwable) {
            Log.w("CaperVoice", "No microphone could be opened", error)
            false
        } finally {
            runCatching { record?.release() }
        }
    }

    /** Mutes for a lost input, reported like any mute; undeafening leaves it muted. */
    suspend fun muteLostMicrophone(onLocalApplied: () -> Unit = {}) = localMute.muteLostMicrophone(onLocalApplied)

    fun setOutputVolume(value: Int) = synchronized(remoteLock) {
        outputVolume = value.coerceIn(0, 200)
        applyRemoteAudioPreferencesLocked()
    }

    suspend fun setParticipantVolume(id: String, value: Int) = lock.withLock {
        synchronized(remoteLock) {
            participantVolumes[id] = value.coerceIn(0, 200)
            applyRemoteAudioPreferencesLocked(id)
        }
    }

    suspend fun setParticipantLocallyMuted(id: String, value: Boolean) = lock.withLock {
        synchronized(remoteLock) {
            if (value) locallyMutedParticipants += id else locallyMutedParticipants -= id
            applyRemoteAudioPreferencesLocked(id)
        }
    }

    private fun applyRemoteAudioPreferences(onlyParticipant: String? = null) {
        synchronized(remoteLock) { applyRemoteAudioPreferencesLocked(onlyParticipant) }
    }

    private fun applyRemoteAudioPreferencesLocked(onlyParticipant: String? = null) {
        remoteAudioByParticipant.forEach { (participant, tracks) ->
            if (onlyParticipant == null || onlyParticipant == participant) {
                val preference = remoteAudioPreference(
                    mapped = true,
                    deafened = deafened,
                    locallyMuted = participant in locallyMutedParticipants,
                    outputVolume = outputVolume,
                    participantVolume = participantVolumes[participant] ?: 100,
                )
                tracks.forEach { track ->
                    track.setVolume(preference.gain)
                    track.setEnabled(preference.enabled)
                }
            }
        }
    }

    /** Audio levels by participant: inbound-rtp through the subscription MID, media-source for this microphone. */
    suspend fun audioLevels(): Map<String, Double> {
        // Snapshot reference read without waiting for remoteLock ([onRemoteTrack]).
        val participantByMid = cachedParticipantByMid
        return kotlinx.coroutines.suspendCancellableCoroutine { continuation -> resources.use {
            val current = peer ?: error("Voice transport is unavailable.")
            current.getStats { report -> guardCallback(continuation) {
                if (!resources.isOpen) {
                    if (continuation.isActive) continuation.resumeWithException(CancellationException("Voice call ended."))
                    return@guardCallback
                }
                val levels = mutableMapOf<String, Double>()
                for (stat in report.statsMap.values) {
                    if (stat.members["kind"] != "audio") continue
                    val level = (stat.members["audioLevel"] as? Number)?.toDouble()?.takeIf { it.isFinite() } ?: continue
                    val id = when (stat.type) {
                        "inbound-rtp" -> participantByMid[stat.members["mid"] as? String]
                        "media-source" -> selfId
                        else -> null
                    } ?: continue
                    levels[id] = maxOf(levels[id] ?: 0.0, level)
                }
                if (continuation.isActive) continuation.resume(levels)
            } }
        } }
    }

    suspend fun diagnostics(): VoiceDiagnostics = kotlinx.coroutines.suspendCancellableCoroutine { continuation ->
        resources.use {
            val current = peer ?: error("Voice transport is unavailable.")
            current.getStats { report -> guardCallback(continuation) {
            if (!resources.isOpen) {
                if (continuation.isActive) continuation.resumeWithException(CancellationException("Voice call ended."))
                return@guardCallback
            }
            val stats = report.statsMap.values
            fun numbers(type: String, key: String) = stats.filter { it.type == type }.mapNotNull { (it.members[key] as? Number)?.toLong() }
            val received = numbers("inbound-rtp", "bytesReceived").sum()
            val sent = numbers("outbound-rtp", "bytesSent").sum()
            val lost = numbers("inbound-rtp", "packetsLost").sum()
            val jitter = stats.filter { it.type == "inbound-rtp" }.mapNotNull { (it.members["jitter"] as? Number)?.toDouble() }.maxOrNull()?.times(1_000)?.toLong() ?: 0
            val rtt = stats.flatMap { stat -> listOf("roundTripTime", "currentRoundTripTime").mapNotNull { (stat.members[it] as? Number)?.toDouble() } }.maxOrNull()?.times(1_000)?.toLong() ?: 0
            val selected = stats.firstOrNull { it.type == "candidate-pair" && (it.members["selected"] == true || it.members["nominated"] == true) }
            // Web: checks on the selected pair, first sampled after joining.
            val sentChecks = selected?.members?.get("requestsSent") as? Number
            if (joinTiming != null && checks == null && selected != null && sentChecks != null) {
                checks = "${sentChecks.toLong()} sent · ${(selected.members["responsesReceived"] as? Number)?.toLong() ?: 0} answered"
            }
            val localId = selected?.members?.get("localCandidateId") as? String
            val route = when (stats.firstOrNull { it.id == localId }?.members?.get("candidateType")) { "relay" -> "relay"; null -> "unknown"; else -> "direct" }
            val now = (report.timestampUs / 1_000).toLong()
            val previous = previousStats
            val elapsed = previous?.let { (now - it.first).coerceAtLeast(1) }
            previousStats = Triple(now, received, sent)
            val receiveRate = if (previous == null || elapsed == null) 0 else ((received - previous.second).coerceAtLeast(0) * 8_000 / elapsed)
            val sendRate = if (previous == null || elapsed == null) 0 else ((sent - previous.third).coerceAtLeast(0) * 8_000 / elapsed)
            if (continuation.isActive) continuation.resume(VoiceDiagnostics(received, receiveRate, sent, sendRate, lost, jitter, rtt, route, joinTiming, checks))
            } }
        }
    }

    private suspend fun syncStateLocked() {
        val token = mediaToken ?: return
        val sequence = ++stateSequence
        media<Unit>(
            "state",
            buildJsonObject { put("muted", muted); put("deafened", deafened); put("sequence", sequence) }, token,
        )
    }

    suspend fun refreshTurn(): Long? = lock.withLock {
        val old = turn ?: return null
        val response: TurnResponse = media(
            "turn", buildJsonObject { put("generation", old.generation) }, mediaToken ?: return null,
        )
        val servers = response.iceServers.map { server ->
            PeerConnection.IceServer.builder(server.urls)
                .apply { if (server.username != null) setUsername(server.username); if (server.credential != null) setPassword(server.credential) }
                .createIceServer()
        }
        resources.use {
            rtcConfiguration.iceServers = servers
            check(peer?.setConfiguration(rtcConfiguration) == true) { "Couldn’t keep the call connected. Join again." }
        }
        withTimeout(20_000) {
            restarts.pending?.let { restartIceLocked(it.generation) }
            if (response.turn.generation != old.generation) restartIceLocked(response.turn.generation)
        }
        turn = response.turn
        return response.turn.refreshAfterMs
    }

    fun turnRefreshAfterMs(): Long? = turn?.refreshAfterMs

    suspend fun recoverIce() = lock.withLock {
        check(resources.isOpen) { "Voice call ended." }
        if (connectionState.value == PeerConnection.PeerConnectionState.CONNECTED && restarts.pending == null) return@withLock
        restartIceLocked(restarts.pending?.generation ?: requireNotNull(turn).generation)
    }

    private suspend fun restartIceLocked(generation: String) {
        val current = resources.use { peer ?: error("Voice transport is unavailable.") }
        val token = resources.use { mediaToken ?: error("Not connected to the call.") }
        val pending = restarts.pending ?: run {
            resources.use { current.restartIce() }
            current.setLocalDescriptionAwait(current.createOfferAwait(resources), resources)
            restarts.stage(generation, current.currentLocalSdp(RtcSessionDescription.Type.OFFER, resources))
        }
        check(pending.generation == generation) { "Previous ICE restart must be acknowledged first." }
        if (!pending.answerApplied) {
            val answerSdp = pending.answerSdp ?: run {
                val response: SignalResponse = retryIceRequest { media("restart-ice", pending.offer(), token) }
                val answer = response.sessionDescription ?: error("Couldn’t reconnect the call.")
                restarts.recordAnswer(pending, answer.sdp)
                answer.sdp
            }
            // A canceled WebRTC callback may still have applied the answer.
            // Never replace the pending offer or apply the same answer twice.
            if (resources.use { current.remoteDescription?.description } != answerSdp) {
                current.setRemoteDescriptionAwait(RtcSessionDescription(RtcSessionDescription.Type.ANSWER, answerSdp), resources)
            }
            restarts.answerApplied(pending)
        }
        retryIceRequest<Unit> { media("restart-ice-ack", pending.ack(), token) }
        restarts.acknowledged(pending)
    }

    private suspend fun <T> retryIceRequest(block: suspend () -> T): T {
        val waits = longArrayOf(1_000, 2_000, 4_000, 8_000, 15_000, 30_000)
        var attempt = 0
        while (true) {
            try { return block() } catch (error: Throwable) {
                if (error is CancellationException) throw error
                if (!retryableIceRestart(error)) throw error
                delay(waits[attempt.coerceAtMost(waits.lastIndex)])
                attempt++
            }
        }
    }

    suspend fun disconnect() {
        val token = closeLocal()
        leave(token)
    }

    @Synchronized fun closeLocal(): String? {
        var token: String? = null
        resources.close {
            connected.set(false)
            capture?.publication(false)
            token = mediaToken
            mediaToken = null
            // An invalidated native wrapper must not strand the microphone or
            // prevent disposal of the remaining peer/factory resources.
            runCatching { microphone?.setEnabled(false) }
            runCatching { microphone?.dispose() }; microphone = null
            runCatching { source?.dispose() }; source = null
            endShareLocked()
            screenShareSettings = null
            watching = emptySet()
            synchronized(remoteLock) {
                remoteAudio.forEach { track ->
                    runCatching { track.setVolume(0.0) }
                    runCatching { track.setEnabled(false) }
                }
                subscriptions.clear(); participantForTrack.clear(); kindForTrack.clear(); cachedParticipantByMid = emptyMap()
                remoteVideoByMid.clear(); remoteAudio.clear(); remoteAudioByMid.clear()
                remoteAudioByParticipant.clear(); remoteParticipantForAudio.clear(); participantVolumes.clear(); locallyMutedParticipants.clear()
            }
            runCatching { peer?.close() }
            // close() stops transport; only now may callbacks skip receiver
            // wrappers, which dispose() can invalidate on another RTC thread.
            synchronized(remoteLock) { peerDisposing = true }
            runCatching { peer?.dispose() }; peer = null
            runCatching { factory?.dispose() }; factory = null
            runCatching { capture?.close() }; capture = null
            if (holdsEgl.compareAndSet(true, false)) ScreenVideo.release()
        }
        return token
    }

    suspend fun leave(token: String?) {
        if (token != null) runCatching { media<Unit>("leave", mediaToken = token) }
    }

    private suspend inline fun <reified T> media(
        operation: String,
        body: kotlinx.serialization.json.JsonObject = buildJsonObject {},
        mediaToken: String? = null,
    ): T = api.media(accountToken, channelId, operation, body, mediaToken, demo)

    private val observer = object : PeerConnection.Observer {
        override fun onSignalingChange(state: PeerConnection.SignalingState?) = Unit
        override fun onIceConnectionChange(state: PeerConnection.IceConnectionState?) = Unit
        override fun onStandardizedIceConnectionChange(newState: PeerConnection.IceConnectionState?) = guardCallback {
            if (iceConnectedAt == null && (newState == PeerConnection.IceConnectionState.CONNECTED || newState == PeerConnection.IceConnectionState.COMPLETED)) iceConnectedAt = monotonicMs()
        }
        override fun onConnectionChange(newState: PeerConnection.PeerConnectionState?) = guardCallback {
            if (newState != null) {
                if (resources.isOpen) {
                    connectionState.value = newState
                    onTransportState(newState)
                }
            }
        }
        override fun onIceConnectionReceivingChange(receiving: Boolean) = Unit
        override fun onIceGatheringChange(state: PeerConnection.IceGatheringState?) = Unit
        override fun onIceCandidate(candidate: IceCandidate?) = Unit
        override fun onIceCandidatesRemoved(candidates: Array<out IceCandidate>?) = Unit
        // Unified Plan reports every remote track through onTrack, with its MID.
        // WebRTC then also calls onAddTrack (and onAddStream) for the same track;
        // registering it again without a MID would silence it right after
        // onTrack enabled it, so a newcomer stayed mute until the next heartbeat.
        override fun onAddStream(stream: MediaStream?) = Unit
        override fun onRemoveStream(stream: MediaStream?) = Unit
        override fun onDataChannel(channel: DataChannel?) = Unit
        override fun onRenegotiationNeeded() = Unit
        override fun onAddTrack(receiver: RtpReceiver?, streams: Array<out MediaStream>?) = Unit
        override fun onTrack(transceiver: RtpTransceiver?) = guardCallback {
            when (val track = transceiver?.receiver?.track()) {
                is AudioTrack -> onRemoteTrack(transceiver.mid, track)
                is VideoTrack -> onRemoteVideo(transceiver.mid, track)
                else -> Unit
            }
        }
    }

    /**
     * onTrack, on WebRTC's signaling thread. That thread must never wait for remoteLock: its
     * holders (Main among them) call AudioTrack.setEnabled, which WebRTC runs on that thread, so
     * both waited forever and the next stop hung until Android killed the app. The new track
     * starts silent here and is mapped on [remoteTracks].
     */
    private fun onRemoteTrack(mid: String?, track: AudioTrack) {
        // closeLocal sets its closed marker before peer disposal. Callbacks
        // in that interval must be silenced, but callbacks during/after
        // dispose must never dereference a receiver-owned wrapper.
        if (!acceptRemoteCallback(peerDisposing, {
            runCatching { track.setVolume(0.0) }
            runCatching { track.setEnabled(false) }
        }, { resources.isOpen })) return
        handOffRemoteTrack(remoteTracks, remoteLock) {
            // A stop since onTrack has let go of the call's tracks.
            if (peerDisposing || !resources.isOpen) return@handOffRemoteTrack
            remoteAudio += track
            if (mid != null) {
                remoteAudioByMid.getOrPut(mid) { mutableSetOf() } += track
                subscriptions.entries.firstOrNull { it.value == mid }?.let { (trackId, _) -> associateRemoteLocked(trackId, mid) }
            }
        }
    }

    /** A watched share's video, on WebRTC's signaling thread; mapped on [remoteTracks] like audio. */
    private fun onRemoteVideo(mid: String?, track: VideoTrack) {
        if (peerDisposing || mid == null) return
        handOffRemoteTrack(remoteTracks, remoteLock) {
            if (peerDisposing || !resources.isOpen) return@handOffRemoteTrack
            remoteVideoByMid[mid] = track
            onScreenChange(null)
        }
    }

    /** [participantId]'s shared screen, once its video has arrived. */
    fun screenVideo(participantId: String): VideoTrack? = synchronized(remoteLock) {
        subscriptions.entries.firstOrNull { (track, _) -> kindForTrack[track] == "screen" && participantForTrack[track] == participantId }
            ?.let { (_, mid) -> remoteVideoByMid[mid] }
    }

    /** Local video track of your own active screen share, for live self-preview. */
    fun ownScreenVideo(): VideoTrack? = share?.track

    private fun associateRemoteLocked(trackId: String, mid: String) {
        val participant = participantForTrack[trackId] ?: return
        val tracks = remoteAudioByMid[mid] ?: return
        tracks.forEach { track ->
            remoteParticipantForAudio[track]?.let { previous -> remoteAudioByParticipant[previous]?.remove(track) }
            remoteParticipantForAudio[track] = participant
            remoteAudioByParticipant.getOrPut(participant) { mutableSetOf() } += track
        }
        applyRemoteAudioPreferencesLocked(participant)
    }

    private fun removeSubscriptionLocked(trackId: String, mid: String) {
        subscriptions.remove(trackId)
        participantForTrack.remove(trackId)
        rebuildParticipantByMidLocked()
        remoteAudioByMid.remove(mid)?.forEach { track ->
            remoteParticipantForAudio.remove(track)?.let { participant -> remoteAudioByParticipant[participant]?.remove(track) }
            remoteAudio.remove(track)
        }
        if (remoteVideoByMid.remove(mid) != null) onScreenChange(null)
    }

    private fun rebuildParticipantByMidLocked() {
        // A share's sound is not its sharer speaking.
        val next = HashMap<String, String>(subscriptions.size)
        for ((track, mid) in subscriptions) {
            if (kindForTrack[track] == "microphone") {
                participantForTrack[track]?.let { next[mid] = it }
            }
        }
        cachedParticipantByMid = next
    }

    private fun silenceSubscriptionLocked(mid: String) {
        remoteAudioByMid[mid]?.forEach { track ->
            runCatching { track.setVolume(0.0) }
            runCatching { track.setEnabled(false) }
            remoteParticipantForAudio.remove(track)?.let { participant -> remoteAudioByParticipant[participant]?.remove(track) }
        }
    }
}

private fun monotonicMs() = System.nanoTime() / 1_000_000

/** A roster sent just before your share committed can arrive after it (web's SHARE_ROSTER_GRACE_MS). */
private const val SHARE_ROSTER_GRACE_MS = 5_000L

private class LocalShare(val capturer: ScreenCapturerAndroid, val helper: SurfaceTextureHelper, val source: VideoSource, val track: VideoTrack) {
    var transceiver: RtpTransceiver? = null
    @Volatile var published = false
    var publishedAt = 0L
}

/** Sharing is unavailable here; nothing was sent. */
class ScreenShareRefused(message: String) : IllegalStateException(message)

/** The server refused the share before it reached the provider (limit, off, already sharing, no Stream, or draining). */
internal fun shareRefused(error: ApiException) =
    (error.status in 400..499 && error.status != 408) || (error.status == 503 && error.code == "api_draining")

/**
 * One shared EGL context for screen video: encoders, decoders and every viewer share it while
 * active, and it is released once the last call and video surface drop their lease so idle
 * sessions do not hold a GPU context forever.
 */
object ScreenVideo {
    private val lock = Any()
    private var context: EglBase? = null
    private var refs = 0

    fun acquire(): EglBase? = synchronized(lock) {
        val current = context ?: runCatching { EglBase.create() }
            .onFailure { Log.w("CaperVoice", "No EGL for screen video", it) }
            .getOrNull()
            ?.also { context = it }
        if (current != null) refs++
        current
    }

    fun release() {
        val toRelease = synchronized(lock) {
            if (refs <= 0) return
            refs--
            if (refs == 0) context.also { context = null } else null
        }
        if (toRelease != null) runCatching { toRelease.release() }
    }

    val egl: EglBase?
        get() = synchronized(lock) { context }
}

/**
 * The capture size for a [width]×[height] screen: whole and in proportion, within 1080p's pixel
 * budget in either orientation ([maxHeight] lines on the short side, 16:9 of that on the long one),
 * in even pixels for the encoder.
 */
internal fun screenShareSize(width: Int, height: Int, maxHeight: Int): Pair<Int, Int> {
    val short = minOf(width, height).coerceAtLeast(2)
    val long = maxOf(width, height).coerceAtLeast(2)
    val scale = minOf(1.0, maxHeight.toDouble() / short, maxHeight * 16.0 / 9 / long)
    fun even(value: Int) = ((value * scale).toInt() / 2 * 2).coerceAtLeast(2)
    return even(width) to even(height)
}

/** Join phases this engine runs in sequence, measured from its own connect(). */
data class JoinTiming(
    /** Audio processing setup through a connected, rostered call. */
    val joinedMs: Long,
    /** The join request through the applied publish answer. */
    val sessionMs: Long,
    /** Publish answer until the transport connected. */
    val transportMs: Long,
    val iceMs: Long?,
    /** The first snapshot and subscriptions after transport connected. */
    val rosterMs: Long,
)

/** Keep the MID after a transient close failure so the next roster pass retries it. */
internal suspend fun closeDepartedSubscription(
    silence: () -> Unit,
    close: suspend () -> Unit,
    forget: () -> Unit,
) {
    silence()
    try { close() } catch (error: Throwable) {
        if (error is CancellationException) throw error
        // Web closeMid: when a participant leaves, the server already removed
        // everyone's subscriptions to them, so close answers 404. That is done,
        // not a lost call.
        if (error !is ApiException || error.status != 404) {
            if (!transientVoiceControlError(error)) throw error
            return
        }
    }
    forget()
}

internal fun acceptRemoteCallback(disposing: Boolean, silence: () -> Unit, isOpen: () -> Boolean): Boolean {
    if (disposing) return false
    silence()
    return isOpen()
}

/** Runs [register] under [lock] on [executor], so the WebRTC callback thread handing it off never waits for [lock]. */
internal fun handOffRemoteTrack(executor: Executor, lock: Any, register: () -> Unit) {
    // A throw on the executor's thread would abort the app, as on WebRTC's.
    executor.execute { guardCallback { synchronized(lock) { register() } } }
}

internal data class RemoteAudioPreference(val gain: Double, val enabled: Boolean)
internal fun remoteAudioPreference(
    mapped: Boolean,
    deafened: Boolean,
    locallyMuted: Boolean,
    outputVolume: Int,
    participantVolume: Int,
): RemoteAudioPreference = if (!mapped) RemoteAudioPreference(0.0, false) else RemoteAudioPreference(
    gain = outputVolume.coerceIn(0, 200) * participantVolume.coerceIn(0, 200) / 10_000.0,
    enabled = !deafened && !locallyMuted,
)

internal class VoiceMuteIntent(initiallyMuted: Boolean = true) {
    var muted = initiallyMuted
        private set
    var deafened = false
        private set
    private var beforeDeafen = initiallyMuted

    fun copy() = VoiceMuteIntent(muted).also {
        it.deafened = deafened
        it.beforeDeafen = beforeDeafen
    }

    fun setMuted(value: Boolean) {
        muted = value
        if (!value) {
            deafened = false
            beforeDeafen = false
        }
    }

    fun setDeafened(value: Boolean) {
        if (value == deafened) return
        if (value) { beforeDeafen = muted; muted = true } else muted = beforeDeafen
        deafened = value
    }

    /** The input is gone: undeafening must not unmute it (web's `mutedBeforeDeafen = true`). */
    fun muteLostMicrophone() {
        muted = true
        beforeDeafen = true
    }
}

/** Local tracks change before waiting on serialized, potentially slow signaling. */
internal class VoiceLocalMute(
    private val signaling: Mutex,
    private val sync: suspend () -> Unit,
    private val apply: (Boolean, Boolean) -> Unit,
) {
    private var intent = VoiceMuteIntent()
    @Volatile var muted = true
        private set
    @Volatile var deafened = false
        private set

    // Used before the replacement engine connects. Do not share mutable intent
    // or carry any old peer, media capability, PCM, or comparison state.
    fun copyFrom(previous: VoiceLocalMute) {
        val snapshot = synchronized(previous) { previous.intent.copy() }
        synchronized(this) {
            intent = snapshot
            muted = intent.muted
            deafened = intent.deafened
        }
    }

    suspend fun setMuted(value: Boolean, onLocalApplied: () -> Unit = {}) {
        synchronized(this) {
            intent.setMuted(value)
            muted = intent.muted
            deafened = intent.deafened
            apply(muted, deafened)
        }
        onLocalApplied()
        signaling.withLock { sync() }
    }

    suspend fun setDeafened(value: Boolean, onLocalApplied: () -> Unit = {}) {
        synchronized(this) {
            intent.setDeafened(value)
            deafened = intent.deafened
            muted = intent.muted
            apply(muted, deafened)
        }
        onLocalApplied()
        signaling.withLock { sync() }
    }

    suspend fun muteLostMicrophone(onLocalApplied: () -> Unit = {}) {
        synchronized(this) {
            intent.muteLostMicrophone()
            muted = intent.muted
            apply(muted, deafened)
        }
        onLocalApplied()
        signaling.withLock { sync() }
    }

    fun preset(value: VoiceMuteIntent) {
        val snapshot = value.copy()
        synchronized(this) {
            intent = snapshot
            muted = intent.muted
            deafened = intent.deafened
        }
    }

    fun snapshot(): VoiceMuteIntent = synchronized(this) { intent.copy() }

    fun withCurrent(block: (Boolean) -> Unit) = synchronized(this) { block(muted) }
}

/** Serializes short JNI entry and synchronous teardown; never holds its monitor across an await. */
internal class VoiceResourceGate {
    private val monitor = Any()
    @Volatile var isOpen = true
        private set

    fun <T> use(block: () -> T): T = synchronized(monitor) {
        check(isOpen) { "Voice call ended." }
        block()
    }

    fun acceptToken(token: String, accept: (String) -> Unit): Boolean = synchronized(monitor) {
        if (!isOpen) false else { accept(token); true }
    }

    fun close(dispose: () -> Unit) = synchronized(monitor) {
        if (isOpen) { isOpen = false; dispose() }
    }
}

internal data class PendingIceRestart(
    val generation: String,
    val sequence: Long,
    val sdp: String,
    var answerSdp: String? = null,
    var answerApplied: Boolean = false,
) {
    fun offer() = buildJsonObject {
        put("generation", generation); put("sequence", sequence)
        putJsonObject("sessionDescription") { put("type", "offer"); put("sdp", sdp) }
    }
    fun ack() = buildJsonObject { put("generation", generation); put("sequence", sequence) }
}

internal class IceRestartLedger {
    var pending: PendingIceRestart? = null
        private set
    private var nextSequence = 1L

    fun stage(generation: String, sdp: String): PendingIceRestart {
        check(pending == null)
        return PendingIceRestart(generation, nextSequence, sdp).also { pending = it }
    }

    fun recordAnswer(value: PendingIceRestart, sdp: String) { check(pending === value); value.answerSdp = sdp }
    fun answerApplied(value: PendingIceRestart) { check(pending === value); value.answerApplied = true }
    fun acknowledged(value: PendingIceRestart) { check(pending === value); pending = null; nextSequence++ }
}

internal fun retryableIceRestart(error: Throwable): Boolean = when (error) {
    is ApiException -> error.code != "ice_restart_invalid" && (
        error.code == "ice_restart_retry" || error.status in setOf(408, 429, 500, 502, 503, 504) ||
            (error.status == 409 && error.code == "ice_restart_pending")
    )
    is java.io.IOException -> true
    else -> false
}

internal fun subscriptionMid(response: SignalResponse): String {
    if (response.sessionDescription == null && response.requiresImmediateRenegotiation) {
        error("Couldn’t connect to the call. Try again.")
    }
    return response.tracks.firstOrNull()?.mid ?: error("Couldn’t connect to the call. Try again.")
}

internal fun departedTrack(error: ApiException) = error.status == 404 && error.code == "track_gone"

private suspend fun PeerConnection.createOfferAwait(resources: VoiceResourceGate): RtcSessionDescription =
    sdp { resources.use { createOffer(it, MediaConstraints()) } }
private suspend fun PeerConnection.createAnswerAwait(resources: VoiceResourceGate): RtcSessionDescription =
    sdp { resources.use { createAnswer(it, MediaConstraints()) } }
/** WebRTC calls these from its own threads through JNI, where any uncaught
 * throwable aborts the process. Log it and fail only the pending operation. */
private inline fun guardCallback(block: () -> Unit) {
    try { block() } catch (error: Throwable) { Log.e("CaperVoice", "WebRTC callback failed", error) }
}
private inline fun <T> guardCallback(continuation: kotlinx.coroutines.CancellableContinuation<T>, block: () -> Unit) {
    try { block() } catch (error: Throwable) {
        Log.e("CaperVoice", "WebRTC callback failed", error)
        if (continuation.isActive) continuation.resumeWithException(error)
    }
}

private suspend fun PeerConnection.sdp(start: (SdpObserver) -> Unit): RtcSessionDescription =
    kotlinx.coroutines.suspendCancellableCoroutine { continuation ->
        start(object : SdpObserver {
            override fun onCreateSuccess(value: RtcSessionDescription?) = guardCallback(continuation) {
                if (continuation.isActive) {
                    if (value != null) continuation.resume(value)
                    else continuation.resumeWithException(IllegalStateException("WebRTC produced no description."))
                }
            }
            override fun onCreateFailure(error: String?) = guardCallback(continuation) {
                if (continuation.isActive) continuation.resumeWithException(IllegalStateException(error ?: "WebRTC could not create a description."))
            }
            override fun onSetSuccess() = Unit
            override fun onSetFailure(error: String) = Unit
        })
    }
private suspend fun PeerConnection.setLocalDescriptionAwait(value: RtcSessionDescription, resources: VoiceResourceGate) = setDescription(true, value, resources)
private suspend fun PeerConnection.setRemoteDescriptionAwait(value: RtcSessionDescription, resources: VoiceResourceGate) = setDescription(false, value, resources)
private suspend fun PeerConnection.setDescription(local: Boolean, value: RtcSessionDescription, resources: VoiceResourceGate) =
    kotlinx.coroutines.suspendCancellableCoroutine { continuation ->
        val callback = object : SdpObserver {
            override fun onSetSuccess() = guardCallback(continuation) { if (continuation.isActive) continuation.resume(Unit) }
            override fun onSetFailure(error: String?) = guardCallback(continuation) {
                if (continuation.isActive) continuation.resumeWithException(IllegalStateException(error ?: "WebRTC rejected the description."))
            }
            override fun onCreateSuccess(value: RtcSessionDescription?) = Unit
            override fun onCreateFailure(error: String?) = Unit
        }
        resources.use { if (local) setLocalDescription(callback, value) else setRemoteDescription(callback, value) }
    }
private fun PeerConnection.currentLocalSdp(type: RtcSessionDescription.Type, resources: VoiceResourceGate): String = resources.use {
    // Exchange the pending SDP as soon as setLocalDescription succeeds; optional
    // ICE probes continue in parallel. Connectivity is checked after answer.
    validatedLocalSdp(localDescription, type)
}

internal fun validatedLocalSdp(local: RtcSessionDescription?, type: RtcSessionDescription.Type): String {
    requireNotNull(local) { "WebRTC did not produce a local description." }
    check(local.type == type && local.description.isNotBlank()) { "WebRTC produced an invalid local description." }
    return local.description
}
