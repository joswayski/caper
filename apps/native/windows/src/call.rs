//! Voice calls, as in the egui client: a joined channel's row offers Join
//! (Switch, from a call elsewhere) while it is hovered, and your call's
//! card sits at the bottom of the sidebar, above the account footer: where
//! the call is, its state and running time, who is in it, then Mute,
//! Deafen and an icon-only Disconnect. A failed join or call shows its
//! error there instead, with a dismiss button. The shared
//! `caper_client::voice::Voice`, kept in `Live`, runs the call.
use crate::avatars::{self, Face};
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::live::{CallView, VoiceAction};
use crate::overlay::Rect;
use crate::theme::*;
use crate::{App, EV_FOCUS, EV_ROWS, text};
use caper_client::model::VoiceOccupant;
use caper_client::voice_media::screen_share::{ShareChoice, ShareSource};
use windows::Win32::Foundation::{LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D1_GRADIENT_STOP;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;
use windows_numerics::Vector2;

/// Redraws levels and their 180ms speaking release while in a call.
pub const TIMER_CALL: usize = 12;
const CARD_H: f32 = 136.0;
const PERSON_H: f32 = 42.0;
const AUDIO_H: f32 = 104.0;
const PAGE_H: f32 = 26.0;
const ERROR_H: f32 = 60.0;
/// A sharer's row: \u{201c}Maya is sharing\u{201d} with Watch or Stop sharing.
const SHARE_H: f32 = 34.0;
/// Live 16:9 local preview of your own active screen share inside the call card.
const PREVIEW_H: f32 = 128.0;
/// Why a share stopped or was refused, or that it has no sound: two lines.
const NOTICE_H: f32 = 36.0;
/// \u{201c}Still sharing your screen?\u{201d} with its countdown and two buttons.
const CHECK_H: f32 = 92.0;
const VOICE_AMBER: u32 = 0xD8A64F;
/// Disconnect's crimson icon & hover fill.
const LEAVE_ICON: u32 = 0xFF6E7F;
const LEAVE_HOVER: u32 = 0xCF4254;

fn live_card() -> u32 {
    if crate::theme::is_light() {
        0xFFFFFF
    } else {
        0x121615
    }
}

fn live_card_wash(pending: bool) -> (u32, f32) {
    if crate::theme::is_light() {
        if pending {
            (0xB47819, 0.10)
        } else {
            (0x238742, 0.10)
        }
    } else if pending {
        (0xD8A64F, 0.13)
    } else {
        (0x4CC970, 0.14)
    }
}

fn live_card_border(pending: bool) -> (u32, f32) {
    if crate::theme::is_light() {
        if pending {
            (0xB47819, 0.32)
        } else {
            (0x238742, 0.30)
        }
    } else if pending {
        (0xD8A64F, 0.30)
    } else {
        (0x4CC970, 0.28)
    }
}

fn call_tray_fill() -> (u32, f32) {
    if crate::theme::is_light() {
        (0x0F172A, 0.035)
    } else {
        (0x000000, 0.28)
    }
}

fn call_tray_border() -> (u32, f32) {
    if crate::theme::is_light() {
        (0x0F172A, 0.07)
    } else {
        (0xFFFFFF, 0.055)
    }
}

fn call_button_fill(hover: bool) -> (u32, f32) {
    if crate::theme::is_light() {
        (0x0F172A, if hover { 0.09 } else { 0.05 })
    } else {
        (0xFFFFFF, if hover { 0.115 } else { 0.065 })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VPart {
    /// Joined channel `i`'s Join or Switch.
    Join(usize),
    /// The card's text: the call, or the error.
    Status,
    Mute,
    Deafen,
    Leave,
    Dismiss,
    People,
    Person(usize),
    Volume,
    LocalMute,
    Previous,
    Next,
    /// Share your screen, or Stop sharing, in the deck.
    Share,
    /// Click your own live preview thumbnail to open a larger preview window.
    OwnPreview,
    /// Hide or show your own live screen-share preview.
    TogglePreview,
    /// Sharer `k`'s Watch, Stop watching, or (yours) Stop sharing.
    Screen(usize),
    /// \u{201c}Still sharing?\u{201d}'s Keep sharing and Stop sharing.
    KeepSharing,
    StopCheck,
}

impl VPart {
    pub fn index(self) -> usize {
        match self {
            Self::Status => 0,
            Self::Mute => 1,
            Self::Deafen => 2,
            Self::Leave => 3,
            Self::Dismiss => 4,
            Self::People => 5,
            Self::Volume => 6,
            Self::LocalMute => 7,
            Self::Previous => 8,
            Self::Next => 9,
            Self::Share => 10,
            Self::KeepSharing => 11,
            Self::StopCheck => 12,
            Self::OwnPreview => 13,
            Self::TogglePreview => 14,
            Self::Screen(k) => 16 + k,
            Self::Join(i) => 32 + i,
            Self::Person(i) => i, // Separate UIA runtime-id group.
        }
    }
}

/// Expanded roster and a local listener's controls. The selected identity
/// survives roster reordering; leaving or switching calls resets it.
#[derive(Default)]
pub struct People {
    open: bool,
    start: usize,
    audio: Option<String>,
    generation: Option<u64>,
    pub focus: Option<VPart>,
    dragging: bool,
    /// Hide your own local screen-share preview (avoids infinity mirror).
    pub preview_hidden: bool,
    /// Pop-out full-size local preview window is open.
    pub preview_popout: bool,
    /// Cached Direct2D bitmap for the live self-preview in the call card.
    preview_bitmap: Option<(u64, u32, u32, ID2D1Bitmap1)>,
    /// What the last `TIMER_CALL` step showed.
    shown: Option<(Option<Card>, Vec<bool>)>,
}

/// What the card shows.
#[derive(Clone, PartialEq, Debug)]
pub enum Card {
    Call(Box<CallView>),
    Error(String),
}

fn contains((x, y, w, h): Rect, px: f32, py: f32) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

fn label(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    value: &str,
    (x, y, w, h): Rect,
    color: u32,
) -> Result<()> {
    let l = g.layout(&gfx::wide(value), &g.formats.direct_note, w.max(1.0))?;
    crate::emoji::apply(&l, value, 12.0, 1.0)?;
    unsafe {
        l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        dc.PushAxisAlignedClip(&rect(x, y, x + w, y + h), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
    text::draw(
        dc,
        &l,
        x,
        y + (h - gfx::metrics(&l).height) / 2.0,
        &g.solid(color)?,
    );
    unsafe {
        dc.PopAxisAlignedClip();
    }
    Ok(())
}

pub fn face(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    p: &VoiceOccupant,
    (x, y, size, _): Rect,
    speaking: bool,
) -> Result<()> {
    let person = crate::live::person(&p.id, &p.name, p.avatar());
    let r = rect(x, y, x + size, y + size);
    let picture = avatars::draw(dc, &person.avatar, r, size * 0.3);
    if !picture {
        avatars::circle(
            g,
            dc,
            &person.avatar,
            (x + size / 2.0, y + size / 2.0, size / 2.0),
            person.color,
            &person.initials,
        )?;
    }
    if speaking {
        stroke_round(
            dc,
            rect(x - 2.0, y - 2.0, x + size + 2.0, y + size + 2.0),
            if picture {
                size * 0.3 + 2.0
            } else {
                size / 2.0 + 2.0
            },
            &g.solid(crate::theme::voice_green())?,
        );
    }
    Ok(())
}

impl App {
    pub fn focus_voice(&mut self, p: VPart) {
        self.set_composer_focus(false);
        self.set_thread_focus(false);
        self.set_member_search_focus(false);
        self.set_kb(None);
        self.call_ui.focus = Some(p);
        self.events |= EV_FOCUS;
        self.dirty.sidebar = true;
        self.dirty.narrow |= self.inline_voice_error();
        self.need = true;
    }

    pub fn set_call_volume(&mut self, gain: u16) {
        if let (Some(id), Some(playback)) =
            (self.call_audio().map(str::to_owned), self.call_playback())
        {
            self.live
                .as_mut()
                .unwrap()
                .participant_playback(&id, gain.min(200), playback.muted);
            self.voice_changed();
        }
    }

    fn call_scrub(&mut self, px: f32) {
        if let Some((x, _, w, _)) = self.voice_rect(VPart::Volume) {
            self.set_call_volume(
                (((px - x - 8.0) / (w - 16.0)).clamp(0.0, 1.0) * 200.0).round() as u16,
            );
        }
    }

    /// The card owns input only inside itself (or during a captured slider
    /// drag). It does not steal wheel/keyboard input from other surfaces.
    pub fn call_input(
        &mut self,
        msg: u32,
        wp: WPARAM,
        x: f32,
        y: f32,
        shift: bool,
    ) -> Option<LRESULT> {
        match msg {
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                if !self.on_call(x, y) {
                    self.call_ui.focus = None;
                    return None;
                }
                if let Some(p) = self.voice_at(x, y) {
                    self.focus_voice(p);
                    if p == VPart::Volume && msg == WM_LBUTTONDOWN {
                        self.call_ui.dragging = true;
                        unsafe {
                            SetCapture(self.hwnd);
                        }
                        self.call_scrub(x);
                    } else if msg == WM_LBUTTONDOWN || matches!(p, VPart::Person(_)) {
                        self.voice_activate(p);
                    }
                }
            }
            // The window takes double-clicks (CS_DBLCLKS), so a quick second
            // click on a toggle arrives as one; it toggles back.
            WM_LBUTTONDBLCLK if self.on_call(x, y) => {
                if let Some(p @ (VPart::Mute | VPart::Deafen | VPart::LocalMute)) =
                    self.voice_at(x, y)
                {
                    self.focus_voice(p);
                    self.voice_activate(p);
                }
            }
            WM_MOUSEMOVE if self.call_ui.dragging => self.call_scrub(x),
            WM_LBUTTONUP if self.call_ui.dragging => {
                self.call_scrub(x);
                self.call_ui.dragging = false;
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                self.call_ui.dragging = false;
                return None;
            }
            WM_CONTEXTMENU if self.on_call(x, y) => {}
            WM_MOUSEWHEEL
                if self.call_ui.open && self.pointer.is_some_and(|(x, y)| self.on_call(x, y)) =>
            {
                let up = ((wp.0 >> 16) & 0xffff) as i16 > 0;
                self.voice_activate(if up { VPart::Previous } else { VPart::Next });
            }
            WM_KEYDOWN
                if self.call_ui.focus.is_some()
                    && !self.composer.focused
                    && !self.member_search.as_ref().is_some_and(|s| s.field.focused)
                    && !self.thread.as_ref().is_some_and(|t| t.composer.focused) =>
            {
                let p = self.call_ui.focus.unwrap();
                let key = VIRTUAL_KEY(wp.0 as u16);
                match key {
                    VK_ESCAPE => {
                        self.call_ui.open = false;
                        self.call_ui.audio = None;
                        self.call_ui.focus = None;
                        self.voice_changed();
                        self.set_composer_focus(true);
                    }
                    VK_TAB => {
                        let order: Vec<_> = self
                            .voice_parts()
                            .into_iter()
                            .filter(|p| *p != VPart::Status && self.voice_enabled(*p))
                            .collect();
                        let at = order.iter().position(|part| *part == p);
                        let next = at
                            .and_then(|k| if shift { k.checked_sub(1) } else { Some(k + 1) })
                            .and_then(|k| order.get(k));
                        if let Some(next) = next {
                            self.focus_voice(*next);
                        } else {
                            self.call_ui.focus = None;
                            self.set_composer_focus(true);
                        }
                    }
                    VK_LEFT | VK_RIGHT | VK_DOWN | VK_UP | VK_HOME | VK_END
                        if p == VPart::Volume =>
                    {
                        let v = self.call_playback()?.gain_percent;
                        let next = match key {
                            VK_HOME => 0,
                            VK_END => 200,
                            VK_LEFT | VK_DOWN => v.saturating_sub(if shift { 10 } else { 1 }),
                            _ => v.saturating_add(if shift { 10 } else { 1 }).min(200),
                        };
                        self.set_call_volume(next);
                    }
                    VK_RETURN | VK_SPACE => self.voice_activate(p),
                    _ => return None,
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    /// Compact faces leave at least half the row for its channel name.
    pub fn draw_voice_row(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        i: usize,
        right: f32,
        cy: f32,
    ) -> Result<f32> {
        let Some((live, id)) = self.live.as_ref().zip(self.ids.channels.get(i)) else {
            return Ok(right);
        };
        let people = live.voice_people(id);
        if people.is_empty() {
            return Ok(right);
        }
        let count = people.len().min(2);
        let extra = if people.len() > count { 26.0 } else { 0.0 };
        let left = right - count as f32 * 20.0 - extra;
        for (k, p) in people.iter().take(count).enumerate() {
            face(
                g,
                dc,
                p,
                (left + k as f32 * 20.0, cy - 9.0, 18.0, 18.0),
                live.voice_speaking(id, p),
            )?;
        }
        if people.len() > count {
            label(
                g,
                dc,
                &format!("+{}", people.len() - count),
                (right - extra + 2.0, cy - 10.0, extra - 2.0, 20.0),
                crate::theme::text_muted(),
            )?;
        }
        Ok(left - 8.0)
    }

    /// The card's share block and the deck's Share button.
    fn draw_shares(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        call: &CallView,
        x: f32,
        cw: f32,
        left: f32,
    ) -> Result<()> {
        let local = |p: VPart| {
            self.voice_rect(p)
                .map(|(px, py, pw, ph)| (px - left, py, pw, ph))
        };
        // A web-style button: chalk primary, neutral secondary.
        let button = |p: VPart, caption: &str, primary: bool| -> Result<()> {
            let Some((bx, by, bw, bh)) = local(p) else {
                return Ok(());
            };
            let b = rect(bx, by, bx + bw, by + bh);
            let hover = self.voice_hover == Some(p);
            if primary {
                fill_round(dc, b, RADIUS, &g.solid(crate::theme::action())?);
            } else {
                let (fill_hex, fill_alpha) = call_button_fill(hover);
                fill_round(dc, b, RADIUS, &unsafe {
                    dc.CreateSolidColorBrush(&gfx::color(fill_hex, fill_alpha), None)?
                });
                let (b_hex, b_alpha) = call_tray_border();
                stroke_round(dc, b, RADIUS, &unsafe {
                    dc.CreateSolidColorBrush(&gfx::color(b_hex, b_alpha), None)?
                });
            }
            let l = g.layout(&gfx::wide(caption), &g.formats.direct_note, bw)?;
            let m = gfx::metrics(&l);
            text::draw(
                dc,
                &l,
                bx + (bw - m.widthIncludingTrailingWhitespace) / 2.0,
                by + (bh - m.height) / 2.0,
                &g.solid(if primary {
                    crate::theme::on_action()
                } else {
                    crate::theme::text()
                })?,
            );
            Ok(())
        };
        if let Some((title, has_audio)) = &call.own_share
            && !self.call_ui.preview_hidden
            && let Some((px, py, pw, ph)) = local(VPart::OwnPreview)
        {
            let pr = rect(px, py, px + pw, py + ph);
            fill_round(dc, pr, RADIUS_ITEM, &g.solid(crate::theme::blackout())?);
            if let Some((_, bw, bh, bmp)) = &self.call_ui.preview_bitmap {
                let scale = (pw / *bw as f32).min(ph / *bh as f32);
                let dw = (*bw as f32 * scale).round();
                let dh = (*bh as f32 * scale).round();
                let dx = px + (pw - dw) / 2.0;
                let dy = py + (ph - dh) / 2.0;
                unsafe {
                    dc.PushAxisAlignedClip(&pr, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    dc.DrawBitmap(
                        bmp,
                        Some(&rect(dx, dy, dx + dw, dy + dh)),
                        1.0,
                        D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                        None,
                        None,
                    );
                    dc.PopAxisAlignedClip();
                }
            } else {
                let wl = g.layout(
                    &gfx::wide("Starting preview\u{2026}"),
                    &g.formats.direct_note,
                    pw - 16.0,
                )?;
                let wm = gfx::metrics(&wl);
                text::draw(
                    dc,
                    &wl,
                    px + (pw - wm.widthIncludingTrailingWhitespace) / 2.0,
                    py + (ph - wm.height) / 2.0,
                    &g.brushes.muted,
                );
            }
            let badge_bg = unsafe { dc.CreateSolidColorBrush(&gfx::color(0x090A0C, 0.78), None)? };
            // Top-left LIVE + audio pill.
            let pill_w = 64.0;
            fill_round(
                dc,
                rect(px + 6.0, py + 6.0, px + 6.0 + pill_w, py + 24.0),
                RADIUS_PILL,
                &badge_bg,
            );
            fill_round(
                dc,
                rect(px + 12.0, py + 12.0, px + 18.0, py + 18.0),
                3.0,
                &g.solid(crate::theme::voice_green())?,
            );
            let live_l = g.layout(&gfx::wide("LIVE"), &g.formats.badge, 32.0)?;
            let live_m = gfx::metrics(&live_l);
            text::draw(
                dc,
                &live_l,
                px + 21.0,
                py + 6.0 + (18.0 - live_m.height) / 2.0,
                &g.solid(0xF4F4F6)?,
            );
            icons::draw(
                dc,
                if *has_audio {
                    Icon::Volume
                } else {
                    Icon::VolumeX
                },
                rect(px + 50.0, py + 9.0, px + 62.0, py + 21.0),
                if *has_audio {
                    crate::theme::voice_green()
                } else {
                    0x9C9EA8
                },
                1.0,
            );

            // Top-right Hide preview button.
            if let Some((tx, ty, tw, th)) = local(VPart::TogglePreview) {
                let on = self.voice_hover == Some(VPart::TogglePreview);
                let pill = unsafe {
                    dc.CreateSolidColorBrush(
                        &gfx::color(0x090A0C, if on { 0.92 } else { 0.72 }),
                        None,
                    )?
                };
                fill_round(dc, rect(tx, ty, tx + tw, ty + th), RADIUS_ITEM, &pill);
                icons::draw(
                    dc,
                    Icon::EyeOff,
                    rect(tx + 5.0, ty + 5.0, tx + tw - 5.0, ty + th - 5.0),
                    0xF4F4F6,
                    if on { 1.0 } else { 0.85 },
                );
            }

            // Bottom overlay bar with source title + pop-out icon.
            let bar_h = 24.0;
            let bar_r = rect(px, py + ph - bar_h, px + pw, py + ph);
            unsafe {
                dc.PushAxisAlignedClip(&pr, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                dc.FillRectangle(&bar_r, &badge_bg);
                dc.PopAxisAlignedClip();
            }
            let caption = if title.is_empty() {
                "Your screen"
            } else {
                title.as_str()
            };
            label(
                g,
                dc,
                caption,
                (px + 8.0, py + ph - bar_h, (pw - 32.0).max(1.0), bar_h),
                0xF4F4F6,
            )?;
            let expand_hover = self.voice_hover == Some(VPart::OwnPreview);
            icons::draw(
                dc,
                Icon::Maximize,
                rect(
                    px + pw - 20.0,
                    py + ph - bar_h + 6.0,
                    px + pw - 8.0,
                    py + ph - bar_h + 18.0,
                ),
                0xF4F4F6,
                if expand_hover { 1.0 } else { 0.72 },
            );

            let edge = unsafe {
                dc.CreateSolidColorBrush(
                    &gfx::color(
                        crate::theme::voice_green(),
                        if expand_hover { 0.65 } else { 0.35 },
                    ),
                    None,
                )?
            };
            stroke_round(dc, pr, RADIUS_ITEM, &edge);
        }
        if let Some(notice) = &call.share_notice
            && let Some((_, by, _, _)) = local(VPart::Leave)
        {
            let top = by - 6.0 - self.share_block_h()
                + if call.own_share.is_some() && !self.call_ui.preview_hidden {
                    PREVIEW_H
                } else {
                    0.0
                };
            let l = g.layout(&gfx::wide(notice), &g.formats.direct_note, cw - 24.0)?;
            unsafe {
                dc.PushAxisAlignedClip(
                    &rect(x + 12.0, top, x + cw - 12.0, top + NOTICE_H),
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
            }
            text::draw(dc, &l, x + 12.0, top + 1.0, &g.brushes.muted);
            unsafe {
                dc.PopAxisAlignedClip();
            }
        }
        for (k, (_, name, own, watching)) in call.sharers.iter().enumerate() {
            let Some((bx, by, _, bh)) = local(VPart::Screen(k)) else {
                continue;
            };
            icons::draw(
                dc,
                Icon::ScreenShare,
                rect(
                    x + 12.0,
                    by + (bh - 15.0) / 2.0,
                    x + 27.0,
                    by + (bh + 15.0) / 2.0,
                ),
                crate::theme::voice_green(),
                1.0,
            );
            let who = if *own {
                if call.own_share.as_ref().is_some_and(|(_, audio)| *audio) {
                    "Sharing \u{b7} Audio on".to_owned()
                } else {
                    "You are sharing".to_owned()
                }
            } else {
                format!("{name} is sharing")
            };
            let text_right = if *own && self.call_ui.preview_hidden {
                bx - 34.0
            } else {
                bx
            };
            label(
                g,
                dc,
                &who,
                (x + 34.0, by, (text_right - x - 40.0).max(1.0), bh),
                crate::theme::text(),
            )?;
            if *own
                && self.call_ui.preview_hidden
                && let Some((tx, ty, tw, th)) = local(VPart::TogglePreview)
            {
                let on = self.voice_hover == Some(VPart::TogglePreview);
                let (fill_hex, fill_alpha) = call_button_fill(on);
                fill_round(dc, rect(tx, ty, tx + tw, ty + th), RADIUS, &unsafe {
                    dc.CreateSolidColorBrush(&gfx::color(fill_hex, fill_alpha), None)?
                });
                let (b_hex, b_alpha) = call_tray_border();
                stroke_round(dc, rect(tx, ty, tx + tw, ty + th), RADIUS, &unsafe {
                    dc.CreateSolidColorBrush(&gfx::color(b_hex, b_alpha), None)?
                });
                icons::draw(
                    dc,
                    Icon::Eye,
                    rect(tx + 6.0, ty + 6.0, tx + tw - 6.0, ty + th - 6.0),
                    crate::theme::text(),
                    1.0,
                );
            }
            let (caption, primary) = if *own {
                ("Stop sharing", false)
            } else if *watching {
                ("Stop watching", false)
            } else {
                ("Watch", true)
            };
            button(VPart::Screen(k), caption, primary)?;
        }
        if let Some(seconds) = call.share_check
            && let Some((_, sy, _, _)) = local(VPart::StopCheck)
        {
            let top = sy + 38.0 - CHECK_H;
            let r = rect(x + 12.0, top + 2.0, x + cw - 12.0, top + CHECK_H - 2.0);
            fill_round(
                dc,
                r,
                RADIUS_CARD - 4.0,
                &g.solid(crate::theme::surface_raised())?,
            );
            stroke_round(dc, r, RADIUS_CARD - 4.0, &g.brushes.border);
            label(
                g,
                dc,
                "Still sharing your screen?",
                (x + 20.0, top + 8.0, cw - 40.0, 18.0),
                crate::theme::text(),
            )?;
            let detail = format!(
                "Your share stops in {seconds} {} unless you keep it going.",
                if seconds == 1 { "second" } else { "seconds" }
            );
            let l = g.layout(&gfx::wide(&detail), &g.formats.direct_note, cw - 40.0)?;
            unsafe {
                dc.PushAxisAlignedClip(
                    &rect(x + 20.0, top + 26.0, x + cw - 20.0, top + CHECK_H - 40.0),
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
            }
            text::draw(dc, &l, x + 20.0, top + 26.0, &g.brushes.muted);
            unsafe {
                dc.PopAxisAlignedClip();
            }
            button(VPart::StopCheck, "Stop sharing", false)?;
            button(VPart::KeepSharing, "Keep sharing", true)?;
        }
        if let (Some(sharing), Some((bx, by, bw, bh))) = (call.share, local(VPart::Share)) {
            let b = rect(bx, by, bx + bw, by + bh);
            let hover = self.voice_hover == Some(VPart::Share) && (sharing || !call.shares_full);
            let (fill_hex, fill_alpha) = if sharing {
                (crate::theme::voice_green(), if hover { 0.22 } else { 0.16 })
            } else {
                call_button_fill(hover)
            };
            fill_round(dc, b, RADIUS, &unsafe {
                dc.CreateSolidColorBrush(&gfx::color(fill_hex, fill_alpha), None)?
            });
            let (b_hex, b_alpha) = if sharing {
                (crate::theme::voice_green(), 0.3)
            } else {
                call_tray_border()
            };
            stroke_round(dc, b, RADIUS, &unsafe {
                dc.CreateSolidColorBrush(&gfx::color(b_hex, b_alpha), None)?
            });
            icons::draw(
                dc,
                if sharing {
                    Icon::ScreenShareOff
                } else {
                    Icon::ScreenShare
                },
                rect(
                    bx + (bw - 15.0) / 2.0,
                    by + (bh - 15.0) / 2.0,
                    bx + (bw + 15.0) / 2.0,
                    by + (bh + 15.0) / 2.0,
                ),
                if sharing {
                    crate::theme::voice_green()
                } else {
                    crate::theme::text()
                },
                if call.shares_full && !sharing {
                    0.45
                } else {
                    1.0
                },
            );
        }
        Ok(())
    }

    fn draw_call_people(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        let people = self.call_people();
        let Some(live) = &self.live else {
            return Ok(());
        };
        let local = |p| self.voice_rect(p).map(|(x, y, w, h)| (x - RAIL_W, y, w, h));
        let Some((x, y, w, h)) = local(VPart::People) else {
            return Ok(());
        };
        if self.voice_hover == Some(VPart::People) {
            fill_round(dc, rect(x, y, x + w, y + h), RADIUS, &g.brushes.hover);
        }
        for (k, p) in people.iter().take(4).enumerate() {
            face(
                g,
                dc,
                p,
                (x + 4.0 + k as f32 * 24.0, y + 5.0, 24.0, 24.0),
                live.voice
                    .speaking(&p.id, p.muted, std::time::Instant::now()),
            )?;
        }
        let fx = x + 8.0 + people.len().min(4) as f32 * 24.0;
        label(
            g,
            dc,
            if self.call_ui.open { "Hide" } else { "People" },
            (fx, y, w - (fx - x), h),
            crate::theme::text(),
        )?;
        if !self.call_ui.open {
            return Ok(());
        }
        for k in self.call_range() {
            let p = &people[k];
            let Some((x, y, w, h)) = local(VPart::Person(k)) else {
                continue;
            };
            let own = p.id == live.voice.self_id;
            let selected = self.call_audio() == Some(&p.id);
            if selected || self.voice_hover == Some(VPart::Person(k)) {
                fill_round(dc, rect(x, y, x + w, y + h), RADIUS, &g.brushes.hover);
            }
            let speaking = live
                .voice
                .speaking(&p.id, p.muted, std::time::Instant::now());
            face(g, dc, p, (x + 4.0, y + 7.0, 28.0, 28.0), speaking)?;
            let name = if own {
                format!("{} (you)", p.name)
            } else {
                p.name.clone()
            };
            label(
                g,
                dc,
                &name,
                (x + 40.0, y + 2.0, w - 78.0, 20.0),
                if speaking {
                    crate::theme::text()
                } else {
                    crate::theme::text_muted()
                },
            )?;
            let playback = live.voice.playback(&p.id);
            let status = if p.sharing {
                "Sharing their screen"
            } else if !own && playback.muted {
                "Muted for me"
            } else if p.deafened {
                "Deafened"
            } else if p.muted {
                "Mic muted"
            } else if speaking {
                "Speaking"
            } else {
                ""
            };
            label(
                g,
                dc,
                status,
                (x + 40.0, y + 22.0, w - 78.0, 16.0),
                crate::theme::text_muted(),
            )?;
            if !own {
                icons::draw(
                    dc,
                    Icon::Volume,
                    rect(x + w - 26.0, y + 13.0, x + w - 10.0, y + 29.0),
                    if selected {
                        crate::theme::text()
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                );
            }
        }
        for (p, title) in [(VPart::Previous, "Previous"), (VPart::Next, "Next")] {
            if let Some((x, y, w, h)) = local(p) {
                label(
                    g,
                    dc,
                    title,
                    (x + 8.0, y, w - 16.0, h),
                    if self.voice_enabled(p) {
                        crate::theme::text()
                    } else {
                        crate::theme::border()
                    },
                )?;
            }
        }
        if let Some(playback) = self.call_playback() {
            if let Some((x, y, w, _)) = local(VPart::Volume) {
                let name = people
                    .iter()
                    .find(|p| Some(p.id.as_str()) == self.call_audio())
                    .map_or("", |p| p.name.as_str());
                label(g, dc, name, (x, y, w - 44.0, 20.0), crate::theme::text())?;
                label(
                    g,
                    dc,
                    &format!("{}%", playback.gain_percent),
                    (x + w - 40.0, y, 40.0, 20.0),
                    crate::theme::text(),
                )?;
                let left = x + 8.0;
                let knob = left + (w - 16.0) * f32::from(playback.gain_percent) / 200.0;
                fill_round(
                    dc,
                    rect(left, y + 33.0, x + w - 8.0, y + 37.0),
                    2.0,
                    &g.brushes.border,
                );
                fill_round(
                    dc,
                    rect(left, y + 33.0, knob, y + 37.0),
                    2.0,
                    &g.brushes.text,
                );
                fill_round(
                    dc,
                    rect(knob - 6.0, y + 29.0, knob + 6.0, y + 41.0),
                    6.0,
                    &g.brushes.text,
                );
            }
            if let Some((x, y, w, h)) = local(VPart::LocalMute) {
                let check = rect(x, y + 5.0, x + 16.0, y + 21.0);
                stroke_round(dc, check, RADIUS_SMALL, &g.brushes.text);
                if playback.muted {
                    fill_round(
                        dc,
                        rect(x + 4.0, y + 9.0, x + 12.0, y + 17.0),
                        2.0,
                        &g.brushes.text,
                    );
                }
                label(
                    g,
                    dc,
                    "Mute for me",
                    (x + 24.0, y, w - 24.0, h),
                    crate::theme::text(),
                )?;
                label(
                    g,
                    dc,
                    "Only changes what you hear.",
                    (x, y + h, w, 18.0),
                    crate::theme::text_muted(),
                )?;
            }
        }
        Ok(())
    }

    pub fn space_voice(&self, i: usize) -> Option<bool> {
        self.live
            .as_ref()
            .filter(|_| self.c.is_live())?
            .voice_badge(self.ids.spaces.get(i)?)
    }

    pub fn call_people(&self) -> Vec<VoiceOccupant> {
        let Some(live) = self.live.as_ref().filter(|_| self.c.is_live()) else {
            return vec![];
        };
        live.voice
            .state
            .active_channel()
            .map_or_else(Vec::new, |id| live.voice_people(id))
    }

    /// The open controls' identity must still belong to this call, and
    /// must never be your own microphone.
    fn call_audio(&self) -> Option<&str> {
        let live = self.live.as_ref()?;
        let id = self.call_ui.audio.as_deref()?;
        (live.in_voice()
            && id != live.voice.self_id
            && live.voice.participants.iter().any(|p| p.id == id))
        .then_some(id)
    }

    pub fn call_playback(&self) -> Option<caper_client::voice_media::TrackPlayback> {
        Some(self.live.as_ref()?.voice.playback(self.call_audio()?))
    }

    fn call_slots(&self) -> usize {
        if !self.call_ui.open {
            return 0;
        }
        let audio = if self.call_audio().is_some() {
            AUDIO_H
        } else {
            0.0
        };
        let available = self.h
            - self.account_h()
            - self.update_dock_h()
            - HEADER_H
            - 24.0
            - CARD_H
            - PAGE_H
            - self.share_block_h()
            - audio;
        ((available / PERSON_H).floor().clamp(1.0, 4.0) as usize).min(self.call_people().len())
    }

    fn call_range(&self) -> std::ops::Range<usize> {
        let n = self.call_people().len();
        let slots = self.call_slots();
        let start = self.call_ui.start.min(n.saturating_sub(slots));
        start..start + slots
    }

    fn call_extra(&self) -> f32 {
        if !self.call_ui.open {
            return 0.0;
        }
        self.call_slots() as f32 * PERSON_H
            + PAGE_H
            + if self.call_audio().is_some() {
                AUDIO_H
            } else {
                0.0
            }
    }

    pub fn voice_card(&self) -> Option<Card> {
        let live = self.live.as_ref().filter(|_| self.c.is_live())?;
        match live.call_view() {
            Some(call) => Some(Card::Call(Box::new(call))),
            None => live.voice.error.clone().map(Card::Error),
        }
    }

    /// Whether the narrow conversation, rather than Browse's account area,
    /// shows the voice error, as egui, web, Android and Apple do on phones.
    pub fn inline_voice_error(&self) -> bool {
        self.is_narrow()
            && self.chat_shown()
            && self.c.has_conversation()
            && matches!(self.voice_card(), Some(Card::Error(_)))
    }

    /// The inline voice error's height and the gap under it; 0 without one.
    pub fn voice_error_h(&self) -> f32 {
        if self.inline_voice_error() {
            ERROR_H + 6.0
        } else {
            0.0
        }
    }

    /// The card (client DIPs), above the account footer, or a narrow
    /// conversation's voice error above the composer.
    pub fn call_rect(&self) -> Option<Rect> {
        if self.inline_voice_error() {
            let (bx, by, bw, _) = self.box_rect();
            let y = by - self.reply_h() - self.note_h() - self.voice_error_h();
            return Some((bx, y, bw, ERROR_H));
        }
        if !self.navigation_shown() {
            return None;
        }
        let h = match self.voice_card()? {
            Card::Call(_) => CARD_H + self.call_extra() + self.share_block_h(),
            Card::Error(_) => ERROR_H,
        };
        let foot = (if self.foot_shown() {
            self.account_h()
        } else {
            0.0
        }) + self.update_dock_h();
        Some((
            RAIL_W + 8.0,
            self.h - foot - 8.0 - h,
            self.sidebar_w() - 16.0,
            h,
        ))
    }

    /// Joined channel `i`'s Join or Switch, and whether it can join now;
    /// None where you are in voice or joining.
    pub fn join_action(&self, i: usize) -> Option<(bool, bool)> {
        let id = self.ids.channels.get(i)?;
        let live = self.live.as_ref().filter(|_| self.c.is_live())?;
        match live.voice_action(id) {
            VoiceAction::Join { switching, enabled } => Some((switching, enabled)),
            _ => None,
        }
    }

    /// Channel `i`'s Join button (client DIPs), left of its options button.
    pub fn join_rect(&self, i: usize) -> Rect {
        let (x, y, w, h) = self.channel_rect(i);
        (x + w - 58.0, y + (h - 24.0) / 2.0, 24.0, 24.0)
    }

    /// The card's parts, in reading order.
    pub fn voice_parts(&self) -> Vec<VPart> {
        match self.voice_card() {
            None => Vec::new(),
            Some(Card::Call(_)) => {
                let mut parts = vec![VPart::Status, VPart::People];
                if self.call_ui.open {
                    parts.extend(self.call_range().map(VPart::Person));
                    parts.extend([VPart::Previous, VPart::Next]);
                    if self.call_audio().is_some() {
                        parts.extend([VPart::Volume, VPart::LocalMute]);
                    }
                }
                if let Some(Card::Call(call)) = self.voice_card() {
                    if call.own_share.is_some() {
                        // Put TogglePreview before OwnPreview so hit-testing hits the eye button first.
                        parts.push(VPart::TogglePreview);
                        if !self.call_ui.preview_hidden {
                            parts.push(VPart::OwnPreview);
                        }
                    }
                    parts.extend((0..call.sharers.len()).map(VPart::Screen));
                    if call.share_check.is_some() {
                        parts.extend([VPart::StopCheck, VPart::KeepSharing]);
                    }
                    parts.extend([VPart::Mute, VPart::Deafen]);
                    if call.share.is_some() {
                        parts.push(VPart::Share);
                    }
                }
                parts.push(VPart::Leave);
                parts
            }
            Some(Card::Error(_)) => vec![VPart::Status, VPart::Dismiss],
        }
    }

    pub fn voice_rect(&self, p: VPart) -> Option<Rect> {
        if let VPart::Join(i) = p {
            return self
                .join_action(i)
                .filter(|_| self.navigation_shown())
                .map(|_| self.join_rect(i));
        }
        let card = self.voice_card()?;
        let call = matches!(card, Card::Call(_));
        let (sharers, own_index, notice, check, share, own_share) = match &card {
            Card::Call(c) => (
                c.sharers.len(),
                c.sharers.iter().position(|(_, _, own, _)| *own),
                c.share_notice.is_some(),
                c.share_check.is_some(),
                c.share.is_some(),
                c.own_share.is_some(),
            ),
            Card::Error(_) => (0, None, false, false, false, false),
        };
        let (x, y, w, h) = self.call_rect()?;
        let row = y + h - 44.0;
        // Shares sit just above the deck, under the people and their audio.
        let block = row - 6.0 - self.share_block_h();
        let preview_h = if own_share && !self.call_ui.preview_hidden {
            PREVIEW_H
        } else {
            0.0
        };
        let shares_top = block + preview_h + if notice { NOTICE_H } else { 0.0 };
        let check_top = shares_top + sharers as f32 * SHARE_H;
        // The deck: a wide Mute, then 36px Deafen, Share and Leave.
        let small = if share { 3.0 } else { 2.0 };
        Some(match p {
            VPart::Status if call => (x + 12.0, y + 10.0, w - 24.0, 40.0),
            VPart::Status => (x + 12.0, y + 10.0, w - 56.0, h - 20.0),
            VPart::People => (x + 12.0, y + 50.0, w - 24.0, 34.0),
            VPart::Person(k) if self.call_ui.open && self.call_range().contains(&k) => (
                x + 12.0,
                y + 86.0 + (k - self.call_range().start) as f32 * PERSON_H,
                w - 24.0,
                PERSON_H,
            ),
            VPart::Previous | VPart::Next if self.call_ui.open => (
                x + 12.0
                    + if p == VPart::Next {
                        (w - 24.0) / 2.0
                    } else {
                        0.0
                    },
                y + 86.0 + self.call_slots() as f32 * PERSON_H,
                (w - 24.0) / 2.0,
                PAGE_H,
            ),
            VPart::Volume if self.call_audio().is_some() => {
                (x + 16.0, block + 6.0 - AUDIO_H + 4.0, w - 32.0, 48.0)
            }
            VPart::LocalMute if self.call_audio().is_some() => {
                (x + 16.0, block + 6.0 - 48.0, w - 32.0, 26.0)
            }
            VPart::OwnPreview if own_share && !self.call_ui.preview_hidden => {
                (x + 12.0, block + 2.0, w - 24.0, PREVIEW_H - 8.0)
            }
            VPart::TogglePreview if own_share && !self.call_ui.preview_hidden => {
                (x + w - 12.0 - 30.0, block + 8.0, 24.0, 24.0)
            }
            VPart::TogglePreview if own_share && self.call_ui.preview_hidden => {
                let row_y = shares_top + own_index.unwrap_or(0) as f32 * SHARE_H + 3.0;
                (x + w - 12.0 - 96.0 - 6.0 - 28.0, row_y, 28.0, 28.0)
            }
            VPart::Screen(k) if k < sharers => (
                x + w - 12.0 - 96.0,
                shares_top + k as f32 * SHARE_H + 3.0,
                96.0,
                28.0,
            ),
            VPart::StopCheck if check => {
                (x + 20.0, check_top + CHECK_H - 38.0, (w - 46.0) / 2.0, 30.0)
            }
            VPart::KeepSharing if check => (
                x + 26.0 + (w - 46.0) / 2.0,
                check_top + CHECK_H - 38.0,
                (w - 46.0) / 2.0,
                30.0,
            ),
            VPart::Mute => (
                x + 12.0,
                row,
                (w - 24.0 - small * 36.0 - small * 6.0).max(56.0),
                32.0,
            ),
            VPart::Deafen => (x + w - 12.0 - small * 42.0 + 6.0, row, 36.0, 32.0),
            VPart::Share if share => (x + w - 12.0 - 36.0 - 6.0 - 36.0, row, 36.0, 32.0),
            VPart::Leave => (x + w - 12.0 - 36.0, row, 36.0, 32.0),
            VPart::Dismiss => (x + w - 40.0, y + (h - 28.0) / 2.0, 28.0, 28.0),
            _ => return None,
        })
    }

    /// The control under (x, y): a hovered row's Join, or a card button.
    pub fn voice_at(&self, x: f32, y: f32) -> Option<VPart> {
        if let Some(card) = self.call_rect()
            && contains(card, x, y)
        {
            return self.voice_parts().into_iter().find(|&p| {
                p != VPart::Status && self.voice_rect(p).is_some_and(|r| contains(r, x, y))
            });
        }
        if !self.navigation_shown() {
            return None;
        }
        (0..self.c.channels.len())
            .find(|&i| contains(self.join_rect(i), x, y) && self.join_action(i).is_some())
            .map(VPart::Join)
    }

    /// Whether the pointer is on the card (which covers what is under it).
    pub fn on_call(&self, x: f32, y: f32) -> bool {
        self.call_rect().is_some_and(|r| contains(r, x, y))
    }

    pub fn voice_enabled(&self, p: VPart) -> bool {
        match p {
            VPart::Join(i) => self.join_action(i).is_some_and(|(_, on)| on),
            VPart::Person(k) => self
                .call_people()
                .get(k)
                .is_some_and(|p| self.live.as_ref().is_some_and(|l| p.id != l.voice.self_id)),
            VPart::Volume | VPart::LocalMute => self.call_audio().is_some(),
            VPart::Share => matches!(
                self.voice_card(),
                Some(Card::Call(call)) if call.share == Some(true) || !call.shares_full
            ),
            VPart::Previous => self.call_range().start > 0,
            VPart::Next => self.call_range().end < self.call_people().len(),
            // Without Speak the microphone stays muted.
            VPart::Mute => !self.live.as_ref().is_some_and(|l| l.speech_denied()),
            _ => true,
        }
    }

    /// A part's accessible name, as egui's labels word it.
    pub fn voice_name(&self, p: VPart) -> String {
        let card = self.voice_card();
        let call = match &card {
            Some(Card::Call(call)) => Some(call),
            _ => None,
        };
        match p {
            VPart::Join(i) => {
                let name = self.c.channels.get(i).map_or("", |c| c.name.as_str());
                match self.join_action(i) {
                    Some((true, _)) => format!("Switch voice to #{name}"),
                    _ => format!("Join voice in #{name}"),
                }
            }
            VPart::Status => match &card {
                Some(Card::Call(call)) => {
                    let mut s = format!("Your call in {} \u{b7} {}", call.channel, call.space);
                    if let Some(status) = call.status.or(call.ring) {
                        s += &format!(", {status}");
                    }
                    if let Some(timer) = &call.timer {
                        s += &format!(", {timer}");
                    }
                    if !call.names.is_empty() {
                        s += &format!(", {}", call.names);
                    }
                    s
                }
                Some(Card::Error(e)) => e.clone(),
                None => String::new(),
            },
            VPart::Mute if call.is_some_and(|c| c.muted) => "Unmute microphone".into(),
            VPart::Mute => "Mute microphone".into(),
            VPart::Deafen if call.is_some_and(|c| c.deafened) => "Undeafen audio".into(),
            VPart::Deafen => "Deafen audio".into(),
            VPart::Leave => "Disconnect".into(),
            VPart::Dismiss => "Dismiss voice error".into(),
            VPart::People => format!(
                "{} call participants",
                if self.call_ui.open { "Hide" } else { "Show" }
            ),
            VPart::Person(k) => self.call_people().get(k).map_or_else(String::new, |p| {
                let live = self.live.as_ref().unwrap();
                let speaking = live
                    .voice
                    .speaking(&p.id, p.muted, std::time::Instant::now());
                let local = live.voice.playback(&p.id).muted;
                format!(
                    "{}{}, {}{}{}{}",
                    p.name,
                    if p.id == live.voice.self_id {
                        " (you)"
                    } else {
                        " audio controls"
                    },
                    if speaking { "speaking" } else { "not speaking" },
                    if p.muted { ", microphone muted" } else { "" },
                    if p.deafened { ", deafened" } else { "" },
                    if local { ", muted for me" } else { "" }
                )
            }),
            VPart::Volume | VPart::LocalMute => {
                let name = self
                    .call_people()
                    .into_iter()
                    .find(|p| Some(p.id.as_str()) == self.call_audio())
                    .map_or_else(String::new, |p| p.name);
                format!(
                    "{}: {name}",
                    if p == VPart::Volume {
                        "User volume"
                    } else {
                        "Mute for me"
                    }
                )
            }
            VPart::Previous => "Previous call participants".into(),
            VPart::Next => "Next call participants".into(),
            VPart::Share => match call {
                Some(c) if c.share == Some(true) => "Stop sharing your screen".into(),
                Some(c) if c.shares_full => c.share_tooltip.clone(),
                _ => "Share your screen".into(),
            },
            VPart::OwnPreview => "Open larger preview of your shared screen".into(),
            VPart::TogglePreview => {
                if self.call_ui.preview_hidden {
                    "Show screen share preview".into()
                } else {
                    "Hide screen share preview".into()
                }
            }
            VPart::Screen(k) => call.and_then(|c| c.sharers.get(k)).map_or_else(
                String::new,
                |(_, name, own, watching)| {
                    if *own {
                        "Stop sharing".into()
                    } else if *watching {
                        format!("Stop watching {name}\u{2019}s screen")
                    } else {
                        format!("Watch {name}\u{2019}s screen")
                    }
                },
            ),
            VPart::KeepSharing => "Keep sharing".into(),
            VPart::StopCheck => "Stop sharing".into(),
        }
    }

    pub fn voice_activate(&mut self, p: VPart) {
        if !self.voice_enabled(p) {
            return;
        }
        match p {
            VPart::People => {
                self.call_ui.open = !self.call_ui.open;
                if !self.call_ui.open {
                    self.call_ui.audio = None;
                }
            }
            VPart::Person(k) => {
                if let Some(person) = self.call_people().get(k) {
                    self.call_ui.audio = (self.call_ui.audio.as_deref() != Some(&person.id))
                        .then(|| person.id.clone());
                }
            }
            VPart::Previous => {
                self.call_ui.start = self.call_range().start.saturating_sub(self.call_slots())
            }
            VPart::Next => self.call_ui.start = self.call_range().end,
            VPart::LocalMute => {
                if let (Some(id), Some(playback)) =
                    (self.call_audio().map(str::to_owned), self.call_playback())
                {
                    self.live.as_mut().unwrap().participant_playback(
                        &id,
                        playback.gain_percent,
                        !playback.muted,
                    );
                }
            }
            VPart::OwnPreview => {
                self.call_ui.preview_popout = true;
                self.sync_screen_views();
                return;
            }
            VPart::TogglePreview => {
                self.call_ui.preview_hidden = !self.call_ui.preview_hidden;
                self.voice_changed();
                return;
            }
            _ => {}
        }
        let id = match p {
            VPart::Join(i) => self.ids.channels.get(i).cloned(),
            _ => None,
        };
        if p == VPart::Share && self.live.as_ref().is_some_and(|l| l.voice.share.is_none()) {
            self.open_share_picker();
            return;
        }
        let Some(live) = &mut self.live else { return };
        match p {
            VPart::Join(_) => {
                if let Some(id) = id {
                    live.join_voice(&id);
                }
            }
            VPart::Mute => live.toggle_mute(),
            VPart::Deafen => live.toggle_deafen(),
            VPart::Share if live.voice.share.is_some() => live.voice.stop_sharing(),
            VPart::Screen(k) => {
                let sharer = live.voice.sharers().get(k).map(|p| p.id.clone());
                if let Some(id) = sharer {
                    if id == live.voice.self_id {
                        live.voice.stop_sharing();
                    } else if live.voice.watching.contains(&id) {
                        live.voice.unwatch(&id);
                    } else {
                        live.voice.watch(&id);
                    }
                }
            }
            VPart::KeepSharing => live.voice.keep_sharing(),
            VPart::StopCheck => live.voice.stop_sharing(),
            VPart::Leave => live.leave_voice(),
            VPart::Dismiss => live.dismiss_voice_error(),
            _ => {}
        }
        self.voice_changed();
    }

    /// Voice changed: the sidebar redraws, and the call's timer runs only
    /// while a call is under way.
    pub fn voice_changed(&mut self) {
        let dragging = self.call_ui.dragging;
        let generation = self
            .live
            .as_ref()
            .filter(|l| l.in_voice())
            .map(|l| l.voice.state.generation);
        if generation != self.call_ui.generation {
            self.call_ui = People {
                generation,
                ..Default::default()
            };
        }
        if self.live.as_ref().is_none_or(|l| l.voice.share.is_none()) {
            self.call_ui.preview_bitmap = None;
            self.call_ui.preview_popout = false;
        }
        if self.call_audio().is_none() {
            self.call_ui.audio = None;
            self.call_ui.dragging = false;
        }
        if dragging && !self.call_ui.dragging {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        if self
            .call_ui
            .focus
            .is_some_and(|p| !self.voice_parts().contains(&p))
        {
            self.call_ui.focus = match self.voice_card() {
                Some(Card::Call(_)) => Some(VPart::People),
                Some(Card::Error(_)) => Some(VPart::Dismiss),
                None => None,
            };
            self.events |= EV_FOCUS;
        }
        self.dirty.sidebar = true;
        self.dirty.rail = true;
        self.dirty.narrow = true;
        self.dirty.header = true;
        // A device chevron's menu lists the devices just found.
        self.dirty.settings |= self.account_menu.is_some();
        self.events |= EV_ROWS;
        self.need = true;
        self.arm_call_timer();
        self.sync_screen_views();
        self.audio_changed();
        // The tray icon's tooltip says whether a call is going on.
        self.sync_tray();
        // A muted voice channel Hide muted channels kept for the call goes.
        self.relist_channels();
    }

    /// The call's levels and clock tick only while a call is under way and
    /// the window is not minimized; restoring the window re-arms it.
    pub fn arm_call_timer(&self) {
        let calling = self.live.as_ref().is_some_and(|l| l.in_voice());
        unsafe {
            if calling && !IsIconic(self.hwnd).as_bool() {
                SetTimer(Some(self.hwnd), TIMER_CALL, 80, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_CALL);
            }
        }
    }

    /// The 80 ms step: the sidebar redraws only when the card's clock or
    /// connection state, who is lit, or your live share preview frame changed.
    pub fn call_tick(&mut self) {
        let now = std::time::Instant::now();
        let speaking = self.live.as_ref().map_or_else(Vec::new, |live| {
            self.call_people()
                .iter()
                .map(|p| live.voice.speaking(&p.id, p.muted, now))
                .collect()
        });
        let mut preview_updated = false;
        if let Some(live) = &self.live {
            if live.voice.share.is_some()
                && !self.call_ui.preview_hidden
                && let Some(frame) = live.voice.own_screen_frame()
            {
                let prev_seq = self.call_ui.preview_bitmap.as_ref().map(|(seq, ..)| *seq);
                if prev_seq != Some(frame.sequence)
                    && let Some(bmp) = crate::share_picker::bgra_bitmap(
                        &self.g.dc,
                        frame.width,
                        frame.height,
                        &frame.pixels,
                    )
                {
                    self.call_ui.preview_bitmap =
                        Some((frame.sequence, frame.width, frame.height, bmp));
                    preview_updated = true;
                }
            } else if live.voice.share.is_none() && self.call_ui.preview_bitmap.is_some() {
                self.call_ui.preview_bitmap = None;
                preview_updated = true;
            }
        }
        self.sync_screen_views();
        let shown = Some((self.voice_card(), speaking));
        if shown != self.call_ui.shown || preview_updated {
            self.call_ui.shown = shown;
            self.dirty.sidebar = true;
            self.need = true;
        }
    }

    /// The card's share block: your live preview, a notice, a row per sharer,
    /// and \u{201c}Still sharing?\u{201d}; 0 without any.
    fn share_block_h(&self) -> f32 {
        match self.voice_card() {
            Some(Card::Call(call)) => {
                (if call.own_share.is_some() && !self.call_ui.preview_hidden {
                    PREVIEW_H
                } else {
                    0.0
                }) + if call.share_notice.is_some() {
                    NOTICE_H
                } else {
                    0.0
                } + call.sharers.len() as f32 * SHARE_H
                    + if call.share_check.is_some() {
                        CHECK_H
                    } else {
                        0.0
                    }
            }
            _ => 0.0,
        }
    }

    /// One viewer window per watched share (plus an optional pop-out preview
    /// of your own share): a viewer the person closed stops watching, and one
    /// whose share is no longer watched closes.
    fn sync_screen_views(&mut self) {
        let Some(live) = self.live.as_mut() else {
            self.screen_views.clear();
            self.own_screen_view = None;
            return;
        };
        if let Some(view) = &self.own_screen_view
            && view.closed()
        {
            self.own_screen_view = None;
            self.call_ui.preview_popout = false;
        }
        if live.voice.share.is_none() || !self.call_ui.preview_popout {
            self.own_screen_view = None;
        } else if self.own_screen_view.is_none()
            && let (Some(share), Some(control)) =
                (live.voice.share.as_ref(), live.voice.screen_control())
        {
            match crate::screen_view::Viewer::open_self(self.hwnd, control, &share.title) {
                Ok(view) => self.own_screen_view = Some(view),
                Err(_) => self.call_ui.preview_popout = false,
            }
        }
        for view in &self.screen_views {
            if view.closed() {
                live.voice.unwatch(&view.participant);
            }
        }
        let watching = live.voice.watching.clone();
        self.screen_views
            .retain(|view| !view.closed() && watching.contains(&view.participant));
        for id in watching {
            if self.screen_views.iter().any(|view| view.participant == id) {
                continue;
            }
            let name = live
                .voice
                .participants
                .iter()
                .find(|p| p.id == id)
                .map_or_else(String::new, |p| p.name.clone());
            let Some(control) = live.voice.screen_control() else {
                continue;
            };
            match crate::screen_view::Viewer::open(self.hwnd, control, &id, &name) {
                Ok(view) => self.screen_views.push(view),
                Err(_) => live.voice.unwatch(&id),
            }
        }
    }

    /// The screens and windows this computer can share, for the picker.
    pub fn share_choices(&self) -> Vec<ShareChoice> {
        self.live
            .as_ref()
            .filter(|live| live.can_share_screen() && live.voice.share.is_none())
            .map_or_else(Vec::new, |live| live.voice.share_choices())
    }

    /// Shares what the picker chose, or says nothing can be shared.
    pub fn share_screen(&mut self, choice: Option<(ShareSource, String, bool)>, none: bool) {
        if let Some(live) = self.live.as_mut() {
            match choice {
                Some((source, title, audio)) => live.voice.share_screen(source, title, audio),
                None if none => {
                    live.voice.share_notice =
                        Some("This computer can\u{2019}t share its screen.".into());
                }
                None => {}
            }
        }
        self.voice_changed();
    }

    /// Tracks the pointer over voice's controls; nearing a Join prepares
    /// that join, as web does.
    pub fn track_voice_hover(&mut self) {
        let hover = self.pointer.and_then(|(x, y)| self.voice_at(x, y));
        if hover == self.voice_hover {
            return;
        }
        self.voice_hover = hover;
        self.dirty.sidebar = true;
        self.dirty.narrow |= self.inline_voice_error();
        self.need = true;
        if let Some(VPart::Join(i)) = hover
            && let Some(id) = self.ids.channels.get(i).cloned()
            && let Some(live) = &mut self.live
        {
            live.prepare_voice(&id);
        }
    }

    /// Draws the card on a surface whose left edge is `left` client DIPs:
    /// the sidebar, or the narrow layer for an inline error.
    pub fn draw_call(&self, g: &Gfx, dc: &ID2D1DeviceContext, left: f32) -> Result<()> {
        let (Some(card), Some((cx, cy, cw, ch))) = (self.voice_card(), self.call_rect()) else {
            return Ok(());
        };
        let x = cx - left;
        let r = rect(x, cy, x + cw, cy + ch);
        let local = |p: VPart| {
            self.voice_rect(p)
                .map(|(px, py, pw, ph)| (px - left, py, pw, ph))
        };
        match card {
            Card::Error(e) => {
                fill_round(dc, r, RADIUS_CARD, &g.brushes.surface);
                stroke_round(dc, r, RADIUS_CARD, &g.brushes.border);
                if let Some((tx, ty, tw, _)) = local(VPart::Status) {
                    let l = g.layout(&gfx::wide(&e), &g.formats.direct_note, tw)?;
                    let m = gfx::metrics(&l);
                    text::draw(
                        dc,
                        &l,
                        tx,
                        ty.max(cy + (ch - m.height) / 2.0),
                        &g.brushes.error,
                    );
                }
                if let Some((bx, by, bw, bh)) = local(VPart::Dismiss) {
                    let on = self.voice_hover == Some(VPart::Dismiss);
                    if on {
                        fill_round(dc, rect(bx, by, bx + bw, by + bh), RADIUS, &g.brushes.hover);
                    }
                    icons::draw(
                        dc,
                        Icon::Close,
                        rect(bx + 6.0, by + 6.0, bx + bw - 6.0, by + bh - 6.0),
                        if on {
                            crate::theme::text()
                        } else {
                            crate::theme::text_muted()
                        },
                        1.0,
                    );
                }
            }
            Card::Call(call) => {
                let pending = call.status.is_some();
                fill_round(dc, r, RADIUS_CARD, &g.solid(live_card())?);
                // Ambient top wash (emerald when connected, amber while pending).
                let (wash_hex, wash_alpha) = live_card_wash(pending);
                let stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: gfx::color(wash_hex, wash_alpha),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.58,
                        color: gfx::color(wash_hex, 0.0),
                    },
                ];
                let collection = unsafe {
                    ID2D1RenderTarget::CreateGradientStopCollection(
                        dc,
                        &stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    )?
                };
                let wash = unsafe {
                    dc.CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: Vector2 {
                                X: x + cw * 0.1,
                                Y: cy,
                            },
                            endPoint: Vector2 {
                                X: x + cw * 0.55,
                                Y: cy + ch * 0.6,
                            },
                        },
                        None,
                        &collection,
                    )?
                };
                // fill_round takes only a solid brush.
                unsafe {
                    dc.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: r,
                            radiusX: RADIUS_CARD,
                            radiusY: RADIUS_CARD,
                        },
                        &wash,
                    )
                };

                // Recessed bottom control deck.
                let deck_y = cy + ch - 48.0;
                let (tray_hex, tray_alpha) = call_tray_fill();
                let tray_brush =
                    unsafe { dc.CreateSolidColorBrush(&gfx::color(tray_hex, tray_alpha), None)? };
                let (tb_hex, tb_alpha) = call_tray_border();
                let tray_border =
                    unsafe { dc.CreateSolidColorBrush(&gfx::color(tb_hex, tb_alpha), None)? };
                unsafe {
                    dc.PushAxisAlignedClip(
                        &rect(x + 1.0, deck_y, x + cw - 1.0, cy + ch - 1.0),
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                }
                fill_round(dc, r, RADIUS_CARD, &tray_brush);
                unsafe {
                    dc.PopAxisAlignedClip();
                    dc.FillRectangle(
                        &rect(x + 1.0, deck_y, x + cw - 1.0, deck_y + 1.0),
                        &tray_border,
                    );
                }

                let (border_hex, border_alpha) = live_card_border(pending);
                let border_brush = unsafe {
                    dc.CreateSolidColorBrush(&gfx::color(border_hex, border_alpha), None)?
                };
                stroke_round(dc, r, RADIUS_CARD, &border_brush);

                let Some((tx, ty, tw, _)) = local(VPart::Status) else {
                    return Ok(());
                };
                // Glowing live dot, #channel, and quiet top-right timer or pending state.
                let dot_color = if pending {
                    VOICE_AMBER
                } else {
                    crate::theme::voice_green()
                };
                unsafe {
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 {
                                X: tx + 4.0,
                                Y: ty + 10.0,
                            },
                            radiusX: 3.5,
                            radiusY: 3.5,
                        },
                        &g.solid(dot_color)?,
                    );
                }
                let (state, tone, tone_alpha) = match (call.status, call.ring, &call.timer) {
                    (Some(s), _, _) => (s.to_owned(), VOICE_AMBER, 1.0),
                    // Nobody picked up: quiet, not live.
                    (None, Some(r @ caper_client::voice::NO_ANSWER), _) => {
                        (r.to_owned(), crate::theme::text_muted(), 1.0)
                    }
                    (None, Some(r), _) => (r.to_owned(), crate::theme::voice_green(), 1.0),
                    (None, None, Some(t)) => (t.clone(), crate::theme::voice_green(), 0.78),
                    (None, None, None) => (String::new(), crate::theme::voice_green(), 0.78),
                };
                let sl = g.layout(&gfx::wide(&state), &g.formats.direct_note, 1e6)?;
                let sw = gfx::metrics(&sl).widthIncludingTrailingWhitespace;
                let state_brush =
                    unsafe { dc.CreateSolidColorBrush(&gfx::color(tone, tone_alpha), None)? };
                text::draw(dc, &sl, tx + tw - sw, ty + 2.0, &state_brush);
                let name = call.channel.clone();
                let nl = g.layout(
                    &gfx::wide(&name),
                    &g.formats.direct_unread,
                    (tw - 16.0 - sw - 8.0).max(1.0),
                )?;
                unsafe { nl.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
                crate::emoji::apply(&nl, &name, 13.0, 1.0)?;
                text::draw(dc, &nl, tx + 16.0, ty + 1.0, &g.brushes.text);
                // Space context & participant faces.
                let people = match call.count {
                    0 => call.space.clone(),
                    1 => format!("{} \u{b7} 1 person", call.space),
                    n => format!("{} \u{b7} {n} people", call.space),
                };
                let pl = g.layout(&gfx::wide(&people), &g.formats.direct_note, tw)?;
                unsafe { pl.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
                text::draw(dc, &pl, tx, ty + 22.0, &g.brushes.muted);
                self.draw_call_people(g, dc)?;
                self.draw_shares(g, dc, &call, x, cw, left)?;

                for (p, icon, on, caption) in [
                    (
                        VPart::Mute,
                        if call.muted { Icon::MicOff } else { Icon::Mic },
                        call.muted,
                        Some(if call.muted { "Muted" } else { "Mute" }),
                    ),
                    (
                        VPart::Deafen,
                        if call.deafened {
                            Icon::VolumeX
                        } else {
                            Icon::Headphones
                        },
                        call.deafened,
                        None,
                    ),
                ] {
                    let Some((bx, by, bw, bh)) = local(p) else {
                        continue;
                    };
                    let b = rect(bx, by, bx + bw, by + bh);
                    let hover = self.voice_hover == Some(p);
                    let (fill_hex, fill_alpha) = if on {
                        (0xEB5265, if hover { 0.22 } else { 0.16 })
                    } else {
                        call_button_fill(hover)
                    };
                    let fill = unsafe {
                        dc.CreateSolidColorBrush(&gfx::color(fill_hex, fill_alpha), None)?
                    };
                    let (b_hex, b_alpha) = if on {
                        (0xEB5265, 0.26)
                    } else {
                        call_tray_border()
                    };
                    let btn_border =
                        unsafe { dc.CreateSolidColorBrush(&gfx::color(b_hex, b_alpha), None)? };
                    fill_round(dc, b, RADIUS, &fill);
                    stroke_round(dc, b, RADIUS, &btn_border);
                    let fg = if on { LEAVE_ICON } else { crate::theme::text() };
                    if let Some(label_text) = caption {
                        let ll = g.layout(&gfx::wide(label_text), &g.formats.direct_note, bw)?;
                        let lm = gfx::metrics(&ll);
                        let content_w = 15.0 + 6.0 + lm.widthIncludingTrailingWhitespace;
                        let start_x = bx + ((bw - content_w) / 2.0).max(8.0);
                        icons::draw(
                            dc,
                            icon,
                            rect(
                                start_x,
                                by + (bh - 15.0) / 2.0,
                                start_x + 15.0,
                                by + (bh + 15.0) / 2.0,
                            ),
                            fg,
                            1.0,
                        );
                        text::draw(
                            dc,
                            &ll,
                            start_x + 21.0,
                            by + (bh - lm.height) / 2.0,
                            &g.solid(fg)?,
                        );
                    } else {
                        icons::draw(
                            dc,
                            icon,
                            rect(
                                bx + (bw - 15.0) / 2.0,
                                by + (bh - 15.0) / 2.0,
                                bx + (bw + 15.0) / 2.0,
                                by + (bh + 15.0) / 2.0,
                            ),
                            fg,
                            1.0,
                        );
                    }
                }
                if let Some((bx, by, bw, bh)) = local(VPart::Leave) {
                    let b = rect(bx, by, bx + bw, by + bh);
                    let hover = self.voice_hover == Some(VPart::Leave);
                    let fill = unsafe {
                        dc.CreateSolidColorBrush(
                            &if hover {
                                gfx::color(LEAVE_HOVER, 1.0)
                            } else {
                                gfx::color(0xEB5265, 0.14)
                            },
                            None,
                        )?
                    };
                    let leave_border = unsafe {
                        dc.CreateSolidColorBrush(
                            &if hover {
                                gfx::color(LEAVE_HOVER, 1.0)
                            } else {
                                gfx::color(0xEB5265, 0.22)
                            },
                            None,
                        )?
                    };
                    fill_round(dc, b, RADIUS, &fill);
                    stroke_round(dc, b, RADIUS, &leave_border);
                    icons::draw(
                        dc,
                        Icon::PhoneOff,
                        rect(
                            bx + (bw - 15.0) / 2.0,
                            by + (bh - 15.0) / 2.0,
                            bx + (bw + 15.0) / 2.0,
                            by + (bh + 15.0) / 2.0,
                        ),
                        if hover { 0xFFFFFF } else { LEAVE_ICON },
                        1.0,
                    );
                }
            }
        }
        if let Some(p) = self.call_ui.focus
            && !self.composer.focused
            && !self.thread.as_ref().is_some_and(|t| t.composer.focused)
            && let Some((x, y, w, h)) = local(p)
        {
            stroke_round(dc, rect(x, y, x + w, y + h), RADIUS, &g.brushes.terracotta);
        }
        Ok(())
    }
}
