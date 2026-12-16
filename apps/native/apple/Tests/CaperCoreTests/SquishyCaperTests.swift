import XCTest
@testable import CaperCore

final class SquishyCaperTests: XCTestCase {
    func testFastLoadsStayCalmWithNoHintOrQuip() {
        let engine = SquishyCaperEngine(reducedMotion: false)
        for _ in 0..<10 {
            engine.step(rawDt: 0.016)
        }
        XCTAssertLessThan(engine.elapsed, SquishyCaperEngine.fastLoadCalmSec)
        XCTAssertEqual(engine.idleRamp(), 0, accuracy: 0.0001)
        XCTAssertEqual(engine.hopY, 0, accuracy: 0.0001)
        XCTAssertEqual(engine.hintOpacity(), 0, accuracy: 0.0001)
        XCTAssertNil(engine.subCaption())
    }

    func testDragAndFlingStretchMalleablyAndSettleCleanly() {
        let engine = SquishyCaperEngine(reducedMotion: false)
        engine.press(nx: 0.2, ny: 0.1)
        engine.move(nx: 1.3, ny: -0.7)
        for _ in 0..<20 {
            engine.step(rawDt: 0.016)
        }
        XCTAssertEqual(engine.mood, .stretched)
        XCTAssertGreaterThan(engine.deform(CGPoint(x: 1, y: 0)).x, 1.1)

        let flung = engine.release()
        XCTAssertTrue(flung)
        XCTAssertEqual(engine.mood, .dizzy)
        XCTAssertFalse(engine.particles.isEmpty)

        for _ in 0..<240 {
            engine.step(rawDt: 0.016)
        }
        XCTAssertLessThan(abs(engine.pull.x), 0.02)
        XCTAssertLessThan(abs(engine.pull.y), 0.02)
        XCTAssertEqual(engine.mood, .idle)
    }

    func testDizzyRecoveryBlendsSmoothlyAndDeceleratesSpin() {
        let engine = SquishyCaperEngine(reducedMotion: false)
        engine.press(nx: 0.2, ny: 0.1)
        engine.move(nx: 1.4, ny: -0.7)
        for _ in 0..<10 {
            engine.step(rawDt: 0.016)
        }
        XCTAssertTrue(engine.release())
        XCTAssertEqual(engine.mood, .dizzy)
        XCTAssertEqual(engine.dizzyRecovery, 0, accuracy: 0.0001)

        var lastSpin = engine.dizzySpin
        var earlySpinRate: CGFloat = 0
        var lateSpinRate: CGFloat = 0
        var lastRecovery: CGFloat = 0
        var sawMidRecovery = false

        for _ in 0..<180 {
            engine.step(rawDt: 0.016)
            if engine.mood != .dizzy { break }
            let rawDelta = engine.dizzySpin - lastSpin
            let dSpin = rawDelta < 0 ? rawDelta + .pi * 2 : rawDelta
            XCTAssertGreaterThanOrEqual(dSpin, 0)
            XCTAssertLessThan(dSpin, .pi)
            lastSpin = engine.dizzySpin

            let recovery = engine.dizzyRecovery
            XCTAssertGreaterThanOrEqual(recovery, lastRecovery)
            lastRecovery = recovery

            if recovery == 0 && earlySpinRate == 0 {
                earlySpinRate = dSpin
            }
            if recovery > 0.2 && recovery < 0.8 {
                sawMidRecovery = true
                XCTAssertGreaterThan(engine.blushOpacity, 0.2)
                XCTAssertLessThan(engine.blushOpacity, 0.62)
            }
            if recovery > 0.7 {
                lateSpinRate = dSpin
            }
        }

        XCTAssertTrue(sawMidRecovery)
        XCTAssertGreaterThan(lastRecovery, 0.85)
        XCTAssertLessThan(lateSpinRate, earlySpinRate * 0.6)
        XCTAssertEqual(engine.mood, .idle)
    }

    /// Seconds of 60 Hz frames until the caper rests, or nil by `limit`.
    private func secondsUntilRest(_ engine: SquishyCaperEngine, limit: CGFloat) -> CGFloat? {
        let start = engine.elapsed
        while engine.elapsed - start < limit {
            if engine.isIdleAtRest { return engine.elapsed - start }
            engine.step(rawDt: 1.0 / 60.0)
        }
        return nil
    }

    func testIdlePlayRestsAfterQuietSecondsUntilTouchedButLoadersKeepPlaying() throws {
        let engine = SquishyCaperEngine(reducedMotion: false)
        let rested = try XCTUnwrap(secondsUntilRest(engine, limit: 20))
        XCTAssertTrue((SquishyCaperEngine.idleRestSec..<SquishyCaperEngine.idleRestSec + 2).contains(rested), "\(rested)")

        // Hovering wakes it before any frame, so hosts start drawing again;
        // it rests again only after the pointer has been gone a while.
        engine.move(nx: 0.5, ny: -0.2)
        XCTAssertFalse(engine.isIdleAtRest)
        engine.step(rawDt: 1.0 / 60.0)
        engine.leave()
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(secondsUntilRest(engine, limit: 20)), SquishyCaperEngine.idleRestSec)

        // So does a squish, counting from when its reaction ends.
        engine.poke(fling: false)
        XCTAssertFalse(engine.isIdleAtRest)
        XCTAssertGreaterThan(try XCTUnwrap(secondsUntilRest(engine, limit: 30)), SquishyCaperEngine.idleRestSec)

        let loader = SquishyCaperEngine(reducedMotion: false)
        loader.restsWhenIdle = false
        XCTAssertNil(secondsUntilRest(loader, limit: 30))
        var lowest: CGFloat = 0
        for _ in 0..<60 {
            loader.step(rawDt: 1.0 / 60.0)
            lowest = min(lowest, loader.hopY)
        }
        XCTAssertLessThan(lowest, -0.1, "the loader still hops")
    }

    func testIdlePlayIsPacedWhileSquishesAndHoverRunEveryFrame() {
        let engine = SquishyCaperEngine(reducedMotion: false)
        engine.restsWhenIdle = false
        var sparkled = false
        // Twenty seconds of a loader's paced idle: bounce, sneaky peek, blinks and sparkles.
        for _ in 0..<600 {
            engine.step(rawDt: 1.0 / 30.0)
            sparkled = sparkled || !engine.particles.isEmpty
            XCTAssertFalse(engine.isActiveMotion, "idle at \(engine.elapsed)s")
        }
        XCTAssertTrue(sparkled)

        engine.press(nx: 0, ny: 0)
        XCTAssertTrue(engine.isActiveMotion)
        engine.release()
        for _ in 0..<60 {
            engine.step(rawDt: 1.0 / 60.0)
            XCTAssertTrue(engine.isActiveMotion, "reacting at \(engine.elapsed)s")
        }
        for _ in 0..<300 { engine.step(rawDt: 1.0 / 60.0) }
        XCTAssertFalse(engine.isActiveMotion)

        // A pointer over it on the Mac follows at full rate.
        engine.move(nx: 0.4, ny: -0.2)
        XCTAssertTrue(engine.isActiveMotion)
        engine.leave()
        XCTAssertFalse(engine.isActiveMotion)

        engine.reset(error: true)
        for _ in 0..<60 { engine.step(rawDt: 1.0 / 30.0) }
        XCTAssertFalse(engine.isActiveMotion, "the error's worried face is its rest")
    }

    func testReducedMotionDisablesBounceWhileSwappingFaces() {
        let engine = SquishyCaperEngine(reducedMotion: true)
        for _ in 0..<60 {
            engine.step(rawDt: 0.016)
        }
        XCTAssertEqual(engine.hopY, 0, accuracy: 0.0001)

        engine.poke(fling: true)
        XCTAssertEqual(engine.pokes, 1)
        XCTAssertEqual(engine.mood, .happy)
        XCTAssertTrue(engine.particles.isEmpty)
    }

    @MainActor func testSynthesizesValidSubtleWavBuffers() {
        for kind in [SquishyCaperSounds.Kind.squish, .boing, .blep, .dizzy] {
            let wav = SquishyCaperSounds.synthesizeWAV(kind: kind, pokeIndex: 2)
            XCTAssertGreaterThan(wav.count, 44)
            XCTAssertEqual(String(data: wav.prefix(4), encoding: .ascii), "RIFF")
            XCTAssertEqual(String(data: wav[8..<12], encoding: .ascii), "WAVE")
        }
    }

    func testRapidPokesCycleDiverseEmotions() {
        let engine = SquishyCaperEngine(reducedMotion: false)
        var seen: [SquishyCaperEngine.Mood] = []
        var dizzyCount = 0
        for _ in 0..<14 {
            engine.step(rawDt: 0.1)
            engine.poke(fling: false)
            if engine.mood == .dizzy { dizzyCount += 1 }
            if !seen.contains(engine.mood) { seen.append(engine.mood) }
        }
        XCTAssertEqual(dizzyCount, 1)
        XCTAssertGreaterThanOrEqual(seen.count, 8)
    }

    @MainActor func testCaperClickerEngineProgression() {
        let engine = CaperClickerEngine(loadSaved: false)
        for _ in 0..<15 {
            engine.squish(flung: false)
        }
        XCTAssertGreaterThanOrEqual(engine.capers, 15)
        XCTAssertTrue(engine.unlockedAchievements.contains("first-squish"))
        let dropper = CaperClickerEngine.generators[0]
        XCTAssertTrue(engine.buyGenerator(dropper))
        XCTAssertEqual(engine.owned[dropper.id], 1)
        let before = engine.capers
        engine.tick(dt: 10)
        XCTAssertGreaterThan(engine.capers, before)
        let flingReward = engine.squish(flung: true)
        XCTAssertGreaterThanOrEqual(flingReward, 5)
        XCTAssertTrue(engine.unlockedAchievements.contains("dizzy-spinner"))
        XCTAssertNotNil(engine.banner)
        engine.tick(dt: CaperClickerEngine.bannerSec)
        XCTAssertNil(engine.banner)
    }

    @MainActor func testCaperClickerSquishStrength() {
        // A fresh engine each time, so no combo bonus.
        func earned(flung: Bool, power: Double) -> Double {
            CaperClickerEngine(loadSaved: false).squish(flung: flung, power: power)
        }
        XCTAssertEqual(earned(flung: false, power: 0), 1)
        XCTAssertEqual(earned(flung: false, power: 0.5), 3)
        XCTAssertEqual(earned(flung: false, power: 1), 4)
        XCTAssertEqual(earned(flung: true, power: 0.5), 8)
        XCTAssertEqual(earned(flung: true, power: 1), 10)
        XCTAssertEqual(earned(flung: false, power: .nan), 1)

        let engine = CaperClickerEngine(loadSaved: false)
        XCTAssertEqual(engine.tip, "Squish to harvest capers · Hold or stretch for up to 4× · Fling for up to 10×")
        engine.squish(flung: false, power: 0.5)
        XCTAssertEqual(engine.lastEarnedText, "+3 BIG SQUISH!")
        engine.squish(flung: false, power: 0.2)
        XCTAssertEqual(engine.lastEarnedText, "+2")
        XCTAssertEqual(CaperClickerEngine.popText(earned: 10, flung: true, power: 1), "+10 FLING!")

        XCTAssertEqual(SquishyCaperEngine.squishPower(stretch: 0, holdSec: 0.1), 0)
        XCTAssertEqual(SquishyCaperEngine.squishPower(stretch: 0.6, holdSec: 0), 0.5, accuracy: 0.0001)
        XCTAssertEqual(SquishyCaperEngine.squishPower(stretch: 2, holdSec: 0), 1)
        XCTAssertEqual(SquishyCaperEngine.squishPower(stretch: 0, holdSec: 3), 1)
        XCTAssertEqual(SquishyCaperEngine.squishPower(stretch: .nan, holdSec: .nan), 0)

        let caper = SquishyCaperEngine(reducedMotion: false)
        caper.press(nx: 0, ny: 0.1)
        for _ in 0..<50 { caper.step(rawDt: 0.05) }
        caper.release()
        XCTAssertEqual(caper.lastPower, 1, accuracy: 0.0001)
    }

    @MainActor func testCaperClickerBulkBuyAndOfflineEarnings() throws {
        let dropper = CaperClickerEngine.generators[0]
        // 15 + 18 + 20 + 23 + 27 + 31 + 35 + 40 + 46 + 53
        XCTAssertEqual(CaperClickerEngine.bulkCost(dropper, owned: 0, quantity: 10), 308)
        let affordable = CaperClickerEngine.maxAffordable(dropper, owned: 0, bank: 320)
        XCTAssertEqual(affordable.count, 10)
        XCTAssertEqual(affordable.cost, 308)

        let bulkSuite = "caper.clicker.tests.bulk"
        let bulkDefaults = try XCTUnwrap(UserDefaults(suiteName: bulkSuite))
        defer { bulkDefaults.removePersistentDomain(forName: bulkSuite) }
        let engine = CaperClickerEngine(loadSaved: false, defaults: bulkDefaults)
        engine.capers = 307
        XCTAssertFalse(engine.buyGenerator(dropper, mode: .ten))
        XCTAssertEqual(engine.capers, 307)
        XCTAssertTrue(engine.buyGenerator(dropper, mode: .max))
        XCTAssertEqual(engine.owned[dropper.id], 9)
        XCTAssertEqual(engine.capers, 307 - CaperClickerEngine.bulkCost(dropper, owned: 0, quantity: 9))
        XCTAssertFalse(engine.purchase(dropper, mode: .max).affordable)

        let suite = "caper.clicker.tests.offline"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        func reopen(awayFor seconds: TimeInterval) -> CaperClickerEngine {
            let saver = CaperClickerEngine(loadSaved: false, defaults: defaults)
            saver.owned = [dropper.id: 1]
            saver.save(now: now.addingTimeInterval(-seconds))
            let loaded = CaperClickerEngine(loadSaved: false, defaults: defaults)
            loaded.load(now: now)
            return loaded
        }
        let twoHours = reopen(awayFor: 2 * 3_600)
        XCTAssertEqual(twoHours.capers, 720, accuracy: 0.001)
        XCTAssertEqual(twoHours.lifetimeCapers, 720, accuracy: 0.001)
        XCTAssertEqual(twoHours.banner, "Welcome back! Your Brine Works pickled 720 capers while you were away.")
        let brief = reopen(awayFor: 30)
        XCTAssertEqual(brief.capers, 0)
        XCTAssertNil(brief.banner)
        let tenHours = reopen(awayFor: 10 * 3_600)
        XCTAssertEqual(tenHours.capers, 2_880, accuracy: 0.001)
        XCTAssertTrue(tenHours.unlockedAchievements.contains("thousand-capers"))
        XCTAssertEqual(CaperClickerEngine.offlineEarnings(cps: 0.2, savedAtMs: nil, nowMs: 1_000_000), 0)
        XCTAssertEqual(CaperClickerEngine.offlineEarnings(cps: 0.2, savedAtMs: 2_000_000, nowMs: 1_000_000), 0)
    }
}
