package chat.caper.android.voice

import android.content.Context
import android.media.AudioAttributes
import android.media.SoundPool

/** The voice chimes (`shared/sounds`, packaged as assets). */
internal enum class VoiceSound(val asset: String) {
    JOIN("voice-join.wav"),
    LEAVE("voice-leave.wav"),
    PEER_JOIN("voice-peer-join.wav"),
    PEER_LEAVE("voice-peer-leave.wav"),
    MUTE("voice-mute.wav"),
    UNMUTE("voice-unmute.wav"),
    DEAFEN("voice-deafen.wav"),
    UNDEAFEN("voice-undeafen.wav"),
    RING("voice-ring.wav"),
    RINGTONE("voice-ringtone.wav"),
    NO_ANSWER("voice-no-answer.wav"),
}

/**
 * The chime one call update plays: yours when you get in or leave (a cancelled join stays silent),
 * subtle foley when you toggle mute or deafen while active, distinct quieter cues as others
 * join or leave while you are in and not deafened, and a calm settle when an outgoing DM call
 * transitions from Calling… to No answer. A reconnect keeps quiet.
 */
internal fun voiceSound(before: VoiceState, after: VoiceState): VoiceSound? {
    fun inCall(phase: VoiceState.Phase) = phase == VoiceState.Phase.CONNECTED || phase == VoiceState.Phase.RECONNECTING
    fun active(phase: VoiceState.Phase) = phase == VoiceState.Phase.CONNECTING || inCall(phase)
    if (before.phase == VoiceState.Phase.CONNECTING && after.phase == VoiceState.Phase.CONNECTED) return VoiceSound.JOIN
    if (inCall(before.phase) && !inCall(after.phase)) return VoiceSound.LEAVE
    if (active(before.phase) && active(after.phase)) {
        if (before.deafened != after.deafened) return if (after.deafened) VoiceSound.DEAFEN else VoiceSound.UNDEAFEN
        if (before.muted != after.muted) return if (after.muted) VoiceSound.MUTE else VoiceSound.UNMUTE
    }
    if (before.ring == CallRing.CALLING && after.ring == CallRing.NO_ANSWER && !after.deafened) return VoiceSound.NO_ANSWER
    if (before.phase != VoiceState.Phase.CONNECTED || after.phase != VoiceState.Phase.CONNECTED || after.deafened) return null
    val self = after.selfId ?: return null
    if (before.selfId != self) return null
    val was = before.participants.map { it.id }.filter { it != self }.toSet()
    val now = after.participants.map { it.id }.filter { it != self }.toSet()
    return when {
        !was.containsAll(now) -> VoiceSound.PEER_JOIN
        !now.containsAll(was) -> VoiceSound.PEER_LEAVE
        else -> null
    }
}

/** Plays the chimes on the call's route (signalling, so they follow the earpiece or speaker). */
internal class VoiceSounds(context: Context) {
    private val lock = Any()
    private val loaded = HashSet<Int>()
    private val pending = HashMap<Int, Float>()
    /** Streams a load completion started, by sample, so [stop] can still reach them. */
    private val deferred = HashMap<Int, Int>()
    private var released = false
    private val pool = SoundPool.Builder().setMaxStreams(3).setAudioAttributes(
        AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION_SIGNALLING)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build(),
    ).build().apply {
        setOnLoadCompleteListener { pool, sampleId, status ->
            if (status != 0) return@setOnLoadCompleteListener
            // Under the lock, so a stop that races the load either cancels the play or sees its stream.
            synchronized(lock) {
                if (released) return@synchronized
                loaded.add(sampleId)
                val volume = pending.remove(sampleId) ?: return@synchronized
                if (volume <= 0f) return@synchronized
                val stream = runCatching { pool.play(sampleId, volume, volume, 1, 0, 1f) }.getOrDefault(0)
                if (stream != 0) deferred[sampleId] = stream
            }
        }
    }
    private val ids = VoiceSound.entries.associateWith { sound -> context.assets.openFd(sound.asset).use { pool.load(it, 1) } }

    /** At the call's output volume (percent, capped at full volume). */
    fun play(sound: VoiceSound, volumePercent: Int) {
        playStream(sound, volumePercent)
    }

    /** Plays [sound] and returns its SoundPool stream ID (0 if deferred until load completes). */
    fun playStream(sound: VoiceSound, volumePercent: Int): Int {
        val volume = volumePercent.coerceIn(0, 100) / 100f
        if (volume <= 0f) return 0
        val id = ids.getValue(sound)
        synchronized(lock) {
            if (released) return 0
            if (id !in loaded) {
                pending[id] = volume
                return 0
            }
        }
        return runCatching { pool.play(id, volume, volume, 1, 0, 1f) }.getOrDefault(0)
    }

    /** Stops an active ring pulse and cancels any pending play for [sound], or stops it if its load already started it. */
    fun stop(streamId: Int, sound: VoiceSound? = null) {
        val (isReleased, started) = synchronized(lock) {
            val id = sound?.let { ids.getValue(it) }
            if (id != null) pending.remove(id)
            released to id?.let { deferred.remove(it) }
        }
        if (isReleased) return
        if (streamId != 0) runCatching { pool.stop(streamId) }
        if (started != null) runCatching { pool.stop(started) }
    }

    /** Releases native SoundPool buffers once idle. Further plays on this instance are ignored. */
    fun release() {
        synchronized(lock) {
            if (released) return
            released = true
            loaded.clear()
            pending.clear()
            deferred.clear()
        }
        runCatching { pool.release() }
    }
}
