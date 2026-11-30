//! Screen sharing's capture: what this computer can share, and frames of the
//! chosen screen or window into a WebRTC video source, capped at the call's
//! height and frame rate. Windows captures through Windows Graphics Capture or
//! DXGI; Linux through the desktop portal and PipeWire on Wayland (whose own
//! picker chooses), or X11 otherwise.

use libwebrtc::desktop_capturer::{
    CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions, DesktopFrame,
};
use libwebrtc::native::yuv_helper;
use libwebrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
use libwebrtc::video_source::native::NativeVideoSource;
use std::sync::atomic::{AtomicBool, Ordering};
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

/// A screen or window offered for sharing, named for the picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareChoice {
    pub source: ShareSource,
    pub title: String,
}

/// Linux on Wayland can only share through the desktop portal, which shows
/// its own picker; WebRTC chooses PipeWire under the same condition.
pub fn uses_system_picker() -> bool {
    cfg!(target_os = "linux")
        && std::env::var("XDG_SESSION_TYPE").is_ok_and(|kind| kind == "wayland")
        && std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// The screens, then the windows, this computer can share. Caper's own
/// windows are left out on Windows. Empty when nothing can be captured.
pub fn share_choices() -> Vec<ShareChoice> {
    if uses_system_picker() {
        return vec![ShareChoice {
            source: ShareSource::System,
            title: "Choose a screen or window".into(),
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
        })
        .collect();
    choices.extend(
        list(DesktopCaptureSourceType::Window)
            .into_iter()
            .filter(|window| !window.title().trim().is_empty())
            .map(|window| ShareChoice {
                source: ShareSource::Window(window.id()),
                title: window.title(),
            }),
    );
    choices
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

/// A running capture on its own thread. Dropping it stops capturing.
pub(crate) struct Capture {
    stop: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Capture {
    /// Starts capturing `source` into `video` and returns once its first
    /// frame arrived, so a share is offered only with a picture to send.
    pub(crate) async fn start(
        source: ShareSource,
        video: NativeVideoSource,
        max_height: u32,
        frame_rate: u32,
    ) -> Result<Self, CaptureFailure> {
        let (first, started) = tokio::sync::oneshot::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let ended = Arc::new(AtomicBool::new(false));
        let thread = {
            let (stop, ended) = (stop.clone(), ended.clone());
            std::thread::Builder::new()
                .name("caper-screen-capture".into())
                .spawn(move || capture(source, video, max_height, frame_rate, &stop, &ended, first))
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

type Started = tokio::sync::oneshot::Sender<Result<(), CaptureFailure>>;

fn capture(
    source: ShareSource,
    video: NativeVideoSource,
    max_height: u32,
    frame_rate: u32,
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
    capturer.start_capture(selected, move |result| match result {
        Ok(frame) => {
            let Some(buffer) = i420(&frame, max_height) else {
                return;
            };
            video.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, buffer));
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
    use super::fit;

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
}
