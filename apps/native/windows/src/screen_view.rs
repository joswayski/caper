//! A watched screen share (or live local preview of your own share) in a
//! dedicated Direct2D / DirectComposition window.
//!
//! Renders the shared video frame at full sharpness (pixel-aligned 1:1 when
//! native or toggled, GPU high-quality cubic when scaled), matches the app's
//! dark/light Win32 title bar, auto-fits its initial window shape to the first
//! frame so narrow windows don't drown in black letterbox bars, and floats an
//! auto-hiding Obsidian glass control dock over the bottom in both windowed and
//! full-screen modes.
use crate::WM_MOUSELEAVE;
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::overlay::Rect;
use crate::theme::{RADIUS, RADIUS_ITEM, RADIUS_POPOVER, voice_green};
use caper_client::voice_media::{JoinControl, ScreenFrame};
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

const TIMER_FRAME: usize = 1;
const TIMER_HUD: usize = 2;
/// Auto-hide delay for the floating control dock once the pointer settles.
const HUD_HIDE_MS: u32 = 2_600;
const CLASS: PCWSTR = w!("CaperScreenShare");

/// Fixed dark stage colors so shared screens stay legible in every theme.
const STAGE_BG: u32 = 0x090A0C;
const DOCK_BG: u32 = 0x121317;
const DOCK_INK: u32 = 0xF4F4F6;
const DOCK_MUTED: u32 = 0x9C9EA8;
const DANGER_BG: u32 = 0xE5534B;
const DANGER_INK: u32 = 0xFF7A85;

const DOCK_H: f32 = 44.0;
const DOCK_BOTTOM: f32 = 16.0;
const BTN_H: f32 = 30.0;
const ICON_BTN_W: f32 = 30.0;
const ZOOM_BTN_W: f32 = 40.0;
const STOP_SHARE_W: f32 = 112.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Control {
    Zoom,
    FullScreen,
    StopSharing,
    Close,
}

#[derive(Clone, Copy)]
struct DockLayout {
    dock: Rect,
    dot: Rect,
    title: Rect,
    res: Option<Rect>,
    divider_x: f32,
    audio_icon: Option<Rect>,
    zoom: Rect,
    full: Rect,
    stop_sharing: Option<Rect>,
    close: Rect,
}

impl DockLayout {
    fn hit(&self, x: f32, y: f32) -> Option<Control> {
        if inside(self.close, x, y) {
            return Some(Control::Close);
        }
        if let Some(stop) = self.stop_sharing
            && inside(stop, x, y)
        {
            return Some(Control::StopSharing);
        }
        if inside(self.full, x, y) {
            return Some(Control::FullScreen);
        }
        if inside(self.zoom, x, y) {
            return Some(Control::Zoom);
        }
        None
    }
}

struct View {
    control: JoinControl,
    participant: String,
    name: String,
    is_self: bool,
    has_audio: bool,
    /// Unuploaded frame waiting to be copied into `bitmap`; dropped immediately
    /// after upload so 8–33 MiB CPU BGRA buffers are never retained idle.
    pending_frame: Option<ScreenFrame>,
    /// Latest received frame dimensions `(width, height)`, retained after upload.
    frame_size: Option<(u32, u32)>,
    /// Latest received frame sequence number.
    last_seq: u64,
    /// Cached GPU bitmap matching the latest frame's dimensions; updated via
    /// `CopyFromMemory` in place to avoid per-frame allocations.
    bitmap: Option<(u32, u32, ID2D1Bitmap1)>,
    bitmap_seq: u64,
    /// Closed by the person (hides preview for self, stops watching for remote).
    closed: bool,
    /// User clicked "Stop sharing" inside their own screen preview.
    stop_sharing: bool,
    /// Window style & placement before entering full screen.
    restore: Option<(isize, WINDOWPLACEMENT)>,
    minimized: bool,
    /// Automatically size the window once when the first frame arrives.
    auto_fitted: bool,
    user_resized: bool,
    /// Native 1:1 physical pixel zoom mode (vs Fit to window).
    native_zoom: bool,
    /// Pan offset in physical pixels when `native_zoom` exceeds the viewport.
    pan: (f32, f32),
    pan_drag: Option<(i32, i32, f32, f32)>,
    /// Floating control dock visibility & pointer tracking.
    hud_visible: bool,
    tracking_mouse: bool,
    last_pointer: Option<(i32, i32)>,
    hover: Option<Control>,
    pressed: Option<Control>,
    scale: f32,
    client_px: (u32, u32),
    dcomp: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual2,
    surface: Option<IDCompositionSurface>,
    surface_size: (u32, u32),
    dwrite: IDWriteFactory5,
    fmt_title: IDWriteTextFormat,
    fmt_meta: IDWriteTextFormat,
    fmt_waiting: IDWriteTextFormat,
}

thread_local! {
    static VIEWS: RefCell<HashMap<isize, View>> = RefCell::default();
}

fn key(hwnd: HWND) -> isize {
    hwnd.0 as isize
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn inside((x, y, w, h): Rect, px: f32, py: f32) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

/// Computes the initial client pixel size to fit `frame` cleanly inside
/// `work` (the monitor's work area) without huge letterbox bars.
fn initial_client_size(
    frame_w: u32,
    frame_h: u32,
    work_w: i32,
    work_h: i32,
    scale: f32,
) -> (i32, i32) {
    let fw = f64::from(frame_w.max(2));
    let fh = f64::from(frame_h.max(2));
    let max_w = (f64::from(work_w.max(640)) * 0.78).max(640.0);
    let max_h = (f64::from(work_h.max(480)) * 0.78).max(480.0);
    // Never upscale above 1:1 on open: crisp native pixels for smaller windows.
    let fit = (max_w / fw).min(max_h / fh).min(1.0);
    let min_w = (540.0 * f64::from(scale)).min(max_w);
    let min_h = (340.0 * f64::from(scale)).min(max_h);
    let w = (fw * fit).round().max(min_w).min(max_w) as i32;
    let h = (fh * fit).round().max(min_h).min(max_h) as i32;
    (w, h)
}

/// Computes the destination physical pixel rectangle `(x, y, w, h)` and whether
/// it is an exact 1:1 pixel match (allowing lossless nearest-neighbor blitting).
fn picture_rect_px(
    cw: f32,
    ch: f32,
    fw: f32,
    fh: f32,
    native_zoom: bool,
    pan: (f32, f32),
) -> (f32, f32, f32, f32, bool) {
    if native_zoom {
        let max_px = ((fw - cw) / 2.0).max(0.0);
        let max_py = ((fh - ch) / 2.0).max(0.0);
        let ox = pan.0.clamp(-max_px, max_px);
        let oy = pan.1.clamp(-max_py, max_py);
        let x = ((cw - fw) / 2.0 + ox).floor();
        let y = ((ch - fh) / 2.0 + oy).floor();
        return (x, y, fw, fh, true);
    }
    let raw = (cw / fw).min(ch / fh);
    // Snap near-1:1 scales to exact 1:1 physical pixels so text avoids
    // fractional-pixel softening.
    let s = if (raw - 1.0).abs() <= 0.025 && fw <= cw && fh <= ch {
        1.0
    } else {
        raw
    };
    let dw = (fw * s).round().max(1.0);
    let dh = (fh * s).round().max(1.0);
    let dx = ((cw - dw) / 2.0).floor();
    let dy = ((ch - dh) / 2.0).floor();
    let exact = (dw - fw).abs() < 0.5 && (dh - fh).abs() < 0.5;
    (dx, dy, dw, dh, exact)
}

fn dock_layout(
    cw: f32,
    ch: f32,
    is_self: bool,
    has_frame: bool,
    title_w: f32,
    res_w: f32,
) -> DockLayout {
    let gap = 6.0;
    let pad_x = 12.0;
    let max_dock_w = (cw - 32.0).clamp(260.0, 660.0);

    // Right-hand controls width.
    let mut right_w = ZOOM_BTN_W + gap + ICON_BTN_W + gap + ICON_BTN_W;
    if is_self {
        right_w += 22.0 + gap + STOP_SHARE_W + gap;
    }
    let show_res = has_frame && res_w > 0.0 && max_dock_w >= right_w + 180.0;
    let left_ideal = 7.0 + 9.0 + title_w.min(260.0) + if show_res { 10.0 + res_w } else { 0.0 };
    let desired_w = pad_x + left_ideal + 12.0 + 1.0 + 10.0 + right_w + pad_x;
    let dock_w = desired_w.clamp(right_w + 110.0, max_dock_w).min(cw - 16.0);
    let dock_x = ((cw - dock_w) / 2.0).round();
    let dock_y = (ch - DOCK_BOTTOM - DOCK_H).max(8.0).round();
    let dock = (dock_x, dock_y, dock_w, DOCK_H);
    let btn_y = dock_y + (DOCK_H - BTN_H) / 2.0;

    // Position controls from right to left.
    let mut rx = dock_x + dock_w - pad_x;
    rx -= ICON_BTN_W;
    let close = (rx, btn_y, ICON_BTN_W, BTN_H);

    let stop_sharing = if is_self {
        rx -= gap + STOP_SHARE_W;
        Some((rx, btn_y, STOP_SHARE_W, BTN_H))
    } else {
        None
    };

    rx -= gap + ICON_BTN_W;
    let full = (rx, btn_y, ICON_BTN_W, BTN_H);

    rx -= gap + ZOOM_BTN_W;
    let zoom = (rx, btn_y, ZOOM_BTN_W, BTN_H);

    let audio_icon = if is_self {
        rx -= gap + 22.0;
        Some((rx, btn_y, 22.0, BTN_H))
    } else {
        None
    };

    let divider_x = (rx - 10.0).round();
    let dot_x = dock_x + pad_x;
    let dot = (dot_x, dock_y + (DOCK_H - 7.0) / 2.0, 7.0, 7.0);

    let title_x = dot_x + 7.0 + 9.0;
    let left_end = (divider_x - 10.0).max(title_x + 20.0);
    let (title_r, res_r) = if show_res && left_end - title_x > res_w + 48.0 {
        let rw = res_w;
        let rx_res = left_end - rw;
        (
            (title_x, dock_y, (rx_res - 10.0 - title_x).max(20.0), DOCK_H),
            Some((rx_res, dock_y, rw, DOCK_H)),
        )
    } else {
        (
            (title_x, dock_y, (left_end - title_x).max(20.0), DOCK_H),
            None,
        )
    };

    DockLayout {
        dock,
        dot,
        title: title_r,
        res: res_r,
        divider_x,
        audio_icon,
        zoom,
        full,
        stop_sharing,
        close,
    }
}

/// One watched share's window (or a pop-out local preview of your own share).
pub struct Viewer {
    hwnd: HWND,
    pub participant: String,
}

impl Viewer {
    pub fn open(
        owner: HWND,
        g: &Gfx,
        control: JoinControl,
        participant: &str,
        name: &str,
    ) -> Result<Self> {
        Self::open_inner(owner, g, control, participant, name, false, false)
    }

    pub fn open_self(
        owner: HWND,
        g: &Gfx,
        control: JoinControl,
        title: &str,
        has_audio: bool,
    ) -> Result<Self> {
        Self::open_inner(owner, g, control, "", title, true, has_audio)
    }

    fn open_inner(
        owner: HWND,
        g: &Gfx,
        control: JoinControl,
        participant: &str,
        name: &str,
        is_self: bool,
        has_audio: bool,
    ) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wndproc),
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hIcon: LoadIconW(Some(instance.into()), PCWSTR(1 as _)).unwrap_or_default(),
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassW(&class);
            let window_title = if is_self {
                if name.is_empty() {
                    "Your screen preview".to_owned()
                } else {
                    format!("Your screen \u{b7} {name}")
                }
            } else {
                format!("{name}\u{2019}s screen")
            };
            let mut title = wide(&window_title);
            title.push(0);

            let owner_dpi = GetDpiForWindow(owner).max(96);
            let scale = owner_dpi as f32 / 96.0;
            let mut work = RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            };
            let mut mon = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut mon)
                .as_bool()
            {
                work = mon.rcWork;
            }
            let init_w =
                ((1040.0 * scale) as i32).min(((work.right - work.left) as f32 * 0.8) as i32);
            let init_h =
                ((660.0 * scale) as i32).min(((work.bottom - work.top) as f32 * 0.8) as i32);
            let x = work.left + (work.right - work.left - init_w) / 2;
            let y = work.top + (work.bottom - work.top - init_h) / 2;

            let hwnd = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP,
                CLASS,
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                x,
                y,
                init_w,
                init_h,
                Some(owner),
                None,
                Some(instance.into()),
                None,
            )?;
            crate::apply_window_theme(hwnd);

            let target = g.dcomp.CreateTargetForHwnd(hwnd, true)?;
            let visual = g.dcomp.CreateVisual()?;
            target.SetRoot(&visual)?;

            let fmt = |size: f32, weight: DWRITE_FONT_WEIGHT| -> Result<IDWriteTextFormat> {
                g.dwrite.CreateTextFormat(
                    w!("Figtree"),
                    &g.fonts,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )
            };
            let fmt_title = fmt(13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            let fmt_meta = fmt(11.5, DWRITE_FONT_WEIGHT_MEDIUM)?;
            let fmt_waiting = fmt(14.0, DWRITE_FONT_WEIGHT_MEDIUM)?;

            let actual_dpi = GetDpiForWindow(hwnd).max(96);
            let actual_scale = actual_dpi as f32 / 96.0;
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            let cw = (client.right - client.left).max(1) as u32;
            let ch = (client.bottom - client.top).max(1) as u32;

            VIEWS.with(|views| {
                views.borrow_mut().insert(
                    key(hwnd),
                    View {
                        control,
                        participant: participant.to_owned(),
                        name: name.to_owned(),
                        is_self,
                        has_audio,
                        pending_frame: None,
                        frame_size: None,
                        last_seq: 0,
                        bitmap: None,
                        bitmap_seq: 0,
                        closed: false,
                        stop_sharing: false,
                        restore: None,
                        minimized: false,
                        auto_fitted: false,
                        user_resized: false,
                        native_zoom: false,
                        pan: (0.0, 0.0),
                        pan_drag: None,
                        hud_visible: true,
                        tracking_mouse: false,
                        last_pointer: None,
                        hover: None,
                        pressed: None,
                        scale: actual_scale,
                        client_px: (cw, ch),
                        dcomp: g.dcomp.clone(),
                        _target: target,
                        visual,
                        surface: None,
                        surface_size: (0, 0),
                        dwrite: g.dwrite.clone(),
                        fmt_title,
                        fmt_meta,
                        fmt_waiting,
                    },
                )
            });

            render(hwnd);
            SetTimer(Some(hwnd), TIMER_FRAME, 16, None);
            SetTimer(Some(hwnd), TIMER_HUD, HUD_HIDE_MS, None);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            Ok(Self {
                hwnd,
                participant: participant.to_owned(),
            })
        }
    }

    /// The person closed the viewer (or pressed Stop watching).
    pub fn closed(&self) -> bool {
        VIEWS.with(|views| {
            views
                .try_borrow()
                .ok()
                .and_then(|views| views.get(&key(self.hwnd)).map(|view| view.closed))
                .unwrap_or(true)
        })
    }

    /// The person clicked "Stop sharing" inside their own screen preview.
    pub fn stop_sharing_requested(&self) -> bool {
        VIEWS.with(|views| {
            views
                .try_borrow()
                .ok()
                .and_then(|views| views.get(&key(self.hwnd)).map(|view| view.stop_sharing))
                .unwrap_or(false)
        })
    }

    /// Syncs the viewer's Win32 title bar with the active app theme.
    pub fn refresh_theme(&self) {
        crate::apply_window_theme(self.hwnd);
        unsafe { render(self.hwnd) };
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_FRAME);
            let _ = KillTimer(Some(self.hwnd), TIMER_HUD);
            let _ = DestroyWindow(self.hwnd);
        }
        VIEWS.with(|views| {
            if let Ok(mut views) = views.try_borrow_mut() {
                views.remove(&key(self.hwnd));
            }
        });
    }
}

fn view_heading(view: &View) -> String {
    if view.is_self {
        if view.name.is_empty() {
            "Your screen".to_owned()
        } else {
            format!("Your screen \u{b7} {}", view.name)
        }
    } else {
        view.name.clone()
    }
}

fn measure_single_line(
    dwrite: &IDWriteFactory5,
    fmt: &IDWriteTextFormat,
    text: &str,
    max_w: f32,
) -> Result<(IDWriteTextLayout, f32, f32)> {
    let wtext = wide(text);
    unsafe {
        let layout = dwrite.CreateTextLayout(&wtext, fmt, max_w.max(1.0), 100.0)?;
        layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let sign = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        let ellipsis = dwrite.CreateEllipsisTrimmingSign(fmt)?;
        layout.SetTrimming(&sign, &ellipsis)?;
        let m = gfx::metrics(&layout);
        Ok((layout, m.widthIncludingTrailingWhitespace, m.height))
    }
}

fn compute_dock(view: &View) -> DockLayout {
    let cw = view.client_px.0 as f32 / view.scale;
    let ch = view.client_px.1 as f32 / view.scale;
    let heading = view_heading(view);
    let title_w = measure_single_line(&view.dwrite, &view.fmt_title, &heading, 360.0)
        .map(|(_, w, _)| w)
        .unwrap_or(140.0);
    let res_text = view.frame_size.map(|(w, h)| format!("{w}\u{d7}{h}"));
    let res_w = res_text
        .as_deref()
        .and_then(|s| measure_single_line(&view.dwrite, &view.fmt_meta, s, 120.0).ok())
        .map(|(_, w, _)| w)
        .unwrap_or(0.0);
    dock_layout(
        cw,
        ch,
        view.is_self,
        view.frame_size.is_some(),
        title_w,
        res_w,
    )
}

unsafe fn auto_fit_window(hwnd: HWND, frame_w: u32, frame_h: u32, scale: f32) {
    unsafe {
        let mut mon = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mon).as_bool() {
            return;
        }
        let work = mon.rcWork;
        let (cw, ch) = initial_client_size(
            frame_w,
            frame_h,
            work.right - work.left,
            work.bottom - work.top,
            scale,
        );
        let style = WINDOW_STYLE(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32);
        let ex_style = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
        let dpi = GetDpiForWindow(hwnd).max(96);
        let mut wr = RECT {
            left: 0,
            top: 0,
            right: cw,
            bottom: ch,
        };
        let _ = AdjustWindowRectExForDpi(&mut wr, style, false, ex_style, dpi);
        let ww = (wr.right - wr.left).min(work.right - work.left);
        let wh = (wr.bottom - wr.top).min(work.bottom - work.top);
        let x = work.left + (work.right - work.left - ww) / 2;
        let y = work.top + (work.bottom - work.top - wh) / 2;
        let _ = SetWindowPos(hwnd, None, x, y, ww, wh, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// Enters or leaves full screen on the window's monitor.
unsafe fn toggle_full(hwnd: HWND) {
    let restore = VIEWS.with(|views| {
        views
            .borrow_mut()
            .get_mut(&key(hwnd))
            .map(|view| view.restore.take())
    });
    let Some(restore) = restore else {
        return;
    };
    unsafe {
        if let Some((style, placement)) = restore {
            SetWindowLongPtrW(hwnd, GWL_STYLE, style);
            let _ = SetWindowPlacement(hwnd, &placement);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
            );
            reveal_hud(hwnd);
            return;
        }
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(hwnd, &mut placement).is_err()
            || !GetMonitorInfoW(
                MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            )
            .as_bool()
        {
            return;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        VIEWS.with(|views| {
            if let Some(view) = views.borrow_mut().get_mut(&key(hwnd)) {
                view.restore = Some((style, placement));
                view.auto_fitted = true;
            }
        });
        SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW.0 as isize));
        let r = monitor.rcMonitor;
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOP),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
        );
        reveal_hud(hwnd);
    }
}

fn close(hwnd: HWND, stop_sharing: bool) {
    VIEWS.with(|views| {
        if let Some(view) = views.borrow_mut().get_mut(&key(hwnd)) {
            view.closed = true;
            if stop_sharing {
                view.stop_sharing = true;
            }
        }
    });
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_FRAME);
        let _ = KillTimer(Some(hwnd), TIMER_HUD);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

unsafe fn reveal_hud(hwnd: HWND) {
    let changed = VIEWS.with(|views| {
        let Ok(mut views) = views.try_borrow_mut() else {
            return false;
        };
        views.get_mut(&key(hwnd)).is_some_and(|view| {
            let was = view.hud_visible;
            view.hud_visible = true;
            !was
        })
    });
    unsafe {
        SetTimer(Some(hwnd), TIMER_HUD, HUD_HIDE_MS, None);
        if changed {
            render(hwnd);
        }
    }
}

unsafe fn render(hwnd: HWND) {
    let mut should_fit = None;
    VIEWS.with(|views| {
        let Ok(mut views) = views.try_borrow_mut() else {
            return;
        };
        let Some(view) = views.get_mut(&key(hwnd)) else {
            return;
        };
        if view.closed || view.minimized {
            return;
        }
        let (w_px, h_px) = view.client_px;
        if w_px == 0 || h_px == 0 {
            return;
        }

        // Auto-fit once on the first frame if the user hasn't resized manually.
        if !view.auto_fitted
            && !view.user_resized
            && view.restore.is_none()
            && let Some((fw, fh)) = view.frame_size
        {
            view.auto_fitted = true;
            should_fit = Some((fw, fh, view.scale));
        }

        // Ensure DirectComposition surface matches client physical size.
        if (view.surface.is_none() || view.surface_size != (w_px, h_px))
            && let Ok(surface) = unsafe {
                view.dcomp.CreateSurface(
                    w_px,
                    h_px,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_ALPHA_MODE_PREMULTIPLIED,
                )
            }
            && unsafe { view.visual.SetContent(&surface) }.is_ok()
        {
            view.surface = Some(surface);
            view.surface_size = (w_px, h_px);
        }
        let Some(surface) = view.surface.clone() else {
            return;
        };

        let scale = view.scale.max(0.5);
        let cw = w_px as f32 / scale;
        let ch = h_px as f32 / scale;
        let full = view.restore.is_some();
        let show_dock = view.hud_visible || view.frame_size.is_none() || view.hover.is_some();
        let dock_state = show_dock.then(|| {
            let heading = view_heading(view);
            let d = compute_dock(view);
            let res_text = view.frame_size.map(|(w, h)| format!("{w}\u{d7}{h}"));
            (heading, d, res_text)
        });

        let draw_result = gfx::draw(&surface, scale, |dc| {
            unsafe {
                dc.Clear(Some(&gfx::color(STAGE_BG, 1.0)));
            }

            // Upload/update video frame bitmap if a newer sequence arrived, then
            // drop the CPU buffer immediately so it isn't pinned between frames.
            if let Some(frame) = view.pending_frame.take()
                && frame.width > 0
                && frame.height > 0
                && frame.pixels.len() >= frame.width as usize * frame.height as usize * 4
                && view.bitmap_seq != frame.sequence
            {
                let reused = if let Some((bw, bh, bmp)) = view.bitmap.as_mut()
                    && *bw == frame.width
                    && *bh == frame.height
                {
                    unsafe {
                        bmp.CopyFromMemory(None, frame.pixels.as_ptr().cast(), frame.width * 4)
                            .is_ok()
                    }
                } else {
                    false
                };
                if !reused {
                    view.bitmap = gfx::bitmap_on(dc, frame.width, frame.height, &frame.pixels)
                        .ok()
                        .map(|bmp| (frame.width, frame.height, bmp));
                }
                view.bitmap_seq = frame.sequence;
            }

            if let Some((bw, bh, bmp)) = &view.bitmap {
                let (dx_px, dy_px, dw_px, dh_px, exact) = picture_rect_px(
                    w_px as f32,
                    h_px as f32,
                    *bw as f32,
                    *bh as f32,
                    view.native_zoom,
                    view.pan,
                );
                let dst = rect(
                    dx_px / scale,
                    dy_px / scale,
                    (dx_px + dw_px) / scale,
                    (dy_px + dh_px) / scale,
                );
                let interp = if exact {
                    D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR
                } else {
                    D2D1_INTERPOLATION_MODE_LINEAR
                };
                unsafe {
                    dc.DrawBitmap(bmp, Some(&dst), 1.0, interp, None, None);
                }
            } else {
                // Waiting state: subtle screen icon + calm centered label.
                let cx = cw / 2.0;
                let cy = ch / 2.0 - 14.0;
                let badge = rect(cx - 22.0, cy - 36.0, cx + 22.0, cy + 8.0);
                let badge_fill =
                    unsafe { dc.CreateSolidColorBrush(&gfx::color(voice_green(), 0.14), None)? };
                fill_round(dc, badge, RADIUS_POPOVER, &badge_fill);
                icons::draw(
                    dc,
                    Icon::ScreenShare,
                    rect(cx - 11.0, cy - 25.0, cx + 11.0, cy - 3.0),
                    voice_green(),
                    1.0,
                );
                let waiting = if view.is_self {
                    "Starting your screen preview\u{2026}".to_owned()
                } else {
                    format!("Connecting to {}\u{2019}s screen\u{2026}", view.name)
                };
                let (layout, tw, _th) =
                    measure_single_line(&view.dwrite, &view.fmt_waiting, &waiting, cw - 48.0)?;
                let muted =
                    unsafe { dc.CreateSolidColorBrush(&gfx::color(DOCK_MUTED, 1.0), None)? };
                crate::text::draw(dc, &layout, (cw - tw) / 2.0, cy + 18.0, &muted);
            }

            // Floating Obsidian glass control dock.
            if let Some((heading, d, res_text)) = dock_state.as_ref() {
                let (dx, dy, dw, dh) = d.dock;
                let dock_r = rect(dx, dy, dx + dw, dy + dh);
                let shadow =
                    unsafe { dc.CreateSolidColorBrush(&gfx::color(0x000000, 0.36), None)? };
                fill_round(
                    dc,
                    rect(dx, dy + 3.0, dx + dw, dy + dh + 3.0),
                    RADIUS_POPOVER,
                    &shadow,
                );
                let bg = unsafe { dc.CreateSolidColorBrush(&gfx::color(DOCK_BG, 0.90), None)? };
                fill_round(dc, dock_r, RADIUS_POPOVER, &bg);
                let border =
                    unsafe { dc.CreateSolidColorBrush(&gfx::color(0xFFFFFF, 0.12), None)? };
                stroke_round(dc, dock_r, RADIUS_POPOVER, &border);

                // Live emerald circle.
                let green =
                    unsafe { dc.CreateSolidColorBrush(&gfx::color(voice_green(), 1.0), None)? };
                fill_round(
                    dc,
                    rect(d.dot.0, d.dot.1, d.dot.0 + d.dot.2, d.dot.1 + d.dot.3),
                    3.5,
                    &green,
                );

                let ink = unsafe { dc.CreateSolidColorBrush(&gfx::color(DOCK_INK, 1.0), None)? };
                let muted =
                    unsafe { dc.CreateSolidColorBrush(&gfx::color(DOCK_MUTED, 1.0), None)? };

                // Title.
                let (t_layout, _, th) =
                    measure_single_line(&view.dwrite, &view.fmt_title, &heading, d.title.2)?;
                crate::text::draw(
                    dc,
                    &t_layout,
                    d.title.0,
                    d.title.1 + (d.title.3 - th) / 2.0,
                    &ink,
                );

                // Optional resolution readout.
                if let (Some(rr), Some(res)) = (d.res, res_text.as_deref()) {
                    let (r_layout, _, rh) =
                        measure_single_line(&view.dwrite, &view.fmt_meta, res, rr.2)?;
                    crate::text::draw(dc, &r_layout, rr.0, rr.1 + (rr.3 - rh) / 2.0, &muted);
                }

                // Hairline vertical divider.
                let div = unsafe { dc.CreateSolidColorBrush(&gfx::color(0xFFFFFF, 0.10), None)? };
                unsafe {
                    dc.FillRectangle(
                        &rect(d.divider_x, dy + 12.0, d.divider_x + 1.0, dy + dh - 12.0),
                        &div,
                    );
                }

                // Own share audio status icon.
                if let Some((ax, ay, aw, ah)) = d.audio_icon {
                    icons::draw(
                        dc,
                        if view.has_audio {
                            Icon::Volume
                        } else {
                            Icon::VolumeX
                        },
                        rect(
                            ax + (aw - 15.0) / 2.0,
                            ay + (ah - 15.0) / 2.0,
                            ax + (aw + 15.0) / 2.0,
                            ay + (ah + 15.0) / 2.0,
                        ),
                        if view.has_audio {
                            voice_green()
                        } else {
                            DOCK_MUTED
                        },
                        if view.has_audio { 0.95 } else { 0.72 },
                    );
                }

                // 1:1 / Fit zoom toggle pill.
                {
                    let (bx, by, bw, bh) = d.zoom;
                    let br = rect(bx, by, bx + bw, by + bh);
                    let hov = view.hover == Some(Control::Zoom);
                    let active = view.native_zoom;
                    let (fill_c, fill_a) = if active {
                        (voice_green(), if hov { 0.24 } else { 0.16 })
                    } else if hov {
                        (0xFFFFFF, 0.12)
                    } else {
                        (0xFFFFFF, 0.05)
                    };
                    let fill =
                        unsafe { dc.CreateSolidColorBrush(&gfx::color(fill_c, fill_a), None)? };
                    fill_round(dc, br, RADIUS_ITEM, &fill);
                    if active {
                        let edge = unsafe {
                            dc.CreateSolidColorBrush(&gfx::color(voice_green(), 0.40), None)?
                        };
                        stroke_round(dc, br, RADIUS_ITEM, &edge);
                    }
                    let label = if active { "1:1" } else { "Fit" };
                    let (z_layout, zw, zh) =
                        measure_single_line(&view.dwrite, &view.fmt_meta, label, bw)?;
                    let fg = if active {
                        unsafe { dc.CreateSolidColorBrush(&gfx::color(voice_green(), 1.0), None)? }
                    } else {
                        ink.clone()
                    };
                    crate::text::draw(
                        dc,
                        &z_layout,
                        bx + (bw - zw) / 2.0,
                        by + (bh - zh) / 2.0,
                        &fg,
                    );
                }

                // Full screen / Exit full screen button.
                {
                    let (bx, by, bw, bh) = d.full;
                    let br = rect(bx, by, bx + bw, by + bh);
                    if view.hover == Some(Control::FullScreen) {
                        let fill =
                            unsafe { dc.CreateSolidColorBrush(&gfx::color(0xFFFFFF, 0.12), None)? };
                        fill_round(dc, br, RADIUS_ITEM, &fill);
                    }
                    icons::draw(
                        dc,
                        if full { Icon::Minimize } else { Icon::Maximize },
                        rect(
                            bx + (bw - 15.0) / 2.0,
                            by + (bh - 15.0) / 2.0,
                            bx + (bw + 15.0) / 2.0,
                            by + (bh + 15.0) / 2.0,
                        ),
                        DOCK_INK,
                        if view.hover == Some(Control::FullScreen) {
                            1.0
                        } else {
                            0.86
                        },
                    );
                }

                // Own share: Stop sharing pill.
                if let Some((bx, by, bw, bh)) = d.stop_sharing {
                    let br = rect(bx, by, bx + bw, by + bh);
                    let hov = view.hover == Some(Control::StopSharing);
                    let fill = unsafe {
                        dc.CreateSolidColorBrush(
                            &gfx::color(DANGER_BG, if hov { 0.28 } else { 0.16 }),
                            None,
                        )?
                    };
                    fill_round(dc, br, RADIUS, &fill);
                    let edge = unsafe {
                        dc.CreateSolidColorBrush(
                            &gfx::color(DANGER_BG, if hov { 0.55 } else { 0.34 }),
                            None,
                        )?
                    };
                    stroke_round(dc, br, RADIUS, &edge);
                    icons::draw(
                        dc,
                        Icon::ScreenShareOff,
                        rect(
                            bx + 10.0,
                            by + (bh - 14.0) / 2.0,
                            bx + 24.0,
                            by + (bh + 14.0) / 2.0,
                        ),
                        DANGER_INK,
                        1.0,
                    );
                    let (s_layout, _, sh) = measure_single_line(
                        &view.dwrite,
                        &view.fmt_meta,
                        "Stop sharing",
                        bw - 32.0,
                    )?;
                    let fg =
                        unsafe { dc.CreateSolidColorBrush(&gfx::color(DANGER_INK, 1.0), None)? };
                    crate::text::draw(dc, &s_layout, bx + 29.0, by + (bh - sh) / 2.0, &fg);
                }

                // Close preview (self) / Stop watching (remote) button.
                {
                    let (bx, by, bw, bh) = d.close;
                    let br = rect(bx, by, bx + bw, by + bh);
                    let hov = view.hover == Some(Control::Close);
                    if hov {
                        let fill = unsafe {
                            dc.CreateSolidColorBrush(
                                &gfx::color(
                                    if view.is_self { 0xFFFFFF } else { DANGER_BG },
                                    if view.is_self { 0.12 } else { 0.24 },
                                ),
                                None,
                            )?
                        };
                        fill_round(dc, br, RADIUS_ITEM, &fill);
                    }
                    icons::draw(
                        dc,
                        Icon::Close,
                        rect(
                            bx + (bw - 15.0) / 2.0,
                            by + (bh - 15.0) / 2.0,
                            bx + (bw + 15.0) / 2.0,
                            by + (bh + 15.0) / 2.0,
                        ),
                        if hov && !view.is_self {
                            DANGER_INK
                        } else {
                            DOCK_INK
                        },
                        if hov { 1.0 } else { 0.84 },
                    );
                }
            }

            Ok(())
        });

        if draw_result.is_ok() {
            let _ = unsafe { view.dcomp.Commit() };
        }
    });

    if let Some((fw, fh, scale)) = should_fit {
        unsafe { auto_fit_window(hwnd, fw, fh, scale) };
    }
}

fn pointer_dips(hwnd: HWND, lp: LPARAM) -> (f32, f32, i32, i32) {
    let px = i32::from((lp.0 & 0xffff) as i16);
    let py = i32::from(((lp.0 >> 16) & 0xffff) as i16);
    let scale = VIEWS.with(|views| {
        views
            .try_borrow()
            .ok()
            .and_then(|v| v.get(&key(hwnd)).map(|view| view.scale))
            .unwrap_or(1.0)
    });
    (px as f32 / scale, py as f32 / scale, px, py)
}

fn hit_control(hwnd: HWND, x: f32, y: f32) -> Option<Control> {
    VIEWS.with(|views| {
        let views = views.try_borrow().ok()?;
        let view = views.get(&key(hwnd))?;
        if !(view.hud_visible || view.frame_size.is_none() || view.hover.is_some()) {
            return None;
        }
        compute_dock(view).hit(x, y)
    })
}

fn activate_control(hwnd: HWND, ctrl: Control) {
    match ctrl {
        Control::Zoom => {
            VIEWS.with(|views| {
                if let Some(view) = views.borrow_mut().get_mut(&key(hwnd)) {
                    view.native_zoom = !view.native_zoom;
                    view.pan = (0.0, 0.0);
                }
            });
            unsafe {
                reveal_hud(hwnd);
                render(hwnd);
            }
        }
        Control::FullScreen => unsafe { toggle_full(hwnd) },
        Control::StopSharing => close(hwnd, true),
        Control::Close => close(hwnd, false),
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TIMER if wp.0 == TIMER_FRAME => {
                if IsIconic(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() {
                    return LRESULT(0);
                }
                let updated = VIEWS.with(|views| {
                    let Ok(mut views) = views.try_borrow_mut() else {
                        return false;
                    };
                    let Some(view) = views.get_mut(&key(hwnd)) else {
                        return false;
                    };
                    let frame = if view.is_self {
                        view.control.own_screen_frame()
                    } else {
                        view.control.screen_frame(&view.participant)
                    };
                    match frame {
                        Some(f) if f.sequence != view.last_seq => {
                            view.last_seq = f.sequence;
                            view.frame_size = Some((f.width, f.height));
                            view.pending_frame = Some(f);
                            true
                        }
                        None if view.frame_size.is_some() => {
                            view.last_seq = 0;
                            view.frame_size = None;
                            view.pending_frame = None;
                            view.bitmap = None;
                            view.bitmap_seq = 0;
                            true
                        }
                        _ => false,
                    }
                });
                if updated {
                    render(hwnd);
                }
                LRESULT(0)
            }
            WM_TIMER if wp.0 == TIMER_HUD => {
                let _ = KillTimer(Some(hwnd), TIMER_HUD);
                let hid = VIEWS.with(|views| {
                    let Ok(mut views) = views.try_borrow_mut() else {
                        return false;
                    };
                    views.get_mut(&key(hwnd)).is_some_and(|view| {
                        // Keep dock visible while hovering a button or still connecting.
                        if view.hover.is_some()
                            || view.frame_size.is_none()
                            || view.pressed.is_some()
                        {
                            return false;
                        }
                        if view.hud_visible {
                            view.hud_visible = false;
                            true
                        } else {
                            false
                        }
                    })
                });
                if hid {
                    render(hwnd);
                }
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                render(hwnd);
                LRESULT(0)
            }
            WM_ENTERSIZEMOVE => {
                VIEWS.with(|views| {
                    if let Ok(mut views) = views.try_borrow_mut()
                        && let Some(view) = views.get_mut(&key(hwnd))
                    {
                        view.user_resized = true;
                        view.auto_fitted = true;
                    }
                });
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_SIZE => {
                let minimized = wp.0 as u32 == SIZE_MINIMIZED;
                let w_px = (lp.0 & 0xffff) as u32;
                let h_px = ((lp.0 >> 16) & 0xffff) as u32;
                let restored = VIEWS.with(|views| {
                    let Ok(mut views) = views.try_borrow_mut() else {
                        return !minimized;
                    };
                    views.get_mut(&key(hwnd)).is_some_and(|view| {
                        if wp.0 as u32 == SIZE_MAXIMIZED {
                            view.auto_fitted = true;
                        }
                        if minimized {
                            // Release VRAM + buffered frame while minimized; restore re-creates
                            // the surface and re-uploads the latest frame.
                            view.pending_frame = None;
                            view.last_seq = 0;
                            view.bitmap = None;
                            view.bitmap_seq = 0;
                            view.surface = None;
                            view.surface_size = (0, 0);
                            let _ = view.visual.SetContent(None);
                            let _ = view.dcomp.Commit();
                        } else if w_px > 0 && h_px > 0 {
                            view.client_px = (w_px, h_px);
                        }
                        let was = std::mem::replace(&mut view.minimized, minimized);
                        let restored = was && !minimized && !view.closed;
                        if restored {
                            let frame = if view.is_self {
                                view.control.own_screen_frame()
                            } else {
                                view.control.screen_frame(&view.participant)
                            };
                            if let Some(f) = frame {
                                view.last_seq = f.sequence;
                                view.frame_size = Some((f.width, f.height));
                                view.pending_frame = Some(f);
                            }
                        }
                        restored
                    })
                });
                if minimized {
                    let _ = KillTimer(Some(hwnd), TIMER_FRAME);
                } else {
                    if restored {
                        SetTimer(Some(hwnd), TIMER_FRAME, 16, None);
                    }
                    render(hwnd);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_DPICHANGED => {
                let new_dpi = (wp.0 & 0xffff) as u32;
                let suggested = *(lp.0 as *const RECT);
                VIEWS.with(|views| {
                    if let Ok(mut views) = views.try_borrow_mut()
                        && let Some(view) = views.get_mut(&key(hwnd))
                    {
                        view.scale = new_dpi.max(96) as f32 / 96.0;
                    }
                });
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                render(hwnd);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y, px, py) = pointer_dips(hwnd, lp);
                let mut needs_render = false;
                let mut track = false;
                let mut moved = false;
                VIEWS.with(|views| {
                    let Ok(mut views) = views.try_borrow_mut() else {
                        return;
                    };
                    let Some(view) = views.get_mut(&key(hwnd)) else {
                        return;
                    };
                    if !view.tracking_mouse {
                        view.tracking_mouse = true;
                        track = true;
                    }
                    if view.last_pointer != Some((px, py)) {
                        view.last_pointer = Some((px, py));
                        moved = true;
                    }
                    if let Some((sx, sy, ox, oy)) = view.pan_drag {
                        view.pan = (ox + (px - sx) as f32, oy + (py - sy) as f32);
                        needs_render = true;
                        return;
                    }
                    let next_hover =
                        if view.hud_visible || view.frame_size.is_none() || view.hover.is_some() {
                            compute_dock(view).hit(x, y)
                        } else {
                            None
                        };
                    if next_hover != view.hover {
                        view.hover = next_hover;
                        needs_render = true;
                    }
                });
                if track {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                }
                if moved {
                    reveal_hud(hwnd);
                }
                if needs_render {
                    render(hwnd);
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                let changed = VIEWS.with(|views| {
                    let Ok(mut views) = views.try_borrow_mut() else {
                        return false;
                    };
                    views.get_mut(&key(hwnd)).is_some_and(|view| {
                        view.tracking_mouse = false;
                        view.last_pointer = None;
                        view.hover.take().is_some()
                    })
                });
                if changed {
                    render(hwnd);
                }
                LRESULT(0)
            }
            WM_SETCURSOR if (lp.0 & 0xffff) as u32 == HTCLIENT => {
                let hand = VIEWS.with(|views| {
                    views
                        .try_borrow()
                        .ok()
                        .and_then(|v| v.get(&key(hwnd)).map(|view| view.hover.is_some()))
                        .unwrap_or(false)
                });
                if let Ok(cursor) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                    SetCursor(Some(cursor));
                }
                LRESULT(1)
            }
            WM_LBUTTONDOWN => {
                let (x, y, px, py) = pointer_dips(hwnd, lp);
                let hit = hit_control(hwnd, x, y);
                let start_pan = VIEWS.with(|views| {
                    let Ok(mut views) = views.try_borrow_mut() else {
                        return false;
                    };
                    let Some(view) = views.get_mut(&key(hwnd)) else {
                        return false;
                    };
                    view.pressed = hit;
                    if hit.is_none() && view.native_zoom {
                        view.pan_drag = Some((px, py, view.pan.0, view.pan.1));
                        true
                    } else {
                        false
                    }
                });
                if hit.is_some() || start_pan {
                    SetCapture(hwnd);
                }
                reveal_hud(hwnd);
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y, _, _) = pointer_dips(hwnd, lp);
                let _ = ReleaseCapture();
                let activated = VIEWS.with(|views| {
                    let Ok(mut views) = views.try_borrow_mut() else {
                        return None;
                    };
                    let view = views.get_mut(&key(hwnd))?;
                    view.pan_drag = None;
                    let pressed = view.pressed.take()?;
                    let hit = compute_dock(view).hit(x, y);
                    (hit == Some(pressed)).then_some(pressed)
                });
                if let Some(ctrl) = activated {
                    activate_control(hwnd, ctrl);
                }
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                VIEWS.with(|views| {
                    if let Ok(mut views) = views.try_borrow_mut()
                        && let Some(view) = views.get_mut(&key(hwnd))
                    {
                        view.pan_drag = None;
                        view.pressed = None;
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONDBLCLK => {
                let (x, y, _, _) = pointer_dips(hwnd, lp);
                if hit_control(hwnd, x, y).is_none() {
                    toggle_full(hwnd);
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let key_code = VIRTUAL_KEY(wp.0 as u16);
                if key_code == VK_F11 || key_code == VK_F {
                    toggle_full(hwnd);
                } else if key_code == VK_1 {
                    activate_control(hwnd, Control::Zoom);
                } else if key_code == VK_ESCAPE {
                    let full = VIEWS.with(|views| {
                        views
                            .borrow()
                            .get(&key(hwnd))
                            .is_some_and(|view| view.restore.is_some())
                    });
                    if full {
                        toggle_full(hwnd);
                    } else {
                        close(hwnd, false);
                    }
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                close(hwnd, false);
                LRESULT(0)
            }
            WM_NCDESTROY => {
                VIEWS.with(|views| {
                    if let Ok(mut views) = views.try_borrow_mut() {
                        views.remove(&key(hwnd));
                    }
                });
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{initial_client_size, picture_rect_px};

    #[test]
    fn initial_size_keeps_smaller_windows_at_native_pixels() {
        let (w, h) = initial_client_size(760, 820, 2560, 1440, 1.0);
        assert_eq!((w, h), (760, 820));
    }

    #[test]
    fn initial_size_scales_large_monitors_within_work_area() {
        let (w, h) = initial_client_size(2560, 1440, 1920, 1040, 1.0);
        assert!(w <= (1920.0 * 0.78) as i32 + 1);
        assert!(h <= (1040.0 * 0.78) as i32 + 1);
        // Preserves 16:9 aspect ratio within rounding.
        let ratio = f64::from(w) / f64::from(h);
        assert!((ratio - 16.0 / 9.0).abs() < 0.02);
    }

    #[test]
    fn fit_snaps_near_native_to_exact_pixels() {
        let (_, _, dw, dh, exact) = picture_rect_px(808.0, 608.0, 800.0, 600.0, false, (0.0, 0.0));
        assert!(exact);
        assert_eq!((dw, dh), (800.0, 600.0));
    }

    #[test]
    fn native_zoom_preserves_exact_frame_pixels_and_clamps_pan() {
        let (x, y, dw, dh, exact) =
            picture_rect_px(800.0, 600.0, 1920.0, 1080.0, true, (9999.0, -9999.0));
        assert!(exact);
        assert_eq!((dw, dh), (1920.0, 1080.0));
        assert_eq!(x, 0.0);
        assert_eq!(y, 600.0 - 1080.0);
    }
}
