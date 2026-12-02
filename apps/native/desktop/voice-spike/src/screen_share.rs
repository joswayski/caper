//! Screen sharing's capture: what this computer can share (with live
//! thumbnails for the picker), frames of the chosen screen or window into a
//! WebRTC video source (plus a local BGRA preview frame), and echo-free
//! computer/application sound loopback on Windows and Linux.

use super::ScreenFrame;
use libwebrtc::audio_frame::AudioFrame;
use libwebrtc::audio_source::native::NativeAudioSource;
use libwebrtc::desktop_capturer::{
    CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions, DesktopFrame,
    capture_source_preview, is_window_shareable,
};
use libwebrtc::native::yuv_helper;
use libwebrtc::screen_audio::{self, ScreenAudioCapturer};
use libwebrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
use libwebrtc::video_source::native::NativeVideoSource;
use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What to share.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShareSource {
    Screen(u64),
    Window(u64),
    /// The desktop's own picker chooses (the Wayland portal).
    System,
}

/// A captured thumbnail for the visual screen/window picker: BGRA pixels
/// (`width * 4` bytes per row, opaque alpha).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareThumbnail {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<Vec<u8>>,
}

/// A screen or window offered for sharing, named for the picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareChoice {
    pub source: ShareSource,
    pub title: String,
    /// Secondary label: resolution ("2560 × 1440") or app name / "Minimized".
    pub detail: String,
}

/// Whether this computer can capture screen/application audio without echoing
/// Caper's own voice call.
pub fn supports_screen_audio() -> bool {
    screen_audio::supports_screen_audio()
}

/// Linux on Wayland can only share through the desktop portal, which shows
/// its own picker; WebRTC chooses PipeWire under the same condition.
pub fn uses_system_picker() -> bool {
    cfg!(target_os = "linux")
        && std::env::var("XDG_SESSION_TYPE").is_ok_and(|kind| kind == "wayland")
        && std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// The screens, then the windows, this computer can share. Caper's own
/// windows and hidden/cloaked system windows are left out on Windows.
pub fn share_choices() -> Vec<ShareChoice> {
    if uses_system_picker() {
        return vec![ShareChoice {
            source: ShareSource::System,
            title: "Choose a screen or window".into(),
            detail: String::new(),
        }];
    }
    let list = |kind| {
        DesktopCapturer::new(DesktopCapturerOptions::new(kind))
            .map(|capturer| capturer.get_source_list())
            .unwrap_or_default()
    };
    let screens = list(DesktopCaptureSourceType::Screen);
    let several = screens.len() > 1;
    let mut choices: Vec<_> = screens
        .iter()
        .enumerate()
        .map(|(index, screen)| ShareChoice {
            source: ShareSource::Screen(screen.id()),
            title: if several {
                format!("Screen {}", index + 1)
            } else {
                "Entire screen".into()
            },
            detail: String::new(),
        })
        .collect();
    choices.extend(
        list(DesktopCaptureSourceType::Window)
            .into_iter()
            .filter(|window| !window.title().trim().is_empty() && is_window_shareable(window.id()))
            .map(|window| ShareChoice {
                source: ShareSource::Window(window.id()),
                title: window.title(),
                detail: String::new(),
            }),
    );
    choices
}

/// Downscales a BGRA desktop frame to fit `(max_w, max_h)` preserving aspect
/// ratio and forcing opaque alpha (`0xFF`).
pub(crate) fn scale_bgra(
    data: &[u8],
    stride: usize,
    src_w: u32,
    src_h: u32,
    max_w: u32,
    max_h: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    if src_w < 2 || src_h < 2 || max_w < 2 || max_h < 2 || stride < src_w as usize * 4 {
        return None;
    }
    if data.len() < stride * src_h as usize {
        return None;
    }
    let scale = (f64::from(max_w) / f64::from(src_w))
        .min(f64::from(max_h) / f64::from(src_h))
        .min(1.0);
    let dst_w = ((f64::from(src_w) * scale).round() as u32).max(2);
    let dst_h = ((f64::from(src_h) * scale).round() as u32).max(2);
    let mut pixels = vec![0u8; dst_w as usize * dst_h as usize * 4];
    for y in 0..dst_h as usize {
        let sy = (y * src_h as usize) / dst_h as usize;
        let src_row = &data[sy * stride..sy * stride + src_w as usize * 4];
        let dst_row = &mut pixels[y * dst_w as usize * 4..(y + 1) * dst_w as usize * 4];
        for x in 0..dst_w as usize {
            let sx = (x * src_w as usize) / dst_w as usize;
            let s = sx * 4;
            let d = x * 4;
            dst_row[d] = src_row[s];
            dst_row[d + 1] = src_row[s + 1];
            dst_row[d + 2] = src_row[s + 2];
            dst_row[d + 3] = 0xFF;
        }
    }
    Some((dst_w, dst_h, pixels))
}

/// Captures one preview thumbnail and a detail string (resolution or app name)
/// for `source`, intended to run on a background thread for the picker UI.
pub fn capture_thumbnail(
    source: &ShareSource,
    max_w: u32,
    max_h: u32,
) -> (Option<ShareThumbnail>, String) {
    match source {
        ShareSource::System => (None, String::new()),
        ShareSource::Window(id) => {
            let (preview, detail) =
                capture_source_preview(DesktopCaptureSourceType::Window, *id, max_w, max_h);
            if let Some(preview) = preview {
                return (
                    Some(ShareThumbnail {
                        width: preview.width,
                        height: preview.height,
                        pixels: Arc::new(preview.pixels),
                    }),
                    detail,
                );
            }
            if detail.contains("Minimized") {
                return (None, detail);
            }
            // Fallback (Linux X11, or hardware-accelerated windows PrintWindow couldn't read).
            let (thumb, res) =
                grab_single_frame(DesktopCaptureSourceType::Window, *id, max_w, max_h);
            let detail = if detail.is_empty() { res } else { detail };
            (thumb, detail)
        }
        ShareSource::Screen(id) => {
            grab_single_frame(DesktopCaptureSourceType::Screen, *id, max_w, max_h)
        }
    }
}

fn grab_single_frame(
    kind: DesktopCaptureSourceType,
    id: u64,
    max_w: u32,
    max_h: u32,
) -> (Option<ShareThumbnail>, String) {
    let mut options = DesktopCapturerOptions::new(kind);
    options.set_include_cursor(false);
    let Some(mut capturer) = DesktopCapturer::new(options) else {
        return (None, String::new());
    };
    let Some(selected) = capturer
        .get_source_list()
        .into_iter()
        .find(|listed| listed.id() == id)
    else {
        return (None, String::new());
    };
    let captured: Arc<Mutex<Option<(ShareThumbnail, String)>>> = Arc::new(Mutex::new(None));
    let done = Arc::new(AtomicBool::new(false));
    let (slot, flag) = (captured.clone(), done.clone());
    capturer.start_capture(Some(selected), move |result| match result {
        Ok(frame) => {
            let (w, h) = (frame.width(), frame.height());
            if w >= 2
                && h >= 2
                && let Some((tw, th, pixels)) = scale_bgra(
                    frame.data(),
                    frame.stride() as usize,
                    w as u32,
                    h as u32,
                    max_w,
                    max_h,
                )
            {
                let res = format!("{w} \u{d7} {h}");
                if let Ok(mut guard) = slot.lock() {
                    *guard = Some((
                        ShareThumbnail {
                            width: tw,
                            height: th,
                            pixels: Arc::new(pixels),
                        },
                        res,
                    ));
                }
                flag.store(true, Ordering::Release);
            }
        }
        Err(CaptureError::Temporary) => {}
        Err(CaptureError::Permanent) => {
            flag.store(true, Ordering::Release);
        }
    });
    // WGC on Windows may need a few ticks before the first frame is ready.
    let deadline = Instant::now() + Duration::from_millis(350);
    while !done.load(Ordering::Acquire) && Instant::now() < deadline {
        capturer.capture_frame();
        if !done.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    captured
        .lock()
        .ok()
        .and_then(|mut guard| guard.take())
        .map_or((None, String::new()), |(thumb, res)| (Some(thumb), res))
}

/// A frame's size within the call's cap: never taller than `max_height`,
/// same shape, even sides for I420.
pub(crate) fn fit(width: u32, height: u32, max_height: u32) -> (u32, u32) {
    let (width, height) = if height > max_height && height > 0 {
        (
            (u64::from(width) * u64::from(max_height) / u64::from(height)) as u32,
            max_height,
        )
    } else {
        (width, height)
    };
    ((width & !1).max(2), (height & !1).max(2))
}

fn i420(frame: &DesktopFrame, max_height: u32) -> Option<I420Buffer> {
    let (width, height) = (frame.width(), frame.height());
    if width < 2 || height < 2 {
        return None;
    }
    let mut buffer = I420Buffer::new(width as u32, height as u32);
    let (stride_y, stride_u, stride_v) = buffer.strides();
    let (y, u, v) = buffer.data_mut();
    // libyuv's "ARGB" is BGRA in memory: the desktop frame's layout.
    yuv_helper::argb_to_i420(
        frame.data(),
        frame.stride(),
        y,
        stride_y,
        u,
        stride_u,
        v,
        stride_v,
        width,
        height,
    );
    let (fitted_width, fitted_height) = fit(width as u32, height as u32, max_height);
    Some(
        if (fitted_width, fitted_height) == (width as u32, height as u32) {
            buffer
        } else {
            buffer.scale(fitted_width as i32, fitted_height as i32)
        },
    )
}

/// Why a capture did not start.
#[derive(Debug, PartialEq, Eq)]
pub enum CaptureFailure {
    /// The desktop's picker was dismissed: not an error.
    Cancelled,
    Failed(String),
}

/// A running video capture on its own thread. Dropping it stops capturing.
pub(crate) struct Capture {
    stop: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Capture {
    /// Starts capturing `source` into `video` (and optionally updating a local
    /// BGRA preview sink) and returns once its first frame arrived, so a share
    /// is offered only with a picture to send.
    pub(crate) async fn start(
        source: ShareSource,
        video: NativeVideoSource,
        max_height: u32,
        frame_rate: u32,
        preview: Option<Arc<Mutex<Option<ScreenFrame>>>>,
    ) -> Result<Self, CaptureFailure> {
        let (first, started) = tokio::sync::oneshot::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let ended = Arc::new(AtomicBool::new(false));
        let thread = {
            let (stop, ended) = (stop.clone(), ended.clone());
            std::thread::Builder::new()
                .name("caper-screen-capture".into())
                .spawn(move || {
                    capture(
                        source, video, max_height, frame_rate, preview, &stop, &ended, first,
                    )
                })
                .map_err(|_| CaptureFailure::Failed("Your screen couldn't be captured.".into()))?
        };
        let capture = Self {
            stop,
            ended,
            thread: Some(thread),
        };
        match started.await {
            Ok(Ok(())) => Ok(capture),
            Ok(Err(failure)) => Err(failure),
            Err(_) => Err(CaptureFailure::Failed(
                "Your screen couldn't be captured.".into(),
            )),
        }
    }

    /// The shared screen or window went away, or the desktop stopped sharing.
    pub(crate) fn ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Running echo-free loopback audio capture feeding a `NativeAudioSource`.
/// Dropping it stops capture.
pub(crate) struct AudioCapture {
    _capturer: ScreenAudioCapturer,
}

impl AudioCapture {
    pub(crate) fn start(source: &ShareSource, audio: NativeAudioSource) -> Option<Self> {
        let (window_id, include_window_only) = match source {
            ShareSource::Window(id) => (*id, true),
            ShareSource::Screen(_) | ShareSource::System => (0, false),
        };
        let capturer = ScreenAudioCapturer::start(
            window_id,
            include_window_only,
            move |samples, rate, ch| {
                if ch == 0 || samples.is_empty() {
                    return;
                }
                let frame = AudioFrame {
                    data: Cow::Borrowed(samples),
                    sample_rate: rate,
                    num_channels: ch,
                    samples_per_channel: (samples.len() as u32) / ch,
                };
                let _ = audio.capture_frame_direct(&frame);
            },
        )?;
        Some(Self {
            _capturer: capturer,
        })
    }
}

type Started = tokio::sync::oneshot::Sender<Result<(), CaptureFailure>>;

#[allow(clippy::too_many_arguments)]
fn capture(
    source: ShareSource,
    video: NativeVideoSource,
    max_height: u32,
    frame_rate: u32,
    preview: Option<Arc<Mutex<Option<ScreenFrame>>>>,
    stop: &AtomicBool,
    ended: &Arc<AtomicBool>,
    first: Started,
) {
    let kind = match source {
        ShareSource::Window(_) => DesktopCaptureSourceType::Window,
        #[cfg(target_os = "linux")]
        ShareSource::System => DesktopCaptureSourceType::Generic,
        _ => DesktopCaptureSourceType::Screen,
    };
    let mut options = DesktopCapturerOptions::new(kind);
    options.set_include_cursor(true);
    let failed = |first: Started, detail: &str| {
        let _ = first.send(Err(CaptureFailure::Failed(detail.into())));
    };
    let Some(mut capturer) = DesktopCapturer::new(options) else {
        return failed(first, "This computer can't share its screen.");
    };
    let selected = match source {
        ShareSource::Screen(id) | ShareSource::Window(id) => {
            let Some(found) = capturer
                .get_source_list()
                .into_iter()
                .find(|listed| listed.id() == id)
            else {
                return failed(first, "That screen or window is no longer available.");
            };
            Some(found)
        }
        ShareSource::System => None,
    };
    let picker = selected.is_none();
    let first = Arc::new(Mutex::new(Some(first)));
    let (frames, callback_ended) = (first.clone(), ended.clone());
    let preview_seq = Arc::new(AtomicU64::new(0));
    let mut last_preview = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);
    capturer.start_capture(selected, move |result| match result {
        Ok(frame) => {
            let Some(buffer) = i420(&frame, max_height) else {
                return;
            };
            video.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, buffer));
            // Keep a local BGRA preview (~30 fps max, up to 960×540) so the sharer can see what they share.
            if let Some(sink) = &preview
                && last_preview.elapsed() >= Duration::from_millis(33)
                && let Some((pw, ph, pixels)) = scale_bgra(
                    frame.data(),
                    frame.stride() as usize,
                    frame.width() as u32,
                    frame.height() as u32,
                    960,
                    540,
                )
            {
                last_preview = Instant::now();
                let sequence = preview_seq.fetch_add(1, Ordering::Relaxed) + 1;
                if let Ok(mut guard) = sink.lock() {
                    *guard = Some(ScreenFrame {
                        width: pw,
                        height: ph,
                        pixels: Arc::new(pixels),
                        sequence,
                    });
                }
            }
            if let Some(first) = frames.lock().ok().and_then(|mut first| first.take()) {
                let _ = first.send(Ok(()));
            }
        }
        Err(CaptureError::Temporary) => {}
        Err(CaptureError::Permanent) => {
            callback_ended.store(true, Ordering::Release);
            if let Some(first) = frames.lock().ok().and_then(|mut first| first.take()) {
                let _ = first.send(Err(if picker {
                    CaptureFailure::Cancelled
                } else {
                    CaptureFailure::Failed("Your screen couldn't be captured.".into())
                }));
            }
        }
    });
    let interval = Duration::from_secs_f64(1.0 / f64::from(frame_rate.max(1)));
    while !stop.load(Ordering::Acquire) && !ended.load(Ordering::Acquire) {
        let started = Instant::now();
        capturer.capture_frame();
        std::thread::sleep(interval.saturating_sub(started.elapsed()));
    }
}

#[cfg(test)]
mod tests {
    use super::{fit, scale_bgra};

    #[test]
    fn frames_fit_the_calls_height_keeping_their_shape() {
        assert_eq!(fit(1920, 1080, 1080), (1920, 1080));
        assert_eq!(fit(3840, 2160, 1080), (1920, 1080));
        // A tall portrait window keeps its shape at the cap.
        assert_eq!(fit(1000, 2000, 1080), (540, 1080));
        // Odd sides round down to even for I420.
        assert_eq!(fit(1366, 767, 1080), (1366, 766));
        assert_eq!(fit(2561, 1441, 1080), (1918, 1080));
        assert_eq!(fit(1, 1, 1080), (2, 2));
    }

    #[test]
    fn scale_bgra_preserves_aspect_and_forces_opaque_alpha() {
        let mut src = vec![0u8; 8 * 4 * 4];
        for px in src.as_chunks_mut::<4>().0 {
            px[0] = 10;
            px[1] = 20;
            px[2] = 30;
            px[3] = 0; // transparent in source
        }
        let (w, h, out) = scale_bgra(&src, 8 * 4, 8, 4, 4, 4).expect("scaled");
        assert_eq!((w, h), (4, 2));
        assert_eq!(out.len(), 4 * 2 * 4);
        assert!(
            out.as_chunks::<4>()
                .0
                .iter()
                .all(|px| *px == [10, 20, 30, 0xFF])
        );
    }
}
