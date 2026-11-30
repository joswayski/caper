//! The selected space's liquid glow in the space rail, as web's
//! `apps/web/src/spaces/spaceGlow.ts` shader: a plate in the sidebar's colour
//! that melts out of the sidebar around the selected tile, rimmed in the space
//! icon's own colours. Switching spaces flows the plate to the new tile on a
//! spring, coating each tile it passes and picking up its colours; a light
//! sweeps the rim once on arrival. Tiles cast soft shadows on the light.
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

/// How far from the droplet a plate drains away or swells out, in points.
const DRAIN: f32 = 26.0;
/// How wide the gooey necks between the liquid's shapes are, in points.
const GOO: f32 = 16.0;

/// One frame's inputs.
pub struct Frame<'a> {
    /// The rail's width, its right edge meeting the sidebar.
    pub rail_width: f32,
    /// Half a tile's side and its corner radius.
    pub tile_half: f32,
    pub tile_radius: f32,
    /// Every space tile's centre y, top to bottom; tiles sit centred in the rail.
    pub tiles: &'a [f32],
    /// The liquid's leading end and its velocity (points per second), and
    /// its trailing end, from [`Spring`]: they part as the liquid stretches
    /// from one tile to the next and meet again at rest.
    pub y: f32,
    pub velocity: f32,
    pub tail: f32,
    /// The tiles the liquid drains from and swells into ([`Spring::source`]
    /// and [`Spring::target`]); the same tile at rest.
    pub source: f32,
    pub target: f32,
    /// Seconds since the selection changed, for the rim's light sweep.
    pub since_select: f32,
    /// A free-running clock in seconds, for the glow's slow drift and breathing.
    pub time: f32,
    /// The two glow colours where the plate is now, from [`colors_at`].
    pub colors: [Rgb; 2],
    /// The sidebar's colour, which the plate is filled with.
    pub sidebar: Rgb,
}

/// The liquid's motion toward the selected tile. Its leading end glides
/// eased out: it leaves at speed and settles without overshoot, longer for
/// longer trips (about 0.28 s to the next tile, at most 0.42 s). Its
/// trailing end holds back, then eases in and out behind it, so the liquid
/// stretches out of one tile and gathers into the next. A new target
/// mid-flight starts a new glide from where both ends are, the leading end
/// keeping its speed when it already heads that way. A step covers at most [`MAX_STEP`], so a frame the
/// app was too busy to draw slows the glide rather than making it jump.
pub const MAX_STEP: f32 = 1.0 / 30.0;

/// How far around the trailing end its body and the plate it drains reach.
const TAIL_REACH: f32 = 60.0;

/// The share of a glide the trailing end waits before following.
const TAIL_WAIT: f32 = 0.12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub y: f32,
    pub velocity: f32,
    /// The trailing end.
    pub tail: f32,
    /// Where the liquid drains from: where the glide set off at rest, kept
    /// through new targets mid-flight.
    pub source: f32,
    from: f32,
    tail_from: f32,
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
            tail: y,
            source: y,
            from: y,
            tail_from: y,
            to: y,
            start_velocity: 0.0,
            elapsed: 0.0,
            duration: 0.0,
        }
    }

    /// Where the liquid swells into: the glide's end.
    pub fn target(&self) -> f32 {
        self.to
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
                source: if self.duration <= 0.0 {
                    self.y
                } else {
                    self.source
                },
                from: self.y,
                tail_from: self.tail,
                to: target,
                start_velocity,
                elapsed: 0.0,
                duration,
                ..*self
            };
        }
        if self.duration <= 0.0 {
            *self = Self::at(target);
            return false;
        }
        self.elapsed = (self.elapsed + dt.clamp(0.0, MAX_STEP)).min(self.duration);
        let t = self.elapsed / self.duration;
        if t >= 1.0 {
            *self = Self::at(target);
            return false;
        }
        // A cubic from (from, start_velocity) to (to, at rest).
        let (t2, t3) = (t * t, t * t * t);
        let span = self.to - self.from;
        self.y = self.from
            + span * (3.0 * t2 - 2.0 * t3)
            + self.start_velocity * self.duration * (t3 - 2.0 * t2 + t);
        self.velocity = span * (6.0 * t - 6.0 * t2) / self.duration
            + self.start_velocity * (3.0 * t2 - 4.0 * t + 1.0);
        // The trailing end waits a moment, then follows eased in and out.
        let u = ((t - TAIL_WAIT) / (1.0 - TAIL_WAIT)).clamp(0.0, 1.0);
        self.tail = mix(self.tail_from, self.to, u * u * (3.0 - 2.0 * u));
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
/// around the leading end, and around the trailing end and the source and
/// target tiles, whose plates light the rim at the rail's edge all through
/// a glide.
pub fn band(frame: &Frame) -> (f32, f32) {
    let (tail, ends) = (TAIL_REACH, [frame.tail, frame.source, frame.target]);
    ends.iter()
        .fold((frame.y - REACH, frame.y + REACH), |(top, bottom), &e| {
            (top.min(e - tail), bottom.max(e + tail))
        })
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
    let paint = |first: usize, band: &mut [u8]| {
        for (i, line) in band.chunks_exact_mut(width * 4).enumerate() {
            scene.row(scale, top + first + i, line);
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
                .for_each(|(i, band)| paint(i * BAND, band));
        }),
        _ => paint(0, &mut out),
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
    for (i, line) in out.chunks_exact_mut(width * 4).enumerate() {
        let l = scene.line((top + i) as f32 / scale + 0.5 / scale);
        let (_, c, rim) = scene.shade_parts(&l, frame.rail_width);
        if rim * 255.0 < 0.5 {
            continue;
        }
        for (col, px) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let v = scene.spill(c, rim, col as f32 / scale + 0.5 / scale);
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
    let l = scene.line(py);
    if px > f.rail_width {
        let (_, c, rim) = scene.shade_parts(&l, f.rail_width);
        return scene.spill(c, rim, px - f.rail_width);
    }
    scene.shade_parts(&l, px).0
}

/// What a frame's pixels share, worked out once per frame.
struct Scene<'a> {
    f: &'a Frame<'a>,
    /// A device pixel's size in points.
    pixel: f32,
    cx: f32,
    /// The liquid's shapes, each a rounded box (centre x and y, half width and
    /// height, radius) merged into those before it with a smooth union this
    /// wide (the first is the base).
    blobs: Vec<([f32; 5], f32)>,
    /// Tiles that shade the light: centre y and strength.
    shadows: Vec<(f32, f32)>,
    breathe: f32,
    sweep_at: f32,
    sweep_fade: f32,
    /// How far the plate's shapes reach from `f.y`, for skipping empty rows.
    reach: f32,
}

/// What a row's pixels share.
struct Line {
    py: f32,
    qy: f32,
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
        // A plate around a tile, `a` of the way out of the sidebar: at 0 a
        // sliver past the rail's edge, too far to touch it; at 1 around the
        // tile, running on under the sidebar.
        let plate = |t: f32, a: f32| {
            let (left, right) = (mix(w + 9.5, 6.0, a), w + 10.0);
            let (half_w, half_h) = ((right - left) * 0.5, mix(9.0, h + 5.0, a));
            let r = (f.tile_radius + 2.0).min(half_w).min(half_h);
            [(left + right) * 0.5, t, half_w, half_h, r]
        };
        // The source's plate drains into the sidebar as the trailing end
        // leaves it, and the target's swells out as the leading end arrives,
        // each over DRAIN points.
        let out = |end: f32, t: f32| smoothstep(DRAIN, 0.0, (end - t).abs());
        let mut blobs = vec![(plate(f.target, out(f.y, f.target)), 0.0)];
        if f.source != f.target {
            blobs.push((plate(f.source, out(f.tail, f.source)), GOO));
        }
        // Between the ends the liquid's body runs down the rail's edge, in the
        // gutter between the tiles and the sidebar, thinning as it stretches;
        // gooey necks join it to the plates.
        let length = (f.y - f.tail).abs();
        let half_w = 10.0 * (40.0 / (40.0 + length)).sqrt();
        blobs.push((
            [
                w - 3.0,
                (f.y + f.tail) * 0.5,
                half_w,
                length * 0.5 + half_w,
                half_w,
            ],
            GOO,
        ));
        let mut shadows = Vec::new();
        // Only tiles near the liquid shade its light.
        for &t in f.tiles.iter().filter(|&&t| (t - f.y).abs() < REACH + 60.0) {
            // Every other tile casts a soft shadow on the light, from slightly above.
            let away = (t - f.y) / 22.0;
            let other = 1.0 - (-away * away).exp();
            if other > 1e-4 {
                shadows.push((t, other));
            }
        }
        let mut reach = 0.0f32;
        for ([_, y, _, half_h, _], _) in &blobs {
            reach = reach.max((y - f.y).abs() + half_h);
        }
        // Each smooth union rounds its joint out by at most a quarter of its width.
        reach += 3.0 + blobs.iter().map(|(_, k)| k / 4.0).sum::<f32>();
        Self {
            f,
            pixel,
            cx: f.rail_width * 0.5,
            blobs,
            shadows,
            breathe: 0.85 + 0.15 * (f.time * 1.3).sin(),
            sweep_at: -std::f32::consts::FRAC_PI_2 + f.since_select * 7.0,
            sweep_fade: 1.0 - smoothstep(0.2, 1.1, f.since_select),
            // The smooth unions round each joint by at most a quarter of their width.
            reach,
        }
    }

    fn line(&self, py: f32) -> Line {
        let f = self.f;
        let along = (py - f.y).abs();
        Line {
            py,
            qy: py - f.y,
            // A shadow further than 32 points away is below a 255th.
            shadows: self
                .shadows
                .iter()
                .copied()
                .filter(|&(t, _)| (py - t - 3.0).abs() - f.tile_half < 32.0)
                .collect(),
            trail_off: (-along / 70.0).exp() * (1.0 - smoothstep(REACH * 0.6, REACH, along)),
            noise: {
                // The row's pixels run from x = 0 to just past the rail's width.
                let t = f.time;
                let (mut x0, mut x1) = (t * 0.14, (f.rail_width + 1.0) * 0.05 + t * 0.14);
                let mut y = py * 0.05 - t * 0.1;
                std::array::from_fn(|_| {
                    let iy = y.floor();
                    let fy = y - iy;
                    let uy = fy * fy * (3.0 - 2.0 * fy);
                    let (first, last) = (x0.floor() as i32, x1.floor() as i32 + 1);
                    let column = (first..=last)
                        .map(|ix| mix(hash(ix as f32, iy), hash(ix as f32, iy + 1.0), uy))
                        .collect();
                    x0 = x0 * 2.03 + 1.7;
                    x1 = x1 * 2.03 + 1.7;
                    y = y * 2.03 + 9.2;
                    (first, column)
                })
            },
        }
    }

    /// Writes device-pixel row `row`.
    fn row(&self, scale: f32, row: usize, out: &mut [u8]) {
        let line = self.line(row as f32 / scale + 0.5 / scale);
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
            let c = self.shade_parts(&line, col as f32 / scale + 0.5 / scale).0;
            for (o, v) in px.iter_mut().zip(c) {
                *o = (v * 255.0 + 0.5) as u8;
            }
        }
    }

    /// The point's premultiplied colour, with the light's colour and the
    /// rim's strength there, which the spill carries on.
    fn shade_parts(&self, l: &Line, px: f32) -> ([f32; 4], [f32; 3], f32) {
        let f = self.f;
        let w = f.rail_width;
        let h = f.tile_half;
        let cx = self.cx;
        let (qx, qy, py) = (px - cx, l.qy, l.py);
        let mut plate = f32::MAX;
        for &([bx, by, half_w, half_h, r], k) in &self.blobs {
            let d = sd_box(px - bx, py - by, half_w, half_h, r);
            plate = if k > 0.0 { smin(plate, d, k) } else { d };
        }
        // Away from the plate and the rail's edge nothing is drawn (exact: every
        // term below is zero there), which keeps CPU rendering cheap.
        if plate > 16.0 && px < w - 12.0 {
            return ([0.0; 4], [0.0; 3], 0.0);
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
        let rim = (-soft(d, self.pixel) / 1.3).exp()
            * edge
            * 0.95
            * breathe
            * mix(1.0, shadow, 0.6)
            * inner;
        let haze = if d >= 0.0 {
            (-d / 10.0).exp() * near_plate * 0.45 * breathe * shadow
        } else {
            0.0
        };
        let sweep = if self.sweep_fade > 0.0 && near_plate > 0.0 {
            // The angle from the sweep, wrapped to -π..π.
            let tau = std::f32::consts::TAU;
            let off = (angle - self.sweep_at + std::f32::consts::PI).rem_euclid(tau)
                - std::f32::consts::PI;
            (-off * off * 5.0).exp() * self.sweep_fade * near_plate
        } else {
            0.0
        };
        let light = wash + rim + haze;
        let white = sweep * (rim * 1.3 + haze);
        let alpha = (fill + light + sweep * rim).clamp(0.0, 1.0);
        // The light covers the plate rather than adding to it, so it still shows on
        // light themes' near-white sidebars.
        let cover = 1.0 - light.min(1.0);
        let channel = |i: usize| (f.sidebar[i] * fill * cover + c[i] * light + white).min(alpha);
        ([channel(0), channel(1), channel(2), alpha], c, rim)
    }

    /// The spill `x` points past the rail's edge, from the edge's light colour
    /// `c` and rim strength: the line's own falloff, then a long soft halo
    /// that is gone by [`SPILL`].
    fn spill(&self, c: [f32; 3], rim: f32, x: f32) -> [f32; 4] {
        let x = soft(x, self.pixel);
        let s = rim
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
            tail: y,
            source: y,
            target: y,
            since_select: 5.0,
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
    fn the_liquid_stretches_from_one_tile_into_the_next() {
        let tiles = [34.0, 84.0, 134.0, 184.0];
        // Mid-glide from the first tile to the last: the leading end near the
        // target, the trailing end just out of the source.
        let f = Frame {
            tail: 60.0,
            source: 34.0,
            target: 184.0,
            ..frame(&tiles, 150.0, 600.0)
        };
        // Between the ends the liquid runs down the gutter by the rail's edge.
        assert!(shade(&f, &tiles, 56.0, 105.0, 0.5)[3] > 0.99);
        // It doesn't coat the tiles it passes, and the source's plate has
        // drained away: bare rail left of them.
        assert!(shade(&f, &tiles, 8.0, 134.0, 0.5)[3] < 0.1);
        assert!(shade(&f, &tiles, 8.0, 34.0, 0.5)[3] < 0.1);
        // Once the leading end reaches it, the target's plate has swelled out.
        let arrived = Frame { y: 184.0, ..f };
        assert!(shade(&arrived, &tiles, 8.0, 184.0, 0.5)[3] > 0.3);
    }

    #[test]
    fn nothing_lit_is_cut_off_at_the_bands_edges() {
        let tiles = [34.0, 84.0, 134.0, 184.0, 234.0, 284.0, 334.0];
        for (from, to) in [(334.0, 34.0), (34.0, 334.0), (84.0, 34.0)] {
            let mut spring = Spring::at(from);
            for i in 0..80 {
                spring.step(to, if i == 0 { 0.0 } else { 1.0 / 120.0 });
                let f = Frame {
                    tail: spring.tail,
                    source: spring.source,
                    target: spring.target(),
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
        let mut path = vec![0.0];
        while spring.step(200.0, 1.0 / 60.0) {
            path.push(spring.y);
            assert!(path.len() < 60, "unsettled after a second");
        }
        path.push(spring.y);
        assert_eq!(spring, Spring::at(200.0));
        // About 0.4 s, never past the target.
        assert!((22..=28).contains(&path.len()), "{}", path.len());
        assert!(path.iter().all(|&y| (0.0..=200.0).contains(&y)));
        // Off at speed, then ever slower into the tile.
        let steps: Vec<f32> = path.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(steps.windows(2).all(|w| w[1] <= w[0] + 1e-3), "{steps:?}");
        assert!(steps[steps.len() - 1] < steps[0] / 8.0, "{steps:?}");
        // The trailing end waits, then follows behind and meets it at the end.
        let mut spring = Spring::at(0.0);
        let mut tails = vec![];
        while spring.step(200.0, 1.0 / 60.0) {
            assert!(spring.tail <= spring.y, "{} {}", spring.tail, spring.y);
            tails.push(spring.tail);
        }
        assert_eq!(tails[1], 0.0);
        assert!(tails.windows(2).all(|w| w[1] >= w[0]), "{tails:?}");
        assert_eq!(spring.tail, 200.0);
        // A new target mid-flight carries on from there without a jump.
        let mut spring = Spring::at(0.0);
        for _ in 0..5 {
            spring.step(200.0, 1.0 / 60.0);
        }
        let (y, tail) = (spring.y, spring.tail);
        spring.step(300.0, 0.0);
        assert_eq!((spring.y, spring.tail), (y, tail));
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
