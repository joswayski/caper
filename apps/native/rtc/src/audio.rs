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

/// Opus decoding for the jitter buffer, with libopus's deep packet loss
/// concealment and OSCE speech enhancement on (decoder complexity 6: the
/// LACE model), which libwebrtc's NetEq does not use. Both run in the
/// decoder only, so any Opus sender's packets benefit. Against complexity 0
/// it scored +0.1–0.2 PESQ-WB across loss rates for about 0.16% of a core
/// per stream; complexity 7 (NoLACE) cost ViSQOL and twice the CPU.
pub struct OpusDecoder {
    decoder: opusic_c::Decoder,
    channels: usize,
    /// libopus works in `u16` here; samples are bit-for-bit `i16`.
    buffer: Vec<u16>,
}

impl OpusDecoder {
    pub fn new(channels: usize) -> Result<Self, String> {
        let layout = if channels == 2 {
            opusic_c::Channels::Stereo
        } else {
            opusic_c::Channels::Mono
        };
        let mut decoder = opusic_c::Decoder::new(layout, opusic_c::SampleRate::Hz48000)
            .map_err(|e| format!("{e:?}"))?;
        decoder.set_complexity(6).map_err(|e| format!("{e:?}"))?;
        Ok(Self {
            decoder,
            channels: channels.clamp(1, 2),
            buffer: vec![0; 5_760 * 2],
        })
    }

    /// Decodes `packet` (its in-band FEC when `fec`; concealment when
    /// empty) into `out`, which sets how many samples per channel to make.
    /// Returns samples per channel, 0 on error.
    pub fn decode(&mut self, packet: &[u8], out: &mut [i16], fec: bool) -> usize {
        let buffer = &mut self.buffer[..out.len()];
        let n = self
            .decoder
            .decode_to_slice(packet, buffer, fec)
            .unwrap_or(0);
        for (o, b) in out.iter_mut().zip(&buffer[..n * self.channels]) {
            *o = *b as i16;
        }
        n
    }

    pub fn reset(&mut self) {
        let _ = self.decoder.reset();
    }
}

/// Samples per channel at 48 kHz in an Opus packet.
pub fn packet_samples(packet: &[u8]) -> Option<usize> {
    opusic_c::utils::get_nb_samples(packet, opusic_c::SampleRate::Hz48000).ok()
}

/// Header bytes per packet: IP and UDP (28), RTP with its extensions
/// (about 32) and the SRTP tag (10).
const PACKET_OVERHEAD_BYTES: u64 = 70;
/// Share of the bandwidth estimate Opus and its headers may use; the rest
/// absorbs the estimate's error so the bottleneck queue drains.
const ESTIMATE_SHARE_PERCENT: u64 = 70;
/// Below this much Opus bitrate in 20 ms packets, 60 ms packets go out
/// instead (a third of the header cost), as libwebrtc's audio network
/// adaptor lengthens frames on thin links; above `SHORT_PACKETS_ABOVE_BPS`
/// with 20 ms packets, they come back.
const LONG_PACKETS_BELOW_BPS: i64 = 12_000;
const SHORT_PACKETS_ABOVE_BPS: i64 = 20_000;
/// A 60 ms packet.
const LONG_PACKET: usize = 3 * PACKET;

/// Opus for speech: 20 ms packets (60 ms on thin links), in-band FEC,
/// optional DTX.
pub struct VoiceEncoder {
    encoder: opusic_c::Encoder,
    /// Smoothed reported loss, 0–1.
    loss: f32,
    /// The bitrate asked for at creation: the most `link_bitrate` gives.
    max_bps: i32,
    /// Samples per packet: `PACKET`, or `LONG_PACKET` on a thin link.
    packet: usize,
    pending: Vec<u16>,
    out: Vec<u8>,
}

impl VoiceEncoder {
    pub fn new(bitrate_bps: i32, dtx: bool) -> Result<Self, String> {
        use opusic_c::{Application, Bitrate, Channels, InbandFec, SampleRate, Signal};
        let mut encoder =
            opusic_c::Encoder::new(Channels::Mono, SampleRate::Hz48000, Application::Voip)
                .map_err(|e| format!("{e:?}"))?;
        let mut setup = || -> Result<(), opusic_c::ErrorCode> {
            encoder.set_bitrate(Bitrate::Value(bitrate_bps as u32))?;
            encoder.set_inband_fec(InbandFec::Mode1)?;
            // FEC only pays off when the encoder expects loss; libwebrtc
            // feeds this from RTCP, `report_loss` does the same.
            encoder.set_packet_loss(10)?;
            encoder.set_dtx(dtx)?;
            encoder.set_complexity(9)?;
            encoder.set_signal(Signal::Voice)?;
            Ok(())
        };
        setup().map_err(|e| format!("{e:?}"))?;
        Ok(Self {
            encoder,
            loss: 0.10,
            max_bps: bitrate_bps,
            packet: PACKET,
            pending: Vec::with_capacity(LONG_PACKET),
            out: vec![0; 1500],
        })
    }

    /// Feeds 10 ms; returns a packet every other call (every sixth on a
    /// thin link). Advance the RTP time by `packet_samples` of it. DTX
    /// packets of one or two bytes are returned too: sending them keeps the
    /// stream's timing, as libwebrtc does.
    pub fn push(&mut self, frame: &[i16]) -> Result<Option<Vec<u8>>, String> {
        self.pending.extend(frame.iter().map(|&s| s as u16));
        if self.pending.len() < self.packet {
            return Ok(None);
        }
        let n = self
            .encoder
            .encode_to_slice(&self.pending[..self.packet], &mut self.out)
            .map_err(|e| format!("{e:?}"))?;
        self.pending.drain(..self.packet);
        Ok(Some(self.out[..n].to_vec()))
    }

    /// A receiver's loss report (0–1, about once a second); tunes how much
    /// FEC Opus spends. One report covers a few dozen packets, so a clean
    /// second on a lossy link is common: rise at once, fall slowly.
    pub fn report_loss(&mut self, fraction: f32) {
        let weight = if fraction > self.loss { 0.5 } else { 0.1 };
        self.loss += (fraction.clamp(0.0, 1.0) - self.loss) * weight;
        let percent = (self.loss * 100.0).ceil() as i32;
        let _ = self.encoder.set_packet_loss(percent.clamp(0, 30) as u8);
    }

    /// The bandwidth estimate for everything this connection sends, as
    /// libwebrtc's bitrate allocator lowers Opus when the estimate drops:
    /// Opus gets its share less the packets' headers, and switches to 60 ms
    /// packets when 20 ms ones would leave it too little.
    pub fn link_bitrate(&mut self, bps: u64) {
        let budget = (bps * ESTIMATE_SHARE_PERCENT / 100) as i64;
        let opus_bps = |samples: usize| {
            let packets_per_second = (RATE as usize / samples) as i64;
            budget - (PACKET_OVERHEAD_BYTES * 8) as i64 * packets_per_second
        };
        let short = opus_bps(PACKET);
        if self.packet == PACKET && short < LONG_PACKETS_BELOW_BPS {
            self.packet = LONG_PACKET;
        } else if self.packet == LONG_PACKET && short > SHORT_PACKETS_ABOVE_BPS {
            self.packet = PACKET;
        }
        let bps = opus_bps(self.packet).clamp(0, i64::from(self.max_bps));
        self.set_bitrate(bps as i32);
    }

    pub fn set_bitrate(&mut self, bps: i32) {
        let _ = self
            .encoder
            .set_bitrate(opusic_c::Bitrate::Value(bps.clamp(6_000, 128_000) as u32));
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
        assert_eq!(packet_samples(&packet), Some(PACKET));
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
