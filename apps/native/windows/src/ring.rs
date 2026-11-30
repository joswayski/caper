//! An incoming call in a DM (`caper_client::calls::Ring`, kept in `Live`):
//! a card floating below the window's top edge, over everything but
//! dialogs, with the caller's face, who is calling, then Decline and
//! Accept. Accept opens the DM and joins its call; Decline only dismisses
//! it. It rises in with the menus' entrance (instantly with reduced
//! motion), leaves at once, and goes on its own after 45 seconds.
use crate::narrow::contains;
use crate::overlay::Rect;
use crate::theme::*;
use crate::{App, gfx, icons, text};
use windows::Win32::Foundation::LRESULT;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_NO_WRAP;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

const W: f32 = 360.0;
const H: f32 = 68.0;
const TOP: f32 = 12.0;
const FACE: f32 = 40.0;
const BUTTON: f32 = 40.0;
/// Room around the card on its panel for its shadow.
const MARGIN: f32 = 24.0;

/// The card's buttons.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Decline,
    Accept,
}

/// What the panel last drew: the ring, the hovered button and the scale.
pub type Drawn = (std::time::Instant, Option<Part>, f32, bool);

impl App {
    /// The card in client DIPs, while a call rings.
    pub fn ring_rect(&self) -> Option<Rect> {
        self.live.as_ref()?.ring.as_ref()?;
        if !self.c.is_live() {
            return None;
        }
        let w = W.min(self.w - 24.0);
        Some(((self.w - w) / 2.0, TOP, w, H))
    }

    /// A button in client DIPs.
    pub fn ring_part_rect(&self, p: Part) -> Option<Rect> {
        let (x, y, w, h) = self.ring_rect()?;
        let right = x + w - 14.0;
        let bx = match p {
            Part::Accept => right - BUTTON,
            Part::Decline => right - 2.0 * BUTTON - 10.0,
        };
        Some((bx, y + (h - BUTTON) / 2.0, BUTTON, BUTTON))
    }

    pub fn ring_at(&self, x: f32, y: f32) -> bool {
        self.ring_rect().is_some_and(|r| contains(r, x, y))
    }

    pub fn ring_part_at(&self, x: f32, y: f32) -> Option<Part> {
        [Part::Decline, Part::Accept]
            .into_iter()
            .find(|&p| self.ring_part_rect(p).is_some_and(|r| contains(r, x, y)))
    }

    /// Its buttons' accessible names.
    pub fn ring_name(&self, p: Part) -> String {
        let caller = self
            .live
            .as_ref()
            .and_then(|l| l.ring.as_ref())
            .map_or_else(String::new, |r| r.title.clone());
        match p {
            Part::Accept => format!("Accept call from {caller}"),
            Part::Decline => format!("Decline call from {caller}"),
        }
    }

    pub fn ring_activate(&mut self, p: Part) {
        let Some(live) = &mut self.live else { return };
        match p {
            Part::Accept => live.accept_call(),
            Part::Decline => live.decline_call(),
        }
        self.ring_hover = None;
        self.voice_changed();
    }

    /// The pointer on the card: its buttons click, the rest of it keeps
    /// the pointer off what is beneath.
    pub fn ring_input(&mut self, msg: u32, x: f32, y: f32) -> Option<LRESULT> {
        if !self.ring_at(x, y) {
            return None;
        }
        match msg {
            WM_SETCURSOR => unsafe {
                let hand = self.ring_part_at(x, y).is_some();
                SetCursor(LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }).ok());
                Some(LRESULT(1))
            },
            WM_LBUTTONDOWN => {
                if let Some(p) = self.ring_part_at(x, y) {
                    self.ring_activate(p);
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_CONTEXTMENU | WM_MOUSEWHEEL => {
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    pub fn track_ring_hover(&mut self) {
        let hover = self.pointer.and_then(|(x, y)| self.ring_part_at(x, y));
        if hover != self.ring_hover {
            self.ring_hover = hover;
            self.need = true;
        }
    }

    /// Places and draws the card when what it shows changed.
    pub fn draw_ring(&mut self) -> Result<()> {
        let (Some((x, y, w, h)), Some(ring)) = (
            self.ring_rect(),
            self.live.as_ref().and_then(|l| l.ring.clone()),
        ) else {
            self.ring_drawn = None;
            return self.ring_p.hide();
        };
        let s = self.scale;
        let px = |v: f32| (v * s).ceil().max(1.0) as u32;
        let created = self
            .ring_p
            .ensure(&self.g, px(w + 2.0 * MARGIN), px(h + 2.0 * MARGIN))?;
        self.ring_p
            .offset(((x - MARGIN) * s).round(), ((y - MARGIN) * s).round())?;
        let look = (ring.at, self.ring_hover, s, crate::theme::is_light());
        if !created && self.ring_drawn == Some(look) {
            return Ok(());
        }
        self.ring_drawn = Some(look);
        // The caller's picture, as the DM list has it.
        let face = self.live.as_ref().and_then(|l| {
            let id = ring.caller_id.as_deref()?;
            l.directs
                .iter()
                .flat_map(|d| d.people())
                .find(|p| p.id == id)
                .map(crate::avatars::Face::avatar)
        });
        let avatar =
            face.unwrap_or_else(|| crate::avatars::Avatar::new(ring.avatar_id, &None, &None));
        let person = crate::live::person(
            ring.caller_id.as_deref().unwrap_or(&ring.caller),
            &ring.caller,
            avatar,
        );
        let hover = self.ring_hover;
        let parts = [Part::Decline, Part::Accept].map(|p| {
            self.ring_part_rect(p)
                .map(|(bx, by, bw, bh)| (bx - x + MARGIN, by - y + MARGIN, bw, bh))
        });
        let g = &self.g;
        self.ring_p
            .draw(s, |dc| paint(g, dc, w, h, &ring, &person, hover, parts))
    }
}

#[allow(clippy::too_many_arguments)]
fn paint(
    g: &gfx::Gfx,
    dc: &ID2D1DeviceContext,
    w: f32,
    h: f32,
    ring: &caper_client::calls::Ring,
    person: &crate::model::Person,
    hover: Option<Part>,
    parts: [Option<Rect>; 2],
) -> Result<()> {
    unsafe { dc.Clear(Some(&D2D1_COLOR_F::default())) };
    let (x, y) = (MARGIN, MARGIN);
    let shade = unsafe {
        dc.CreateSolidColorBrush(
            &gfx::color(0x000000, if is_light() { 0.018 } else { 0.044 }),
            None,
        )?
    };
    for k in (1..=8).rev() {
        let s = k as f32 * 2.0;
        let r = gfx::rect(x - s, y + 8.0 - s, x + w + s, y + 8.0 + h + s);
        gfx::fill_round(dc, r, RADIUS_CARD + 3.0 + s, &shade);
    }
    let r = gfx::rect(x, y, x + w, y + h);
    gfx::fill_round(dc, r, RADIUS_CARD + 3.0, &g.brushes.raised);
    gfx::stroke_round(dc, r, RADIUS_CARD + 3.0, &g.brushes.border);
    let (fx, fy) = (x + 14.0, y + (h - FACE) / 2.0);
    if !crate::avatars::draw(
        dc,
        &person.avatar,
        gfx::rect(fx, fy, fx + FACE, fy + FACE),
        FACE * 0.3,
    ) {
        crate::avatars::circle(
            g,
            dc,
            &person.avatar,
            (fx + FACE / 2.0, fy + FACE / 2.0, FACE / 2.0),
            person.color,
            &person.initials,
        )?;
    }
    let tx = fx + FACE + 12.0;
    let tw = (w - (tx - x) - 2.0 * BUTTON - 10.0 - 14.0 - 12.0).max(1.0);
    let title = g.layout(&gfx::wide(&ring.title), &g.formats.direct_unread, tw)?;
    let body = g.layout(&gfx::wide(&ring.body), &g.formats.direct_note, tw)?;
    unsafe {
        title.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        body.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
    }
    crate::emoji::apply(&title, &ring.title, 13.0, 1.0)?;
    let th = gfx::metrics(&title).height;
    let bh = gfx::metrics(&body).height;
    let ty = y + (h - th - 2.0 - bh) / 2.0;
    unsafe {
        dc.PushAxisAlignedClip(
            &gfx::rect(tx, y, tx + tw, y + h),
            windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        );
    }
    text::draw(dc, &title, tx, ty, &g.brushes.text);
    text::draw(dc, &body, tx, ty + th + 2.0, &g.brushes.muted);
    unsafe { dc.PopAxisAlignedClip() };
    for (p, part) in [Part::Decline, Part::Accept].into_iter().zip(parts) {
        let Some((bx, by, bw, bh)) = part else {
            continue;
        };
        let on = hover == Some(p);
        let b = gfx::rect(bx, by, bx + bw, by + bh);
        let (fill, icon, ink) = match p {
            Part::Decline => (
                if on { terracotta() } else { 0x8C2F25 },
                icons::Icon::PhoneOff,
                0xFFFFFF,
            ),
            Part::Accept => (
                if on { action_hover() } else { action() },
                icons::Icon::Phone,
                on_action(),
            ),
        };
        gfx::fill_round(dc, b, bw / 2.0, &g.solid(fill)?);
        icons::draw(
            dc,
            icon,
            gfx::rect(bx + 11.0, by + 11.0, bx + bw - 11.0, by + bh - 11.0),
            ink,
            1.0,
        );
    }
    Ok(())
}
