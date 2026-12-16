package chat.caper.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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

    /** Seconds of 60 Hz frames until the caper rests, or null by [limit]. */
    private fun secondsUntilRest(engine: SquishyCaperEngine, limit: Float): Float? {
        val start = engine.elapsed
        while (engine.elapsed - start < limit) {
            if (engine.isIdleAtRest) return engine.elapsed - start
            engine.step(1f / 60f)
        }
        return null
    }

    @Test
    fun idlePlayRestsAfterQuietSecondsUntilTouchedButLoadersKeepPlaying() {
        val engine = SquishyCaperEngine(reducedMotion = false)
        val rested = secondsUntilRest(engine, 20f)!!
        assertTrue("$rested", rested >= SquishyCaperEngine.IDLE_REST_SEC && rested < SquishyCaperEngine.IDLE_REST_SEC + 2f)

        // A squish wakes it before any frame; it rests again only once its reaction has been over a while.
        engine.press(0.1f, 0.1f)
        assertFalse(engine.isIdleAtRest)
        engine.release()
        assertTrue(secondsUntilRest(engine, 30f)!! > SquishyCaperEngine.IDLE_REST_SEC)

        val loader = SquishyCaperEngine(reducedMotion = false, restsWhenIdle = false)
        assertNull(secondsUntilRest(loader, 30f))
        var lowest = 0f
        repeat(60) {
            loader.step(1f / 60f)
            lowest = minOf(lowest, loader.hopY)
        }
        assertTrue("the loader still hops: $lowest", lowest < -0.1f)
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
    fun dizzyRecoveryBlendsSmoothlyAndDeceleratesSpin() {
        val engine = SquishyCaperEngine(reducedMotion = false)
        engine.press(0.2f, 0.1f)
        engine.move(1.4f, -0.7f)
        repeat(10) { engine.step(0.016f) }
        assertTrue(engine.release())
        assertEquals(SquishyMood.Dizzy, engine.mood)
        assertEquals(0f, engine.dizzyRecovery, 0.0001f)

        var lastSpin = engine.dizzySpin
        var earlySpinRate = 0f
        var lateSpinRate = 0f
        var lastRecovery = 0f
        var sawMidRecovery = false

        for (i in 0 until 180) {
            engine.step(0.016f)
            if (engine.mood != SquishyMood.Dizzy) break
            val rawDelta = engine.dizzySpin - lastSpin
            val dSpin = if (rawDelta < 0f) rawDelta + 360f else rawDelta
            assertTrue("dizzySpin must not reverse: $dSpin", dSpin >= 0f && dSpin < 180f)
            lastSpin = engine.dizzySpin

            val recovery = engine.dizzyRecovery
            assertTrue("dizzyRecovery must be monotonic", recovery >= lastRecovery)
            lastRecovery = recovery

            if (recovery == 0f && earlySpinRate == 0f) {
                earlySpinRate = dSpin
            }
            if (recovery in 0.2f..0.8f) {
                sawMidRecovery = true
                val cheek = engine.blushOpacity
                assertTrue("blushOpacity should blend down: $cheek", cheek > 0.2f && cheek < 0.62f)
            }
            if (recovery > 0.7f) {
                lateSpinRate = dSpin
            }
        }

        assertTrue(sawMidRecovery)
        assertTrue("expected near-complete recovery before idle: $lastRecovery", lastRecovery > 0.85f)
        assertTrue("spin should decelerate: late=$lateSpinRate early=$earlySpinRate", lateSpinRate < earlySpinRate * 0.6f)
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
    fun idleBounceIsPacedWhileSquishesRunEveryFrame() {
        val engine = SquishyCaperEngine(reducedMotion = false)
        var sparkled = false
        // Twenty seconds of the paced idle: bounce, sneaky peek, blinks and ambient sparkles.
        repeat(600) {
            engine.step(1f / 30f)
            sparkled = sparkled || engine.particles.isNotEmpty()
            assertFalse("idle at ${engine.elapsed}s", engine.isActiveMotion)
        }
        assertTrue(sparkled)

        engine.press(0f, 0f)
        assertTrue(engine.isActiveMotion)
        engine.release()
        repeat(60) {
            engine.step(1f / 60f)
            assertTrue(engine.isActiveMotion)
        }
        repeat(300) { engine.step(1f / 60f) }
        assertFalse(engine.isActiveMotion)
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

    @Test
    fun squishStrengthPaysForHarderSquishes() {
        assertEquals(0f, SquishyCaperEngine.squishPower(0f, 0.1f), 0f)
        assertEquals(0.5f, SquishyCaperEngine.squishPower(0.6f, 0f), 1e-6f)
        assertEquals(1f, SquishyCaperEngine.squishPower(0f, 3f), 0f)
        assertEquals(0f, SquishyCaperEngine.squishPower(Float.NaN, 0f), 0f)

        // Held still for a second and a half, with or without reduced motion.
        for (reduced in listOf(false, true)) {
            val held = SquishyCaperEngine(reducedMotion = reduced)
            held.press(0f, 0f)
            repeat(30) { held.step(0.05f) }
            held.release()
            assertEquals((1.5f - 0.25f) / 1.75f, held.lastPower, 1e-3f)
        }

        fun earned(flung: Boolean, power: Double) = CaperClickerEngine().squish(flung, power)
        assertEquals(1.0, earned(false, 0.0), 0.0)
        assertEquals(3.0, earned(false, 0.5), 0.0)
        assertEquals(4.0, earned(false, 1.0), 0.0)
        assertEquals(1.0, earned(false, Double.NaN), 0.0)
        assertEquals(8.0, earned(true, 0.5), 0.0)
        assertEquals(10.0, earned(true, 1.0), 0.0)

        val engine = CaperClickerEngine()
        engine.squish(flung = false, power = 0.7)
        assertEquals("+3 BIG SQUISH!", engine.lastEarnedText)
        assertEquals("Squish to harvest capers · Hold or stretch for up to 4× · Fling for up to 10×", engine.tip)
    }

    @Test
    fun caperClickerBulkBuy() {
        val dropper = CaperClickerEngine.GENERATORS[0]
        // 15+18+20+23+27+31+35+40+46+53
        assertEquals(308.0, CaperClickerEngine.bulkCost(dropper, 0, 10), 0.0)
        assertEquals(0 to 0.0, CaperClickerEngine.maxAffordable(dropper, 0, 14.0))
        assertEquals(3 to 53.0, CaperClickerEngine.maxAffordable(dropper, 0, 60.0))
        assertEquals(100, CaperClickerEngine.maxAffordable(dropper, 0, 1e30).first)

        val engine = CaperClickerEngine()
        engine.capers = 307.0
        assertFalse(engine.buyGenerator(dropper, ClickerBuyMode.Ten))
        assertEquals(307.0, engine.capers, 0.0)
        engine.capers = 308.0
        assertTrue(engine.buyGenerator(dropper, ClickerBuyMode.Ten))
        assertEquals(10, engine.owned[dropper.id])
        assertEquals(0.0, engine.capers, 0.0)
        assertFalse(engine.buyGenerator(dropper, ClickerBuyMode.Max))
        engine.capers = 200.0
        assertTrue(engine.buyGenerator(dropper, ClickerBuyMode.Max))
        assertEquals(12, engine.owned[dropper.id])
        assertEquals(69.0, engine.capers, 0.0)
    }

    @Test
    fun caperClickerOfflineEarnings() {
        val now = 1_800_000_000_000L
        fun withOneDropper() = CaperClickerEngine().apply { owned["dropper"] = 1 }

        val twoHours = withOneDropper()
        assertEquals(720.0, twoHours.applyOfflineProgress(now - 2 * 3_600_000L, now), 1e-6)
        assertEquals(720.0, twoHours.capers, 1e-6)
        assertEquals(720.0, twoHours.lifetimeCapers, 1e-6)
        assertEquals("Welcome back! Your Brine Works pickled 720 capers while you were away.", twoHours.banner)

        val thirtySeconds = withOneDropper()
        assertEquals(0.0, thirtySeconds.applyOfflineProgress(now - 30_000L, now), 0.0)
        assertNull(thirtySeconds.banner)
        assertEquals(0.0, withOneDropper().applyOfflineProgress(now + 3_600_000L, now), 0.0)
        assertEquals(0.0, withOneDropper().applyOfflineProgress(null, now), 0.0)

        val tenHours = withOneDropper()
        assertEquals(2_880.0, tenHours.applyOfflineProgress(now - 10 * 3_600_000L, now), 1e-6)
        assertTrue("thousand-capers" in tenHours.unlockedAchievements)

        // Banners clear 4 s after the latest one.
        tenHours.tick(3.9)
        assertTrue(tenHours.banner != null)
        tenHours.tick(0.2)
        assertNull(tenHours.banner)
    }
}
