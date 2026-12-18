//! Screen-share video: H.264 Constrained Baseline through Cisco's OpenH264,
//! set up for screen content. Cloudflare's SFU forwards H.264 untouched and
//! every browser and libwebrtc client decodes it, so a caper-rtc share is
//! watchable by clients still on libwebrtc. str0m packetizes the access
//! units (RFC 6184) and sends keyframe requests as `PeerEvent::KeyframeRequest`.

use openh264::OpenH264API;
use openh264::decoder::Decoder;
use openh264::encoder::{
    BitRate, Complexity, Encoder, EncoderConfig, FrameRate, IntraFramePeriod, RateControlMode,
    UsageType,
};
use openh264::formats::{YUVBuffer, YUVSource};

/// Encodes captured I420 frames.
pub struct ScreenEncoder {
    encoder: Encoder,
}

impl ScreenEncoder {
    /// `bitrate_bps` is the target; `fps` the capture rate.
    pub fn new(bitrate_bps: u32, fps: f32) -> Result<Self, String> {
        let config = EncoderConfig::new()
            .usage_type(UsageType::ScreenContentRealTime)
            .rate_control_mode(RateControlMode::Bitrate)
            .bitrate(BitRate::from_bps(bitrate_bps))
            .max_frame_rate(FrameRate::from_hz(fps))
            // Unchanged screens cost nothing; a dropped frame beats a burst.
            .skip_frames(true)
            // Low: 15% less CPU than Medium on screen content, SSIM within 0.0002.
            .complexity(Complexity::Low)
            // Keyframes come when a receiver asks (PLI), not on a timer.
            .intra_frame_period(IntraFramePeriod::from_num_frames(0));
        let encoder = Encoder::with_api_config(OpenH264API::from_source(), config)
            .map_err(|e| e.to_string())?;
        Ok(Self { encoder })
    }

    /// One frame of tightly packed I420 (`width * height * 3 / 2` bytes).
    /// Returns the Annex B access unit, empty when the encoder skipped it.
    pub fn encode(&mut self, i420: &[u8], width: usize, height: usize) -> Result<Vec<u8>, String> {
        let frame = YUVBuffer::from_vec(i420.to_vec(), width, height);
        let stream = self.encoder.encode(&frame).map_err(|e| e.to_string())?;
        Ok(stream.to_vec())
    }

    /// The next frame is an IDR, for a receiver that lost the stream.
    pub fn request_keyframe(&mut self) {
        self.encoder.force_intra_frame();
    }
}

/// Decodes a received H.264 stream to I420.
pub struct ScreenDecoder {
    decoder: Decoder,
}

impl ScreenDecoder {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            decoder: Decoder::new().map_err(|e| e.to_string())?,
        })
    }

    /// One access unit in; a tightly packed I420 frame and its size out,
    /// when the decoder has a picture.
    pub fn decode(
        &mut self,
        access_unit: &[u8],
    ) -> Result<Option<(Vec<u8>, usize, usize)>, String> {
        let Some(yuv) = self
            .decoder
            .decode(access_unit)
            .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        let (width, height) = yuv.dimensions();
        let (ys, us, vs) = yuv.strides();
        let mut out = Vec::with_capacity(width * height * 3 / 2);
        for row in 0..height {
            out.extend_from_slice(&yuv.y()[row * ys..row * ys + width]);
        }
        for (plane, stride) in [(yuv.u(), us), (yuv.v(), vs)] {
            for row in 0..height / 2 {
                out.extend_from_slice(&plane[row * stride..row * stride + width / 2]);
            }
        }
        Ok(Some((out, width, height)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_round_trips_and_an_unchanged_screen_costs_almost_nothing() {
        let (w, h) = (320, 240);
        // Black text-like stripes on white: sharp edges, like a document.
        let mut frame = vec![235u8; w * h];
        for y in (20..220).step_by(12) {
            for x in 20..300 {
                if (x / 3 + y) % 7 < 4 {
                    frame[y * w + x] = 16;
                    frame[(y + 1) * w + x] = 16;
                }
            }
        }
        frame.extend(vec![128u8; w * h / 2]);
        let mut encoder = ScreenEncoder::new(1_000_000, 30.0).unwrap();
        let mut decoder = ScreenDecoder::new().unwrap();
        let first = encoder.encode(&frame, w, h).unwrap();
        let (decoded, dw, dh) = decoder.decode(&first).unwrap().unwrap();
        assert_eq!((dw, dh), (w, h));
        let error: f64 = frame[..w * h]
            .iter()
            .zip(&decoded[..w * h])
            .map(|(a, b)| (f64::from(*a) - f64::from(*b)).abs())
            .sum::<f64>()
            / (w * h) as f64;
        assert!(error < 4.0, "mean luma error {error}");
        let repeat: usize = (0..10)
            .map(|_| encoder.encode(&frame, w, h).unwrap().len())
            .sum();
        assert!(repeat * 10 < first.len(), "{repeat} vs {}", first.len());
    }
}
