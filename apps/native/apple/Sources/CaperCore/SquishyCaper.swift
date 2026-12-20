import AVFoundation
import CoreGraphics
import Foundation
import SwiftUI
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Shared spring-physics and malleable Bezier deformation engine for the
/// interactive Squishy Caper loading screen across iOS (UIKit/SwiftUI) and macOS (AppKit).
public final class SquishyCaperEngine {
    public enum Mood: Equatable {
        case idle, squished, stretched, happy, blep, dizzy, worried
        case love, starry, smug, shy, giggle, surprised, sleepy
        case yay, wink, cool
    }

    public enum ParticleKind {
        case bubble, star, heart
    }

    public struct Particle {
        public var kind: ParticleKind
        public var x: CGFloat
        public var y: CGFloat
        public var vx: CGFloat
        public var vy: CGFloat
        public var size: CGFloat
        public var age: CGFloat
        public var maxAge: CGFloat
        public var rotation: CGFloat
        public var spin: CGFloat
        /// An idle sparkle, not a reaction's burst.
        public var ambient = false
    }

    public struct Callout {
        public var text: String
        public var x: CGFloat
        public var y: CGFloat
        public var age: CGFloat
        public var maxAge: CGFloat
    }

    public struct Cubic {
        public let c1: CGPoint
        public let c2: CGPoint
        public let to: CGPoint
    }

    public static let fastLoadCalmSec: CGFloat = 0.22
    public static let idleRampDurationSec: CGFloat = 0.35
    public static let hintDelaySec: CGFloat = 2.0
    /// Final window of a dizzy spin where spirals slow down and blend smoothly back into normal eyes and smile.
    public static let dizzyRecoverSec: CGFloat = 0.55
    /// Window over which dizzy spiral spin decelerates smoothly before recovery finishes.
    public static let dizzySlowdownSec: CGFloat = 0.85
    /// After this long without a touch, hover or reaction, a resting caper
    /// winds its idle play down and holds still until touched.
    public static let idleRestSec: CGFloat = 8.0
    public static let quipDelaySec: CGFloat = 2.6

    public static let waitingQuips: [String] = [
        "waking up the capers…",
        "polishing the brine jar…",
        "tuning the voice pipes…",
        "rounding up your channels…",
        "still going — squish away",
    ]

    public static let pokeCallouts: [String] = [
        "boing!", "squish!", "bloop!", "plop!", "bonk!", "giggle!", "extra briny!", "sparkly!",
    ]

    private static let releaseMoodCycle: [Mood] = [
        .happy, .giggle, .surprised, .shy, .blep, .love, .smug, .starry,
        .happy, .shy, .giggle, .sleepy, .starry, .blep, .love, .smug,
    ]
    /// Faces for a real pull that wasn't hard enough to fling.
    private static let pullMoodCycle: [Mood] = [
        .yay, .wink, .cool, .giggle, .starry, .yay, .surprised, .wink, .love, .cool,
    ]
    /// Release thresholds in caper radii, matching web: a pull must travel past `pullTravel`,
    /// and only a big stretch or a long drag flings.
    static let stretchedFaceStretch: CGFloat = 0.6
    static let pullTravel: CGFloat = 0.4
    static let flingStretch: CGFloat = 0.95
    static let flingTravel: CGFloat = 1.6
    private static let flingCallouts = ["wheee!", "spinny!", "woozy!", "weee!"]
    private static let rapidDizzyCallouts = ["whoaaa!", "too fast!", "so dizzy!"]

    private static func pickWord(_ words: [String], pokes: Int) -> String {
        words[max(0, pokes - 1) % words.count]
    }

    private static func calloutForMood(_ mood: Mood, pokes: Int) -> String {
        switch mood {
        case .happy: return pickWord(["boing!", "squish!", "bloop!", "plop!"], pokes: pokes)
        case .giggle: return pickWord(["hehehe!", "giggle!", "tickles!"], pokes: pokes)
        case .surprised: return pickWord(["oh!", "boop!", "bonk!", "huh?!"], pokes: pokes)
        case .shy: return pickWord(["eep!", "heehee", "stahp~"], pokes: pokes)
        case .blep: return pickWord(["blep!", "mlem!", "extra briny!"], pokes: pokes)
        case .love: return pickWord(["aww ♥", "luv u!", "sweet!"], pokes: pokes)
        case .smug: return pickWord(["heh.", "smooth.", "nice."], pokes: pokes)
        case .starry: return pickWord(["sparkly!", "ooh!", "shiny!"], pokes: pokes)
        case .sleepy: return pickWord(["yawn…", "cozy…", "zzz"], pokes: pokes)
        case .yay: return pickWord(["yay!", "sproing!", "again!"], pokes: pokes)
        case .wink: return pickWord(["wink!", "gotcha~", "hehe ;)"], pokes: pokes)
        case .cool: return pickWord(["cool.", "chill.", "no sweat."], pokes: pokes)
        case .dizzy: return pickWord(flingCallouts, pokes: pokes)
        default: return pickWord(pokeCallouts, pokes: pokes)
        }
    }

    /// Authentic Caper silhouette from apps/web/public/caper-face.svg normalized around (989.5, 170.5) / 70.
    public static let bodyStart = CGPoint(x: -0.1499, y: -0.7697)
    public static let bodySegments: [Cubic] = [
        Cubic(c1: CGPoint(x: -0.2009, y: -0.7586), c2: CGPoint(x: -0.3038, y: -0.7198), to: CGPoint(x: -0.3785, y: -0.6835)),
        Cubic(c1: CGPoint(x: -0.4429, y: -0.6529), c2: CGPoint(x: -0.4629, y: -0.5729), to: CGPoint(x: -0.5300, y: -0.5657)),
        Cubic(c1: CGPoint(x: -0.5943, y: -0.5586), c2: CGPoint(x: -0.6186, y: -0.5800), to: CGPoint(x: -0.6957, y: -0.5057)),
        Cubic(c1: CGPoint(x: -0.9529, y: -0.2800), c2: CGPoint(x: -1.0100, y: 0.0486), to: CGPoint(x: -0.8514, y: 0.3271)),
        Cubic(c1: CGPoint(x: -0.7314, y: 0.6329), c2: CGPoint(x: -0.3957, y: 0.8014), to: CGPoint(x: 0.0200, y: 0.7900)),
        Cubic(c1: CGPoint(x: 0.3171, y: 0.8014), c2: CGPoint(x: 0.5709, y: 0.6866), to: CGPoint(x: 0.7647, y: 0.4931)),
        Cubic(c1: CGPoint(x: 0.9256, y: 0.3325), c2: CGPoint(x: 0.9923, y: 0.1859), to: CGPoint(x: 0.9927, y: -0.0077)),
        Cubic(c1: CGPoint(x: 0.9934, y: -0.3826), c2: CGPoint(x: 0.7260, y: -0.6918), to: CGPoint(x: 0.3327, y: -0.7707)),
        Cubic(c1: CGPoint(x: 0.1988, y: -0.7976), c2: CGPoint(x: -0.0243, y: -0.7972), to: bodyStart),
    ]

    public static let leftEyeAnchor = CGPoint(x: -0.286, y: 0.071)
    public static let rightEyeAnchor = CGPoint(x: 0.448, y: -0.143)
    public static let mouthAnchor = CGPoint(x: 0.095, y: 0.150)
    public static let leftCheekAnchor = CGPoint(x: -0.450, y: 0.250)
    public static let rightCheekAnchor = CGPoint(x: 0.560, y: 0.050)
    public static let shineStart = CGPoint(x: 0.803, y: 0.226)
    public static let shineCubic = Cubic(
        c1: CGPoint(x: 0.759, y: 0.311),
        c2: CGPoint(x: 0.674, y: 0.403),
        to: CGPoint(x: 0.582, y: 0.467)
    )
    public static let topShineStart = CGPoint(x: -0.340, y: -0.560)
    public static let topShineCubic = Cubic(
        c1: CGPoint(x: -0.120, y: -0.660),
        c2: CGPoint(x: 0.180, y: -0.640),
        to: CGPoint(x: 0.380, y: -0.520)
    )

    public var elapsed: CGFloat = 0
    public var reducedMotion: Bool
    public var error: Bool = false
    /// False for loading indicators, whose idle play never rests.
    public var restsWhenIdle = true
    /// `elapsed` at the last touch, hover or reaction.
    private var activeAt: CGFloat = 0

    public var pressed = false
    public var hovering = false
    private var dragTarget = CGPoint.zero
    private var dragStart = CGPoint.zero
    private var dragTravel: CGFloat = 0
    private var hoverPoint = CGPoint.zero
    private var pressedAt: CGFloat = 0
    /// How hard the last released squish was, 0 to 1 (see `squishPower`).
    public private(set) var lastPower: CGFloat = 0

    public var pull = CGPoint.zero
    private var pullVelocity = CGPoint.zero
    public var squish: CGFloat = 0
    private var squishVelocity: CGFloat = 0
    public var spin: CGFloat = 0
    private var spinVelocity: CGFloat = 0

    private var hopPhase: CGFloat = 0
    public var hopY: CGFloat = 0
    public var idleSquish: CGFloat = 0
    public var look = CGPoint.zero
    private var blinkTimer: CGFloat = 2.2
    public var blinkProgress: CGFloat = 0

    public var pokes = 0
    private var rapidPokes = 0
    private var lastPokeElapsed: CGFloat = -10
    public var mood: Mood = .idle
    private var moodTimer: CGFloat = 0
    /// Monotonically integrated dizzy eye spiral angle (radians) so spin decelerates smoothly without reversing.
    public var dizzySpin: CGFloat = 0
    private var ambientSparkleTimer: CGFloat = 0.72
    private var nextID = 1
    public var particles: [Particle] = []
    public var callout: Callout?

    /// Nothing moves: with reduced motion once a reaction ends, otherwise
    /// once a resting caper's idle play has wound down.
    public var isIdleAtRest: Bool {
        !pressed && mood == .idle && particles.isEmpty && callout == nil
            && abs(squish) < 0.002 && abs(squishVelocity) < 0.002
            && (reducedMotion || woundDown)
    }

    /// Someone is moving the caper, or its reaction plays: draw every display
    /// frame (web's `isActiveMotion`). Otherwise only the gentle idle bounce,
    /// peek, blink and sparkles play, at about 30 fps. The peek's lean stays
    /// under 0.1 rad and 1 rad/s; a squish's spin settles before its face does.
    public var isActiveMotion: Bool {
        pressed || hovering || mood != (error ? Mood.worried : Mood.idle) || callout != nil
            || particles.contains { !$0.ambient }
            || [squish, squishVelocity, pull.x, pull.y, pullVelocity.x, pullVelocity.y].contains { abs($0) > 0.002 }
            || abs(spin) > 0.1 || abs(spinVelocity) > 1
    }

    private var woundDown: Bool {
        !hovering && restRamp() == 0 && blinkProgress == 0
            && [hopY, idleSquish, look.x, look.y, spin, spinVelocity, pull.x, pull.y, pullVelocity.x, pullVelocity.y]
                .allSatisfy { abs($0) < 0.002 }
    }

    /// 1 while the idle play runs; winds to 0 once a resting caper has gone
    /// `idleRestSec` without interaction.
    private func restRamp() -> CGFloat {
        guard restsWhenIdle else { return 1 }
        return 1 - Self.smoothstep((elapsed - activeAt - Self.idleRestSec) / Self.idleRampDurationSec)
    }

    public init(reducedMotion: Bool = false) {
        self.reducedMotion = reducedMotion
    }

    public func reset(error: Bool = false) {
        elapsed = 0
        activeAt = 0
        self.error = error
        pressed = false
        hovering = false
        dragTarget = .zero
        dragStart = .zero
        dragTravel = 0
        hoverPoint = .zero
        pull = .zero
        pullVelocity = .zero
        squish = 0
        squishVelocity = 0
        spin = 0
        spinVelocity = 0
        hopPhase = 0
        hopY = 0
        idleSquish = 0
        look = .zero
        blinkTimer = 2.2
        blinkProgress = 0
        pokes = 0
        rapidPokes = 0
        lastPokeElapsed = -10
        pressedAt = 0
        lastPower = 0
        mood = error ? .worried : .idle
        moodTimer = 0
        dizzySpin = 0
        ambientSparkleTimer = 0.72
        particles = []
        callout = nil
    }

    public var totalSquish: CGFloat { squish + idleSquish }
    /// Smooth 0...1 recovery blend during the tail of a dizzy mood so spiral eyes,
    /// wavy mouth, and rosy blush ease back into the normal idle face instead of snapping.
    public var dizzyRecovery: CGFloat {
        guard mood == .dizzy, !error, moodTimer < Self.dizzyRecoverSec else { return 0 }
        return Self.smoothstep(1 - moodTimer / Self.dizzyRecoverSec)
    }
    public var showBlush: Bool {
        mood == .squished || mood == .happy || mood == .blep || mood == .dizzy
            || mood == .love || mood == .starry || mood == .shy || mood == .giggle
            || mood == .yay || mood == .wink
    }
    public var blushOpacity: CGFloat {
        if error { return 0 }
        if mood == .shy || mood == .love { return 0.78 }
        let idleBlush: CGFloat = hovering ? 0.44 : 0.28 * idleRamp()
        if mood == .dizzy {
            let recover = dizzyRecovery
            return 0.62 + (idleBlush - 0.62) * recover
        }
        if showBlush { return 0.62 }
        return idleBlush
    }

    /// Sneaky "crossing the street" left/right eye look when idle.
    public static func sneakyPeekGaze(elapsed: CGFloat) -> (lookX: CGFloat, lookY: CGFloat, lean: CGFloat) {
        if elapsed <= fastLoadCalmSec { return (0, 0, 0) }
        let t = (elapsed - fastLoadCalmSec).truncatingRemainder(dividingBy: 3.5)
        if t < 0.14 { return (0, -0.04, 0) }
        if t < 0.68 { return (-1.18, -0.08, -0.038) }
        if t < 1.24 { return (1.18, -0.08, 0.038) }
        if t < 1.60 { return (-0.92, -0.05, -0.028) }
        if t < 2.02 { return (0, 0.04, 0) }
        let rest = t - 2.02
        return (sin(rest * 2.1) * 0.34, cos(rest * 1.6) * 0.14, 0)
    }

    public func idleRamp() -> CGFloat {
        if error || reducedMotion { return 0 }
        return Self.smoothstep((elapsed - Self.fastLoadCalmSec) / Self.idleRampDurationSec)
    }

    public func hintOpacity() -> CGFloat {
        if error || pokes > 0 || pressed { return 0 }
        return Self.smoothstep((elapsed - Self.hintDelaySec) / 0.45)
    }

    public func subCaption() -> String? {
        if error { return nil }
        if pokes > 0 {
            if mood == .dizzy { return "whoaaa—dizzy!!" }
            if mood == .blep { return "blep." }
            if mood == .love { return "aww, thanks!" }
            if mood == .starry { return "oooh, shiny!" }
            if mood == .smug { return "too smooth." }
            if mood == .shy { return "heehee, stop it~" }
            if mood == .giggle { return "hey, that tickles!" }
            if mood == .surprised { return "whoa, boop!" }
            if mood == .sleepy { return "five more minutes…" }
            if mood == .yay { return "again, again!" }
            if mood == .wink { return "you're fun ;)" }
            if mood == .cool { return "stretched, not stirred." }
            if pokes >= 10 { return "\(pokes) squishes! new record?" }
            if pokes >= 6 { return "okay okay, still loading!" }
            if pokes >= 3 { return "hey, that tickles!" }
            if pokes == 2 { return "squishy, right?" }
            return "boing!"
        }
        guard elapsed >= Self.quipDelaySec else { return nil }
        let idx = Int((elapsed - Self.quipDelaySec) / 3.4) % Self.waitingQuips.count
        return Self.waitingQuips[max(0, idx)]
    }

    public func press(nx: CGFloat, ny: CGFloat) {
        pressed = true
        dragStart = CGPoint(x: Self.clamp(nx, -1.5, 1.5), y: Self.clamp(ny, -1.5, 1.5))
        dragTarget = CGPoint(x: Self.clamp(nx * 0.25, -0.35, 0.35), y: Self.clamp(ny * 0.25, -0.35, 0.35))
        dragTravel = 0
        pressedAt = elapsed

        if reducedMotion {
            pokes += 1
            let cycle: [Mood] = [.happy, .giggle, .blep, .love, .starry, .shy, .smug, .surprised, .sleepy, .yay, .wink, .cool]
            mood = cycle[(pokes - 1) % cycle.count]
            moodTimer = 1.6
            callout = Callout(
                text: Self.calloutForMood(mood, pokes: pokes),
                x: 0, y: -0.95, age: 0, maxAge: 0.95
            )
            return
        }

        squishVelocity += 4.2
        mood = .squished
        moodTimer = 0
    }

    public func move(nx: CGFloat, ny: CGFloat) {
        hovering = true
        hoverPoint = CGPoint(x: Self.clamp(nx, -2.5, 2.5), y: Self.clamp(ny, -2.5, 2.5))
        guard pressed, !reducedMotion else { return }

        let dx = nx - dragStart.x
        let dy = ny - dragStart.y
        let nextX = Self.rubberBand(dx * 0.95, limit: 1.15)
        let nextY = Self.rubberBand(dy * 0.95, limit: 1.15)
        dragTravel = max(dragTravel, hypot(dx, dy))
        dragTarget = CGPoint(x: nextX, y: nextY)
        mood = hypot(nextX, nextY) > Self.stretchedFaceStretch ? .stretched : .squished
    }

    public func leave() {
        hovering = false
    }

    @discardableResult
    public func release() -> Bool {
        guard pressed else { return false }
        pressed = false
        let stretch = hypot(pull.x, pull.y)
        lastPower = Self.squishPower(stretch: max(stretch, dragTravel * 0.8), holdSec: elapsed - pressedAt)
        if reducedMotion { return false }

        let flung = stretch > Self.flingStretch || dragTravel > Self.flingTravel
        let pulled = dragTravel > Self.pullTravel

        let sinceLast = elapsed - lastPokeElapsed
        rapidPokes = sinceLast < 0.85 ? rapidPokes + 1 : 1
        lastPokeElapsed = elapsed
        pokes += 1

        squishVelocity -= flung ? 9.5 : 7.4
        pullVelocity.x -= pull.x * 5.2
        pullVelocity.y -= pull.y * 5.2

        let rapidBurst = !flung && rapidPokes >= 9
        if flung || rapidBurst {
            rapidPokes = 0
            let dir: CGFloat = pull.x >= 0 ? 1 : -1
            spinVelocity += dir * (flung ? 14.5 : 12.0)
            mood = .dizzy
            moodTimer = 2.1
            spawnParticles(count: 8, bias: .star)
            let word = flung
                ? Self.pickWord(Self.flingCallouts, pokes: pokes)
                : Self.pickWord(Self.rapidDizzyCallouts, pokes: pokes)
            callout = Callout(
                text: word,
                x: Self.clamp(pull.x * 0.4, -0.5, 0.5), y: -0.95, age: 0, maxAge: 0.95
            )
        } else {
            let dir: CGFloat = pokes.isMultiple(of: 2) ? 1 : -1
            let cycle = pulled ? Self.pullMoodCycle : Self.releaseMoodCycle
            let nextMood = cycle[(pokes - 1) % cycle.count]
            let spinBoost: CGFloat = pulled ? 5.2 : (nextMood == .blep || nextMood == .starry) ? 4.5 : (nextMood == .sleepy ? 1.8 : 3.2)
            spinVelocity += dir * spinBoost
            mood = nextMood
            moodTimer = (pulled || nextMood == .blep || nextMood == .love || nextMood == .starry) ? 1.9 : 1.6
            let bias: ParticleKind? = (nextMood == .love || nextMood == .shy)
                ? .heart : (nextMood == .starry || nextMood == .yay || nextMood == .wink ? .star : nil)
            let count = (nextMood == .love || nextMood == .starry || nextMood == .yay) ? 6 : 4
            spawnParticles(count: count, bias: bias)
            callout = Callout(
                text: Self.calloutForMood(nextMood, pokes: pokes),
                x: dir * 0.18, y: -0.92, age: 0, maxAge: 0.95
            )
        }

        dragTarget = .zero
        return flung
    }

    /// How hard a squish was, 0 to 1: how far it was stretched (full at 1.2 caper radii) or how
    /// long it was held (full at 2 s), whichever is more. A quick tap is 0. Mirrors web's `squishPower`.
    public static func squishPower(stretch: CGFloat, holdSec: CGFloat) -> CGFloat {
        let power = max(stretch / 1.2, (holdSec - 0.25) / 1.75)
        return power.isFinite ? Self.clamp(power, 0, 1) : 0
    }

    public func poke(fling: Bool = false) {
        press(nx: fling ? 0.8 : 0, ny: fling ? -0.3 : 0.1)
        if !reducedMotion {
            if fling {
                pull = CGPoint(x: 1.0, y: -0.42)
                dragTravel = 1.8
            } else {
                squish = 0.36
                pull = CGPoint(x: pokes.isMultiple(of: 2) ? 0.16 : -0.16, y: 0.12)
            }
        }
        release()
    }

    public func step(rawDt: CGFloat) {
        let dt = rawDt.isFinite ? Self.clamp(rawDt, 0, 0.05) : 0
        guard dt > 0 else { return }
        elapsed += dt

        if !pressed, mood == .dizzy {
            let slowdown: CGFloat = moodTimer < Self.dizzySlowdownSec
                ? Self.smoothstep(1 - moodTimer / Self.dizzySlowdownSec)
                : 0
            let speedFactor: CGFloat = 0.12 + 0.88 * (1 - slowdown)
            dizzySpin = (dizzySpin + dt * 5.6 * speedFactor).truncatingRemainder(dividingBy: .pi * 2)
        }
        if !pressed, moodTimer > 0 {
            moodTimer = max(0, moodTimer - dt)
            if moodTimer == 0 { mood = error ? .worried : .idle }
        }

        if var c = callout {
            c.age += dt
            callout = c.age >= c.maxAge ? nil : c
        }

        if pressed || hovering || moodTimer > 0 || callout != nil { activeAt = elapsed }

        if reducedMotion {
            hopY = 0; idleSquish = 0; blinkProgress = 0; look = .zero
            return
        }

        var remaining = dt
        let maxStep: CGFloat = 1.0 / 60.0
        while remaining > 1e-5 {
            let h = min(remaining, maxStep)
            stepSub(dt: h)
            remaining -= h
        }
    }

    private func stepSub(dt: CGFloat) {
        let rest = restRamp()
        let ramp = idleRamp() * rest

        let pullK: CGFloat = pressed ? 340 : 250
        let pullC: CGFloat = pressed ? 24 : 11.2
        let tx: CGFloat = pressed ? dragTarget.x : 0
        let ty: CGFloat = pressed ? dragTarget.y : 0
        pullVelocity.x += ((tx - pull.x) * pullK - pullVelocity.x * pullC) * dt
        pullVelocity.y += ((ty - pull.y) * pullK - pullVelocity.y * pullC) * dt
        pull.x = Self.clamp(pull.x + pullVelocity.x * dt, -1.45, 1.45)
        pull.y = Self.clamp(pull.y + pullVelocity.y * dt, -1.45, 1.45)

        let squishTarget: CGFloat = pressed ? max(0.14, 0.44 - hypot(dragTarget.x, dragTarget.y) * 0.25) : 0
        let squishK: CGFloat = pressed ? 310 : 285
        let squishC: CGFloat = pressed ? 22 : 11.6
        squishVelocity += ((squishTarget - squish) * squishK - squishVelocity * squishC) * dt
        squish = Self.clamp(squish + squishVelocity * dt, -0.65, 0.72)

        let sneaky = (!pressed && !hovering && !error) ? Self.sneakyPeekGaze(elapsed: elapsed) : nil
        let spinTarget: CGFloat
        if pressed {
            spinTarget = Self.clamp(pull.x * 0.28, -0.35, 0.35)
        } else if hovering && !error {
            spinTarget = Self.clamp(hoverPoint.x * 0.045, -0.06, 0.06)
        } else {
            spinTarget = (sneaky?.lean ?? 0) * ramp
        }
        let spinK: CGFloat = pressed ? 180 : 125
        let spinC: CGFloat = pressed ? 18 : 8.4
        spinVelocity += ((spinTarget - spin) * spinK - spinVelocity * spinC) * dt
        spin = Self.clamp(spin + spinVelocity * dt, -.pi * 3, .pi * 3)

        if !pressed && !error && ramp > 0 {
            hopPhase += dt * 4.35
            let raw = sin(hopPhase)
            let bounce = max(0, raw)
            let land = max(0, -raw)
            let targetHop = -bounce * bounce * 0.24 * ramp
            let targetSquish = (land * 0.14 - bounce * 0.09) * ramp
            let blend = min(1, dt * 12)
            hopY += (targetHop - hopY) * blend
            idleSquish += (targetSquish - idleSquish) * blend

            ambientSparkleTimer -= dt
            if ambientSparkleTimer <= 0 {
                ambientSparkleTimer = 1.05 + CGFloat((nextID * 23) % 5) * 0.14
                if particles.count < 4 { spawnAmbientSparkle() }
            }
        } else {
            let blend = min(1, dt * 14)
            hopY += (0 - hopY) * blend
            idleSquish += (0 - idleSquish) * blend
        }

        let targetLook: CGPoint
        if pressed {
            targetLook = CGPoint(x: Self.clamp(pull.x * 0.95, -1.2, 1.2), y: Self.clamp(pull.y * 0.95, -1.0, 1.0))
        } else if hovering {
            targetLook = CGPoint(x: Self.clamp(hoverPoint.x * 0.72, -1.25, 1.25), y: Self.clamp(hoverPoint.y * 0.65, -1.0, 1.0))
        } else if let sneaky, ramp > 0 {
            targetLook = CGPoint(x: sneaky.lookX * ramp, y: sneaky.lookY * ramp)
        } else {
            targetLook = .zero
        }
        let gazeBlend = min(1, dt * 14)
        look.x += (targetLook.x - look.x) * gazeBlend
        look.y += (targetLook.y - look.y) * gazeBlend

        // Resting eyes stay open: a blink in progress finishes, the next waits.
        if rest > 0 || blinkTimer < 0.14 {
            blinkTimer -= dt
            if blinkTimer <= 0 {
                blinkTimer = 2.6 + CGFloat(Int(elapsed * 13) % 7) * 0.28
            }
        }
        blinkProgress = blinkTimer < 0.14 ? sin((blinkTimer / 0.14) * .pi) : 0

        let dragDecay = pow(0.25, dt)
        particles = particles.compactMap { var p = $0
            p.age += dt
            if p.age >= p.maxAge { return nil }
            p.vy += 1.65 * dt
            p.x += p.vx * dt
            p.y += p.vy * dt
            p.vx *= dragDecay
            p.rotation += p.spin * dt
            return p
        }
    }

    private func spawnAmbientSparkle() {
        let kinds: [ParticleKind] = [.star, .bubble, .heart, .bubble]
        nextID += 1
        let side: CGFloat = nextID.isMultiple(of: 2) ? 1 : -1
        let angle = -.pi / 2 + side * (0.45 + CGFloat((nextID * 17) % 5) * 0.12)
        particles.append(Particle(
            kind: kinds[nextID % kinds.count],
            x: side * (0.62 + CGFloat((nextID * 13) % 4) * 0.08),
            y: -0.35 + CGFloat((nextID * 11) % 4) * 0.12,
            vx: cos(angle) * 0.62,
            vy: sin(angle) * 0.78 - 0.25,
            size: 0.072 + CGFloat((nextID * 7) % 3) * 0.014,
            age: 0,
            maxAge: 0.85,
            rotation: angle,
            spin: side * 2.4,
            ambient: true
        ))
        if particles.count > 16 {
            particles.removeFirst(particles.count - 16)
        }
    }

    private func spawnParticles(count: Int, bias: ParticleKind?) {
        let kinds: [ParticleKind]
        switch bias {
        case .heart:
            kinds = [.heart, .heart, .bubble, .star]
        case .star:
            kinds = [.star, .bubble, .star, .bubble, .heart]
        default:
            kinds = [.bubble, .bubble, .star, .heart]
        }
        let denom = CGFloat(max(1, count - 1))
        for i in 0..<count {
            nextID += 1
            let jitter = (CGFloat((nextID * 37) % 10) - 5) * 0.04
            let angle = -.pi * 0.88 + (.pi * 0.76 * CGFloat(i)) / denom + jitter
            let speed = 1.45 + CGFloat((nextID * 53) % 10) * 0.12
            particles.append(Particle(
                kind: kinds[(nextID + i) % kinds.count],
                x: pull.x * 0.35 + cos(angle) * 0.55,
                y: pull.y * 0.35 + sin(angle) * 0.45,
                vx: cos(angle) * speed,
                vy: sin(angle) * speed - 0.55,
                size: 0.085 + CGFloat((nextID * 19) % 5) * 0.018,
                age: 0,
                maxAge: 0.65 + CGFloat((nextID * 29) % 5) * 0.08,
                rotation: angle,
                spin: i.isMultiple(of: 2) ? 3.8 : -3.8
            ))
        }
        if particles.count > 16 {
            particles.removeFirst(particles.count - 16)
        }
    }

    public func deform(_ p: CGPoint, faceParallax: CGFloat = 0) -> CGPoint {
        let s = Self.clamp(totalSquish, -0.58, 0.65)
        let sy = Self.clamp(1 - s * 0.4, 0.58, 1.45)
        var sx = 1 / sqrt(sy)
        if s > 0 && p.y > 0 { sx += p.y * s * 0.18 }

        var x = p.x * sx
        var y = p.y * sy

        let pullMag = hypot(pull.x, pull.y)
        if pullMag > 0.001 {
            let ux = pull.x / pullMag
            let uy = pull.y / pullMag
            let along = p.x * ux + p.y * uy
            let perp = -p.x * uy + p.y * ux
            let pullWeight = 0.42 + 0.58 * Self.clamp(along, -0.45, 1.0)
            let cinch = 1 - 0.14 * min(pullMag, 1.15)
            let stretchAlong = along + pullMag * 0.56 * pullWeight
            let cinchedPerp = perp * cinch
            let pulledX = stretchAlong * ux - cinchedPerp * uy
            let pulledY = stretchAlong * uy + cinchedPerp * ux
            let blend = min(1, pullMag * 1.4)
            x += (pulledX - p.x) * blend
            y += (pulledY - p.y) * blend
        }

        if faceParallax > 0 {
            x += pull.x * faceParallax
            y += pull.y * faceParallax
        }

        if abs(spin) > 0.0005 {
            let c = cos(spin), sn = sin(spin)
            let rx = x * c - y * sn
            let ry = x * sn + y * c
            x = rx; y = ry
        }

        let settleY: CGFloat = s > 0 ? s * 0.14 : 0
        y += hopY + settleY
        return CGPoint(x: x, y: y)
    }

    private static func clamp(_ v: CGFloat, _ lo: CGFloat, _ hi: CGFloat) -> CGFloat {
        min(hi, max(lo, v))
    }

    private static func smoothstep(_ t: CGFloat) -> CGFloat {
        let c = clamp(t, 0, 1)
        return c * c * (3 - 2 * c)
    }

    private static func rubberBand(_ value: CGFloat, limit: CGFloat) -> CGFloat {
        let sign: CGFloat = value < 0 ? -1 : 1
        return sign * limit * tanh(abs(value) / limit)
    }
}

/// CoreGraphics renderer shared by UIKit (iOS) and AppKit (macOS).
public enum SquishyCaperRenderer {
    public static func draw(in ctx: CGContext, bounds: CGRect, engine: SquishyCaperEngine, isLightTheme: Bool) {
        let scale = min(bounds.width, bounds.height) / 200.0
        let cx = bounds.midX
        let cy = bounds.midY + 4.0 * scale
        let radius = 52.0 * scale

        let mapBody: (CGPoint) -> CGPoint = { pt in
            let d = engine.deform(pt, faceParallax: 0)
            return CGPoint(x: cx + d.x * radius, y: cy + d.y * radius)
        }
        let mapFace: (CGPoint, CGFloat, CGFloat) -> CGPoint = { pt, ex, ey in
            let d = engine.deform(CGPoint(x: pt.x + ex, y: pt.y + ey), faceParallax: 0.09)
            return CGPoint(x: cx + d.x * radius, y: cy + d.y * radius)
        }

        // 1. Soft ground shadow
        let totalSquish = engine.totalSquish
        let shadowRx = max(20, (44 + totalSquish * 14) * (1 + engine.hopY * 0.85)) * scale
        let shadowRy = max(4, (8.5 + totalSquish * 2) * (1 + engine.hopY * 0.65)) * scale
        let shadowCx = cx + engine.pull.x * radius * 0.24
        let shadowCy = cy + 54 * scale
        let shadowAlpha = max(0.10, 0.28 + engine.hopY * 0.4) * (isLightTheme ? 0.48 : 1.0)
        ctx.setFillColor(CGColor(srgbRed: 0.06, green: 0.09, blue: 0.16, alpha: shadowAlpha))
        ctx.fillEllipse(in: CGRect(x: shadowCx - shadowRx, y: shadowCy - shadowRy, width: shadowRx * 2, height: shadowRy * 2))

        // 2. Malleable Caper berry body
        let body = CGMutablePath()
        body.move(to: mapBody(SquishyCaperEngine.bodyStart))
        for seg in SquishyCaperEngine.bodySegments {
            body.addCurve(to: mapBody(seg.to), control1: mapBody(seg.c1), control2: mapBody(seg.c2))
        }
        body.closeSubpath()

        ctx.addPath(body)
        ctx.setFillColor(CGColor(srgbRed: 99 / 255, green: 142 / 255, blue: 70 / 255, alpha: 1))
        ctx.fillPath()
        ctx.addPath(body)
        ctx.setStrokeColor(CGColor(srgbRed: 55 / 255, green: 84 / 255, blue: 38 / 255, alpha: 1))
        ctx.setLineWidth(1.5 * scale)
        ctx.setLineJoin(.round)
        ctx.strokePath()

        // 3. Soft specular top sheen + iconic lower-right shine
        ctx.setLineCap(.round)
        let topShine = CGMutablePath()
        topShine.move(to: mapBody(SquishyCaperEngine.topShineStart))
        topShine.addCurve(
            to: mapBody(SquishyCaperEngine.topShineCubic.to),
            control1: mapBody(SquishyCaperEngine.topShineCubic.c1),
            control2: mapBody(SquishyCaperEngine.topShineCubic.c2)
        )
        ctx.addPath(topShine)
        ctx.setStrokeColor(CGColor(srgbRed: 122 / 255, green: 168 / 255, blue: 92 / 255, alpha: 0.55))
        ctx.setLineWidth(4.2 * scale)
        ctx.strokePath()

        let shine = CGMutablePath()
        shine.move(to: mapBody(SquishyCaperEngine.shineStart))
        shine.addCurve(
            to: mapBody(SquishyCaperEngine.shineCubic.to),
            control1: mapBody(SquishyCaperEngine.shineCubic.c1),
            control2: mapBody(SquishyCaperEngine.shineCubic.c2)
        )
        ctx.addPath(shine)
        ctx.setStrokeColor(CGColor(srgbRed: 192 / 255, green: 224 / 255, blue: 168 / 255, alpha: 0.42))
        ctx.setLineWidth(3.1 * scale)
        ctx.strokePath()

        // 4. Face (eyes, rosy blush, mouth)
        let tilt = engine.spin - 16 * .pi / 180
        let gazeX = engine.look.x * 0.165
        let gazeY = engine.look.y * 0.115
        let leftEye = mapFace(SquishyCaperEngine.leftEyeAnchor, gazeX, gazeY)
        let rightEye = mapFace(SquishyCaperEngine.rightEyeAnchor, gazeX, gazeY)
        let mouth = mapFace(SquishyCaperEngine.mouthAnchor, gazeX * 0.52, gazeY * 0.42)

        let blushAlpha = engine.blushOpacity
        if blushAlpha > 0.02 {
            let blushColor = CGColor(srgbRed: 234 / 255, green: 131 / 255, blue: 131 / 255, alpha: blushAlpha)
            for cheek in [mapFace(SquishyCaperEngine.leftCheekAnchor, gazeX * 0.3, gazeY * 0.25), mapFace(SquishyCaperEngine.rightCheekAnchor, gazeX * 0.3, gazeY * 0.25)] {
                ctx.saveGState()
                ctx.translateBy(x: cheek.x, y: cheek.y)
                ctx.rotate(by: tilt)
                ctx.setFillColor(blushColor)
                ctx.fillEllipse(in: CGRect(x: -6.4 * scale, y: -4 * scale, width: 12.8 * scale, height: 8 * scale))
                ctx.restoreGState()
            }
        }

        let ink = CGColor(srgbRed: 22 / 255, green: 33 / 255, blue: 17 / 255, alpha: 1)
        let glint = CGColor(srgbRed: 244 / 255, green: 244 / 255, blue: 246 / 255, alpha: 1)
        let isBlinking = engine.mood == .idle && engine.blinkProgress > 0.35
        let eyeScaleY: CGFloat = isBlinking ? max(0.14, 1 - engine.blinkProgress * 0.9) : 1

        if engine.mood == .cool {
            ctx.setStrokeColor(ink); ctx.setLineWidth(2.3 * scale); ctx.setLineCap(.round)
            ctx.move(to: leftEye)
            ctx.addLine(to: rightEye)
            ctx.strokePath()
        }
        let dizzyRecover = engine.dizzyRecovery
        drawEye(in: ctx, at: leftEye, mood: engine.mood, isLeft: true, scale: scale, eyeScaleY: eyeScaleY, elapsed: engine.elapsed, dizzySpin: engine.dizzySpin, dizzyRecover: dizzyRecover, tilt: tilt, ink: ink, glint: glint)
        drawEye(in: ctx, at: rightEye, mood: engine.mood, isLeft: false, scale: scale, eyeScaleY: eyeScaleY, elapsed: engine.elapsed, dizzySpin: engine.dizzySpin, dizzyRecover: dizzyRecover, tilt: tilt, ink: ink, glint: glint)
        drawMouth(in: ctx, at: mouth, mood: engine.mood, scale: scale, tilt: tilt, dizzyRecover: dizzyRecover, ink: ink)

        if engine.mood == .worried {
            ctx.saveGState()
            ctx.setFillColor(CGColor(srgbRed: 120 / 255, green: 185 / 255, blue: 247 / 255, alpha: 0.85))
            let sx = rightEye.x + 15 * scale, sy = rightEye.y - 12 * scale
            let drop = CGMutablePath()
            drop.move(to: CGPoint(x: sx, y: sy))
            drop.addCurve(to: CGPoint(x: sx, y: sy + 13 * scale), control1: CGPoint(x: sx + 4 * scale, y: sy + 7 * scale), control2: CGPoint(x: sx + 4 * scale, y: sy + 13 * scale))
            drop.addCurve(to: CGPoint(x: sx, y: sy), control1: CGPoint(x: sx - 4 * scale, y: sy + 13 * scale), control2: CGPoint(x: sx - 4 * scale, y: sy + 7 * scale))
            ctx.addPath(drop)
            ctx.fillPath()
            ctx.restoreGState()
        }

        // 5. Floating brine bubbles, stars, and hearts
        for p in engine.particles {
            let life = max(0, 1 - p.age / p.maxAge)
            let px = cx + p.x * radius
            let py = cy + p.y * radius
            let r = p.size * radius * (0.65 + 0.5 * sin(life * .pi))
            ctx.saveGState()
            ctx.translateBy(x: px, y: py)
            ctx.rotate(by: p.rotation)
            switch p.kind {
            case .bubble:
                ctx.setFillColor(CGColor(srgbRed: 122 / 255, green: 168 / 255, blue: 92 / 255, alpha: life * 0.85))
                ctx.fillEllipse(in: CGRect(x: -r, y: -r, width: r * 2, height: r * 2))
            case .star:
                let star = CGMutablePath()
                for i in 0..<8 {
                    let rad = i.isMultiple(of: 2) ? r * 1.15 : r * 0.48
                    let a = CGFloat(i) * .pi / 4 - .pi / 2
                    let pt = CGPoint(x: cos(a) * rad, y: sin(a) * rad)
                    if i == 0 { star.move(to: pt) } else { star.addLine(to: pt) }
                }
                star.closeSubpath()
                ctx.addPath(star)
                ctx.setFillColor(CGColor(srgbRed: 226 / 255, green: 195 / 255, blue: 107 / 255, alpha: life))
                ctx.fillPath()
            case .heart:
                let heart = CGMutablePath()
                heart.move(to: CGPoint(x: 0, y: r * 0.75))
                heart.addCurve(to: CGPoint(x: 0, y: -r * 0.25), control1: CGPoint(x: -r * 1.2, y: 0), control2: CGPoint(x: -r * 0.85, y: -r * 0.95))
                heart.addCurve(to: CGPoint(x: 0, y: r * 0.75), control1: CGPoint(x: r * 0.85, y: -r * 0.95), control2: CGPoint(x: r * 1.2, y: 0))
                ctx.addPath(heart)
                ctx.setFillColor(CGColor(srgbRed: 235 / 255, green: 128 / 255, blue: 144 / 255, alpha: life))
                ctx.fillPath()
            }
            ctx.restoreGState()
        }
    }

    private static func smoothstepUnit(_ t: CGFloat) -> CGFloat {
        let c = max(0, min(1, t))
        return c * c * (3 - 2 * c)
    }

    private static func lerp(_ a: CGFloat, _ b: CGFloat, _ t: CGFloat) -> CGFloat {
        a + (b - a) * t
    }

    private static func drawEye(
        in ctx: CGContext, at pt: CGPoint, mood: SquishyCaperEngine.Mood,
        isLeft: Bool, scale: CGFloat, eyeScaleY: CGFloat, elapsed: CGFloat, dizzySpin: CGFloat,
        dizzyRecover: CGFloat, tilt: CGFloat, ink: CGColor, glint: CGColor
    ) {
        ctx.saveGState()
        ctx.translateBy(x: pt.x, y: pt.y)
        ctx.setLineCap(.round)
        ctx.setLineJoin(.round)
        switch mood {
        case .squished:
            ctx.rotate(by: tilt)
            ctx.setStrokeColor(ink); ctx.setLineWidth(3.2 * scale)
            let dir: CGFloat = isLeft ? 1 : -1
            ctx.move(to: CGPoint(x: -4.5 * dir * scale, y: -3.8 * scale))
            ctx.addLine(to: CGPoint(x: 3.2 * dir * scale, y: 0))
            ctx.addLine(to: CGPoint(x: -4.5 * dir * scale, y: 3.8 * scale))
            ctx.strokePath()
        case .happy:
            ctx.rotate(by: tilt)
            ctx.setStrokeColor(ink); ctx.setLineWidth(3.2 * scale)
            ctx.move(to: CGPoint(x: -4.8 * scale, y: 1.5 * scale))
            ctx.addQuadCurve(to: CGPoint(x: 4.8 * scale, y: 1.5 * scale), control: CGPoint(x: 0, y: -5.5 * scale))
            ctx.strokePath()
        case .stretched:
            ctx.setFillColor(ink)
            ctx.fillEllipse(in: CGRect(x: -5.4 * scale, y: -5.4 * scale, width: 10.8 * scale, height: 10.8 * scale))
            ctx.setFillColor(glint)
            ctx.fillEllipse(in: CGRect(x: -3.5 * scale, y: -3.6 * scale, width: 3.6 * scale, height: 3.6 * scale))
        case .dizzy:
            let spinAngle = dizzySpin * (isLeft ? 1 : -1)
            let spiralAlpha = 1 - smoothstepUnit(dizzyRecover / 0.82)
            let spiralScale = 1 - 0.35 * dizzyRecover
            if spiralAlpha > 0.01 {
                ctx.saveGState()
                ctx.setAlpha(spiralAlpha)
                ctx.rotate(by: spinAngle)
                ctx.scaleBy(x: spiralScale, y: spiralScale)
                ctx.setStrokeColor(ink); ctx.setLineWidth(2.2 * scale)
                let steps = 20
                for i in 0...steps {
                    let t = CGFloat(i) / CGFloat(steps)
                    let a = t * .pi * 3.8
                    let r = t * 5.0 * scale
                    let p = CGPoint(x: cos(a) * r, y: sin(a) * r)
                    if i == 0 { ctx.move(to: p) } else { ctx.addLine(to: p) }
                }
                ctx.strokePath()
                ctx.restoreGState()
            }
            let normalAlpha = smoothstepUnit((dizzyRecover - 0.22) / 0.78)
            if normalAlpha > 0.01 {
                ctx.saveGState()
                ctx.setAlpha(normalAlpha)
                ctx.rotate(by: tilt)
                ctx.setFillColor(ink)
                let ry = 4.4 * (0.45 + 0.55 * normalAlpha) * scale
                ctx.fillEllipse(in: CGRect(x: -4.4 * scale, y: -ry, width: 8.8 * scale, height: ry * 2))
                ctx.restoreGState()
            }
        case .yay:
            ctx.rotate(by: tilt)
            ctx.setFillColor(ink)
            ctx.fillEllipse(in: CGRect(x: -5.8 * scale, y: -5.6 * scale, width: 11.6 * scale, height: 11.6 * scale))
            ctx.setFillColor(glint)
            ctx.fillEllipse(in: CGRect(x: -3.9 * scale, y: -3.8 * scale, width: 4 * scale, height: 4 * scale))
            ctx.fillEllipse(in: CGRect(x: 0.9 * scale, y: 0.7 * scale, width: 2 * scale, height: 2 * scale))
        case .cool:
            // Sunglasses lens; the bridge between the lenses is drawn with the face.
            ctx.rotate(by: tilt)
            let lens = CGMutablePath()
            lens.move(to: CGPoint(x: -6.4 * scale, y: -3.2 * scale))
            lens.addLine(to: CGPoint(x: 6.4 * scale, y: -3.2 * scale))
            lens.addCurve(to: CGPoint(x: 0, y: 4.6 * scale), control1: CGPoint(x: 6.4 * scale, y: 2.4 * scale), control2: CGPoint(x: 4.2 * scale, y: 4.6 * scale))
            lens.addCurve(to: CGPoint(x: -6.4 * scale, y: -3.2 * scale), control1: CGPoint(x: -4.2 * scale, y: 4.6 * scale), control2: CGPoint(x: -6.4 * scale, y: 2.4 * scale))
            lens.closeSubpath()
            ctx.addPath(lens)
            ctx.setFillColor(ink)
            ctx.fillPath()
            let shine = CGMutablePath()
            shine.addLines(between: [
                CGPoint(x: -4.2 * scale, y: -1.8 * scale), CGPoint(x: -2.4 * scale, y: -1.8 * scale),
                CGPoint(x: -3.6 * scale, y: 1.6 * scale), CGPoint(x: -4.8 * scale, y: 1.6 * scale),
            ])
            shine.closeSubpath()
            ctx.addPath(shine)
            ctx.setFillColor(glint)
            ctx.fillPath()
        case .blep, .wink:
            if isLeft {
                ctx.setFillColor(ink)
                ctx.fillEllipse(in: CGRect(x: -5 * scale, y: -5 * scale, width: 10 * scale, height: 10 * scale))
                ctx.setFillColor(glint)
                ctx.fillEllipse(in: CGRect(x: -2.9 * scale, y: -3.0 * scale, width: 3 * scale, height: 3 * scale))
            } else {
                ctx.rotate(by: tilt)
                ctx.setStrokeColor(ink); ctx.setLineWidth(3.2 * scale)
                ctx.move(to: CGPoint(x: -4.5 * scale, y: 0.5 * scale))
                ctx.addQuadCurve(to: CGPoint(x: 4.5 * scale, y: 0.5 * scale), control: CGPoint(x: 0, y: -4.5 * scale))
                ctx.strokePath()
            }
        case .worried:
            ctx.rotate(by: tilt)
            ctx.setFillColor(ink)
            ctx.fillEllipse(in: CGRect(x: -3.6 * scale, y: -2.8 * scale, width: 7.2 * scale, height: 7.2 * scale))
            ctx.setStrokeColor(ink); ctx.setLineWidth(2.3 * scale)
            if isLeft {
                ctx.move(to: CGPoint(x: -5 * scale, y: -4.5 * scale))
                ctx.addLine(to: CGPoint(x: 3.5 * scale, y: -6.8 * scale))
            } else {
                ctx.move(to: CGPoint(x: -3.5 * scale, y: -6.8 * scale))
                ctx.addLine(to: CGPoint(x: 5 * scale, y: -4.5 * scale))
            }
            ctx.strokePath()
        case .love:
            ctx.rotate(by: tilt)
            let r = 5.6 * scale
            let cy = 0.4 * scale
            let heart = CGMutablePath()
            heart.move(to: CGPoint(x: 0, y: cy + r * 0.75))
            heart.addCurve(
                to: CGPoint(x: 0, y: cy - r * 0.25),
                control1: CGPoint(x: -r * 1.2, y: cy),
                control2: CGPoint(x: -r * 0.85, y: cy - r * 0.95)
            )
            heart.addCurve(
                to: CGPoint(x: 0, y: cy + r * 0.75),
                control1: CGPoint(x: r * 0.85, y: cy - r * 0.95),
                control2: CGPoint(x: r * 1.2, y: cy)
            )
            heart.closeSubpath()
            ctx.addPath(heart)
            ctx.setFillColor(CGColor(srgbRed: 235 / 255, green: 128 / 255, blue: 144 / 255, alpha: 1))
            ctx.fillPath()
            ctx.addPath(heart)
            ctx.setStrokeColor(ink); ctx.setLineWidth(1.2 * scale)
            ctx.strokePath()
        case .starry:
            ctx.rotate(by: tilt + sin(elapsed * 8) * 10 * .pi / 180)
            let star = CGMutablePath()
            for i in 0..<8 {
                let rad = (i % 2 == 0) ? 6.2 * scale : 2.7 * scale
                let a = CGFloat(i) * .pi / 4 - .pi / 2
                let p = CGPoint(x: cos(a) * rad, y: sin(a) * rad)
                if i == 0 { star.move(to: p) } else { star.addLine(to: p) }
            }
            star.closeSubpath()
            ctx.addPath(star)
            ctx.setFillColor(CGColor(srgbRed: 226 / 255, green: 195 / 255, blue: 107 / 255, alpha: 1))
            ctx.fillPath()
            ctx.addPath(star)
            ctx.setStrokeColor(ink); ctx.setLineWidth(1.2 * scale)
            ctx.strokePath()
        case .smug:
            ctx.rotate(by: tilt)
            let half = CGMutablePath()
            half.move(to: CGPoint(x: -4.8 * scale, y: -1.2 * scale))
            half.addLine(to: CGPoint(x: 4.8 * scale, y: -1.2 * scale))
            half.addQuadCurve(to: CGPoint(x: -4.8 * scale, y: -1.2 * scale), control: CGPoint(x: 0, y: 7.2 * scale))
            half.closeSubpath()
            ctx.addPath(half)
            ctx.setFillColor(ink)
            ctx.fillPath()
            ctx.setStrokeColor(ink); ctx.setLineWidth(2.3 * scale)
            ctx.move(to: CGPoint(x: -5.4 * scale, y: -1.4 * scale))
            ctx.addLine(to: CGPoint(x: 5.4 * scale, y: -1.4 * scale))
            ctx.strokePath()
        case .shy:
            ctx.rotate(by: tilt)
            ctx.setStrokeColor(ink); ctx.setLineWidth(3.2 * scale)
            ctx.move(to: CGPoint(x: -4.2 * scale, y: -0.8 * scale))
            ctx.addQuadCurve(to: CGPoint(x: 4.2 * scale, y: -0.8 * scale), control: CGPoint(x: 0, y: 3.6 * scale))
            ctx.strokePath()
        case .giggle:
            ctx.rotate(by: tilt)
            ctx.setStrokeColor(ink); ctx.setLineWidth(3.2 * scale)
            let dir: CGFloat = isLeft ? 1 : -1
            ctx.move(to: CGPoint(x: -4.6 * dir * scale, y: -3.2 * scale))
            ctx.addLine(to: CGPoint(x: 3.2 * dir * scale, y: 0.4 * scale))
            ctx.addLine(to: CGPoint(x: -4.6 * dir * scale, y: 3.8 * scale))
            ctx.strokePath()
        case .surprised:
            ctx.rotate(by: tilt)
            ctx.setFillColor(ink)
            ctx.fillEllipse(in: CGRect(x: -5.2 * scale, y: -4.6 * scale, width: 10.4 * scale, height: 10.4 * scale))
            ctx.setFillColor(glint)
            ctx.fillEllipse(in: CGRect(x: -3.5 * scale, y: -3.0 * scale, width: 3.8 * scale, height: 3.8 * scale))
            ctx.setStrokeColor(ink); ctx.setLineWidth(2.3 * scale)
            ctx.move(to: CGPoint(x: -4.4 * scale, y: -6.6 * scale))
            ctx.addQuadCurve(to: CGPoint(x: 4.4 * scale, y: -6.6 * scale), control: CGPoint(x: 0, y: -9.2 * scale))
            ctx.strokePath()
        case .sleepy:
            ctx.rotate(by: tilt)
            ctx.setStrokeColor(ink); ctx.setLineWidth(2.3 * scale)
            ctx.move(to: CGPoint(x: -4.6 * scale, y: 0.2 * scale))
            ctx.addQuadCurve(to: CGPoint(x: 4.6 * scale, y: 0.2 * scale), control: CGPoint(x: 0, y: 4.4 * scale))
            ctx.strokePath()
            ctx.move(to: CGPoint(x: -4.4 * scale, y: -2.6 * scale))
            ctx.addLine(to: CGPoint(x: 4.4 * scale, y: -2.6 * scale))
            ctx.strokePath()
        case .idle:
            ctx.rotate(by: tilt)
            ctx.setFillColor(ink)
            let ry = 4.4 * eyeScaleY * scale
            ctx.fillEllipse(in: CGRect(x: -4.4 * scale, y: -ry, width: 8.8 * scale, height: ry * 2))
        }
        ctx.restoreGState()
    }

    private static func drawMouth(
        in ctx: CGContext, at pt: CGPoint, mood: SquishyCaperEngine.Mood,
        scale: CGFloat, tilt: CGFloat, dizzyRecover: CGFloat, ink: CGColor
    ) {
        ctx.saveGState()
        ctx.translateBy(x: pt.x, y: pt.y)
        ctx.rotate(by: tilt)
        ctx.setLineCap(.round)
        ctx.setLineJoin(.round)
        switch mood {
        case .squished:
            ctx.setFillColor(ink)
            ctx.fillEllipse(in: CGRect(x: -3.1 * scale, y: -1.4 * scale, width: 6.2 * scale, height: 4.8 * scale))
        case .stretched:
            ctx.setFillColor(ink)
            ctx.fillEllipse(in: CGRect(x: -4.2 * scale, y: -3.9 * scale, width: 8.4 * scale, height: 10.8 * scale))
        case .happy, .love, .starry:
            ctx.setStrokeColor(ink); ctx.setLineWidth(3.2 * scale)
            ctx.move(to: CGPoint(x: -7.5 * scale, y: -1.2 * scale))
            ctx.addQuadCurve(to: CGPoint(x: 7.5 * scale, y: -1.2 * scale), control: CGPoint(x: 0, y: 8.5 * scale))
            ctx.strokePath()
        case .blep:
            ctx.setStrokeColor(ink); ctx.setLineWidth(3.0 * scale)
            ctx.move(to: CGPoint(x: -6.5 * scale, y: -0.5 * scale))
            ctx.addQuadCurve(to: CGPoint(x: 6.5 * scale, y: -0.5 * scale), control: CGPoint(x: 0, y: 4.5 * scale))
            ctx.strokePath()
            let tongue = CGMutablePath()
            tongue.move(to: CGPoint(x: -2.6 * scale, y: 1.8 * scale))
            tongue.addCurve(to: CGPoint(x: 3.2 * scale, y: 1.8 * scale), control1: CGPoint(x: -3.2 * scale, y: 8.8 * scale), control2: CGPoint(x: 3.8 * scale, y: 8.8 * scale))
            tongue.closeSubpath()
            ctx.addPath(tongue)
            ctx.setFillColor(CGColor(srgbRed: 232 / 255, green: 114 / 255, blue: 130 / 255, alpha: 1))
            ctx.fillPath()
            ctx.addPath(tongue)
            ctx.setStrokeColor(ink); ctx.setLineWidth(1.8 * scale)
            ctx.strokePath()
        case .dizzy:
            ctx.setStrokeColor(ink); ctx.setLineWidth(lerp(2.3, 3.2, dizzyRecover) * scale)
            ctx.move(to: CGPoint(x: lerp(-7.5, -6.4, dizzyRecover) * scale, y: lerp(1, -0.4, dizzyRecover) * scale))
            ctx.addQuadCurve(
                to: CGPoint(x: 0, y: lerp(1, 2.2, dizzyRecover) * scale),
                control: CGPoint(x: lerp(-3.8, -3.2, dizzyRecover) * scale, y: lerp(-3, 2.4, dizzyRecover) * scale)
            )
            ctx.addQuadCurve(
                to: CGPoint(x: lerp(7.5, 6.4, dizzyRecover) * scale, y: lerp(1, -1.2, dizzyRecover) * scale),
                control: CGPoint(x: lerp(3.8, 3.2, dizzyRecover) * scale, y: lerp(5, 2.0, dizzyRecover) * scale)
            )
            ctx.strokePath()
        case .worried:
            ctx.setStrokeColor(ink); ctx.setLineWidth(2.3 * scale)
            ctx.move(to: CGPoint(x: -5.5 * scale, y: 3.2 * scale))
            ctx.addQuadCurve(to: CGPoint(x: 5.5 * scale, y: 3.2 * scale), control: CGPoint(x: 0, y: -2.5 * scale))
            ctx.strokePath()
        case .yay:
            let open = CGMutablePath()
            open.move(to: CGPoint(x: -7.8 * scale, y: -1.6 * scale))
            open.addLine(to: CGPoint(x: 7.8 * scale, y: -1.6 * scale))
            open.addQuadCurve(to: CGPoint(x: -7.8 * scale, y: -1.6 * scale), control: CGPoint(x: 0, y: 12.4 * scale))
            open.closeSubpath()
            ctx.addPath(open)
            ctx.setFillColor(ink)
            ctx.fillPath()
            ctx.setFillColor(CGColor(srgbRed: 232 / 255, green: 114 / 255, blue: 130 / 255, alpha: 1))
            ctx.fillEllipse(in: CGRect(x: -3.2 * scale, y: 2 * scale, width: 6.4 * scale, height: 3.2 * scale))
        case .wink:
            let open = CGMutablePath()
            open.move(to: CGPoint(x: -6.6 * scale, y: -1.2 * scale))
            open.addLine(to: CGPoint(x: 7.2 * scale, y: -2.6 * scale))
            open.addQuadCurve(to: CGPoint(x: -6.6 * scale, y: -1.2 * scale), control: CGPoint(x: 1.6 * scale, y: 9.6 * scale))
            open.closeSubpath()
            ctx.addPath(open)
            ctx.setFillColor(ink)
            ctx.fillPath()
        case .smug, .cool:
            ctx.setStrokeColor(ink); ctx.setLineWidth(3.2 * scale)
            ctx.move(to: CGPoint(x: -5.5 * scale, y: 1.6 * scale))
            ctx.addQuadCurve(to: CGPoint(x: 6.8 * scale, y: -2.2 * scale), control: CGPoint(x: 1.2 * scale, y: 3.8 * scale))
            ctx.strokePath()
        case .shy:
            ctx.setStrokeColor(ink); ctx.setLineWidth(2.3 * scale)
            ctx.move(to: CGPoint(x: -5.4 * scale, y: 0.4 * scale))
            ctx.addQuadCurve(to: CGPoint(x: 0, y: 0.6 * scale), control: CGPoint(x: -2.7 * scale, y: 3.8 * scale))
            ctx.addQuadCurve(to: CGPoint(x: 5.4 * scale, y: 0.4 * scale), control: CGPoint(x: 2.7 * scale, y: 3.8 * scale))
            ctx.strokePath()
        case .giggle:
            let laugh = CGMutablePath()
            laugh.move(to: CGPoint(x: -7.2 * scale, y: -1.2 * scale))
            laugh.addLine(to: CGPoint(x: 7.2 * scale, y: -1.2 * scale))
            laugh.addQuadCurve(to: CGPoint(x: -7.2 * scale, y: -1.2 * scale), control: CGPoint(x: 0, y: 10.2 * scale))
            laugh.closeSubpath()
            ctx.addPath(laugh)
            ctx.setFillColor(ink)
            ctx.fillPath()
        case .surprised:
            ctx.setFillColor(ink)
            ctx.fillEllipse(in: CGRect(x: -3.4 * scale, y: -2.5 * scale, width: 6.8 * scale, height: 8.2 * scale))
        case .sleepy:
            ctx.setStrokeColor(ink); ctx.setLineWidth(2.3 * scale)
            ctx.strokeEllipse(in: CGRect(x: -2.8 * scale, y: -1.5 * scale, width: 5.6 * scale, height: 6.6 * scale))
        case .idle:
            ctx.setStrokeColor(ink); ctx.setLineWidth(3.2 * scale)
            ctx.move(to: CGPoint(x: -6.4 * scale, y: -0.4 * scale))
            ctx.addQuadCurve(to: CGPoint(x: 6.4 * scale, y: -1.2 * scale), control: CGPoint(x: 0, y: 5.2 * scale))
            ctx.strokePath()
        }
        ctx.restoreGState()
    }
}

/// Tiny, subtle procedural sound effects for Squishy Caper interactions.
/// Synthesizes 24 kHz mono 16-bit PCM WAV data in memory — zero extra bundle assets,
/// never auto-plays while loading, and obeys the iOS silent switch / ambient audio mixing.
@MainActor public final class SquishyCaperSounds {
    public enum Kind { case squish, boing, blep, dizzy }

    public static let shared = SquishyCaperSounds()
    private static let pitchVariations: [Double] = [1.0, 1.06, 1.12, 1.19, 0.94]

    private var players: [AVAudioPlayer] = []
    private var lastPlayed: TimeInterval = 0

    public static func releaseKind(for mood: SquishyCaperEngine.Mood) -> Kind {
        switch mood {
        case .dizzy: return .dizzy
        case .blep: return .blep
        default: return .boing
        }
    }

    public func play(_ kind: Kind, pokeIndex: Int) {
        let now = ProcessInfo.processInfo.systemUptime
        guard now - lastPlayed >= 0.042 else { return }
        lastPlayed = now
        players.removeAll { !$0.isPlaying }
        let data = Self.synthesizeWAV(kind: kind, pokeIndex: pokeIndex)
        guard let player = try? AVAudioPlayer(data: data) else { return }
        player.volume = 0.85
        if player.play() {
            players.append(player)
        }
    }

    /// Synthesizes a short, soft, click-free 24 kHz mono 16-bit PCM WAV buffer.
    public static func synthesizeWAV(kind: Kind, pokeIndex: Int) -> Data {
        let sampleRate = 24_000
        let pitchIdx = ((pokeIndex % pitchVariations.count) + pitchVariations.count) % pitchVariations.count
        let pitch = pitchVariations[pitchIdx]
        let duration: Double
        switch kind {
        case .squish: duration = 0.075
        case .boing: duration = 0.145
        case .blep: duration = 0.135
        case .dizzy: duration = 0.21
        }
        let count = Int(Double(sampleRate) * duration)
        var samples = [Int16](repeating: 0, count: count)
        var phase = 0.0
        var phase2 = 0.0

        for i in 0..<count {
            let t = Double(i) / Double(sampleRate)
            let sample: Double
            switch kind {
            case .squish:
                let u = min(1, t / 0.068)
                let freq = (275 * pow(148.0 / 275.0, u)) * pitch
                phase += 2 * .pi * freq / Double(sampleRate)
                let env = min(1, t / 0.008) * exp(-t * 48)
                sample = sin(phase) * env * 0.11
            case .boing:
                let u = min(1, t / 0.09)
                let baseFreq = (u < 1 ? 210 * pow(415.0 / 210.0, u) : 415 * pow(340.0 / 415.0, min(1, (t - 0.09) / 0.055))) * pitch
                let wobble = sin(2 * .pi * 24 * t) * 16 * pitch * exp(-t * 16)
                phase += 2 * .pi * (baseFreq + wobble) / Double(sampleRate)
                let env = min(1, t / 0.01) * exp(-t * 26)
                sample = sin(phase) * env * 0.12
            case .blep:
                let s1: Double
                if t < 0.055 {
                    let freq = 345 * pitch * (1 + 0.12 * (t / 0.055))
                    phase += 2 * .pi * freq / Double(sampleRate)
                    s1 = sin(phase) * min(1, t / 0.007) * exp(-t * 42) * 0.10
                } else {
                    s1 = 0
                }
                let s2: Double
                if t >= 0.048 {
                    let t2 = t - 0.048
                    let freq = 520 * pitch * (1 + 0.12 * min(1, t2 / 0.06))
                    phase2 += 2 * .pi * freq / Double(sampleRate)
                    s2 = sin(phase2) * min(1, t2 / 0.007) * exp(-t2 * 30) * 0.115
                } else {
                    s2 = 0
                }
                sample = s1 + s2
            case .dizzy:
                let u = min(1, t / 0.16)
                let baseFreq = (260 * pow(585.0 / 260.0, u)) * pitch
                let wobble = sin(2 * .pi * 30 * t) * 28 * pitch * exp(-t * 11)
                phase += 2 * .pi * (baseFreq + wobble) / Double(sampleRate)
                phase2 += 2 * .pi * (baseFreq * 2.0) / Double(sampleRate)
                let env = min(1, t / 0.012) * exp(-t * 18)
                sample = (sin(phase) * 0.115 + sin(phase2) * 0.025) * env
            }
            let clamped = max(-1.0, min(1.0, sample))
            samples[i] = Int16(clamped * 32_767.0)
        }

        let dataSize = UInt32(count * 2)
        let chunkSize = UInt32(36) + dataSize
        var wav = Data(capacity: 44 + Int(dataSize))
        wav.append(contentsOf: [0x52, 0x49, 0x46, 0x46]) // RIFF
        var cs = chunkSize.littleEndian
        wav.append(Data(bytes: &cs, count: 4))
        wav.append(contentsOf: [0x57, 0x41, 0x56, 0x45]) // WAVE
        wav.append(contentsOf: [0x66, 0x6D, 0x74, 0x20]) // fmt 
        var sub1: UInt32 = UInt32(16).littleEndian
        wav.append(Data(bytes: &sub1, count: 4))
        var fmt: UInt16 = UInt16(1).littleEndian
        wav.append(Data(bytes: &fmt, count: 2))
        var ch: UInt16 = UInt16(1).littleEndian
        wav.append(Data(bytes: &ch, count: 2))
        var sr: UInt32 = UInt32(sampleRate).littleEndian
        wav.append(Data(bytes: &sr, count: 4))
        var br: UInt32 = UInt32(sampleRate * 2).littleEndian
        wav.append(Data(bytes: &br, count: 4))
        var ba: UInt16 = UInt16(2).littleEndian
        wav.append(Data(bytes: &ba, count: 2))
        var bps: UInt16 = UInt16(16).littleEndian
        wav.append(Data(bytes: &bps, count: 2))
        wav.append(contentsOf: [0x64, 0x61, 0x74, 0x61]) // data
        var ds = dataSize.littleEndian
        wav.append(Data(bytes: &ds, count: 4))
        for s in samples {
            var le = s.littleEndian
            wav.append(Data(bytes: &le, count: 2))
        }
        return wav
    }
}

#if !os(macOS)
private final class WeakDisplayLinkProxy: NSObject {
    weak var target: UIKitSquishyCaperView?
    init(_ target: UIKitSquishyCaperView) { self.target = target }
    @objc func step(_ link: CADisplayLink) {
        MainActor.assumeIsolated {
            target?.tick(link)
        }
    }
}

@MainActor final class SquishyReporter {
    private var pendingSquishes = 0
    private var pendingFlings = 0
    private var flushTask: Task<Void, Never>?
    var onFlush: ((Int, Int) -> Void)?

    func record(squishes: Int, flings: Int) {
        guard onFlush != nil, squishes > 0 || flings > 0 else { return }
        pendingSquishes += squishes
        pendingFlings += flings
        if pendingSquishes >= 200 || pendingFlings >= 200 {
            flush()
            return
        }
        flushTask?.cancel()
        flushTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled else { return }
            self?.flush()
        }
    }

    func flush() {
        flushTask?.cancel()
        flushTask = nil
        let squishes = pendingSquishes
        let flings = pendingFlings
        pendingSquishes = 0
        pendingFlings = 0
        guard squishes > 0 || flings > 0 else { return }
        onFlush?(squishes, flings)
    }
}

/// Interactive squishy Caper UIView for iOS loading screens.
@MainActor public final class UIKitSquishyCaperView: UIView {
    public let engine = SquishyCaperEngine(reducedMotion: CaperAccessibility.reduceMotion)
    /// Set by loading screens, whose captioned caper keeps playing; others rest when idle.
    public var onCaptionChange: ((String?, CGFloat) -> Void)? {
        didSet { engine.restsWhenIdle = onCaptionChange == nil }
    }
    public var onSquish: ((Bool, Double) -> Void)?
    public var onReportSquishes: ((Int, Int) -> Void)? {
        didSet { reporter.onFlush = onReportSquishes }
    }
    /// Stops the display link and flushes pending squishes whenever hidden or inactive.
    public var isActive: Bool = true {
        didSet { syncLoop() }
    }
    public override var isHidden: Bool {
        didSet { syncLoop() }
    }
    private let reporter = SquishyReporter()
    nonisolated(unsafe) private var displayLink: CADisplayLink?
    /// Whether the display link runs at the idle play's 30 fps.
    private var paced = false
    private var lastTimestamp: CFTimeInterval = 0
    private var lastCaption: String?
    private var lastHintAlpha: CGFloat = -1
    private let calloutLabel = UILabel()
    private let lightImpact = UIImpactFeedbackGenerator(style: .light)
    private let mediumImpact = UIImpactFeedbackGenerator(style: .medium)

    public override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isMultipleTouchEnabled = false
        isAccessibilityElement = true
        accessibilityLabel = "Squishy Caper mascot, tap or drag to squish"
        accessibilityTraits = [.image]
        calloutLabel.font = UIFont.systemFont(ofSize: 13, weight: .heavy)
        calloutLabel.textColor = CaperTheme.UI.text
        calloutLabel.textAlignment = .center
        calloutLabel.alpha = 0
        addSubview(calloutLabel)
        // Claims drags that start on the Caper so an enclosing scroll view or
        // sheet doesn't slide away mid-stretch; touches still reach touchesMoved.
        let claimDrag = UIPanGestureRecognizer(target: nil, action: nil)
        claimDrag.cancelsTouchesInView = false
        claimDrag.delaysTouchesBegan = false
        claimDrag.delaysTouchesEnded = false
        addGestureRecognizer(claimDrag)
        // The loop stops while the scene is inactive and starts again on activation.
        for name in [UIScene.willDeactivateNotification, UIScene.didActivateNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(sceneChanged), name: name, object: nil)
        }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    public override func didMoveToWindow() {
        super.didMoveToWindow()
        syncLoop()
    }

    @objc private func sceneChanged() { syncLoop() }

    public func setError(_ error: Bool) {
        guard engine.error != error else { return }
        engine.error = error
        engine.mood = error ? .worried : .idle
        syncLoop()
        setNeedsDisplay()
    }

    public func reset(error: Bool = false) {
        reporter.flush()
        engine.reset(error: error)
        calloutLabel.alpha = 0
        syncLoop()
        setNeedsDisplay()
    }

    deinit {
        displayLink?.invalidate()
    }

    private func syncLoop() {
        engine.reducedMotion = CaperAccessibility.reduceMotion
        if window?.windowScene?.activationState == .foregroundActive && isActive && !isHidden && !engine.isIdleAtRest {
            startLoop()
        } else {
            stopLoop()
        }
    }

    /// Starts the display link, or re-paces a running one: every display frame
    /// (up to 120 Hz) while someone moves the caper or a reaction plays, about
    /// 30 fps for the idle play, like web. `dt` comes from frame timestamps.
    private func startLoop() {
        let link: CADisplayLink
        if let displayLink {
            link = displayLink
        } else {
            lastTimestamp = 0
            link = CADisplayLink(target: WeakDisplayLinkProxy(self), selector: #selector(WeakDisplayLinkProxy.step(_:)))
            link.add(to: .main, forMode: .common)
            displayLink = link
            paced = false
        }
        let idle = !engine.isActiveMotion
        guard idle != paced else { return }
        paced = idle
        link.preferredFrameRateRange = idle ? CAFrameRateRange(minimum: 15, maximum: 30, preferred: 30) : .default
    }

    private func stopLoop() {
        displayLink?.invalidate()
        displayLink = nil
        reporter.flush()
    }

    fileprivate func tick(_ link: CADisplayLink) {
        guard window?.windowScene?.activationState == .foregroundActive else {
            // Paused until the scene's activation restarts it via syncLoop();
            // startLoop() resets lastTimestamp so no time is skipped.
            stopLoop()
            return
        }
        let dt = lastTimestamp == 0 ? 1.0 / 60.0 : link.timestamp - lastTimestamp
        lastTimestamp = link.timestamp
        engine.reducedMotion = CaperAccessibility.reduceMotion
        if engine.isIdleAtRest {
            stopLoop()
            return
        }
        engine.step(rawDt: CGFloat(dt))
        startLoop()
        updateCallout()
        notifyCaptionIfNeeded()
        setNeedsDisplay()
    }

    private func updateCallout() {
        guard let c = engine.callout else {
            calloutLabel.alpha = 0
            return
        }
        let scale = min(bounds.width, bounds.height) / 200.0
        let radius = 52.0 * scale
        let progress = c.age / c.maxAge
        calloutLabel.text = c.text
        calloutLabel.sizeToFit()
        calloutLabel.center = CGPoint(
            x: bounds.midX + c.x * radius,
            y: bounds.midY + 4 * scale + c.y * radius - progress * 24 * scale
        )
        calloutLabel.alpha = max(0, 1 - pow(progress, 1.8))
    }

    private func notifyCaptionIfNeeded() {
        let caption = engine.subCaption()
        let hintAlpha = engine.hintOpacity()
        if caption != lastCaption || abs(hintAlpha - lastHintAlpha) > 0.02 {
            lastCaption = caption
            lastHintAlpha = hintAlpha
            onCaptionChange?(caption, hintAlpha)
        }
    }

    private func normalized(_ pt: CGPoint) -> CGPoint {
        let scale = max(1, min(bounds.width, bounds.height)) / 200.0
        let radius = max(1, 52.0 * scale)
        return CGPoint(x: (pt.x - bounds.midX) / radius, y: (pt.y - (bounds.midY + 4 * scale)) / radius)
    }

    public override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let t = touches.first else { return }
        let n = normalized(t.location(in: self))
        engine.press(nx: n.x, ny: n.y)
        lightImpact.impactOccurred(intensity: 0.6)
        SquishyCaperSounds.shared.play(.squish, pokeIndex: engine.pokes)
        syncLoop()
        setNeedsDisplay()
    }

    public override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let t = touches.first else { return }
        let n = normalized(t.location(in: self))
        engine.move(nx: n.x, ny: n.y)
        syncLoop()
    }

    public override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        let wasPressed = engine.pressed
        let flung = engine.release()
        // A lifted finger leaves no pointer to look at.
        engine.leave()
        let dizzy = flung || engine.mood == .dizzy
        if wasPressed {
            // A squish counts when it is let go, so a press-and-drag is one squish.
            reporter.record(squishes: 1, flings: dizzy ? 1 : 0)
            if dizzy {
                mediumImpact.impactOccurred(intensity: 0.85)
            } else {
                lightImpact.impactOccurred(intensity: 0.7)
            }
            onSquish?(dizzy, Double(engine.lastPower))
            SquishyCaperSounds.shared.play(SquishyCaperSounds.releaseKind(for: engine.mood), pokeIndex: engine.pokes)
        }
        syncLoop()
        setNeedsDisplay()
    }

    public override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        engine.release()
        engine.leave()
        syncLoop()
        setNeedsDisplay()
    }

    public override func draw(_ rect: CGRect) {
        guard let ctx = UIGraphicsGetCurrentContext() else { return }
        SquishyCaperRenderer.draw(in: ctx, bounds: bounds, engine: engine, isLightTheme: CaperThemeStore.isLightTheme)
    }
}

public struct SquishyCaperView: UIViewRepresentable {
    public var error: Bool
    public var onReportSquishes: ((Int, Int) -> Void)?
    public var onCaptionChange: ((String?, CGFloat) -> Void)?
    public var onSquish: ((Bool, Double) -> Void)?
    public init(
        error: Bool = false,
        onReportSquishes: ((Int, Int) -> Void)? = nil,
        onCaptionChange: ((String?, CGFloat) -> Void)? = nil,
        onSquish: ((Bool, Double) -> Void)? = nil
    ) {
        self.error = error
        self.onReportSquishes = onReportSquishes
        self.onCaptionChange = onCaptionChange
        self.onSquish = onSquish
    }
    public func makeUIView(context: Context) -> UIKitSquishyCaperView {
        let view = UIKitSquishyCaperView()
        view.setError(error)
        view.onReportSquishes = onReportSquishes
        view.onCaptionChange = onCaptionChange
        view.onSquish = onSquish
        return view
    }
    public func updateUIView(_ uiView: UIKitSquishyCaperView, context: Context) {
        uiView.setError(error)
        uiView.onReportSquishes = onReportSquishes
        uiView.onCaptionChange = onCaptionChange
        uiView.onSquish = onSquish
    }
}
#else
@MainActor final class SquishyReporter {
    private var pendingSquishes = 0
    private var pendingFlings = 0
    private var flushTask: Task<Void, Never>?
    var onFlush: ((Int, Int) -> Void)?

    func record(squishes: Int, flings: Int) {
        guard onFlush != nil, squishes > 0 || flings > 0 else { return }
        pendingSquishes += squishes
        pendingFlings += flings
        if pendingSquishes >= 200 || pendingFlings >= 200 {
            flush()
            return
        }
        flushTask?.cancel()
        flushTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled else { return }
            self?.flush()
        }
    }

    func flush() {
        flushTask?.cancel()
        flushTask = nil
        let squishes = pendingSquishes
        let flings = pendingFlings
        pendingSquishes = 0
        pendingFlings = 0
        guard squishes > 0 || flings > 0 else { return }
        onFlush?(squishes, flings)
    }
}

/// Interactive squishy Caper NSView for macOS loading and empty screens.
@MainActor public final class AppKitSquishyCaperView: NSView {
    public let engine = SquishyCaperEngine(reducedMotion: CaperAccessibility.reduceMotion)
    /// Set by loading screens, whose captioned caper keeps playing; others rest when idle.
    public var onCaptionChange: ((String?, CGFloat) -> Void)? {
        didSet { engine.restsWhenIdle = onCaptionChange == nil }
    }
    public var onSquish: ((Bool, Double) -> Void)?
    public var onReportSquishes: ((Int, Int) -> Void)? {
        didSet { reporter.onFlush = onReportSquishes }
    }
    /// Stops the animation timer and flushes pending squishes whenever hidden or inactive.
    public var isActive: Bool = true {
        didSet { syncLoop() }
    }
    public override var isHidden: Bool {
        didSet { syncLoop() }
    }
    private let reporter = SquishyReporter()
    nonisolated(unsafe) private var timer: Timer?
    private var lastTick: TimeInterval = 0
    private var lastCaption: String?
    private var lastHintAlpha: CGFloat = -1
    private let calloutField = NSTextField(labelWithString: "")

    public override var isFlipped: Bool { true }
    public override var acceptsFirstResponder: Bool { true }

    public override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        calloutField.font = NSFont.systemFont(ofSize: 13, weight: .heavy)
        calloutField.textColor = CaperThemeStore.textColor
        calloutField.alignment = .center
        calloutField.alphaValue = 0
        addSubview(calloutField)
        setAccessibilityElement(true)
        setAccessibilityRole(.image)
        setAccessibilityLabel("Squishy Caper mascot, click, drag, or press Space to squish")
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    public override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(
            rect: bounds,
            options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
            owner: self
        ))
    }

    /// Restarts the paused loop once the window is uncovered again.
    private lazy var visibility = AppKitWindowVisibility { [weak self] in self?.syncLoop() }
    private var activeObserver: NSObjectProtocol?

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        visibility.track(window)
        if window != nil, activeObserver == nil {
            activeObserver = NotificationCenter.default.addObserver(forName: NSApplication.didBecomeActiveNotification,
                                                                    object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.syncLoop() }
            }
        }
        syncLoop()
    }

    public override func viewDidMoveToSuperview() {
        super.viewDidMoveToSuperview()
        syncLoop()
    }

    public override func viewDidUnhide() {
        super.viewDidUnhide()
        syncLoop()
    }

    public func setError(_ error: Bool) {
        guard engine.error != error else { return }
        engine.error = error
        engine.mood = error ? .worried : .idle
        syncLoop()
        needsDisplay = true
    }

    public func reset(error: Bool = false) {
        reporter.flush()
        engine.reset(error: error)
        calloutField.alphaValue = 0
        syncLoop()
        needsDisplay = true
    }

    isolated deinit {
        timer?.invalidate()
        activeObserver.map(NotificationCenter.default.removeObserver)
    }

    private func syncLoop() {
        engine.reducedMotion = CaperAccessibility.reduceMotion
        if let window, isActive, !isHidden, !engine.isIdleAtRest, NSApp.isActive, !isHiddenOrHasHiddenAncestor,
           window.occlusionState.contains(.visible) {
            startLoop()
        } else {
            stopLoop()
        }
    }

    /// Starts the timer, or re-paces a running one: 60 fps while someone moves
    /// the caper or a reaction plays, about 30 fps for the idle play, like web.
    /// Re-pacing keeps `lastTick`, so `dt` stays the real time between ticks.
    private func startLoop() {
        if timer == nil { lastTick = ProcessInfo.processInfo.systemUptime }
        let interval = engine.isActiveMotion ? 1.0 / 60.0 : 1.0 / 30.0
        guard timer?.timeInterval != interval else { return }
        timer?.invalidate()
        let t = Timer(timeInterval: interval, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick() }
        }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    private func stopLoop() {
        timer?.invalidate()
        timer = nil
        reporter.flush()
    }

    private func tick() {
        guard let window, NSApp.isActive, !isHiddenOrHasHiddenAncestor,
              window.occlusionState.contains(.visible) else {
            // Paused until activation, uncovering or unhiding restarts it via
            // syncLoop(); startLoop() resets lastTick so no time is skipped.
            stopLoop()
            return
        }
        let now = ProcessInfo.processInfo.systemUptime
        let dt = now - lastTick
        lastTick = now
        engine.reducedMotion = CaperAccessibility.reduceMotion
        if engine.isIdleAtRest {
            stopLoop()
            return
        }
        engine.step(rawDt: CGFloat(dt))
        startLoop()
        updateCallout()
        notifyCaptionIfNeeded()
        needsDisplay = true
    }

    private func updateCallout() {
        guard let c = engine.callout else {
            calloutField.alphaValue = 0
            return
        }
        let scale = min(bounds.width, bounds.height) / 200.0
        let radius = 52.0 * scale
        let progress = c.age / c.maxAge
        calloutField.stringValue = c.text
        calloutField.sizeToFit()
        let size = calloutField.frame.size
        calloutField.frame = NSRect(
            x: bounds.midX + c.x * radius - size.width / 2,
            y: bounds.midY + 4 * scale + c.y * radius - progress * 24 * scale - size.height / 2,
            width: size.width,
            height: size.height
        )
        calloutField.alphaValue = max(0, 1 - pow(progress, 1.8))
    }

    private func notifyCaptionIfNeeded() {
        let caption = engine.subCaption()
        let hintAlpha = engine.hintOpacity()
        if caption != lastCaption || abs(hintAlpha - lastHintAlpha) > 0.02 {
            lastCaption = caption
            lastHintAlpha = hintAlpha
            onCaptionChange?(caption, hintAlpha)
        }
    }

    private func normalized(_ event: NSEvent) -> CGPoint {
        let pt = convert(event.locationInWindow, from: nil)
        let scale = max(1, min(bounds.width, bounds.height)) / 200.0
        let radius = max(1, 52.0 * scale)
        return CGPoint(x: (pt.x - bounds.midX) / radius, y: (pt.y - (bounds.midY + 4 * scale)) / radius)
    }

    public override func resetCursorRects() {
        addCursorRect(bounds, cursor: engine.pressed ? .closedHand : .pointingHand)
    }

    private func finishRelease() {
        guard engine.pressed else { return }
        let flung = engine.release()
        let dizzy = flung || engine.mood == .dizzy
        // A squish counts when it is let go, so a press-and-drag is one squish.
        reporter.record(squishes: 1, flings: dizzy ? 1 : 0)
        onSquish?(dizzy, Double(engine.lastPower))
        SquishyCaperSounds.shared.play(SquishyCaperSounds.releaseKind(for: engine.mood), pokeIndex: engine.pokes)
        window?.invalidateCursorRects(for: self)
        syncLoop()
        needsDisplay = true
    }

    public override func mouseMoved(with event: NSEvent) {
        if engine.pressed && (NSEvent.pressedMouseButtons & 1) == 0 {
            finishRelease()
        }
        let n = normalized(event)
        engine.move(nx: n.x, ny: n.y)
        syncLoop()
    }

    public override func mouseExited(with event: NSEvent) {
        if engine.pressed && (NSEvent.pressedMouseButtons & 1) == 0 {
            finishRelease()
        }
        engine.leave()
    }

    public override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        let n = normalized(event)
        engine.press(nx: n.x, ny: n.y)
        SquishyCaperSounds.shared.play(.squish, pokeIndex: engine.pokes)
        window?.invalidateCursorRects(for: self)
        syncLoop()
        needsDisplay = true
    }

    public override func mouseDragged(with event: NSEvent) {
        if engine.pressed && (NSEvent.pressedMouseButtons & 1) == 0 {
            finishRelease()
            return
        }
        let n = normalized(event)
        engine.move(nx: n.x, ny: n.y)
        syncLoop()
    }

    public override func mouseUp(with event: NSEvent) {
        finishRelease()
    }

    public override func keyDown(with event: NSEvent) {
        if event.characters == " " || event.keyCode == 36 {
            engine.poke(fling: event.modifierFlags.contains(.shift))
            let dizzy = engine.mood == .dizzy
            reporter.record(squishes: 1, flings: dizzy ? 1 : 0)
            // Keyboard pokes have no hold or stretch to measure.
            onSquish?(dizzy, 0)
            SquishyCaperSounds.shared.play(SquishyCaperSounds.releaseKind(for: engine.mood), pokeIndex: engine.pokes)
            syncLoop()
            needsDisplay = true
        } else {
            super.keyDown(with: event)
        }
    }

    public override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        SquishyCaperRenderer.draw(in: ctx, bounds: bounds, engine: engine, isLightTheme: CaperThemeStore.isLightTheme)
    }
}

public struct SquishyCaperView: NSViewRepresentable {
    public var error: Bool
    public var onReportSquishes: ((Int, Int) -> Void)?
    public var onCaptionChange: ((String?, CGFloat) -> Void)?
    public var onSquish: ((Bool, Double) -> Void)?
    public init(
        error: Bool = false,
        onReportSquishes: ((Int, Int) -> Void)? = nil,
        onCaptionChange: ((String?, CGFloat) -> Void)? = nil,
        onSquish: ((Bool, Double) -> Void)? = nil
    ) {
        self.error = error
        self.onReportSquishes = onReportSquishes
        self.onCaptionChange = onCaptionChange
        self.onSquish = onSquish
    }
    public func makeNSView(context: Context) -> AppKitSquishyCaperView {
        let view = AppKitSquishyCaperView()
        view.setError(error)
        view.onReportSquishes = onReportSquishes
        view.onCaptionChange = onCaptionChange
        view.onSquish = onSquish
        return view
    }
    public func updateNSView(_ nsView: AppKitSquishyCaperView, context: Context) {
        nsView.setError(error)
        nsView.onReportSquishes = onReportSquishes
        nsView.onCaptionChange = onCaptionChange
        nsView.onSquish = onSquish
    }
}
#endif
