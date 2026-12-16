//! A watched screen share in a window of its own, as web's viewer: the
//! sharer's screen scaled to fit, with Full screen and Stop watching on its
//! caption bar. Double-click or F11 toggles full screen; Escape leaves full
//! screen, then stops watching, as closing the window does. `call.rs` opens
//! one per watched share and closes it once watching stops.
use caper_client::voice_media::{JoinControl, ScreenFrame};
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

const TIMER_FRAME: usize = 1;
/// The caption bar under the picture (physical pixels at 100%).
const BAR: i32 = 48;
const CLASS: PCWSTR = w!("CaperScreenShare");

fn colorref(rgb: u32) -> COLORREF {
    COLORREF(((rgb & 0xff) << 16) | (rgb & 0xff00) | ((rgb >> 16) & 0xff))
}

struct View {
    control: JoinControl,
    participant: String,
    name: String,
    is_self: bool,
    frame: Option<ScreenFrame>,
    /// Closed by the person: the call stops watching (or closes self preview).
    closed: bool,
    /// The window's style and placement before full screen.
    restore: Option<(isize, WINDOWPLACEMENT)>,
    /// Minimized: the frame timer is stopped until the window is restored.
    minimized: bool,
    light: bool,
    font: HFONT,
    surface_brush: HBRUSH,
    green_brush: HBRUSH,
    chrome_brush: HBRUSH,
}

impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.font.into());
            let _ = DeleteObject(self.surface_brush.into());
            let _ = DeleteObject(self.green_brush.into());
            let _ = DeleteObject(self.chrome_brush.into());
        }
    }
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

/// One watched share's window (or a pop-out local preview of your own share).
pub struct Viewer {
    hwnd: HWND,
    pub participant: String,
}

impl Viewer {
    pub fn open(owner: HWND, control: JoinControl, participant: &str, name: &str) -> Result<Self> {
        Self::open_inner(owner, control, participant, name, false)
    }

    pub fn open_self(owner: HWND, control: JoinControl, title: &str) -> Result<Self> {
        Self::open_inner(owner, control, "", title, true)
    }

    fn open_inner(
        owner: HWND,
        control: JoinControl,
        participant: &str,
        name: &str,
        is_self: bool,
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
            // Registering again fails harmlessly once the class exists.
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
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS,
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                1280,
                760,
                Some(owner),
                None,
                Some(instance.into()),
                None,
            )?;
            let font = CreateFontW(
                -15,
                0,
                0,
                0,
                FW_SEMIBOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let light = crate::theme::is_light();
            let surface_brush = CreateSolidBrush(colorref(crate::theme::surface_sidebar()));
            let green_brush = CreateSolidBrush(colorref(crate::theme::voice_green()));
            let chrome_brush = CreateSolidBrush(colorref(crate::theme::surface_raised()));
            VIEWS.with(|views| {
                views.borrow_mut().insert(
                    key(hwnd),
                    View {
                        control,
                        participant: participant.to_owned(),
                        name: name.to_owned(),
                        is_self,
                        frame: None,
                        closed: false,
                        restore: None,
                        minimized: false,
                        light,
                        font,
                        surface_brush,
                        green_brush,
                        chrome_brush,
                    },
                )
            });
            SetTimer(Some(hwnd), TIMER_FRAME, 16, None);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            Ok(Self {
                hwnd,
                participant: participant.to_owned(),
            })
        }
    }

    /// The person closed it (or pressed Stop watching).
    pub fn closed(&self) -> bool {
        VIEWS.with(|views| {
            views
                .try_borrow()
                .ok()
                .and_then(|views| views.get(&key(self.hwnd)).map(|view| view.closed))
                .unwrap_or(true)
        })
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_FRAME);
            let _ = DestroyWindow(self.hwnd);
        }
        VIEWS.with(|views| {
            if let Ok(mut views) = views.try_borrow_mut() {
                views.remove(&key(self.hwnd));
            }
        });
    }
}

/// Where Full screen and Stop watching sit on the caption bar.
fn buttons(client: &RECT) -> (RECT, RECT) {
    let y = client.bottom - BAR + 8;
    let stop = RECT {
        left: client.right - 140,
        top: y,
        right: client.right - 12,
        bottom: client.bottom - 8,
    };
    let full = RECT {
        left: stop.left - 120,
        top: y,
        right: stop.left - 8,
        bottom: client.bottom - 8,
    };
    (full, stop)
}

fn inside(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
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
    }
}

fn close(hwnd: HWND) {
    VIEWS.with(|views| {
        if let Some(view) = views.borrow_mut().get_mut(&key(hwnd)) {
            view.closed = true;
        }
    });
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_FRAME);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

unsafe fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);
        let black = HBRUSH(GetStockObject(BLACK_BRUSH).0);
        VIEWS.with(|views| {
            let mut views = views.borrow_mut();
            let Some(view) = views.get_mut(&key(hwnd)) else {
                return;
            };
            let light = crate::theme::is_light();
            if view.light != light {
                let _ = DeleteObject(view.surface_brush.into());
                let _ = DeleteObject(view.green_brush.into());
                let _ = DeleteObject(view.chrome_brush.into());
                view.surface_brush = CreateSolidBrush(colorref(crate::theme::surface_sidebar()));
                view.green_brush = CreateSolidBrush(colorref(crate::theme::voice_green()));
                view.chrome_brush = CreateSolidBrush(colorref(crate::theme::surface_raised()));
                view.light = light;
            }
            let full = view.restore.is_some();
            let area = RECT {
                bottom: if full {
                    client.bottom
                } else {
                    client.bottom - BAR
                },
                ..client
            };
            let (aw, ah) = (area.right - area.left, area.bottom - area.top);
            let picture = view
                .frame
                .as_ref()
                .filter(|_| aw > 0 && ah > 0)
                .map(|frame| {
                    let (fw, fh) = (frame.width as i32, frame.height as i32);
                    let scale = (f64::from(aw) / f64::from(fw)).min(f64::from(ah) / f64::from(fh));
                    let (w, h) = (
                        (f64::from(fw) * scale) as i32,
                        (f64::from(fh) * scale) as i32,
                    );
                    (
                        frame,
                        RECT {
                            left: area.left + (aw - w) / 2,
                            top: area.top + (ah - h) / 2,
                            right: area.left + (aw - w) / 2 + w,
                            bottom: area.top + (ah - h) / 2 + h,
                        },
                    )
                });
            // Letterbox around the picture only, so frames never flicker.
            match &picture {
                Some((_, r)) => {
                    for bar in [
                        RECT {
                            bottom: r.top,
                            ..area
                        },
                        RECT {
                            top: r.bottom,
                            ..area
                        },
                        RECT {
                            top: r.top,
                            bottom: r.bottom,
                            right: r.left,
                            ..area
                        },
                        RECT {
                            top: r.top,
                            bottom: r.bottom,
                            left: r.right,
                            ..area
                        },
                    ] {
                        FillRect(dc, &bar, black);
                    }
                }
                None => {
                    FillRect(dc, &area, black);
                }
            }
            let previous = SelectObject(dc, view.font.into());
            SetBkMode(dc, TRANSPARENT);
            match &picture {
                Some((frame, r)) => {
                    let info = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: frame.width as i32,
                            // Top-down rows.
                            biHeight: -(frame.height as i32),
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB.0,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    SetStretchBltMode(dc, HALFTONE);
                    let _ = SetBrushOrgEx(dc, 0, 0, None);
                    StretchDIBits(
                        dc,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        0,
                        0,
                        frame.width as i32,
                        frame.height as i32,
                        Some(frame.pixels.as_ptr().cast()),
                        &info,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                }
                None => {
                    SetTextColor(dc, colorref(crate::theme::text_muted()));
                    let waiting = if view.is_self {
                        "Starting your screen preview\u{2026}".to_owned()
                    } else {
                        format!("Connecting to {}\u{2019}s screen\u{2026}", view.name)
                    };
                    let mut text = wide(&waiting);
                    let mut r = area;
                    DrawTextW(
                        dc,
                        &mut text,
                        &mut r,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                }
            }
            if !full && ps.rcPaint.bottom > client.bottom - BAR {
                // The caption bar: a live dot, the sharer, then the buttons.
                let bar = RECT {
                    top: client.bottom - BAR,
                    ..client
                };
                FillRect(dc, &bar, view.surface_brush);
                let dot = RECT {
                    left: 16,
                    top: bar.top + BAR / 2 - 4,
                    right: 24,
                    bottom: bar.top + BAR / 2 + 4,
                };
                FillRect(dc, &dot, view.green_brush);
                SetTextColor(dc, colorref(crate::theme::text()));
                let (full_button, stop_button) = buttons(&client);
                let heading = if view.is_self {
                    if view.name.is_empty() {
                        "Your screen (preview)".to_owned()
                    } else {
                        format!("Your screen \u{b7} {}", view.name)
                    }
                } else {
                    view.name.clone()
                };
                let mut name = wide(&heading);
                let mut r = RECT {
                    left: 34,
                    right: full_button.left - 12,
                    ..bar
                };
                DrawTextW(
                    dc,
                    &mut name,
                    &mut r,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                let close_label = if view.is_self {
                    "Close preview"
                } else {
                    "Stop watching"
                };
                for (button, label) in [(full_button, "Full screen"), (stop_button, close_label)] {
                    FillRect(dc, &button, view.chrome_brush);
                    let mut text = wide(label);
                    let mut r = button;
                    DrawTextW(
                        dc,
                        &mut text,
                        &mut r,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                }
            }
            SelectObject(dc, previous);
        });
        let _ = EndPaint(hwnd, &ps);
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TIMER if wp.0 == TIMER_FRAME => {
                if IsIconic(hwnd).as_bool() {
                    return LRESULT(0);
                }
                // Repaint only for a new frame, and only the video area (not the static caption bar).
                let update = VIEWS.with(|views| {
                    let Ok(mut views) = views.try_borrow_mut() else {
                        return None;
                    };
                    let view = views.get_mut(&key(hwnd))?;
                    let frame = if view.is_self {
                        view.control.own_screen_frame()
                    } else {
                        view.control.screen_frame(&view.participant)
                    };
                    let fresh = frame.as_ref().map(|frame| frame.sequence)
                        != view.frame.as_ref().map(|frame| frame.sequence);
                    if fresh {
                        view.frame = frame;
                        Some(view.restore.is_some())
                    } else {
                        None
                    }
                });
                if let Some(full) = update {
                    let mut client = RECT::default();
                    let _ = GetClientRect(hwnd, &mut client);
                    let area = RECT {
                        bottom: if full {
                            client.bottom
                        } else {
                            (client.bottom - BAR).max(client.top)
                        },
                        ..client
                    };
                    let _ = InvalidateRect(Some(hwnd), Some(&area), false);
                }
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                paint(hwnd);
                LRESULT(0)
            }
            WM_SIZE => {
                // A minimized viewer draws nothing, so its 60 Hz frame timer
                // stops until it is restored.
                let minimized = wp.0 as u32 == SIZE_MINIMIZED;
                let restored = VIEWS.with(|views| {
                    // Busy (a resize from inside a borrow): keep it running.
                    let Ok(mut views) = views.try_borrow_mut() else {
                        return !minimized;
                    };
                    views.get_mut(&key(hwnd)).is_some_and(|view| {
                        let was = std::mem::replace(&mut view.minimized, minimized);
                        was && !minimized && !view.closed
                    })
                });
                if minimized {
                    let _ = KillTimer(Some(hwnd), TIMER_FRAME);
                } else if restored {
                    SetTimer(Some(hwnd), TIMER_FRAME, 16, None);
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_LBUTTONUP => {
                let (x, y) = (
                    i32::from((lp.0 & 0xffff) as i16),
                    i32::from(((lp.0 >> 16) & 0xffff) as i16),
                );
                let full = VIEWS.with(|views| {
                    views
                        .borrow()
                        .get(&key(hwnd))
                        .is_some_and(|view| view.restore.is_some())
                });
                let mut client = RECT::default();
                let _ = GetClientRect(hwnd, &mut client);
                let (full_button, stop_button) = buttons(&client);
                if !full && inside(&full_button, x, y) {
                    toggle_full(hwnd);
                } else if !full && inside(&stop_button, x, y) {
                    close(hwnd);
                }
                LRESULT(0)
            }
            WM_LBUTTONDBLCLK => {
                toggle_full(hwnd);
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let key_code = VIRTUAL_KEY(wp.0 as u16);
                if key_code == VK_F11 {
                    toggle_full(hwnd);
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
                        close(hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                close(hwnd);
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
