//! Decoded frames as 4:2:0 YUV planes (any bit depth, kept in `u16`), and
//! what the helper does to them: turn, crop and scale the planes, then write
//! 8-bit NV12 for the encoder or RGB for the app.
//!
//! SDR keeps its YUV values (only the bit depth and range change), as
//! FFmpeg's `scale,format=yuv420p` did. HDR (PQ or HLG) is tone mapped to SDR
//! BT.709 exactly as the FFmpeg chain the app used: linear light with 203
//! nits as 1.0 (`zscale npl=203`), BT.709 primaries, Hable's curve with a
//! peak of 10 (`tonemap=hable:desat=0`), then the inverse BT.1886 curve (zimg's
//! display-referred BT.709), limited range.

use std::sync::OnceLock;

use rayon::prelude::*;

/// Colour description as ITU-T H.273 codes (shared by HEVC, AV1 and HEIF).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color {
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
    pub full_range: bool,
}

pub const PQ: u8 = 16;
pub const HLG: u8 = 18;

impl Color {
    pub fn hdr(self) -> bool {
        matches!(self.transfer, PQ | HLG)
    }

    pub fn display_p3(self) -> bool {
        self.primaries == 12
    }

    /// (Kr, Kb). Unspecified is BT.601, as FFmpeg's swscale assumes.
    fn coefficients(self) -> (f32, f32) {
        match self.matrix {
            1 => (0.2126, 0.0722),
            9 | 10 => (0.2627, 0.0593),
            4 => (0.30, 0.11),
            7 => (0.212, 0.087),
            _ => (0.299, 0.114),
        }
    }
}

/// How a decoder lays out chroma.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Mono,
    Yuv420,
    Yuv422,
    Yuv444,
}

/// One decoder plane: `stride` bytes per row, samples one byte each, or two
/// (little endian) when `wide`.
pub struct Plane<'a> {
    pub data: &'a [u8],
    pub stride: usize,
    pub wide: bool,
}

impl Plane<'_> {
    fn sample(&self, x: usize, y: usize) -> u16 {
        if self.wide {
            let at = y * self.stride + x * 2;
            u16::from_le_bytes([self.data[at], self.data[at + 1]])
        } else {
            u16::from(self.data[y * self.stride + x])
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub depth: u8,
    pub y: Vec<u16>,
    /// Chroma planes, `chroma(width)` by `chroma(height)`.
    pub u: Vec<u16>,
    pub v: Vec<u16>,
    pub color: Color,
    /// Presentation time in 100 ns units.
    pub pts: i64,
}

pub fn chroma(size: usize) -> usize {
    size.div_ceil(2)
}

impl Frame {
    /// A frame of the given size filled with black.
    pub fn black(width: usize, height: usize, depth: u8, color: Color) -> Self {
        let mid = 1 << (depth - 1);
        let black = if color.full_range {
            0
        } else {
            16 << (depth - 8)
        };
        let chroma_len = chroma(width) * chroma(height);
        Self {
            width,
            height,
            depth,
            y: vec![black; width * height],
            u: vec![mid; chroma_len],
            v: vec![mid; chroma_len],
            color,
            pts: 0,
        }
    }

    /// Copies a decoder's planes, bringing 4:2:2 and 4:4:4 chroma to 4:2:0
    /// (averaging) and giving monochrome neutral chroma.
    pub fn from_planes(
        width: usize,
        height: usize,
        depth: u8,
        layout: Layout,
        planes: [Plane; 3],
        color: Color,
        pts: i64,
    ) -> Self {
        let [luma, cb, cr] = planes;
        let mut frame = Self::black(width, height, depth, color);
        frame.pts = pts;
        frame
            .y
            .par_chunks_mut(width)
            .enumerate()
            .for_each(|(row, out)| {
                for (x, value) in out.iter_mut().enumerate() {
                    *value = luma.sample(x, row);
                }
            });
        let (cw, ch) = (chroma(width), chroma(height));
        let read = |plane: &Plane, out: &mut [u16]| {
            out.par_chunks_mut(cw).enumerate().for_each(|(row, out)| {
                for (x, value) in out.iter_mut().enumerate() {
                    *value = match layout {
                        Layout::Mono => return,
                        Layout::Yuv420 => plane.sample(x, row),
                        Layout::Yuv422 => {
                            let below = (row * 2 + 1).min(height - 1);
                            (plane.sample(x, row * 2) + plane.sample(x, below)).div_ceil(2)
                        }
                        Layout::Yuv444 => {
                            let right = (x * 2 + 1).min(width - 1);
                            let below = (row * 2 + 1).min(height - 1);
                            let sum = u32::from(plane.sample(x * 2, row * 2))
                                + u32::from(plane.sample(right, row * 2))
                                + u32::from(plane.sample(x * 2, below))
                                + u32::from(plane.sample(right, below));
                            sum.div_ceil(4) as u16
                        }
                    };
                }
            });
        };
        if layout != Layout::Mono && ch > 0 {
            read(&cb, &mut frame.u);
            read(&cr, &mut frame.v);
        }
        frame
    }

    /// A semi-planar picture, as GPU decoders make: NV12 (8-bit) or P010
    /// (`wide`: 16-bit samples, 10 significant high bits). A luma plane,
    /// then interleaved Cb/Cr at half size, with their `strides` in bytes.
    #[allow(clippy::too_many_arguments)]
    pub fn from_semi_planar(
        width: usize,
        height: usize,
        wide: bool,
        luma: &[u8],
        chroma_plane: &[u8],
        [stride, chroma_stride]: [usize; 2],
        color: Color,
        pts: i64,
    ) -> Option<Self> {
        let (cw, ch) = (chroma(width), chroma(height));
        let bytes = if wide { 2 } else { 1 };
        if luma.len() < stride * (height - 1) + width * bytes
            || chroma_plane.len() < chroma_stride * (ch - 1) + cw * 2 * bytes
        {
            return None;
        }
        let read = |line: &[u8], x: usize| -> u16 {
            if wide {
                u16::from_le_bytes([line[x * 2], line[x * 2 + 1]]) >> 6
            } else {
                u16::from(line[x])
            }
        };
        let mut frame = Self::black(width, height, if wide { 10 } else { 8 }, color);
        frame.pts = pts;
        frame
            .y
            .par_chunks_mut(width)
            .enumerate()
            .for_each(|(row, out)| {
                let line = &luma[row * stride..];
                for (x, value) in out.iter_mut().enumerate() {
                    *value = read(line, x);
                }
            });
        for row in 0..ch {
            let line = &chroma_plane[row * chroma_stride..];
            for x in 0..cw {
                frame.u[row * cw + x] = read(line, x * 2);
                frame.v[row * cw + x] = read(line, x * 2 + 1);
            }
        }
        Some(frame)
    }

    /// Turned clockwise by 90, 180 or 270 degrees.
    pub fn rotate(&self, clockwise: u16) -> Self {
        let clockwise = clockwise % 360;
        if clockwise == 0 {
            return self.clone();
        }
        let (width, height) = if clockwise == 180 {
            (self.width, self.height)
        } else {
            (self.height, self.width)
        };
        let (cw, ch) = (chroma(self.width), chroma(self.height));
        Self {
            width,
            height,
            depth: self.depth,
            y: rotate_plane(&self.y, self.width, self.height, clockwise),
            u: rotate_plane(&self.u, cw, ch, clockwise),
            v: rotate_plane(&self.v, cw, ch, clockwise),
            color: self.color,
            pts: self.pts,
        }
    }

    /// Flipped left to right (`horizontal`) or top to bottom.
    pub fn mirror(&self, horizontal: bool) -> Self {
        let flip = |plane: &[u16], width: usize| -> Vec<u16> {
            if horizontal {
                let mut out = plane.to_vec();
                out.chunks_mut(width).for_each(<[u16]>::reverse);
                out
            } else {
                plane.chunks(width).rev().flatten().copied().collect()
            }
        };
        let cw = chroma(self.width);
        Self {
            y: flip(&self.y, self.width),
            u: flip(&self.u, cw),
            v: flip(&self.v, cw),
            ..self.clone()
        }
    }

    /// Copies `tile` with its top-left corner at (`left`, `top`) (even),
    /// clipped to this frame.
    pub fn paste(&mut self, tile: &Frame, left: usize, top: usize) {
        fn copy(
            into: &mut [u16],
            size: (usize, usize),
            from: &[u16],
            from_size: (usize, usize),
            at: (usize, usize),
        ) {
            let ((stride, rows), (from_stride, from_rows), (left, top)) = (size, from_size, at);
            if left >= stride || top >= rows {
                return;
            }
            let width = from_stride.min(stride - left);
            for row in 0..from_rows.min(rows - top) {
                let start = (top + row) * stride + left;
                into[start..start + width]
                    .copy_from_slice(&from[row * from_stride..row * from_stride + width]);
            }
        }
        let luma = (self.width, self.height);
        copy(
            &mut self.y,
            luma,
            &tile.y,
            (tile.width, tile.height),
            (left, top),
        );
        let planes = (chroma(self.width), chroma(self.height));
        let tile_planes = (chroma(tile.width), chroma(tile.height));
        copy(
            &mut self.u,
            planes,
            &tile.u,
            tile_planes,
            (left / 2, top / 2),
        );
        copy(
            &mut self.v,
            planes,
            &tile.v,
            tile_planes,
            (left / 2, top / 2),
        );
    }

    /// The `width`×`height` region at (`left`, `top`), clamped to the frame.
    pub fn crop(&self, left: usize, top: usize, width: usize, height: usize) -> Self {
        let left = left.min(self.width.saturating_sub(1));
        let top = top.min(self.height.saturating_sub(1));
        let width = width.clamp(1, self.width - left);
        let height = height.clamp(1, self.height - top);
        if (left, top, width, height) == (0, 0, self.width, self.height) {
            return self.clone();
        }
        let cut = |plane: &[u16], stride: usize, rows: usize, left, top, width, height| {
            let width = usize::min(width, stride - left);
            let height = usize::min(height, rows - top);
            let mut out = Vec::with_capacity(width * height);
            for row in top..top + height {
                out.extend_from_slice(&plane[row * stride + left..row * stride + left + width]);
            }
            out
        };
        let (cw, ch) = (chroma(self.width), chroma(self.height));
        let (out_cw, out_ch) = (chroma(width), chroma(height));
        let pad = |mut plane: Vec<u16>, have_w: usize, have_h: usize| {
            // An odd left/top edge can leave one chroma column or row short.
            if have_w == out_cw && have_h == out_ch {
                return plane;
            }
            let mut padded = Vec::with_capacity(out_cw * out_ch);
            for row in 0..out_ch {
                let source = row.min(have_h - 1) * have_w;
                for x in 0..out_cw {
                    padded.push(plane[source + x.min(have_w - 1)]);
                }
            }
            plane.clear();
            padded
        };
        let (cl, ct) = (left / 2, top / 2);
        let have_w = out_cw.min(cw - cl);
        let have_h = out_ch.min(ch - ct);
        Self {
            width,
            height,
            depth: self.depth,
            y: cut(&self.y, self.width, self.height, left, top, width, height),
            u: pad(cut(&self.u, cw, ch, cl, ct, out_cw, out_ch), have_w, have_h),
            v: pad(cut(&self.v, cw, ch, cl, ct, out_cw, out_ch), have_w, have_h),
            color: self.color,
            pts: self.pts,
        }
    }

    /// Resized to `width`×`height` (each plane separately, in YUV, as
    /// swscale and zimg do).
    pub fn scale(&self, width: usize, height: usize, kernel: Kernel) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        if (width, height) == (self.width, self.height) {
            return self.clone();
        }
        let (cw, ch) = (chroma(self.width), chroma(self.height));
        Self {
            width,
            height,
            depth: self.depth,
            y: resample(&self.y, self.width, self.height, width, height, kernel),
            u: resample(&self.u, cw, ch, chroma(width), chroma(height), kernel),
            v: resample(&self.v, cw, ch, chroma(width), chroma(height), kernel),
            color: self.color,
            pts: self.pts,
        }
    }

    /// 8-bit NV12 (limited range), for the H.264 encoder. HDR is tone mapped.
    /// Needs an even width and height.
    pub fn to_nv12(&self) -> Vec<u8> {
        let (width, height) = (self.width, self.height);
        let mut out = vec![0_u8; width * height * 3 / 2];
        let (luma, chroma_out) = out.split_at_mut(width * height);
        let cw = chroma(width);
        if self.color.hdr() {
            luma.par_chunks_mut(width * 2)
                .zip(chroma_out.par_chunks_mut(cw * 2))
                .enumerate()
                .for_each(|(pair, (rows, uv))| {
                    let lines = [self.rgb_row(pair * 2), self.rgb_row(pair * 2 + 1)];
                    for cx in 0..width / 2 {
                        let mut sum = [0.0_f32; 3];
                        for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                            let x = cx * 2 + dx;
                            let rgb = [0, 1, 2].map(|channel| lines[dy][channel][x]);
                            rows[dy * width + x] = limited_luma(rgb);
                            for channel in 0..3 {
                                sum[channel] += rgb[channel];
                            }
                        }
                        let [u, v] = limited_chroma(sum.map(|value| value / 4.0));
                        uv[cx * 2] = u;
                        uv[cx * 2 + 1] = v;
                    }
                });
            return out;
        }
        let depth = u32::from(self.depth);
        let full = self.color.full_range;
        let max = ((1_u32 << depth) - 1) as f32;
        let y8 = |value: u16| -> u8 {
            if full {
                (f32::from(value) * 219.0 / max + 16.0).round() as u8
            } else {
                to_8bit(value, depth)
            }
        };
        let c8 = |value: u16| -> u8 {
            if full {
                let mid = (1_u32 << (depth - 1)) as f32;
                ((f32::from(value) - mid) * 224.0 / max + 128.0)
                    .round()
                    .clamp(0.0, 255.0) as u8
            } else {
                to_8bit(value, depth)
            }
        };
        luma.par_iter_mut()
            .zip(self.y.par_iter())
            .for_each(|(out, value)| *out = y8(*value));
        chroma_out
            .par_chunks_mut(2)
            .zip(self.u.par_iter().zip(self.v.par_iter()))
            .for_each(|(out, (u, v))| {
                out[0] = c8(*u);
                out[1] = c8(*v);
            });
        out
    }

    /// Packed 8-bit RGB in `order` (`[2, 1, 0, 3]` for BGRA, `[0, 1, 2]` for
    /// RGB), alpha opaque. HDR is tone mapped like [`Self::to_nv12`].
    pub fn to_rgb(&self, order: &[usize]) -> Vec<u8> {
        let bytes = order.len();
        let mut out = vec![255_u8; self.width * self.height * bytes];
        out.par_chunks_mut(self.width * bytes)
            .enumerate()
            .for_each(|(y, row)| {
                let rgb = self.rgb_row(y);
                for (x, pixel) in row.chunks_exact_mut(bytes).enumerate() {
                    for (channel, slot) in order.iter().enumerate().take(3) {
                        // Rounds to 0–255 (`as` saturates) without a call
                        // to `round`.
                        pixel[*slot] = (rgb[channel][x] * 255.0 + 0.5) as u8;
                    }
                }
            });
        out
    }

    /// Row `y` as R', G' and B' (0–1) through the frame's own matrix, tone
    /// mapped to SDR BT.709 when HDR. Chroma is interpolated bilinearly
    /// (sited left horizontally and centred vertically, the
    /// MPEG-2/H.264/HEVC default, as swscale assumes). Whole rows at a time,
    /// with the matrix and range folded into a few constants, keep the
    /// player fast.
    fn rgb_row(&self, y: usize) -> [Vec<f32>; 3] {
        let width = self.width;
        let depth = i32::from(self.depth);
        let (luma_scale, luma_offset, chroma_scale, chroma_offset) = if self.color.full_range {
            let max = ((1_i32 << depth) - 1) as f32;
            let mid = (1_i32 << (depth - 1)) as f32;
            (1.0 / max, 0.0, 1.0 / max, -mid / max)
        } else {
            let scale = (1_i32 << (depth - 8)) as f32;
            (
                1.0 / (219.0 * scale),
                -16.0 / 219.0,
                1.0 / (224.0 * scale),
                -128.0 / 224.0,
            )
        };
        let (kr, kb) = self.color.coefficients();
        let kg = 1.0 - kr - kb;
        let (red_cr, blue_cb) = (2.0 * (1.0 - kr), 2.0 * (1.0 - kb));
        let (green_cb, green_cr) = (-kb * blue_cb / kg, -kr * red_cr / kg);
        let (cw, ch) = (chroma(width), chroma(self.height));
        let cy = ((y as f32 + 0.5) / 2.0 - 0.5).max(0.0);
        let (y0, fy) = (cy as usize, cy.fract());
        let y1 = (y0 + 1).min(ch - 1);
        let blend = |plane: &[u16]| -> Vec<f32> {
            plane[y0 * cw..(y0 + 1) * cw]
                .iter()
                .zip(&plane[y1 * cw..(y1 + 1) * cw])
                .map(|(top, bottom)| {
                    let value = f32::from(*top) * (1.0 - fy) + f32::from(*bottom) * fy;
                    value * chroma_scale + chroma_offset
                })
                .collect()
        };
        let (cbs, crs) = (blend(&self.u), blend(&self.v));
        let mut rgb = [vec![0.0; width], vec![0.0; width], vec![0.0; width]];
        let [red, green, blue] = &mut rgb;
        let luma = &self.y[y * width..(y + 1) * width];
        for (x, value) in luma.iter().enumerate() {
            // Chroma sits on even columns: odd ones take the mean.
            let (left, right) = (x / 2, (x / 2 + (x & 1)).min(cw - 1));
            let cb = (cbs[left] + cbs[right]) * 0.5;
            let cr = (crs[left] + crs[right]) * 0.5;
            let luma = f32::from(*value) * luma_scale + luma_offset;
            red[x] = luma + red_cr * cr;
            green[x] = luma + green_cb * cb + green_cr * cr;
            blue[x] = luma + blue_cb * cb;
        }
        if self.color.hdr() {
            Tonemap::get().map_row(self.color, &mut rgb);
        }
        rgb
    }
}

fn to_8bit(value: u16, depth: u32) -> u8 {
    if depth <= 8 {
        return value.min(255) as u8;
    }
    let shift = depth - 8;
    ((u32::from(value) + (1 << (shift - 1))) >> shift).min(255) as u8
}

/// BT.709 limited-range Y' from R'G'B'.
fn limited_luma([r, g, b]: [f32; 3]) -> u8 {
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    (luma * 219.0 + 16.0).round().clamp(16.0, 235.0) as u8
}

/// BT.709 limited-range Cb, Cr from R'G'B'.
fn limited_chroma([r, g, b]: [f32; 3]) -> [u8; 2] {
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let cb = (b - luma) / 1.8556;
    let cr = (r - luma) / 1.5748;
    [cb, cr].map(|value| (value * 224.0 + 128.0).round().clamp(16.0, 240.0) as u8)
}

fn rotate_plane(source: &[u16], width: usize, height: usize, clockwise: u16) -> Vec<u16> {
    let mut out = vec![0; source.len()];
    if clockwise == 180 {
        out.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
            for (x, value) in row.iter_mut().enumerate() {
                *value = source[(height - 1 - y) * width + (width - 1 - x)];
            }
        });
        return out;
    }
    // A quarter turn makes source columns into rows. Bands of output rows
    // read a short contiguous run of each source row in turn, instead of
    // striding down a whole column per output row.
    const BAND: usize = 16;
    out.par_chunks_mut(height * BAND)
        .enumerate()
        .for_each(|(band, rows)| {
            let top = band * BAND;
            let lines = rows.len() / height;
            for x in 0..height {
                let line = if clockwise == 90 { height - 1 - x } else { x };
                let at = line * width;
                for dy in 0..lines {
                    let column = if clockwise == 90 {
                        top + dy
                    } else {
                        width - 1 - top - dy
                    };
                    rows[dy * height + x] = source[at + column];
                }
            }
        });
    out
}

/// Resampling filters: bilinear (the player, like its `flags=bilinear`) and
/// bicubic (compression and posters, like `flags=bicubic`). Both widen when
/// shrinking, so downscaled frames do not alias.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kernel {
    Bilinear,
    Bicubic,
}

impl Kernel {
    fn radius(self) -> f32 {
        match self {
            Kernel::Bilinear => 1.0,
            Kernel::Bicubic => 2.0,
        }
    }

    fn weight(self, x: f32) -> f32 {
        let x = x.abs();
        match self {
            Kernel::Bilinear => (1.0 - x).max(0.0),
            Kernel::Bicubic => {
                // Catmull-Rom (a = -0.5).
                if x < 1.0 {
                    1.5 * x * x * x - 2.5 * x * x + 1.0
                } else if x < 2.0 {
                    -0.5 * x * x * x + 2.5 * x * x - 4.0 * x + 2.0
                } else {
                    0.0
                }
            }
        }
    }
}

/// Each output position's normalized weights over `count` source samples
/// from `first[out]`: one table of `count` weights per position, zero where
/// a position needs fewer, so the inner loops have a fixed length.
struct Taps {
    count: usize,
    first: Vec<usize>,
    weights: Vec<f32>,
}

fn weights(source: usize, target: usize, kernel: Kernel) -> Taps {
    let ratio = source as f32 / target as f32;
    let widen = ratio.max(1.0);
    let support = kernel.radius() * widen;
    let count = ((2.0 * support).floor() as usize + 1).min(source);
    let mut taps = Taps {
        count,
        first: Vec::with_capacity(target),
        weights: vec![0.0; target * count],
    };
    for out in 0..target {
        let center = (out as f32 + 0.5) * ratio - 0.5;
        let first = ((center - support).ceil().max(0.0) as usize).min(source - 1);
        let last = ((center + support).floor().max(0.0) as usize).clamp(first, source - 1);
        let mut row: Vec<f32> = (first..=last)
            .map(|at| kernel.weight((at as f32 - center) / widen))
            .collect();
        let total: f32 = row.iter().sum();
        if total.abs() > f32::EPSILON {
            row.iter_mut().for_each(|weight| *weight /= total);
        } else {
            row = vec![1.0];
        }
        let start = first.min(source - count);
        let slot = &mut taps.weights[out * count..(out + 1) * count];
        slot[first - start..first - start + row.len()].copy_from_slice(&row);
        taps.first.push(start);
    }
    taps
}

fn resample(
    source: &[u16],
    width: usize,
    height: usize,
    target_width: usize,
    target_height: usize,
    kernel: Kernel,
) -> Vec<u16> {
    let columns = weights(width, target_width, kernel);
    let rows = weights(height, target_height, kernel);
    // Ringing never goes past the source's own range; bilinear weights are
    // never negative, so only bicubic rings.
    let max = match kernel {
        Kernel::Bicubic => f32::from(source.par_iter().copied().max().unwrap_or(0)).max(1.0),
        Kernel::Bilinear => f32::from(u16::MAX),
    };
    // Each output row resamples vertically first, over whole contiguous
    // source rows (which vectorizes), then horizontally over just that row,
    // so the slower horizontal pass runs on output rows only.
    let mut out = vec![0_u16; target_width * target_height];
    out.par_chunks_mut(target_width)
        .zip(rows.first.par_iter())
        .zip(rows.weights.par_chunks_exact(rows.count))
        .for_each_init(
            || vec![0.0_f32; width],
            |tall, ((row, first), taps)| {
                tall.fill(0.0);
                for (tap, weight) in taps.iter().enumerate() {
                    if *weight == 0.0 {
                        continue;
                    }
                    let line = &source[(first + tap) * width..(first + tap + 1) * width];
                    for (sum, sample) in tall.iter_mut().zip(line) {
                        *sum += f32::from(*sample) * weight;
                    }
                }
                let count = columns.count;
                for ((value, first), taps) in row
                    .iter_mut()
                    .zip(&columns.first)
                    .zip(columns.weights.chunks_exact(count))
                {
                    let sum: f32 = tall[*first..*first + count]
                        .iter()
                        .zip(taps)
                        .map(|(sample, weight)| sample * weight)
                        .sum();
                    // Rounds; `as` takes negatives to 0.
                    *value = (sum + 0.5).min(max) as u16;
                }
            },
        );
    out
}

const LUT_STEPS: usize = 4096;
/// The tone mapper's signal peak (FFmpeg's fallback for frames without light
/// level metadata, which phones do not write) and reference white in nits.
const PEAK: f32 = 10.0;
const REFERENCE_WHITE: f32 = 203.0;

/// The HDR to SDR chain's lookup tables.
struct Tonemap {
    pq: Vec<f32>,
    hlg: Vec<f32>,
    bt709: Vec<f32>,
    /// `hable(PEAK)`, the curve's white.
    white: f32,
}

impl Tonemap {
    fn get() -> &'static Tonemap {
        static TONEMAP: OnceLock<Tonemap> = OnceLock::new();
        TONEMAP.get_or_init(|| {
            let table = |curve: &dyn Fn(f32) -> f32| {
                (0..=LUT_STEPS)
                    .map(|step| curve(step as f32 / LUT_STEPS as f32))
                    .collect()
            };
            Tonemap {
                pq: table(&|value| pq_eotf(value) * 10_000.0 / REFERENCE_WHITE),
                hlg: table(&hlg_inverse_oetf),
                bt709: table(&bt709_inverse_eotf),
                white: hable(PEAK),
            }
        })
    }

    fn lookup(table: &[f32], value: f32) -> f32 {
        // Through i32: one instruction, where usize takes several.
        table[(value.clamp(0.0, 1.0) * LUT_STEPS as f32 + 0.5) as i32 as usize]
    }

    /// SDR BT.709 R'G'B' (0–1) for a row of HDR R'G'B' in `color`, in
    /// passes over the row: simple loops the compiler vectorizes, where one
    /// long chain per pixel would leave the processor waiting.
    fn map_row(&self, color: Color, rgb: &mut [Vec<f32>; 3]) {
        let pq = color.transfer == PQ;
        let table = if pq { &self.pq } else { &self.hlg };
        for channel in rgb.iter_mut() {
            channel
                .iter_mut()
                .for_each(|value| *value = Self::lookup(table, *value));
        }
        let matrix = match color.primaries {
            1 => None,
            12 => Some(&P3_TO_709),
            _ => Some(&BT2020_TO_709),
        };
        let [red, green, blue] = rgb;
        for ((r, g), b) in red.iter_mut().zip(green.iter_mut()).zip(blue.iter_mut()) {
            let mut linear = [*r, *g, *b];
            if !pq {
                // HLG: scene light, then the reference OOTF for a 1000-nit
                // display.
                let luminance =
                    (0.2627 * linear[0] + 0.6780 * linear[1] + 0.0593 * linear[2]).max(0.0);
                let gain = luminance.powf(0.2) * 1000.0 / REFERENCE_WHITE;
                linear = linear.map(|value| value * gain);
            }
            if let Some(matrix) = matrix {
                linear = multiply(matrix, linear);
            }
            let peak = linear[0].max(linear[1]).max(linear[2]).max(1e-6);
            let scale = hable(peak) / (self.white * peak);
            [*r, *g, *b] = linear.map(|value| value * scale);
        }
        for channel in rgb.iter_mut() {
            channel
                .iter_mut()
                .for_each(|value| *value = Self::lookup(&self.bt709, *value));
        }
    }
}

const BT2020_TO_709: [[f32; 3]; 3] = [
    [1.660_491, -0.587_641_1, -0.072_849_9],
    [-0.124_550_5, 1.132_899_9, -0.008_349_4],
    [-0.018_150_8, -0.100_578_9, 1.118_729_7],
];

const P3_TO_709: [[f32; 3]; 3] = [
    [1.224_94, -0.224_94, 0.0],
    [-0.042_057, 1.042_057, 0.0],
    [-0.019_638, -0.078_636, 1.098_274],
];

fn multiply(matrix: &[[f32; 3]; 3], [r, g, b]: [f32; 3]) -> [f32; 3] {
    matrix.map(|row| row[0] * r + row[1] * g + row[2] * b)
}

fn hable(x: f32) -> f32 {
    const A: f32 = 0.15;
    const B: f32 = 0.50;
    const C: f32 = 0.10;
    const D: f32 = 0.20;
    const E: f32 = 0.02;
    const F: f32 = 0.30;
    (x * (x * A + C * B) + D * E) / (x * (x * A + B) + D * F) - E / F
}

/// SMPTE ST 2084, 0–1 signal to 0–1 of 10 000 nits.
fn pq_eotf(signal: f32) -> f32 {
    const M1: f32 = 2610.0 / 16384.0;
    const M2: f32 = 2523.0 / 4096.0 * 128.0;
    const C1: f32 = 3424.0 / 4096.0;
    const C2: f32 = 2413.0 / 4096.0 * 32.0;
    const C3: f32 = 2392.0 / 4096.0 * 32.0;
    let power = signal.max(0.0).powf(1.0 / M2);
    ((power - C1).max(0.0) / (C2 - C3 * power)).powf(1.0 / M1)
}

/// ARIB STD-B67 (HLG), 0–1 signal to 0–1 scene light.
fn hlg_inverse_oetf(signal: f32) -> f32 {
    const A: f32 = 0.178_832_77;
    const B: f32 = 0.284_668_92;
    const C: f32 = 0.559_910_7;
    if signal <= 0.5 {
        signal * signal / 3.0
    } else {
        (((signal - C) / A).exp() + B) / 12.0
    }
}

/// zimg's display-referred BT.709: the inverse of the BT.1886 display curve.
fn bt709_inverse_eotf(linear: f32) -> f32 {
    linear.max(0.0).powf(1.0 / 2.4)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 4×2 8-bit limited-range frame whose luma counts up.
    fn counting(width: usize, height: usize) -> Frame {
        let mut frame = Frame::black(width, height, 8, Color::default());
        for (index, value) in frame.y.iter_mut().enumerate() {
            *value = index as u16;
        }
        frame
    }

    #[test]
    fn turns_are_clockwise_and_compose() {
        // 0 1 2
        // 3 4 5
        let frame = counting(3, 2);
        let right = frame.rotate(90);
        assert_eq!((right.width, right.height), (2, 3));
        // Clockwise: the left column, bottom first, becomes the top row.
        assert_eq!(right.y, [3, 0, 4, 1, 5, 2]);
        assert_eq!(frame.rotate(180).y, [5, 4, 3, 2, 1, 0]);
        assert_eq!(frame.rotate(270).y, [2, 5, 1, 4, 0, 3]);
        assert_eq!(right.rotate(270), frame);
        assert_eq!(right.u.len(), chroma(2) * chroma(3));
        assert_eq!(frame.mirror(true).y, [2, 1, 0, 5, 4, 3]);
        assert_eq!(frame.mirror(false).y, [3, 4, 5, 0, 1, 2]);
    }

    #[test]
    fn tiles_paste_clipped() {
        let mut canvas = Frame::black(5, 3, 8, Color::default());
        canvas.paste(&counting(4, 2), 2, 2);
        assert_eq!(&canvas.y[10..], [16, 16, 0, 1, 2]);
        assert_eq!(canvas.u.len(), 6);
    }

    #[test]
    fn crops_keep_chroma_aligned() {
        let frame = counting(6, 4);
        let cropped = frame.crop(2, 2, 4, 2);
        assert_eq!((cropped.width, cropped.height), (4, 2));
        assert_eq!(cropped.y, [14, 15, 16, 17, 20, 21, 22, 23]);
        assert_eq!(cropped.u.len(), 2);
        // Clamped to the frame.
        let edge = frame.crop(5, 3, 10, 10);
        assert_eq!((edge.width, edge.height, edge.y.clone()), (1, 1, vec![23]));
        assert_eq!(edge.u.len(), 1);
    }

    #[test]
    fn scaling_keeps_flat_areas_and_averages_when_shrinking() {
        let mut frame = Frame::black(64, 32, 10, Color::default());
        frame.y.iter_mut().for_each(|value| *value = 500);
        let small = frame.scale(16, 8, Kernel::Bicubic);
        assert!(small.y.iter().all(|value| *value == 500));
        assert_eq!(small.u.len(), 8 * 4);
        // Alternating 0/1000 columns shrink to their average, not to stripes.
        let mut stripes = Frame::black(64, 2, 10, Color::default());
        for (index, value) in stripes.y.iter_mut().enumerate() {
            *value = if index % 2 == 0 { 0 } else { 1000 };
        }
        let half = stripes.scale(16, 2, Kernel::Bilinear);
        // The outermost columns see one side of the pattern only.
        assert!(
            half.y[1..15]
                .iter()
                .all(|value| (480..=520).contains(value)),
            "{:?}",
            half.y
        );
    }

    #[test]
    fn sdr_keeps_its_values_and_full_range_becomes_limited() {
        let mut frame = Frame::black(2, 2, 10, Color::default());
        frame.y = vec![64, 940, 512, 513];
        let nv12 = frame.to_nv12();
        assert_eq!(&nv12[..4], [16, 235, 128, 128]);
        assert_eq!(&nv12[4..], [128, 128]);
        let mut full = Frame::black(
            2,
            2,
            8,
            Color {
                full_range: true,
                ..Color::default()
            },
        );
        full.y = vec![0, 255, 0, 255];
        full.u = vec![255];
        assert_eq!(&full.to_nv12()[..2], [16, 235]);
        assert_eq!(full.to_nv12()[4], 240);
    }

    #[test]
    fn semi_planar_frames_read_their_stride_and_p010_bits() {
        // 2x2 NV12 with 4 bytes of padding per row.
        let luma = [10, 20, 0, 0, 30, 40, 0, 0];
        let chroma = [100, 200, 0, 0];
        let frame =
            Frame::from_semi_planar(2, 2, false, &luma, &chroma, [4, 4], Color::default(), 7)
                .unwrap();
        assert_eq!(
            (frame.y.clone(), frame.u.clone(), frame.v.clone()),
            (vec![10, 20, 30, 40], vec![100], vec![200])
        );
        // P010: 940 << 6 in the high bits.
        let word = (940_u16 << 6).to_le_bytes();
        let luma = [word, word, word, word].concat();
        let chroma = [(512_u16 << 6).to_le_bytes(), (512_u16 << 6).to_le_bytes()].concat();
        let frame =
            Frame::from_semi_planar(2, 2, true, &luma, &chroma, [4, 4], Color::default(), 0)
                .unwrap();
        assert_eq!((frame.depth, frame.y[3], frame.u[0]), (10, 940, 512));
        assert!(
            Frame::from_semi_planar(
                2,
                2,
                false,
                &luma[..3],
                &chroma,
                [4, 4],
                Color::default(),
                0
            )
            .is_none()
        );
    }

    #[test]
    fn rgb_uses_the_frame_matrix() {
        // BT.709 limited red: Y 63, Cb 102, Cr 240.
        let mut frame = Frame::black(
            2,
            2,
            8,
            Color {
                matrix: 1,
                ..Color::default()
            },
        );
        frame.y = vec![63; 4];
        frame.u = vec![102];
        frame.v = vec![240];
        let rgb = frame.to_rgb(&[0, 1, 2]);
        assert!(
            rgb[0] >= 253 && rgb[1] <= 2 && rgb[2] <= 2,
            "{:?}",
            &rgb[..3]
        );
        let bgra = frame.to_rgb(&[2, 1, 0, 3]);
        assert!(bgra[2] >= 253 && bgra[0] <= 2 && bgra[3] == 255);
    }

    #[test]
    fn hdr_maps_like_the_ffmpeg_chain() {
        // FFmpeg 7.1 on uniform 10-bit BT.2020 frames through the app's old
        // chain (zscale npl=203, tonemap=hable:desat=0, zscale t=bt709),
        // read back as 8-bit BT.709 limited Y'.
        let hdr = |transfer, luma| {
            let mut frame = Frame::black(
                2,
                2,
                10,
                Color {
                    primaries: 9,
                    transfer,
                    matrix: 9,
                    full_range: false,
                },
            );
            frame.y = vec![luma; 4];
            frame.to_nv12()[0]
        };
        for (transfer, luma, expected) in [
            (HLG, 64, 16),
            (HLG, 300, 61),
            (HLG, 504, 98),
            (HLG, 721, 151),
            (HLG, 940, 215),
            (PQ, 64, 16),
            (PQ, 300, 52),
            (PQ, 504, 120),
            (PQ, 721, 215),
        ] {
            let got = hdr(transfer, luma);
            assert!(
                got.abs_diff(expected) <= 1,
                "{transfer} {luma}: {got} != {expected}"
            );
        }
        // Beyond the peak FFmpeg overshoots to 255; limited range stops at 235.
        assert_eq!(hdr(PQ, 940), 235);
    }
}
