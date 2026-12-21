//! The selected space's liquid glow in the space rail, as web's
//! `apps/web/src/spaces/spaceGlow.ts` shader: a plate in the sidebar's colour
//! that melts out of the sidebar around the selected tile, rimmed in the space
//! icon's own colours. Switching spaces moves it like a soft cell: its leading
//! end reaches ahead, its trailing end lags and then snaps after it, pinching
//! a waist as it stretches and bulging as it squashes, and it wobbles still,
//! picking up the colours of the tiles it passes; on arrival a faint glint,
//! different every time, flickers along the rim. Tiles cast soft shadows on
//! the light.
//!
//! [`render`] rasterises one frame into premultiplied RGBA for the band of the
//! rail around the plate, so callers only redraw a small image. Coordinates are
//! the rail's points, y down, scrolled with the tiles. Apple
//! (`SpaceGlow.swift`) and Android (`SpaceGlow.kt`) port these functions line
//! for line; keep the four in step.

use rayon::prelude::*;
use std::sync::OnceLock;

/// An RGB colour with channels in 0..=1.
pub type Rgb = [f32; 3];

/// Monogram tiles and icons without a clear colour glow in Caper green.
pub const DEFAULT_COLORS: [Rgb; 2] = [
    [
        0x77 as f32 / 255.0,
        0xa6 as f32 / 255.0,
        0x59 as f32 / 255.0,
    ],
    [
        0x4c as f32 / 255.0,
        0xc9 as f32 / 255.0,
        0x70 as f32 / 255.0,
    ],
];

/// How far above and below the plate the glow reaches, in points: the band
/// [`render`] needs to cover.
pub const REACH: f32 = 150.0;

/// How far past the rail's edge, into the sidebar, the rim's light spills, in
/// points: the width [`render_spill`] covers. Only the rail edge's line
/// spills, as a soft halo; the plate and its texture stay in the rail.
pub const SPILL: f32 = 16.0;

/// How far the cell's ends may part beyond its resting length, and how far
/// they may squash together, in points.
const STRETCH: f32 = 40.0;
const SQUASH: f32 = 9.0;

/// How deep the waist a stretched cell pinches in at its middle is, and how
/// tall, in points; and how far a squashed cell bulges, per point it squashes.
const WAIST: f32 = 12.0;
const WAIST_SPREAD: f32 = 16.0;
const BULGE: f32 = 1.0;

/// How far a stretched cell swells out at its middle on a long jump, in
/// points, and the glide spans over which it turns from dividing (a waist,
/// between neighbours) to round (a swelling, further), in points. A waist
/// held all the way down a long jump reads as two lobes, an "M", travelling.
const SWELL: f32 = 7.0;
const ROUND: (f32, f32) = (60.0, 110.0);

/// Momentum: the cell's weight leans toward where it is going. Its lean
/// chases the glide's speed, eased into -1..1 by [`LEAN_SPEED`] points per
/// second, on a damped spring (angular frequency, damping ratio), so it builds
/// up as the cell sets off, still leans forward as it brakes into the tile,
/// and wobbles back once before resting. Leaning, the cell's swelling moves
/// [`LEAN_SHIFT`] of the way to its leading end, which swells [`HEAD`] points
/// more, its waist slides back, and its trailing end tapers in by [`TAPER`].
const LEAN: (f32, f32) = (16.0, 0.5);
const LEAN_SPEED: f32 = 300.0;
const LEAN_SHIFT: f32 = 0.45;
const HEAD: f32 = 4.0;
const TAPER: f32 = 8.0;

/// How the cell's ends chase its centre: (angular frequency in radians per
/// second, damping ratio). The leading end is quick and overshoots a little;
/// the trailing end lags, then snaps in after it. The leading end chases
/// where the centre will be [`AHEAD`] seconds on, so it reaches out first,
/// but never more than [`REACH_AHEAD`] points ahead: on a long jump it would
/// otherwise race ahead early, then stall while the cell folds in behind it.
const LEAD: (f32, f32) = (34.0, 0.35);
const TRAIL: (f32, f32) = (14.0, 0.42);
const AHEAD: f32 = 0.06;
const REACH_AHEAD: f32 = 20.0;

/// One frame's inputs.
pub struct Frame<'a> {
    /// The rail's width, its right edge meeting the sidebar.
    pub rail_width: f32,
    /// Half a tile's side and its corner radius.
    pub tile_half: f32,
    pub tile_radius: f32,
    /// Every space tile's centre y, top to bottom; tiles sit centred in the rail.
    pub tiles: &'a [f32],
    /// The cell's centre and its velocity (points per second), and where its
    /// two ends are, from [`Spring`]: its top edge sits a tab's half-height
    /// above `upper` and its bottom edge as far below `lower`. All three meet
    /// at rest.
    pub y: f32,
    pub velocity: f32,
    pub upper: f32,
    pub lower: f32,
    /// How round the stretched cell is, from [`Spring`]: 0 pinches a waist,
    /// as between neighbours; 1 swells out, as on a long jump.
    pub round: f32,
    /// Which way and how far the cell's weight leans, from [`Spring`]: -1
    /// fully up the rail, 1 fully down, 0 even.
    pub lean: f32,
    /// Seconds since the selection changed, for the glint that runs along the
    /// rim on arrival.
    pub since_select: f32,
    /// A random number in 0..1 drawn at each selection change, so each
    /// arrival's glint starts somewhere else, runs its own way and speed, and
    /// breaks up differently.
    pub seed: f32,
    /// A free-running clock in seconds, for the glow's slow drift and breathing.
    pub time: f32,
    /// The two glow colours where the plate is now, from [`colors_at`].
    pub colors: [Rgb; 2],
    /// The sidebar's colour, which the plate is filled with.
    pub sidebar: Rgb,
}

/// The liquid's motion toward the selected tile. Its centre glides eased
/// out: it leaves at speed and settles without overshoot, longer for longer
/// trips (about 0.28 s to the next tile, at most 0.42 s). A new target
/// mid-flight starts a new glide from where it is, keeping its speed when it
/// already heads that way. Its two ends chase the centre on damped springs
/// ([`LEAD`] and [`TRAIL`]), held within [`STRETCH`] and [`SQUASH`] of each
/// other, and it settles once they rest on it. A step covers at most
/// [`MAX_STEP`], so a frame the app was too busy to draw slows the glide
/// rather than making it jump.
pub const MAX_STEP: f32 = 1.0 / 30.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub y: f32,
    pub velocity: f32,
    /// The cell's ends: see [`Frame::upper`].
    pub upper: f32,
    pub lower: f32,
    /// How round the stretched cell is: see [`Frame::round`].
    pub round: f32,
    /// Its momentum's lean: see [`Frame::lean`].
    pub lean: f32,
    upper_velocity: f32,
    lower_velocity: f32,
    lean_velocity: f32,
    from: f32,
    to: f32,
    start_velocity: f32,
    elapsed: f32,
    duration: f32,
    /// Per-hop subtle organic variation scales (1.0 / 0.0 when neutral).
    lead_w_scale: f32,
    trail_w_scale: f32,
    damp_scale: f32,
    lean_bias: f32,
}

/// Deterministic bounded per-hop organic variation derived from a 0..1 seed.
fn hop_variation(seed: f32) -> (f32, f32, f32, f32) {
    let frac_sin = |x: f32| {
        let v = x.sin() * 43_758.547;
        v - v.floor()
    };
    let a = frac_sin(seed * 127.1 + 1.3);
    let b = frac_sin(seed * 269.5 + 4.7);
    let c = frac_sin(seed * 419.2 + 9.1);
    let d = frac_sin(seed * 613.7 + 2.5);
    (
        0.93 + a * 0.14,  // ±7% lead angular frequency
        0.92 + b * 0.16,  // ±8% trail angular frequency
        0.94 + c * 0.14,  // 0.94..1.08 damping (never wobblier, subtly varied)
        (d - 0.5) * 0.14, // subtle ±7% lean bias
    )
}

impl Spring {
    pub fn at(y: f32) -> Self {
        Self {
            y,
            velocity: 0.0,
            upper: y,
            lower: y,
            upper_velocity: 0.0,
            lower_velocity: 0.0,
            round: 0.0,
            lean: 0.0,
            lean_velocity: 0.0,
            from: y,
            to: y,
            start_velocity: 0.0,
            elapsed: 0.0,
            duration: 0.0,
            lead_w_scale: 1.0,
            trail_w_scale: 1.0,
            damp_scale: 1.0,
            lean_bias: 0.0,
        }
    }

    /// Shifts the entire spring by `delta` points (for 1:1 scroll tracking without spring lag).
    pub fn shift(&mut self, delta: f32) {
        self.y += delta;
        self.upper += delta;
        self.lower += delta;
        self.from += delta;
        self.to += delta;
    }

    /// Advances `dt` seconds toward `target` with neutral (deterministic) parameters.
    /// Returns false once settled.
    pub fn step(&mut self, target: f32, dt: f32) -> bool {
        self.step_inner(target, dt, None)
    }

    /// Advances `dt` seconds toward `target`, seeding subtle bounded per-hop variation
    /// whenever `target` changes so consecutive hops feel organic rather than identical.
    pub fn step_seeded(&mut self, target: f32, dt: f32, seed: f32) -> bool {
        self.step_inner(target, dt, Some(seed))
    }

    fn step_inner(&mut self, target: f32, dt: f32, seed: Option<f32>) -> bool {
        if target != self.to {
            let (lead_w_scale, trail_w_scale, damp_scale, lean_bias) =
                seed.map_or((1.0, 1.0, 1.0, 0.0), hop_variation);
            let span = target - self.y;
            let dur_scale = if seed.is_some() {
                0.95 + (trail_w_scale - 0.92) * 0.6
            } else {
                1.0
            };
            let duration = (0.24 + span.abs() * 0.0008).min(0.42) * dur_scale;
            // Leaves at twice the average speed (an ease-out), or faster if it
            // is already moving that way; three times is the most that never
            // overshoots.
            let average = span / duration;
            let start_velocity = if span == 0.0 {
                0.0
            } else {
                let toward = self.velocity * span.signum();
                span.signum() * toward.clamp(2.0 * average.abs(), 3.0 * average.abs())
            };
            *self = Self {
                from: self.y,
                to: target,
                // Never less round within a chain of glides, so a waist does not
                // pop in on a cell that is still stretched.
                round: smoothstep(ROUND.0, ROUND.1, span.abs()).max(self.round),
                start_velocity,
                elapsed: 0.0,
                duration,
                lead_w_scale,
                trail_w_scale,
                damp_scale,
                lean_bias,
                ..*self
            };
        }
        let dt = dt.clamp(0.0, MAX_STEP);
        if self.elapsed < self.duration {
            self.elapsed = (self.elapsed + dt).min(self.duration);
            let t = self.elapsed / self.duration;
            // A cubic from (from, start_velocity) to (to, at rest).
            let (t2, t3) = (t * t, t * t * t);
            let span = self.to - self.from;
            self.y = self.from
                + span * (3.0 * t2 - 2.0 * t3)
                + self.start_velocity * self.duration * (t3 - 2.0 * t2 + t);
            self.velocity = span * (6.0 * t - 6.0 * t2) / self.duration
                + self.start_velocity * (3.0 * t2 - 4.0 * t + 1.0);
        }
        // The ends, in steps of at most 1/240 s so every frame rate moves them
        // alike.
        let down = self.to >= self.from;
        let lead = (LEAD.0 * self.lead_w_scale, LEAD.1 * self.damp_scale);
        let trail = (TRAIL.0 * self.trail_w_scale, TRAIL.1 * self.damp_scale);
        let (upper, lower) = if down {
            ((trail, 0.0), (lead, AHEAD))
        } else {
            ((lead, AHEAD), (trail, 0.0))
        };
        let steps = (dt * 240.0).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as usize {
            let goal =
                |ahead: f32| self.y + (self.velocity * ahead).clamp(-REACH_AHEAD, REACH_AHEAD);
            let chase = |p: &mut f32, v: &mut f32, ((w, z), ahead): ((f32, f32), f32)| {
                *v += (w * w * (goal(ahead) - *p) - 2.0 * z * w * *v) * h;
                *p += *v * h;
            };
            chase(&mut self.upper, &mut self.upper_velocity, upper);
            chase(&mut self.lower, &mut self.lower_velocity, lower);
            let (w, z) = LEAN;
            let speed_factor = self.velocity / (self.velocity.abs() + LEAN_SPEED);
            let toward = speed_factor + self.lean_bias * speed_factor.abs();
            self.lean_velocity +=
                (w * w * (toward - self.lean) - 2.0 * z * w * self.lean_velocity) * h;
            self.lean += self.lean_velocity * h;
            // The leading end drags the trailing one along past the stretch it
            // holds, and pushes it back past the squash.
            let length = (self.lower - self.upper).clamp(-SQUASH, STRETCH);
            if length != self.lower - self.upper {
                if down {
                    self.upper = self.lower - length;
                    self.upper_velocity = self.lower_velocity;
                } else {
                    self.lower = self.upper + length;
                    self.lower_velocity = self.upper_velocity;
                }
            }
        }
        let still = |p: f32, v: f32| (p - self.y).abs() < 0.15 && v.abs() < 4.0;
        if self.elapsed >= self.duration
            && still(self.upper, self.upper_velocity)
            && still(self.lower, self.lower_velocity)
            && self.lean.abs() < 0.04
            && self.lean_velocity.abs() < 0.6
        {
            *self = Self::at(target);
            return false;
        }
        true
    }
}

/// Critically-damped 1D follower for smooth horizontal/size/presence/colour transitions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Follow {
    pub value: f32,
    velocity: f32,
    to: f32,
}

impl Follow {
    pub fn at(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            to: value,
        }
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.to = value;
        self.velocity = 0.0;
    }

    pub fn step(&mut self, target: f32, dt: f32, omega: f32, zeta: f32) -> bool {
        self.to = target;
        let dt = dt.clamp(0.0, MAX_STEP);
        let steps = (dt * 240.0).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as usize {
            self.velocity +=
                (omega * omega * (target - self.value) - 2.0 * zeta * omega * self.velocity) * h;
            self.value += self.velocity * h;
        }
        if (target - self.value).abs() < 0.002 && self.velocity.abs() < 0.02 {
            self.snap(target);
            return false;
        }
        true
    }
}

/// The glow colours at plate position `y`, blending between the two nearest
/// tiles so a moving plate takes on each icon it passes.
pub fn colors_at(tiles: &[f32], colors: &[[Rgb; 2]], y: f32) -> [Rgb; 2] {
    let count = tiles.len().min(colors.len());
    if count == 0 {
        return DEFAULT_COLORS;
    }
    if y <= tiles[0] {
        return colors[0];
    }
    for i in 1..count {
        if y <= tiles[i] {
            let span = (tiles[i] - tiles[i - 1]).max(1.0);
            let m = smoothstep(0.0, 1.0, (y - tiles[i - 1]) / span);
            let mix3 =
                |a: Rgb, b: Rgb| [mix(a[0], b[0], m), mix(a[1], b[1], m), mix(a[2], b[2], m)];
            return [
                mix3(colors[i - 1][0], colors[i][0]),
                mix3(colors[i - 1][1], colors[i][1]),
            ];
        }
    }
    colors[count - 1]
}

/// The two strongest hues in an icon's RGBA pixels (straight alpha, any size;
/// 32x32 or smaller is plenty), brightened to glow. None for grey icons.
pub fn icon_colors(rgba: &[u8]) -> Option<[Rgb; 2]> {
    const BINS: usize = 12;
    let mut weight = [0.0f32; BINS];
    let mut sum = [[0.0f32; 3]; BINS];
    for px in rgba.as_chunks::<4>().0 {
        if px[3] < 128 {
            continue;
        }
        let rgb = [
            px[0] as f32 / 255.0,
            px[1] as f32 / 255.0,
            px[2] as f32 / 255.0,
        ];
        let (h, s, v) = hsv(rgb);
        if s < 0.25 || v < 0.2 {
            continue;
        }
        let bin = ((h * BINS as f32) as usize).min(BINS - 1);
        let w = s * v;
        weight[bin] += w;
        for c in 0..3 {
            sum[bin][c] += rgb[c] * w;
        }
    }
    let top = (0..BINS).max_by(|&a, &b| weight[a].total_cmp(&weight[b]))?;
    // At least one percent of the icon's pixels must be colourful.
    if weight[top] < 0.01 * (rgba.len() / 4) as f32 {
        return None;
    }
    let second = (0..BINS)
        .filter(|&b| {
            let apart = b.abs_diff(top);
            apart.min(BINS - apart) >= 2 && weight[b] >= 0.15 * weight[top]
        })
        .max_by(|&a, &b| weight[a].total_cmp(&weight[b]));
    let glow = |bin: usize, lift: f32| {
        let w = weight[bin];
        let (h, s, v) = hsv([sum[bin][0] / w, sum[bin][1] / w, sum[bin][2] / w]);
        rgb_from_hsv(h, s.clamp(0.5, 0.9), (v.max(0.85) + lift).min(1.0))
    };
    let first = glow(top, 0.0);
    Some([
        first,
        second.map_or_else(|| glow(top, 0.15), |b| glow(b, 0.0)),
    ])
}

/// The rows of the rail a frame draws, in points from its top: [`REACH`]
/// around the cell.
pub fn band(frame: &Frame) -> (f32, f32) {
    (
        frame.y.min(frame.upper) - REACH,
        frame.y.max(frame.lower) + REACH,
    )
}

fn glow_pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
        (threads > 1)
            .then(|| {
                rayon::ThreadPoolBuilder::new()
                    .num_threads(threads)
                    .thread_name(|i| format!("space-glow-{i}"))
                    .build()
                    .ok()
            })
            .flatten()
    })
    .as_ref()
}

/// Rasterises rows `top..top + rows` (in device pixels, `scale` per point) of
/// the rail, `ceil(rail_width * scale)` pixels wide, as premultiplied RGBA8.
/// Rows are shared across the CPU's cores; it runs every display frame while
/// the plate moves.
pub fn render(frame: &Frame, scale: f32, top: usize, rows: usize) -> Vec<u8> {
    let width = (frame.rail_width * scale).ceil() as usize;
    let mut out = vec![0u8; width * rows * 4];
    if width == 0 || rows == 0 {
        return out;
    }
    let scene = Scene::new(frame, 1.0 / scale);
    let paint = |scratch: &mut Line, first: usize, band: &mut [u8]| {
        for (i, line) in band.chunks_exact_mut(width * 4).enumerate() {
            scene.row(scale, top + first + i, line, scratch);
        }
    };
    const BAND: usize = 8;
    match glow_pool() {
        Some(pool) if rows > BAND => pool.install(|| {
            out.par_chunks_mut(BAND * width * 4)
                .enumerate()
                .for_each_init(Line::default, |scratch, (i, band)| {
                    paint(scratch, i * BAND, band);
                });
        }),
        _ => {
            let mut scratch = Line::default();
            paint(&mut scratch, 0, &mut out);
        }
    }
    out
}

/// Rasterises the same rows of the sidebar's first [`SPILL`] points, where the
/// rim's light spills past the rail's edge, `ceil(SPILL * scale)` pixels wide,
/// as premultiplied RGBA8. Each row's light is the rail edge's, so this costs
/// one shaded point a row.
pub fn render_spill(frame: &Frame, scale: f32, top: usize, rows: usize) -> Vec<u8> {
    let width = (SPILL * scale).ceil() as usize;
    let mut out = vec![0u8; width * rows * 4];
    let scene = Scene::new(frame, 1.0 / scale);
    let mut l = Line::default();
    for (i, line) in out.chunks_exact_mut(width * 4).enumerate() {
        scene.fill_line((top + i) as f32 / scale + 0.5 / scale, &mut l);
        let (_, c, strength, d) = scene.shade_parts(&l, frame.rail_width);
        if scene.spill(c, strength, d, 0.0)[3] * 255.0 < 0.5 {
            continue;
        }
        for (col, px) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let v = scene.spill(c, strength, d, col as f32 / scale + 0.5 / scale);
            for (o, v) in px.iter_mut().zip(v) {
                *o = (v * 255.0 + 0.5) as u8;
            }
        }
    }
    out
}

/// One point's premultiplied colour: the shader. Points past the rail's edge
/// (`px > rail_width`) are the spill. `pixel` is a device pixel's size in
/// points, which the rim's line never gets thinner than.
pub fn shade(f: &Frame, tiles: &[f32], px: f32, py: f32, pixel: f32) -> [f32; 4] {
    let frame = Frame { tiles, ..*f };
    let scene = Scene::new(&frame, pixel);
    let mut l = Line::default();
    scene.fill_line(py, &mut l);
    if px > f.rail_width {
        let (_, c, strength, d) = scene.shade_parts(&l, f.rail_width);
        return scene.spill(c, strength, d, px - f.rail_width);
    }
    scene.shade_parts(&l, px).0
}

/// What a frame's pixels share, worked out once per frame.
struct Scene<'a> {
    f: &'a Frame<'a>,
    /// A device pixel's size in points.
    pixel: f32,
    cx: f32,
    /// The cell: a rounded box (centre x and y, half width and height,
    /// radius), how deep its waist pinches in, how far it bulges, and its
    /// momentum's lean.
    body: [f32; 5],
    waist: f32,
    bulge: f32,
    lean: f32,
    /// Tiles that shade the light: centre y and strength.
    shadows: Vec<(f32, f32)>,
    breathe: f32,
    /// The arrival glint: where it is round the plate's centre, how far it
    /// has faded in and out, and where its grain starts.
    glint_at: f32,
    glint_fade: f32,
    grain: f32,
    /// How far the plate's shapes reach from `f.y`, for skipping empty rows.
    reach: f32,
}

/// What a row's pixels share, reused across rows in each worker thread so
/// rasterising a frame does zero per-scanline heap allocations.
#[derive(Default)]
struct Line {
    py: f32,
    qy: f32,
    dy: f32,
    /// Row-constant waist, bulge, and taper adjustment to `plate`.
    plate_offset: f32,
    shadows: Vec<(f32, f32)>,
    trail_off: f32,
    /// Each noise octave's lattice values down this row, already blended
    /// between the lattice rows above and below it, from lattice column
    /// `.0` on: the row's pixels only blend across.
    noise: [(i32, Vec<f32>); 3],
}

impl Line {
    /// Three octaves of value noise at `x` on this row: the glow's slow
    /// colour drift.
    fn fbm(&self, mut x: f32) -> f32 {
        let (mut v, mut a) = (0.0, 0.5);
        for (first, column) in &self.noise {
            let ix = x.floor();
            let fx = x - ix;
            let ux = fx * fx * (3.0 - 2.0 * fx);
            let i = (ix as i32 - first).clamp(0, column.len() as i32 - 2) as usize;
            v += a * mix(column[i], column[i + 1], ux);
            x = x * 2.03 + 1.7;
            a *= 0.5;
        }
        v
    }
}

impl<'a> Scene<'a> {
    fn new(f: &'a Frame<'a>, pixel: f32) -> Self {
        let (h, w) = (f.tile_half, f.rail_width);
        // The cell: the resting tab, from just inside the rail's left edge out
        // under the sidebar, spanning its two ends. Stretched between
        // neighbours, it pinches a waist in at its middle, as a cell does
        // dividing; stretched on a long jump, it swells into a round drop;
        // squashed, it bulges.
        // Its right side reaches far under the sidebar, so near the rail only
        // its top, bottom and left edges count.
        let (half_w, r) = ((w + 44.0) * 0.5, f.tile_radius + 2.0);
        let length = f.lower - f.upper;
        let half_h = (h + 5.0 + length * 0.5).max(h);
        let body = [6.0 + half_w, (f.upper + f.lower) * 0.5, half_w, half_h, r];
        let stretched = smoothstep(6.0, STRETCH, length);
        let waist = WAIST * stretched * (1.0 - f.round);
        let lean = f.lean.clamp(-1.0, 1.0);
        // The cell's rim rests 6 points in from the rail's left edge; leaning
        // never swells it further out than a long jump's round drop does.
        let bulge = BULGE * (-length).max(0.0)
            + (SWELL * stretched * f.round + HEAD * lean.abs()).min(SWELL);
        let mut shadows = Vec::new();
        // Only tiles near the liquid shade its light.
        for &t in f.tiles.iter().filter(|&&t| (t - f.y).abs() < REACH + 60.0) {
            // Every other tile casts a soft shadow on the light, from slightly
            // above; those the cell covers do not.
            let away = ((t - body[1]).abs() - (half_h - h - 5.0).max(0.0)).max(0.0) / 22.0;
            let other = 1.0 - (-away * away).exp();
            if other > 1e-4 {
                shadows.push((t, other));
            }
        }
        Self {
            f,
            pixel,
            cx: f.rail_width * 0.5,
            body,
            waist,
            bulge,
            lean,
            shadows,
            breathe: 0.85 + 0.15 * (f.time * 1.3).sin(),
            glint_at: glint_at(f.seed, f.since_select),
            glint_fade: smoothstep(0.0, 0.15, f.since_select)
                * (1.0 - smoothstep(0.3, GLINT_DONE, f.since_select)),
            grain: f.seed * 37.0 + f.since_select * 0.8,
            reach: (body[1] - f.y).abs() + half_h + bulge + 3.0,
        }
    }

    fn fill_line(&self, py: f32, line: &mut Line) {
        let f = self.f;
        let along = (py - f.y).abs();
        let [_, by, _, half_h, _] = self.body;
        let dy = py - by;
        let across = dy / half_h;
        // Leaning, the swelling peaks toward the leading end, the waist slides
        // back toward the trailing one, and the trailing end tapers in.
        let lean = self.lean;
        let peak = LEAN_SHIFT * lean;
        let room = if across > peak {
            1.0 - peak
        } else {
            1.0 + peak
        };
        let u = (across - peak) / room;
        let waist_at = dy + 0.3 * lean * (half_h - f.tile_half - 5.0).max(0.0);
        let plate_offset = self.waist * (-(waist_at / WAIST_SPREAD).powi(2)).exp()
            - self.bulge * (1.0 - u * u).max(0.0)
            + TAPER * lean.abs() * smoothstep(0.0, 1.0, -across * lean.signum());

        line.py = py;
        line.qy = py - f.y;
        line.dy = dy;
        line.plate_offset = plate_offset;
        line.shadows.clear();
        // A shadow further than 32 points away is below a 255th.
        for &(t, other) in &self.shadows {
            if (py - t - 3.0).abs() - f.tile_half < 32.0 {
                line.shadows.push((t, other));
            }
        }
        line.trail_off = (-along / 70.0).exp() * (1.0 - smoothstep(REACH * 0.6, REACH, along));
        // The row's pixels run from x = 0 to just past the rail's width.
        let t = f.time;
        let (mut x0, mut x1) = (t * 0.14, (f.rail_width + 1.0) * 0.05 + t * 0.14);
        let mut y = py * 0.05 - t * 0.1;
        for (first_slot, column) in &mut line.noise {
            let iy = y.floor();
            let fy = y - iy;
            let uy = fy * fy * (3.0 - 2.0 * fy);
            let (first, last) = (x0.floor() as i32, x1.floor() as i32 + 1);
            *first_slot = first;
            column.clear();
            for ix in first..=last {
                column.push(mix(hash(ix as f32, iy), hash(ix as f32, iy + 1.0), uy));
            }
            x0 = x0 * 2.03 + 1.7;
            x1 = x1 * 2.03 + 1.7;
            y = y * 2.03 + 9.2;
        }
    }

    /// Writes device-pixel row `row`.
    fn row(&self, scale: f32, row: usize, out: &mut [u8], line: &mut Line) {
        self.fill_line(row as f32 / scale + 0.5 / scale, line);
        // Rows clear of every shape show only the rim along the rail's edge.
        let start = if line.qy.abs() > self.reach + 16.0 {
            ((self.f.rail_width - 12.0) * scale).floor().max(0.0) as usize
        } else {
            0
        };
        for (col, px) in out
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
            .skip(start)
        {
            let c = self.shade_parts(line, col as f32 / scale + 0.5 / scale).0;
            for (o, v) in px.iter_mut().zip(c) {
                *o = (v * 255.0 + 0.5) as u8;
            }
        }
    }

    /// The point's premultiplied colour, with the light's colour, the rim
    /// line's strength and the distance to it there, which the spill carries on.
    fn shade_parts(&self, l: &Line, px: f32) -> ([f32; 4], [f32; 3], f32, f32) {
        let f = self.f;
        let w = f.rail_width;
        let h = f.tile_half;
        let cx = self.cx;
        let (qx, qy, py) = (px - cx, l.qy, l.py);
        let [bx, _, half_w, half_h, r] = self.body;
        let plate = sd_box(px - bx, l.dy, half_w, half_h, r) + l.plate_offset;
        // Away from the plate and the rail's edge nothing is drawn (exact: every
        // term below is zero there), which keeps CPU rendering cheap.
        if plate > 16.0 && px < w - 12.0 {
            return ([0.0; 4], [0.0; 3], 0.0, 0.0);
        }
        let mut shadow = 1.0f32;
        for &(t, other) in &l.shadows {
            let s = sd_box(px - cx - 1.0, py - t - 3.0, h, h, f.tile_radius);
            shadow = shadow.min(1.0 - 0.7 * other * (-s.max(0.0) / 5.0).exp());
        }
        let d = smin(plate, w - px, 9.0);
        let fill = 1.0 - smoothstep(-0.5, 0.5, d);
        let t = f.time;
        let n = l.fbm(px * 0.05 + t * 0.14);
        let angle = qy.atan2(qx);
        let m = (0.5 + 0.5 * (angle + t * 0.5).sin() + (n - 0.5) * 1.2).clamp(0.0, 1.0);
        let [a, b] = f.colors;
        let c = [mix(a[0], b[0], m), mix(a[1], b[1], m), mix(a[2], b[2], m)];
        let near_plate = smoothstep(16.0, -2.0, plate);
        // The rim keeps glowing along the rail's edge, fading away from the plate.
        let edge = near_plate.max(l.trail_off * smoothstep(w - 12.0, w - 1.0, px));
        let breathe = self.breathe;
        // The plate's inner light fades out before the rail's edge, so the plate
        // meets the sidebar in its exact colour; the rim's thin line stays.
        let blend = 1.0 - smoothstep(w - 20.0, w - 1.0, px);
        let inner = if d < 0.0 {
            blend.max(smoothstep(-2.0, 0.0, d))
        } else {
            1.0
        };
        let wash = fill
            * near_plate
            * (0.12 + 0.3 * n)
            * breathe
            * shadow
            * (-(qx * qx + qy * qy).sqrt() / 52.0).exp()
            * blend;
        let strength = edge * 0.95 * breathe * mix(1.0, shadow, 0.6);
        let rim = (-soft(d, self.pixel) / 1.3).exp() * strength * inner;
        let haze = if d >= 0.0 {
            (-d / 10.0).exp() * near_plate * 0.45 * breathe * shadow
        } else {
            0.0
        };
        let glint = if self.glint_fade > 0.0 && near_plate > 0.0 {
            // The angle from the glint, wrapped to -π..π: a soft, wide patch,
            // broken up by value noise along the rim so it flickers rather than
            // sliding round as one clean highlight.
            let tau = std::f32::consts::TAU;
            let off = (angle - self.glint_at + std::f32::consts::PI).rem_euclid(tau)
                - std::f32::consts::PI;
            let g = py * 0.09 + px * 0.05 + self.grain;
            let (i, t) = (g.floor(), g - g.floor());
            let n = mix(hash(i, 7.0), hash(i + 1.0, 7.0), t * t * (3.0 - 2.0 * t));
            (-off * off * 1.5).exp()
                * (0.35 + 0.65 * smoothstep(0.2, 0.75, n))
                * self.glint_fade
                * near_plate
        } else {
            0.0
        };
        // Inside the plate by the rail's edge, the halo the spill carries on
        // past the edge, so the light wraps round the tab's corners without a
        // seam at the edge.
        let bend = if d < 0.0 {
            let x = soft(d, self.pixel);
            strength
                * 0.55
                * (-x / 6.0).exp()
                * (1.0 - smoothstep(SPILL - 6.0, SPILL, x))
                * (1.0 - blend)
        } else {
            0.0
        };
        // The glint mostly brightens the rim in its own colours, with only a
        // touch of white, so it reads as a flicker of emphasis, not a shine.
        let light = wash + rim + haze + bend + glint * (rim * 0.5 + haze * 0.4);
        let white = glint * rim * 0.3;
        let alpha = (fill + light + white).clamp(0.0, 1.0);
        // The light covers the plate rather than adding to it, so it still shows on
        // light themes' near-white sidebars.
        let cover = 1.0 - light.min(1.0);
        let channel = |i: usize| (f.sidebar[i] * fill * cover + c[i] * light + white).min(alpha);
        ([channel(0), channel(1), channel(2), alpha], c, strength, d)
    }

    /// The spill `x` points past the rail's edge, from the edge's light colour
    /// `c`, the rim line's strength, and `d`, how far the edge is from the line
    /// on this row: the line's own falloff, then a long soft halo that is gone
    /// by [`SPILL`]. Measuring from the line itself lets the halo wrap round
    /// the tab's corners, where the line curves away from the edge.
    fn spill(&self, c: [f32; 3], strength: f32, d: f32, x: f32) -> [f32; 4] {
        let x = soft((x * x + d * d).sqrt(), self.pixel);
        let s = strength
            * (0.45 * (-x / 1.3).exp() + 0.55 * (-x / 6.0).exp())
            * (1.0 - smoothstep(SPILL - 6.0, SPILL, x));
        [c[0] * s, c[1] * s, c[2] * s, s]
    }
}

/// `|x|`, rounded off within a device pixel `pixel` of zero, so a line no
/// thinner than a pixel stays smooth instead of beading where pixel centres
/// happen to land on it.
fn soft(x: f32, pixel: f32) -> f32 {
    (x * x + pixel * pixel).sqrt() - pixel
}

fn sd_box(x: f32, y: f32, half_w: f32, half_h: f32, r: f32) -> f32 {
    let qx = x.abs() - half_w + r;
    let qy = y.abs() - half_h + r;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    mix(b, a, h) - k * h * (1.0 - h)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Seconds after a selection change when the arrival glint has faded out.
pub const GLINT_DONE: f32 = 0.95;

/// Where the arrival glint is, as an angle round the plate's centre, `since`
/// seconds after a selection change: from the selection's `seed`, it starts
/// anywhere round the plate and runs either way at 2.4 to 4.4 radians per
/// second.
fn glint_at(seed: f32, since: f32) -> f32 {
    let dir = if seed < 0.5 { -1.0 } else { 1.0 };
    let speed = 2.4 + 2.0 * (seed * 7.31).fract();
    seed * std::f32::consts::TAU + dir * speed * since
}

/// A lattice point's value in 0..1. The GPU ports hash with `sin`; here an
/// integer hash costs a fraction of that, and the noise looks the same.
fn hash(x: f32, y: f32) -> f32 {
    let mut h =
        (x as i32 as u32).wrapping_mul(0x8da6_b343) ^ (y as i32 as u32).wrapping_mul(0xd816_3841);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

fn hsv([r, g, b]: Rgb) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let h = if delta == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / delta).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / delta + 2.0) / 6.0
    } else {
        ((r - g) / delta + 4.0) / 6.0
    };
    (h, if max == 0.0 { 0.0 } else { delta / max }, max)
}

fn rgb_from_hsv(h: f32, s: f32, v: f32) -> Rgb {
    let k = |n: f32| {
        let k = (n + h * 6.0).rem_euclid(6.0);
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [k(5.0), k(3.0), k(1.0)]
}

/// Balanced half-width of the vertical seam conduit between space and channel, in points.
pub const VEIN_THICK: f32 = 2.2;

/// Outer haze cutoff around any unified navigation glow shape, in points.
pub const NAV_MARGIN: f32 = 26.0;

/// How far a retracting row pill's outline sinks inward as its presence drains,
/// so it keeps shrinking and its haze fades out instead of popping off at full glow.
fn row_vanish(row_pres: f32) -> f32 {
    let gone = 1.0 - row_pres;
    (NAV_MARGIN + 8.0) * gone * gone * gone
}

/// One frame's inputs for the unified navigation glow (Space tile + Seam conduit +
/// active Channel or DM pill). Coordinates are in the shared `[rail + sidebar]`
/// container's points, y down.
#[derive(Debug)]
pub struct NavFrame<'a> {
    pub rail_width: f32,
    pub total_width: f32,
    pub stage_height: f32,
    /// Top of the active row's scroll viewport: the bottom of the sticky space header,
    /// or the top of the direct-message list when it scrolls apart from the channels.
    pub header_height: f32,
    /// Bottom of the active row's scroll viewport (`stage_height` when rows scroll to
    /// the sidebar's bottom), so a row scrolled out of its list never glows over another.
    pub row_bottom: f32,
    /// Top of the scrollable space-rail viewport in stage points (usually 0; negative when the rail extends above the sidebar card).
    pub rail_top: f32,
    /// Bottom of the scrollable space-rail viewport in stage points (top of a pinned rail footer, or `stage_height` when none is shown).
    pub rail_bottom: f32,
    pub tile_half: f32,
    pub tile_radius: f32,
    /// Space tile centres (y in stage coordinates) for soft shadows on the rail side.
    pub tiles: &'a [f32],
    /// Space lobe (rail side): `space_presence` is 1 in a space and drains to 0 in a DM.
    pub space_x: f32,
    pub space_y: f32,
    pub space_upper: f32,
    pub space_lower: f32,
    pub space_round: f32,
    pub space_lean: f32,
    pub space_presence: f32,
    /// Active row pill (Channel or DM): `row_presence` retracts to 0 while switching spaces.
    pub row_x: f32,
    pub row_y: f32,
    pub row_half_w: f32,
    pub row_half_h: f32,
    pub row_radius: f32,
    pub row_upper: f32,
    pub row_lower: f32,
    pub row_round: f32,
    pub row_lean: f32,
    pub row_presence: f32,
    pub since_select: f32,
    pub seed: f32,
    pub time: f32,
    pub colors: [Rgb; 2],
    /// Sidebar background colour (fills the rail lobe so it merges seamlessly with the sidebar).
    pub sidebar: Rgb,
    /// Slightly lifted pill interior fill on the sidebar side.
    pub pill_fill: Rgb,
}

/// The squared distance from `(px, py)` to the segment from `a` to `b`.
/// Distances here are in points, far from overflow, so this skips `hypot`'s
/// scaling (a libm call per segment per pixel).
fn sd_seg_squared(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (pax, pay) = (px - ax, py - ay);
    let (bax, bay) = (bx - ax, by - ay);
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay).max(1e-5)).clamp(0.0, 1.0);
    let (dx, dy) = (pax - bax * h, pay - bay * h);
    dx * dx + dy * dy
}

/// A smooth quadratic Bezier as 4 short segments, for organic curved conduit
/// bends. Its points depend only on the frame, so they are placed once per
/// frame rather than once per pixel.
struct QuadCurve {
    points: [(f32, f32); 5],
    /// The box around `points`, which holds every segment between them.
    min: (f32, f32),
    max: (f32, f32),
}

impl QuadCurve {
    fn new(ax: f32, ay: f32, cx: f32, cy: f32, bx: f32, by: f32) -> Self {
        let mut points = [(ax, ay); 5];
        for (i, point) in points.iter_mut().enumerate().skip(1) {
            let t = i as f32 * 0.25;
            let it = 1.0 - t;
            *point = (
                it * it * ax + 2.0 * it * t * cx + t * t * bx,
                it * it * ay + 2.0 * it * t * cy + t * t * by,
            );
        }
        let (mut min, mut max) = (points[0], points[0]);
        for &(x, y) in &points[1..] {
            min = (min.0.min(x), min.1.min(y));
            max = (max.0.max(x), max.1.max(y));
        }
        Self { points, min, max }
    }

    /// The squared distance from `(px, py)` to the nearest segment, or `nearest`
    /// when the whole curve lies further away than that.
    fn nearer_squared(&self, px: f32, py: f32, nearest: f32) -> f32 {
        // Its box is a lower bound for every segment; the margin keeps rounding
        // from ever skipping a segment that would have been nearer.
        let dx = (self.min.0 - px).max(px - self.max.0).max(0.0);
        let dy = (self.min.1 - py).max(py - self.max.1).max(0.0);
        if dx * dx + dy * dy > nearest * 1.01 + 0.01 {
            return nearest;
        }
        let mut d2 = nearest;
        for pair in self.points.windows(2) {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
            d2 = d2.min(sd_seg_squared(px, py, ax, ay, bx, by));
        }
        d2
    }
}

#[derive(Clone, Copy)]
struct DeformedBody {
    cx: f32,
    by: f32,
    half_w: f32,
    half_h: f32,
    radius: f32,
    waist: f32,
    bulge: f32,
    lean: f32,
    extra_h: f32,
}

impl DeformedBody {
    #[allow(clippy::too_many_arguments)]
    fn new(
        cx: f32,
        half_w: f32,
        half_h: f32,
        upper: f32,
        lower: f32,
        round: f32,
        lean: f32,
        radius: f32,
        waist_amt: f32,
    ) -> Self {
        let len = lower - upper;
        let by = (upper + lower) * 0.5;
        let body_y = (half_h + len * 0.5).max(half_h * 0.85);
        let stretched = smoothstep(5.0, 34.0, len);
        let lean = lean.clamp(-1.0, 1.0);
        let waist = waist_amt * stretched * (1.0 - round);
        let bulge = 0.75 * (-len).max(0.0) + (4.8 * stretched * round + 2.6 * lean.abs()).min(4.8);
        Self {
            cx,
            by,
            half_w,
            half_h: body_y,
            radius,
            waist,
            bulge,
            lean,
            extra_h: (body_y - half_h).max(0.0),
        }
    }

    fn row_offset(&self, py: f32) -> f32 {
        let dy = py - self.by;
        let across = dy / self.half_h.max(1.0);
        let peak = 0.45 * self.lean;
        let room = if across > peak {
            1.0 - peak
        } else {
            1.0 + peak
        };
        let u = (across - peak) / room;
        let waist_at = dy + 0.3 * self.lean * self.extra_h;
        self.waist * (-(waist_at / 14.0).powi(2)).exp() - self.bulge * (1.0 - u * u).max(0.0)
            + 4.5 * self.lean.abs() * smoothstep(0.0, 1.0, -across * self.lean.signum())
    }

    fn sdf(&self, px: f32, py: f32, row_offset: f32) -> f32 {
        sd_box(
            px - self.cx,
            py - self.by,
            self.half_w,
            self.half_h,
            self.radius,
        ) + row_offset
    }
}

struct NavScene<'a> {
    f: &'a NavFrame<'a>,
    pixel: f32,
    is_light: f32,
    rail_top: f32,
    rail_bottom: f32,
    row_bottom: f32,
    has_footer: bool,
    sp_pres: f32,
    sp_vanish: f32,
    sp_body_vis: f32,
    row_pres: f32,
    row_vanish_total: f32,
    row_body_vis: f32,
    off_top: f32,
    off_bot: f32,
    sp_off_frac: f32,
    sp_far: f32,
    sp_off_bot: bool,
    sp_tail_dir: f32,
    sp_room: f32,
    row_off_frac: f32,
    row_far: f32,
    row_off_bot: bool,
    row_tail_dir: f32,
    row_room: f32,
    active_off_frac: f32,
    far_max: f32,
    goo_soft: f32,
    row_below_foot: f32,
    space_body: DeformedBody,
    row_body: DeformedBody,
    pair_vis: f32,
    bridge_vis: f32,
    seam_x: f32,
    x_left: f32,
    x_right: f32,
    y_s: f32,
    y_c: f32,
    y_elbow_s: f32,
    y_elbow_mid_s: f32,
    y_elbow_c: f32,
    y_elbow_mid_c: f32,
    y_vein_a: f32,
    y_vein_b: f32,
    draw_space_bend: bool,
    draw_row_bend: bool,
    draw_vein: bool,
    conduit_thick: f32,
    k_join: f32,
    center_x: f32,
    center_y: f32,
    breathe: f32,
    glint_at: f32,
    glint_fade: f32,
    grain: f32,
    shadows: Vec<(f32, f32)>,
    /// The conduit's bends out of the space tile and into the row pill.
    space_bend: QuadCurve,
    row_bend: QuadCurve,
}

#[derive(Default)]
struct NavLine {
    py: f32,
    sp_off: f32,
    row_off: f32,
    sp_along: f32,
    row_along: f32,
    along_max: f32,
    tail_fade: f32,
    conduit_thick: f32,
    rail_view_mask: f32,
    above_row_foot: f32,
    sidebar_mask_y: f32,
    shadows: Vec<(f32, f32)>,
    noise: [(i32, Vec<f32>); 3],
}

impl NavLine {
    fn fbm(&self, mut x: f32) -> f32 {
        let (mut v, mut a) = (0.0, 0.5);
        for (first, column) in &self.noise {
            let ix = x.floor();
            let fx = x - ix;
            let ux = fx * fx * (3.0 - 2.0 * fx);
            let i = (ix as i32 - first).clamp(0, column.len() as i32 - 2) as usize;
            v += a * mix(column[i], column[i + 1], ux);
            x = x * 2.03 + 1.7;
            a *= 0.5;
        }
        v
    }
}

impl<'a> NavScene<'a> {
    fn new(f: &'a NavFrame<'a>, pixel: f32) -> Self {
        let lum = 0.299 * f.sidebar[0] + 0.587 * f.sidebar[1] + 0.114 * f.sidebar[2];
        let is_light = if lum > 0.55 { 1.0 } else { 0.0 };
        let rail_top = f.rail_top;
        let rail_bottom = if f.rail_bottom > 0.0 {
            f.rail_bottom.min(f.stage_height)
        } else {
            f.stage_height
        };
        let has_footer = rail_bottom < f.stage_height - 1.0;
        let row_bottom = if f.row_bottom > 0.0 {
            f.row_bottom.min(f.stage_height)
        } else {
            f.stage_height
        };
        let sp_pres = f.space_presence.clamp(0.0, 1.0);
        let row_pres = f.row_presence.clamp(0.0, 1.0);

        let y_s = f.space_y;
        let y_c = f.row_y;

        // Off-screen progression relative to each element's actual scroll viewport:
        // space tiles live in [rail_top, rail_bottom]; channel/DM rows live in [header_height, row_bottom].
        let off_top = (rail_top + f.tile_half * 0.25 - y_s).max(0.0);
        let off_bot = (y_s - (rail_bottom - f.tile_half * 0.25)).max(0.0);
        let sp_off = off_top.max(off_bot);
        let sp_off_bot = off_bot > off_top;
        let sp_off_frac = smoothstep(0.0, f.tile_half * 2.0, sp_off);
        let sp_extra = (sp_off - f.tile_half * 1.5).max(0.0);
        let sp_far = sp_extra / (sp_extra + 180.0);
        let sp_body_vis = 1.0 - smoothstep(f.tile_half * 1.35, f.tile_half * 2.45, sp_off);
        let sp_vanish = {
            let gone = 1.0 - sp_body_vis;
            (NAV_MARGIN + 8.0) * gone * gone * gone
        };

        let r_off_top = (f.header_height + 8.0 - y_c).max(0.0);
        let r_off_bot = (y_c - (row_bottom - 8.0)).max(0.0);
        let row_off = r_off_top.max(r_off_bot);
        let row_off_bot = r_off_bot > r_off_top;
        let row_off_frac = smoothstep(0.0, 44.0, row_off);
        let row_extra = (row_off - 36.0).max(0.0);
        let row_far = row_extra / (row_extra + 180.0);
        let row_body_vis = 1.0 - smoothstep(22.0, 52.0, row_off);
        let row_vanish_total = row_vanish(row_pres * row_body_vis);

        let active_off_frac = sp_off_frac.max(row_off_frac);
        let far_max = (sp_far * sp_off_frac).max(row_far * row_off_frac);
        let row_below_foot = if has_footer {
            smoothstep(rail_bottom - 14.0, rail_bottom + 4.0, y_c) * (1.0 - sp_off_frac)
        } else {
            0.0
        };

        let sp_hw = mix(6.0, f.tile_half + 2.5, sp_pres);
        let sp_hh = mix(6.0, f.tile_half + 2.5, sp_pres);
        let sp_rad = mix(5.0, f.tile_radius + 2.0, sp_pres);
        let space_body = DeformedBody::new(
            f.space_x,
            sp_hw,
            sp_hh,
            f.space_upper,
            f.space_lower,
            f.space_round,
            f.space_lean,
            sp_rad,
            9.0 * sp_pres,
        );

        let r_hw = mix(8.0, f.row_half_w, row_pres);
        let r_hh = mix(8.0, f.row_half_h, row_pres);
        let r_rad = mix(5.0, f.row_radius, row_pres);
        let row_body = DeformedBody::new(
            f.row_x,
            r_hw,
            r_hh,
            f.row_upper,
            f.row_lower,
            f.row_round,
            f.row_lean,
            r_rad,
            6.5 * row_pres,
        );

        let pair_vis = sp_pres * row_pres;
        let x_left_raw = f.space_x + sp_hw - 4.0;
        let x_right_raw = f.row_x - r_hw + 5.0;
        let seam_x =
            (f.rail_width - 0.5).clamp(x_left_raw.min(x_right_raw), x_left_raw.max(x_right_raw));
        let v_dist = (y_s - y_c).abs();
        let dir = if y_c >= y_s { 1.0 } else { -1.0 };

        // Progressive thickness taper from aligned liquid merge down to a crisp seam fiber
        // over ~200pt so adjacent levels thin gradually instead of jumping between levels 2 and 3.
        let goo_u = ((v_dist - 4.0) / 200.0).clamp(0.0, 1.0);
        let goo = 1.0 - goo_u;
        let goo_soft = goo * goo;
        let far_tight = smoothstep(60.0, 230.0, v_dist);
        let bridge_vis = smoothstep(0.15, 0.62, pair_vis);

        let base_turn = (v_dist * 0.45).min(mix(14.0, 5.5, far_tight));
        let turn = mix(
            base_turn,
            (v_dist * 0.45).clamp(10.0, 15.0),
            active_off_frac,
        );
        let y_mid_s = y_s + dir * turn;
        let y_mid_c = y_c - dir * turn;

        // Space end: strictly bounded inside [rail_top + 2, rail_bottom - 2] so an off-screen
        // space never leaks past the pinned rail footer; tapers smoothly into the viewport edge.
        let sp_edge_y = if sp_off_bot {
            rail_bottom - 2.0
        } else {
            rail_top + 2.0
        };
        let sp_tail_dir = if sp_off_bot { 1.0 } else { -1.0 };
        let sp_avail = ((sp_edge_y - y_mid_c) * sp_tail_dir).max(0.0);
        let y_clamped_mid_s = if sp_off_bot {
            y_mid_s.min(sp_edge_y)
        } else {
            y_mid_s.max(sp_edge_y)
        };
        let y_vein_a = if sp_off_frac > 0.001 {
            mix(
                y_clamped_mid_s,
                y_mid_c + sp_tail_dir * sp_avail,
                sp_off_frac,
            )
        } else {
            y_mid_s
        };
        let sp_room = if sp_off_frac > 0.001 {
            mix(1.0, smoothstep(4.0, 28.0, sp_avail), sp_off_frac)
        } else {
            1.0
        };

        // Channel end: strictly bounded inside [header_height + 2, row_bottom - 2].
        let row_edge_y = if row_off_bot {
            row_bottom - 2.0
        } else {
            f.header_height + 2.0
        };
        let row_tail_dir = if row_off_bot { 1.0 } else { -1.0 };
        let row_avail = ((row_edge_y - y_mid_s) * row_tail_dir).max(0.0);
        let y_clamped_mid_c = if row_off_bot {
            y_mid_c.min(row_edge_y)
        } else {
            y_mid_c.max(row_edge_y)
        };
        let y_vein_b = if row_off_frac > 0.001 {
            mix(
                y_clamped_mid_c,
                y_mid_s + row_tail_dir * row_avail,
                row_off_frac,
            )
        } else {
            y_mid_c
        };
        let row_room = if row_off_frac > 0.001 {
            mix(1.0, smoothstep(4.0, 28.0, row_avail), row_off_frac)
        } else {
            1.0
        };

        let elbow_tuck = smoothstep(0.05, 0.65, sp_off_frac);
        let x_left = mix(x_left_raw, seam_x, elbow_tuck);
        let y_elbow_s = if sp_off_bot {
            y_s.min(rail_bottom - 3.0)
        } else {
            y_s.max(rail_top + 3.0)
        };
        let y_elbow_mid_s = if sp_off_bot {
            y_mid_s.min(rail_bottom - 3.0)
        } else {
            y_mid_s.max(rail_top + 3.0)
        };

        let row_elbow_tuck = smoothstep(0.05, 0.65, row_off_frac);
        let x_right = mix(x_right_raw, seam_x, row_elbow_tuck);
        let y_elbow_c = if row_off_bot {
            y_c.min(row_bottom - 3.0)
        } else {
            y_c.max(f.header_height + 3.0)
        };
        let y_elbow_mid_c = if row_off_bot {
            y_mid_c.min(row_bottom - 3.0)
        } else {
            y_mid_c.max(f.header_height + 3.0)
        };

        let draw_space_bend = sp_body_vis > 0.01 && elbow_tuck < 0.99 && row_room > 0.01;
        let draw_row_bend = row_body_vis > 0.01 && row_elbow_tuck < 0.99 && sp_room > 0.01;
        let draw_vein = (v_dist > turn * 1.98 || active_off_frac > 0.01)
            && sp_room > 0.01
            && row_room > 0.01
            && (y_vein_a - y_vein_b).abs() > 0.5;

        let conduit_thick = mix(VEIN_THICK, 9.2, goo_soft) * bridge_vis * sp_room * row_room;
        let k_join =
            mix(mix(7.5, 4.2, far_tight), 12.5, goo_soft) * pair_vis * sp_room * row_room + 0.01;

        let blend_center = pair_vis * 0.5;
        let center_x = mix(f.row_x, (f.space_x + f.row_x) * 0.5, blend_center);
        let center_y = mix(f.row_y, (f.space_y + f.row_y) * 0.5, blend_center);

        let mut shadows = Vec::new();
        if sp_pres > 0.05 {
            for &t in f.tiles.iter().filter(|&&t| (t - f.space_y).abs() < 120.0) {
                let away = ((t - space_body.by).abs() - space_body.extra_h).max(0.0) / 22.0;
                let other = 1.0 - (-away * away).exp();
                if other > 1e-4 {
                    shadows.push((t, other * sp_pres));
                }
            }
        }

        Self {
            f,
            pixel,
            is_light,
            rail_top,
            rail_bottom,
            row_bottom,
            has_footer,
            sp_pres,
            sp_vanish,
            sp_body_vis,
            row_pres,
            row_vanish_total,
            row_body_vis,
            off_top,
            off_bot,
            sp_off_frac,
            sp_far,
            sp_off_bot,
            sp_tail_dir,
            sp_room,
            row_off_frac,
            row_far,
            row_off_bot,
            row_tail_dir,
            row_room,
            active_off_frac,
            far_max,
            goo_soft,
            row_below_foot,
            space_body,
            row_body,
            pair_vis,
            bridge_vis,
            seam_x,
            x_left,
            x_right,
            y_s,
            y_c,
            y_elbow_s,
            y_elbow_mid_s,
            y_elbow_c,
            y_elbow_mid_c,
            y_vein_a,
            y_vein_b,
            draw_space_bend,
            draw_row_bend,
            draw_vein,
            conduit_thick,
            k_join,
            center_x,
            center_y,
            breathe: 0.86 + 0.14 * (f.time * 1.3).sin(),
            glint_at: glint_at(f.seed, f.since_select),
            glint_fade: smoothstep(0.0, 0.13, f.since_select)
                * (1.0 - smoothstep(0.3, GLINT_DONE, f.since_select)),
            grain: f.seed * 37.0 + f.since_select * 0.8,
            shadows,
            space_bend: QuadCurve::new(x_left, y_elbow_s, seam_x, y_elbow_s, seam_x, y_elbow_mid_s),
            row_bend: QuadCurve::new(seam_x, y_elbow_mid_c, seam_x, y_elbow_c, x_right, y_elbow_c),
        }
    }

    fn has_bridge(&self) -> bool {
        self.bridge_vis > 0.005 && (self.sp_body_vis > 0.005 || self.row_body_vis > 0.005)
    }

    fn bridge_y_bounds(&self) -> Option<(f32, f32)> {
        let mut y0 = f32::INFINITY;
        let mut y1 = f32::NEG_INFINITY;
        if self.draw_vein {
            y0 = y0.min(self.y_vein_a.min(self.y_vein_b));
            y1 = y1.max(self.y_vein_a.max(self.y_vein_b));
        }
        if self.draw_space_bend {
            y0 = y0.min(self.y_elbow_s.min(self.y_elbow_mid_s));
            y1 = y1.max(self.y_elbow_s.max(self.y_elbow_mid_s));
        }
        if self.draw_row_bend {
            y0 = y0.min(self.y_elbow_c.min(self.y_elbow_mid_c));
            y1 = y1.max(self.y_elbow_c.max(self.y_elbow_mid_c));
        }
        (y0 <= y1).then_some((y0, y1))
    }

    /// Tight active `[x0, x1]` span on scanline `py` intersected with `[clip_x0, clip_x1]`.
    fn row_x_span(&self, py: f32, clip_x0: f32, clip_x1: f32) -> Option<(f32, f32)> {
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        let mut include = |a: f32, b: f32| {
            lo = lo.min(a);
            hi = hi.max(b);
        };
        if self.sp_pres > 0.005 && self.sp_body_vis > 0.005 {
            let reach_y = self.space_body.half_h + self.space_body.bulge + NAV_MARGIN;
            if (py - self.space_body.by).abs() <= reach_y {
                let reach_x = self.space_body.half_w + self.space_body.bulge + NAV_MARGIN;
                include(self.space_body.cx - reach_x, self.space_body.cx + reach_x);
            }
        }
        if self.row_pres > 0.005
            && self.row_body_vis > 0.005
            && py >= self.f.header_height - 4.0
            && py <= self.row_bottom + 4.0
        {
            let reach_y = self.row_body.half_h + self.row_body.bulge + NAV_MARGIN;
            if (py - self.row_body.by).abs() <= reach_y {
                let reach_x = self.row_body.half_w + self.row_body.bulge + NAV_MARGIN;
                include(self.row_body.cx - reach_x, self.row_body.cx + reach_x);
            }
        }
        if self.has_bridge()
            && let Some((by0, by1)) = self.bridge_y_bounds()
        {
            let pad = self.conduit_thick + NAV_MARGIN;
            if py >= by0 - pad && py <= by1 + pad {
                let bx0 = self.x_left.min(self.seam_x) - pad;
                let bx1 = self.x_right.max(self.seam_x) + pad;
                let near_s = self.draw_space_bend
                    && py >= self.y_elbow_s.min(self.y_elbow_mid_s) - pad
                    && py <= self.y_elbow_s.max(self.y_elbow_mid_s) + pad;
                let near_c = self.draw_row_bend
                    && py >= self.y_elbow_c.min(self.y_elbow_mid_c) - pad
                    && py <= self.y_elbow_c.max(self.y_elbow_mid_c) + pad;
                if near_s || near_c {
                    include(bx0, bx1);
                } else {
                    include(self.seam_x - pad, self.seam_x + pad);
                }
            }
        }
        let lo = lo.max(clip_x0);
        let hi = hi.min(clip_x1);
        (lo < hi).then_some((lo, hi))
    }

    fn fill_line(&self, py: f32, x_min: f32, x_max: f32, line: &mut NavLine) {
        line.py = py;
        line.sp_off = if self.sp_pres > 0.005 {
            self.space_body.row_offset(py)
        } else {
            0.0
        };
        line.row_off = if self.row_pres > 0.005 {
            self.row_body.row_offset(py)
        } else {
            0.0
        };
        line.sidebar_mask_y =
            smoothstep(self.f.header_height - 1.0, self.f.header_height + 4.0, py)
                * (1.0 - smoothstep(self.row_bottom - 4.0, self.row_bottom + 1.0, py));

        // Directional comet taper along the vein when either end is scrolled off-screen.
        line.sp_along = if self.sp_off_frac > 0.001 && self.row_body_vis > 0.01 {
            let span = (self.y_vein_a - self.y_c).abs().max(1.0);
            ((py - self.y_c) * self.sp_tail_dir / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        line.row_along = if self.row_off_frac > 0.001 && self.sp_body_vis > 0.01 {
            let span = (self.y_vein_b - self.y_s).abs().max(1.0);
            ((py - self.y_s) * self.row_tail_dir / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        line.along_max = (line.sp_along * self.sp_off_frac).max(line.row_along * self.row_off_frac);

        let sp_w_start = mix(0.50, 0.12, self.sp_far);
        let sp_w = mix(
            1.0,
            mix(0.92, 0.58, self.sp_far)
                * (1.0 - smoothstep(sp_w_start, 1.0, line.sp_along))
                    .max(0.0)
                    .powf(mix(0.85, 1.45, self.sp_far)),
            self.sp_off_frac,
        );
        let row_w_start = mix(0.50, 0.12, self.row_far);
        let row_w = mix(
            1.0,
            mix(0.92, 0.58, self.row_far)
                * (1.0 - smoothstep(row_w_start, 1.0, line.row_along))
                    .max(0.0)
                    .powf(mix(0.85, 1.45, self.row_far)),
            self.row_off_frac,
        );
        line.conduit_thick = self.conduit_thick * sp_w * row_w;

        let sp_fade = if self.sp_off_frac > 0.001 {
            let fade_start = mix(0.62, 0.10, self.sp_far);
            let t_curve = 1.0 - smoothstep(fade_start, 1.0, line.sp_along);
            let feather_span = mix(18.0, 52.0, self.sp_far);
            let edge_feather = if self.sp_off_bot {
                1.0 - smoothstep(self.rail_bottom - feather_span, self.rail_bottom - 1.0, py)
            } else {
                smoothstep(self.rail_top + 1.0, self.rail_top + feather_span, py)
            };
            let dist_gain = mix(
                1.0,
                mix(1.0, 0.58, self.sp_far),
                smoothstep(0.0, 0.35, line.sp_along),
            );
            mix(
                1.0,
                t_curve.max(0.0).powf(mix(0.82, 1.65, self.sp_far)) * dist_gain,
                self.sp_off_frac,
            ) * edge_feather
                * self.sp_room
        } else {
            1.0
        };
        let row_fade = if self.row_off_frac > 0.001 {
            let fade_start = mix(0.62, 0.10, self.row_far);
            let t_curve = 1.0 - smoothstep(fade_start, 1.0, line.row_along);
            let feather_span = mix(18.0, 52.0, self.row_far);
            let edge_feather = if self.row_off_bot {
                1.0 - smoothstep(self.row_bottom - feather_span, self.row_bottom - 1.0, py)
            } else {
                smoothstep(
                    self.f.header_height + 1.0,
                    self.f.header_height + feather_span,
                    py,
                )
            };
            let dist_gain = mix(
                1.0,
                mix(1.0, 0.58, self.row_far),
                smoothstep(0.0, 0.35, line.row_along),
            );
            mix(
                1.0,
                t_curve.max(0.0).powf(mix(0.82, 1.65, self.row_far)) * dist_gain,
                self.row_off_frac,
            ) * edge_feather
                * self.row_room
        } else {
            1.0
        };
        line.tail_fade = sp_fade * row_fade;

        let rail_bot_mask = if self.has_footer {
            1.0 - smoothstep(
                self.rail_bottom - mix(8.0, 16.0, self.sp_off_frac),
                self.rail_bottom,
                py,
            )
        } else {
            mix(
                1.0,
                1.0 - smoothstep(self.f.stage_height - 14.0, self.f.stage_height, py),
                smoothstep(0.0, 12.0, self.off_bot),
            )
        };
        let rail_top_mask = mix(
            1.0,
            smoothstep(self.rail_top, self.rail_top + 14.0, py),
            smoothstep(0.0, 12.0, self.off_top),
        );
        line.rail_view_mask = rail_top_mask * rail_bot_mask;

        line.above_row_foot = if self.has_footer && self.row_below_foot > 0.0 {
            1.0 - smoothstep(self.y_c - 2.0, self.y_c + 12.0, py)
        } else {
            0.0
        };

        line.shadows.clear();
        for &(t, other) in &self.shadows {
            if (py - t - 3.0).abs() - self.f.tile_half < 32.0 {
                line.shadows.push((t, other));
            }
        }

        // Precompute 3-octave value noise ONLY across [x_min, x_max] on this scanline.
        let t = self.f.time;
        let mut x0 = x_min * 0.042 + t * 0.14;
        let mut x1 = x_max * 0.042 + t * 0.14;
        let mut y = py * 0.042 - t * 0.1;
        for (first_slot, column) in &mut line.noise {
            let iy = y.floor();
            let fy = y - iy;
            let uy = fy * fy * (3.0 - 2.0 * fy);
            let (first, last) = (x0.floor() as i32, x1.floor() as i32 + 1);
            *first_slot = first;
            column.clear();
            for ix in first..=last {
                column.push(mix(hash(ix as f32, iy), hash(ix as f32, iy + 1.0), uy));
            }
            x0 = x0 * 2.03 + 1.7;
            x1 = x1 * 2.03 + 1.7;
            y = y * 2.03 + 9.2;
        }
    }

    fn shade_px(&self, l: &NavLine, px: f32) -> [f32; 4] {
        let f = self.f;
        let py = l.py;

        let d_row = if self.row_pres > 0.005 {
            self.row_body.sdf(px, py, l.row_off) + self.row_vanish_total
        } else {
            1e5
        };

        let mut d_space = 1e5f32;
        let mut d = d_row;
        let mut d_path = 1e5f32;
        let mut has_bridge_here = false;
        if self.sp_pres > 0.005 {
            d_space = self.space_body.sdf(px, py, l.sp_off) + self.sp_vanish;
            d = d_space;
            if self.pair_vis > 0.005 {
                if self.has_bridge() {
                    has_bridge_here = true;
                    // The nearest of the vein and both bends, by squared distance:
                    // the vein first, as it is one segment and often nearest, so a
                    // bend lying wholly further away is skipped.
                    let mut d2 = 1e10f32;
                    if self.draw_vein {
                        d2 = d2.min(sd_seg_squared(
                            px,
                            py,
                            self.seam_x,
                            self.y_vein_a,
                            self.seam_x,
                            self.y_vein_b,
                        ));
                    }
                    if self.draw_row_bend {
                        d2 = self.row_bend.nearer_squared(px, py, d2);
                    }
                    if self.draw_space_bend {
                        d2 = self.space_bend.nearer_squared(px, py, d2);
                    }
                    d_path = d2.sqrt();
                    let d_bridge = d_path - l.conduit_thick;
                    let d_with_space = if self.sp_body_vis > 0.005 {
                        smin(d_space, d_bridge, self.k_join)
                    } else {
                        d_bridge
                    };
                    d = smin(d_row, d_with_space, self.k_join);
                } else {
                    d = smin(d_row, d_space, 6.0 * self.pair_vis + 0.01);
                }
            } else if self.row_pres > 0.005 {
                d = d_row.min(d_space);
            }
        }

        if d > NAV_MARGIN {
            return [0.0; 4];
        }

        let fill = 1.0 - smoothstep(-0.5, 0.5, d);
        let t = f.time;
        let n = l.fbm(px * 0.042 + t * 0.14);

        // Unified centerline core: solid luminous filament everywhere along the thin bridge.
        let near_row = 1.0 - smoothstep(0.5, 10.0, d_row);
        let near_space = 1.0 - smoothstep(0.5, 10.0, d_space);
        let outside_bodies =
            1.0 - (near_row * self.row_body_vis).max(near_space * self.sp_body_vis);
        let on_path = 1.0 - smoothstep(2.5, 11.0, d_path);
        let vein_core = if has_bridge_here {
            on_path * outside_bodies * (1.0 - self.goo_soft)
        } else {
            0.0
        };

        let mut bridge_mask = 1.0f32;
        if has_bridge_here && self.active_off_frac > 0.001 && l.tail_fade < 0.999 {
            let on_bridge = 1.0 - smoothstep(4.0, 24.0, d_path);
            let near_row_body = 1.0 - smoothstep(3.0, 16.0, d_row);
            let near_space_body = 1.0 - smoothstep(3.0, 16.0, d_space);
            let protect_bodies = (near_row_body * self.row_body_vis * (1.0 - self.row_off_frac))
                .max(
                    near_space_body
                        * self.sp_body_vis
                        * l.rail_view_mask
                        * (1.0 - self.sp_off_frac),
                );
            bridge_mask = mix(1.0, l.tail_fade, on_bridge * (1.0 - protect_bodies));
        }

        let (qx, qy) = (px - self.center_x, py - self.center_y);
        let angle = (qy * 0.9).atan2(qx * 0.55);
        let m = (0.5 + 0.5 * (angle + t * 0.52).sin() + (n - 0.5) * 0.58).clamp(0.0, 1.0);
        let [a, b] = f.colors;
        let c = [mix(a[0], b[0], m), mix(a[1], b[1], m), mix(a[2], b[2], m)];

        // Boost light-theme ("Day") rim contrast: deeper saturated chroma pops sharply on white.
        let rim_color = if self.is_light > 0.5 {
            let lum = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
            [
                ((c[0] - lum) * 1.25 + lum * 0.58).clamp(0.0, 1.0),
                ((c[1] - lum) * 1.25 + lum * 0.58).clamp(0.0, 1.0),
                ((c[2] - lum) * 1.25 + lum * 0.58).clamp(0.0, 1.0),
            ]
        } else {
            c
        };

        let mut shadow = 1.0f32;
        if px < f.rail_width + 12.0 && !l.shadows.is_empty() {
            let rcx = f.rail_width * 0.5;
            for &(ty, other) in &l.shadows {
                let s = sd_box(
                    px - rcx - 1.0,
                    py - ty - 3.0,
                    f.tile_half,
                    f.tile_half,
                    f.tile_radius,
                );
                shadow = shadow.min(1.0 - 0.55 * other * (-s.max(0.0) / 5.0).exp());
            }
        }

        let in_rail = 1.0 - smoothstep(f.rail_width - 6.0, f.rail_width + 8.0, px);
        let base_t = smoothstep(f.rail_width - 4.0, f.rail_width + 10.0, px);
        let base_fill = [
            mix(f.sidebar[0], f.pill_fill[0], base_t),
            mix(f.sidebar[1], f.pill_fill[1], base_t),
            mix(f.sidebar[2], f.pill_fill[2], base_t),
        ];

        let left_glow = (-(px - (f.row_x - f.row_half_w)).max(0.0) / 100.0).exp();
        let wash =
            fill * mix(
                0.122 + 0.045 * n + 0.10 * left_glow,
                0.215 + 0.11 * n,
                in_rail,
            ) * self.breathe
                * mix(1.0, 0.85, self.is_light)
                * shadow;

        // Interior fast path: deep inside the wide pill, rim & haze are negligible.
        let (rim, haze) = if d < -8.5 {
            (0.0, 0.0)
        } else {
            let d_rim = mix(d, d.max(0.0), vein_core * 0.92);
            let rim = (-soft(d_rim, self.pixel) / mix(1.2, 1.35, self.is_light)).exp()
                * mix(0.94, 1.0, self.is_light)
                * self.breathe
                * mix(1.0, shadow, 0.5);
            let haze = if d >= 0.0 {
                let n_soft = smoothstep(0.18, 0.82, n);
                let haze_taper = mix(
                    1.0,
                    1.0 - mix(0.58, 0.80, self.far_max)
                        * smoothstep(mix(0.10, 0.0, self.far_max), 0.9, l.along_max),
                    on_path * outside_bodies,
                );
                let haze_reach = mix(15.5, 22.0, n_soft) * haze_taper;
                let haze_window = 1.0 - smoothstep(haze_reach * 0.22, haze_reach, d);
                let haze_edge = smoothstep(0.0, 8.0, px)
                    * (1.0 - smoothstep(f.total_width - 8.0, f.total_width, px));
                (-d / (mix(6.5, 8.5, n_soft) * haze_taper)).exp()
                    * haze_window
                    * haze_window
                    * mix(0.65, 1.0, n_soft)
                    * mix(0.36, 0.30, self.is_light)
                    * self.breathe
                    * shadow
                    * haze_edge
            } else {
                0.0
            };
            (rim, haze)
        };

        let glint = if self.glint_fade > 0.0 && (rim > 0.01 || haze > 0.01) {
            let tau = std::f32::consts::TAU;
            let off = (angle - self.glint_at + std::f32::consts::PI).rem_euclid(tau)
                - std::f32::consts::PI;
            let g = py * 0.08 + px * 0.04 + self.grain;
            let (i, gt) = (g.floor(), g - g.floor());
            let gn = mix(hash(i, 7.0), hash(i + 1.0, 7.0), gt * gt * (3.0 - 2.0 * gt));
            (-off * off * 1.6).exp() * (0.35 + 0.65 * smoothstep(0.2, 0.75, gn)) * self.glint_fade
        } else {
            0.0
        };

        let light = wash + rim + haze + glint * (rim * 0.55 + haze * 0.4);
        let white = glint * rim * mix(0.36, 0.16, self.is_light);
        let alpha = (fill * mix(0.95, 1.0, in_rail) + light + white).clamp(0.0, 1.0);
        let cover = 1.0 - light.min(1.0);
        let rail_mask = if l.rail_view_mask < 0.999 {
            let on_sidebar = smoothstep(f.rail_width - 2.0, f.rail_width + 2.0, px);
            let keep_row = if self.row_pres > 0.005 {
                (1.0 - smoothstep(4.0, NAV_MARGIN, d_row)) * on_sidebar
            } else {
                0.0
            };
            let on_seam = 1.0 - smoothstep(4.0, 15.0, (px - self.seam_x).abs());
            let keep_down_conduit = if has_bridge_here {
                on_seam * self.row_below_foot * l.above_row_foot * on_sidebar * self.pair_vis
            } else {
                0.0
            };
            mix(l.rail_view_mask, 1.0, keep_row.max(keep_down_conduit))
        } else {
            1.0
        };
        // Rows stay inside their own list: nothing glows over the header or a neighbouring list.
        // Beside the rail, a space keeps its seam to the row; a DM, with no seam, clips there too.
        let sidebar_mask = if py < f.header_height + 4.0 || py > self.row_bottom - 4.0 {
            let d_seam = d_space.min(d_path);
            let row_dominates = 1.0 - smoothstep(d_seam - 6.0, d_seam + 6.0, d_row);
            let in_sidebar = smoothstep(f.rail_width + 2.5, f.rail_width + 7.0, px);
            mix(
                1.0,
                l.sidebar_mask_y,
                mix(1.0, in_sidebar, self.sp_pres) * row_dominates,
            )
        } else {
            1.0
        };
        let mask = sidebar_mask * bridge_mask * rail_mask;
        if mask < 0.002 {
            return [0.0; 4];
        }
        [
            (base_fill[0] * fill * cover + rim_color[0] * light + white).min(alpha) * mask,
            (base_fill[1] * fill * cover + rim_color[1] * light + white).min(alpha) * mask,
            (base_fill[2] * fill * cover + rim_color[2] * light + white).min(alpha) * mask,
            alpha * mask,
        ]
    }
}

/// The tight vertical band `(top, bottom)` in points that `render_nav_slice` needs to
/// cover for horizontal slice `x_start..x_end`, or `None` when nothing falls inside it.
pub fn nav_band(frame: &NavFrame, x_start: f32, x_end: f32) -> Option<(f32, f32)> {
    let scene = NavScene::new(frame, 1.0);
    let mut top = f32::INFINITY;
    let mut bottom = f32::NEG_INFINITY;
    let mut include = |y0: f32, y1: f32, x0: f32, x1: f32| {
        if x1 > x_start && x0 < x_end {
            top = top.min(y0);
            bottom = bottom.max(y1);
        }
    };
    if scene.sp_pres > 0.005 && scene.sp_body_vis > 0.005 {
        let ry = scene.space_body.half_h + scene.space_body.bulge + NAV_MARGIN;
        let rx = scene.space_body.half_w + scene.space_body.bulge + NAV_MARGIN;
        let y0 = scene.space_body.by - ry;
        let y1 = if scene.has_footer {
            (scene.space_body.by + ry).min(scene.rail_bottom)
        } else {
            scene.space_body.by + ry
        };
        if y0 < y1 {
            include(y0, y1, scene.space_body.cx - rx, scene.space_body.cx + rx);
        }
    }
    if scene.row_pres > 0.005 && scene.row_body_vis > 0.005 {
        let ry = scene.row_body.half_h + scene.row_body.bulge + NAV_MARGIN;
        let rx = scene.row_body.half_w + scene.row_body.bulge + NAV_MARGIN;
        include(
            (scene.row_body.by - ry).max(frame.header_height - 4.0),
            (scene.row_body.by + ry).min(scene.row_bottom + 4.0),
            scene.row_body.cx - rx,
            scene.row_body.cx + rx,
        );
    }
    if scene.has_bridge()
        && let Some((by0, by1)) = scene.bridge_y_bounds()
    {
        let pad = scene.conduit_thick + NAV_MARGIN;
        include(
            by0 - pad,
            by1 + pad,
            scene.x_left.min(scene.seam_x) - pad,
            scene.x_right.max(scene.seam_x) + pad,
        );
    }
    let min_y = if x_start < frame.rail_width {
        scene.rail_top.min(0.0)
    } else {
        0.0
    };
    let max_y = frame.stage_height;
    let top = top.max(min_y);
    let bottom = bottom.min(max_y);
    (bottom > top).then_some((top, bottom))
}

/// One point's premultiplied colour in the unified navigation glow.
pub fn shade_nav(frame: &NavFrame, px: f32, py: f32, pixel: f32) -> [f32; 4] {
    let scene = NavScene::new(frame, pixel);
    let mut line = NavLine::default();
    scene.fill_line(py, px - 1.0, px + 1.0, &mut line);
    scene.shade_px(&line, px)
}

/// Rasterises a horizontal + vertical slice (`x_start..x_start + width`,
/// `y_start..y_start + rows`, in device pixels at `scale` per point) of the
/// unified navigation glow into `out` as premultiplied RGBA8 (or BGRA8 when
/// `bgra` is true), reusing `out`'s allocation across frames. Per-scanline
/// X-span culling skips empty background pixels so CPU rendering stays well
/// within 120 Hz.
#[allow(clippy::too_many_arguments)]
pub fn render_nav_slice_into(
    frame: &NavFrame,
    scale: f32,
    x_start: usize,
    width: usize,
    y_start: usize,
    rows: usize,
    bgra: bool,
    out: &mut Vec<u8>,
) {
    let len = width * rows * 4;
    out.clear();
    out.resize(len, 0);
    if width == 0 || rows == 0 {
        return;
    }
    let scene = NavScene::new(frame, 1.0 / scale);
    let clip_x0 = x_start as f32 / scale;
    let clip_x1 = (x_start + width) as f32 / scale;
    let paint = |scratch: &mut NavLine, first: usize, band: &mut [u8]| {
        for (i, line) in band.chunks_exact_mut(width * 4).enumerate() {
            let py = (y_start + first + i) as f32 / scale + 0.5 / scale;
            let Some((x0, x1)) = scene.row_x_span(py, clip_x0, clip_x1) else {
                continue;
            };
            let c0 = ((x0 * scale).floor() as isize - x_start as isize).clamp(0, width as isize)
                as usize;
            let c1 =
                ((x1 * scale).ceil() as isize - x_start as isize).clamp(0, width as isize) as usize;
            if c0 >= c1 {
                continue;
            }
            scene.fill_line(py, x0, x1, scratch);
            let cols = &mut line.as_chunks_mut::<4>().0[c0..c1];
            for (offset, px) in cols.iter_mut().enumerate() {
                let gx = (x_start + c0 + offset) as f32 / scale + 0.5 / scale;
                let c = scene.shade_px(scratch, gx);
                let r = (c[0] * 255.0 + 0.5) as u8;
                let g = (c[1] * 255.0 + 0.5) as u8;
                let b = (c[2] * 255.0 + 0.5) as u8;
                let a = (c[3] * 255.0 + 0.5) as u8;
                *px = if bgra { [b, g, r, a] } else { [r, g, b, a] };
            }
        }
    };
    const BAND: usize = 8;
    match glow_pool() {
        Some(pool) if rows > BAND => pool.install(|| {
            out.par_chunks_mut(BAND * width * 4)
                .enumerate()
                .for_each_init(NavLine::default, |scratch, (i, band)| {
                    paint(scratch, i * BAND, band);
                });
        }),
        _ => {
            let mut scratch = NavLine::default();
            paint(&mut scratch, 0, out);
        }
    }
}

/// Rasterises a horizontal + vertical slice (`x_start..x_start + width`,
/// `y_start..y_start + rows`, in device pixels at `scale` per point) of the
/// unified navigation glow as premultiplied RGBA8. Per-scanline X-span culling
/// skips empty background pixels so CPU rendering stays well within 120 Hz.
pub fn render_nav_slice(
    frame: &NavFrame,
    scale: f32,
    x_start: usize,
    width: usize,
    y_start: usize,
    rows: usize,
) -> Vec<u8> {
    let mut out = Vec::new();
    render_nav_slice_into(frame, scale, x_start, width, y_start, rows, false, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDEBAR: Rgb = [13.0 / 255.0, 14.0 / 255.0, 17.0 / 255.0];

    fn frame(tiles: &[f32], y: f32, velocity: f32) -> Frame<'_> {
        Frame {
            rail_width: 60.0,
            tile_half: 20.0,
            tile_radius: 13.0,
            tiles,
            y,
            velocity,
            upper: y,
            lower: y,
            round: 0.0,
            lean: 0.0,
            since_select: 5.0,
            seed: 0.0,
            time: 1.0,
            colors: [[0.2, 0.3, 1.0], [1.0, 0.2, 0.3]],
            sidebar: SIDEBAR,
        }
    }

    #[test]
    fn the_plate_fills_around_the_selected_tile_and_nowhere_else() {
        let tiles = [34.0, 84.0, 134.0, 184.0];
        let f = frame(&tiles, 134.0, 0.0);
        // Beside the tile, between it and the sidebar: opaque sidebar colour.
        let beside = shade(&f, &tiles, 55.0, 134.0, 0.5);
        assert_eq!(beside[3], 1.0);
        // Two tiles up, in the rail's middle: nothing drawn.
        assert!(shade(&f, &tiles, 30.0, 34.0, 0.5)[3] < 0.01);
        // The rim just left of the tile glows in the icon's colours.
        let rim = shade(&f, &tiles, 6.0, 134.0, 0.5);
        assert!(rim[3] > 0.3 && rim[2] > rim[1], "{rim:?}");
    }

    #[test]
    fn only_the_rail_edge_line_spills_into_the_sidebar() {
        let tiles = [34.0, 84.0, 134.0, 184.0];
        let f = frame(&tiles, 134.0, 0.0);
        let edge = shade(&f, &tiles, 59.9, 104.0, 0.5);
        // Above the tab the edge's line glows a few points into the sidebar,
        // dimmer than the line, in its colour, and is gone by SPILL.
        let near = shade(&f, &tiles, 63.0, 104.0, 0.5);
        assert!(near[3] > 0.1 && near[3] < edge[3], "{near:?} {edge:?}");
        assert!(near[2] > near[1], "{near:?}");
        assert!(shade(&f, &tiles, 60.0 + SPILL, 104.0, 0.5)[3] < 0.5 / 255.0);
        // Beside the tab, where the plate melts into the sidebar, nothing spills.
        assert!(shade(&f, &tiles, 63.0, 134.0, 0.5)[3] < 0.02);
        // Round the tab's corners the glow wraps on, either side of the edge
        // alike, rather than stopping where the line curves off it.
        let (inside, past) = (
            shade(&f, &tiles, 59.5, 113.0, 0.5),
            shade(&f, &tiles, 60.5, 113.0, 0.5),
        );
        assert!(past[3] > 0.1, "{past:?}");
        assert!((inside[0] - past[0]).abs() < 0.05, "{inside:?} {past:?}");
        // The spill render matches the shader.
        let px = render_spill(&f, 2.0, 208, 1);
        let at = (6.0f32 * 2.0) as usize * 4;
        let want = shade(&f, &tiles, 66.25, 104.25, 0.5);
        assert!(
            (px[at + 3] as f32 / 255.0 - want[3]).abs() < 2.0 / 255.0,
            "{} {want:?}",
            px[at + 3]
        );
    }

    #[test]
    fn a_switch_squishes_the_tab_like_a_cell() {
        let tiles = [34.0, 84.0, 134.0, 184.0];
        let cell = |y: f32, upper: f32, lower: f32| Frame {
            upper,
            lower,
            ..frame(&tiles, y, 0.0)
        };
        // Stretched across two tiles it covers both, left of them as at rest,
        // and pinches a waist in between, as a cell does dividing.
        let stretched = cell(109.0, 92.0, 126.0);
        assert!(shade(&stretched, &tiles, 8.0, 84.0, 0.5)[3] > 0.99);
        assert!(shade(&stretched, &tiles, 8.0, 134.0, 0.5)[3] > 0.99);
        assert!(shade(&stretched, &tiles, 8.0, 109.0, 0.5)[3] < 0.5);
        assert!(shade(&stretched, &tiles, 20.0, 109.0, 0.5)[3] > 0.99);
        // Stretched on a long jump it is one round drop instead: no waist, and
        // swelling out past where it rests.
        let long = Frame {
            round: 1.0,
            ..stretched
        };
        assert!(shade(&long, &tiles, 8.0, 109.0, 0.5)[3] > 0.99);
        assert!(shade(&long, &tiles, 3.0, 109.0, 0.5)[3] > 0.99);
        // Squashed, it bulges out past where it rests.
        let resting = cell(134.0, 134.0, 134.0);
        let squashed = cell(134.0, 139.0, 129.0);
        assert!(shade(&resting, &tiles, 3.0, 134.0, 0.5)[3] < 0.99);
        assert!(shade(&squashed, &tiles, 3.0, 134.0, 0.5)[3] > 0.99);
        // Moving, its weight leans ahead: the leading end fills out and the
        // trailing one tapers in, whichever way it goes.
        let (down, up) = (Frame { lean: 0.8, ..long }, Frame { lean: -0.8, ..long });
        assert!(shade(&down, &tiles, 4.0, 80.0, 0.5)[3] < 0.5);
        assert!(shade(&up, &tiles, 4.0, 80.0, 0.5)[3] > 0.99);
        assert!(shade(&down, &tiles, 4.0, 138.0, 0.5)[3] > 0.99);
        assert!(shade(&up, &tiles, 4.0, 138.0, 0.5)[3] < 0.5);
    }

    #[test]
    fn nothing_lit_is_cut_off_at_the_bands_edges() {
        let tiles = [34.0, 84.0, 134.0, 184.0, 234.0, 284.0, 334.0];
        for (from, to) in [(334.0, 34.0), (34.0, 334.0), (84.0, 34.0)] {
            let mut spring = Spring::at(from);
            for i in 0..80 {
                spring.step(to, if i == 0 { 0.0 } else { 1.0 / 120.0 });
                let f = Frame {
                    upper: spring.upper,
                    lower: spring.lower,
                    round: spring.round,
                    lean: spring.lean,
                    since_select: i as f32 / 120.0,
                    ..frame(&tiles, spring.y, spring.velocity)
                };
                let (top, bottom) = band(&f);
                // Along the band's edges the rail and the spill look as they do
                // far from the glow, so the band ends without a seam.
                for py in [top + 0.25, bottom - 0.25] {
                    for x in 0..152 {
                        let px = x as f32 * 0.5 + 0.25;
                        let (edge, far) = (
                            shade(&f, &tiles, px, py, 0.5),
                            shade(&f, &tiles, px, 2000.0, 0.5),
                        );
                        let seam = edge
                            .iter()
                            .zip(far)
                            .map(|(a, b)| (a - b).abs())
                            .fold(0.0, f32::max);
                        assert!(
                            seam < 1.0 / 255.0,
                            "{from}->{to} step {i} at ({px}, {py}): {edge:?} vs {far:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn each_arrival_glints_somewhere_else_and_only_faintly() {
        let tiles = [34.0, 84.0, 134.0, 184.0];
        let rest = frame(&tiles, 134.0, 0.0);
        // Round the rim: where the glint brightens it most, and by how much.
        let brightest = |seed: f32| {
            let f = Frame {
                since_select: 0.3,
                seed,
                ..frame(&tiles, 134.0, 0.0)
            };
            let mut best = (0.0f32, (0.0, 0.0));
            for i in 0..400 {
                let a = i as f32 / 400.0 * std::f32::consts::TAU;
                let (px, py) = (30.0 + 25.5 * a.cos(), 134.0 + 25.5 * a.sin());
                let (lit, calm) = (
                    shade(&f, &tiles, px, py, 0.5),
                    shade(&rest, &tiles, px, py, 0.5),
                );
                let gain = (0..3).map(|c| lit[c] - calm[c]).fold(0.0, f32::max);
                if gain > best.0 {
                    best = (gain, (px, py));
                }
            }
            best
        };
        let (a, b) = (brightest(0.12), brightest(0.3));
        assert!(a.0 > 0.02 && b.0 > 0.02, "{a:?} {b:?}");
        // A subtle flicker, not a white shine.
        assert!(a.0 < 0.45 && b.0 < 0.45, "{a:?} {b:?}");
        let ((ax, ay), (bx, by)) = (a.1, b.1);
        assert!((ax - bx).hypot(ay - by) > 10.0, "{a:?} {b:?}");
        // Gone once it has faded.
        let late = Frame {
            since_select: GLINT_DONE,
            seed: 0.12,
            ..rest
        };
        assert_eq!(
            shade(&late, &tiles, 6.0, 134.0, 0.5),
            shade(&rest, &tiles, 6.0, 134.0, 0.5)
        );
    }

    #[test]
    fn colors_blend_between_the_tiles_the_plate_passes() {
        let red = [[1.0, 0.0, 0.0]; 2];
        let blue = [[0.0, 0.0, 1.0]; 2];
        let tiles = [0.0, 50.0];
        assert_eq!(colors_at(&tiles, &[red, blue], -10.0), red);
        assert_eq!(colors_at(&tiles, &[red, blue], 50.0), blue);
        let middle = colors_at(&tiles, &[red, blue], 25.0)[0];
        assert!((middle[0] - 0.5).abs() < 1e-6 && (middle[2] - 0.5).abs() < 1e-6);
        assert_eq!(colors_at(&[], &[], 0.0), DEFAULT_COLORS);
    }

    #[test]
    fn icon_colors_find_the_two_strongest_hues() {
        // A blue icon with a red stripe on a white ground.
        let mut rgba = Vec::new();
        for i in 0..100 {
            let px: [u8; 4] = match i {
                0..=49 => [26, 31, 168, 255],
                50..=69 => [194, 26, 43, 255],
                _ => [245, 247, 251, 255],
            };
            rgba.extend_from_slice(&px);
        }
        let [first, second] = icon_colors(&rgba).expect("colourful");
        assert!(first[2] > first[0] && first[2] > first[1], "{first:?}");
        assert!(second[0] > second[2], "{second:?}");
        // Grey icons fall back to the default.
        assert_eq!(icon_colors(&[128, 128, 128, 255].repeat(50)), None);
    }

    #[test]
    fn the_glide_eases_out_and_settles_on_its_target() {
        let mut spring = Spring::at(0.0);
        let (mut path, mut lengths, mut leans) = (vec![0.0], vec![], vec![]);
        while spring.step(200.0, 1.0 / 60.0) {
            path.push(spring.y);
            lengths.push(spring.lower - spring.upper);
            leans.push(spring.lean);
            assert!(path.len() < 120, "unsettled after two seconds");
        }
        path.push(spring.y);
        assert_eq!(spring, Spring::at(200.0));
        // The centre arrives in about 0.4 s, never past the target.
        let arrived = path.iter().position(|&y| y == 200.0).unwrap();
        assert!((22..=28).contains(&arrived), "{arrived}");
        assert!(path.iter().all(|&y| (0.0..=200.0).contains(&y)));
        // Off at speed, then ever slower into the tile.
        let steps: Vec<f32> = path.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(steps.windows(2).all(|w| w[1] <= w[0] + 1e-3), "{steps:?}");
        let steps = &steps[..arrived];
        assert!(steps[steps.len() - 1] < steps[0] / 8.0, "{steps:?}");
        // Its ends part as the leading one reaches ahead, then squash together
        // as the trailing one snaps in, within their limits.
        let (most, least) = lengths
            .iter()
            .fold((0.0f32, 0.0f32), |(a, b), &l| (a.max(l), b.min(l)));
        assert!(most > 20.0 && most <= STRETCH, "{lengths:?}");
        assert!((-SQUASH..-2.0).contains(&least), "{lengths:?}");
        // Its weight leans the way it goes, building up as it sets off, still
        // leaning as it brakes into the tile, then wobbling back a little.
        assert!(leans[0] < 0.1 && leans[..arrived].iter().all(|&l| l > 0.0));
        assert!(leans.iter().copied().fold(0.0, f32::max) > 0.6, "{leans:?}");
        assert!(leans[arrived - 2] > 0.25, "{leans:?}");
        assert!(leans.iter().all(|&l| l > -0.15), "{leans:?}");
        // A new target mid-flight carries on from there without a jump.
        let mut spring = Spring::at(0.0);
        for _ in 0..5 {
            spring.step(200.0, 1.0 / 60.0);
        }
        let y = spring.y;
        spring.step(300.0, 0.0);
        assert_eq!((spring.y, spring.from), (y, y));
        // A long-stalled frame advances it no further than a 30 fps one.
        let (mut stalled, mut paced) = (spring, spring);
        stalled.step(300.0, 0.5);
        paced.step(300.0, 1.0 / 30.0);
        assert_eq!(stalled, paced);
    }

    #[test]
    fn render_covers_the_requested_rows() {
        let tiles = [34.0];
        let pixels = render(&frame(&tiles, 34.0, 0.0), 2.0, 10, 20);
        assert_eq!(pixels.len(), 120 * 20 * 4);
    }

    fn nav_frame(
        space_y: f32,
        row_y: f32,
        space_presence: f32,
        row_presence: f32,
    ) -> NavFrame<'static> {
        NavFrame {
            rail_width: 60.0,
            total_width: 280.0,
            stage_height: 600.0,
            header_height: 54.0,
            row_bottom: 600.0,
            rail_top: 0.0,
            rail_bottom: 600.0,
            tile_half: 20.0,
            tile_radius: 13.0,
            tiles: &[],
            space_x: 30.0,
            space_y,
            space_upper: space_y,
            space_lower: space_y,
            space_round: 0.0,
            space_lean: 0.0,
            space_presence,
            row_x: 170.0,
            row_y,
            row_half_w: 98.0,
            row_half_h: 16.0,
            row_radius: 9.5,
            row_upper: row_y,
            row_lower: row_y,
            row_round: 0.0,
            row_lean: 0.0,
            row_presence,
            since_select: 5.0,
            seed: 0.3,
            time: 1.0,
            colors: [[0.95, 0.25, 0.37], [0.23, 0.51, 0.96]],
            sidebar: SIDEBAR,
            pill_fill: [21.0 / 255.0, 23.0 / 255.0, 30.0 / 255.0],
        }
    }

    #[test]
    fn nav_seam_conduit_connects_space_to_channel_and_drains_in_dm() {
        // Space at top (y=27) connected to distant channel (y=260):
        // the midpoint of the seam (x=59.5, y=140) is lit by the conduit.
        let fused = nav_frame(27.0, 260.0, 1.0, 1.0);
        let seam_mid = shade_nav(&fused, 59.5, 140.0, 0.5);
        assert!(
            seam_mid[3] > 0.7,
            "expected seam conduit to connect: {seam_mid:?}"
        );
        // Far away in the rail away from the seam & space tile: clear.
        assert!(shade_nav(&fused, 20.0, 260.0, 0.5)[3] < 0.01);
        // Active channel row is filled and rimmed.
        assert!(shade_nav(&fused, 170.0, 260.0, 0.5)[3] > 0.85);
        // DM mode (space_presence = 0): rail band is None (zero CPU work on rail).
        let dm = nav_frame(260.0, 260.0, 0.0, 1.0);
        assert!(nav_band(&dm, 0.0, 42.0).is_none());
        assert!(shade_nav(&dm, 25.0, 260.0, 0.5)[3] < 0.01);
        assert!(shade_nav(&dm, 170.0, 260.0, 0.5)[3] > 0.85);
    }

    #[test]
    fn rows_never_glow_over_a_neighbouring_list() {
        let max_alpha = |f: &NavFrame, ys: std::ops::Range<i32>| {
            (40..=270)
                .step_by(2)
                .flat_map(|x| ys.clone().map(move |y| (x as f32, y as f32)))
                .map(|(x, y)| shade_nav(f, x, y, 0.5)[3])
                .fold(0.0, f32::max)
        };
        // Direct messages scroll in their own list below the channels, from y = 240.
        let mut dm = nav_frame(170.0, 170.0, 0.0, 1.0);
        dm.header_height = 240.0;
        // Scrolled above the list, the DM's row leaves the channels clear.
        assert!(max_alpha(&dm, 54..240) < 0.01);
        // Half under the list's top edge, it glows only inside the list.
        (dm.row_y, dm.row_upper, dm.row_lower) = (245.0, 245.0, 245.0);
        assert!(max_alpha(&dm, 54..236) < 0.01);
        assert!(shade_nav(&dm, 170.0, 252.0, 0.5)[3] > 0.85);

        // A channel scrolled below its list, which ends at y = 300, leaves the DMs clear.
        let mut channel = nav_frame(27.0, 290.0, 1.0, 1.0);
        channel.row_bottom = 300.0;
        assert!(shade_nav(&channel, 170.0, 280.0, 0.5)[3] > 0.85);
        assert!(max_alpha(&channel, 308..600) < 0.01);
        // The seam conduit still connects the space to the channel's list.
        assert!(shade_nav(&channel, 59.5, 160.0, 0.5)[3] > 0.7);
    }

    #[test]
    fn retracting_row_pill_fades_out_instead_of_popping() {
        // Switching to a space without channels drains the row pill at the seam edge.
        // Its brightest pixel dims steadily, and is nearly gone before it stops drawing.
        let brightest = |presence: f32| {
            let mut f = nav_frame(400.0, 200.0, 1.0, presence);
            (f.row_x, f.row_half_w, f.row_half_h) = (68.0, 10.0, 14.0);
            (40..=110)
                .flat_map(|x| (170..=230).map(move |y| (x as f32, y as f32)))
                .map(|(x, y)| shade_nav(&f, x, y, 0.5)[3])
                .fold(0.0, f32::max)
        };
        let alphas = [1.0, 0.5, 0.25, 0.1, 0.03, 0.006].map(brightest);
        assert!(alphas[0] > 0.85, "{alphas:?}");
        assert!(alphas.windows(2).all(|w| w[1] <= w[0]), "{alphas:?}");
        assert!(alphas[5] < 0.03, "{alphas:?}");
    }

    #[test]
    fn nav_offscreen_fade_is_gradual_and_monotonic() {
        // Scrolling the active space above the viewport turns the conduit into an edge-reaching
        // tapered comet tail that fades smoothly and monotonically into the top rail edge.
        let sample = |space_y: f32, py: f32| {
            shade_nav(&nav_frame(space_y, 260.0, 1.0, 1.0), 59.5, py, 0.5)[3]
        };
        let a_in = sample(20.0, 45.0);
        let a_just_off = sample(-25.0, 45.0);
        let a_far = sample(-200.0, 45.0);
        assert!(
            a_in > a_just_off && a_just_off > a_far && a_far > 0.05,
            "{a_in} {a_just_off} {a_far}"
        );
        // Just off-screen above: the comet tail stays luminous right toward the top rail edge,
        // tapers monotonically across the final stretch, and dissolves cleanly to zero at the edge.
        let near_row = sample(-45.0, 230.0);
        let upper_mid = sample(-45.0, 80.0);
        let near_tip = sample(-45.0, 35.0);
        let at_edge = sample(-45.0, 2.0);
        assert!(
            near_row > 0.85
                && near_row >= upper_mid
                && upper_mid > near_tip
                && near_tip > 0.2
                && at_edge < 0.01,
            "{near_row} {upper_mid} {near_tip} {at_edge}"
        );
        // Scrolling the connected space farther off-screen dynamically softens the tail instead
        // of locking to a static gradient, while keeping a visible directional cue.
        let dist_near = sample(-45.0, 60.0);
        let dist_mid = sample(-200.0, 60.0);
        let dist_far = sample(-600.0, 60.0);
        assert!(
            dist_near > dist_mid && dist_mid > dist_far && dist_far > 0.02,
            "expected dynamic distance softening: {dist_near} {dist_mid} {dist_far}"
        );
        // Header seam continuity: above header_height, the right side of the seam halo continues
        // symmetrically beside the space title while the header interior stays clear.
        let off_above = nav_frame(-50.0, 260.0, 1.0, 1.0);
        let left_seam = shade_nav(&off_above, 53.0, 35.0, 0.5)[3];
        let right_seam = shade_nav(&off_above, 66.0, 35.0, 0.5)[3];
        assert!(
            left_seam > 0.01 && right_seam > left_seam * 0.8,
            "expected symmetric seam halo past header: left={left_seam} right={right_seam}"
        );
        assert!(shade_nav(&off_above, 140.0, 35.0, 0.5)[3] < 0.01);
        // Outer haze hits zero inside NAV_MARGIN (no rectangular box cliff) and at outer edges.
        let f = nav_frame(27.0, 140.0, 1.0, 1.0);
        assert!(shade_nav(&f, 170.0, 140.0 + 16.0 + 24.0, 0.5)[3] < 1e-4);
        assert!(shade_nav(&f, f.total_width - 0.1, 140.0, 0.5)[3] < 1e-3);
        // First space tile resting at top (y = 27) keeps full brightness on its top edge.
        assert!(shade_nav(&f, 30.0, 7.0, 0.5)[3] > 0.85);
    }

    #[test]
    fn nav_rail_footer_blocks_space_bleed_but_keeps_sidebar_rows_below_it() {
        // Pinned Notifications/Feedback footer starts at y = 470 in a 600pt stage.
        // 1. Space tile peeking at rail_bottom (y = 480) must never bleed below rail_bottom
        //    on the rail, sidebar, or seam (zero stub next to the Bell icon).
        let mut peeking = nav_frame(480.0, 140.0, 1.0, 1.0);
        peeking.rail_bottom = 470.0;
        assert_eq!(shade_nav(&peeking, 30.0, 472.0, 0.5)[3], 0.0);
        assert_eq!(shade_nav(&peeking, 59.5, 472.0, 0.5)[3], 0.0);
        assert_eq!(shade_nav(&peeking, 78.0, 472.0, 0.5)[3], 0.0);
        // 2. Active space scrolled beneath the footer (y = 515) with channel near top (y = 140):
        //    the off-screen comet tail tapers smoothly and reaches zero strictly above rail_bottom,
        //    never crossing into the footer zone.
        let mut under_footer = nav_frame(515.0, 140.0, 1.0, 1.0);
        under_footer.rail_bottom = 470.0;
        assert_eq!(shade_nav(&under_footer, 30.0, 472.0, 0.5)[3], 0.0);
        assert_eq!(shade_nav(&under_footer, 59.5, 472.0, 0.5)[3], 0.0);
        assert_eq!(shade_nav(&under_footer, 59.5, 520.0, 0.5)[3], 0.0);
        assert_eq!(shade_nav(&under_footer, 78.0, 500.0, 0.5)[3], 0.0);
        let a_near_row = shade_nav(&under_footer, 59.5, 175.0, 0.5)[3];
        let a_mid = shade_nav(&under_footer, 59.5, 360.0, 0.5)[3];
        let a_lower = shade_nav(&under_footer, 59.5, 425.0, 0.5)[3];
        let a_at_footer = shade_nav(&under_footer, 59.5, 469.0, 0.5)[3];
        assert!(
            a_near_row > 0.85
                && a_near_row >= a_mid
                && a_mid > a_lower
                && a_lower > 0.2
                && a_lower > a_at_footer
                && a_at_footer < 0.01,
            "expected monotonic taper reaching rail_bottom and fading cleanly to zero: {a_near_row} {a_mid} {a_lower} {a_at_footer}"
        );
        // Active channel near the top stays fully lit.
        assert!(shade_nav(&under_footer, 170.0, 140.0, 0.5)[3] > 0.85);
        // Rail and sidebar bands reach rail_bottom without spanning the footer.
        for (x0, x1) in [(0.0, 60.0), (60.0, 290.0)] {
            let (_, b_bot) = nav_band(&under_footer, x0, x1).expect("expected band");
            assert!(
                (450.0..=500.0).contains(&b_bot),
                "unexpected band for {x0}..{x1}: {b_bot}"
            );
        }

        // 3. Space far off-screen below footer while channel sits below footer (y = 530):
        //    no backward tail, only the clean channel pill glows.
        let mut both_past = nav_frame(580.0, 530.0, 1.0, 1.0);
        both_past.rail_bottom = 470.0;
        assert!(shade_nav(&both_past, 170.0, 530.0, 0.5)[3] > 0.85);
        assert_eq!(shade_nav(&both_past, 59.5, 400.0, 0.5)[3], 0.0);
        assert_eq!(shade_nav(&both_past, 30.0, 530.0, 0.5)[3], 0.0);

        // 4. DM row sitting beside the footer (y = 530 > rail_bottom = 470) still glows in full
        //    on the sidebar while the rail footer remains untouched.
        let mut dm_beside_footer = nav_frame(100.0, 530.0, 0.0, 1.0);
        dm_beside_footer.rail_bottom = 470.0;
        assert!(shade_nav(&dm_beside_footer, 170.0, 530.0, 0.5)[3] > 0.85);
        assert_eq!(shade_nav(&dm_beside_footer, 30.0, 530.0, 0.5)[3], 0.0);
    }

    #[test]
    fn nav_slice_render_matches_shade_nav() {
        let f = nav_frame(27.0, 140.0, 1.0, 1.0);
        let scale = 2.0;
        let x_start = 100usize; // 50.0pt
        let width = 40usize; // 50.0..70.0pt (spans seam!)
        let y_start = 240usize; // 120.0pt
        let rows = 60usize; // 120.0..150.0pt
        let px = render_nav_slice(&f, scale, x_start, width, y_start, rows);
        assert_eq!(px.len(), width * rows * 4);
        for (col, row) in [(19, 20), (30, 40), (5, 10)] {
            let idx = (row * width + col) * 4;
            let gx = (x_start + col) as f32 / scale + 0.5 / scale;
            let gy = (y_start + row) as f32 / scale + 0.5 / scale;
            let want = shade_nav(&f, gx, gy, 1.0 / scale);
            for c in 0..4 {
                let got = px[idx + c] as f32 / 255.0;
                assert!(
                    (got - want[c]).abs() < 2.0 / 255.0,
                    "mismatch at ({gx}, {gy}) ch {c}: got {got} want {}",
                    want[c]
                );
            }
        }
    }

    #[test]
    fn seeded_spring_varies_subtly_between_hops_and_settles_cleanly() {
        let run = |seed: f32| {
            let mut s = Spring::at(0.0);
            let mut mid_len = 0.0f32;
            let mut steps = 0;
            while s.step_seeded(150.0, 1.0 / 60.0, seed) {
                steps += 1;
                if steps == 10 {
                    mid_len = s.lower - s.upper;
                }
                assert!(steps < 120, "seeded spring failed to settle");
            }
            assert_eq!(s, Spring::at(150.0));
            mid_len
        };
        let a = run(0.11);
        let b = run(0.73);
        assert!((a - b).abs() > 0.1, "expected subtle variation: {a} vs {b}");
        assert!(
            (a - b).abs() < 12.0,
            "variation should stay subtle: {a} vs {b}"
        );
    }

    #[test]
    fn nav_slice_into_bgra_reuses_buffer_and_swaps_red_blue() {
        let f = nav_frame(27.0, 140.0, 1.0, 1.0);
        let rgba = render_nav_slice(&f, 2.0, 100, 40, 240, 60);
        let mut buf = vec![0xAA; 40 * 60 * 4];
        let ptr = buf.as_ptr();
        render_nav_slice_into(&f, 2.0, 100, 40, 240, 60, true, &mut buf);
        assert_eq!(buf.as_ptr(), ptr, "reused existing allocation");
        assert_eq!(buf.len(), rgba.len());
        for (r_px, b_px) in rgba.as_chunks::<4>().0.iter().zip(buf.as_chunks::<4>().0) {
            assert_eq!(*b_px, [r_px[2], r_px[1], r_px[0], r_px[3]]);
        }
    }
}
