//! 48 kHz DPDFNet streaming STFT/ISTFT, ported from the shipped web dsp.js.
//! Inference runs off the audio callback; each capture owns fresh state/OLA.

use std::sync::OnceLock;

const N: usize = 960;
pub const HOP: usize = 480;
const BINS: usize = 481;
/// Factorization of N = 960 = 5 * 3 * 2^6 (8 stages: ping-pong ends in `output`).
const STAGES: [usize; 8] = [5, 3, 2, 2, 2, 2, 2, 2];

struct StageTable {
    l: usize,
    radix: usize,
    /// For radix 2: `l` twiddle pairs `[cos, sin]`.
    /// For general radix `r`: `l * r * r` pairs indexed by `((k * r + c) * r + p) * 2`.
    twiddles: Vec<f64>,
}

struct FftTables {
    forward: Vec<StageTable>,
    inverse: Vec<StageTable>,
}

impl FftTables {
    fn get() -> &'static Self {
        static TABLES: OnceLock<FftTables> = OnceLock::new();
        TABLES.get_or_init(|| Self {
            forward: build_stages(false),
            inverse: build_stages(true),
        })
    }
}

fn build_stages(inverse: bool) -> Vec<StageTable> {
    let sign = if inverse { 1.0 } else { -1.0 };
    let mut l = 1usize;
    STAGES
        .iter()
        .map(|&radix| {
            let next_l = l * radix;
            let twiddles = if radix == 2 {
                let mut t = Vec::with_capacity(l * 2);
                for k in 0..l {
                    let angle = sign * std::f64::consts::TAU * k as f64 / next_l as f64;
                    t.push(angle.cos());
                    t.push(angle.sin());
                }
                t
            } else {
                let mut t = Vec::with_capacity(l * radix * radix * 2);
                for k in 0..l {
                    for c in 0..radix {
                        let out_k = k + c * l;
                        for p in 0..radix {
                            let angle =
                                sign * std::f64::consts::TAU * (p * out_k) as f64 / next_l as f64;
                            t.push(angle.cos());
                            t.push(angle.sin());
                        }
                    }
                }
                t
            };
            let table = StageTable { l, radix, twiddles };
            l = next_l;
            table
        })
        .collect()
}

fn run_stage(stage: &StageTable, src: &[f64], dst: &mut [f64]) {
    let l = stage.l;
    let r = stage.radix;
    let next_l = l * r;
    let s_count = N / next_l;
    if r == 2 {
        for g in 0..s_count {
            let src0 = g * l;
            let src1 = (g + s_count) * l;
            let dst0 = g * next_l;
            let dst1 = dst0 + l;
            for k in 0..l {
                let a_idx = (src0 + k) * 2;
                let b_idx = (src1 + k) * 2;
                let (ar, ai) = (src[a_idx], src[a_idx + 1]);
                let (br, bi) = (src[b_idx], src[b_idx + 1]);
                let (wr, wi) = (stage.twiddles[k * 2], stage.twiddles[k * 2 + 1]);
                let tr = br * wr - bi * wi;
                let ti = br * wi + bi * wr;
                let o0 = (dst0 + k) * 2;
                let o1 = (dst1 + k) * 2;
                dst[o0] = ar + tr;
                dst[o0 + 1] = ai + ti;
                dst[o1] = ar - tr;
                dst[o1 + 1] = ai - ti;
            }
        }
    } else {
        for g in 0..s_count {
            let dst_base = g * next_l;
            for k in 0..l {
                for c in 0..r {
                    let (mut re, mut im) = (0.0, 0.0);
                    let tw_base = (k * r + c) * r;
                    for p in 0..r {
                        let s_idx = ((g + p * s_count) * l + k) * 2;
                        let (pr, pi) = (src[s_idx], src[s_idx + 1]);
                        let tw_idx = (tw_base + p) * 2;
                        let (cr, ci) = (stage.twiddles[tw_idx], stage.twiddles[tw_idx + 1]);
                        re += pr * cr - pi * ci;
                        im += pr * ci + pi * cr;
                    }
                    let o_idx = (dst_base + k + c * l) * 2;
                    dst[o_idx] = re;
                    dst[o_idx + 1] = im;
                }
            }
        }
    }
}

fn execute_fft(stages: &[StageTable], input: &[f64], scratch: &mut [f64], output: &mut [f64]) {
    debug_assert_eq!(stages.len() % 2, 0);
    run_stage(&stages[0], input, scratch);
    let mut from_scratch = true;
    for stage in &stages[1..] {
        if from_scratch {
            run_stage(stage, scratch, output);
        } else {
            run_stage(stage, output, scratch);
        }
        from_scratch = !from_scratch;
    }
}

pub struct DpdfnetStream {
    window: [f32; N],
    analysis: [f32; N],
    ola: [f32; N],
    time: Vec<f64>,
    spectrum: Vec<f64>,
    fft_scratch: Vec<f64>,
    fft_output: Vec<f64>,
    spec_in: Vec<f32>,
    spec_out: Vec<f32>,
    state: Vec<f32>,
    next_state: Vec<f32>,
    primed: bool,
}

impl DpdfnetStream {
    pub fn new(initial_state: Vec<f32>) -> Self {
        let _ = FftTables::get();
        let window = std::array::from_fn(|i| {
            (std::f32::consts::FRAC_PI_2
                * (std::f32::consts::PI * (i as f32 + 0.5) / N as f32)
                    .sin()
                    .powi(2))
            .sin()
        });
        let state_len = initial_state.len();
        Self {
            window,
            analysis: [0.0; N],
            ola: [0.0; N],
            time: vec![0.0; N * 2],
            spectrum: vec![0.0; N * 2],
            fft_scratch: vec![0.0; N * 2],
            fft_output: vec![0.0; N * 2],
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
        let tables = FftTables::get();
        self.analysis.copy_within(HOP.., 0);
        self.analysis[HOP..].copy_from_slice(hop);
        // Imaginary slots (odd indices) are initialized to 0.0 and never mutated.
        for i in 0..N {
            self.time[i * 2] = f64::from(self.analysis[i] * self.window[i]);
        }
        execute_fft(
            &tables.forward,
            &self.time,
            &mut self.fft_scratch,
            &mut self.fft_output,
        );
        for (dst, src) in self.spec_in.iter_mut().zip(&self.fft_output[..BINS * 2]) {
            *dst = *src as f32;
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
        self.spectrum.fill(0.0);
        for (target, value) in self.spectrum.iter_mut().zip(&self.spec_out) {
            *target = f64::from(*value);
        }
        for i in 1..BINS - 1 {
            self.spectrum[(N - i) * 2] = f64::from(self.spec_out[i * 2]);
            self.spectrum[(N - i) * 2 + 1] = -f64::from(self.spec_out[i * 2 + 1]);
        }
        execute_fft(
            &tables.inverse,
            &self.spectrum,
            &mut self.fft_scratch,
            &mut self.fft_output,
        );
        let mut output = [0.0; HOP];
        for (i, sample) in output.iter_mut().enumerate() {
            *sample = self.ola[i] + (self.fft_output[i * 2] / N as f64) as f32 * self.window[i];
        }
        self.ola.copy_within(HOP.., 0);
        self.ola[HOP..].fill(0.0);
        for i in 0..HOP {
            self.ola[i] +=
                (self.fft_output[(i + HOP) * 2] / N as f64) as f32 * self.window[i + HOP];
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
