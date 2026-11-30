package chat.caper.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs

class SquishyCaperPhysicsTest {
    @Test
    fun fastLoadsStayCalmWithNoHintOrQuip() {
        val engine = SquishyCaperEngine(reducedMotion = false)
        repeat(10) { engine.step(0.016f) }
        assertTrue(engine.elapsed < SquishyCaperEngine.FAST_LOAD_CALM_SEC)
        assertEquals(0f, engine.idleRamp(), 0.0001f)
        assertEquals(0f, engine.hopY, 0.0001f)
        assertEquals(0f, engine.hintOpacity(), 0.0001f)
        assertNull(engine.subCaption())
    }

    @Test
    fun dragAndFlingDeformMalleablyAndSettleCleanly() {
        val engine = SquishyCaperEngine(reducedMotion = false)
        engine.press(0.2f, 0.1f)
        engine.move(1.3f, -0.7f)
        repeat(20) { engine.step(0.016f) }
        assertEquals(SquishyMood.Stretched, engine.mood)
        assertTrue(engine.deform(SquishyPt(1f, 0f)).x > 1.1f)

        val flung = engine.release()
        assertTrue(flung)
        assertEquals(SquishyMood.Dizzy, engine.mood)
        assertTrue(engine.particles.isNotEmpty())

        repeat(240) { engine.step(0.016f) }
        assertTrue(abs(engine.pullX) < 0.02f)
        assertTrue(abs(engine.pullY) < 0.02f)
        assertEquals(SquishyMood.Idle, engine.mood)
    }

    @Test
    fun reducedMotionDisablesBounceWhileStillSwappingFaces() {
        val engine = SquishyCaperEngine(reducedMotion = true)
        repeat(60) { engine.step(0.016f) }
        assertEquals(0f, engine.hopY, 0.0001f)

        engine.press(0f, 0f)
        engine.release()
        assertEquals(1, engine.pokes)
        assertEquals(SquishyMood.Happy, engine.mood)
        assertTrue(engine.particles.isEmpty())
    }

    @Test
    fun synthesizesSoftPcmSounds() {
        for (kind in SquishySoundKind.entries) {
            val pcm = SquishyCaperSounds.synthesizePcm(kind, 2)
            assertTrue(pcm.size > 1000)
            val peak = pcm.maxOf { abs(it.toInt()) }
            assertTrue("expected audible but subtle peak, got $peak", peak in 500..6000)
        }
    }

    @Test
    fun rapidPokesCycleDiverseEmotions() {
        val engine = SquishyCaperEngine(reducedMotion = false)
        val seen = mutableSetOf<SquishyMood>()
        var dizzyCount = 0
        repeat(14) {
            engine.step(0.1f)
            engine.press(0f, 0f)
            engine.release()
            if (engine.mood == SquishyMood.Dizzy) dizzyCount++
            seen.add(engine.mood)
        }
        assertEquals(1, dizzyCount)
        assertTrue("expected at least 8 distinct moods, got $seen", seen.size >= 8)
    }

    @Test
    fun caperClickerEngineProgression() {
        val engine = CaperClickerEngine()
        repeat(15) { engine.squish(flung = false) }
        assertTrue(engine.capers >= 15.0)
        assertTrue("first-squish" in engine.unlockedAchievements)
        val dropper = CaperClickerEngine.GENERATORS[0]
        assertTrue(engine.buyGenerator(dropper))
        assertEquals(1, engine.owned[dropper.id])
        val before = engine.capers
        engine.tick(10.0)
        assertTrue(engine.capers > before)
        val reward = engine.squish(flung = true)
        assertTrue(reward >= 5.0)
        assertTrue("dizzy-spinner" in engine.unlockedAchievements)
    }
}
