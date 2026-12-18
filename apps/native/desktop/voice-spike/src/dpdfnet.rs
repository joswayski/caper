//! Native DPDFNet-8 inference. The model and initialization metadata are the
//! exact assets shipped by the web client; each capture owns a separate state.

use super::dpdfnet_dsp::{DpdfnetStream, HOP};
use ort::{
    session::{
        Session,
        run_options::{HasSelectedOutputs, OutputSelector, RunOptions},
    },
    value::{Tensor, TensorRef},
};
use serde::Deserialize;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

const MODEL: &[u8] =
    include_bytes!("../../../../web/public/audio/dpdfnet8-v2/dpdfnet8_48khz_hr.onnx");
const METADATA: &str = include_str!("../../../../web/public/audio/dpdfnet8-v2/metadata.json");
/// Keep one compiled ONNX session warm across channel switches, rejoins, and
/// mic-test transitions, then release its memory after a minute of idle time.
const IDLE_CACHE_TTL: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    state_size: usize,
    erb_norm_state_size: usize,
    erb_norm_init: Vec<f32>,
    spec_norm_init: Vec<f32>,
}

static ORT_INIT: OnceLock<Result<(), String>> = OnceLock::new();
static INITIAL_STATE: OnceLock<Result<Vec<f32>, String>> = OnceLock::new();

struct CachedSession {
    session: Session,
    run_options: RunOptions<HasSelectedOutputs>,
}

struct IdleCache {
    slot: Mutex<Option<(CachedSession, Instant)>>,
    notify: Condvar,
}

impl IdleCache {
    fn get() -> &'static Self {
        static CACHE: OnceLock<IdleCache> = OnceLock::new();
        CACHE.get_or_init(|| {
            let cache = Self {
                slot: Mutex::new(None),
                notify: Condvar::new(),
            };
            cache
        })
    }

    fn ensure_reaper() {
        static REAPER: OnceLock<()> = OnceLock::new();
        REAPER.get_or_init(|| {
            let _ = std::thread::Builder::new()
                .name("caper-ort-reaper".into())
                .spawn(|| {
                    let cache = Self::get();
                    let Ok(mut guard) = cache.slot.lock() else {
                        return;
                    };
                    loop {
                        let Some((_, expires_at)) = guard.as_ref() else {
                            guard = match cache.notify.wait(guard) {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                            continue;
                        };
                        let now = Instant::now();
                        if now >= *expires_at {
                            let expired = guard.take();
                            drop(guard);
                            drop(expired);
                            guard = match cache.slot.lock() {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                            continue;
                        }
                        let wait = expires_at.saturating_duration_since(now);
                        guard = match cache.notify.wait_timeout(guard, wait) {
                            Ok((g, _)) => g,
                            Err(_) => return,
                        };
                    }
                });
        });
    }

    fn take(&self) -> Option<CachedSession> {
        self.slot.lock().ok()?.take().map(|(cached, _)| cached)
    }

    fn put(&self, cached: CachedSession) {
        Self::ensure_reaper();
        if let Ok(mut guard) = self.slot.lock()
            && guard.is_none()
        {
            *guard = Some((cached, Instant::now() + IDLE_CACHE_TTL));
            self.notify.notify_one();
        }
    }
}

fn parse_initial_state() -> Result<Vec<f32>, String> {
    let metadata: Metadata = serde_json::from_str(METADATA).map_err(|e| e.to_string())?;
    if metadata.state_size != 90228
        || metadata.erb_norm_state_size != metadata.erb_norm_init.len()
        || metadata.erb_norm_init.len() + metadata.spec_norm_init.len() > metadata.state_size
    {
        return Err("invalid denoiser metadata".into());
    }
    let mut state = vec![0.0; metadata.state_size];
    state[..metadata.erb_norm_init.len()].copy_from_slice(&metadata.erb_norm_init);
    let offset = metadata.erb_norm_state_size;
    state[offset..offset + metadata.spec_norm_init.len()].copy_from_slice(&metadata.spec_norm_init);
    Ok(state)
}

fn initial_state() -> Result<Vec<f32>, String> {
    INITIAL_STATE.get_or_init(parse_initial_state).clone()
}

fn init_ort() -> Result<(), String> {
    ORT_INIT
        .get_or_init(|| {
            // Tests may specify a pinned runtime path. Packaged builds put the
            // verified native library beside the executable (or in lib/ on Linux).
            let path = std::env::var_os("CAPER_ONNXRUNTIME_LIBRARY")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| {
                    let exe = std::env::current_exe().unwrap_or_default();
                    let name = if cfg!(windows) {
                        "onnxruntime.dll"
                    } else {
                        "libonnxruntime.so.1.23.2"
                    };
                    let adjacent = exe
                        .parent()
                        .unwrap_or_else(|| std::path::Path::new("."))
                        .join(name);
                    if adjacent.is_file() || cfg!(windows) {
                        adjacent
                    } else {
                        std::path::PathBuf::from("/usr/lib/caper-desktop").join(name)
                    }
                });
            ort::init_from(path).map_err(|e| e.to_string())?.commit();
            Ok(())
        })
        .clone()
}

fn build_session(initial: &[f32]) -> Result<CachedSession, String> {
    let mut session = Session::builder()
        .map_err(|e| e.to_string())?
        .with_intra_threads(1)
        .map_err(|e| e.to_string())?
        .with_inter_threads(1)
        .map_err(|e| e.to_string())?
        .with_parallel_execution(false)
        .map_err(|e| e.to_string())?
        .with_intra_op_spinning(false)
        .map_err(|e| e.to_string())?
        .with_inter_op_spinning(false)
        .map_err(|e| e.to_string())?
        .with_denormal_as_zero()
        .map_err(|e| e.to_string())?
        .with_memory_pattern(true)
        .map_err(|e| e.to_string())?
        .commit_from_memory(MODEL)
        .map_err(|e| e.to_string())?;

    // Warm up the graph without carrying its recurrent state into capture, and
    // capture the exact output shapes for pre-allocated zero-churn inference.
    let (spec_shape, state_shape) = {
        let spec = TensorRef::from_array_view(([1usize, 1, 481, 2], &[0.0f32; 962][..]))
            .map_err(|e| e.to_string())?;
        let state =
            TensorRef::from_array_view(([90228usize], initial)).map_err(|e| e.to_string())?;
        let outputs = session
            .run(ort::inputs!["spec" => spec, "state_in" => state])
            .map_err(|e| e.to_string())?;
        let (spec_shape, spec_data) = outputs["spec_e"]
            .try_extract_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        let (state_shape, state_data) = outputs["state_out"]
            .try_extract_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        if spec_data.len() != 962 || state_data.len() != 90228 {
            return Err("invalid denoiser output".into());
        }
        (spec_shape.clone(), state_shape.clone())
    };
    let spec_out =
        Tensor::<f32>::new(session.allocator(), spec_shape).map_err(|e| e.to_string())?;
    let state_out =
        Tensor::<f32>::new(session.allocator(), state_shape).map_err(|e| e.to_string())?;
    let run_options = RunOptions::new().map_err(|e| e.to_string())?.with_outputs(
        OutputSelector::default()
            .preallocate("spec_e", spec_out)
            .preallocate("state_out", state_out),
    );
    Ok(CachedSession {
        session,
        run_options,
    })
}

pub struct Dpdfnet {
    cached: Option<CachedSession>,
    stream: DpdfnetStream,
}

impl Drop for Dpdfnet {
    fn drop(&mut self) {
        if let Some(cached) = self.cached.take() {
            IdleCache::get().put(cached);
        }
    }
}

impl Dpdfnet {
    pub fn new() -> Result<Self, String> {
        init_ort()?;
        let state = initial_state()?;
        let cached = match IdleCache::get().take() {
            Some(cached) => cached,
            None => build_session(&state)?,
        };
        Ok(Self {
            cached: Some(cached),
            stream: DpdfnetStream::new(state),
        })
    }

    fn infer_into(
        cached: &mut CachedSession,
        spec: &[f32],
        state: &[f32],
        spec_out: &mut [f32],
        state_out: &mut [f32],
    ) -> Result<(), String> {
        let spec =
            TensorRef::from_array_view(([1usize, 1, 481, 2], spec)).map_err(|e| e.to_string())?;
        let state = TensorRef::from_array_view(([90228usize], state)).map_err(|e| e.to_string())?;
        let outputs = cached
            .session
            .run_with_options(
                ort::inputs!["spec" => spec, "state_in" => state],
                &cached.run_options,
            )
            .map_err(|e| e.to_string())?;
        let (_, spec) = outputs["spec_e"]
            .try_extract_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        let (_, state) = outputs["state_out"]
            .try_extract_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        if spec.len() != spec_out.len() || state.len() != state_out.len() {
            return Err("invalid denoiser output".into());
        }
        spec_out.copy_from_slice(spec);
        state_out.copy_from_slice(state);
        Ok(())
    }

    pub fn reset(&mut self) -> Result<(), String> {
        self.stream = DpdfnetStream::new(initial_state()?);
        Ok(())
    }

    pub fn process(&mut self, hop: &[f32; HOP]) -> Result<[f32; HOP], String> {
        let cached = self
            .cached
            .as_mut()
            .ok_or_else(|| "denoiser session unavailable".to_owned())?;
        self.stream
            .process_into(hop, |spec, state, spec_out, state_out| {
                Self::infer_into(cached, spec, state, spec_out, state_out)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_state_matches_web_metadata() {
        let state = initial_state().unwrap();
        assert_eq!(state.len(), 90228);
        assert!((state[0] + 32.557_3).abs() < 1e-4);
        assert!(state.iter().all(|sample| sample.is_finite()));
    }

    #[test]
    #[ignore = "requires the pinned, locally installed ONNX Runtime library"]
    fn native_inference_is_finite_and_owns_fresh_state() {
        let mut model = Dpdfnet::new().unwrap();
        // Independently generated with Python onnxruntime==1.23.2 and the
        // shipped metadata/model: one zero spectrum with fresh recurrent state.
        let mut spec_out = vec![0.0; 962];
        let mut next = vec![0.0; 90228];
        Dpdfnet::infer_into(
            model.cached.as_mut().unwrap(),
            &vec![0.0; 962],
            &initial_state().unwrap(),
            &mut spec_out,
            &mut next,
        )
        .unwrap();
        for (actual, reference) in
            next.iter()
                .zip([-33.906_155, -36.124_78, -40.076_527, -41.081_028])
        {
            assert!(
                (actual - reference).abs() < 0.0001,
                "native ORT differs from reference"
            );
        }
        for hop in 0..10 {
            let input = std::array::from_fn(|i| {
                let t = (hop * HOP + i) as f32 / 48000.0;
                (t * std::f32::consts::TAU * 311.0).sin() * 0.07
            });
            assert!(model.process(&input).unwrap().iter().all(|x| x.is_finite()));
        }
    }
}
