//! PCM input gain and voice contour shared by the live publication and local
//! natural/enhanced microphone comparison. Audio stays in this process.

const RATE: f32 = 48_000.0;
const HOP: usize = 480;
const FALLBACK_DEBT_US: u64 = 60_000;

fn next_lag_debt(previous: u64, elapsed_us: u64) -> u64 {
    previous.saturating_add(elapsed_us).saturating_sub(10_000)
}

enum Denoiser {
    Dpdfnet(Box<super::dpdfnet::Dpdfnet>),
    Rnnoise(Box<nnnoiseless::DenoiseState<'static>>),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct AudioProcessingDiagnostics {
    /// Actual active engine, never a requested mode or inferred device state.
    pub engine: &'static str,
    pub processed_hops: u64,
    pub total_processing_us: u64,
    pub max_processing_us: u64,
    pub fallback_count: u32,
}

/// Each microphone has its own recurrent denoiser and contour. Do not share
/// state between a comparison and live capture or across calls.
pub struct ProcessedVoice {
    denoiser: Denoiser,
    contour: VoiceProcessor,
    lag_debt_us: u64,
    diagnostics: AudioProcessingDiagnostics,
}

impl ProcessedVoice {
    pub fn new() -> Self {
        let denoiser = super::dpdfnet::Dpdfnet::new()
            .map(|model| Denoiser::Dpdfnet(Box::new(model)))
            .unwrap_or_else(|_| Denoiser::Rnnoise(nnnoiseless::DenoiseState::new()));
        Self {
            diagnostics: AudioProcessingDiagnostics {
                engine: if matches!(&denoiser, Denoiser::Dpdfnet(_)) {
                    "DPDFNet-8"
                } else {
                    "RNNoise fallback"
                },
                fallback_count: u32::from(matches!(&denoiser, Denoiser::Rnnoise(_))),
                ..AudioProcessingDiagnostics::default()
            },
            denoiser,
            contour: VoiceProcessor::default(),
            lag_debt_us: 0,
        }
    }

    /// RNNoise alone: unit tests run without the ONNX Runtime library.
    #[cfg(test)]
    pub(crate) fn rnnoise() -> Self {
        Self {
            denoiser: Denoiser::Rnnoise(nnnoiseless::DenoiseState::new()),
            contour: VoiceProcessor::default(),
            lag_debt_us: 0,
            diagnostics: AudioProcessingDiagnostics {
                engine: "RNNoise fallback",
                ..AudioProcessingDiagnostics::default()
            },
        }
    }

    pub fn diagnostics(&self) -> AudioProcessingDiagnostics {
        self.diagnostics
    }

    /// Resets recurrent denoiser and contour state so an already-loaded ONNX
    /// session can be reused on a new clip or gain without reloading the model.
    pub fn reset(&mut self) {
        self.contour = VoiceProcessor::default();
        self.lag_debt_us = 0;
        match &mut self.denoiser {
            Denoiser::Dpdfnet(model) => {
                if model.reset().is_err() {
                    self.denoiser = Denoiser::Rnnoise(nnnoiseless::DenoiseState::new());
                    self.diagnostics.engine = "RNNoise fallback";
                    self.diagnostics.fallback_count += 1;
                }
            }
            Denoiser::Rnnoise(model) => {
                *model = nnnoiseless::DenoiseState::new();
            }
        }
    }

    /// Runs only gain + denoise for one 10 ms hop, returning the natural PCM.
    /// Used by streaming mic-test capture so the contour can be applied or
    /// re-applied in <1 ms without re-running neural denoising.
    pub fn denoise_hop_pcm(
        &mut self,
        input: &[i16],
        gain_percent: u16,
    ) -> Result<Vec<i16>, String> {
        if input.len() != HOP || gain_percent > 200 {
            return Err("invalid 48 kHz mono microphone frame or input settings".into());
        }
        if gain_percent == 0 {
            return Ok(vec![0; HOP]);
        }
        let settings = InputProcessing {
            gain_percent,
            strength: 0,
        };
        let denoised = self.denoise_hop(input, settings)?;
        Ok(denoised
            .iter()
            .map(|sample| sample.clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16)
            .collect())
    }

    /// DPDFNet's STFT overlap-add introduces one 10 ms hop of latency whose
    /// first hop is muted (`primed`). Offline callers flush one trailing zero
    /// hop and drop that leading silence hop so the end of a clip is never lost.
    pub fn has_frame_delay(&self) -> bool {
        matches!(self.denoiser, Denoiser::Dpdfnet(_))
    }

    /// One hop is 10 ms. The native capture queue drops oldest at eight hops;
    /// switch to RNNoise before six hops of sustained wall-clock debt accumulate.
    /// Unlike inference-only timing this includes spawn scheduling delays.
    pub fn observe_wall_time(&mut self, elapsed: std::time::Duration) {
        if !matches!(self.denoiser, Denoiser::Dpdfnet(_)) {
            return;
        }
        let duration = elapsed.as_micros().min(u128::from(u64::MAX)) as u64;
        self.lag_debt_us = next_lag_debt(self.lag_debt_us, duration);
        if self.lag_debt_us >= FALLBACK_DEBT_US {
            self.denoiser = Denoiser::Rnnoise(nnnoiseless::DenoiseState::new());
            self.diagnostics.engine = "RNNoise fallback";
            self.diagnostics.fallback_count += 1;
        }
    }

    fn denoise_hop(
        &mut self,
        input: &[i16],
        settings: InputProcessing,
    ) -> Result<[f32; HOP], String> {
        if input.len() != HOP || settings.gain_percent > 200 || settings.strength > 100 {
            return Err("invalid 48 kHz mono microphone frame or input settings".into());
        }
        let gain = f32::from(settings.gain_percent) / 100.0;
        let pcm: [f32; HOP] = std::array::from_fn(|i| f32::from(input[i]) * gain);
        let started = std::time::Instant::now();
        let denoised = match &mut self.denoiser {
            Denoiser::Dpdfnet(model) => {
                let normalized = std::array::from_fn(|i| pcm[i] / 32768.0);
                model
                    .process(&normalized)
                    .map(|output| output.map(|v| v * 32768.0))
            }
            Denoiser::Rnnoise(model) => {
                let mut output = [0.0; HOP];
                model.process_frame(&mut output, &pcm);
                Ok(output)
            }
        };
        let denoised = match denoised {
            Ok(output) if output.iter().all(|x| x.is_finite()) => output,
            _ => {
                self.denoiser = Denoiser::Rnnoise(nnnoiseless::DenoiseState::new());
                self.diagnostics.engine = "RNNoise fallback";
                self.diagnostics.fallback_count += 1;
                let mut output = [0.0; HOP];
                if let Denoiser::Rnnoise(model) = &mut self.denoiser {
                    model.process_frame(&mut output, &pcm);
                }
                if !output.iter().all(|x| x.is_finite()) {
                    return Err("microphone denoising failed".into());
                }
                output
            }
        };
        let elapsed = started.elapsed().as_micros().min(u128::from(u64::MAX)) as u64;
        self.diagnostics.processed_hops += 1;
        self.diagnostics.total_processing_us =
            self.diagnostics.total_processing_us.saturating_add(elapsed);
        self.diagnostics.max_processing_us = self.diagnostics.max_processing_us.max(elapsed);
        Ok(denoised)
    }

    /// Returns (natural, enhanced). Natural is gain + denoise, just as the
    /// shipped web comparison; enhanced additionally applies the contour.
    pub fn process(
        &mut self,
        input: &[i16],
        settings: InputProcessing,
    ) -> Result<(Vec<i16>, Vec<i16>), String> {
        if input.len() != HOP || settings.gain_percent > 200 || settings.strength > 100 {
            return Err("invalid 48 kHz mono microphone frame or input settings".into());
        }
        if settings.gain_percent == 0 {
            self.contour = VoiceProcessor::default();
            return Ok((vec![0; HOP], vec![0; HOP]));
        }
        let denoised = self.denoise_hop(input, settings)?;
        let natural: Vec<i16> = denoised
            .iter()
            .map(|sample| sample.clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16)
            .collect();
        let enhanced = self.contour.process(
            &natural,
            InputProcessing {
                gain_percent: 100,
                strength: settings.strength,
            },
        );
        Ok((natural, enhanced))
    }

    /// Live-call fast path: writes enhanced PCM into `enhanced` with zero heap
    /// allocations (skipping the unused `natural` Vec allocation).
    #[allow(dead_code)]
    pub fn process_enhanced_into(
        &mut self,
        input: &[i16],
        settings: InputProcessing,
        enhanced: &mut [i16; HOP],
    ) -> Result<(), String> {
        self.process_enhanced(input, settings, enhanced)
    }

    /// Writes the enhanced (gain + denoise + contour) hop directly into `out`
    /// without allocating an unused `natural` vector.
    pub fn process_enhanced(
        &mut self,
        input: &[i16],
        settings: InputProcessing,
        out: &mut [i16],
    ) -> Result<(), String> {
        if input.len() != HOP
            || out.len() != HOP
            || settings.gain_percent > 200
            || settings.strength > 100
        {
            return Err("invalid 48 kHz mono microphone frame or input settings".into());
        }
        if settings.gain_percent == 0 {
            self.contour = VoiceProcessor::default();
            out.fill(0);
            return Ok(());
        }
        let denoised = self.denoise_hop(input, settings)?;
        let natural: [i16; HOP] = std::array::from_fn(|i| {
            denoised[i].clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
        });
        self.contour.process_into(
            &natural,
            InputProcessing {
                gain_percent: 100,
                strength: settings.strength,
            },
            out,
        );
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub struct InputProcessing {
    pub gain_percent: u16,
    pub strength: u8,
}

impl Default for InputProcessing {
    fn default() -> Self {
        Self {
            gain_percent: 100,
            strength: 25,
        }
    }
}

#[derive(Clone, Copy)]
struct ContourCoeffs {
    strength: u8,
    hp_alpha: f32,
    low_alpha: f32,
    presence_alpha: f32,
    warmth: f32,
    presence: f32,
    makeup: f32,
    comp_exp: f32,
}

impl ContourCoeffs {
    fn for_strength(strength: u8) -> Self {
        let amount = f32::from(strength) / 100.0;
        let dt = 1.0 / RATE;
        let hp_alpha = 1.0 / (1.0 + 2.0 * std::f32::consts::PI * 75.0 * amount * dt);
        let low_alpha = 2.0 * std::f32::consts::PI * 180.0 * dt;
        let presence_alpha = 2.0 * std::f32::consts::PI * 3_000.0 * dt;
        let warmth = 10.0_f32.powf(2.0 * amount / 20.0) - 1.0;
        let presence = 10.0_f32.powf(1.5 * amount / 20.0) - 1.0;
        let makeup = 1.35_f32.powf(amount);
        let ratio = 1.0 + 2.0 * amount;
        let comp_exp = 1.0 - 1.0 / ratio;
        Self {
            strength,
            hp_alpha,
            low_alpha,
            presence_alpha,
            warmth,
            presence,
            makeup,
            comp_exp,
        }
    }
}

/// Applies only the fast voice contour (EQ + soft-knee compressor) to
/// already-denoised `natural` PCM. Runs in <1 ms on a 10 s clip so adjusting
/// the Voice enhancement slider never re-runs neural denoising.
pub fn apply_voice_contour(natural: &[i16], strength: u8) -> Vec<i16> {
    VoiceProcessor::default().process(
        natural,
        InputProcessing {
            gain_percent: 100,
            strength: strength.min(100),
        },
    )
}

#[derive(Default)]
pub struct VoiceProcessor {
    prev: f32,
    high: f32,
    low: f32,
    upper: f32,
    envelope: f32,
    coeffs: Option<ContourCoeffs>,
}

impl VoiceProcessor {
    fn coeffs_for(&mut self, strength: u8) -> ContourCoeffs {
        if let Some(cached) = self.coeffs
            && cached.strength == strength
        {
            return cached;
        }
        let fresh = ContourCoeffs::for_strength(strength);
        self.coeffs = Some(fresh);
        fresh
    }

    pub fn process(&mut self, input: &[i16], settings: InputProcessing) -> Vec<i16> {
        let mut out = vec![0i16; input.len()];
        self.process_into(input, settings, &mut out);
        out
    }

    pub fn process_into(&mut self, input: &[i16], settings: InputProcessing, out: &mut [i16]) {
        debug_assert_eq!(input.len(), out.len());
        if settings.gain_percent == 0 {
            out.fill(0);
            return;
        }
        let gain = f32::from(settings.gain_percent) / 100.0;
        if settings.strength == 0 {
            for (dst, &sample) in out.iter_mut().zip(input) {
                *dst = (f32::from(sample) * gain).clamp(f32::from(i16::MIN), f32::from(i16::MAX))
                    as i16;
            }
            return;
        }
        let c = self.coeffs_for(settings.strength);
        // Fixed compressor constants for 48 kHz voice: 10^(-24/20), 10^(-2/20),
        // and 8 ms / 180 ms envelope steps.
        const THRESHOLD: f32 = 0.063_095_73;
        const LIMIT: f32 = 0.794_328_2;
        const ATTACK: f32 = 0.002_600_780_3;
        const RELEASE: f32 = 0.000_115_734_05;
        let gain_scale = gain / 32768.0;
        let mut comp_gain = 1.0_f32;
        for (i, (dst, &sample)) in out.iter_mut().zip(input).enumerate() {
            let value = f32::from(sample) * gain_scale;
            self.high = c.hp_alpha * (self.high + value - self.prev);
            self.prev = value;
            self.low += c.low_alpha * (self.high - self.low);
            self.upper += c.presence_alpha * (self.high - self.upper);
            let shaped = self.high + self.low * c.warmth + (self.upper - self.low) * c.presence;
            let level = shaped.abs();
            let step = if level > self.envelope {
                ATTACK
            } else {
                RELEASE
            };
            self.envelope += step * (level - self.envelope);
            // Update compressor gain reduction every 8 samples (0.17 ms vs 8 ms
            // attack / 180 ms release), or immediately on threshold crossing.
            if self.envelope > THRESHOLD {
                if (i & 7) == 0 || comp_gain == 1.0 {
                    comp_gain = (THRESHOLD / self.envelope).powf(c.comp_exp);
                }
            } else {
                comp_gain = 1.0;
            }
            let compressed = shaped * comp_gain * c.makeup;
            *dst = (compressed.clamp(-LIMIT, LIMIT) * 32768.0) as i16;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sustained_twenty_ms_hops_trigger_fallback_before_eight_queued_frames() {
        let mut debt = 0;
        for _ in 0..5 {
            debt = next_lag_debt(debt, 20_000);
            assert!(debt < FALLBACK_DEBT_US);
        }
        assert_eq!(next_lag_debt(debt, 20_000), FALLBACK_DEBT_US);
        assert_eq!(next_lag_debt(30_000, 4_000), 24_000);
    }

    #[test]
    fn rnnoise_fallback_outputs_bounded_speech_and_zero_gain_is_silent() {
        let mut engine = ProcessedVoice::rnnoise();
        let mut speech_peak = 0;
        for hop in 0..45 {
            let frame: [i16; HOP] = std::array::from_fn(|i| {
                let t = (hop * HOP + i) as f32 / 48_000.0;
                let carrier = (t * std::f32::consts::TAU * 161.0).sin();
                let articulation = (t * std::f32::consts::TAU * 1200.0).sin() * 0.3;
                let noise = ((i * 97 + hop * 31) % 257) as f32 / 257.0 - 0.5;
                ((carrier + articulation + noise * 0.1) * 9000.0) as i16
            });
            let (natural, enhanced) = engine
                .process(
                    &frame,
                    InputProcessing {
                        gain_percent: 160,
                        strength: 60,
                    },
                )
                .unwrap();
            speech_peak = speech_peak.max(natural.iter().map(|x| x.unsigned_abs()).max().unwrap());
            assert!(enhanced.iter().all(|x| x.unsigned_abs() <= 29_220));
        }
        assert!(
            speech_peak > 1000,
            "RNNoise fallback suppressed the speech fixture"
        );
        let status = engine.diagnostics();
        assert_eq!(status.engine, "RNNoise fallback");
        assert_eq!(status.processed_hops, 45);
        assert!(status.total_processing_us >= status.max_processing_us);
        let (natural, enhanced) = engine
            .process(
                &[9000; HOP],
                InputProcessing {
                    gain_percent: 0,
                    strength: 80,
                },
            )
            .unwrap();
        assert_eq!(natural, [0; HOP]);
        assert_eq!(enhanced, [0; HOP]);
    }

    #[test]
    fn asymmetric_gain_zero_and_strength_update() {
        let input = [1200, -4100, 8000, -12000, 2400];
        let mut processor = VoiceProcessor::default();
        assert_eq!(
            processor.process(
                &input,
                InputProcessing {
                    gain_percent: 175,
                    strength: 0
                }
            ),
            [2100, -7175, 14000, -21000, 4200]
        );
        assert_eq!(
            processor.process(
                &input,
                InputProcessing {
                    gain_percent: 0,
                    strength: 100
                }
            ),
            [0; 5]
        );
        let enhanced = processor.process(
            &input,
            InputProcessing {
                gain_percent: 175,
                strength: 80,
            },
        );
        assert_ne!(enhanced, input);
        assert_ne!(enhanced, [2100, -7175, 14000, -21000, 4200]);
        assert!(
            enhanced
                .iter()
                .all(|sample| sample.unsigned_abs() <= 29_220)
        );
    }

    #[test]
    fn process_enhanced_matches_process_bit_for_bit() {
        let mut ref_engine = ProcessedVoice::rnnoise();
        let mut fast_engine = ProcessedVoice::rnnoise();
        let mut out = [0i16; HOP];
        for hop in 0..20 {
            let frame: [i16; HOP] = std::array::from_fn(|i| {
                let t = (hop * HOP + i) as f32 / 48_000.0;
                ((t * std::f32::consts::TAU * 220.0).sin() * 8500.0) as i16
            });
            let settings = if hop == 19 {
                InputProcessing {
                    gain_percent: 0,
                    strength: 75,
                }
            } else {
                InputProcessing {
                    gain_percent: 145,
                    strength: 65,
                }
            };
            let (_, expected) = ref_engine.process(&frame, settings).unwrap();
            fast_engine
                .process_enhanced(&frame, settings, &mut out)
                .unwrap();
            assert_eq!(out.as_slice(), expected.as_slice());
        }
    }
}
