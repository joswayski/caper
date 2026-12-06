//! Tooltips, as Discord's: rest the pointer on an icon-only control (a
//! space's rail tile, a toolbar, header, composer or call button, the
//! account bar's audio controls, a viewer or editor tool) for 300 ms and its
//! name appears above it on a raised bubble whose caret points at the
//! control's centre, or below it near the window's top. Moving on to
//! another control while one shows (or just after) names it at once. A
//! click, a key, the wheel or leaving the window hides it instantly. The
//! names are the controls' UI Automation names (`uia::tip_at`).
use crate::gfx::rect;
use crate::overlay::{Rect, height, layout};
use crate::{App, EV_SCREEN};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;
use windows_numerics::Vector2;

pub const TIMER_TIP: usize = 41;
/// Discord's tooltip delay.
const DELAY_MS: u32 = 300;
/// How long after a tip hides that the next control's shows at once.
const HANDOFF: Duration = Duration::from_millis(400);
const MAX_W: f32 = 280.0;
const PAD_X: f32 = 10.0;
const PAD_Y: f32 = 6.0;
/// From the control to the bubble's edge.
const GAP: f32 = 8.0;
/// The caret: 10 wide, 5 tall.
const CARET_W: f32 = 10.0;
const CARET_H: f32 = 5.0;
/// Room around the bubble on its panel for its shadow (0 8 16, 24%).
const MARGIN: f32 = 16.0;
const SHADOW_Y: f32 = 8.0;
const SHADOW_LAYERS: u8 = 8;

#[derive(Default)]
pub struct State {
    /// The shown tip: its text and the control it names.
    shown: Option<(String, Rect)>,
    /// Where the pointer last moved, so a repeated WM_MOUSEMOVE that did
    /// not move it keeps the timer.
    last: Option<(f32, f32)>,
    /// When the pointer last moved off a shown tip's control.
    left: Option<Instant>,
}

impl App {
    /// Follows the pointer and the keys, after the window handled them.
    pub fn tip_input(&mut self, msg: u32, x: f32, y: f32) {
        match msg {
            WM_MOUSEMOVE => {
                if self.tip.last == Some((x, y)) {
                    return;
                }
                self.tip.last = Some((x, y));
                if let Some((_, (l, t, w, h))) = &self.tip.shown
                    && x >= *l
                    && x < l + w
                    && y >= *t
                    && y < t + h
                {
                    return;
                }
                if self.tip.shown.is_some() {
                    self.tip.left = Some(Instant::now());
                }
                // Handing off: the next control is named without the delay.
                if self.tip.left.is_some_and(|at| at.elapsed() < HANDOFF)
                    && let Some(next) = self.tip_here(x, y)
                {
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_TIP);
                    }
                    self.tip.shown = Some(next);
                    self.tip_changed();
                    return;
                }
                self.hide_tip();
                unsafe {
                    SetTimer(Some(self.hwnd), TIMER_TIP, DELAY_MS, None);
                }
            }
            crate::WM_MOUSELEAVE
            | WM_LBUTTONDOWN
            | WM_LBUTTONDBLCLK
            | WM_RBUTTONDOWN
            | WM_MBUTTONDOWN
            | WM_MOUSEWHEEL
            | WM_MOUSEHWHEEL
            | WM_KEYDOWN
            | WM_SYSKEYDOWN
            | WM_KILLFOCUS => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_TIP);
                }
                self.tip.left = None;
                self.hide_tip();
            }
            _ => {}
        }
    }

    fn hide_tip(&mut self) {
        if self.tip.shown.take().is_some() {
            self.tip_changed();
        }
    }

    fn tip_changed(&mut self) {
        self.dirty.tip = true;
        self.events |= EV_SCREEN;
        self.need = true;
    }

    /// The pointer rested: the control under it, if it has a tip.
    pub fn tip_tick(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_TIP);
        }
        let mut p = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut p);
            let _ = ScreenToClient(self.hwnd, &mut p);
        }
        let (x, y) = (p.x as f32 / self.scale, p.y as f32 / self.scale);
        self.tip.shown = self.tip_here(x, y);
        if self.tip.shown.is_some() {
            self.tip_changed();
        }
    }

    /// The tip of the control at (x, y), while the window is in front.
    fn tip_here(&self, x: f32, y: f32) -> Option<(String, Rect)> {
        // On the sign-in screen only the wordmark's Caper Clicker has a tip.
        let inside = x >= 0.0 && y >= 0.0 && x < self.w && y < self.h;
        if !inside || unsafe { GetForegroundWindow() } != self.hwnd {
            return None;
        }
        crate::uia::tip_at(self, x, y)
    }

    /// The message time under (x, y), in the channel or its thread: its
    /// full date ("Monday, November 30, 2026 at 12:04 AM") and the time's
    /// rectangle, as web's tooltip.
    pub fn time_tip(&self, x: f32, y: f32) -> Option<(String, Rect)> {
        let (c, rows, i, left, top) = if self.in_history(x, y) {
            let ay = self.scroll_top + (y - self.history_y()) as f64;
            let i = self.rows.row_at(ay)?;
            let top = self.history_y() + (self.rows.top[i] - self.scroll_top) as f32;
            (&self.c, &self.rows, i, self.list_x(), top)
        } else {
            let Some(crate::thread::Part::Row(i)) = self.thread_hit(x, y) else {
                return None;
            };
            let t = self.thread.as_ref()?;
            let top = t.row_y(i)? + crate::theme::HEADER_H - t.scroll;
            (&t.c, &t.rows, i, self.thread_x(), top)
        };
        let m = c.messages.get(i)?;
        let (l, t, w, h) = rows.time_rect(i, m.grouped)?;
        let (l, t) = (left + l, top + t);
        let inside = x >= l && x < l + w && y >= t && y < t + h;
        (inside && !m.full_time.is_empty()).then(|| (m.full_time.clone(), (l, t, w, h)))
    }

    /// Redraws the tip's surface when it changed: above the control, or
    /// below it near the window's top, kept inside the window with its
    /// caret on the control's centre.
    pub fn draw_tip(&mut self) -> Result<()> {
        if !std::mem::take(&mut self.dirty.tip) {
            return Ok(());
        }
        let Some((text, (cl, ct, cw, ch))) = &self.tip.shown else {
            return self.tip_p.offset(-100_000.0, 0.0);
        };
        let g = &self.g;
        let l = layout(g, text, &g.formats.tip, MAX_W - 2.0 * PAD_X)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { l.GetMetrics(&mut m)? };
        let (w, h) = (m.width.ceil() + 2.0 * PAD_X, height(&l) + 2.0 * PAD_Y);
        let anchor = cl + cw / 2.0;
        let x = (anchor - w / 2.0).clamp(4.0, (self.w - w - 4.0).max(4.0));
        let above = ct - GAP - h;
        let below = above < 4.0;
        let y = if below { ct + ch + GAP } else { above };
        let caret = (anchor - x).clamp(
            crate::theme::RADIUS_ITEM + CARET_W / 2.0,
            (w - crate::theme::RADIUS_ITEM - CARET_W / 2.0).max(crate::theme::RADIUS_ITEM),
        );
        // The bubble's top left on the panel, which also holds the caret
        // and the shadow.
        let (bx, by) = (MARGIN, MARGIN + if below { CARET_H } else { 0.0 });
        let (pw, ph) = (w + 2.0 * MARGIN, h + CARET_H + 2.0 * MARGIN);
        let scale = self.scale;
        let size = |v: f32| (v * scale).ceil().max(1.0) as u32;
        self.tip_p.ensure(g, size(pw), size(ph))?;
        if let Some(entrance) = &self.tip_p.entrance {
            entrance.set_kind(if below {
                crate::motion::Kind::TipBelow
            } else {
                crate::motion::Kind::TipAbove
            });
        }
        self.tip_p
            .offset(((x - bx) * scale).round(), ((y - by) * scale).round())?;
        self.tip_p.draw(scale, |dc| unsafe {
            dc.Clear(Some(&D2D1_COLOR_F::default()));
            let shade = dc.CreateSolidColorBrush(
                &crate::gfx::color(
                    0x000000,
                    if crate::theme::is_light() { 0.12 } else { 0.24 } / f32::from(SHADOW_LAYERS),
                ),
                None,
            )?;
            for k in (1..=SHADOW_LAYERS).rev() {
                let s = f32::from(k) * (MARGIN - SHADOW_Y) / f32::from(SHADOW_LAYERS);
                let r = rect(bx - s, by + SHADOW_Y - s, bx + w + s, by + SHADOW_Y + h + s);
                crate::gfx::fill_round(dc, r, crate::theme::RADIUS_ITEM + s, &shade);
            }
            let body = rect(bx + 0.5, by + 0.5, bx + w - 0.5, by + h - 0.5);
            let bubble = bubble(dc, body, crate::theme::RADIUS_ITEM, bx + caret, below)?;
            dc.FillGeometry(&bubble, &g.brushes.raised, None);
            dc.DrawGeometry(&bubble, &g.brushes.border, 1.0, None);
            crate::text::draw(dc, &l, bx + PAD_X, by + PAD_Y, &g.brushes.text);
            Ok(())
        })
    }
}

/// The bubble's outline: `body` rounded by `radius`, with the caret at `x`
/// on its bottom edge pointing down, or on its top edge pointing up when
/// `up`.
fn bubble(
    dc: &ID2D1DeviceContext,
    body: D2D_RECT_F,
    radius: f32,
    x: f32,
    up: bool,
) -> Result<ID2D1PathGeometry> {
    let v = |x: f32, y: f32| Vector2 { X: x, Y: y };
    let arc = |x: f32, y: f32| D2D1_ARC_SEGMENT {
        point: v(x, y),
        size: D2D_SIZE_F {
            width: radius,
            height: radius,
        },
        rotationAngle: 0.0,
        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
        arcSize: D2D1_ARC_SIZE_SMALL,
    };
    let D2D_RECT_F {
        left: l,
        top: t,
        right: r,
        bottom: b,
    } = body;
    let half = CARET_W / 2.0;
    unsafe {
        let path = dc.GetFactory()?.CreatePathGeometry()?;
        let sink = path.Open()?;
        sink.BeginFigure(v(l + radius, t), D2D1_FIGURE_BEGIN_FILLED);
        if up {
            sink.AddLine(v(x - half, t));
            sink.AddLine(v(x, t - CARET_H));
            sink.AddLine(v(x + half, t));
        }
        sink.AddLine(v(r - radius, t));
        sink.AddArc(&arc(r, t + radius));
        sink.AddLine(v(r, b - radius));
        sink.AddArc(&arc(r - radius, b));
        if !up {
            sink.AddLine(v(x + half, b));
            sink.AddLine(v(x, b + CARET_H));
            sink.AddLine(v(x - half, b));
        }
        sink.AddLine(v(l + radius, b));
        sink.AddArc(&arc(l, b - radius));
        sink.AddLine(v(l, t + radius));
        sink.AddArc(&arc(l + radius, t));
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(path)
    }
}
