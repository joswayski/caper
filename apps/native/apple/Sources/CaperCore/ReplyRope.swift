import CoreGraphics
import Foundation

/// The reply string as a physical thread, as web's `apps/web/src/chat/rope.ts`,
/// Rust's `caper_client::rope` and Android's `Rope.kt` (keep them in step):
/// point masses joined by slightly elastic links (XPBD), pinned at both cup
/// backs, hanging under gravity and draped around both avatars. Scrolling acts
/// only through its acceleration, capped below the thread's weight, so a steady
/// scroll leaves it hanging and a hard stop gives a small give that air drag
/// settles. Coordinates are points in the reply context's own space, y down.
enum ReplyRope {
    static let segments = 16
    private static let substep = 1.0 / 240.0
    private static let iterations = 10
    private static let cup = 12.0

    struct Circle: Equatable { var x: Double, y: Double, r: Double }

    struct Feel: Equatable {
        var slack, gravity, drag, air, compliance, bend, cap: Double
        /// FNV-1a of the key's UTF-8 bytes, then xorshift: web's `ropeFeel`, in order.
        static func of(_ key: String) -> Feel {
            var seed = key.utf8.reduce(UInt32(2166136261)) { ($0 ^ UInt32($1)) &* 16777619 }
            if seed == 0 { seed = 1 }
            func between(_ low: Double, _ high: Double) -> Double {
                seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5
                return low + Double(seed) / 4294967296 * (high - low)
            }
            return Feel(slack: between(1.04, 1.6), gravity: between(2600, 4200), drag: between(3.5, 5),
                        air: between(0.0025, 0.004), compliance: between(0.000001, 0.000003),
                        bend: between(0, 0.04), cap: between(0.85, 0.98))
        }
    }

    struct Thread {
        var x = [Double](repeating: 0, count: segments + 1), y = [Double](repeating: 0, count: segments + 1)
        private var px = [Double](repeating: 0, count: segments + 1), py = [Double](repeating: 0, count: segments + 1)
        private let segment: Double, feel: Feel
        private var pending = 0.0

        init(start: CGPoint, end: CGPoint, feel: Feel) {
            self.feel = feel
            let (sx, sy, ex, ey) = (Double(start.x), Double(start.y), Double(end.x), Double(end.y))
            segment = (hypot(ex - sx, ey - sy) * feel.slack + 6) / Double(segments)
            for i in 0...segments {
                let t = Double(i) / Double(segments)
                // Straight, for gravity to drop: it settles on the near side of any avatar.
                x[i] = sx + (ex - sx) * t; y[i] = sy + (ey - sy) * t
            }
            px = x; py = y
        }

        mutating func step(start: CGPoint, end: CGPoint, dt: Double, obstacles: [Circle], frameY: Double, extraDrag: Double) -> Double {
            let last = segments
            let keep = exp(-(feel.drag + extraDrag) * substep)
            let limit = feel.cap * feel.gravity
            let fy = feel.gravity - min(max(frameY, -limit), limit)
            let softness = feel.compliance / (substep * substep)
            var moved = 0.0
            pending = min(pending + dt, 0.05)
            while pending >= substep {
                pending -= substep
                moved = 0
                var lambda = [Double](repeating: 0, count: segments)
                for i in 1..<last {
                    let speed = hypot(x[i] - px[i], y[i] - py[i]) / substep
                    let slow = keep / (1 + feel.air * speed * substep)
                    let vx = (x[i] - px[i]) * slow, vy = (y[i] - py[i]) * slow
                    px[i] = x[i]; py[i] = y[i]
                    x[i] += vx; y[i] += vy + fy * substep * substep
                    moved = max(moved, abs(vx), abs(vy))
                }
                x[0] = Double(start.x); y[0] = Double(start.y); px[0] = x[0]; py[0] = y[0]
                x[last] = Double(end.x); y[last] = Double(end.y); px[last] = x[last]; py[last] = y[last]
                for i in 1..<last {
                    x[i] += ((x[i - 1] + x[i + 1]) / 2 - x[i]) * feel.bend
                    y[i] += ((y[i - 1] + y[i + 1]) / 2 - y[i]) * feel.bend
                }
                for pass in 0..<iterations {
                    // Alternate direction so neither pin is favoured.
                    for k in 0..<last {
                        let i = pass % 2 == 0 ? k : last - 1 - k
                        let dx = x[i + 1] - x[i], dy = y[i + 1] - y[i]
                        let distance = max(hypot(dx, dy), 1e-6)
                        let wa: Double = i == 0 ? 0 : 1, wb: Double = i + 1 == last ? 0 : 1
                        let delta = (-(distance - segment) - softness * lambda[i]) / (wa + wb + softness)
                        lambda[i] += delta
                        let nx = dx / distance * delta, ny = dy / distance * delta
                        x[i] -= nx * wa; y[i] -= ny * wa
                        x[i + 1] += nx * wb; y[i + 1] += ny * wb
                    }
                    for c in obstacles {
                        for i in 1..<last {
                            let dx = x[i] - c.x, dy = y[i] - c.y, distance = hypot(dx, dy)
                            if distance < c.r && distance > 1e-6 { x[i] = c.x + dx / distance * c.r; y[i] = c.y + dy / distance * c.r }
                        }
                    }
                }
            }
            return moved
        }

        mutating func settle(start: CGPoint, end: CGPoint, obstacles: [Circle]) {
            var calm = 0, i = 0
            while i < 600 && calm < 60 {
                calm = step(start: start, end: end, dt: 1.0 / 60, obstacles: obstacles, frameY: 0, extraDrag: 4) < 0.0005 ? calm + 1 : 0
                i += 1
            }
        }

        func angle(atEnd: Bool) -> Double {
            let (i, j) = atEnd ? (segments, segments - 1) : (0, 1)
            return atan2(y[j] - y[i], x[j] - x[i])
        }

        /// A smooth path through the points, as web's.
        var path: CGPath {
            let path = CGMutablePath()
            path.move(to: CGPoint(x: x[0], y: y[0]))
            for i in 1..<segments {
                path.addQuadCurve(to: CGPoint(x: (x[i] + x[i + 1]) / 2, y: (y[i] + y[i + 1]) / 2), control: CGPoint(x: x[i], y: y[i]))
            }
            path.addLine(to: CGPoint(x: x[segments], y: y[segments]))
            return path
        }
    }

    /// Where one reply's string is tied: both cup mouths, and the avatars' radii (0 for none).
    struct Anchors: Equatable {
        var source: CGPoint, sourceR: Double, target: CGPoint, targetR: Double
        var avatars: [Circle] {
            [(target, targetR), (source, sourceR)].filter { $0.1 > 0 }.map { point, r in
                Circle(x: Double(point.x) + r, y: Double(point.y), r: r + 1.5)
            }
        }
    }

    private static func back(_ mouth: CGPoint, _ turn: Double) -> CGPoint {
        CGPoint(x: Double(mouth.x) - cup * cos(turn), y: Double(mouth.y) - cup * sin(turn))
    }

    /// One reply's hanging string with its cups, fed the row's on-screen y each frame.
    final class Dangle {
        let anchors: Anchors
        private(set) var thread: Thread
        private let restTarget: Double, restSource: Double
        private(set) var sourceTurn = 0.0, targetTurn = 0.0
        private var screenY: Double?, velocity = 0.0, quiet = 0
        private(set) var moving = false

        init(key: String, anchors: Anchors) {
            self.anchors = anchors
            let start = back(anchors.target, 0), end = back(anchors.source, 0)
            thread = Thread(start: start, end: end, feel: .of(key))
            thread.settle(start: start, end: end, obstacles: anchors.avatars)
            restTarget = thread.angle(atEnd: false); restSource = thread.angle(atEnd: true)
        }

        /// Back at rest, hanging still: for reduced motion, or a row scrolled away.
        func rest() {
            sourceTurn = 0; targetTurn = 0; velocity = 0; quiet = 0; moving = false; screenY = nil
            thread.settle(start: back(anchors.target, 0), end: back(anchors.source, 0), obstacles: anchors.avatars)
        }

        /// Advances `dt` seconds with the row at `y` (points, y down); true while it still moves.
        @discardableResult func tick(y: Double, dt: Double, animate: Bool) -> Bool {
            guard animate else {
                if moving || sourceTurn != 0 || targetTurn != 0 { rest() }
                screenY = y
                return false
            }
            let previous = screenY ?? y
            screenY = y
            if moving && dt > 0.25 { rest(); screenY = y; return false }
            if !moving {
                if previous == y { return false }
                moving = true; velocity = 0; quiet = 0
                return true
            }
            let step = min(max(dt, 1.0 / 240), 0.05)
            let raw = (y - previous) / step, before = velocity
            velocity += (raw - velocity) * (1 - exp(-step / 0.12))
            // Only a change of speed is felt, as real inertia.
            let acceleration = (velocity - before) / step
            let moved = thread.step(start: back(anchors.target, targetTurn), end: back(anchors.source, sourceTurn),
                                    dt: step, obstacles: anchors.avatars, frameY: acceleration, extraDrag: 0)
            func pivot(_ current: Double, _ angle: Double, _ rest: Double) -> Double {
                let away = atan2(sin(angle - rest), cos(angle - rest))
                return current + (min(max(away * 0.45, -0.45), 0.45) - current) * 0.25
            }
            targetTurn = pivot(targetTurn, thread.angle(atEnd: false), restTarget)
            sourceTurn = pivot(sourceTurn, thread.angle(atEnd: true), restSource)
            let calm = moved < 0.003 && abs(velocity) < 1 && abs(sourceTurn) + abs(targetTurn) < 0.002
            quiet = calm ? quiet + 1 : 0
            moving = quiet <= 20
            return moving
        }
    }
}

/// SwiftUI's handle on one reply's thread: created by the Canvas for its
/// geometry, ticked from scroll changes, never observed.
final class ReplyRopeHolder {
    private(set) var current: ReplyRope.Dangle?
    private var key = ""
    var y = 0.0
    func dangle(key: String, anchors: ReplyRope.Anchors) -> ReplyRope.Dangle {
        if let current, self.key == key, current.anchors == anchors { return current }
        let fresh = ReplyRope.Dangle(key: key, anchors: anchors)
        self.key = key; current = fresh
        return fresh
    }
}
