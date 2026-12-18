//! Video keyframe sampling and audio-track extraction for multimodal search.
//!
//! Uses `ffprobe` / `ffmpeg` (bundled in the API/worker container image) on a
//! bounded temporary file so large uploads stay out of memory and every
//! temporary artifact is removed on drop.

use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::process::Command;

/// Maximum keyframes sampled from a single video regardless of duration.
pub(crate) const MAX_VIDEO_FRAMES: usize = 60;
/// Cap downloaded original video bytes per attachment (128 MiB).
pub(crate) const MAX_VIDEO_DOWNLOAD_BYTES: u64 = 128 * 1024 * 1024;
/// Cap each extracted JPEG keyframe (1.5 MiB; typical 768px frame is ~25–60 KiB).
const MAX_FRAME_BYTES: usize = 1_500_000;
/// Cap extracted mono MP3 audio sent to transcription (12 MiB ≈ 50 min at 32 kbps).
const MAX_AUDIO_BYTES: usize = 12 * 1024 * 1024;
/// Maximum audio duration extracted per video (30 minutes).
const MAX_AUDIO_DURATION_SECS: &str = "1800";
const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const FRAME_TIMEOUT: Duration = Duration::from_secs(20);
const AUDIO_TIMEOUT: Duration = Duration::from_secs(90);

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct VideoProbe {
    pub duration_secs: f64,
    pub has_audio: bool,
}

/// RAII temporary working directory cleaned up automatically when dropped.
pub(crate) struct TempWorkDir {
    path: PathBuf,
}

impl TempWorkDir {
    pub(crate) async fn create(tag: &str) -> Result<Self, ()> {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("caper-search-{tag}-{pid}-{seq}"));
        tokio::fs::create_dir_all(&path).await.map_err(|_| ())?;
        Ok(Self { path })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempWorkDir {
    fn drop(&mut self) {
        let path = std::mem::take(&mut self.path);
        if path.as_os_str().is_empty() {
            return;
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn_blocking(move || {
                let _ = std::fs::remove_dir_all(&path);
            });
        } else {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

/// Computes evenly-spaced integer-second timestamps to sample across a video.
///
/// - `<= 10s`: up to 3 frames (start / middle / end)
/// - `10–60s`: ~1 frame every 8s (3 to 8 frames)
/// - `> 60s`: scales evenly (~1 frame every 12s), capped at `MAX_VIDEO_FRAMES` (60)
pub(crate) fn compute_frame_timestamps(duration_secs: f64) -> Vec<u32> {
    if !duration_secs.is_finite() || duration_secs <= 0.5 {
        return Vec::new();
    }
    let target_count = if duration_secs <= 10.0 {
        3
    } else if duration_secs <= 60.0 {
        ((duration_secs / 8.0).ceil() as usize).clamp(3, 8)
    } else {
        ((duration_secs / 12.0).ceil() as usize).clamp(8, MAX_VIDEO_FRAMES)
    };

    let max_sec = (duration_secs - 0.25).max(0.0);
    let step = duration_secs / target_count as f64;
    let mut out = Vec::with_capacity(target_count);
    for idx in 0..target_count {
        let t = ((idx as f64 + 0.5) * step).clamp(0.0, max_sec);
        let sec = t.floor() as u32;
        if out.last().copied() != Some(sec) {
            out.push(sec);
        }
    }
    out
}

#[derive(Deserialize)]
struct FfprobeOutput {
    #[serde(default)]
    streams: Vec<FfprobeStream>,
    format: Option<FfprobeFormat>,
}

#[derive(Deserialize)]
struct FfprobeStream {
    codec_type: Option<String>,
}

#[derive(Deserialize)]
struct FfprobeFormat {
    duration: Option<String>,
}

/// Probes duration and audio stream presence via `ffprobe`.
pub(crate) async fn probe_video(path: &Path) -> Option<VideoProbe> {
    let output = tokio::time::timeout(
        PROBE_TIMEOUT,
        Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "format=duration:stream=codec_type",
                "-of",
                "json",
            ])
            .arg(path)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let parsed: FfprobeOutput = serde_json::from_slice(&output.stdout).ok()?;
    let duration_secs = parsed
        .format
        .and_then(|f| f.duration)
        .and_then(|d| d.trim().parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d >= 0.0)
        .unwrap_or(0.0);
    let has_audio = parsed
        .streams
        .iter()
        .any(|s| s.codec_type.as_deref() == Some("audio"));
    Some(VideoProbe {
        duration_secs,
        has_audio,
    })
}

/// Computes up to 3 evenly-spaced timestamps (in seconds) across an animated
/// GIF / short clip so captions or actions appearing mid-animation are indexed.
pub(crate) fn compute_gif_timestamps(duration_secs: f64) -> Vec<f64> {
    if !duration_secs.is_finite() || duration_secs < 0.3 {
        return vec![0.0];
    }
    if duration_secs < 0.8 {
        return vec![duration_secs * 0.25, duration_secs * 0.75];
    }
    vec![
        duration_secs * 0.15,
        duration_secs * 0.50,
        duration_secs * 0.85,
    ]
}

/// Extracts up to 3 evenly-spaced JPEG frames from an animated GIF/WebP/MP4.
pub(crate) async fn extract_animated_gif_frames(path: &Path) -> Vec<Vec<u8>> {
    let duration = probe_video(path)
        .await
        .map(|p| p.duration_secs)
        .unwrap_or(0.0);
    let timestamps = compute_gif_timestamps(duration);
    let results = futures_util::future::join_all(
        timestamps
            .into_iter()
            .map(|t| extract_frame_jpeg_at(path, t)),
    )
    .await;
    results.into_iter().flatten().collect()
}

/// Extracts a single resized JPEG frame at `second` using fast input seeking.
pub(crate) async fn extract_frame_jpeg(video_path: &Path, second: u32) -> Option<Vec<u8>> {
    extract_frame_jpeg_at(video_path, f64::from(second)).await
}

/// Extracts a lossless PNG frame for a custom emoji (preserving transparency).
/// Animated GIFs sample the middle frame when duration is measurable so
/// fade-in or blank first frames do not degrade the visual embedding.
pub(crate) async fn extract_emoji_png(media_path: &Path, is_animated_gif: bool) -> Option<Vec<u8>> {
    if is_animated_gif {
        let duration = probe_video(media_path)
            .await
            .map(|p| p.duration_secs)
            .unwrap_or(0.0);
        if duration >= 0.3
            && let Some(png) = extract_frame_png_at(media_path, Some(duration * 0.5)).await
        {
            return Some(png);
        }
    }
    extract_frame_png_at(media_path, None).await
}

async fn extract_frame_png_at(media_path: &Path, seconds: Option<f64>) -> Option<Vec<u8>> {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-nostdin", "-v", "error"]);
    if let Some(sec) = seconds.filter(|s| s.is_finite() && *s > 0.0) {
        cmd.args(["-ss", &format!("{sec:.2}")]);
    }
    let output = tokio::time::timeout(
        FRAME_TIMEOUT,
        cmd.arg("-i")
            .arg(media_path)
            .args([
                "-frames:v",
                "1",
                "-vf",
                "scale='min(768,iw)':'min(768,ih)':force_original_aspect_ratio=decrease",
                "-f",
                "image2pipe",
                "-vcodec",
                "png",
                "pipe:1",
            ])
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !output.status.success() || output.stdout.is_empty() || output.stdout.len() > MAX_FRAME_BYTES
    {
        return None;
    }
    Some(output.stdout)
}

async fn extract_frame_jpeg_at(media_path: &Path, seconds: f64) -> Option<Vec<u8>> {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-nostdin", "-v", "error"]);
    if seconds.is_finite() && seconds > 0.0 {
        cmd.args(["-ss", &format!("{seconds:.2}")]);
    }
    let output = tokio::time::timeout(
        FRAME_TIMEOUT,
        cmd.arg("-i")
            .arg(media_path)
            .args([
                "-frames:v",
                "1",
                "-vf",
                "scale='min(768,iw)':'min(768,ih)':force_original_aspect_ratio=decrease",
                "-q:v",
                "4",
                "-f",
                "mjpeg",
                "pipe:1",
            ])
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !output.status.success() || output.stdout.is_empty() || output.stdout.len() > MAX_FRAME_BYTES
    {
        return None;
    }
    Some(output.stdout)
}

/// Extracts the first `ANMF` frame of an animated WebP into a standalone
/// single-frame WebP container so `ffmpeg`'s still-WebP decoder can decode it.
/// Returns `None` for non-animated or malformed WebP payloads.
pub(crate) fn unwrap_animated_webp_first_frame(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    let mut offset = 12usize;
    let mut anmf_payload: Option<&[u8]> = None;
    while offset + 8 <= bytes.len() {
        let fourcc = &bytes[offset..offset + 4];
        let size = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().ok()?) as usize;
        let payload_start = offset + 8;
        let payload_end = payload_start.checked_add(size)?;
        if payload_end > bytes.len() {
            return None;
        }
        if fourcc == b"ANMF" {
            anmf_payload = Some(&bytes[payload_start..payload_end]);
            break;
        }
        offset = payload_end + (size & 1);
    }
    let frame = anmf_payload?;
    // ANMF header is 16 bytes: x(3), y(3), w-1(3), h-1(3), duration(3), flags(1).
    if frame.len() < 16 {
        return None;
    }
    let frame_w_bytes = &frame[6..9];
    let frame_h_bytes = &frame[9..12];

    let mut sub_offset = 16usize;
    let mut alph_chunk: Option<&[u8]> = None;
    let mut image_chunk: Option<(&[u8; 4], &[u8])> = None;
    while sub_offset + 8 <= frame.len() {
        let fourcc: &[u8; 4] = frame[sub_offset..sub_offset + 4].try_into().ok()?;
        let size =
            u32::from_le_bytes(frame[sub_offset + 4..sub_offset + 8].try_into().ok()?) as usize;
        let start = sub_offset + 8;
        let end = start.checked_add(size)?;
        if end > frame.len() {
            return None;
        }
        let padded_end = (end + (size & 1)).min(frame.len());
        match fourcc {
            b"ALPH" => alph_chunk = Some(&frame[sub_offset..padded_end]),
            b"VP8 " | b"VP8L" => {
                image_chunk = Some((fourcc, &frame[sub_offset..padded_end]));
                break;
            }
            _ => {}
        }
        sub_offset = end + (size & 1);
    }
    let (_, image_raw) = image_chunk?;

    let mut body = Vec::new();
    body.extend_from_slice(b"WEBP");
    if let Some(alph) = alph_chunk {
        // Extended WebP header with alpha flag (0x10) and this frame's dimensions.
        body.extend_from_slice(b"VP8X");
        body.extend_from_slice(&10u32.to_le_bytes());
        body.push(0x10);
        body.extend_from_slice(&[0u8; 3]);
        body.extend_from_slice(frame_w_bytes);
        body.extend_from_slice(frame_h_bytes);
        body.extend_from_slice(alph);
        if alph.len() % 2 == 1 {
            body.push(0);
        }
    }
    body.extend_from_slice(image_raw);
    if image_raw.len() % 2 == 1 {
        body.push(0);
    }

    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&u32::try_from(body.len()).ok()?.to_le_bytes());
    out.extend_from_slice(&body);
    Some(out)
}

/// Extracts a compact mono 16 kHz MP3 audio track for transcription.
pub(crate) async fn extract_audio_mp3(video_path: &Path, out_path: &Path) -> Option<Vec<u8>> {
    let status = tokio::time::timeout(
        AUDIO_TIMEOUT,
        Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-y", "-i"])
            .arg(video_path)
            .args([
                "-vn",
                "-t",
                MAX_AUDIO_DURATION_SECS,
                "-ac",
                "1",
                "-ar",
                "16000",
                "-b:a",
                "32k",
                "-f",
                "mp3",
            ])
            .arg(out_path)
            .status(),
    )
    .await
    .ok()?
    .ok()?;
    if !status.success() {
        return None;
    }
    let meta = tokio::fs::metadata(out_path).await.ok()?;
    if meta.len() == 0 || meta.len() > MAX_AUDIO_BYTES as u64 {
        return None;
    }
    tokio::fs::read(out_path).await.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_schedule_scales_smoothly_and_caps_at_max() {
        assert!(compute_frame_timestamps(0.0).is_empty());
        assert!(compute_frame_timestamps(f64::NAN).is_empty());

        let short = compute_frame_timestamps(6.0);
        assert_eq!(short, vec![1, 3, 5]);

        let medium = compute_frame_timestamps(48.0);
        assert_eq!(medium.len(), 6);
        assert_eq!(medium, vec![4, 12, 20, 28, 36, 44]);

        let one_min = compute_frame_timestamps(60.0);
        assert_eq!(one_min.len(), 8);

        let ten_min = compute_frame_timestamps(600.0);
        assert_eq!(ten_min.len(), 50);

        let hour_long = compute_frame_timestamps(3600.0);
        assert_eq!(hour_long.len(), MAX_VIDEO_FRAMES);
        assert!(*hour_long.first().unwrap() < 60);
        assert!(*hour_long.last().unwrap() > 3500);
    }

    #[test]
    fn gif_schedule_samples_three_frames_across_animation() {
        assert_eq!(compute_gif_timestamps(0.0), vec![0.0]);
        assert_eq!(compute_gif_timestamps(0.5).len(), 2);
        let normal = compute_gif_timestamps(2.0);
        assert_eq!(normal.len(), 3);
        assert!((normal[0] - 0.30).abs() < 1e-6);
        assert!((normal[1] - 1.00).abs() < 1e-6);
        assert!((normal[2] - 1.70).abs() < 1e-6);
    }

    #[test]
    fn unwrap_animated_webp_extracts_first_frame_and_ignores_still() {
        // Still VP8L WebP returns None.
        let mut still = Vec::new();
        still.extend_from_slice(b"RIFF");
        still.extend_from_slice(&16u32.to_le_bytes());
        still.extend_from_slice(b"WEBP");
        still.extend_from_slice(b"VP8L");
        still.extend_from_slice(&4u32.to_le_bytes());
        still.extend_from_slice(&[0x2f, 0, 0, 0]);
        assert!(unwrap_animated_webp_first_frame(&still).is_none());

        // Animated WebP with ANMF -> ALPH + VP8 produces a valid VP8X+ALPH+VP8 RIFF container.
        let mut anmf_payload = Vec::new();
        anmf_payload.extend_from_slice(&[0, 0, 0]); // x
        anmf_payload.extend_from_slice(&[0, 0, 0]); // y
        anmf_payload.extend_from_slice(&[127, 0, 0]); // w - 1 = 127
        anmf_payload.extend_from_slice(&[127, 0, 0]); // h - 1 = 127
        anmf_payload.extend_from_slice(&[100, 0, 0]); // duration
        anmf_payload.push(0); // flags
        anmf_payload.extend_from_slice(b"ALPH");
        anmf_payload.extend_from_slice(&2u32.to_le_bytes());
        anmf_payload.extend_from_slice(&[0x00, 0xff]);
        anmf_payload.extend_from_slice(b"VP8 ");
        anmf_payload.extend_from_slice(&4u32.to_le_bytes());
        anmf_payload.extend_from_slice(&[1, 2, 3, 4]);

        let mut anim = Vec::new();
        anim.extend_from_slice(b"WEBP");
        anim.extend_from_slice(b"ANMF");
        anim.extend_from_slice(&(anmf_payload.len() as u32).to_le_bytes());
        anim.extend_from_slice(&anmf_payload);
        let mut riff = Vec::new();
        riff.extend_from_slice(b"RIFF");
        riff.extend_from_slice(&(anim.len() as u32).to_le_bytes());
        riff.extend_from_slice(&anim);

        let extracted = unwrap_animated_webp_first_frame(&riff).expect("extracted first frame");
        assert_eq!(&extracted[0..4], b"RIFF");
        assert_eq!(&extracted[8..12], b"WEBP");
        assert_eq!(&extracted[12..16], b"VP8X");
        assert_eq!(extracted[20], 0x10); // alpha flag
        assert!(extracted.windows(4).any(|w| w == b"ALPH"));
        assert!(extracted.windows(4).any(|w| w == b"VP8 "));
    }
}
