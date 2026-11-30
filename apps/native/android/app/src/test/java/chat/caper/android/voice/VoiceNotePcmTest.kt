package chat.caper.android.voice

import org.junit.Assert.*
import org.junit.Test

class VoiceNotePcmTest {
    @Test fun `peak is the loudest magnitude on getMaxAmplitude's scale`() {
        assertEquals(0, VoiceNotePcm.peak(shortArrayOf(), 0))
        assertEquals(1200, VoiceNotePcm.peak(shortArrayOf(10, -1200, 900), 3))
        // -32768 has no positive twin; the meter's scale tops out at 32767.
        assertEquals(32767, VoiceNotePcm.peak(shortArrayOf(Short.MIN_VALUE), 1))
        // Only the samples read count, not stale ones after them.
        assertEquals(5, VoiceNotePcm.peak(shortArrayOf(5, 30000), 1))
    }

    @Test fun `input gain alone scales and clamps audio recorded without the processor`() {
        val samples = shortArrayOf(1000, -1000, 30000, -30000)
        VoiceNotePcm.applyGain(samples, samples.size, 100)
        assertArrayEquals(shortArrayOf(1000, -1000, 30000, -30000), samples)
        VoiceNotePcm.applyGain(samples, samples.size, 200)
        assertArrayEquals(shortArrayOf(2000, -2000, Short.MAX_VALUE, Short.MIN_VALUE), samples)
        VoiceNotePcm.applyGain(samples, 2, 50)
        assertArrayEquals(shortArrayOf(1000, -1000, Short.MAX_VALUE, Short.MIN_VALUE), samples)
        VoiceNotePcm.applyGain(samples, samples.size, 0)
        assertArrayEquals(ShortArray(4), samples)
    }

    @Test fun `the envelope keeps the loudest sample per slot of audio, partial last slot included`() {
        val envelope = PeakEnvelope(slot = 3)
        assertArrayEquals(intArrayOf(), envelope.values())
        envelope.add(shortArrayOf(1, -7, 3, 2), 4)
        assertArrayEquals(intArrayOf(7, 2), envelope.values())
        // Slots span calls, and only [count] samples are read.
        envelope.add(shortArrayOf(9, Short.MIN_VALUE, 4, 100), 2)
        assertArrayEquals(intArrayOf(7, 32767), envelope.values())
        envelope.add(ShortArray(1200), 1200)
        assertEquals(2 + 400, envelope.values().size)
    }

    @Test fun `processed recording is used when it starts`() {
        var reason: Throwable? = null
        val started = startWithFallback({ "processed" }, { error("plain must not start") }) { reason = it }
        assertEquals("processed", started)
        assertNull(reason)
    }

    @Test fun `a processed recording that cannot start falls back to the plain recorder and says why`() {
        val failure = UnsatisfiedLinkError("caper_audio")
        var reason: Throwable? = null
        val started = startWithFallback({ throw failure }, { "plain" }) { reason = it }
        assertEquals("plain", started)
        assertSame(failure, reason)
    }

    @Test fun `when both recorders fail the plain recorder's error reaches the caller`() {
        val plain = IllegalStateException("Microphone unavailable.")
        val thrown = assertThrows(IllegalStateException::class.java) {
            startWithFallback<String>({ throw RuntimeException("processed") }, { throw plain }) {}
        }
        assertSame(plain, thrown)
    }
}

class Pcm16kTest {
    @Test fun `48 kHz becomes 16 kHz by averaging each three samples, in 100 ms frames across reads`() {
        val frames = mutableListOf<ShortArray>()
        val pcm = Pcm16k(48_000) { frames += it }
        // 4800 input samples (100 ms) in uneven reads: groups of three are 3, 6, 9, 3, 6, 9...
        val input = ShortArray(4_800) { (3 * ((it / 3) % 3 + 1) + it % 3 - 1).toShort() }
        var offset = 0
        for (size in generateSequence(7) { it * 3 % 1_001 + 1 }) {
            val read = minOf(size, input.size - offset)
            pcm.add(input.copyOfRange(offset, offset + read), read)
            offset += read
            if (offset == input.size) break
        }
        assertEquals(1, frames.size)
        assertEquals(Pcm16k.FRAME, frames[0].size)
        assertArrayEquals(ShortArray(Pcm16k.FRAME) { (3 * (it % 3 + 1)).toShort() }, frames[0])
    }

    @Test fun `only the samples read count, and averages round and keep the full range`() {
        val frames = mutableListOf<ShortArray>()
        val pcm = Pcm16k(48_000) { frames += it }
        repeat(Pcm16k.FRAME) { pcm.add(shortArrayOf(Short.MIN_VALUE, Short.MIN_VALUE, Short.MIN_VALUE, 1), 3) }
        assertTrue(frames.single().all { it == Short.MIN_VALUE })
        pcm.add(shortArrayOf(1, 2, 2), 3)
        repeat(Pcm16k.FRAME - 1) { pcm.add(shortArrayOf(Short.MAX_VALUE, Short.MAX_VALUE, Short.MAX_VALUE), 3) }
        assertEquals(2, frames.size)
        assertEquals(2, frames[1][0].toInt())
        assertEquals(Short.MAX_VALUE, frames[1][1])
    }

    @Test fun `the rest is sent at the end only when the socket would take it (20 ms or more)`() {
        val frames = mutableListOf<ShortArray>()
        val pcm = Pcm16k(48_000) { frames += it }
        pcm.add(ShortArray(3 * (Pcm16k.MIN_FRAME - 1)), 3 * (Pcm16k.MIN_FRAME - 1))
        pcm.end()
        assertTrue(frames.isEmpty())
        pcm.add(ShortArray(3 * Pcm16k.MIN_FRAME), 3 * Pcm16k.MIN_FRAME)
        pcm.end()
        assertEquals(Pcm16k.MIN_FRAME, frames.single().size)
    }

    @Test fun `rates that don't divide evenly keep 16 kHz on average`() {
        var samples = 0
        val pcm = Pcm16k(44_100) { samples += it.size }
        repeat(10) { pcm.add(ShortArray(44_100), 44_100) }
        pcm.end()
        // 10 s of audio: 160,000 samples, give or take the one still averaging.
        assertTrue(samples in 159_999..160_000)
    }
}
