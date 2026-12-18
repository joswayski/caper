//! Native DPDFNet-8 inference through Caper's own engine (apps/native/denoise).
//! The model is the exact file the web client ships; the compiled model is
//! shared and each capture owns a separate denoiser state.

use caper_denoise::{Denoiser, HOP, Model};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

const MODEL: &[u8] =
    include_bytes!("../../../../web/public/audio/dpdfnet8-v2/dpdfnet8_48khz_hr.onnx");
/// Keep the compiled model (about 30 MB) warm across channel switches,
/// rejoins, and mic-test transitions, then free it after a minute of idle time.
const IDLE_CACHE_TTL: Duration = Duration::from_secs(60);

struct IdleCache {
    slot: Mutex<Option<(Model, Instant)>>,
    notify: Condvar,
}

impl IdleCache {
    fn get() -> &'static Self {
        static CACHE: OnceLock<IdleCache> = OnceLock::new();
        CACHE.get_or_init(|| Self {
            slot: Mutex::new(None),
            notify: Condvar::new(),
        })
    }

    fn ensure_reaper() {
        static REAPER: OnceLock<()> = OnceLock::new();
        REAPER.get_or_init(|| {
            let _ = std::thread::Builder::new()
                .name("caper-denoise-reaper".into())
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

    /// The cached model, or a freshly compiled one.
    fn model(&self) -> Result<Model, String> {
        let cached = self
            .slot
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|(model, _)| model.clone()));
        match cached {
            Some(model) => Ok(model),
            None => Model::new(MODEL),
        }
    }

    /// Restarts the idle countdown with the model a capture just released.
    fn release(&self, model: Model) {
        Self::ensure_reaper();
        if let Ok(mut guard) = self.slot.lock() {
            *guard = Some((model, Instant::now() + IDLE_CACHE_TTL));
            self.notify.notify_one();
        }
    }
}

pub struct Dpdfnet {
    model: Model,
    denoiser: Denoiser,
}

impl Drop for Dpdfnet {
    fn drop(&mut self) {
        IdleCache::get().release(self.model.clone());
    }
}

impl Dpdfnet {
    pub fn new() -> Result<Self, String> {
        let model = IdleCache::get().model()?;
        Ok(Self {
            denoiser: Denoiser::new(&model),
            model,
        })
    }

    pub fn reset(&mut self) -> Result<(), String> {
        self.denoiser.reset();
        Ok(())
    }

    pub fn process(&mut self, hop: &[f32; HOP]) -> Result<[f32; HOP], String> {
        self.denoiser.process(hop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_denoisers_share_the_model_and_keep_their_own_state() {
        let tone = |hop: usize| -> [f32; HOP] {
            std::array::from_fn(|i| {
                let t = (hop * HOP + i) as f32 / 48000.0;
                (t * std::f32::consts::TAU * 311.0).sin() * 0.07
            })
        };
        let mut a = Dpdfnet::new().unwrap();
        let first: Vec<_> = (0..10).map(|h| a.process(&tone(h)).unwrap()).collect();
        assert!(first.iter().flatten().all(|x| x.is_finite()));
        // A second capture, and the first after reset, repeat it exactly.
        let mut b = Dpdfnet::new().unwrap();
        a.reset().unwrap();
        for (h, expected) in first.iter().enumerate() {
            assert_eq!(&b.process(&tone(h)).unwrap(), expected);
            assert_eq!(&a.process(&tone(h)).unwrap(), expected);
        }
    }
}
