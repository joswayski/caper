//! Voice in and out: an Opus encoder set up as libwebrtc sends voice, and the
//! microphone's echo cancellation, noise suppression and gain control
//! (sonora, a Rust port of libwebrtc's audio processing module).
//!
//! Everything runs at 48 kHz mono in 10 ms frames, the unit both libwebrtc's
//! audio processing and Caper's DPDFNet hop use.

use sonora::config::{
    EchoCanceller, GainController2, HighPassFilter, NoiseSuppression, NoiseSuppressionLevel,
};
use sonora::{AudioProcessing, Config, StreamConfig};

pub const RATE: u32 = 48_000;
/// One 10 ms frame.
pub const FRAME: usize = 480;
/// One 20 ms Opus packet.
pub const PACKET: usize = 960;

/// Opus for speech: 20 ms packets, in-band FEC, optional DTX.
pub struct VoiceEncoder {
    encoder: opus::Encoder,
    pending: Vec<i16>,
    out: Vec<u8>,
}

impl VoiceEncoder {
    pub fn new(bitrate_bps: i32, dtx: bool) -> Result<Self, String> {
        let mut encoder = opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip)
            .map_err(|e| e.to_string())?;
        let mut setup = || -> Result<(), opus::Error> {
            encoder.set_bitrate(opus::Bitrate::Bits(bitrate_bps))?;
            encoder.set_inband_fec(true)?;
            // FEC only pays off when the encoder expects loss; libwebrtc
            // feeds this from RTCP, `set_expected_loss` does the same.
            encoder.set_packet_loss_perc(10)?;
            encoder.set_dtx(dtx)?;
            encoder.set_complexity(9)?;
            encoder.set_signal(opus::Signal::Voice)?;
            Ok(())
        };
        setup().map_err(|e| e.to_string())?;
        Ok(Self {
            encoder,
            pending: Vec::with_capacity(PACKET),
            out: vec![0; 1500],
        })
    }

    /// Feeds 10 ms; returns a packet every other call. DTX packets of one or
    /// two bytes are returned too: sending them keeps the stream's timing,
    /// as libwebrtc does.
    pub fn push(&mut self, frame: &[i16]) -> Result<Option<Vec<u8>>, String> {
        self.pending.extend_from_slice(frame);
        if self.pending.len() < PACKET {
            return Ok(None);
        }
        let n = self
            .encoder
            .encode(&self.pending[..PACKET], &mut self.out)
            .map_err(|e| e.to_string())?;
        self.pending.drain(..PACKET);
        Ok(Some(self.out[..n].to_vec()))
    }

    /// Loss the receivers report (0–100); tunes how much FEC Opus spends.
    pub fn set_expected_loss(&mut self, percent: i32) {
        let _ = self.encoder.set_packet_loss_perc(percent.clamp(0, 30));
    }

    pub fn set_bitrate(&mut self, bps: i32) {
        let _ = self
            .encoder
            .set_bitrate(opus::Bitrate::Bits(bps.clamp(6_000, 128_000)));
    }
}

/// How the microphone is cleaned up before encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessingSettings {
    /// Remove the call's own playback from the microphone. Off for
    /// headphones, as Caper's web client does.
    pub echo_cancellation: bool,
    /// libwebrtc's Wiener noise suppressor. Caper's own DPDFNet runs before
    /// this when available, so this stays off then.
    pub noise_suppression: bool,
    /// AGC2: adaptive digital gain with a limiter.
    pub gain_control: bool,
}

impl Default for ProcessingSettings {
    fn default() -> Self {
        Self {
            echo_cancellation: true,
            noise_suppression: true,
            gain_control: true,
        }
    }
}

/// libwebrtc's audio processing module for one microphone.
pub struct VoiceProcessing {
    apm: AudioProcessing,
    settings: ProcessingSettings,
    capture_in: Vec<f32>,
    capture_out: Vec<f32>,
    render_in: Vec<f32>,
    render_out: Vec<f32>,
}

fn config(settings: ProcessingSettings) -> Config {
    Config {
        high_pass_filter: Some(HighPassFilter::default()),
        echo_canceller: settings.echo_cancellation.then(EchoCanceller::default),
        noise_suppression: settings.noise_suppression.then(|| NoiseSuppression {
            level: NoiseSuppressionLevel::High,
            ..Default::default()
        }),
        gain_controller2: settings.gain_control.then(|| GainController2 {
            adaptive_digital: Some(Default::default()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

impl VoiceProcessing {
    pub fn new(settings: ProcessingSettings) -> Self {
        let stream = StreamConfig::new(RATE, 1);
        Self {
            apm: AudioProcessing::builder()
                .config(config(settings))
                .capture_config(stream)
                .render_config(stream)
                .build(),
            settings,
            capture_in: vec![0.0; FRAME],
            capture_out: vec![0.0; FRAME],
            render_in: vec![0.0; FRAME],
            render_out: vec![0.0; FRAME],
        }
    }

    pub fn settings(&self) -> ProcessingSettings {
        self.settings
    }

    pub fn set(&mut self, settings: ProcessingSettings) {
        if settings != self.settings {
            self.settings = settings;
            self.apm.apply_config(config(settings));
        }
    }

    /// The delay between a frame passed to `render` and its echo reaching
    /// `capture`: the output plus input device latency. AEC3 searches around
    /// it, so a rough figure is enough.
    pub fn set_delay_ms(&mut self, ms: i32) {
        let _ = self.apm.set_stream_delay_ms(ms.clamp(0, 500));
    }

    /// Tells echo cancellation what the speakers are about to play (10 ms).
    pub fn render(&mut self, frame: &[i16]) {
        if !self.settings.echo_cancellation || frame.len() != FRAME {
            return;
        }
        for (dst, src) in self.render_in.iter_mut().zip(frame) {
            *dst = f32::from(*src) / 32768.0;
        }
        let _ = self
            .apm
            .process_render_f32(&[&self.render_in], &mut [&mut self.render_out]);
    }

    /// Cleans one 10 ms microphone frame in place.
    pub fn capture(&mut self, frame: &mut [i16]) {
        if frame.len() != FRAME {
            return;
        }
        for (dst, src) in self.capture_in.iter_mut().zip(frame.iter()) {
            *dst = f32::from(*src) / 32768.0;
        }
        if self
            .apm
            .process_capture_f32(&[&self.capture_in], &mut [&mut self.capture_out])
            .is_err()
        {
            return;
        }
        for (dst, src) in frame.iter_mut().zip(&self.capture_out) {
            *dst = (src * 32768.0).clamp(-32768.0, 32767.0) as i16;
        }
    }
}

/// RMS level in dBFS of a frame, as the RFC 6464 audio level extension wants
/// it (0 loudest, 127 silence).
pub fn audio_level(frame: &[i16]) -> i8 {
    if frame.is_empty() {
        return 127;
    }
    let power: f64 = frame
        .iter()
        .map(|s| (f64::from(*s) / 32768.0).powi(2))
        .sum::<f64>()
        / frame.len() as f64;
    if power <= 1e-13 {
        return 127;
    }
    (-10.0 * power.log10()).round().clamp(0.0, 127.0) as i8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(len: usize, freq: f32, amplitude: f32, phase0: usize) -> Vec<i16> {
        (0..len)
            .map(|i| {
                let t = (phase0 + i) as f32 / RATE as f32;
                (amplitude * (2.0 * std::f32::consts::PI * freq * t).sin() * 32767.0) as i16
            })
            .collect()
    }

    fn rms(frame: &[i16]) -> f64 {
        (frame.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / frame.len() as f64).sqrt()
    }

    #[test]
    fn encoder_emits_one_packet_per_20_ms() {
        let mut encoder = VoiceEncoder::new(32_000, false).unwrap();
        let frame = tone(FRAME, 440.0, 0.3, 0);
        assert!(encoder.push(&frame).unwrap().is_none());
        let packet = encoder.push(&frame).unwrap().unwrap();
        assert!(packet.len() > 20, "a voiced packet, not DTX");
        assert_eq!(opus::packet::get_nb_samples(&packet, RATE).unwrap(), PACKET);
    }

    #[test]
    fn echo_cancellation_removes_a_delayed_copy_of_playback() {
        // The microphone hears the speakers 40 ms late at half level. After
        // AEC3 converges, the cleaned microphone must be far quieter than the
        // echo it received, and near-end speech must survive.
        let mut processing = VoiceProcessing::new(ProcessingSettings {
            echo_cancellation: true,
            noise_suppression: false,
            gain_control: false,
        });
        processing.set_delay_ms(40);
        let delay = 4; // frames
        let mut rendered: Vec<Vec<i16>> = Vec::new();
        let mut residual = 0.0;
        let mut echo = 0.0;
        // Speech-like far end: a chirp with amplitude modulation, so AEC3's
        // delay estimator has structure to lock onto.
        let far = |i: usize| -> Vec<i16> {
            (0..FRAME)
                .map(|n| {
                    let t = (i * FRAME + n) as f32 / RATE as f32;
                    let f = 300.0 + 900.0 * (0.5 + 0.5 * (t * 1.3).sin());
                    let env = 0.5 + 0.5 * (t * 4.0 * std::f32::consts::PI).sin().abs();
                    (0.3 * env * (2.0 * std::f32::consts::PI * f * t).sin() * 32767.0) as i16
                })
                .collect()
        };
        for i in 0..800 {
            let out = far(i);
            processing.render(&out);
            rendered.push(out);
            let mut mic: Vec<i16> = if i >= delay {
                rendered[i - delay].iter().map(|s| s / 2).collect()
            } else {
                vec![0; FRAME]
            };
            let before = rms(&mic);
            processing.capture(&mut mic);
            if i >= 600 {
                echo += before;
                residual += rms(&mic);
            }
        }
        let suppression_db = 20.0 * (echo / residual.max(1.0)).log10();
        assert!(
            suppression_db > 20.0,
            "echo only {suppression_db:.1} dB down"
        );
    }

    #[test]
    fn gain_control_lifts_a_quiet_talker() {
        let mut processing = VoiceProcessing::new(ProcessingSettings {
            echo_cancellation: false,
            noise_suppression: false,
            gain_control: true,
        });
        let mut last = 0.0;
        for i in 0..500 {
            let mut frame: Vec<i16> = (0..FRAME)
                .map(|n| {
                    let t = (i * FRAME + n) as f32 / RATE as f32;
                    let env = (t * 3.0 * std::f32::consts::PI).sin().abs();
                    (0.01 * env * (2.0 * std::f32::consts::PI * 220.0 * t).sin() * 32767.0) as i16
                })
                .collect();
            let input = rms(&frame);
            processing.capture(&mut frame);
            if i >= 400 {
                last += rms(&frame) / input.max(1.0);
            }
        }
        let gain = last / 100.0;
        assert!(gain > 2.0, "AGC2 gave only {gain:.2}x");
    }

    #[test]
    fn audio_level_follows_rfc6464() {
        assert_eq!(audio_level(&[0; FRAME]), 127);
        let full = tone(FRAME, 1000.0, 1.0, 0);
        assert!(audio_level(&full) <= 4);
        let quiet = tone(FRAME, 1000.0, 0.01, 0);
        assert!((41..=44).contains(&audio_level(&quiet)));
    }
}
