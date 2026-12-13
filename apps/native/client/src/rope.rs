//! The reply string as a physical thread, as web's `apps/web/src/chat/rope.ts`
//! (keep the two in step): a chain of point masses joined by slightly elastic
//! links (XPBD distance constraints), pinned at both cup backs. It is longer
//! than the gap, so it hangs under gravity, draped around both avatars.
//! Scrolling acts only through its acceleration, felt as extra or reduced
//! gravity and capped below the thread's weight, so a steady scroll leaves it
//! hanging and a hard stop gives a small give that air drag settles. Every
//! reply's thread has its own feel, from its client message ID.
//!
//! Coordinates are logical pixels in the reply row's own space, y down.

const SEGMENTS: usize = 16;
const SUBSTEP: f64 = 1.0 / 240.0;
const ITERATIONS: usize = 10;
/// How far the cup's mouth sits from its back, where the thread is tied.
const CUP: f64 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A solid disc the thread drapes over, such as an avatar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Circle {
    pub x: f64,
    pub y: f64,
    pub r: f64,
}

/// One thread's physical character, derived from its reply.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel {
    /// Length over the straight gap between the pins.
    pub slack: f64,
    /// Pixels per second squared.
    pub gravity: f64,
    /// Linear air drag, per second.
    pub drag: f64,
    /// Quadratic air drag, per pixel per second of speed.
    pub air: f64,
    /// Link stretchiness: higher stretches and bounces more.
    pub compliance: f64,
    /// Bending stiffness, 0 (limp) to about 0.04 (wiry).
    pub bend: f64,
    /// Strongest frame acceleration felt, as a multiple of gravity.
    pub cap: f64,
}

impl Feel {
    /// FNV-1a of the key's UTF-8 bytes, then a xorshift stream: the same
    /// numbers web's `ropeFeel` draws, in the same order.
    pub fn of(key: &str) -> Self {
        let mut seed = key.bytes().fold(2_166_136_261u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(16_777_619)
        });
        if seed == 0 {
            seed = 1;
        }
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            f64::from(seed) / 4_294_967_296.0
        };
        let mut between = |low: f64, high: f64| low + next() * (high - low);
        Self {
            slack: between(1.04, 1.6),
            gravity: between(2600.0, 4200.0),
            drag: between(3.5, 5.0),
            air: between(0.0025, 0.004),
            compliance: between(0.000_001, 0.000_003),
            bend: between(0.0, 0.04),
            cap: between(0.85, 0.98),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Rope {
    pub x: [f64; SEGMENTS + 1],
    pub y: [f64; SEGMENTS + 1],
    px: [f64; SEGMENTS + 1],
    py: [f64; SEGMENTS + 1],
    segment: f64,
    feel: Feel,
    pending: f64,
}

impl Rope {
    pub fn new(start: Point, end: Point, feel: Feel) -> Self {
        let length = (end.x - start.x).hypot(end.y - start.y) * feel.slack + 6.0;
        let mut rope = Self {
            x: [0.0; SEGMENTS + 1],
            y: [0.0; SEGMENTS + 1],
            px: [0.0; SEGMENTS + 1],
            py: [0.0; SEGMENTS + 1],
            segment: length / SEGMENTS as f64,
            feel,
            pending: 0.0,
        };
        for i in 0..=SEGMENTS {
            let t = i as f64 / SEGMENTS as f64;
            // Straight, for gravity to drop: it settles on the near side of any avatar.
            rope.x[i] = start.x + (end.x - start.x) * t;
            rope.y[i] = start.y + (end.y - start.y) * t;
        }
        rope.px = rope.x;
        rope.py = rope.y;
        rope
    }

    /// Advances `dt` seconds with the ends pinned; `frame_y` is the frame's own
    /// acceleration (px/s², y down). Returns the largest per-substep movement.
    pub fn step(
        &mut self,
        start: Point,
        end: Point,
        dt: f64,
        obstacles: &[Circle],
        frame_y: f64,
        extra_drag: f64,
    ) -> f64 {
        let feel = self.feel;
        let last = SEGMENTS;
        let keep = (-(feel.drag + extra_drag) * SUBSTEP).exp();
        let limit = feel.cap * feel.gravity;
        let fy = feel.gravity - frame_y.clamp(-limit, limit);
        let softness = feel.compliance / (SUBSTEP * SUBSTEP);
        let mut moved = 0.0f64;
        self.pending = (self.pending + dt).min(0.05);
        while self.pending >= SUBSTEP {
            self.pending -= SUBSTEP;
            moved = 0.0;
            let mut lambda = [0.0f64; SEGMENTS];
            let (x, y, px, py) = (&mut self.x, &mut self.y, &mut self.px, &mut self.py);
            for i in 1..last {
                // Plain square roots throughout: these distances are a few
                // pixels, so `hypot`'s overflow scaling only costs time here.
                let (mx, my) = (x[i] - px[i], y[i] - py[i]);
                let speed = (mx * mx + my * my).sqrt() / SUBSTEP;
                let slow = keep / (1.0 + feel.air * speed * SUBSTEP);
                let vx = (x[i] - px[i]) * slow;
                let vy = (y[i] - py[i]) * slow;
                px[i] = x[i];
                py[i] = y[i];
                x[i] += vx;
                y[i] += vy + fy * SUBSTEP * SUBSTEP;
                moved = moved.max(vx.abs()).max(vy.abs());
            }
            (x[0], y[0], px[0], py[0]) = (start.x, start.y, start.x, start.y);
            (x[last], y[last], px[last], py[last]) = (end.x, end.y, end.x, end.y);
            for i in 1..last {
                x[i] += ((x[i - 1] + x[i + 1]) / 2.0 - x[i]) * feel.bend;
                y[i] += ((y[i - 1] + y[i + 1]) / 2.0 - y[i]) * feel.bend;
            }
            for pass in 0..ITERATIONS {
                // Alternate direction so neither pin is favoured.
                for k in 0..last {
                    let i = if pass % 2 == 0 { k } else { last - 1 - k };
                    let dx = x[i + 1] - x[i];
                    let dy = y[i + 1] - y[i];
                    let distance = (dx * dx + dy * dy).sqrt().max(1e-6);
                    let wa = if i == 0 { 0.0 } else { 1.0 };
                    let wb = if i + 1 == last { 0.0 } else { 1.0 };
                    let delta =
                        (-(distance - self.segment) - softness * lambda[i]) / (wa + wb + softness);
                    lambda[i] += delta;
                    let (nx, ny) = (dx / distance * delta, dy / distance * delta);
                    x[i] -= nx * wa;
                    y[i] -= ny * wa;
                    x[i + 1] += nx * wb;
                    y[i + 1] += ny * wb;
                }
                for c in obstacles {
                    let r_sq = c.r * c.r;
                    for i in 1..last {
                        let (dx, dy) = (x[i] - c.x, y[i] - c.y);
                        let dist_sq = dx * dx + dy * dy;
                        if dist_sq < r_sq && dist_sq > 1e-12 {
                            let distance = dist_sq.sqrt();
                            x[i] = c.x + dx / distance * c.r;
                            y[i] = c.y + dy / distance * c.r;
                        }
                    }
                }
            }
        }
        moved
    }

    /// Runs until it hangs still, so it appears at rest with no idle motion.
    pub fn settle(&mut self, start: Point, end: Point, obstacles: &[Circle]) {
        let mut calm = 0;
        for _ in 0..600 {
            if calm >= 60 {
                break;
            }
            calm = if self.step(start, end, 1.0 / 60.0, obstacles, 0.0, 4.0) < 0.0005 {
                calm + 1
            } else {
                0
            };
        }
    }

    /// Direction the thread leaves a pin at, in radians.
    pub fn angle(&self, at_end: bool) -> f64 {
        let (i, j) = if at_end {
            (SEGMENTS, SEGMENTS - 1)
        } else {
            (0, 1)
        };
        (self.y[j] - self.y[i]).atan2(self.x[j] - self.x[i])
    }

    /// The thread as quadratic curves through its points, as web's path:
    /// a start, then `(control, end)` pairs, ending on the last pin.
    pub fn curves(&self) -> (Point, Vec<(Point, Point)>) {
        let p = |i: usize| Point {
            x: self.x[i],
            y: self.y[i],
        };
        let mut out = Vec::with_capacity(SEGMENTS);
        for i in 1..SEGMENTS {
            let mid = Point {
                x: (self.x[i] + self.x[i + 1]) / 2.0,
                y: (self.y[i] + self.y[i + 1]) / 2.0,
            };
            out.push((p(i), mid));
        }
        let end = p(SEGMENTS);
        out.push((end, end));
        (p(0), out)
    }
}

/// Where one reply's string is tied: both cup mouths on their avatars' left
/// edges, and the avatars (centre and radius, 0 for none) it drapes around.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchors {
    pub source: Point,
    pub source_r: f64,
    pub target: Point,
    pub target_r: f64,
}

/// One reply's hanging string with its cups, fed the row's on-screen y each
/// frame. `tick` says whether it still moves and needs another frame.
#[derive(Clone, Debug)]
pub struct Dangle {
    anchors: Anchors,
    rope: Rope,
    rest_target: f64,
    rest_source: f64,
    /// The cups' turns on their mouths, radians: the source (upper) and target.
    pub source_turn: f64,
    pub target_turn: f64,
    screen_y: Option<f64>,
    velocity: f64,
    quiet: u32,
    moving: bool,
}

fn back(mouth: Point, turn: f64) -> Point {
    Point {
        x: mouth.x - CUP * turn.cos(),
        y: mouth.y - CUP * turn.sin(),
    }
}

impl Anchors {
    fn avatars(&self) -> ([Circle; 2], usize) {
        let mut out = [Circle {
            x: 0.0,
            y: 0.0,
            r: 0.0,
        }; 2];
        let mut len = 0;
        for (p, r) in [(self.target, self.target_r), (self.source, self.source_r)] {
            if r > 0.0 {
                out[len] = Circle {
                    x: p.x + r,
                    y: p.y,
                    r: r + 1.5,
                };
                len += 1;
            }
        }
        (out, len)
    }
}

impl Dangle {
    pub fn new(key: &str, anchors: Anchors) -> Self {
        let (start, end) = (back(anchors.target, 0.0), back(anchors.source, 0.0));
        let mut rope = Rope::new(start, end, Feel::of(key));
        let (obstacles, count) = anchors.avatars();
        rope.settle(start, end, &obstacles[..count]);
        Self {
            rest_target: rope.angle(false),
            rest_source: rope.angle(true),
            anchors,
            rope,
            source_turn: 0.0,
            target_turn: 0.0,
            screen_y: None,
            velocity: 0.0,
            quiet: 0,
            moving: false,
        }
    }

    pub fn anchors(&self) -> Anchors {
        self.anchors
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    /// Whether it still swings and wants another tick.
    pub fn is_moving(&self) -> bool {
        self.moving
    }

    /// Back at rest, hanging still: for reduced motion, or a row scrolled away.
    pub fn rest(&mut self) {
        // Already hanging still from its last settle or swing: settling
        // again (several milliseconds) would only redraw the same shape.
        if !self.moving && self.source_turn == 0.0 && self.target_turn == 0.0 {
            self.velocity = 0.0;
            self.quiet = 0;
            self.screen_y = None;
            return;
        }
        let a = self.anchors;
        self.source_turn = 0.0;
        self.target_turn = 0.0;
        self.velocity = 0.0;
        self.quiet = 0;
        self.moving = false;
        self.screen_y = None;
        let (obstacles, count) = a.avatars();
        self.rope.settle(
            back(a.target, 0.0),
            back(a.source, 0.0),
            &obstacles[..count],
        );
    }

    /// Advances `dt` seconds (since the last tick) with the row at `screen_y`
    /// (logical pixels, y down). With `animate` false it rests. Returns true
    /// while it moves, when the caller should tick again next frame.
    pub fn tick(&mut self, screen_y: f64, dt: f64, animate: bool) -> bool {
        if !animate {
            if self.moving || self.source_turn != 0.0 || self.target_turn != 0.0 {
                self.rest();
            }
            self.screen_y = Some(screen_y);
            return false;
        }
        let previous = self.screen_y.replace(screen_y).unwrap_or(screen_y);
        // Not drawn for a while (scrolled away mid-swing): it comes back hanging.
        if self.moving && dt > 0.25 {
            self.rest();
            self.screen_y = Some(screen_y);
            return false;
        }
        if !self.moving {
            if previous == screen_y {
                return false;
            }
            // Starting from rest: speed is measured from here on.
            self.moving = true;
            self.velocity = 0.0;
            self.quiet = 0;
            return true;
        }
        let dt = dt.clamp(1.0 / 240.0, 0.05);
        let raw = (screen_y - previous) / dt;
        let before = self.velocity;
        self.velocity += (raw - self.velocity) * (1.0 - (-dt / 0.12).exp());
        // Only a change of speed is felt, as real inertia.
        let acceleration = (self.velocity - before) / dt;
        let a = self.anchors;
        let (obstacles, count) = a.avatars();
        let moved = self.rope.step(
            back(a.target, self.target_turn),
            back(a.source, self.source_turn),
            dt,
            &obstacles[..count],
            acceleration,
            0.0,
        );
        // A cup pivots on its mouth toward the thread's pull, a little and with lag.
        let pivot = |current: f64, angle: f64, rest: f64| {
            let away = (angle - rest).sin().atan2((angle - rest).cos());
            current + ((away * 0.45).clamp(-0.45, 0.45) - current) * 0.25
        };
        self.target_turn = pivot(self.target_turn, self.rope.angle(false), self.rest_target);
        self.source_turn = pivot(self.source_turn, self.rope.angle(true), self.rest_source);
        let calm = moved < 0.003
            && self.velocity.abs() < 1.0
            && self.source_turn.abs() + self.target_turn.abs() < 0.002;
        self.quiet = if calm { self.quiet + 1 } else { 0 };
        self.moving = self.quiet <= 20;
        self.moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchors() -> Anchors {
        Anchors {
            source: Point { x: 57.0, y: 21.0 },
            source_r: 8.0,
            target: Point { x: 0.0, y: 117.0 },
            target_r: 17.0,
        }
    }

    /// Web's ropeFeel("client-1") draws slack 1.22 and gravity 2668 (rounded).
    #[test]
    fn feel_matches_web() {
        let feel = Feel::of("client-1");
        assert!((feel.slack - 1.22).abs() < 0.005, "{feel:?}");
        assert!((feel.gravity - 2668.0).abs() < 1.0, "{feel:?}");
        assert_ne!(Feel::of("client-1"), Feel::of("client-4"));
    }

    #[test]
    fn hangs_below_the_gap_and_settles_after_a_hard_stop() {
        let mut d = Dangle::new("client-1", anchors());
        let rest = d.rope().y;
        // The rope sags below the straight line between its pins.
        assert!(rest[SEGMENTS / 2] > (rest[0] + rest[SEGMENTS]) / 2.0 + 3.0);
        // Content scrolls up at 2000 px/s, then stops dead.
        let mut y = 0.0;
        let mut sway = 0.0f64;
        let mut frames = 0;
        for f in 0..600 {
            if f < 30 {
                y -= 2000.0 / 60.0;
            }
            let moving = d.tick(y, 1.0 / 60.0, true);
            for (now, then) in d.rope().y.iter().zip(rest) {
                sway = sway.max((now - then).abs());
            }
            frames = f;
            if !moving && f > 31 {
                break;
            }
        }
        assert!(sway < 6.0, "too lively: {sway}");
        assert!(frames < 300, "never settled");
    }

    #[test]
    fn steady_scrolling_barely_moves_it() {
        let mut d = Dangle::new("client-7", anchors());
        let rest = d.rope().y;
        let mut sway = 0.0f64;
        for f in 0..120 {
            d.tick(-500.0 * f as f64 / 60.0, 1.0 / 60.0, true);
            for (now, then) in d.rope().y.iter().zip(rest) {
                sway = sway.max((now - then).abs());
            }
        }
        assert!(sway < 3.0, "{sway}");
    }
}
