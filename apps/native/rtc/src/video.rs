//! Screen-share video. Shares go out as VP8 through libvpx, set up as
//! libwebrtc sets it up for screens: realtime speed, constant bitrate that
//! follows the bandwidth estimate, skipped blocks on unchanged areas, and
//! keyframes only when a viewer asks (PLI). Every browser and libwebrtc
//! client decodes VP8. Received shares decode from VP8 or H.264 (Apple's
//! WebRTC framework lists H.264 first), so caper-rtc can watch any client.
//!
//! Software H.264 lost to VP8 on encoder CPU for screens (OpenH264 needed
//! more than a core for 1080p30), so H.264 is only decoded here.

use openh264::formats::YUVSource;
use shiguredo_libvpx as vpx;
use std::num::NonZeroUsize;
use str0m::format::Codec;
use yuv::{
    YuvConversionMode, YuvPlanarImage, YuvPlanarImageMut, YuvRange, YuvStandardMatrix,
    bgra_to_yuv420, yuv420_to_bgra,
};

/// Lowest bitrate the encoder is asked for; below it text turns to mush
/// faster than dropping frames would.
const MIN_BPS: u32 = 100_000;

/// Encodes captured I420 frames to VP8.
pub struct ScreenEncoder {
    encoder: Option<vpx::Encoder>,
    size: (usize, usize),
    bitrate_bps: u32,
    fps: f32,
    keyframe: bool,
}

impl ScreenEncoder {
    /// `bitrate_bps` is the starting target; `fps` the capture rate.
    pub fn new(bitrate_bps: u32, fps: f32) -> Result<Self, String> {
        Ok(Self {
            encoder: None,
            size: (0, 0),
            bitrate_bps: bitrate_bps.max(MIN_BPS),
            fps: fps.max(1.0),
            keyframe: true,
        })
    }

    fn open(&self, width: usize, height: usize) -> Result<vpx::Encoder, String> {
        let mut config = vpx::EncoderConfig::new(
            width,
            height,
            vpx::ImageFormat::I420,
            vpx::CodecConfig::Vp8(vpx::Vp8Config {
                // libwebrtc's screenshare value: blocks that barely changed
                // are skipped, so a still screen costs almost nothing.
                static_threshold: Some(100),
                // Two partitions let a viewer decode on two threads.
                token_partitions: Some(1),
                // A keyframe may take this much of a frame's budget
                // (libwebrtc's formula for a 600 ms buffer).
                max_intra_bitrate_pct: Some(((300.0 * self.fps / 10.0) as i32).max(300)),
                ..Default::default()
            }),
        );
        config.fps_numerator = self.fps.round() as usize;
        config.fps_denominator = 1;
        config.target_bitrate = self.bitrate_bps as usize;
        config.deadline = vpx::EncodingDeadline::Realtime;
        config.rate_control = vpx::RateControlMode::Cbr;
        config.cpu_used = Some(CPU_USED);
        config.min_quantizer = 2;
        config.max_quantizer = 56;
        // A dropped frame beats a burst that queues behind it.
        config.frame_drop_threshold = Some(30);
        // Keyframes come when a viewer asks for one.
        config.keyframe_interval = NonZeroUsize::new(3_000);
        config.threads = NonZeroUsize::new(threads(width, height));
        vpx::Encoder::new(config).map_err(|e| e.to_string())
    }

    /// One frame of tightly packed I420 (`width * height * 3 / 2` bytes, even
    /// sides). Returns the VP8 frame, empty when rate control dropped it.
    /// A new size starts a new stream with a keyframe.
    pub fn encode(&mut self, i420: &[u8], width: usize, height: usize) -> Result<Vec<u8>, String> {
        if self.encoder.is_none() || self.size != (width, height) {
            self.encoder = Some(self.open(width, height)?);
            self.size = (width, height);
            self.keyframe = true;
        }
        let encoder = self.encoder.as_mut().ok_or("no encoder")?;
        let (y, chroma) = i420.split_at(width * height);
        let (u, v) = chroma.split_at(width * height / 4);
        encoder
            .encode(
                &vpx::ImageData::I420 { y, u, v },
                &vpx::EncodeOptions {
                    force_keyframe: std::mem::take(&mut self.keyframe),
                },
            )
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        while let Some(frame) = encoder.next_frame() {
            out.extend_from_slice(frame.data());
        }
        Ok(out)
    }

    /// The target for what follows, from the bandwidth estimate.
    pub fn set_bitrate(&mut self, bps: u32) {
        let bps = bps.max(MIN_BPS);
        if bps == self.bitrate_bps {
            return;
        }
        self.bitrate_bps = bps;
        if let Some(encoder) = &mut self.encoder {
            let _ = encoder.reconfigure(&vpx::ReconfigureParams {
                target_bitrate: Some(bps as usize),
                ..Default::default()
            });
        }
    }

    /// The next frame is a keyframe, for a viewer that lost the stream.
    pub fn request_keyframe(&mut self) {
        self.keyframe = true;
    }
}

/// libvpx's realtime speed for VP8; libwebrtc uses the same on desktops.
const CPU_USED: usize = 6;

/// libwebrtc's VP8 thread count for a frame size.
fn threads(width: usize, height: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    let pixels = width * height;
    if pixels >= 1920 * 1080 && cores > 8 {
        8
    } else if pixels > 1280 * 960 && cores >= 6 {
        3
    } else if pixels > 640 * 480 && cores >= 3 {
        2
    } else {
        1
    }
}

/// Whether a depacketized frame starts a stream a decoder can join.
pub fn is_keyframe(codec: Codec, frame: &[u8]) -> bool {
    match codec {
        // The frame tag's lowest bit is 0 on a key frame (RFC 6386 §9.1).
        Codec::Vp8 => frame.first().is_some_and(|tag| tag & 1 == 0),
        // An Annex B access unit with an IDR slice (NAL type 5).
        Codec::H264 => frame
            .windows(4)
            .any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 5),
        _ => false,
    }
}

/// Decodes a received share from VP8 or H.264.
#[derive(Default)]
pub struct ScreenDecoder {
    vp8: Option<vpx::Decoder>,
    h264: Option<openh264::decoder::Decoder>,
}

impl ScreenDecoder {
    pub fn new() -> Result<Self, String> {
        Ok(Self::default())
    }

    /// Decodes one frame and hands its picture to `picture`, when the
    /// decoder has one.
    fn with_picture<R>(
        &mut self,
        codec: Codec,
        frame: &[u8],
        picture: impl FnOnce(&YuvPlanarImage<u8>) -> R,
    ) -> Result<Option<R>, String> {
        match codec {
            Codec::Vp8 => {
                if self.vp8.is_none() {
                    let config = vpx::DecoderConfig::new(vpx::DecoderCodec::Vp8);
                    self.vp8 = Some(vpx::Decoder::new(config).map_err(|e| e.to_string())?);
                }
                let decoder = self.vp8.as_mut().ok_or("no decoder")?;
                decoder.decode(frame).map_err(|e| e.to_string())?;
                let mut result = None;
                while let Some(image) = decoder.next_frame().map_err(|e| e.to_string())? {
                    if result.is_none() && !image.is_high_depth() {
                        result = Some(picture(&YuvPlanarImage {
                            y_plane: image.y_plane(),
                            y_stride: image.y_stride() as u32,
                            u_plane: image.u_plane(),
                            u_stride: image.u_stride() as u32,
                            v_plane: image.v_plane(),
                            v_stride: image.v_stride() as u32,
                            width: image.width() as u32,
                            height: image.height() as u32,
                        }));
                        // Drain the rest without converting it.
                        while decoder.next_frame().map_err(|e| e.to_string())?.is_some() {}
                        break;
                    }
                }
                Ok(result)
            }
            Codec::H264 => {
                if self.h264.is_none() {
                    self.h264 = Some(openh264::decoder::Decoder::new().map_err(|e| e.to_string())?);
                }
                let decoder = self.h264.as_mut().ok_or("no decoder")?;
                let Some(yuv) = decoder.decode(frame).map_err(|e| e.to_string())? else {
                    return Ok(None);
                };
                let (width, height) = yuv.dimensions();
                let (ys, us, vs) = yuv.strides();
                Ok(Some(picture(&YuvPlanarImage {
                    y_plane: yuv.y(),
                    y_stride: ys as u32,
                    u_plane: yuv.u(),
                    u_stride: us as u32,
                    v_plane: yuv.v(),
                    v_stride: vs as u32,
                    width: width as u32,
                    height: height as u32,
                })))
            }
            other => Err(format!("{other} screens can't be decoded")),
        }
    }

    /// One frame in; a tightly packed I420 picture and its size out.
    pub fn decode(
        &mut self,
        codec: Codec,
        frame: &[u8],
    ) -> Result<Option<(Vec<u8>, usize, usize)>, String> {
        self.with_picture(codec, frame, |image| {
            let (width, height) = (image.width as usize, image.height as usize);
            let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
            let mut out = Vec::with_capacity(width * height + 2 * cw * ch);
            let planes = [
                (image.y_plane, image.y_stride, width, height),
                (image.u_plane, image.u_stride, cw, ch),
                (image.v_plane, image.v_stride, cw, ch),
            ];
            for (plane, stride, w, h) in planes {
                for row in 0..h {
                    let start = row * stride as usize;
                    out.extend_from_slice(&plane[start..start + w]);
                }
            }
            (out, width, height)
        })
    }

    /// One frame in; the picture as BGRA (`width * 4` bytes a row) in
    /// `out`, resized to fit, and its size.
    pub fn decode_bgra(
        &mut self,
        codec: Codec,
        frame: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<Option<(usize, usize)>, String> {
        self.with_picture(codec, frame, |image| {
            let (width, height) = (image.width as usize, image.height as usize);
            out.resize(width * height * 4, 0);
            yuv420_to_bgra(
                image,
                out,
                width as u32 * 4,
                YuvRange::Limited,
                YuvStandardMatrix::Bt601,
            )
            .map(|()| (width, height))
            .map_err(|e| e.to_string())
        })?
        .transpose()
    }
}

/// BGRA (`stride` bytes a row) to tightly packed I420 in `out`. Both sides
/// must be even.
pub fn bgra_to_i420(
    bgra: &[u8],
    stride: usize,
    width: usize,
    height: usize,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    let mut image = YuvPlanarImageMut::<u8>::alloc(
        width as u32,
        height as u32,
        yuv::YuvChromaSubsampling::Yuv420,
    );
    bgra_to_yuv420(
        &mut image,
        bgra,
        stride as u32,
        YuvRange::Limited,
        YuvStandardMatrix::Bt601,
        YuvConversionMode::Balanced,
    )
    .map_err(|e| e.to_string())?;
    out.clear();
    out.extend_from_slice(image.y_plane.borrow());
    out.extend_from_slice(image.u_plane.borrow());
    out.extend_from_slice(image.v_plane.borrow());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Black text-like stripes on white: sharp edges, like a document.
    fn document(w: usize, h: usize, shift: usize) -> Vec<u8> {
        let mut frame = vec![235u8; w * h];
        for y in (20..h - 20).step_by(12) {
            for x in 20..w - 20 {
                if (x / 3 + y + shift) % 7 < 4 {
                    frame[y * w + x] = 16;
                    frame[(y + 1) * w + x] = 16;
                }
            }
        }
        frame.extend(vec![128u8; w * h / 2]);
        frame
    }

    fn luma_error(a: &[u8], b: &[u8], pixels: usize) -> f64 {
        a[..pixels]
            .iter()
            .zip(&b[..pixels])
            .map(|(a, b)| (f64::from(*a) - f64::from(*b)).abs())
            .sum::<f64>()
            / pixels as f64
    }

    #[test]
    fn a_screen_round_trips_and_an_unchanged_screen_costs_almost_nothing() {
        let (w, h) = (320, 240);
        let frame = document(w, h, 0);
        let mut encoder = ScreenEncoder::new(1_000_000, 30.0).unwrap();
        let mut decoder = ScreenDecoder::new().unwrap();
        let first = encoder.encode(&frame, w, h).unwrap();
        assert!(is_keyframe(Codec::Vp8, &first));
        let (decoded, dw, dh) = decoder.decode(Codec::Vp8, &first).unwrap().unwrap();
        assert_eq!((dw, dh), (w, h));
        let error = luma_error(&frame, &decoded, w * h);
        assert!(error < 6.0, "mean luma error {error}");
        let mut repeat = 0;
        for _ in 0..10 {
            let next = encoder.encode(&frame, w, h).unwrap();
            assert!(next.is_empty() || !is_keyframe(Codec::Vp8, &next));
            repeat += next.len();
        }
        // VP8 still sends a few dozen bytes per unchanged frame.
        assert!(repeat * 4 < first.len(), "{repeat} vs {}", first.len());
    }

    #[test]
    fn a_keyframe_request_and_a_new_size_both_restart_the_stream() {
        let mut encoder = ScreenEncoder::new(1_000_000, 30.0).unwrap();
        let mut decoder = ScreenDecoder::new().unwrap();
        let first = encoder.encode(&document(320, 240, 0), 320, 240).unwrap();
        decoder.decode(Codec::Vp8, &first).unwrap();
        let delta = encoder.encode(&document(320, 240, 3), 320, 240).unwrap();
        assert!(!is_keyframe(Codec::Vp8, &delta));
        encoder.request_keyframe();
        let key = encoder.encode(&document(320, 240, 3), 320, 240).unwrap();
        assert!(is_keyframe(Codec::Vp8, &key));
        // A window resized mid-share: the viewer decodes the new size.
        let resized = document(400, 200, 0);
        let unit = encoder.encode(&resized, 400, 200).unwrap();
        assert!(is_keyframe(Codec::Vp8, &unit));
        let mut bgra = Vec::new();
        let size = decoder.decode_bgra(Codec::Vp8, &unit, &mut bgra).unwrap();
        assert_eq!(size, Some((400, 200)));
        // White paper decodes near-white, a black stripe near-black.
        assert!(
            bgra[..4].iter().take(3).all(|c| *c > 240),
            "{:?}",
            &bgra[..4]
        );
        let stripe = (20 * 400 + 30) * 4;
        assert!(bgra[stripe..stripe + 3].iter().all(|c| *c < 30));
    }

    #[test]
    fn bgra_converts_to_i420_with_the_same_luma_the_decoder_shows() {
        let (w, h) = (64, 32);
        // Left half white, right half black, in BGRA with padded rows.
        let stride = w * 4 + 16;
        let mut bgra = vec![0u8; stride * h];
        for y in 0..h {
            for x in 0..w / 2 {
                bgra[y * stride + x * 4..][..4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let mut i420 = Vec::new();
        bgra_to_i420(&bgra, stride, w, h, &mut i420).unwrap();
        assert_eq!(i420.len(), w * h * 3 / 2);
        assert!(i420[0] >= 234, "white is {}", i420[0]);
        assert!(i420[w - 1] <= 17, "black is {}", i420[w - 1]);
    }

    #[test]
    fn keyframes_are_recognized_in_both_codecs() {
        assert!(is_keyframe(Codec::H264, &[0, 0, 0, 1, 0x67, 0, 0, 1, 0x65]));
        assert!(!is_keyframe(Codec::H264, &[0, 0, 0, 1, 0x41, 1, 2]));
        assert!(!is_keyframe(Codec::Vp8, &[0x31, 0, 0]));
        assert!(!is_keyframe(Codec::Vp8, &[]));
    }
}
