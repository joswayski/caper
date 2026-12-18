//! Screen sharing's capture: what this computer can share (with live
//! thumbnails for the picker), frames of the chosen screen or window into a
//! WebRTC video source (plus a local BGRA preview frame), and echo-free
//! computer/application sound loopback on Windows and Linux.

use super::{FramePool, OwnScreenPreview, ScreenFrame};
use libwebrtc::desktop_capturer::{
    CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions, DesktopFrame,
    capture_source_preview, is_window_shareable,
};
use libwebrtc::native::yuv_helper;
use libwebrtc::screen_audio::{self, ScreenAudioCapturer};
use libwebrtc::video_frame::{I420Buffer, VideoBuffer, VideoFrame, VideoRotation};
use libwebrtc::video_source::native::NativeVideoSource;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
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

fn scaled_dims(
    data: &[u8],
    stride: usize,
    src_w: u32,
    src_h: u32,
    max_w: u32,
    max_h: u32,
) -> Option<(u32, u32)> {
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
    Some((dst_w, dst_h))
}

#[allow(clippy::too_many_arguments)]
fn fill_scaled_bgra(
    data: &[u8],
    stride: usize,
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    sx_spans: &mut Vec<(usize, usize)>,
    pixels: &mut [u8],
) {
    let (src_w, src_h, dst_w, dst_h) = (
        src_w as usize,
        src_h as usize,
        dst_w as usize,
        dst_h as usize,
    );
    // Exact 1:1 copy when the source already fits: keeps native text razor-sharp.
    if dst_w == src_w && dst_h == src_h {
        for y in 0..dst_h {
            let src_row = &data[y * stride..y * stride + src_w * 4];
            let dst_row = &mut pixels[y * dst_w * 4..(y + 1) * dst_w * 4];
            for (dst_px, src_px) in dst_row
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(src_row.as_chunks::<4>().0.iter())
            {
                dst_px[0] = src_px[0];
                dst_px[1] = src_px[1];
                dst_px[2] = src_px[2];
                dst_px[3] = 0xFF;
            }
        }
        return;
    }
    // Area-averaged box downscaling: preserves thin 1px text strokes instead of
    // dropping rows/columns like nearest-neighbor sampling.
    sx_spans.clear();
    sx_spans.reserve(dst_w);
    for x in 0..dst_w {
        let sx0 = (x * src_w) / dst_w;
        let sx1 = (((x + 1) * src_w) / dst_w).max(sx0 + 1).min(src_w);
        sx_spans.push((sx0, sx1));
    }
    for y in 0..dst_h {
        let sy0 = (y * src_h) / dst_h;
        let sy1 = (((y + 1) * src_h) / dst_h).max(sy0 + 1).min(src_h);
        let row_count = sy1 - sy0;
        let dst_row = &mut pixels[y * dst_w * 4..(y + 1) * dst_w * 4];
        for (dst_px, &(sx0, sx1)) in dst_row
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(sx_spans.iter())
        {
            let mut sum_b = 0u32;
            let mut sum_g = 0u32;
            let mut sum_r = 0u32;
            for sy in sy0..sy1 {
                let src_row = &data[sy * stride..sy * stride + src_w * 4];
                for sx in sx0..sx1 {
                    let s = sx * 4;
                    sum_b += u32::from(src_row[s]);
                    sum_g += u32::from(src_row[s + 1]);
                    sum_r += u32::from(src_row[s + 2]);
                }
            }
            let count = (row_count * (sx1 - sx0)) as u32;
            let half = count / 2;
            dst_px[0] = ((sum_b + half) / count) as u8;
            dst_px[1] = ((sum_g + half) / count) as u8;
            dst_px[2] = ((sum_r + half) / count) as u8;
            dst_px[3] = 0xFF;
        }
    }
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
    let (dst_w, dst_h) = scaled_dims(data, stride, src_w, src_h, max_w, max_h)?;
    let mut sx_spans = Vec::with_capacity(dst_w as usize);
    let mut pixels = vec![0u8; dst_w as usize * dst_h as usize * 4];
    fill_scaled_bgra(
        data,
        stride,
        src_w,
        src_h,
        dst_w,
        dst_h,
        &mut sx_spans,
        &mut pixels,
    );
    Some((dst_w, dst_h, pixels))
}

/// Downscales a BGRA desktop frame into a pooled `Arc<Vec<u8>>` reusing `sx_spans`
/// and unshared pool slots for zero steady-state allocations.
#[allow(clippy::too_many_arguments)]
fn scale_bgra_pooled(
    data: &[u8],
    stride: usize,
    src_w: u32,
    src_h: u32,
    max_w: u32,
    max_h: u32,
    pool: &mut FramePool,
    sx_spans: &mut Vec<(usize, usize)>,
) -> Option<(u32, u32, Arc<Vec<u8>>)> {
    let (dst_w, dst_h) = scaled_dims(data, stride, src_w, src_h, max_w, max_h)?;
    let pixels = pool.fill(dst_w as usize * dst_h as usize * 4, |dst| {
        fill_scaled_bgra(data, stride, src_w, src_h, dst_w, dst_h, sx_spans, dst);
    });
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

/// Active tab for live picker preview scheduling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerKind {
    Screens,
    Windows,
}

impl PickerKind {
    fn as_u8(self) -> u8 {
        match self {
            Self::Screens => 0,
            Self::Windows => 1,
        }
    }

    fn from_u8(v: u8) -> Self {
        if v == 0 { Self::Screens } else { Self::Windows }
    }
}

struct ScreenThumbCapturer {
    capturer: DesktopCapturer,
    latest: Arc<Mutex<Option<(ShareThumbnail, String)>>>,
    dead: Arc<AtomicBool>,
    max_w: u32,
    max_h: u32,
    started: bool,
}

impl ScreenThumbCapturer {
    fn new(id: u64, max_w: u32, max_h: u32) -> Option<Self> {
        let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Screen);
        options.set_include_cursor(false);
        let mut capturer = DesktopCapturer::new(options)?;
        let selected = capturer
            .get_source_list()
            .into_iter()
            .find(|listed| listed.id() == id)?;
        let latest: Arc<Mutex<Option<(ShareThumbnail, String)>>> = Arc::new(Mutex::new(None));
        let dead = Arc::new(AtomicBool::new(false));
        let (slot, flag) = (latest.clone(), dead.clone());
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
                }
            }
            Err(CaptureError::Temporary) => {}
            Err(CaptureError::Permanent) => {
                flag.store(true, Ordering::Release);
            }
        });
        Some(Self {
            capturer,
            latest,
            dead,
            max_w,
            max_h,
            started: false,
        })
    }

    fn capture(&mut self) -> (Option<ShareThumbnail>, String) {
        if self.dead.load(Ordering::Acquire) {
            return (None, String::new());
        }
        if let Ok(mut guard) = self.latest.lock() {
            *guard = None;
        }
        if !self.started {
            let deadline = Instant::now() + Duration::from_millis(350);
            while !self.dead.load(Ordering::Acquire) && Instant::now() < deadline {
                self.capturer.capture_frame();
                if self.latest.lock().ok().is_some_and(|g| g.is_some()) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            self.started = true;
        } else {
            self.capturer.capture_frame();
            if !self.dead.load(Ordering::Acquire)
                && self.latest.lock().ok().is_some_and(|g| g.is_none())
            {
                std::thread::sleep(Duration::from_millis(15));
                self.capturer.capture_frame();
            }
        }
        self.latest
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
            .map_or((None, String::new()), |(thumb, res)| (Some(thumb), res))
    }
}

/// Reusable thumbnail capturer for the visual screen & window picker.
/// Keeps persistent `DesktopCapturer` handles for screen sources so live
/// screen previews update smoothly without restarting DXGI/WGC/X11 capture
/// on every frame.
pub struct ThumbnailSession {
    screens: HashMap<u64, ScreenThumbCapturer>,
    window_fallback: HashSet<u64>,
}

impl Default for ThumbnailSession {
    fn default() -> Self {
        Self::new()
    }
}

impl ThumbnailSession {
    pub fn new() -> Self {
        Self {
            screens: HashMap::new(),
            window_fallback: HashSet::new(),
        }
    }

    /// Drops persistent screen capturers (e.g. while browsing the Windows tab).
    pub fn release_screens(&mut self) {
        self.screens.clear();
    }

    /// Captures a preview thumbnail for `source`, reusing persistent screen
    /// capturers across calls. When `allow_slow_window_fallback` is `false` on
    /// Windows, windows that previously failed fast `PrintWindow` are skipped so
    /// background sweeps never stall on WGC startup.
    pub fn capture(
        &mut self,
        source: &ShareSource,
        max_w: u32,
        max_h: u32,
        allow_slow_window_fallback: bool,
    ) -> (Option<ShareThumbnail>, String) {
        match source {
            ShareSource::System => (None, String::new()),
            ShareSource::Screen(id) => {
                let needs_new = self.screens.get(id).is_none_or(|c| {
                    c.dead.load(Ordering::Acquire) || c.max_w != max_w || c.max_h != max_h
                });
                if needs_new {
                    self.screens.remove(id);
                    if let Some(cap) = ScreenThumbCapturer::new(*id, max_w, max_h) {
                        self.screens.insert(*id, cap);
                    }
                }
                let Some(cap) = self.screens.get_mut(id) else {
                    return (None, String::new());
                };
                let result = cap.capture();
                if cap.dead.load(Ordering::Acquire) {
                    self.screens.remove(id);
                }
                result
            }
            ShareSource::Window(id) => {
                let (preview, detail) =
                    capture_source_preview(DesktopCaptureSourceType::Window, *id, max_w, max_h);
                if let Some(preview) = preview {
                    self.window_fallback.remove(id);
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
                if !allow_slow_window_fallback
                    && cfg!(target_os = "windows")
                    && self.window_fallback.contains(id)
                {
                    return (None, detail);
                }
                self.window_fallback.insert(*id);
                let (thumb, res) =
                    grab_single_frame(DesktopCaptureSourceType::Window, *id, max_w, max_h);
                let detail = if detail.is_empty() { res } else { detail };
                (thumb, detail)
            }
        }
    }
}

struct LiveControl {
    stop: AtomicBool,
    active_tab: AtomicU8,
    selected: AtomicUsize,
    wake_lock: Mutex<u64>,
    wake_cv: Condvar,
}

impl LiveControl {
    fn new(tab: PickerKind, selected: Option<usize>) -> Self {
        Self {
            stop: AtomicBool::new(false),
            active_tab: AtomicU8::new(tab.as_u8()),
            selected: AtomicUsize::new(selected.unwrap_or(usize::MAX)),
            wake_lock: Mutex::new(0),
            wake_cv: Condvar::new(),
        }
    }

    fn notify(&self) {
        if let Ok(mut seq) = self.wake_lock.lock() {
            *seq = seq.wrapping_add(1);
        }
        self.wake_cv.notify_all();
    }

    fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.notify();
    }

    fn wait(&self, duration: Duration, last_seq: &mut u64) -> bool {
        let mut guard = self
            .wake_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *guard == *last_seq && !self.stop.load(Ordering::Acquire) {
            let (next, _) = self
                .wake_cv
                .wait_timeout(guard, duration)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard = next;
        }
        *last_seq = *guard;
        !self.stop.load(Ordering::Acquire)
    }
}

#[derive(Default)]
struct CachedSlot {
    loaded: bool,
    thumb: Option<ShareThumbnail>,
    detail: String,
}

/// Decides whether a captured frame should be delivered to the UI, skipping
/// identical frames on idle screens/windows and never clobbering a live preview
/// with a transient `None` miss.
fn should_deliver_update(
    slot: &mut CachedSlot,
    thumb: Option<ShareThumbnail>,
    detail: String,
) -> Option<(Option<ShareThumbnail>, String)> {
    let first = !slot.loaded;
    slot.loaded = true;
    let detail_changed = !detail.is_empty() && detail != slot.detail;
    if detail_changed {
        slot.detail = detail.clone();
    }
    if let Some(new_thumb) = thumb {
        let pixels_changed = slot.thumb.as_ref() != Some(&new_thumb);
        if first || pixels_changed || detail_changed {
            slot.thumb = Some(new_thumb.clone());
            return Some((Some(new_thumb), slot.detail.clone()));
        }
        return None;
    }
    if detail.contains("Minimized") {
        let had_thumb = slot.thumb.take().is_some();
        if first || had_thumb || detail_changed {
            return Some((None, slot.detail.clone()));
        }
        return None;
    }
    if first || detail_changed {
        return Some((None, slot.detail.clone()));
    }
    None
}

/// Drives continuous live thumbnail captures on a background thread while the
/// visual screen & window picker is open. Dropping it stops capture promptly.
pub struct LiveThumbnails {
    control: Arc<LiveControl>,
}

impl LiveThumbnails {
    /// Starts the live capture loop for `sources`, invoking `deliver` whenever
    /// a source loads or its preview changes. Returning `false` from `deliver`
    /// stops the worker.
    pub fn start(
        sources: Vec<ShareSource>,
        initial_tab: PickerKind,
        initial_selected: Option<usize>,
        mut deliver: impl FnMut(usize, Option<ShareThumbnail>, String) -> bool + Send + 'static,
    ) -> Self {
        let control = Arc::new(LiveControl::new(initial_tab, initial_selected));
        let worker = control.clone();
        let _ = std::thread::Builder::new()
            .name("caper-share-thumbs".into())
            .spawn(move || {
                let mut session = ThumbnailSession::new();
                let mut cache: Vec<CachedSlot> =
                    (0..sources.len()).map(|_| CachedSlot::default()).collect();
                let screen_indices: Vec<usize> = sources
                    .iter()
                    .enumerate()
                    .filter_map(|(i, s)| matches!(s, ShareSource::Screen(_)).then_some(i))
                    .collect();
                let window_indices: Vec<usize> = sources
                    .iter()
                    .enumerate()
                    .filter_map(|(i, s)| matches!(s, ShareSource::Window(_)).then_some(i))
                    .collect();
                let mut win_cursor = 0usize;
                let mut wake_seq = 0u64;

                let capture_one =
                    |session: &mut ThumbnailSession,
                     cache: &mut [CachedSlot],
                     deliver: &mut dyn FnMut(usize, Option<ShareThumbnail>, String) -> bool,
                     idx: usize,
                     allow_slow: bool|
                     -> bool {
                        let source = &sources[idx];
                        let (max_w, max_h) = match source {
                            ShareSource::Screen(_) => (480, 270),
                            _ => (320, 180),
                        };
                        let (thumb, detail) = session.capture(source, max_w, max_h, allow_slow);
                        if worker.stop.load(Ordering::Acquire) {
                            return false;
                        }
                        if let Some((out_thumb, out_detail)) =
                            should_deliver_update(&mut cache[idx], thumb, detail)
                        {
                            return deliver(idx, out_thumb, out_detail);
                        }
                        true
                    };

                while !worker.stop.load(Ordering::Acquire) {
                    let tab = PickerKind::from_u8(worker.active_tab.load(Ordering::Acquire));
                    let selected = worker.selected.load(Ordering::Acquire);
                    match tab {
                        PickerKind::Screens => {
                            let started = Instant::now();
                            for &idx in &screen_indices {
                                if worker.stop.load(Ordering::Acquire)
                                    || PickerKind::from_u8(
                                        worker.active_tab.load(Ordering::Acquire),
                                    ) != PickerKind::Screens
                                {
                                    break;
                                }
                                if !capture_one(&mut session, &mut cache, &mut deliver, idx, true) {
                                    return;
                                }
                            }
                            let wait_for =
                                Duration::from_millis(66).saturating_sub(started.elapsed());
                            if !wait_for.is_zero() && !worker.wait(wait_for, &mut wake_seq) {
                                break;
                            }
                        }
                        PickerKind::Windows => {
                            session.release_screens();
                            let started = Instant::now();
                            let mut warmed_any = false;
                            for &idx in &window_indices {
                                if worker.stop.load(Ordering::Acquire)
                                    || PickerKind::from_u8(
                                        worker.active_tab.load(Ordering::Acquire),
                                    ) != PickerKind::Windows
                                {
                                    break;
                                }
                                if !cache[idx].loaded {
                                    warmed_any = true;
                                    if !capture_one(
                                        &mut session,
                                        &mut cache,
                                        &mut deliver,
                                        idx,
                                        true,
                                    ) {
                                        return;
                                    }
                                }
                            }
                            if warmed_any {
                                continue;
                            }
                            if !window_indices.is_empty() {
                                if selected < sources.len()
                                    && matches!(sources[selected], ShareSource::Window(_))
                                    && !capture_one(
                                        &mut session,
                                        &mut cache,
                                        &mut deliver,
                                        selected,
                                        true,
                                    )
                                {
                                    return;
                                }
                                let batch = window_indices.len().min(4);
                                for _ in 0..batch {
                                    if worker.stop.load(Ordering::Acquire)
                                        || PickerKind::from_u8(
                                            worker.active_tab.load(Ordering::Acquire),
                                        ) != PickerKind::Windows
                                    {
                                        break;
                                    }
                                    let idx = window_indices[win_cursor % window_indices.len()];
                                    win_cursor = win_cursor.wrapping_add(1);
                                    if idx == selected {
                                        continue;
                                    }
                                    if !capture_one(
                                        &mut session,
                                        &mut cache,
                                        &mut deliver,
                                        idx,
                                        false,
                                    ) {
                                        return;
                                    }
                                }
                            }
                            let wait_for =
                                Duration::from_millis(100).saturating_sub(started.elapsed());
                            if !wait_for.is_zero() && !worker.wait(wait_for, &mut wake_seq) {
                                break;
                            }
                        }
                    }
                }
            });
        Self { control }
    }

    pub fn set_tab(&self, tab: PickerKind) {
        self.control
            .active_tab
            .store(tab.as_u8(), Ordering::Release);
        self.control.notify();
    }

    pub fn set_selected(&self, index: Option<usize>) {
        self.control
            .selected
            .store(index.unwrap_or(usize::MAX), Ordering::Release);
        self.control.notify();
    }
}

impl Drop for LiveThumbnails {
    fn drop(&mut self) {
        self.control.stop();
    }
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

/// The frame as I420 within `max_height`. A frame that needs scaling is
/// converted into `scratch`, kept between frames of the same size, since only
/// the scaled copy goes to WebRTC.
fn i420(
    frame: &DesktopFrame,
    max_height: u32,
    scratch: &mut Option<I420Buffer>,
) -> Option<I420Buffer> {
    let (width, height) = (frame.width(), frame.height());
    if width < 2 || height < 2 {
        return None;
    }
    let (fitted_width, fitted_height) = fit(width as u32, height as u32, max_height);
    let scaled = (fitted_width, fitted_height) != (width as u32, height as u32);
    let mut fresh = None;
    let buffer = if scaled {
        if scratch
            .as_ref()
            .is_none_or(|buffer| (buffer.width(), buffer.height()) != (width as u32, height as u32))
        {
            *scratch = Some(I420Buffer::new(width as u32, height as u32));
        }
        scratch.as_mut()?
    } else {
        fresh.insert(I420Buffer::new(width as u32, height as u32))
    };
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
    if scaled {
        Some(buffer.scale(fitted_width as i32, fitted_height as i32))
    } else {
        fresh
    }
}

/// Where a capture's frames go.
pub(crate) enum VideoSink {
    /// libwebrtc's video source.
    Webrtc(NativeVideoSource),
    /// caper-rtc's encoder, through the newest-frame mailbox.
    Frames(FrameSlot),
}

/// A captured picture as tightly packed I420 (even sides).
pub(crate) struct I420Frame {
    pub(crate) data: Vec<u8>,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) captured: Instant,
}

#[derive(Default)]
struct Slot {
    frame: Option<I420Frame>,
    /// A buffer the encoder finished with, for the next frame.
    spare: Option<Vec<u8>>,
}

/// Holds the newest captured frame until the encoder takes it. A frame the
/// encoder had no time for is replaced, never queued, so a slow encoder
/// drops frames instead of falling behind. Buffers go round, not reallocated.
#[derive(Clone, Default)]
pub(crate) struct FrameSlot(Arc<(Mutex<Slot>, Condvar)>);

impl FrameSlot {
    fn put(&self, buffer: &I420Buffer) {
        let (width, height) = (buffer.width() as usize, buffer.height() as usize);
        let (stride_y, stride_u, stride_v) = buffer.strides();
        let (y, u, v) = buffer.data();
        let Ok(mut slot) = self.0.0.lock() else {
            return;
        };
        let mut data = slot
            .frame
            .take()
            .map(|frame| frame.data)
            .or_else(|| slot.spare.take())
            .unwrap_or_default();
        data.clear();
        let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
        for (plane, stride, w, h) in [
            (y, stride_y, width, height),
            (u, stride_u, cw, ch),
            (v, stride_v, cw, ch),
        ] {
            for row in plane.chunks(stride as usize).take(h) {
                data.extend_from_slice(&row[..w]);
            }
        }
        slot.frame = Some(I420Frame {
            data,
            width,
            height,
            captured: Instant::now(),
        });
        self.0.1.notify_one();
    }

    /// The newest frame, waiting up to `timeout` for one.
    pub(crate) fn take(&self, timeout: Duration) -> Option<I420Frame> {
        let slot = self.0.0.lock().ok()?;
        let (mut slot, _) = self
            .0
            .1
            .wait_timeout_while(slot, timeout, |slot| slot.frame.is_none())
            .ok()?;
        slot.frame.take()
    }

    /// Returns a taken frame's buffer for reuse.
    pub(crate) fn recycle(&self, data: Vec<u8>) {
        if let Ok(mut slot) = self.0.0.lock() {
            slot.spare = Some(data);
        }
    }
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
        video: VideoSink,
        max_height: u32,
        frame_rate: u32,
        preview: Option<OwnScreenPreview>,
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

/// Running echo-free loopback audio capture: `sound` gets interleaved
/// samples with their rate and channel count. Dropping it stops capture.
pub(crate) struct AudioCapture {
    _capturer: ScreenAudioCapturer,
}

impl AudioCapture {
    pub(crate) fn start(
        source: &ShareSource,
        mut sound: impl FnMut(&[i16], u32, u32) + Send + 'static,
    ) -> Option<Self> {
        let (window_id, include_window_only) = match source {
            ShareSource::Window(id) => (*id, true),
            ShareSource::Screen(_) | ShareSource::System => (0, false),
        };
        let capturer = ScreenAudioCapturer::start(
            window_id,
            include_window_only,
            move |samples, rate, ch| {
                if ch != 0 && !samples.is_empty() {
                    sound(samples, rate, ch);
                }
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
    video: VideoSink,
    max_height: u32,
    frame_rate: u32,
    preview: Option<OwnScreenPreview>,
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
    let mut scratch = None;
    let mut preview_pool = FramePool::default();
    let mut sx_spans = Vec::new();
    let preview_max_h = max_height.max(1080);
    let preview_max_w = (preview_max_h.saturating_mul(16) / 9).max(1920);
    capturer.start_capture(selected, move |result| match result {
        Ok(frame) => {
            let Some(buffer) = i420(&frame, max_height, &mut scratch) else {
                return;
            };
            match &video {
                VideoSink::Webrtc(source) => {
                    source.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, buffer));
                }
                VideoSink::Frames(slot) => slot.put(&buffer),
            }
            // Keep a sharp local BGRA preview (up to the share's capture cap,
            // 1:1 lossless for windows that fit) only while the UI observes it.
            if let Some(sink) = &preview
                && sink.is_observed()
                && last_preview.elapsed() >= Duration::from_millis(33)
                && let Some((pw, ph, pixels)) = scale_bgra_pooled(
                    frame.data(),
                    frame.stride() as usize,
                    frame.width() as u32,
                    frame.height() as u32,
                    preview_max_w,
                    preview_max_h,
                    &mut preview_pool,
                    &mut sx_spans,
                )
            {
                last_preview = Instant::now();
                let sequence = preview_seq.fetch_add(1, Ordering::Relaxed) + 1;
                if let Ok(mut guard) = sink.frame.lock() {
                    *guard = Some(ScreenFrame {
                        width: pw,
                        height: ph,
                        pixels,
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
    use super::{
        CachedSlot, LiveControl, PickerKind, ShareThumbnail, fit, scale_bgra, should_deliver_update,
    };
    use std::sync::Arc;
    use std::time::{Duration, Instant};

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

    #[test]
    fn scale_bgra_preserves_thin_strokes_via_area_averaging() {
        // 4×2 frame with a 1px vertical white line at x=1 (would be dropped by
        // nearest-neighbor 2× downscale sampling only x=0,2).
        let mut src = vec![0u8; 4 * 2 * 4];
        for y in 0..2 {
            let idx = (y * 4 + 1) * 4;
            src[idx] = 200;
            src[idx + 1] = 200;
            src[idx + 2] = 200;
            src[idx + 3] = 255;
        }
        let (w, h, out) = scale_bgra(&src, 4 * 4, 4, 2, 2, 2).expect("downscaled");
        assert_eq!((w, h), (2, 2));
        // Left destination column averages x=0 (0) and x=1 (200) -> 100.
        assert_eq!(&out[0..4], &[100, 100, 100, 0xFF]);
        assert_eq!(&out[4..8], &[0, 0, 0, 0xFF]);
    }

    #[test]
    fn live_thumbnail_dedup_skips_identical_frames_and_keeps_preview_on_transient_miss() {
        let mut slot = CachedSlot::default();
        let frame_a = ShareThumbnail {
            width: 2,
            height: 2,
            pixels: Arc::new(vec![1; 16]),
        };
        let frame_b = ShareThumbnail {
            width: 2,
            height: 2,
            pixels: Arc::new(vec![2; 16]),
        };
        // Initial frame is delivered.
        assert!(
            should_deliver_update(&mut slot, Some(frame_a.clone()), "1920 × 1080".into()).is_some()
        );
        // Identical frame is skipped so idle screens don't trigger redraws.
        assert!(
            should_deliver_update(&mut slot, Some(frame_a.clone()), "1920 × 1080".into()).is_none()
        );
        // Transient None capture does not clobber an already-loaded preview.
        assert!(should_deliver_update(&mut slot, None, String::new()).is_none());
        assert_eq!(slot.thumb.as_ref(), Some(&frame_a));
        // Updated pixels are delivered immediately.
        let updated = should_deliver_update(&mut slot, Some(frame_b.clone()), "1920 × 1080".into());
        assert_eq!(updated, Some((Some(frame_b), "1920 × 1080".into())));
        // Minimizing a window clears the stale preview and delivers the notice.
        let minimized = should_deliver_update(&mut slot, None, "App · Minimized".into());
        assert_eq!(minimized, Some((None, "App · Minimized".into())));
        assert!(slot.thumb.is_none());
        // Repeated minimized poll stays quiet.
        assert!(should_deliver_update(&mut slot, None, "App · Minimized".into()).is_none());
    }

    #[test]
    fn live_control_wakes_immediately_on_notify_and_stop() {
        let control = Arc::new(LiveControl::new(PickerKind::Screens, Some(0)));
        let notifier = control.clone();
        let started = Instant::now();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            notifier.notify();
        });
        let mut seq = 0;
        assert!(control.wait(Duration::from_secs(5), &mut seq));
        assert!(started.elapsed() < Duration::from_secs(1));
        handle.join().unwrap();

        control.stop();
        assert!(!control.wait(Duration::from_secs(5), &mut seq));
    }

    #[test]
    fn frame_pool_reuses_unshared_buffers_and_never_aliases_held_frames() {
        let mut pool = super::FramePool::default();
        let first = pool.fill(16, |dst| dst.fill(1));
        let first_ptr = first.as_ptr();
        // Consumer drops `first`: next fill reuses the exact allocation.
        drop(first);
        let reused = pool.fill(16, |dst| dst.fill(2));
        assert_eq!(reused.as_ptr(), first_ptr);
        assert!(reused.iter().all(|&b| b == 2));

        // While consumer holds `reused`, subsequent fill gets a distinct buffer.
        let second = pool.fill(16, |dst| dst.fill(3));
        assert_ne!(second.as_ptr(), reused.as_ptr());
        assert!(reused.iter().all(|&b| b == 2));
        assert!(second.iter().all(|&b| b == 3));
    }
}
