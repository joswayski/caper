package chat.caper.android

import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.hypot
import kotlin.math.sin

/**
 * The reply string as a physical thread, as web's `apps/web/src/chat/rope.ts`
 * and Rust's `caper_client::rope` (keep them in step): point masses joined by
 * slightly elastic links (XPBD), pinned at both cup backs, hanging under
 * gravity and draped around both avatars. Scrolling acts only through its
 * acceleration, capped below the thread's weight. Coordinates are dp in the
 * reply context's own space, y down.
 */
internal object Rope {
    const val SEGMENTS = 16
    private const val SUBSTEP = 1.0 / 240.0
    private const val ITERATIONS = 10
    private const val CUP = 12.0

    data class Point(val x: Double, val y: Double)
    data class Circle(val x: Double, val y: Double, val r: Double)

    data class Feel(
        val slack: Double, val gravity: Double, val drag: Double, val air: Double,
        val compliance: Double, val bend: Double, val cap: Double,
    ) {
        companion object {
            /** FNV-1a of the key's UTF-8 bytes, then xorshift: web's `ropeFeel`, in order. */
            fun of(key: String): Feel {
                var seed = key.toByteArray(Charsets.UTF_8).fold(2166136261u) { h, b -> (h xor b.toUByte().toUInt()) * 16777619u }
                if (seed == 0u) seed = 1u
                fun next(): Double {
                    seed = seed xor (seed shl 13)
                    seed = seed xor (seed shr 17)
                    seed = seed xor (seed shl 5)
                    return seed.toDouble() / 4294967296.0
                }
                fun between(low: Double, high: Double) = low + next() * (high - low)
                return Feel(
                    slack = between(1.04, 1.6), gravity = between(2600.0, 4200.0), drag = between(3.5, 5.0),
                    air = between(0.0025, 0.004), compliance = between(0.000001, 0.000003),
                    bend = between(0.0, 0.04), cap = between(0.85, 0.98),
                )
            }
        }
    }

    class Thread(start: Point, end: Point, private val feel: Feel) {
        val x = DoubleArray(SEGMENTS + 1)
        val y = DoubleArray(SEGMENTS + 1)
        private val px = DoubleArray(SEGMENTS + 1)
        private val py = DoubleArray(SEGMENTS + 1)
        private val segment = (hypot(end.x - start.x, end.y - start.y) * feel.slack + 6.0) / SEGMENTS
        private var pending = 0.0

        init {
            for (i in 0..SEGMENTS) {
                val t = i.toDouble() / SEGMENTS
                // Straight, for gravity to drop: it settles on the near side of any avatar.
                x[i] = start.x + (end.x - start.x) * t; y[i] = start.y + (end.y - start.y) * t
                px[i] = x[i]; py[i] = y[i]
            }
        }

        fun step(start: Point, end: Point, dt: Double, obstacles: List<Circle>, frameY: Double, extraDrag: Double): Double {
            val last = SEGMENTS
            val keep = exp(-(feel.drag + extraDrag) * SUBSTEP)
            val limit = feel.cap * feel.gravity
            val fy = feel.gravity - frameY.coerceIn(-limit, limit)
            val softness = feel.compliance / (SUBSTEP * SUBSTEP)
            var moved = 0.0
            pending = minOf(pending + dt, 0.05)
            while (pending >= SUBSTEP) {
                pending -= SUBSTEP
                moved = 0.0
                lambda.fill(0.0)
                for (i in 1 until last) {
                    val dpx = x[i] - px[i]; val dpy = y[i] - py[i]
                    val speed = kotlin.math.sqrt(dpx * dpx + dpy * dpy) / SUBSTEP
                    val slow = keep / (1.0 + feel.air * speed * SUBSTEP)
                    val vx = dpx * slow
                    val vy = dpy * slow
                    px[i] = x[i]; py[i] = y[i]
                    x[i] += vx; y[i] += vy + fy * SUBSTEP * SUBSTEP
                    moved = maxOf(moved, kotlin.math.abs(vx), kotlin.math.abs(vy))
                }
                x[0] = start.x; y[0] = start.y; px[0] = start.x; py[0] = start.y
                x[last] = end.x; y[last] = end.y; px[last] = end.x; py[last] = end.y
                for (i in 1 until last) {
                    x[i] += ((x[i - 1] + x[i + 1]) / 2 - x[i]) * feel.bend
                    y[i] += ((y[i - 1] + y[i + 1]) / 2 - y[i]) * feel.bend
                }
                for (pass in 0 until ITERATIONS) {
                    for (k in 0 until last) {
                        val i = if (pass % 2 == 0) k else last - 1 - k
                        val dx = x[i + 1] - x[i]; val dy = y[i + 1] - y[i]
                        val distance = maxOf(kotlin.math.sqrt(dx * dx + dy * dy), 1e-6)
                        val wa = if (i == 0) 0.0 else 1.0
                        val wb = if (i + 1 == last) 0.0 else 1.0
                        val delta = (-(distance - segment) - softness * lambda[i]) / (wa + wb + softness)
                        lambda[i] += delta
                        val nx = dx / distance * delta; val ny = dy / distance * delta
                        x[i] -= nx * wa; y[i] -= ny * wa
                        x[i + 1] += nx * wb; y[i + 1] += ny * wb
                    }
                    for (c in obstacles) for (i in 1 until last) {
                        val dx = x[i] - c.x; val dy = y[i] - c.y
                        val distSq = dx * dx + dy * dy
                        if (distSq < c.r * c.r && distSq > 1e-12) {
                            val distance = kotlin.math.sqrt(distSq)
                            x[i] = c.x + dx / distance * c.r; y[i] = c.y + dy / distance * c.r
                        }
                    }
                }
            }
            return moved
        }

        private val lambda = DoubleArray(SEGMENTS)

        fun settle(start: Point, end: Point, obstacles: List<Circle>) {
            var calm = 0
            var i = 0
            while (i < 600 && calm < 60) {
                calm = if (step(start, end, 1.0 / 60.0, obstacles, 0.0, 4.0) < 0.0005) calm + 1 else 0
                i++
            }
        }

        fun angle(atEnd: Boolean): Double {
            val (i, j) = if (atEnd) SEGMENTS to SEGMENTS - 1 else 0 to 1
            return atan2(y[j] - y[i], x[j] - x[i])
        }
    }

    /** Where one reply's string is tied: both cup mouths, and the avatars' radii (0 for none). */
    data class Anchors(val source: Point, val sourceR: Double, val target: Point, val targetR: Double) {
        val avatars: List<Circle> = buildList(2) {
            if (targetR > 0) add(Circle(target.x + targetR, target.y, targetR + 1.5))
            if (sourceR > 0) add(Circle(source.x + sourceR, source.y, sourceR + 1.5))
        }
    }

    private fun back(mouth: Point, turn: Double) = Point(mouth.x - CUP * cos(turn), mouth.y - CUP * sin(turn))

    /** One reply's hanging string with its cups, fed the row's on-screen y each frame. */
    class Dangle(private val key: String, val anchors: Anchors) {
        val thread = Thread(back(anchors.target, 0.0), back(anchors.source, 0.0), Feel.of(key))
        private val restTarget: Double
        private val restSource: Double
        var sourceTurn = 0.0; private set
        var targetTurn = 0.0; private set
        private var screenY: Double? = null
        private var velocity = 0.0
        private var quiet = 0
        var moving = false; private set

        init {
            thread.settle(back(anchors.target, 0.0), back(anchors.source, 0.0), anchors.avatars)
            restTarget = thread.angle(false); restSource = thread.angle(true)
        }

        fun rest() {
            sourceTurn = 0.0; targetTurn = 0.0; velocity = 0.0; quiet = 0; moving = false; screenY = null
            thread.settle(back(anchors.target, 0.0), back(anchors.source, 0.0), anchors.avatars)
        }

        /** Advances `dt` seconds with the row at `y` (dp, y down); true while it still moves. */
        fun tick(y: Double, dt: Double, animate: Boolean): Boolean {
            if (!animate) {
                if (moving || sourceTurn != 0.0 || targetTurn != 0.0) rest()
                screenY = y
                return false
            }
            val previous = screenY ?: y
            screenY = y
            if (moving && dt > 0.25) { rest(); screenY = y; return false }
            if (!moving) {
                if (previous == y) return false
                moving = true; velocity = 0.0; quiet = 0
                return true
            }
            val step = dt.coerceIn(1.0 / 240.0, 0.05)
            val raw = (y - previous) / step
            val before = velocity
            velocity += (raw - velocity) * (1 - exp(-step / 0.12))
            // Only a change of speed is felt, as real inertia.
            val acceleration = (velocity - before) / step
            val moved = thread.step(back(anchors.target, targetTurn), back(anchors.source, sourceTurn), step, anchors.avatars, acceleration, 0.0)
            fun pivot(current: Double, angle: Double, rest: Double): Double {
                val away = atan2(sin(angle - rest), cos(angle - rest))
                return current + ((away * 0.45).coerceIn(-0.45, 0.45) - current) * 0.25
            }
            targetTurn = pivot(targetTurn, thread.angle(false), restTarget)
            sourceTurn = pivot(sourceTurn, thread.angle(true), restSource)
            val calm = moved < 0.003 && kotlin.math.abs(velocity) < 1 && kotlin.math.abs(sourceTurn) + kotlin.math.abs(targetTurn) < 0.002
            quiet = if (calm) quiet + 1 else 0
            moving = quiet <= 20
            return moving
        }
    }
}
