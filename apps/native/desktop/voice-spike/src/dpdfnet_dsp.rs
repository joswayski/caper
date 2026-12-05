//! 48 kHz DPDFNet streaming STFT/ISTFT, ported from the shipped web dsp.js.
//! Inference runs off the audio callback; each capture owns fresh state/OLA.

const N: usize = 960;
pub const HOP: usize = 480;
const BINS: usize = 481;

struct Stage {
    radix: usize,
    m: usize,
    q: usize,
    /// `W_{r*m}^{j * a}` for `j in 0..m`, `a in 0..radix` (interleaved re, im).
    twiddles: Vec<f64>,
    /// `W_r^{s * a}` for `s in 0..radix`, `a in 0..radix` (interleaved re, im).
    radix_twiddles: Vec<f64>,
}

struct Plan {
    n: usize,
    stages: Vec<Stage>,
    scratch: Vec<f64>,
    output: Vec<f64>,
}

impl Plan {
    fn new(n: usize, inverse: bool) -> Self {
        let sign = if inverse { 1.0 } else { -1.0 };
        let mut stages = Vec::new();
        let mut remaining = n;
        let mut m = 1;
        while remaining > 1 {
            let radix = [2, 3, 5]
                .into_iter()
                .find(|value| remaining.is_multiple_of(*value))
                .unwrap_or(remaining);
            let q = remaining / radix;
            let rm = radix * m;
            let mut twiddles = vec![0.0; m * radix * 2];
            for j in 0..m {
                for a in 0..radix {
                    let angle = sign * std::f64::consts::TAU * (j * a) as f64 / rm as f64;
                    let at = (j * radix + a) * 2;
                    twiddles[at] = angle.cos();
                    twiddles[at + 1] = angle.sin();
                }
            }
            let mut radix_twiddles = vec![0.0; radix * radix * 2];
            for s in 0..radix {
                for a in 0..radix {
                    let angle = sign * std::f64::consts::TAU * (s * a) as f64 / radix as f64;
                    let at = (s * radix + a) * 2;
                    radix_twiddles[at] = angle.cos();
                    radix_twiddles[at + 1] = angle.sin();
                }
            }
            stages.push(Stage {
                radix,
                m,
                q,
                twiddles,
                radix_twiddles,
            });
            m = rm;
            remaining = q;
        }
        Self {
            n,
            stages,
            scratch: vec![0.0; n * 2],
            output: vec![0.0; n * 2],
        }
    }

    fn execute(&mut self, input: &[f64], _offset: usize, _stride: usize) {
        if self.n <= 1 || self.stages.is_empty() {
            self.output[..self.n * 2].copy_from_slice(&input[..self.n * 2]);
            return;
        }
        // Choose starting buffer so the final stage always writes into `self.output`.
        let mut into_output = self.stages.len() % 2 == 1;
        let first_src = if into_output {
            &mut self.scratch
        } else {
            &mut self.output
        };
        first_src.copy_from_slice(&input[..self.n * 2]);
        let mut vals = [(0.0_f64, 0.0_f64); 8];
        for stage in &self.stages {
            let (src, dst) = if into_output {
                (&self.scratch[..], &mut self.output[..])
            } else {
                (&self.output[..], &mut self.scratch[..])
            };
            let r = stage.radix;
            let m = stage.m;
            let q = stage.q;
            for k in 0..q {
                for j in 0..m {
                    // Load `a = 0` without multiplying by unity twiddle.
                    let idx0 = (k * m + j) * 2;
                    vals[0] = (src[idx0], src[idx0 + 1]);
                    let tw_base = j * r;
                    for (a, val) in vals.iter_mut().enumerate().take(r).skip(1) {
                        let s_idx = ((a * q + k) * m + j) * 2;
                        let (sr, si) = (src[s_idx], src[s_idx + 1]);
                        let tw_idx = (tw_base + a) * 2;
                        let (wr, wi) = (stage.twiddles[tw_idx], stage.twiddles[tw_idx + 1]);
                        *val = (sr * wr - si * wi, sr * wi + si * wr);
                    }
                    let dst_base = k * r * m + j;
                    if r == 2 {
                        let d0 = dst_base * 2;
                        let d1 = (dst_base + m) * 2;
                        dst[d0] = vals[0].0 + vals[1].0;
                        dst[d0 + 1] = vals[0].1 + vals[1].1;
                        dst[d1] = vals[0].0 - vals[1].0;
                        dst[d1 + 1] = vals[0].1 - vals[1].1;
                    } else {
                        for s in 0..r {
                            let (mut re, mut im) = vals[0];
                            let rt_base = s * r;
                            for (a, &(vr, vi)) in vals.iter().enumerate().take(r).skip(1) {
                                let rt_idx = (rt_base + a) * 2;
                                let (cr, ci) = (
                                    stage.radix_twiddles[rt_idx],
                                    stage.radix_twiddles[rt_idx + 1],
                                );
                                re += vr * cr - vi * ci;
                                im += vr * ci + vi * cr;
                            }
                            let d_idx = (dst_base + s * m) * 2;
                            dst[d_idx] = re;
                            dst[d_idx + 1] = im;
                        }
                    }
                }
            }
            into_output = !into_output;
        }
    }
}

pub struct DpdfnetStream {
    forward: Plan,
    inverse: Plan,
    window: [f32; N],
    analysis: [f32; N],
    ola: [f32; N],
    time: Vec<f64>,
    spectrum: Vec<f64>,
    spec_in: Vec<f32>,
    spec_out: Vec<f32>,
    state: Vec<f32>,
    next_state: Vec<f32>,
    primed: bool,
}

impl DpdfnetStream {
    pub fn new(initial_state: Vec<f32>) -> Self {
        let window = std::array::from_fn(|i| {
            (std::f32::consts::FRAC_PI_2
                * (std::f32::consts::PI * (i as f32 + 0.5) / N as f32)
                    .sin()
                    .powi(2))
            .sin()
        });
        let state_len = initial_state.len();
        Self {
            forward: Plan::new(N, false),
            inverse: Plan::new(N, true),
            window,
            analysis: [0.0; N],
            ola: [0.0; N],
            time: vec![0.0; N * 2],
            spectrum: vec![0.0; N * 2],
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
        self.analysis.copy_within(HOP.., 0);
        self.analysis[HOP..].copy_from_slice(hop);
        self.time.fill(0.0);
        for i in 0..N {
            self.time[i * 2] = f64::from(self.analysis[i] * self.window[i]);
        }
        self.forward.execute(&self.time, 0, 1);
        for (dst, src) in self
            .spec_in
            .iter_mut()
            .zip(&self.forward.output[..BINS * 2])
        {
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
        self.inverse.execute(&self.spectrum, 0, 1);
        let mut output = [0.0; HOP];
        for (i, sample) in output.iter_mut().enumerate() {
            *sample = self.ola[i] + (self.inverse.output[i * 2] / N as f64) as f32 * self.window[i];
        }
        self.ola.copy_within(HOP.., 0);
        self.ola[HOP..].fill(0.0);
        for i in 0..HOP {
            self.ola[i] +=
                (self.inverse.output[(i + HOP) * 2] / N as f64) as f32 * self.window[i + HOP];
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
