//! 48 kHz DPDFNet streaming STFT/ISTFT, ported from the shipped web dsp.js.
//! Uses a 480-point single-precision real-to-complex Stockham FFT (N = 960 =
//! 2 * 5 * 3 * 4 * 4 * 2) with specialized butterflies for low CPU overhead.
//! Inference runs off the audio callback; each capture owns fresh state/OLA.

use std::sync::OnceLock;

const N: usize = 960;
const M: usize = N / 2; // 480 complex points for the N-point real FFT
pub const HOP: usize = 480;
const BINS: usize = 481;
const INV_M: f32 = 1.0 / M as f32;

// Radix-5 constants: cos(2*pi/5), sin(2*pi/5), cos(4*pi/5), sin(4*pi/5)
const C5_1: f32 = 0.309_016_994_374_947_45;
const S5_1: f32 = 0.951_056_516_295_153_5;
const C5_2: f32 = -0.809_016_994_374_947_5;
const S5_2: f32 = 0.587_785_252_292_473_1;
// Radix-3 constant: sqrt(3) / 2
const S3: f32 = 0.866_025_403_784_438_6;

struct RealFftTables {
    /// Forward radix-3 twiddles for l=5: [w1_re, w1_im, w2_re, w2_im] per k.
    fwd_r3: [[f32; 4]; 5],
    inv_r3: [[f32; 4]; 5],
    /// Radix-4 twiddles for l=15 and l=60: [w1_re, w1_im, w2_re, w2_im, w3_re, w3_im].
    fwd_r4_15: [[f32; 6]; 15],
    inv_r4_15: [[f32; 6]; 15],
    fwd_r4_60: [[f32; 6]; 60],
    inv_r4_60: [[f32; 6]; 60],
    /// Radix-2 twiddles for l=240: [w_re, w_im].
    fwd_r2_240: [[f32; 2]; 240],
    inv_r2_240: [[f32; 2]; 240],
    /// Real-FFT unpack/pack twiddles W_960^k = (cos(2*pi*k/960), -sin(2*pi*k/960)) for k=0..240.
    real_twiddles: [[f32; 2]; M / 2],
    /// Vorbis analysis/synthesis window.
    window: [f32; N],
    /// Synthesis window scaled by 1/M for the inverse real FFT.
    inv_window: [f32; N],
}

impl RealFftTables {
    fn get() -> &'static Self {
        static TABLES: OnceLock<RealFftTables> = OnceLock::new();
        TABLES.get_or_init(Self::build)
    }

    fn build() -> Self {
        let tw = |angle: f64| (angle.cos() as f32, angle.sin() as f32);
        let build_r3 = |sign: f64| -> [[f32; 4]; 5] {
            std::array::from_fn(|k| {
                let base = sign * std::f64::consts::TAU * k as f64 / 15.0;
                let (w1r, w1i) = tw(base);
                let (w2r, w2i) = tw(base * 2.0);
                [w1r, w1i, w2r, w2i]
            })
        };
        let build_r4_15 = |sign: f64| -> [[f32; 6]; 15] {
            std::array::from_fn(|k| {
                let base = sign * std::f64::consts::TAU * k as f64 / 60.0;
                let (w1r, w1i) = tw(base);
                let (w2r, w2i) = tw(base * 2.0);
                let (w3r, w3i) = tw(base * 3.0);
                [w1r, w1i, w2r, w2i, w3r, w3i]
            })
        };
        let build_r4_60 = |sign: f64| -> [[f32; 6]; 60] {
            std::array::from_fn(|k| {
                let base = sign * std::f64::consts::TAU * k as f64 / 240.0;
                let (w1r, w1i) = tw(base);
                let (w2r, w2i) = tw(base * 2.0);
                let (w3r, w3i) = tw(base * 3.0);
                [w1r, w1i, w2r, w2i, w3r, w3i]
            })
        };
        let build_r2_240 = |sign: f64| -> [[f32; 2]; 240] {
            std::array::from_fn(|k| {
                let angle = sign * std::f64::consts::TAU * k as f64 / 480.0;
                let (wr, wi) = tw(angle);
                [wr, wi]
            })
        };
        let real_twiddles = std::array::from_fn(|k| {
            let angle = -std::f64::consts::TAU * k as f64 / N as f64;
            let (wr, wi) = tw(angle);
            [wr, wi]
        });
        let window: [f32; N] = std::array::from_fn(|i| {
            let sine = (std::f64::consts::PI * (i as f64 + 0.5) / N as f64).sin();
            (std::f64::consts::FRAC_PI_2 * sine * sine).sin() as f32
        });
        let inv_window = std::array::from_fn(|i| window[i] * INV_M);
        Self {
            fwd_r3: build_r3(-1.0),
            inv_r3: build_r3(1.0),
            fwd_r4_15: build_r4_15(-1.0),
            inv_r4_15: build_r4_15(1.0),
            fwd_r4_60: build_r4_60(-1.0),
            inv_r4_60: build_r4_60(1.0),
            fwd_r2_240: build_r2_240(-1.0),
            inv_r2_240: build_r2_240(1.0),
            real_twiddles,
            window,
            inv_window,
        }
    }
}

#[inline(always)]
fn cmul(ar: f32, ai: f32, br: f32, bi: f32) -> (f32, f32) {
    (ar * br - ai * bi, ar * bi + ai * br)
}

/// Stage 1: radix-5, l=1, s_count=96 (no twiddle factors).
#[inline]
fn stage_r5(src: &[[f32; 2]; M], dst: &mut [[f32; 2]; M], inverse: bool) {
    let s1 = if inverse { S5_1 } else { -S5_1 };
    let s2 = if inverse { S5_2 } else { -S5_2 };
    for g in 0..96 {
        let [x0r, x0i] = src[g];
        let [x1r, x1i] = src[g + 96];
        let [x2r, x2i] = src[g + 192];
        let [x3r, x3i] = src[g + 288];
        let [x4r, x4i] = src[g + 384];

        let t1r = x1r + x4r;
        let t1i = x1i + x4i;
        let t2r = x2r + x3r;
        let t2i = x2i + x3i;
        let t3r = x1r - x4r;
        let t3i = x1i - x4i;
        let t4r = x2r - x3r;
        let t4i = x2i - x3i;

        let m1r = x0r + C5_1 * t1r + C5_2 * t2r;
        let m1i = x0i + C5_1 * t1i + C5_2 * t2i;
        let m2r = x0r + C5_2 * t1r + C5_1 * t2r;
        let m2i = x0i + C5_2 * t1i + C5_1 * t2i;

        let n1r = s1 * t3r + s2 * t4r;
        let n1i = s1 * t3i + s2 * t4i;
        let n2r = s2 * t3r - s1 * t4r;
        let n2i = s2 * t3i - s1 * t4i;

        let o = g * 5;
        dst[o] = [x0r + t1r + t2r, x0i + t1i + t2i];
        dst[o + 1] = [m1r - n1i, m1i + n1r];
        dst[o + 4] = [m1r + n1i, m1i - n1r];
        dst[o + 2] = [m2r - n2i, m2i + n2r];
        dst[o + 3] = [m2r + n2i, m2i - n2r];
    }
}

/// Stage 2: radix-3, l=5, s_count=32.
#[inline]
fn stage_r3(src: &[[f32; 2]; M], dst: &mut [[f32; 2]; M], tw: &[[f32; 4]; 5], inverse: bool) {
    let s3 = if inverse { S3 } else { -S3 };
    for g in 0..32 {
        let s0 = g * 5;
        let s1 = (g + 32) * 5;
        let s2 = (g + 64) * 5;
        let d0 = g * 15;
        for (k, &[w1r, w1i, w2r, w2i]) in tw.iter().enumerate() {
            let [x0r, x0i] = src[s0 + k];
            let [r1, i1] = src[s1 + k];
            let [r2, i2] = src[s2 + k];
            let (x1r, x1i) = cmul(r1, i1, w1r, w1i);
            let (x2r, x2i) = cmul(r2, i2, w2r, w2i);

            let t1r = x1r + x2r;
            let t1i = x1i + x2i;
            let t2r = (x1r - x2r) * s3;
            let t2i = (x1i - x2i) * s3;

            let mr = x0r - 0.5 * t1r;
            let mi = x0i - 0.5 * t1i;

            dst[d0 + k] = [x0r + t1r, x0i + t1i];
            dst[d0 + k + 5] = [mr - t2i, mi + t2r];
            dst[d0 + k + 10] = [mr + t2i, mi - t2r];
        }
    }
}

/// Stage 3 & 4: radix-4 for arbitrary L (15 or 60).
#[inline]
fn stage_r4<const L: usize>(
    src: &[[f32; 2]; M],
    dst: &mut [[f32; 2]; M],
    tw: &[[f32; 6]; L],
    inverse: bool,
) {
    let next_l = L * 4;
    let s_count = M / next_l;
    for g in 0..s_count {
        let s0 = g * L;
        let s1 = (g + s_count) * L;
        let s2 = (g + 2 * s_count) * L;
        let s3 = (g + 3 * s_count) * L;
        let d0 = g * next_l;
        for (k, &[w1r, w1i, w2r, w2i, w3r, w3i]) in tw.iter().enumerate() {
            let [x0r, x0i] = src[s0 + k];
            let [r1, i1] = src[s1 + k];
            let [r2, i2] = src[s2 + k];
            let [r3, i3] = src[s3 + k];
            let (x1r, x1i) = cmul(r1, i1, w1r, w1i);
            let (x2r, x2i) = cmul(r2, i2, w2r, w2i);
            let (x3r, x3i) = cmul(r3, i3, w3r, w3i);

            let a0r = x0r + x2r;
            let a0i = x0i + x2i;
            let a1r = x0r - x2r;
            let a1i = x0i - x2i;
            let a2r = x1r + x3r;
            let a2i = x1i + x3i;
            let a3r = x1r - x3r;
            let a3i = x1i - x3i;

            dst[d0 + k] = [a0r + a2r, a0i + a2i];
            dst[d0 + k + 2 * L] = [a0r - a2r, a0i - a2i];
            if inverse {
                dst[d0 + k + L] = [a1r - a3i, a1i + a3r];
                dst[d0 + k + 3 * L] = [a1r + a3i, a1i - a3r];
            } else {
                dst[d0 + k + L] = [a1r + a3i, a1i - a3r];
                dst[d0 + k + 3 * L] = [a1r - a3i, a1i + a3r];
            }
        }
    }
}

/// Stage 5: radix-2, l=240, s_count=1.
#[inline]
fn stage_r2_240(src: &[[f32; 2]; M], dst: &mut [[f32; 2]; M], tw: &[[f32; 2]; 240]) {
    for (k, &[wr, wi]) in tw.iter().enumerate() {
        let [ar, ai] = src[k];
        let [br, bi] = src[k + 240];
        let (tr, ti) = cmul(br, bi, wr, wi);
        dst[k] = [ar + tr, ai + ti];
        dst[k + 240] = [ar - tr, ai - ti];
    }
}

/// Executes a 480-point complex FFT. Reads `buf_a` (5 stages: a->b->a->b->a->b),
/// writing the final spectrum into `buf_b`.
fn fft_480(
    tables: &RealFftTables,
    buf_a: &mut [[f32; 2]; M],
    buf_b: &mut [[f32; 2]; M],
    inverse: bool,
) {
    stage_r5(buf_a, buf_b, inverse);
    if inverse {
        stage_r3(buf_b, buf_a, &tables.inv_r3, true);
        stage_r4(buf_a, buf_b, &tables.inv_r4_15, true);
        stage_r4(buf_b, buf_a, &tables.inv_r4_60, true);
        stage_r2_240(buf_a, buf_b, &tables.inv_r2_240);
    } else {
        stage_r3(buf_b, buf_a, &tables.fwd_r3, false);
        stage_r4(buf_a, buf_b, &tables.fwd_r4_15, false);
        stage_r4(buf_b, buf_a, &tables.fwd_r4_60, false);
        stage_r2_240(buf_a, buf_b, &tables.fwd_r2_240);
    }
}

pub struct DpdfnetStream {
    analysis: [f32; N],
    ola: [f32; HOP],
    buf_a: Box<[[f32; 2]; M]>,
    buf_b: Box<[[f32; 2]; M]>,
    spec_in: Vec<f32>,
    spec_out: Vec<f32>,
    state: Vec<f32>,
    next_state: Vec<f32>,
    primed: bool,
}

impl DpdfnetStream {
    pub fn new(initial_state: Vec<f32>) -> Self {
        let _ = RealFftTables::get();
        let state_len = initial_state.len();
        Self {
            analysis: [0.0; N],
            ola: [0.0; HOP],
            buf_a: Box::new([[0.0; 2]; M]),
            buf_b: Box::new([[0.0; 2]; M]),
            spec_in: vec![0.0; BINS * 2],
            spec_out: vec![0.0; BINS * 2],
            state: initial_state,
            next_state: vec![0.0; state_len],
            primed: false,
        }
    }

    /// `run` performs one inference, writing the enhanced complex spectrum into
    /// `spec_out` and next recurrent state into `state_out` with zero per-hop
    /// heap allocations. Invalid output fails closed, never bypasses.
    pub fn process_into(
        &mut self,
        hop: &[f32; HOP],
        run: impl FnOnce(&[f32], &[f32], &mut [f32], &mut [f32]) -> Result<(), String>,
    ) -> Result<[f32; HOP], String> {
        let tables = RealFftTables::get();
        self.analysis.copy_within(HOP.., 0);
        self.analysis[HOP..].copy_from_slice(hop);

        // Pack 960 windowed real samples into 480 complex pairs (even, odd).
        for m in 0..M {
            let i0 = m * 2;
            let i1 = i0 + 1;
            self.buf_a[m] = [
                self.analysis[i0] * tables.window[i0],
                self.analysis[i1] * tables.window[i1],
            ];
        }
        fft_480(tables, &mut self.buf_a, &mut self.buf_b, false);

        // Unpack 480-pt complex spectrum into 481 real-FFT bins.
        let z = &*self.buf_b;
        self.spec_in[0] = z[0][0] + z[0][1];
        self.spec_in[1] = 0.0;
        self.spec_in[M * 2] = z[0][0] - z[0][1];
        self.spec_in[M * 2 + 1] = 0.0;
        self.spec_in[(M / 2) * 2] = z[M / 2][0];
        self.spec_in[(M / 2) * 2 + 1] = -z[M / 2][1];
        for k in 1..(M / 2) {
            let [zr, zi] = z[k];
            let [mr, mi] = z[M - k];
            let er = 0.5 * (zr + mr);
            let ei = 0.5 * (zi - mi);
            let or = 0.5 * (zi + mi);
            let oi = -0.5 * (zr - mr);
            let [wr, wi] = tables.real_twiddles[k];
            let (tr, ti) = cmul(or, oi, wr, wi);
            self.spec_in[k * 2] = er + tr;
            self.spec_in[k * 2 + 1] = ei + ti;
            let mirror = M - k;
            self.spec_in[mirror * 2] = er - tr;
            self.spec_in[mirror * 2 + 1] = -(ei - ti);
        }

        run(
            &self.spec_in,
            &self.state,
            &mut self.spec_out,
            &mut self.next_state,
        )?;
        if !self
            .spec_out
            .iter()
            .chain(&self.next_state)
            .all(|value| value.is_finite())
        {
            return Err("invalid denoiser output".into());
        }
        std::mem::swap(&mut self.state, &mut self.next_state);

        // Pack 481 enhanced bins back into 480 complex inputs for inverse FFT.
        let s = &self.spec_out;
        self.buf_a[0] = [0.5 * (s[0] + s[M * 2]), 0.5 * (s[0] - s[M * 2])];
        self.buf_a[M / 2] = [s[(M / 2) * 2], -s[(M / 2) * 2 + 1]];
        for k in 1..(M / 2) {
            let mirror = M - k;
            let xkr = s[k * 2];
            let xki = s[k * 2 + 1];
            let xmr = s[mirror * 2];
            let xmi = s[mirror * 2 + 1];

            let er = 0.5 * (xkr + xmr);
            let ei = 0.5 * (xki - xmi);
            let dr = 0.5 * (xkr - xmr);
            let di = 0.5 * (xki + xmi);
            // Multiply by conj(W_N^k) = (wr, -wi).
            let [wr, wi] = tables.real_twiddles[k];
            let (or, oi) = cmul(dr, di, wr, -wi);

            // Z[k] = E + i*O = (er - oi, ei + or)
            self.buf_a[k] = [er - oi, ei + or];
            // Z[M - k] = conj(E - i*O) = (er + oi, -(ei - or)) = (er + oi, or - ei)
            self.buf_a[mirror] = [er + oi, or - ei];
        }

        fft_480(tables, &mut self.buf_a, &mut self.buf_b, true);

        // Overlap-add: buf_b[m] holds (M * x[2m], M * x[2m+1]); inv_window already divides by M.
        let mut output = [0.0; HOP];
        let half_m = HOP / 2; // 240 complex pairs = 480 real samples
        for m in 0..half_m {
            let i0 = m * 2;
            let i1 = i0 + 1;
            let [t0, t1] = self.buf_b[m];
            output[i0] = self.ola[i0] + t0 * tables.inv_window[i0];
            output[i1] = self.ola[i1] + t1 * tables.inv_window[i1];

            let [n0, n1] = self.buf_b[m + half_m];
            self.ola[i0] = n0 * tables.inv_window[i0 + HOP];
            self.ola[i1] = n1 * tables.inv_window[i1 + HOP];
        }
        if !self.primed {
            self.primed = true;
            output.fill(0.0);
        }
        if output.iter().all(|sample| sample.is_finite()) {
            Ok(output)
        } else {
            Err("invalid denoiser PCM".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_inference_matches_shipped_javascript_dsp_reference() {
        let mut stream = DpdfnetStream::new(vec![0.0; 90228]);
        let expected = [
            [0.0; 12],
            [
                0.03, 0.0338568, 0.03728378, 0.04028323, 0.04286336, 0.04503809, 0.04682673,
                0.04825369, 0.04934799, 0.05014279, 0.05067486, 0.05098395,
            ],
            [
                0.0868578, 0.08750173, 0.08774124, 0.08761024, 0.0871464, 0.08639069, 0.08538656,
                0.08417943, 0.08281593, 0.08134315, 0.079808, 0.07825644,
            ],
        ];
        for (hop, expected) in expected.into_iter().enumerate() {
            let input = std::array::from_fn(|i| {
                let time = (i + hop * HOP) as f64 / 48_000.0;
                (0.1 * (std::f64::consts::TAU * 311.0 * time).sin()
                    + 0.03 * (std::f64::consts::TAU * 911.0 * time).cos()) as f32
            });
            let out = stream
                .process_into(&input, |spec, state, spec_out, state_out| {
                    spec_out.copy_from_slice(spec);
                    state_out.copy_from_slice(state);
                    Ok(())
                })
                .unwrap();
            for (actual, expected) in out[..12].iter().zip(expected) {
                assert!(
                    (actual - expected).abs() < 0.00002,
                    "JS reference mismatch: {actual} vs {expected}"
                );
            }
        }
    }

    #[test]
    fn forward_real_fft_matches_naive_dft() {
        let tables = RealFftTables::get();
        let signal: [f32; N] = std::array::from_fn(|i| {
            let t = i as f64 / 48_000.0;
            (0.4 * (std::f64::consts::TAU * 237.0 * t).sin()
                - 0.25 * (std::f64::consts::TAU * 1711.0 * t).cos()
                + 0.1 * (std::f64::consts::TAU * 7331.0 * t).sin()) as f32
        });
        let mut buf_a = [[0.0f32; 2]; M];
        let mut buf_b = [[0.0f32; 2]; M];
        for m in 0..M {
            buf_a[m] = [signal[m * 2], signal[m * 2 + 1]];
        }
        fft_480(tables, &mut buf_a, &mut buf_b, false);
        let mut spec = [0.0f32; BINS * 2];
        spec[0] = buf_b[0][0] + buf_b[0][1];
        spec[M * 2] = buf_b[0][0] - buf_b[0][1];
        spec[(M / 2) * 2] = buf_b[M / 2][0];
        spec[(M / 2) * 2 + 1] = -buf_b[M / 2][1];
        for k in 1..(M / 2) {
            let [zr, zi] = buf_b[k];
            let [mr, mi] = buf_b[M - k];
            let er = 0.5 * (zr + mr);
            let ei = 0.5 * (zi - mi);
            let or = 0.5 * (zi + mi);
            let oi = -0.5 * (zr - mr);
            let [wr, wi] = tables.real_twiddles[k];
            let (tr, ti) = cmul(or, oi, wr, wi);
            spec[k * 2] = er + tr;
            spec[k * 2 + 1] = ei + ti;
            let mirror = M - k;
            spec[mirror * 2] = er - tr;
            spec[mirror * 2 + 1] = -(ei - ti);
        }
        for k in [0usize, 1, 5, 17, 239, 240, 241, 479, 480] {
            let mut re = 0.0f64;
            let mut im = 0.0f64;
            for (n, &x) in signal.iter().enumerate() {
                let angle = -std::f64::consts::TAU * (k * n) as f64 / N as f64;
                re += f64::from(x) * angle.cos();
                im += f64::from(x) * angle.sin();
            }
            assert!(
                (f64::from(spec[k * 2]) - re).abs() < 1e-3
                    && (f64::from(spec[k * 2 + 1]) - im).abs() < 1e-3,
                "bin {k} mismatch: got ({}, {}), expected ({re}, {im})",
                spec[k * 2],
                spec[k * 2 + 1]
            );
        }
    }

    #[test]
    fn invalid_inference_fails_closed() {
        let mut stream = DpdfnetStream::new(vec![0.0; 90228]);
        assert!(
            stream
                .process_into(&[0.0; HOP], |_, state, spec_out, state_out| {
                    spec_out.fill(f32::NAN);
                    state_out.copy_from_slice(state);
                    Ok(())
                })
                .is_err()
        );
    }
}
