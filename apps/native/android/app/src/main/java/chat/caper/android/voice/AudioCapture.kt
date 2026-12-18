package chat.caper.android.voice

import android.content.Context
import android.media.AudioFormat
import java.nio.ByteBuffer
import java.security.MessageDigest

/** The only path from AudioRecord's direct buffer to WebRTC's nativeDataIsRecorded.
 * Inference lives on the native worker, never on the capture callback. */
internal class AudioCapture private constructor(private val handle: Long) {
    private val gate = CapturePrivacyGate()
    private val natural = ByteBuffer.allocateDirect(8192)
    @Volatile var inputGain = 100
        private set
    @Volatile var strength = 25
        private set
    private var closed = false
    @Volatile private var comparison: MicComparison? = null
    @Volatile private var testActive = false
    val isTesting get() = testActive
    val inputLevel: Float get() = comparison?.level ?: 0f

    fun publication(enabled: Boolean) {
        gate.publish(enabled && !testActive, inputGain)
    }

    fun gain(value: Int) {
        val next = value.coerceIn(0, 200)
        gate.changedGain(inputGain, next)
        inputGain = next
    }

    fun processingStrength(value: Int) { strength = value.coerceIn(0, 100) }

    @Synchronized fun beginComparison() {
        publication(false)
        testActive = true
        comparison = MicComparison()
    }

    @Synchronized fun endComparison(): MicComparison? {
        publication(false)
        return comparison.also { comparison = null }
    }

    fun resumePublication() { testActive = false }

    // A short monitor guards native handle lifetime. No HTTP, I/O, or model
    // inference runs while holding it. Unsupported format is never published.
    @Synchronized fun onBuffer(buffer: ByteBuffer, format: Int, channels: Int, rate: Int, bytesRead: Int) {
        val current = gate.captureEpoch()
        if (closed || format != AudioFormat.ENCODING_PCM_16BIT || channels != 1 || rate != 48000 ||
            bytesRead <= 0 || bytesRead % 2 != 0 || bytesRead > buffer.capacity() || bytesRead > 8192) {
            silence(buffer, buffer.capacity())
            return
        }
        val activeComparison = comparison
        // Skip 100 Hz neural denoising and contour DSP while muted, deafened,
        // joining, or at 0% gain unless a local mic comparison is recording.
        if (activeComparison == null && (current == 0 || inputGain == 0)) {
            silence(buffer, buffer.capacity())
            return
        }
        val mode = process(
            handle,
            buffer,
            if (activeComparison != null) natural else null,
            bytesRead / 2,
            inputGain,
            strength,
            current,
        )
        if (mode == 0 || inputGain == 0) {
            if (activeComparison != null) silence(natural, bytesRead)
            silence(buffer, bytesRead)
        }
        activeComparison?.appendNatural(natural, bytesRead / 2, 100)
        activeComparison?.appendEnhanced(buffer, bytesRead / 2, mode != 0)
        if (!gate.mayPublish(current, inputGain, mode != 0)) silence(buffer, bytesRead)
        // Short reads must not expose stale AudioRecord bytes on subsequent callbacks.
        if (bytesRead < buffer.capacity()) silenceRange(buffer, bytesRead, buffer.capacity() - bytesRead)
    }

    /**
     * Voice messages ([VoiceNoteCapture]) only: never published, so neither the gate nor epochs
     * apply. Queues [frames] samples at [inputGain]: 1 queued, 0 no room yet (retry), -1 failed.
     */
    @Synchronized fun queueLocal(samples: ShortArray, frames: Int): Int =
        if (closed) -1 else queueLocal(handle, samples, frames, inputGain)

    /** Fills [samples] with what the denoiser has finished, after the voice DSP at [strength]: a count, or -1 after a failure. */
    @Synchronized fun takeLocal(samples: ShortArray): Int = if (closed) -1 else takeLocal(handle, samples, strength)

    @Synchronized fun report(): LongArray = if (closed) longArrayOf() else diagnostics(handle)

    @Synchronized fun close() {
        publication(false)
        comparison = null
        testActive = false
        if (!closed) {
            closed = true
            // Joining the model worker can block through inference; stopping
            // an ongoing call must not hold Main or the WebRTC callback lock.
            Thread({ destroy(handle) }, "caper-audio-release").apply { isDaemon = true }.start()
        }
    }

    private fun silence(buffer: ByteBuffer, length: Int) { silenceRange(buffer, 0, length) }

    private fun silenceRange(buffer: ByteBuffer, offset: Int, length: Int) {
        if (length <= 0) return
        val savedPosition = buffer.position()
        val savedLimit = buffer.limit()
        buffer.limit(buffer.capacity())
        var remaining = length
        var pos = offset
        while (remaining > 0) {
            val chunk = minOf(remaining, ZERO_BYTES.size)
            buffer.position(pos)
            buffer.put(ZERO_BYTES, 0, chunk)
            pos += chunk
            remaining -= chunk
        }
        buffer.position(savedPosition)
        buffer.limit(savedLimit)
    }

    private external fun process(handle: Long, buffer: ByteBuffer, natural: ByteBuffer?, frames: Int, gain: Int, strength: Int, epoch: Int): Int
    private external fun diagnostics(handle: Long): LongArray
    private external fun queueLocal(handle: Long, samples: ShortArray, frames: Int, gain: Int): Int
    private external fun takeLocal(handle: Long, samples: ShortArray, strength: Int): Int

    companion object {
        init { System.loadLibrary("caper_audio") }
        private val ZERO_BYTES = ByteArray(8192)
        @Volatile private var verifiedModelPath: String? = null
        @JvmStatic private external fun create(path: String, rate: Int): Long
        @JvmStatic private external fun destroy(handle: Long)

        fun prepare(context: Context): AudioCapture {
            val target = context.noBackupFilesDir.resolve("dpdfnet8_48khz_hr.onnx")
            val expected = "7b3afbb260a08fe9af3d16e3bda992971be1e7e951d1dee7c2d235f5c43f5631"
            // A call and a voice message can prepare at once: one copy of the model at a time.
            val path = target.absolutePath
            if (verifiedModelPath != path || !target.isFile) {
                synchronized(this) {
                    if (verifiedModelPath != path || !target.isFile) {
                        if (!target.isFile || sha256(target) != expected) {
                            val staging = context.noBackupFilesDir.resolve("dpdfnet8_48khz_hr.onnx.tmp")
                            context.assets.open("dpdfnet8_48khz_hr.onnx").use { source -> staging.outputStream().use(source::copyTo) }
                            check(sha256(staging) == expected) { "Couldn’t start voice enhancement. Try again." }
                            check(staging.renameTo(target)) { "Couldn’t start voice enhancement. Try again." }
                        }
                        verifiedModelPath = path
                    }
                }
            }
            val handle = create(path, 48000)
            check(handle != 0L) { "Audio processing is unavailable." }
            return AudioCapture(handle)
        }
        private fun sha256(file: java.io.File): String {
            val digest = MessageDigest.getInstance("SHA-256")
            val buffer = ByteArray(64 * 1024)
            file.inputStream().use { input ->
                while (true) {
                    val count = input.read(buffer)
                    if (count < 0) break
                    digest.update(buffer, 0, count)
                }
            }
            return digest.digest().joinToString("") { "%02x".format(it) }
        }
    }
}
