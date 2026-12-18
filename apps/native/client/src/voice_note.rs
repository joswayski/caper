//! Voice messages: recording one from the composer and drawing its waveform.
//!
//! Recording opens its own private capture through the same libwebrtc
//! device module the Audio test uses (`media::mic_test`), so an active
//! call's microphone and publication are left exactly as they are. Each
//! frame goes through the call's microphone processing (input gain,
//! denoiser and the saved Voice enhancement strength) as it arrives, so the
//! message, its live meter and its waveform are what a call would send;
//! without that processing it records with the input gain alone. The
//! 48 kHz mono capture never leaves memory until it is encoded to AAC in MP4
//! by the bundled FFmpeg (16 kHz WAV without it) and uploaded as a voice
//! attachment with its 64 normalised peaks; the server normalises the file
//! and transcribes it (docs/media.md, "Voice messages").

use crate::media_gateway::Connection;
use crate::model::AttachmentKind;
use crate::uploads::{Body, Prepared, Scratch, VoiceUpload};
use crate::voice_media::mic_test::{MicTest, MicTestControl};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Peaks sent with every voice message.
pub const WAVEFORM_BARS: usize = 64;
/// Recording stops (and sends) here.
pub const MAX_DURATION: Duration = Duration::from_secs(10 * 60);
/// Anything shorter is discarded without uploading, like a tap.
pub const MIN_DURATION: Duration = Duration::from_secs(1);
/// The capture rate (`mic_test`).
pub const SAMPLE_RATE: u32 = 48_000;
/// The WAV fallback's rate: a third of the capture, plenty for speech.
const FALLBACK_RATE: u32 = 16_000;
/// The live meter: a new bar every 75 ms (6 px a bar: 80 px a second),
/// scrolling left between them.
pub const LIVE_INTERVAL: Duration = Duration::from_millis(75);
/// How far a live bar may fall below the one before it: to 35% of it, so
/// the gaps between words show.
const LIVE_FALL: f32 = 0.65;
/// Live bars kept: far more than the widest meter shows.
const LIVE_BARS: usize = 200;
/// The quietest level drawn above the baseline, in dBFS.
const FLOOR_DB: f32 = -50.0;

/// The update shine's five prismatic colours (`SHINE_COLORS`), randomized per
/// dictation session in [`StrataMeter`].
pub const PRISMATIC_PALETTE: [u32; 5] = [0xA780F2, 0x68AFEC, 0x63D2C1, 0xD7CD82, 0xE58BB7];
/// Caper botanical greens for the voice-note recording pill.
pub const BOTANICAL_PALETTE: [u32; 5] = [0x4CC970, 0x77A659, 0xB9D9A3, 0x638E46, 0xD8ECCB];
/// Slots in each of [`StrataMeter`]'s four staggered rings.
pub const STRATA_SLOTS: usize = 96;
/// Ring advance cadence for smooth 60+ fps sub-pixel drift.
pub const STRATA_SHIFT: Duration = Duration::from_millis(28);
const STRATA_ATTACKS: [f32; 4] = [0.36, 0.25, 0.17, 0.11];
const STRATA_DECAYS: [f32; 4] = [0.15, 0.095, 0.06, 0.036];
const STRATA_SCALES: [f32; 4] = [0.42, 0.68, 0.90, 1.08];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StrataTheme {
    Prismatic,
    Botanical,
}

/// Per-session colour order and organic turbulence for [`StrataMeter`].
#[derive(Clone, Copy, Debug)]
pub struct StrataSeed {
    pub colors: [u32; 5],
    pub freq_a: [f32; 4],
    pub freq_b: [f32; 4],
    pub phase_a: [f32; 4],
    pub phase_b: [f32; 4],
    pub speed: [f32; 4],
    pub turbulence: [f32; 4],
}

impl StrataSeed {
    /// Deterministic from `seed` (pass a time/counter hash for per-session variety).
    pub fn from_seed(theme: StrataTheme, mut state: u64) -> Self {
        if state == 0 {
            state = 0x9E37_79B9_7F4A_7C15;
        }
        let mut next_f32 = || -> f32 {
            // SplitMix64 step
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            let bits = z ^ (z >> 31);
            ((bits >> 40) as f32) / ((1u32 << 24) as f32)
        };
        let mut colors = match theme {
            StrataTheme::Prismatic => PRISMATIC_PALETTE,
            StrataTheme::Botanical => BOTANICAL_PALETTE,
        };
        if theme == StrataTheme::Prismatic {
            for i in (1..colors.len()).rev() {
                let j = ((next_f32() * (i + 1) as f32) as usize).min(i);
                colors.swap(i, j);
            }
        } else {
            let offset = ((next_f32() * colors.len() as f32) as usize) % colors.len();
            colors.rotate_left(offset);
        }
        let mut range = |min: f32, max: f32| min + next_f32() * (max - min);
        let tau = std::f32::consts::TAU;
        Self {
            colors,
            freq_a: [
                range(10.0, 15.0),
                range(13.0, 19.0),
                range(15.0, 22.0),
                range(18.0, 26.0),
            ],
            freq_b: [
                range(21.0, 29.0),
                range(25.0, 34.0),
                range(28.0, 38.0),
                range(32.0, 44.0),
            ],
            phase_a: [
                range(0.0, tau),
                range(0.0, tau),
                range(0.0, tau),
                range(0.0, tau),
            ],
            phase_b: [
                range(0.0, tau),
                range(0.0, tau),
                range(0.0, tau),
                range(0.0, tau),
            ],
            speed: [
                range(2.6, 3.8),
                range(3.2, 4.6),
                range(3.8, 5.2),
                range(4.2, 5.8),
            ],
            turbulence: [
                range(0.05, 0.10),
                range(0.08, 0.14),
                range(0.10, 0.17),
                range(0.12, 0.20),
            ],
        }
    }

    pub fn random(theme: StrataTheme) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0xCAFE_BABE, |d| d.as_nanos() as u64);
        Self::from_seed(theme, nanos)
    }

    /// Deterministic prismatic seed derived from a voice note's waveform peaks so each
    /// sent voice note keeps its own vibrant palette across redraws.
    pub fn from_waveform(peaks: &[u8]) -> Self {
        let mut h: u64 = 0xcbf29ce484222325;
        for &b in peaks {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
        Self::from_seed(StrataTheme::Prismatic, h)
    }
}

/// Wide smooth left fade (left 38%) and soft right entry (right 6%).
pub fn strata_envelope(u: f32) -> f32 {
    let half_pi = std::f32::consts::FRAC_PI_2;
    let left = ((u.clamp(0.0, 1.0) / 0.38).min(1.0) * half_pi).sin();
    let right = (((1.0 - u.clamp(0.0, 1.0)) / 0.06).min(1.0) * half_pi).sin();
    left.powf(1.65) * right.powf(1.15)
}

/// Maps perceptual loudness (0–1) to responsive visual energy for [`StrataMeter`].
pub fn strata_level(loudness: f32) -> f32 {
    ((loudness - 0.14) / 0.38).clamp(0.0, 1.0).powf(0.7)
}

/// Four-layer Multi-strata Signal Drift state shared by Windows and Linux.
pub struct StrataMeter {
    pub theme: StrataTheme,
    pub seed: StrataSeed,
    rings: [[f32; STRATA_SLOTS]; 4],
    amps: [f32; 4],
    latest: f32,
    last_shift: Option<Instant>,
    started: Instant,
}

impl StrataMeter {
    pub fn new(theme: StrataTheme) -> Self {
        Self::with_seed(theme, StrataSeed::random(theme))
    }

    pub fn with_seed(theme: StrataTheme, seed: StrataSeed) -> Self {
        Self {
            theme,
            seed,
            rings: [[0.0; STRATA_SLOTS]; 4],
            amps: [0.02; 4],
            latest: 0.0,
            last_shift: None,
            started: Instant::now(),
        }
    }

    /// Feeds one perceptual loudness reading (0–1).
    pub fn sample(&mut self, loudness: f32) {
        self.latest = (self.latest * 0.72).max(strata_level(loudness));
    }

    /// Advances the staggered rings and returns `(subpixel_frac, elapsed_secs)`.
    pub fn step(&mut self, now: Instant, reduced_motion: bool) -> (f32, f32) {
        let target = self.latest;
        self.latest *= 0.90;
        for k in 0..4 {
            let rate = if target > self.amps[k] {
                STRATA_ATTACKS[k]
            } else {
                STRATA_DECAYS[k]
            };
            self.amps[k] += (target - self.amps[k]) * rate;
        }
        let interval = if reduced_motion {
            Duration::from_millis(110)
        } else {
            STRATA_SHIFT
        };
        let Some(last) = self.last_shift else {
            self.last_shift = Some(now);
            return (0.0, 0.0);
        };
        let elapsed = now.saturating_duration_since(last);
        if elapsed >= interval {
            let shifts = (elapsed.as_millis() / interval.as_millis()).min(3) as usize;
            self.last_shift = Some(if elapsed > interval * 3 {
                now
            } else {
                last + interval * shifts as u32
            });
            for _ in 0..shifts {
                for k in 0..4 {
                    self.rings[k].copy_within(1..STRATA_SLOTS, 0);
                    self.rings[k][STRATA_SLOTS - 1] = self.amps[k];
                }
            }
        }
        let frac = if reduced_motion {
            0.0
        } else {
            self.last_shift.map_or(0.0, |since| {
                (now.saturating_duration_since(since).as_secs_f32() / interval.as_secs_f32())
                    .clamp(0.0, 1.0)
            })
        };
        let t = if reduced_motion {
            0.0
        } else {
            now.saturating_duration_since(self.started).as_secs_f32()
        };
        (frac, t)
    }

    /// Returns `(subpixel_frac, elapsed_secs)` for the current frame without advancing rings.
    pub fn phase(&self, now: Instant, reduced_motion: bool) -> (f32, f32) {
        if reduced_motion {
            return (0.0, 0.0);
        }
        let frac = self.last_shift.map_or(0.0, |since| {
            (now.saturating_duration_since(since).as_secs_f32() / STRATA_SHIFT.as_secs_f32())
                .clamp(0.0, 1.0)
        });
        let t = now.saturating_duration_since(self.started).as_secs_f32();
        (frac, t)
    }

    /// Computes half-height amplitude offsets for stratum `k` (0 = innermost, 3 = outermost)
    /// across `pts` evenly spaced horizontal samples.
    pub fn profile(&self, k: usize, pts: usize, height: f32, frac: f32, t: f32) -> Vec<f32> {
        let ring = &self.rings[k];
        let max_amp = height * 0.45 * STRATA_SCALES[k];
        let fa = self.seed.freq_a[k];
        let fb = self.seed.freq_b[k];
        let pa = self.seed.phase_a[k];
        let pb = self.seed.phase_b[k];
        let sp = self.seed.speed[k];
        let turb = self.seed.turbulence[k];
        let denom = (pts.saturating_sub(1)).max(1) as f32;
        (0..pts)
            .map(|i| {
                let u = i as f32 / denom;
                let env = strata_envelope(u);
                let pos = u * (STRATA_SLOTS - 2) as f32 + frac;
                let lo = (pos.floor() as usize).min(STRATA_SLOTS - 2);
                let hi = lo + 1;
                let m = pos - lo as f32;
                let cm = (1.0 - (m * std::f32::consts::PI).cos()) * 0.5;
                let v = ring[lo] * (1.0 - cm) + ring[hi] * cm;
                let active_mix = (v * 3.5).min(1.0);
                let ripple = 1.0
                    + active_mix
                        * turb
                        * ((u * fa - t * sp + pa).sin() * 0.65
                            + (u * fb + t * sp * 0.62 + pb).sin() * 0.35);
                (0.55 * env).max(v.powf(0.88) * ripple * max_amp * env)
            })
            .collect()
    }

    /// Computes static smoothed Multi-strata half-height offsets from recorded waveform
    /// `peaks` (0–255) for the inline voice-note preview pill.
    pub fn preview_profile(
        seed: &StrataSeed,
        peaks: &[u8],
        k: usize,
        pts: usize,
        height: f32,
    ) -> Vec<f32> {
        const RADII: [f32; 4] = [0.25, 0.7, 1.5, 2.6];
        let max_amp = height * 0.45 * STRATA_SCALES[k];
        let fa = seed.freq_a[k];
        let pa = seed.phase_a[k];
        let turb = seed.turbulence[k] * 0.6;
        let radius = RADII[k];
        let denom = (pts.saturating_sub(1)).max(1) as f32;

        let sample_peak = |u: f32| -> f32 {
            if peaks.is_empty() {
                return 0.18;
            }
            let center = u * (peaks.len().saturating_sub(1)) as f32;
            let span = (radius * 2.0).ceil() as isize;
            let base = center.round() as isize;
            let last = (peaks.len() - 1) as isize;
            let mut sum = 0.0_f32;
            let mut weight = 0.0_f32;
            for d in -span..=span {
                let idx = (base + d).clamp(0, last) as usize;
                let w = (-((d as f32) * (d as f32)) / (2.0 * radius * radius)).exp();
                sum += (peaks[idx] as f32 / 255.0) * w;
                weight += w;
            }
            if weight > 0.0 { sum / weight } else { 0.18 }
        };

        (0..pts)
            .map(|i| {
                let u = i as f32 / denom;
                let edge_l = ((u / 0.08).min(1.0) * std::f32::consts::FRAC_PI_2).sin();
                let edge_r = (((1.0 - u) / 0.08).min(1.0) * std::f32::consts::FRAC_PI_2).sin();
                let env = (edge_l * edge_r).max(0.18);
                let v = sample_peak(u).powf(0.78).clamp(0.06, 1.0);
                let ripple = 1.0 + turb * (u * fa * 0.65 + pa).sin();
                (0.8 * env).max(v * ripple * max_amp * env)
            })
            .collect()
    }
}

pub const ACCESS_NEEDED: &str = "Microphone access is needed to record voice messages.";
pub const NO_MICROPHONE: &str =
    "No microphone is available. Connect one or choose another input in Audio settings.";

/// A level on the perceptual scale the waveforms use: dBFS in [-50, 0]
/// mapped linearly to [0, 1]. `amplitude` is RMS as a fraction of full scale.
/// The dictated words to insert between `before` and `after` (the draft
/// either side of the caret), spaced from the words around them.
pub fn dictation_text(before: &str, after: &str, words: &str) -> String {
    let mut text = words.trim().to_owned();
    if text.is_empty() {
        return text;
    }
    if before.chars().last().is_some_and(|c| !c.is_whitespace()) {
        text.insert(0, ' ');
    }
    if after
        .chars()
        .next()
        .is_some_and(|c| !c.is_whitespace() && !".,!?;:)".contains(c))
    {
        text.push(' ');
    }
    text
}

/// Why a dictation (`POST /api/dictation`) failed, by status (`None`: no answer).
pub fn dictation_error(status: Option<u16>) -> &'static str {
    match status {
        None => "Check your connection and try again.",
        Some(429) => "You’ve dictated a lot this hour. Try again later.",
        Some(413) => "Dictation is limited to 10 minutes.",
        Some(503) => "Dictation isn’t available right now.",
        Some(_) => "Transcription failed. Try again.",
    }
}

pub fn perceptual(amplitude: f32) -> f32 {
    if amplitude <= 0.0 || !amplitude.is_finite() {
        return 0.0;
    }
    ((20.0 * amplitude.log10() - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0)
}

/// The uploaded waveform: the RMS of each of `bars` equal slices of the
/// whole recording on the perceptual scale, smoothed by a 3-tap moving
/// average, then normalised so the loudest slice is 255. Silence (or no
/// audio) is all zeros.
pub fn waveform(samples: &[i16], bars: usize) -> Vec<u8> {
    if samples.is_empty() || bars == 0 {
        return vec![0; bars];
    }
    let levels: Vec<f32> = (0..bars)
        .map(|bar| {
            let start = (bar * samples.len() / bars).min(samples.len() - 1);
            let end = ((bar + 1) * samples.len() / bars).clamp(start + 1, samples.len());
            let slice = &samples[start..end];
            let power = slice
                .iter()
                .map(|sample| (f64::from(*sample) / 32_768.0).powi(2))
                .sum::<f64>()
                / slice.len() as f64;
            perceptual(power.sqrt() as f32)
        })
        .collect();
    let smoothed = smooth(&levels);
    let loudest = smoothed.iter().copied().fold(0.0_f32, f32::max);
    if loudest <= 0.0 {
        return vec![0; bars];
    }
    smoothed
        .iter()
        .map(|level| (level / loudest * 255.0).round().clamp(0.0, 255.0) as u8)
        .collect()
}

/// A 3-tap moving average; the ends average the neighbours they have.
pub fn smooth(levels: &[f32]) -> Vec<f32> {
    (0..levels.len())
        .map(|index| {
            let window = &levels[index.saturating_sub(1)..(index + 2).min(levels.len())];
            window.iter().sum::<f32>() / window.len() as f32
        })
        .collect()
}

/// The live recording meter's bars: each is the loudest level read during
/// its `LIVE_INTERVAL`, never below 35% of the bar before it, so syllables
/// stand out and quiet gaps between words show.
#[derive(Default)]
pub struct LiveMeter {
    /// Perceptual levels (0–1), oldest first.
    pub bars: VecDeque<f32>,
    /// The loudest level since the newest bar.
    peak: f32,
    /// When the newest bar was due; `None` until the first level.
    due: Option<Instant>,
}

impl LiveMeter {
    /// Takes one perceptual input level and adds at most one bar, every
    /// `LIVE_INTERVAL` at a constant cadence. After a stall it restarts from
    /// `now` instead of catching up.
    pub fn sample(&mut self, level: f32, now: Instant) {
        self.peak = self.peak.max(level);
        let Some(due) = self.due else {
            // The first bar is due one interval from the first level.
            self.due = Some(now);
            return;
        };
        let since = now.saturating_duration_since(due);
        if since < LIVE_INTERVAL {
            return;
        }
        let previous = self.bars.back().copied().unwrap_or(0.0);
        let bar = self.peak.max(previous * (1.0 - LIVE_FALL));
        self.bars.push_back(bar);
        while self.bars.len() > LIVE_BARS {
            self.bars.pop_front();
        }
        self.peak = 0.0;
        self.due = Some(if since > 3 * LIVE_INTERVAL {
            now
        } else {
            due + LIVE_INTERVAL
        });
    }

    /// The bar still forming: the loudest level since the newest bar, or that
    /// bar's fall. Drawn at the right edge, so speech shows at once.
    pub fn pending(&self) -> f32 {
        let previous = self.bars.back().copied().unwrap_or(0.0);
        self.peak.max(previous * (1.0 - LIVE_FALL))
    }

    /// How far (in bar steps) the bars have scrolled since the newest one. It
    /// keeps sliding past one step while a bar is late instead of pausing, so
    /// the late bar lands where the slide has got to, up to the three steps
    /// after which the cadence restarts.
    pub fn scroll(&self, now: Instant) -> f32 {
        self.due.map_or(1.0, |due| {
            (now.saturating_duration_since(due).as_secs_f32() / LIVE_INTERVAL.as_secs_f32())
                .clamp(0.0, 3.0)
        })
    }
}

/// A live bar's drawn height (0–1): speech sits around -35 to -12 dBFS, so
/// that band is stretched to the meter's full height.
pub fn live_shape(level: f32) -> f32 {
    ((level - 0.28) / 0.47).clamp(0.0, 1.0).powf(1.2)
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn encode_base64(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let value = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for index in 0..4 {
            if index <= chunk.len() {
                text.push(ALPHABET[(value >> (18 - 6 * index) & 63) as usize] as char);
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// Standard base64, padded or not; anything else is `None`.
pub fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    if text.len() % 4 == 1 {
        return None;
    }
    let mut bytes = Vec::with_capacity(text.len() * 3 / 4);
    let mut value = 0_u32;
    let mut bits = 0;
    for character in text.bytes() {
        let digit = ALPHABET.iter().position(|known| *known == character)? as u32;
        value = (value << 6) | digit;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((value >> bits) as u8);
        }
    }
    Some(bytes)
}

/// `count` bar heights (0–1) from any number of values, by linear
/// interpolation across the whole waveform (first bar at the first value,
/// last bar at the last).
pub fn resample(values: &[u8], count: usize) -> Vec<f32> {
    match values {
        [] => vec![0.0; count],
        [only] => vec![f32::from(*only) / 255.0; count],
        _ => (0..count)
            .map(|bar| {
                let at = if count > 1 {
                    bar as f32 * (values.len() - 1) as f32 / (count - 1) as f32
                } else {
                    (values.len() - 1) as f32 / 2.0
                };
                let low = at.floor() as usize;
                let high = (low + 1).min(values.len() - 1);
                let t = at - low as f32;
                (f32::from(values[low]) * (1.0 - t) + f32::from(values[high]) * t) / 255.0
            })
            .collect(),
    }
}

/// A message's bars: its decoded waveform, or flat (all zero, drawn at the
/// minimum height) when it has none or it does not decode.
pub fn bars(waveform: Option<&str>, count: usize) -> Vec<f32> {
    waveform
        .and_then(decode_base64)
        .filter(|peaks| !peaks.is_empty())
        .map_or_else(|| vec![0.0; count], |peaks| resample(&peaks, count))
}

/// "0:07", "10:00": minutes and seconds, as the composer timer and the
/// player read.
pub fn duration_label(ms: u64) -> String {
    crate::player::time_label(ms)
}

/// A mono 16-bit PCM WAV file.
pub fn wav(samples: &[i16], rate: u32) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&16_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

/// 48 kHz to 16 kHz by averaging each three samples (a simple low-pass).
fn downsample_by_three(samples: &[i16]) -> Vec<i16> {
    samples
        .chunks(3)
        .map(|chunk| {
            (chunk.iter().map(|&sample| i32::from(sample)).sum::<i32>() / chunk.len() as i32) as i16
        })
        .collect()
}

fn duration_ms(samples: usize) -> u64 {
    (samples as u64 * 1000 / u64::from(SAMPLE_RATE)).max(1)
}

/// The upload for a recording: AAC in MP4 with FFmpeg (mono, 48 kbps,
/// about 360 KB a minute), otherwise a 16 kHz WAV. Either way the server
/// transcodes voice messages, so every client can play every one.
pub fn prepare(samples: &[i16], ffmpeg: Option<&Path>) -> Result<Prepared, String> {
    if samples.is_empty() {
        return Err("No microphone audio was recorded.".into());
    }
    let waveform = encode_base64(&waveform(samples, WAVEFORM_BARS));
    let duration = duration_ms(samples.len());
    let (name, content_type, bytes) = match ffmpeg.map(|binary| encode_aac(binary, samples)) {
        Some(Ok(bytes)) => ("voice-message.m4a", "audio/mp4", bytes),
        // A broken or missing FFmpeg still sends the message.
        _ => (
            "voice-message.wav",
            "audio/wav",
            wav(&downsample_by_three(samples), FALLBACK_RATE),
        ),
    };
    let size = bytes.len() as u64;
    Ok(Prepared {
        name: name.into(),
        content_type: content_type.into(),
        kind: AttachmentKind::Audio,
        source_size: size,
        size,
        body: Body::Memory(bytes.into()),
        width: None,
        height: None,
        duration_ms: Some(duration),
        preview: None,
        thumbnail: None,
        voice: Some(VoiceUpload {
            waveform: Some(waveform),
        }),
    })
}

/// Live dictation's frames: 100 ms of 16 kHz mono audio (the API takes 20
/// to 250 ms each).
const LIVE_FRAME: usize = FALLBACK_RATE as usize / 10;
/// The shortest frame the API takes: 20 ms.
const LIVE_MIN_FRAME: usize = FALLBACK_RATE as usize / 50;
/// After Done, the last words get this long before the recording is sent
/// instead.
pub const LIVE_FINISH: Duration = Duration::from_secs(15);

/// The recorder's 48 kHz frames as 100 ms frames of 16 kHz 16-bit
/// little-endian PCM, each three samples averaged as in the WAV fallback.
#[derive(Default)]
struct LivePcm {
    /// Capture samples short of a whole three.
    carry: Vec<i16>,
    /// 16 kHz samples short of a whole frame.
    samples: Vec<i16>,
}

impl LivePcm {
    /// Takes captured samples; returns every whole frame they complete.
    fn push(&mut self, captured: &[i16]) -> Vec<Vec<u8>> {
        self.carry.extend_from_slice(captured);
        let whole = self.carry.len() / 3 * 3;
        self.samples
            .extend(downsample_by_three(&self.carry[..whole]));
        self.carry.drain(..whole);
        let mut frames = Vec::new();
        while self.samples.len() >= LIVE_FRAME {
            frames.push(le_bytes(&self.samples[..LIVE_FRAME]));
            self.samples.drain(..LIVE_FRAME);
        }
        frames
    }

    /// At Done: what is left, if it is long enough to send.
    fn rest(&mut self) -> Option<Vec<u8>> {
        let rest = std::mem::take(&mut self.samples);
        (rest.len() >= LIVE_MIN_FRAME).then(|| le_bytes(&rest))
    }
}

fn le_bytes(samples: &[i16]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|sample| sample.to_le_bytes())
        .collect()
}

/// A frame from `/api/dictation/live`.
#[derive(Debug, PartialEq)]
enum LiveReply {
    /// The whole transcript so far, replacing what is shown.
    Words(String),
    /// Every word, after Done; empty when no speech was heard.
    Done(String),
    Failed,
}

fn live_reply(frame: &str) -> Option<LiveReply> {
    let value: serde_json::Value = serde_json::from_str(frame).ok()?;
    let text = value["text"].as_str().unwrap_or_default();
    match value["type"].as_str()? {
        "text" => Some(LiveReply::Words(text.to_owned())),
        "done" => Some(LiveReply::Done(text.trim().to_owned())),
        "failed" => Some(LiveReply::Failed),
        _ => None,
    }
}

/// Live dictation (`/api/dictation/live`, docs/media.md): the recording
/// streams to the API on its own thread, which sends back the words so far
/// while the person speaks. Audio recorded while the socket opens waits for
/// it (the connection gives up after a few seconds, and then live words with
/// it, not the recording). Dropping it closes the socket, which discards.
pub struct LiveDictation {
    audio: Sender<Vec<i16>>,
    words: Arc<Mutex<String>>,
    /// When Done was pressed.
    finished: Arc<Mutex<Option<Instant>>>,
    closed: Arc<AtomicBool>,
    result: Receiver<Option<String>>,
}

impl LiveDictation {
    /// Opens the socket on `base`'s API (`wss` for https, `ws` otherwise).
    /// `wake` redraws the client when the words change.
    pub fn start(base: &url::Url, token: String, wake: impl Fn() + Send + 'static) -> Self {
        let (audio, captured) = mpsc::channel();
        let (answer, result) = mpsc::channel();
        let live = Self {
            audio,
            words: Arc::default(),
            finished: Arc::default(),
            closed: Arc::default(),
            result,
        };
        let endpoint = base.join("api/dictation/live").ok().and_then(|mut url| {
            let scheme = if base.scheme() == "https" {
                "wss"
            } else {
                "ws"
            };
            url.set_scheme(scheme).ok()?;
            Some(url)
        });
        let (words, finished, closed) = (
            live.words.clone(),
            live.finished.clone(),
            live.closed.clone(),
        );
        std::thread::spawn(move || {
            let text = endpoint.and_then(|endpoint| {
                stream_live(
                    &endpoint, &token, &captured, &words, &finished, &closed, &wake,
                )
            });
            let _ = answer.send(text);
        });
        live
    }

    /// The words so far.
    pub fn words(&self) -> String {
        self.words
            .lock()
            .map(|words| words.clone())
            .unwrap_or_default()
    }

    /// Done: the rest of the audio goes, then the request for every word.
    pub fn finish(&self) {
        if let Ok(mut finished) = self.finished.lock() {
            finished.get_or_insert_with(Instant::now);
        }
    }

    /// Done's words (empty when no speech was heard), waiting at most
    /// [`LIVE_FINISH`] from Done. `None` (no connection, `failed`, a dropped
    /// socket or no answer in time) means the recording is sent instead.
    pub fn wait(self) -> Option<String> {
        self.finish();
        let deadline = self
            .finished
            .lock()
            .ok()
            .and_then(|finished| *finished)
            .map_or_else(Instant::now, |at| at + LIVE_FINISH);
        self.result
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()
            .flatten()
    }
}

impl Drop for LiveDictation {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

/// The socket's side of a [`LiveDictation`]: Done's words, or `None`.
fn stream_live(
    endpoint: &url::Url,
    token: &str,
    captured: &Receiver<Vec<i16>>,
    words: &Mutex<String>,
    finished: &Mutex<Option<Instant>>,
    closed: &Arc<AtomicBool>,
    wake: &dyn Fn(),
) -> Option<String> {
    use tungstenite::{Error, Message};
    let timed_out = |error: &Error| {
        matches!(error, Error::Io(error) if matches!(
            error.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ))
    };
    // A send that timed out is queued; the next one or `flush` writes it.
    let sent = |result: Result<(), Error>| result.as_ref().map_or_else(timed_out, |_| true);
    let mut connection = Connection::open(endpoint, Some(token), closed).ok()?;
    let socket = &mut connection.socket;
    let mut pcm = LivePcm::default();
    let mut deadline = None;
    let text = loop {
        if closed.load(Ordering::Relaxed) {
            break None;
        }
        // Read before the audio, so every frame recorded before Done goes
        // ahead of it.
        let done = finished.lock().ok().and_then(|finished| *finished);
        let mut frames: Vec<Vec<u8>> = captured
            .try_iter()
            .flat_map(|samples| pcm.push(&samples))
            .collect();
        let finishing = deadline.is_none() && done.is_some();
        if finishing {
            frames.extend(pcm.rest());
        }
        if !frames
            .into_iter()
            .all(|frame| sent(socket.send(Message::Binary(frame.into()))))
        {
            break None;
        }
        if finishing {
            if !sent(socket.send(Message::Text(r#"{"type":"done"}"#.into()))) {
                break None;
            }
            deadline = done.map(|at| at + LIVE_FINISH);
        } else if !sent(socket.flush()) {
            break None;
        }
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            break None;
        }
        // Waits for a frame up to the connection's short read timeout.
        match socket.read() {
            Ok(Message::Text(frame)) => match live_reply(&frame) {
                Some(LiveReply::Words(text)) if deadline.is_none() => {
                    if let Ok(mut words) = words.lock()
                        && *words != text
                    {
                        *words = text;
                        drop(words);
                        wake();
                    }
                }
                Some(LiveReply::Done(text)) => break Some(text),
                Some(LiveReply::Failed) => break None,
                _ => {}
            },
            Ok(Message::Close(_)) => break None,
            Ok(_) => {}
            Err(error) if timed_out(&error) => {}
            Err(_) => break None,
        }
    };
    let _ = connection.socket.close(None);
    text
}

/// FFmpeg's MP4 muxer needs a seekable output, so both ends are owner-only
/// scratch files that are removed when this returns.
fn encode_aac(binary: &Path, samples: &[i16]) -> Result<Vec<u8>, String> {
    let input = Scratch::new("wav");
    std::fs::write(input.path(), wav(samples, SAMPLE_RATE)).map_err(|error| error.to_string())?;
    let output = Scratch::new("m4a");
    let mut command = crate::ffmpeg::command(binary);
    if crate::ffmpeg::is_helper(binary) {
        command.arg("voice").arg(input.path()).arg(output.path());
    } else {
        command
            .args(["-loglevel", "error", "-y", "-i"])
            .arg(input.path())
            .args(["-vn", "-ac", "1", "-c:a", "aac", "-b:a", "48k"])
            .args(["-movflags", "+faststart", "-f", "mp4"])
            .arg(output.path());
    }
    let status = command
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|error| error.to_string())?;
    if !status.success() {
        return Err("FFmpeg could not encode the voice message".into());
    }
    let bytes = std::fs::read(output.path()).map_err(|error| error.to_string())?;
    if bytes.len() < 8 || &bytes[4..8] != b"ftyp" {
        return Err("FFmpeg wrote no MP4".into());
    }
    Ok(bytes)
}

pub enum RecorderEvent {
    /// The microphone is open: the timer starts now.
    Started,
    /// Shorter than [`MIN_DURATION`]: nothing to upload.
    TooShort,
    /// Stopped (by Send or at 10:00) and encoded, ready to upload.
    Ready(Box<Prepared>),
    Failed(String),
}

/// What the composer says when a recording ended early on a lost microphone
/// (web's sentence).
pub const INPUT_LOST: &str = "The microphone disconnected, so the recording stopped.";

/// One recording, on its own thread. Dropping it discards the recording.
pub struct Recorder {
    control: MicTestControl,
    events: Receiver<RecorderEvent>,
    /// Final 48 kHz mono PCM samples (including any resumed prefix), populated
    /// right before [`RecorderEvent::Ready`] is sent so a voice note can resume.
    samples: Arc<Mutex<Vec<i16>>>,
}

impl Recorder {
    /// Opens `input` (`None`: the system default microphone). The input
    /// volume preference (`gain_percent`) and the Voice enhancement
    /// `strength` apply to what is sent, as in a call. A dictation also
    /// streams the processed audio to `live` as it is recorded. `wake`
    /// redraws the client when the recorder has news.
    pub fn start(
        input: Option<String>,
        gain_percent: u16,
        strength: u8,
        live: Option<&LiveDictation>,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        Self::start_with_prefix(Vec::new(), input, gain_percent, strength, live, wake)
    }

    /// Starts a recording that appends onto `prefix` (48 kHz mono PCM from an
    /// earlier voice-note take), enforcing the combined [`MAX_DURATION`] cap.
    pub fn start_with_prefix(
        prefix: Vec<i16>,
        input: Option<String>,
        gain_percent: u16,
        strength: u8,
        live: Option<&LiveDictation>,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let control = MicTestControl::new();
        if let Some(live) = live {
            control.stream_voice_message(live.audio.clone());
        }
        let (sender, events) = mpsc::channel();
        let worker = control.clone();
        let captured_samples: Arc<Mutex<Vec<i16>>> = Arc::default();
        let store = captured_samples.clone();
        std::thread::spawn(move || {
            let send = |event| {
                let _ = sender.send(event);
                wake();
            };
            let result = (|| -> Result<Option<Prepared>, String> {
                let prefix_ms = (prefix.len() as u64) * 1000 / u64::from(SAMPLE_RATE);
                let remaining = MAX_DURATION.saturating_sub(Duration::from_millis(prefix_ms));
                if remaining.is_zero() {
                    return if prefix.is_empty() {
                        Ok(None)
                    } else {
                        if let Ok(mut guard) = store.lock() {
                            *guard = prefix.clone();
                        }
                        prepare(&prefix, crate::ffmpeg::binary()).map(Some)
                    };
                }
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|_| ACCESS_NEEDED.to_owned())?;
                let mut test = runtime
                    .block_on(MicTest::start(worker.clone(), input.as_deref(), None))
                    .map_err(|error| start_failure(&error).to_owned())?;
                send(RecorderEvent::Started);
                let recorded = runtime.block_on(test.record_voice_message(
                    remaining,
                    gain_percent.min(200),
                    strength.min(100),
                ));
                test.stop();
                drop(test);
                let mut samples = prefix;
                samples.extend(recorded?);
                if samples.len() < (MIN_DURATION.as_millis() as usize) * SAMPLE_RATE as usize / 1000
                {
                    return Ok(None);
                }
                let prepared = prepare(&samples, crate::ffmpeg::binary())?;
                if let Ok(mut guard) = store.lock() {
                    *guard = samples;
                }
                Ok(Some(prepared))
            })();
            // A discarded recording has dropped the receiver: nothing arrives.
            send(match result {
                Ok(Some(prepared)) => RecorderEvent::Ready(Box::new(prepared)),
                Ok(None) => RecorderEvent::TooShort,
                Err(error) => RecorderEvent::Failed(error),
            });
        });
        Self {
            control,
            events,
            samples: captured_samples,
        }
    }

    /// Takes the combined 48 kHz mono PCM after [`RecorderEvent::Ready`], so a
    /// stopped voice note can be resumed without re-decoding.
    pub fn take_samples(&self) -> Vec<i16> {
        self.samples
            .lock()
            .map(|mut guard| std::mem::take(&mut *guard))
            .unwrap_or_default()
    }

    /// Stop and send what was recorded.
    pub fn finish(&self) {
        self.control.finish_recording();
    }

    /// RMS (0–1) of the latest processed frame.
    pub fn level(&self) -> f32 {
        self.control.input_level()
    }

    /// Whether the recording stopped by itself because its microphone went
    /// away. What it had is kept, and the composer says [`INPUT_LOST`].
    pub fn input_lost(&self) -> bool {
        self.control.input_lost()
    }

    pub fn poll(&self) -> Option<RecorderEvent> {
        match self.events.try_recv() {
            Ok(event) => Some(event),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(RecorderEvent::Failed(ACCESS_NEEDED.into())),
        }
    }
}

impl Drop for Recorder {
    /// Closes the microphone at once; the thread's late result goes nowhere.
    fn drop(&mut self) {
        self.control.cancel();
    }
}

/// What the composer says when the microphone did not open.
fn start_failure(error: &str) -> &'static str {
    if error.contains("unavailable") {
        NO_MICROPHONE
    } else {
        ACCESS_NEEDED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictated_words_go_in_at_the_caret_spaced_from_their_neighbours() {
        assert_eq!(dictation_text("", "", "  hello there "), "hello there");
        assert_eq!(dictation_text("see you", "", "at five"), " at five");
        assert_eq!(dictation_text("see you ", "", "at five"), "at five");
        assert_eq!(dictation_text("", "tomorrow", "see you"), "see you ");
        assert_eq!(
            dictation_text("ok", ", thanks", "sounds good"),
            " sounds good"
        );
        assert_eq!(dictation_text("a", "b", " \n"), "");
        assert!(dictation_error(Some(429)).contains("this hour"));
        assert!(dictation_error(Some(413)).contains("10 minutes"));
        assert_eq!(
            dictation_error(Some(502)),
            "Transcription failed. Try again."
        );
        assert!(dictation_error(None).contains("connection"));
    }

    #[test]
    fn live_audio_goes_as_100_ms_frames_of_16_khz_little_endian_pcm() {
        let mut pcm = LivePcm::default();
        // A ramp: each three samples average to the middle one.
        let capture: Vec<i16> = (0..4_800).map(|index| index as i16).collect();
        let mut frames = Vec::new();
        for chunk in capture.chunks(480) {
            frames.extend(pcm.push(chunk));
        }
        assert_eq!(frames.len(), 1, "4,800 samples at 48 kHz are 100 ms");
        assert_eq!(frames[0].len(), 3_200, "1,600 samples, two bytes each");
        assert_eq!(&frames[0][..4], &[1, 0, 4, 0], "little-endian, averaged");
        assert_eq!(&frames[0][3_198..], &4_798_i16.to_le_bytes());
        assert!(pcm.push(&[-2, -2, -2, -3, -3, -3, 9]).is_empty());
        assert_eq!(pcm.samples, [-2, -3]);
        assert_eq!(pcm.carry, [9], "a partial three waits for the next frame");
        assert!(pcm.push(&vec![-300; 955]).is_empty());
        let rest = pcm.rest().unwrap();
        assert_eq!(rest.len(), 640, "the 20 ms left at Done goes on its own");
        assert_eq!(&rest[..4], &[0xfe, 0xff, 0xfd, 0xff]);
        assert_eq!(
            &rest[4..6],
            &(-197_i16).to_le_bytes(),
            "9 joins the next two"
        );
        assert!(pcm.push(&[5; 3]).is_empty());
        assert_eq!(pcm.rest(), None, "under 20 ms stays unsent at Done");
    }

    #[test]
    fn live_replies_replace_the_words_then_finish_or_fail() {
        assert_eq!(
            live_reply(r#"{"type":"text","text":"so far "}"#),
            Some(LiveReply::Words("so far ".into()))
        );
        assert_eq!(
            live_reply(r#"{"type":"done","text":" every word "}"#),
            Some(LiveReply::Done("every word".into()))
        );
        assert_eq!(
            live_reply(r#"{"type":"done","text":""}"#),
            Some(LiveReply::Done(String::new())),
            "no speech is an empty answer, not a failure"
        );
        assert_eq!(live_reply(r#"{"type":"failed"}"#), Some(LiveReply::Failed));
        assert_eq!(live_reply(r#"{"type":"later"}"#), None);
        assert_eq!(live_reply("not json"), None);
    }

    #[test]
    #[allow(clippy::result_large_err)]
    fn live_dictation_streams_audio_shows_words_and_answers_done() {
        use std::net::TcpListener;
        use tungstenite::Message;
        use tungstenite::handshake::server::{Request, Response};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut socket =
                tungstenite::accept_hdr(stream, |request: &Request, response: Response| {
                    assert_eq!(request.uri().path(), "/api/dictation/live");
                    assert_eq!(request.headers()["authorization"], "Bearer secret");
                    Ok(response)
                })
                .unwrap();
            let mut frames = Vec::new();
            loop {
                match socket.read().unwrap() {
                    Message::Binary(frame) => {
                        frames.push(frame.len());
                        if frames.len() == 2 {
                            let words = r#"{"type":"text","text":"live words"}"#;
                            socket.send(Message::Text(words.into())).unwrap();
                        }
                    }
                    Message::Text(text) => {
                        assert_eq!(text.as_str(), r#"{"type":"done"}"#);
                        let done = r#"{"type":"done","text":" live words, done "}"#;
                        socket.send(Message::Text(done.into())).unwrap();
                        return frames;
                    }
                    _ => {}
                }
            }
        });
        let live = LiveDictation::start(&base, "secret".into(), || {});
        // 200 ms recorded before the socket is open: it waits, then goes.
        for _ in 0..20 {
            live.audio.send(vec![1_000; 480]).unwrap();
        }
        let shown = Instant::now();
        while live.words().is_empty() {
            assert!(shown.elapsed() < Duration::from_secs(5), "no live words");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(live.words(), "live words");
        // 30 ms more, short of a frame: it goes at Done, ahead of `done`.
        live.audio.send(vec![1_000; 1_440]).unwrap();
        live.finish();
        assert_eq!(live.wait().as_deref(), Some("live words, done"));
        assert_eq!(server.join().unwrap(), [3_200, 3_200, 960]);
    }

    #[test]
    fn live_dictation_gives_way_to_the_recording_when_it_fails() {
        use std::net::TcpListener;
        use tungstenite::Message;
        // Nothing listens: no live words, and Done sends the recording.
        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = url::Url::parse(&format!("http://{}/", closed.local_addr().unwrap())).unwrap();
        drop(closed);
        let started = Instant::now();
        assert_eq!(
            LiveDictation::start(&base, "secret".into(), || {}).wait(),
            None
        );
        assert!(started.elapsed() < LIVE_FINISH);
        // The API could not transcribe a phrase.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            while !matches!(socket.read().unwrap(), Message::Text(_)) {}
            socket
                .send(Message::Text(r#"{"type":"failed"}"#.into()))
                .unwrap();
        });
        assert_eq!(
            LiveDictation::start(&base, "secret".into(), || {}).wait(),
            None
        );
        server.join().unwrap();
    }

    #[test]
    fn perceptual_levels_map_minus_fifty_to_zero_db_onto_zero_to_one() {
        assert_eq!(perceptual(1.0), 1.0);
        assert!((perceptual(0.01) - 0.2).abs() < 1e-5, "-40 dBFS");
        assert!((perceptual(0.5) - 0.8796).abs() < 1e-3, "-6 dBFS");
        assert_eq!(perceptual(0.001), 0.0, "-60 dBFS sits on the floor");
        assert_eq!(perceptual(0.0), 0.0);
        assert_eq!(perceptual(f32::NAN), 0.0);
        assert_eq!(smooth(&[0.0, 3.0, 0.0]), vec![1.5, 1.0, 1.5]);
        assert_eq!(smooth(&[3.0]), vec![3.0]);
        assert!(smooth(&[]).is_empty());
    }

    #[test]
    fn waveforms_are_smoothed_perceptual_rms_normalised_to_the_loudest() {
        // 64 slices of 100 samples: loud, quiet, then silent thirds.
        let samples: Vec<i16> = (0..6400)
            .map(|index| {
                let sign = if index % 2 == 0 { 1 } else { -1 };
                sign * match index / 100 {
                    0..=20 => 16_384,
                    21..=41 => 328,
                    _ => 0,
                }
            })
            .collect();
        let levels = waveform(&samples, WAVEFORM_BARS);
        assert_eq!(levels.len(), 64);
        assert_eq!(levels[0], 255, "the loudest slice is 255");
        assert_eq!(levels[10], 255);
        // -40 dBFS against -6 dBFS: 0.2 of 0.88 on the perceptual scale.
        assert!((55..=60).contains(&levels[31]), "{}", levels[31]);
        assert_eq!(levels[63], 0, "silence sits at the floor");
        // The 3-tap average softens each step instead of a cliff.
        assert!(levels[21] < levels[20] && levels[21] > levels[22]);
        assert!(levels[42] > 0 && levels[42] < levels[41]);
        // A lone click in a silent slice is far quieter than sustained sound.
        let mut click = vec![0_i16; 6400];
        click[50] = i16::MAX;
        click[5000..].fill(8_000);
        let levels = waveform(&click, WAVEFORM_BARS);
        assert!(levels[0] < levels[60] / 2, "{levels:?}");
        assert_eq!(waveform(&[], 64), vec![0; 64]);
        assert_eq!(waveform(&[0; 100], 64), vec![0; 64], "silence stays flat");
        assert_eq!(waveform(&[9_000; 6400], 64), vec![255; 64]);
        // Fewer samples than bars still fill every slice.
        assert_eq!(waveform(&[i16::MIN, 10, i16::MAX], 64).len(), 64);
    }

    #[test]
    fn live_bars_keep_each_peak_and_fall_quickly() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut meter = LiveMeter::default();
        meter.sample(0.2, at(0));
        assert!(
            meter.bars.is_empty(),
            "the first bar is due one interval later"
        );
        assert_eq!(meter.pending(), 0.2, "the forming bar shows at once");
        // The loudest level inside the interval wins, not the last one.
        meter.sample(0.9, at(30));
        meter.sample(0.1, at(60));
        assert!(meter.bars.is_empty(), "a bar every 75 ms, not every level");
        meter.sample(0.1, at(75));
        assert_eq!(meter.bars, [0.9]);
        assert!((meter.pending() - 0.9 * 0.35).abs() < 1e-6);
        // Silence falls to 35% of the bar before, then on toward nothing.
        meter.sample(0.0, at(150));
        meter.sample(0.0, at(225));
        assert!(
            (meter.bars[1] - 0.9 * 0.35).abs() < 1e-6,
            "{:?}",
            meter.bars
        );
        assert!((meter.bars[2] - 0.9 * 0.35 * 0.35).abs() < 1e-6);
        // A louder level than the fall replaces it at once.
        meter.sample(0.5, at(300));
        assert_eq!(meter.bars.back(), Some(&0.5));
    }

    #[test]
    fn live_bars_keep_a_constant_cadence_and_restart_after_a_stall() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut meter = LiveMeter::default();
        meter.sample(0.5, at(0));
        // A late level still schedules the next bar from when this one was due.
        meter.sample(0.5, at(96));
        assert_eq!(meter.bars.len(), 1);
        meter.sample(0.5, at(149));
        assert_eq!(meter.bars.len(), 1);
        meter.sample(0.5, at(150));
        assert_eq!(meter.bars.len(), 2);
        assert!((meter.scroll(at(150)) - 0.0).abs() < 1e-6);
        assert!((meter.scroll(at(180)) - 0.4).abs() < 1e-3);
        assert!(
            (meter.scroll(at(270)) - 1.6).abs() < 1e-3,
            "keeps sliding while a bar is late"
        );
        assert_eq!(meter.scroll(at(1500)), 3.0);
        // One bar per level even when several are overdue, then a restart.
        meter.sample(0.5, at(1500));
        assert_eq!(meter.bars.len(), 3);
        meter.sample(0.5, at(1530));
        assert_eq!(
            meter.bars.len(),
            3,
            "the stall restarted the cadence at 1500"
        );
        meter.sample(0.5, at(1575));
        assert_eq!(meter.bars.len(), 4);
        for ms in 0..1000 {
            meter.sample(0.5, at(3000 + ms * 75));
        }
        assert_eq!(meter.bars.len(), LIVE_BARS, "the history is capped");
        assert_eq!(LiveMeter::default().scroll(start), 1.0);
    }

    #[test]
    fn live_shape_stretches_speech_to_full_height() {
        assert_eq!(live_shape(0.0), 0.0);
        assert_eq!(live_shape(0.28), 0.0, "-36 dBFS and below rest as dots");
        assert!((live_shape(0.75) - 1.0).abs() < 1e-6);
        assert_eq!(live_shape(1.0), 1.0);
        let middle = live_shape(0.515);
        assert!((middle - 0.5_f32.powf(1.2)).abs() < 1e-5, "{middle}");
    }

    #[test]
    fn base64_is_standard_with_padding_and_round_trips() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(&[0, 1, 2, 3]), "AAECAw==");
        assert_eq!(encode_base64(&[251, 255]), "+/8=");
        let peaks: Vec<u8> = (0..64).map(|value| (value * 4) as u8).collect();
        let encoded = encode_base64(&peaks);
        assert_eq!(encoded.len(), 88, "64 bytes are 88 padded characters");
        assert!(encoded.ends_with('='));
        assert_eq!(decode_base64(&encoded), Some(peaks));
        assert_eq!(
            decode_base64("Zm8"),
            Some(b"fo".to_vec()),
            "padding is optional"
        );
        assert_eq!(decode_base64("Zm9v!"), None);
        assert_eq!(decode_base64("Z"), None);
        assert_eq!(
            decode_base64("Zm-_"),
            None,
            "URL-safe digits are not standard"
        );
    }

    #[test]
    fn waveforms_resample_to_any_bar_count() {
        let close = |a: Vec<f32>, b: &[f32]| {
            assert_eq!(a.len(), b.len());
            assert!(
                a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5),
                "{a:?} != {b:?}"
            );
        };
        // Linear interpolation, ends pinned to the first and last values.
        close(resample(&[0, 255], 5), &[0.0, 0.25, 0.5, 0.75, 1.0]);
        close(resample(&[0, 255, 51], 3), &[0.0, 1.0, 0.2]);
        close(resample(&[0, 255, 51], 5), &[0.0, 0.5, 1.0, 0.6, 0.2]);
        // Fewer bars than values still follows the line between them.
        close(resample(&[0, 100, 200, 255], 2), &[0.0, 1.0]);
        close(resample(&[102], 3), &[0.4; 3]);
        close(resample(&[0, 255], 1), &[0.5]);
        let many: Vec<u8> = (0..=255).collect();
        let rising = resample(&many, 40);
        assert_eq!(rising.len(), 40);
        assert_eq!(rising[39], 1.0);
        assert!(rising.windows(2).all(|pair| pair[0] <= pair[1]));
        // No steps: neighbouring bars of a 64-value ramp at 150 bars differ
        // by at most one source step.
        let ramp: Vec<u8> = (0..64).map(|value| (value * 4) as u8).collect();
        let fine = resample(&ramp, 150);
        assert!(
            fine.windows(2)
                .all(|pair| pair[1] - pair[0] <= 4.0 / 255.0 + 1e-6)
        );
        assert_eq!(resample(&[], 3), vec![0.0; 3]);
        // A message without (or with a broken) waveform draws flat bars.
        assert_eq!(bars(None, 5), vec![0.0; 5]);
        assert_eq!(bars(Some("%%%"), 5), vec![0.0; 5]);
        assert_eq!(bars(Some("/w=="), 3), vec![1.0; 3]);
    }

    #[test]
    fn durations_read_as_minutes_and_seconds() {
        assert_eq!(duration_label(0), "0:00");
        assert_eq!(duration_label(4_200), "0:04");
        assert_eq!(duration_label(65_999), "1:05");
        assert_eq!(duration_label(MAX_DURATION.as_millis() as u64), "10:00");
        assert_eq!(duration_ms(48_000), 1000);
        assert_eq!(duration_ms(10), 1, "never zero");
    }

    #[test]
    fn without_ffmpeg_a_voice_upload_is_a_16_khz_wav_with_its_waveform() {
        let samples: Vec<i16> = (0..96_000)
            .map(|index| ((index as f32 / 20.0).sin() * 8000.0) as i16)
            .collect();
        let prepared = prepare(&samples, None).unwrap();
        assert_eq!(prepared.name, "voice-message.wav");
        assert_eq!(prepared.content_type, "audio/wav");
        assert_eq!(prepared.kind, AttachmentKind::Audio);
        assert_eq!(prepared.duration_ms, Some(2000));
        assert_eq!(prepared.size, 44 + 32_000 * 2);
        let Body::Memory(bytes) = &prepared.body else {
            panic!("voice uploads stay in memory");
        };
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(
            u32::from_le_bytes(bytes[24..28].try_into().unwrap()),
            16_000
        );
        let voice = prepared.voice.clone().unwrap();
        let waveform = decode_base64(voice.waveform.as_deref().unwrap()).unwrap();
        assert_eq!(waveform.len(), 64);
        assert_eq!(waveform.iter().max(), Some(&255));
        // Reserved as a voice message, never compressed or renamed here.
        let request = crate::uploads::reservation("channel", &prepared);
        assert_eq!(request["voice"], true);
        assert_eq!(request["purpose"], "attachment");
        assert_eq!(request["durationMs"], 2000);
        assert_eq!(request["contentType"], "audio/wav");
        assert_eq!(request["byteSize"], prepared.size);
        assert_eq!(request["waveform"], voice.waveform.unwrap());
        assert!(prepare(&[], None).is_err());
    }

    #[test]
    fn ordinary_reservations_carry_no_voice_fields() {
        let prepared = crate::uploads::prepare_bytes(
            "song.wav",
            wav(&[0; 480], SAMPLE_RATE),
            &crate::compress::Compression::default(),
        );
        let request = crate::uploads::reservation("channel", &prepared);
        for absent in ["voice", "waveform", "purpose"] {
            assert!(request.get(absent).is_none(), "{absent}");
        }
    }

    #[test]
    fn strata_envelope_fades_widely_on_the_left_and_peaks_in_the_middle() {
        assert!(strata_envelope(0.0) < 0.001);
        assert!(strata_envelope(0.18) > 0.25 && strata_envelope(0.18) < 0.75);
        assert!(strata_envelope(0.6) > 0.99);
        assert!(strata_envelope(1.0) < 0.001);
    }

    #[test]
    fn strata_seed_randomizes_palette_order_and_turbulence() {
        let a = StrataSeed::from_seed(StrataTheme::Prismatic, 11);
        let b = StrataSeed::from_seed(StrataTheme::Prismatic, 999);
        let mut sorted_a = a.colors;
        let mut sorted_expected = PRISMATIC_PALETTE;
        sorted_a.sort();
        sorted_expected.sort();
        assert_eq!(sorted_a, sorted_expected);
        assert_ne!(a.turbulence, b.turbulence);
    }

    #[test]
    fn strata_meter_profiles_grow_with_loudness_and_stagger_outer_layers() {
        let mut meter = StrataMeter::with_seed(
            StrataTheme::Prismatic,
            StrataSeed::from_seed(StrataTheme::Prismatic, 42),
        );
        let start = Instant::now();
        for i in 0..40 {
            meter.sample(0.85);
            meter.step(start + Duration::from_millis(i * 16), false);
        }
        let (frac, t) = meter.step(start + Duration::from_millis(650), false);
        let inner = meter.profile(0, 64, 28.0, frac, t);
        let outer = meter.profile(3, 64, 28.0, frac, t);
        // 650 ms of sound has drifted in from the right edge, past point 56.
        assert!(outer[56] > inner[56]);
        assert!(outer[56] > outer[2] * 4.0);
    }

    #[test]
    #[ignore = "needs CAPER_FFMPEG (the bundled FFmpeg or media helper; CAPER_FFMPEG_FIXTURES with the helper)"]
    fn ffmpeg_encodes_voice_messages_to_aac_in_mp4() {
        let samples: Vec<i16> = (0..SAMPLE_RATE as usize * 3)
            .map(|index| ((index as f32 / 15.0).sin() * 12_000.0) as i16)
            .collect();
        let binary = crate::ffmpeg::binary().expect("set CAPER_FFMPEG");
        let prepared = prepare(&samples, Some(binary)).unwrap();
        assert_eq!(prepared.name, "voice-message.m4a");
        assert_eq!(prepared.content_type, "audio/mp4");
        assert_eq!(prepared.duration_ms, Some(3000));
        let Body::Memory(bytes) = &prepared.body else {
            panic!("voice uploads stay in memory");
        };
        assert_eq!(&bytes[4..8], b"ftyp");
        assert!(prepared.size < 40_000, "3 s at 48 kbps: {}", prepared.size);
        let file = Scratch::new("m4a");
        std::fs::write(file.path(), &bytes[..]).unwrap();
        // `ffmpeg::probe` wants video; read the same summary for sound alone.
        let summary = crate::ffmpeg::command(&crate::ffmpeg::fixture_binary())
            .args(["-loglevel", "info", "-i"])
            .arg(file.path())
            .output()
            .unwrap();
        let probe = crate::ffmpeg::parse_probe(&String::from_utf8_lossy(&summary.stderr));
        assert!(probe.video.is_none());
        let audio = probe.audio.expect("an audio stream");
        assert_eq!(audio.codec, "aac");
        assert_eq!(audio.channels, 1);
        assert!(
            probe
                .duration_ms
                .is_some_and(|duration| (2900..=3100).contains(&duration))
        );
    }
}
