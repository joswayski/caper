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
        }
    }

    /// Advances `dt` seconds toward `target`. Returns false once settled.
    pub fn step(&mut self, target: f32, dt: f32) -> bool {
        if target != self.to {
            let span = target - self.y;
            let duration = (0.24 + span.abs() * 0.0008).min(0.42);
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
        let (upper, lower) = if down {
            ((TRAIL, 0.0), (LEAD, AHEAD))
        } else {
            ((LEAD, AHEAD), (TRAIL, 0.0))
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
            let toward = self.velocity / (self.velocity.abs() + LEAN_SPEED);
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
    // Its own pool, kept between frames: starting threads every frame costs
    // more than the rows near the plate, and the photo encoder's work on the
    // shared pool must not hold a frame up. Small bands let idle threads take
    // the costly rows around the plate.
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    let pool = POOL.get_or_init(|| {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        (threads > 1)
            .then(|| {
                rayon::ThreadPoolBuilder::new()
                    .num_threads(threads)
                    .thread_name(|i| format!("space-glow-{i}"))
                    .build()
                    .ok()
            })
            .flatten()
    });
    const BAND: usize = 8;
    match pool {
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
}
