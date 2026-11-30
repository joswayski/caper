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
    }
}
