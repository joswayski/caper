//! Caper's on-device DPDFNet noise suppression, without ONNX Runtime.
//!
//! The model files are the unchanged CEVA ONNX exports. `plan` compiles one
//! into a fixed sequence of kernels over preallocated buffers (it supports
//! exactly the operators these graphs use); `Denoiser` wraps it in the 48 kHz
//! streaming STFT. Nothing allocates per hop.

mod exec;
mod kernels;
mod onnx;
mod plan;
#[doc(hidden)]
pub mod stft;

pub use stft::HOP;

use std::sync::Arc;

/// A compiled model, shared read-only by any number of denoisers.
#[derive(Clone)]
pub struct Model {
    plan: Arc<plan::Plan>,
    initial_state: Arc<Vec<f32>>,
    spec_in: usize,
    state_in: usize,
    spec_out: usize,
    state_out: usize,
}

fn metadata_floats(plan: &plan::Plan, key: &str) -> Result<Vec<f32>, String> {
    plan.metadata
        .get(key)
        .ok_or_else(|| format!("model metadata lacks {key}"))?
        .split(',')
        .map(|v| {
            v.trim()
                .parse::<f32>()
                .map_err(|_| format!("invalid {key}"))
        })
        .collect()
}

impl Model {
    /// Compiles a DPDFNet ONNX export (`spec` `[1,1,481,2]` and `state_in`
    /// in, `spec_e` and `state_out` out) and its recurrent-state metadata.
    pub fn new(onnx: &[u8]) -> Result<Self, String> {
        let plan = plan::compile(onnx)?;
        let find = |list: &[(String, usize, usize)], name: &str| {
            list.iter()
                .position(|(n, ..)| n == name)
                .ok_or_else(|| format!("model has no {name}"))
        };
        let spec_in = find(&plan.inputs, "spec")?;
        let state_in = find(&plan.inputs, "state_in")?;
        let spec_out = find(&plan.outputs, "spec_e")?;
        let state_out = find(&plan.outputs, "state_out")?;
        let state_size = plan.inputs[state_in].2;
        if plan.inputs[spec_in].2 != stft::BINS * 2
            || plan.outputs[spec_out].2 != stft::BINS * 2
            || plan.outputs[state_out].2 != state_size
        {
            return Err("unexpected model input or output sizes".into());
        }
        let erb = metadata_floats(&plan, "erb_norm_init")?;
        let spec = metadata_floats(&plan, "spec_norm_init")?;
        let erb_size: usize = plan
            .metadata
            .get("erb_norm_state_size")
            .and_then(|v| v.trim().parse().ok())
            .ok_or("invalid erb_norm_state_size")?;
        if erb_size != erb.len() || erb.len() + spec.len() > state_size {
            return Err("unexpected model state metadata".into());
        }
        let mut initial_state = vec![0.0; state_size];
        initial_state[..erb.len()].copy_from_slice(&erb);
        initial_state[erb_size..erb_size + spec.len()].copy_from_slice(&spec);
        Ok(Self {
            plan: Arc::new(plan),
            initial_state: Arc::new(initial_state),
            spec_in,
            state_in,
            spec_out,
            state_out,
        })
    }

    /// The recurrent state a fresh capture starts from.
    pub fn initial_state(&self) -> &[f32] {
        &self.initial_state
    }
}

/// One network evaluation with its own buffers: spectrum and state in,
/// enhanced spectrum and next state out.
pub struct Inference {
    model: Model,
    session: exec::Session,
}

impl Inference {
    pub fn new(model: &Model) -> Self {
        Self {
            model: model.clone(),
            session: exec::Session::new(model.plan.clone()),
        }
    }

    pub fn run(
        &mut self,
        spec: &[f32],
        state: &[f32],
        spec_out: &mut [f32],
        state_out: &mut [f32],
    ) {
        let m = &self.model;
        self.session.input_mut(m.spec_in).copy_from_slice(spec);
        self.session.input_mut(m.state_in).copy_from_slice(state);
        self.session.run();
        spec_out.copy_from_slice(self.session.output(m.spec_out));
        state_out.copy_from_slice(self.session.output(m.state_out));
    }

    fn run_in_place(&mut self, spec: &[f32], spec_out: &mut [f32]) {
        let m = &self.model;
        self.session.input_mut(m.spec_in).copy_from_slice(spec);
        self.session.run();
        spec_out.copy_from_slice(self.session.output(m.spec_out));
        self.session.feed_back(m.state_out, m.state_in);
    }
}

/// One microphone's streaming denoiser: fresh recurrent state and
/// overlap-add history. Never share one between captures.
pub struct Denoiser {
    inference: Inference,
    stream: stft::Stream,
}

impl Denoiser {
    pub fn new(model: &Model) -> Self {
        let mut denoiser = Self {
            inference: Inference::new(model),
            stream: stft::Stream::default(),
        };
        denoiser.reset();
        denoiser
    }

    /// Back to a fresh capture's state without recompiling the model.
    pub fn reset(&mut self) {
        let state_in = self.inference.model.state_in;
        let initial = self.inference.model.initial_state.clone();
        self.inference
            .session
            .input_mut(state_in)
            .copy_from_slice(&initial);
        self.stream = stft::Stream::default();
    }

    /// One 10 ms hop of 48 kHz mono PCM in [-1, 1]. The output lags the
    /// input by one hop; the first hop is silent.
    pub fn process(&mut self, hop: &[f32; HOP]) -> Result<[f32; HOP], String> {
        let inference = &mut self.inference;
        self.stream.process(hop, |spec, out| {
            inference.run_in_place(spec, out);
            Ok(())
        })
    }
}

/// The bare STFT, for the parity harness's replay of another engine's spectra.
#[doc(hidden)]
pub fn __stft_for_parity() -> stft::Stream {
    stft::Stream::default()
}

/// Runs one inference and returns the named intermediate tensors (debugging).
#[doc(hidden)]
pub fn __intermediates(
    onnx: &[u8],
    names: &[String],
    inputs: &[(&str, &[f32])],
) -> Result<Vec<Vec<f32>>, String> {
    let plan = Arc::new(plan::compile_with(onnx, names)?);
    let mut session = exec::Session::new(plan.clone());
    for (name, data) in inputs {
        let i = plan
            .inputs
            .iter()
            .position(|(n, ..)| n == name)
            .ok_or("no such input")?;
        session.input_mut(i).copy_from_slice(data);
    }
    session.run();
    let first = plan.outputs.len() - names.len();
    Ok((first..plan.outputs.len())
        .map(|i| session.output(i).to_vec())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_thread_changes_no_output_bit() {
        let root = env!("CARGO_MANIFEST_DIR");
        let input: Vec<f32> = std::fs::read(format!("{root}/tests/data/speech-noise.s16"))
            .unwrap()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0)
            .collect();
        for path in [
            "dpdfnet8-v2/dpdfnet8_48khz_hr.onnx",
            "dpdfnet2-v1/dpdfnet2_48khz_hr.onnx",
        ] {
            let bytes = std::fs::read(format!("{root}/../../web/public/audio/{path}")).unwrap();
            let model = Model::new(&bytes).unwrap();
            assert!(!model.plan.forks.is_empty(), "{path} has no fork");
            let [mut one, mut two] =
                [exec::Session::sequential, exec::Session::threaded].map(|session| {
                    let mut denoiser = Denoiser {
                        inference: Inference {
                            model: model.clone(),
                            session: session(model.plan.clone()),
                        },
                        stream: stft::Stream::default(),
                    };
                    denoiser.reset();
                    denoiser
                });
            for hop in input.as_chunks::<HOP>().0.iter().take(300) {
                let expected = one.process(hop).unwrap().map(f32::to_bits);
                assert_eq!(two.process(hop).unwrap().map(f32::to_bits), expected);
            }
        }
    }
}
