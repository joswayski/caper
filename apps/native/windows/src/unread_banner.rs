//! "3 unread messages" over the top of the history
//! (`caper_client::unread_banner`), as web's banner: a strip 10 px below
//! the history's top, at most 520 px wide, while the visit's "New messages"
//! divider lies wholly above the viewport or is still in older history. Its
//! primary "Jump to unread" glides the divider to the top ("Load unread"
//! loads the next older page first); "Mark as read" drops the divider and
//! marks the conversation read. Either dismisses it for that divider. It
//! fades in and leaves at once.
use crate::list;
use crate::narrow::contains;
use crate::overlay::Rect;
use crate::{App, EV_FOCUS, EV_ROWS, gfx, text, theme::*};
use caper_client::jump;
use caper_client::unread_banner::{self, Banner, Key, Unread};
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::Graphics::DirectWrite::IDWriteTextLayout;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

/// Inside its 1 px border: 14 px before the label, 6 px above and below
/// the buttons, 8 px after them, 6 px between them, 12 px before them.
const LINE: f32 = 1.0;
const PAD_L: f32 = 14.0;
const PAD_R: f32 = 8.0;
const PAD_Y: f32 = 6.0;
const GAP: f32 = 12.0;
const BUTTON_GAP: f32 = 6.0;
/// The buttons: 28 px tall, 10 px either side of their labels.
const BUTTON_H: f32 = 28.0;
const BUTTON_PAD: f32 = 10.0;
/// From the history's top and sides, and its widest.
const TOP: f32 = 10.0;
const INSET: f32 = 12.0;
const MAX_W: f32 = 520.0;
/// Room around it on its panel for its drop shadow.
const MARGIN: f32 = 18.0;
const SHADOW_Y: f32 = 4.0;
const SHADOW_SPREAD: f32 = 14.0;
const SHADOW_LAYERS: u8 = 14;

/// Its two buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Jump,
    Read,
}

/// What its panel last drew: the banner, the button under the pointer, the
/// button with the keyboard, the scale and its size.
pub type Drawn = (Banner, Option<Part>, Option<Part>, f32, (f32, f32));

struct Strip {
    label: IDWriteTextLayout,
    jump: IDWriteTextLayout,
    read: IDWriteTextLayout,
    w: f32,
    h: f32,
    lh: f32,
    jw: f32,
    rw: f32,
}

impl Strip {
    fn new(g: &gfx::Gfx, banner: &Banner, w: f32) -> Option<Self> {
        let button = |s: &str| -> Option<(IDWriteTextLayout, f32)> {
            let l = g.layout(&gfx::wide(s), &g.formats.toast_button, 1e6).ok()?;
            let w = gfx::metrics(&l).widthIncludingTrailingWhitespace.ceil() + 2.0 * BUTTON_PAD;
            Some((l, w))
        };
        let (jump, jw) = button(banner.button())?;
        let (read, rw) = button(unread_banner::MARK_READ)?;
        if w < 2.0 * LINE + PAD_R + PAD_R + jw + BUTTON_GAP + rw {
            return None;
        }
        let room = (w - 2.0 * LINE - PAD_L - GAP - jw - BUTTON_GAP - rw - PAD_R).max(24.0);
        let label = g
            .layout(&gfx::wide(&banner.text()), &g.formats.toast, room)
            .ok()?;
        // One line: a narrow history cuts the label off rather than wrapping.
        unsafe {
            let _ = label.SetWordWrapping(
                windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_NO_WRAP,
            );
        }
        let lh = gfx::metrics(&label).height.ceil();
        Some(Self {
            label,
            jump,
            read,
            w,
            h: 2.0 * LINE + 2.0 * PAD_Y + lh.max(BUTTON_H),
            lh,
            jw,
            rw,
        })
    }

    fn label_at(&self) -> Rect {
        let w = self.w - 2.0 * LINE - PAD_L - GAP - self.jw - BUTTON_GAP - self.rw - PAD_R;
        (LINE + PAD_L, (self.h - self.lh) / 2.0, w.max(0.0), self.lh)
    }

    fn button_at(&self, part: Part) -> Rect {
        let y = (self.h - BUTTON_H) / 2.0;
        let read_x = self.w - LINE - PAD_R - self.rw;
        match part {
            Part::Read => (read_x, y, self.rw, BUTTON_H),
            Part::Jump => (read_x - BUTTON_GAP - self.jw, y, self.jw, BUTTON_H),
        }
    }
}

fn at((x, y): (f32, f32), (l, t, w, h): Rect) -> Rect {
    (x + l, y + t, w, h)
}

fn paint(g: &gfx::Gfx, dc: &ID2D1DeviceContext, s: &Strip, look: &Drawn) -> Result<()> {
    let (banner, hover, kb, ..) = look;
    unsafe {
        dc.Clear(Some(&D2D1_COLOR_F::default()));
    }
    let (x, y) = (MARGIN, MARGIN);
    let shade_alpha = if crate::theme::is_light() { 0.14 } else { 0.35 };
    let shade = unsafe {
        dc.CreateSolidColorBrush(
            &gfx::color(0x000000, shade_alpha / f32::from(SHADOW_LAYERS)),
            None,
        )?
    };
    for k in (1..=SHADOW_LAYERS).rev() {
        let f = f32::from(k) / f32::from(SHADOW_LAYERS);
        let d = f * f * SHADOW_SPREAD;
        let r = gfx::rect(x - d, y + SHADOW_Y - d, x + s.w + d, y + SHADOW_Y + s.h + d);
        gfx::fill_round(dc, r, RADIUS + d, &shade);
    }
    let r = gfx::rect(x, y, x + s.w, y + s.h);
    gfx::fill_round(dc, r, RADIUS, &g.brushes.raised);
    // As web's accent border: the botanical green marks it as unread state.
    gfx::stroke_round(dc, r, RADIUS, &g.brushes.terracotta);
    let (lx, ly, lw, lh) = s.label_at();
    unsafe {
        dc.PushAxisAlignedClip(
            &gfx::rect(x + lx, y + ly, x + lx + lw, y + ly + lh),
            windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED,
        );
    }
    text::draw(dc, &s.label, x + lx, y + ly, &g.brushes.text);
    unsafe { dc.PopAxisAlignedClip() };
    for part in [Part::Jump, Part::Read] {
        let (bx, by, bw, bh) = s.button_at(part);
        let b = gfx::rect(x + bx, y + by, x + bx + bw, y + by + bh);
        let lit = *hover == Some(part);
        let layout = match part {
            Part::Jump => &s.jump,
            Part::Read => &s.read,
        };
        let ink = match part {
            // The primary action: chalk fill, obsidian label; steps back to
            // neutral chrome while a page loads.
            Part::Jump if banner.enabled() => {
                let fill = g.solid(if lit { action_hover() } else { action() })?;
                gfx::fill_round(dc, b, RADIUS_ITEM, &fill);
                &g.brushes.on_action
            }
            Part::Jump => {
                gfx::fill_round(dc, b, RADIUS_ITEM, &g.brushes.hover);
                &g.brushes.muted
            }
            Part::Read => {
                if lit {
                    gfx::fill_round(dc, b, RADIUS_ITEM, &g.brushes.hover);
                }
                gfx::stroke_round(dc, b, RADIUS_ITEM, &g.brushes.border);
                if lit {
                    &g.brushes.text
                } else {
                    &g.brushes.muted
                }
            }
        };
        let th = gfx::metrics(layout).height;
        text::draw(
            dc,
            layout,
            b.left + BUTTON_PAD,
            b.top + (bh - th) / 2.0,
            ink,
        );
        if *kb == Some(part) {
            let ring = gfx::rect(b.left - 3.0, b.top - 3.0, b.right + 3.0, b.bottom + 3.0);
            gfx::stroke_round(dc, ring, RADIUS_ITEM + 3.0, &g.brushes.terracotta);
        }
    }
    Ok(())
}

impl App {
    /// The banner's state for the open conversation, if it shows.
    pub fn unread_banner(&self) -> Option<Banner> {
        let live = self.live.as_ref()?;
        let shown = self.c.has_conversation()
            && self.chat_shown()
            && !self.narrow.menu
            && !(self.is_narrow() && self.members_w() > 0.0)
            && !live.has_newer();
        if !shown {
            return None;
        }
        let divider = self.c.messages.iter().position(|m| m.unread);
        // Rows are measured from the bottom up: one not yet measured lies
        // above the measured ones, and those reach above the viewport.
        let above = divider.is_some_and(|i| {
            i < self.rows.lo || self.rows.top[i] + self.rows.height(i) as f64 <= self.scroll_top
        });
        let channel = live.channel_id().unwrap_or_default();
        unread_banner::banner(
            Unread {
                divider: divider.map(|i| (self.c.messages[i].id.as_str(), Some(i))),
                rows: self.c.messages.len(),
                above,
                snapshot: live.unread_snapshot(),
                has_more: live.has_more,
                loading_older: live.loading_older,
            },
            self.unread_dismissed
                .as_ref()
                .filter(|(c, _)| c == channel)
                .map(|(_, key)| key),
        )
    }

    fn unread_strip(&self) -> Option<((f32, f32), Strip, Banner)> {
        let banner = self.unread_banner()?;
        let w = (self.list_w() - 2.0 * INSET).min(MAX_W);
        let s = Strip::new(&self.g, &banner, w)?;
        if self.vh() <= s.h + 2.0 * TOP {
            return None;
        }
        let x = self.list_x() + (self.list_w() - s.w) / 2.0;
        Some(((x, self.history_y() + TOP), s, banner))
    }

    /// The whole strip in client DIPs, while it shows.
    pub fn unread_rect(&self) -> Option<Rect> {
        self.unread_strip().map(|((x, y), s, _)| (x, y, s.w, s.h))
    }

    /// Its label in client DIPs.
    pub fn unread_label_rect(&self) -> Option<Rect> {
        self.unread_strip().map(|(o, s, _)| at(o, s.label_at()))
    }

    /// A button in client DIPs.
    pub fn unread_button_rect(&self, part: Part) -> Option<Rect> {
        self.unread_strip()
            .map(|(o, s, _)| at(o, s.button_at(part)))
    }

    /// Whether (x, y) is on the strip, which floats over the rows.
    pub fn unread_at(&self, x: f32, y: f32) -> bool {
        self.unread_rect().is_some_and(|r| contains(r, x, y))
    }

    /// The button at (x, y).
    pub fn unread_button_at(&self, x: f32, y: f32) -> Option<Part> {
        if self.covered(x, y) {
            return None;
        }
        let ((ox, oy), s, banner) = self.unread_strip()?;
        [Part::Jump, Part::Read]
            .into_iter()
            .filter(|&p| p == Part::Read || banner.enabled())
            .find(|&p| contains(at((ox, oy), s.button_at(p)), x, y))
    }

    pub fn track_unread_hover(&mut self) {
        let hover = self.pointer.and_then(|(x, y)| self.unread_button_at(x, y));
        if hover != self.unread_hover {
            self.unread_hover = hover;
            self.need = true;
        }
    }

    /// Gives a button the keyboard (Tab order, Narrator), or takes it away.
    pub fn set_unread_kb(&mut self, part: Option<Part>) {
        if part == self.unread_kb {
            return;
        }
        if part.is_some() {
            self.set_composer_focus(false);
            self.set_thread_focus(false);
            self.set_kb(None);
            self.clear_side_focus();
            self.set_jump_kb(false);
        }
        self.unread_kb = part;
        self.events |= EV_FOCUS;
        self.need = true;
    }

    /// The strip went away while a button had the keyboard: the composer
    /// takes it.
    pub fn unread_lost_focus(&mut self) {
        if self.unread_kb.is_some() && self.unread_rect().is_none() {
            self.unread_kb = None;
            self.set_composer_focus(true);
            self.events |= EV_FOCUS;
        }
    }

    fn dismiss_unread(&mut self, key: Key) {
        let channel = self
            .live
            .as_ref()
            .and_then(|l| l.channel_id())
            .unwrap_or_default()
            .to_owned();
        self.unread_dismissed = Some((channel, key));
        self.events |= EV_ROWS;
        self.need = true;
    }

    /// Click, Enter/Space or UIA Invoke on a button.
    pub fn unread_activate(&mut self, part: Part) {
        let Some(banner) = self.unread_banner() else {
            return;
        };
        match (part, banner.target) {
            (Part::Jump, None) => {
                if banner.enabled() {
                    self.load_older();
                }
                // The strip stays: it offers the jump once the divider loads.
                self.events |= EV_ROWS;
                self.need = true;
                return;
            }
            (Part::Jump, Some(i)) => {
                self.dismiss_unread(banner.key);
                self.glide_to_row(i);
            }
            (Part::Read, _) => {
                self.dismiss_unread(banner.key);
                if let Some(live) = &mut self.live {
                    live.mark_banner_read();
                }
                // The divider goes from its row.
                if let Some(i) = self.c.messages.iter().position(|m| m.unread) {
                    let prev_h = (i >= self.rows.lo).then(|| self.rows.height(i));
                    let above_view = i >= self.rows.lo && self.rows.top[i] < self.scroll_top;
                    self.c.messages[i].unread = false;
                    if self.rows.replace(&self.g, &self.c, i).unwrap_or(true) {
                        self.drawn = None;
                    } else {
                        self.redraw.push(i);
                    }
                    if let Some(prev_h) = prev_h
                        && above_view
                        && !self.at_end
                    {
                        let delta = f64::from(self.rows.height(i)) - f64::from(prev_h);
                        self.scroll_top = (self.scroll_top + delta).max(0.0);
                    }
                }
                unsafe {
                    let _ = PostMessageW(
                        Some(self.hwnd),
                        crate::live::WM_LIVE,
                        windows::Win32::Foundation::WPARAM(0),
                        windows::Win32::Foundation::LPARAM(0),
                    );
                }
            }
        }
        if self.unread_kb.take().is_some() {
            self.set_composer_focus(true);
            self.events |= EV_FOCUS;
        }
    }

    /// Brings row `i` (its "New messages" divider) to the history's top,
    /// gliding there unless motion is reduced or it is far away.
    fn glide_to_row(&mut self, i: usize) {
        if i >= self.c.messages.len() {
            return;
        }
        self.stop_glide();
        self.wheel.stop();
        self.rows.set_width(list::Rows::body_width(self.list_w()));
        while self.rows.lo > i {
            let prev_lo = self.rows.lo;
            let y = self
                .rows
                .top
                .get(self.rows.lo)
                .copied()
                .unwrap_or(self.rows.anchor_bottom)
                - 1.0;
            if self.rows.measure_up_to(&self.g, &self.c, y).is_err() || self.rows.lo >= prev_lo {
                return;
            }
        }
        let Some(&to) = self.rows.top.get(i) else {
            return;
        };
        let vh = self.vh() as f64;
        self.at_end = false;
        self.need = true;
        if !jump::glides((self.scroll_top - to).abs(), vh, !crate::files::motion()) {
            self.scroll_top = to;
            return;
        }
        self.unread_glide = Some((self.scroll_top, to, Instant::now()));
        unsafe {
            SetTimer(Some(self.hwnd), crate::jump::TIMER_JUMP, 16, None);
        }
    }

    /// One step of the glide to the divider; whether it is still going.
    pub fn unread_glide_tick(&mut self) -> bool {
        let Some((from, to, start)) = self.unread_glide else {
            return false;
        };
        let t = start.elapsed().as_secs_f64() / jump::GLIDE.as_secs_f64();
        self.scroll_top = jump::glide_at(from, to, t);
        self.at_end = false;
        self.need = true;
        if t >= 1.0 {
            self.unread_glide = None;
        }
        self.unread_glide.is_some()
    }

    /// Places and draws the strip when its look changed.
    pub fn draw_unread(&mut self) -> Result<()> {
        let Some(((x, y), s, banner)) = self.unread_strip() else {
            // The history's children (UI Automation) lose it.
            if self.unread_drawn.take().is_some() {
                self.events |= EV_ROWS;
            }
            self.unread_lost_focus();
            return self.unread_p.offset(-100_000.0, 0.0);
        };
        let look: Drawn = (
            banner,
            self.unread_hover,
            self.unread_kb,
            self.scale,
            (s.w, s.h),
        );
        if self.unread_drawn.is_none() {
            self.events |= EV_ROWS;
        }
        let scale = self.scale;
        let px = |v: f32| (v * scale).ceil().max(1.0) as u32;
        let created =
            self.unread_p
                .ensure(&self.g, px(s.w + 2.0 * MARGIN), px(s.h + 2.0 * MARGIN))?;
        self.unread_p.offset(
            ((x - MARGIN) * scale).round(),
            ((y - MARGIN) * scale).round(),
        )?;
        if !created && self.unread_drawn.as_ref() == Some(&look) {
            return Ok(());
        }
        let g = &self.g;
        self.unread_p.draw(scale, |dc| paint(g, dc, &s, &look))?;
        self.unread_drawn = Some(look);
        Ok(())
    }
}
