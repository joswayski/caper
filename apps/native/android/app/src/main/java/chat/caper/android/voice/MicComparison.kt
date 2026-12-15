package chat.caper.android.voice

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference
import kotlin.math.abs
import kotlin.math.log10
import kotlin.math.roundToInt
import kotlin.math.sqrt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/** Local-only PCM. Neither array is sent, saved to disk, or included in UI state. */
internal class MicComparison(private val limit: Int = 30 * 48000) {
    private val natural = ShortArray(limit)
    private val enhanced = ShortArray(limit)
    private val playbackEpoch = AtomicLong()
    private val activeTrack = AtomicReference<AudioTrack?>()
    private val playbackLock = Any()
    @Volatile private var playbackStartFrame = 0
    var frames = 0
        private set
    /** RMS of the latest natural buffer, 0–1; drives the Audio test's input meter. */
    @Volatile var level = 0f
        private set
    /** Normalized playback progress (0–1) for the unified waveform scrubber. */
    @Volatile var playbackProgress = 0f
        private set

    /** Live hardware-synced playback progress queried directly from AudioTrack's playback head. */
    fun livePlaybackProgress(): Float {
        if (frames <= 0) return 0f
        val track = activeTrack.get() ?: return playbackProgress
        val head = runCatching { track.playbackHeadPosition }.getOrDefault(0).coerceAtLeast(0)
        return ((playbackStartFrame + head).toFloat() / frames).coerceIn(0f, 1f)
    }

    val durationSeconds: Float
        get() = frames / 48000f

    /** Web's silence check: any natural sample above 0.001 full scale. */
    fun hasSignal(): Boolean {
        for (index in 0 until frames) if (abs(natural[index].toInt()) > 32) return true
        return false
    }

    /** Perceptual 0–1 waveform bins matching voice notes (64 slices, -50..0 dBFS, 3-tap smoothed). */
    fun waveformLevels(enhancedVersion: Boolean, slices: Int = 64): FloatArray {
        if (frames <= 0 || slices <= 0) return FloatArray(0)
        val source = if (enhancedVersion) enhanced else natural
        val raw = FloatArray(slices) { slice ->
            val start = slice * frames / slices
            val end = ((slice + 1) * frames / slices).coerceAtLeast(start + 1).coerceAtMost(frames)
            var sum = 0.0
            for (idx in start until end) {
                val s = source[idx] / 32768.0
                sum += s * s
            }
            val rms = sqrt(sum / (end - start).coerceAtLeast(1))
            if (rms <= 1e-6) 0f
            else (((20.0 * log10(rms)) + 50.0) / 50.0).coerceIn(0.0, 1.0).toFloat()
        }
        val smoothed = FloatArray(slices) { i ->
            var total = 0f
            var count = 0
            for (d in -1..1) {
                val j = i + d
                if (j in 0 until slices) {
                    total += raw[j]
                    count++
                }
            }
            if (count > 0) total / count else 0f
        }
        val peak = smoothed.maxOrNull() ?: 0f
        if (peak <= 0.001f) return FloatArray(slices)
        return FloatArray(slices) { i -> (smoothed[i] / peak).coerceIn(0f, 1f) }
    }

    fun appendNatural(buffer: ByteBuffer, count: Int, gain: Int) {
        val pcm = buffer.duplicate().order(ByteOrder.LITTLE_ENDIAN)
        val available = count.coerceAtMost(limit - frames)
        var energy = 0.0
        for (index in 0 until available) {
            val sample = (pcm.getShort(index * 2) * gain / 100).coerceIn(-32768, 32767).toShort()
            natural[frames + index] = sample
            energy += (sample / 32768.0) * (sample / 32768.0)
        }
        if (available > 0) level = kotlin.math.sqrt(energy / available).toFloat()
    }

    fun appendEnhanced(buffer: ByteBuffer, count: Int, valid: Boolean) {
        val pcm = buffer.duplicate().order(ByteOrder.LITTLE_ENDIAN)
        val available = count.coerceAtMost(limit - frames)
        for (index in 0 until available) enhanced[frames + index] = if (valid) pcm.getShort(index * 2) else 0.toShort()
        frames += available
    }

    fun samples(enhancedVersion: Boolean): ShortArray =
        (if (enhancedVersion) enhanced else natural).copyOf(frames)

    fun playbackSamples(enhancedVersion: Boolean, outputGain: Int): ShortArray {
        val gain = outputVolumeScalar(outputGain)
        val source = if (enhancedVersion) enhanced else natural
        return ShortArray(frames) { index ->
            (source[index].toInt() * gain).roundToInt().coerceIn(-32768, 32767).toShort()
        }
    }

    fun stopPlayback() {
        synchronized(playbackLock) {
            playbackEpoch.incrementAndGet()
            playbackProgress = 0f
            playbackStartFrame = 0
            activeTrack.getAndSet(null)?.let { track ->
                runCatching { track.pause(); track.flush() }
            }
        }
    }

    suspend fun play(enhancedVersion: Boolean, outputGain: () -> Int, startFraction: Float = 0f) = withContext(Dispatchers.IO) {
        if (frames == 0) return@withContext
        currentCoroutineContext().ensureActive()
        val epoch = playbackEpoch.incrementAndGet()
        val startFrame = ((frames - 1).coerceAtLeast(0) * startFraction.coerceIn(0f, 0.99f)).toInt()
        playbackStartFrame = startFrame
        playbackProgress = startFrame.toFloat() / frames.coerceAtLeast(1)
        val size = AudioTrack.getMinBufferSize(48000, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_16BIT)
        require(size > 0)
        val track = AudioTrack.Builder()
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
            .setAudioFormat(AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setSampleRate(48000).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build())
            .setBufferSizeInBytes(size.coerceAtLeast(4800))
            .setTransferMode(AudioTrack.MODE_STREAM).build()
        try {
            currentCoroutineContext().ensureActive()
            synchronized(playbackLock) {
                if (playbackEpoch.get() == epoch) {
                    activeTrack.set(track)
                    track.play()
                }
            }
            if (playbackEpoch.get() != epoch) return@withContext
            val source = if (enhancedVersion) enhanced else natural
            val chunk = ShortArray(2400)
            var offset = startFrame
            var totalWritten = 0
            while (offset < frames && playbackEpoch.get() == epoch) {
                currentCoroutineContext().ensureActive()
                val count = (frames - offset).coerceAtMost(chunk.size)
                val gain = outputVolumeScalar(outputGain())
                for (i in 0 until count) {
                    chunk[i] = (source[offset + i].toInt() * gain).roundToInt().coerceIn(-32768, 32767).toShort()
                }
                var writtenTotal = 0
                while (writtenTotal < count && playbackEpoch.get() == epoch) {
                    val written = track.write(chunk, writtenTotal, count - writtenTotal, AudioTrack.WRITE_BLOCKING)
                    if (written <= 0) {
                        writtenTotal = -1
                        break
                    }
                    writtenTotal += written
                }
                if (writtenTotal < 0) break
                offset += writtenTotal
                totalWritten += writtenTotal
                playbackProgress = ((startFrame + track.playbackHeadPosition).toFloat() / frames.coerceAtLeast(1)).coerceIn(0f, 1f)
            }
            // Write 100ms of trailing silence so the final syllable drains through hardware before release.
            if (playbackEpoch.get() == epoch && totalWritten > 0) {
                val tail = ShortArray(4800)
                var tailWritten = 0
                while (tailWritten < tail.size && playbackEpoch.get() == epoch) {
                    val w = track.write(tail, tailWritten, tail.size - tailWritten, AudioTrack.WRITE_BLOCKING)
                    if (w <= 0) break
                    tailWritten += w
                }
                val drainTarget = totalWritten + tailWritten
                while (playbackEpoch.get() == epoch && track.playbackHeadPosition < drainTarget) {
                    playbackProgress = ((startFrame + track.playbackHeadPosition).toFloat() / frames.coerceAtLeast(1)).coerceIn(0f, 1f)
                    delay(20)
                }
            }
        } finally {
            if (playbackEpoch.get() == epoch) playbackProgress = 0f
            if (activeTrack.compareAndSet(track, null)) runCatching { track.pause(); track.flush() }
            track.release()
        }
    }
}
