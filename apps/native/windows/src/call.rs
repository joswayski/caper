//! Voice calls. A quiet channel's row offers Join (Switch, from a call
//! elsewhere) while it is hovered; a live channel becomes one card: its row
//! with the session's shared timer, then faces, who is there and Join. Your
//! own call's card opens into everyone's list, where a person's row opens
//! their volume (yours: Input and Output) as Fill bars. Above the account
//! footer, a slim row names your call with Share and Leave while its card is
//! listed; otherwise a drawer says where it is, its state and running time,
//! and who is in it (opening the same list). A failed join or call shows its
//! error there instead, with a dismiss button. The shared
//! `caper_client::voice::Voice`, kept in `Live`, runs the call.
mod layout;

use crate::avatars::{self, Face};
use crate::fill_bar::{self, value};
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::live::{CallView, VoiceAction};
use crate::overlay::Rect;
use crate::theme::*;
use crate::{App, EV_FOCUS, EV_ROWS, text};
use caper_client::model::VoiceOccupant;
use caper_client::voice_media::screen_share::{ShareChoice, ShareSource};
use windows::Win32::Foundation::{LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;
use windows_numerics::Vector2;

/// Redraws levels and their 180ms speaking release while in a call.
pub const TIMER_CALL: usize = 12;
/// Steps the live channels' session timers once a second while one shows.
pub const TIMER_ROOMS: usize = 67;
const HEADER_H_FIXED: f32 = 50.0;
/// The slim row naming your call while its card is listed above.
const SLIM_H: f32 = 38.0;
/// Share and Leave beside your call's name.
const HEADER_BTN: f32 = 26.0;
const PEOPLE_ROW_H: f32 = 32.0;
const NARROW_DECK_H: f32 = 42.0;
/// The most people a card's list shows before Previous and Next.
const CARD_SLOTS: usize = 8;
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

fn join_pill_w(switching: bool) -> f32 {
    if switching { 54.0 } else { 44.0 }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VPart {
    /// Joined channel `i`'s Join or Switch.
    Join(usize),
    /// The card's text: the call, or the error.
    Status,
    /// Your call's name in the dock: opens its chat.
    Open,
    Mute,
    Deafen,
    Leave,
    Dismiss,
    People,
    Person(usize),
    Volume,
    LocalMute,
    /// Your own row's controls: your microphone's and speakers' volume.
    InputVolume,
    OutputVolume,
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
            Self::Open => 15,
            Self::Screen(k) => 16 + k,
            Self::Join(i) => 32 + i,
            Self::Person(i) => i,   // Separate UIA runtime-id group.
            Self::InputVolume => 0, // Separate UIA runtime-id group.
            Self::OutputVolume => 1,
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
    /// Only draw the green focus ring after keyboard navigation, never after pointer clicks.
    pub focus_visible: bool,
    /// The slider following a captured drag.
    dragging: Option<VPart>,
    /// Hide your own local screen-share preview (avoids infinity mirror).
    pub preview_hidden: bool,
    /// Pop-out full-size local preview window is open.
    pub preview_popout: bool,
    /// Cached Direct2D bitmap for the live self-preview in the call card.
    pub(crate) preview_bitmap: Option<(u64, u32, u32, ID2D1Bitmap1)>,
    /// What the last `TIMER_CALL` step showed.
    shown: Option<(Option<Card>, Vec<bool>)>,
    /// Currently armed `TIMER_CALL` period in ms, so `arm_call_timer` skips
    /// redundant `SetTimer`/`KillTimer` syscalls when nothing changed.
    timer_ms: std::cell::Cell<Option<u32>>,
    /// Whether `TIMER_ROOMS` is set.
    room_timer: std::cell::Cell<bool>,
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
        let sign = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        let ellipsis = g
            .dwrite
            .CreateEllipsisTrimmingSign(&g.formats.direct_note)?;
        l.SetTrimming(&sign, &ellipsis)?;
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
        self.focus_voice_inner(p, true);
    }

    fn focus_voice_inner(&mut self, p: VPart, keyboard: bool) {
        self.set_composer_focus(false);
        self.set_thread_focus(false);
        self.set_member_search_focus(false);
        self.set_kb(None);
        self.call_ui.focus = Some(p);
        self.call_ui.focus_visible = keyboard;
        self.events |= EV_FOCUS;
        self.dirty.sidebar = true;
        self.dirty.narrow |= self.browsing() || self.inline_voice_error();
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

    /// Sets a drawer slider: someone's volume, or your own input or output
    /// volume as the Audio test sets them (`done` keeps yours).
    pub fn set_call_slider(&mut self, p: VPart, percent: u16, done: bool) {
        if p == VPart::Volume {
            return self.set_call_volume(percent);
        }
        if !self.call_self_audio() || !matches!(p, VPart::InputVolume | VPart::OutputVolume) {
            return;
        }
        let Some(live) = &mut self.live else { return };
        crate::settings::audio::set_volume(&mut live.voice, p == VPart::InputVolume, percent);
        if done {
            crate::settings::audio::save_preferences(&live.voice.preferences);
        }
        self.voice_changed();
    }

    /// A drawer slider's value, out of 200.
    pub fn call_slider(&self, p: VPart) -> Option<u16> {
        let own = || {
            let live = self.live.as_ref().filter(|_| self.call_self_audio())?;
            Some(&live.voice.preferences)
        };
        match p {
            VPart::Volume => self.call_playback().map(|p| p.gain_percent),
            VPart::InputVolume => own().map(|p| p.input_percent),
            VPart::OutputVolume => own().map(|p| p.master_percent),
            _ => None,
        }
    }

    fn call_scrub(&mut self, p: VPart, px: f32, done: bool) {
        if let Some((x, _, w, _)) = self.voice_rect(p) {
            self.set_call_slider(p, value::at(px, x, w), done);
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
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN => {
                // The drawer, or your call's card in the channel list (a
                // channel's Join is the sidebar's).
                let part = self.voice_at(x, y).filter(|p| !matches!(p, VPart::Join(_)));
                if !self.on_call(x, y) && part.is_none() {
                    self.call_ui.focus = None;
                    self.call_ui.focus_visible = false;
                    return None;
                }
                let left = matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK);
                if let Some(p) = part {
                    self.focus_voice_inner(p, false);
                    let bar = matches!(p, VPart::Volume | VPart::InputVolume | VPart::OutputVolume);
                    if bar && msg == WM_LBUTTONDBLCLK {
                        // A double-click puts a volume back to 100%.
                        self.set_call_slider(p, value::DEFAULT, true);
                    } else if bar && left {
                        self.call_ui.dragging = Some(p);
                        unsafe {
                            SetCapture(self.hwnd);
                        }
                        self.call_scrub(p, x, false);
                    } else if left || matches!(p, VPart::Person(_)) {
                        self.voice_activate(p);
                    }
                }
            }
            WM_MOUSEMOVE if self.call_ui.dragging.is_some() => {
                self.call_scrub(self.call_ui.dragging.unwrap(), x, false)
            }
            WM_LBUTTONUP if self.call_ui.dragging.is_some() => {
                self.call_scrub(self.call_ui.dragging.unwrap(), x, true);
                self.call_ui.dragging = None;
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                // A drag cut short still keeps your own volume.
                if matches!(
                    self.call_ui.dragging.take(),
                    Some(VPart::InputVolume | VPart::OutputVolume)
                ) && let Some(live) = &self.live
                {
                    crate::settings::audio::save_preferences(&live.voice.preferences);
                }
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
                        self.call_ui.focus_visible = false;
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
                            self.call_ui.focus_visible = false;
                            self.set_composer_focus(true);
                        }
                    }
                    VK_LEFT | VK_RIGHT | VK_DOWN | VK_UP | VK_HOME | VK_END
                        if matches!(
                            p,
                            VPart::Volume | VPart::InputVolume | VPart::OutputVolume
                        ) =>
                    {
                        self.call_ui.focus_visible = true;
                        let v = self.call_slider(p)?;
                        let next = value::key(
                            v,
                            match key {
                                VK_HOME => value::Key::Home,
                                VK_END => value::Key::End,
                                VK_LEFT | VK_DOWN => value::Key::Down,
                                _ => value::Key::Up,
                            },
                        );
                        self.set_call_slider(p, next, true);
                    }
                    VK_RETURN | VK_SPACE => {
                        self.call_ui.focus_visible = true;
                        self.voice_activate(p);
                    }
                    _ => return None,
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    /// The drawer's share block and its Share button.
    fn draw_shares(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        call: &CallView,
        x: f32,
        cw: f32,
        left: f32,
        shares_block_y: f32,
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
                fill_round(dc, b, RADIUS, &g.solid_alpha(fill_hex, fill_alpha)?);
                let (b_hex, b_alpha) = call_tray_border();
                stroke_round(dc, b, RADIUS, &g.solid_alpha(b_hex, b_alpha)?);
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
            let card_hover = self.voice_hover == Some(VPart::OwnPreview)
                || self.voice_hover == Some(VPart::TogglePreview);
            fill_round(dc, pr, RADIUS_POPOVER, &g.solid(0x090A0C)?);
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

            // Top-right Hide preview glass button (subtle at rest, crisp on hover).
            if let Some((tx, ty, tw, th)) = local(VPart::TogglePreview) {
                let on = self.voice_hover == Some(VPart::TogglePreview);
                let pill = g.solid_alpha(
                    0x121317,
                    if on {
                        0.92
                    } else if card_hover {
                        0.80
                    } else {
                        0.52
                    },
                )?;
                let pill_edge = g.solid_alpha(0xFFFFFF, if on { 0.18 } else { 0.10 })?;
                let tr = rect(tx, ty, tx + tw, ty + th);
                fill_round(dc, tr, RADIUS_ITEM, &pill);
                stroke_round(dc, tr, RADIUS_ITEM, &pill_edge);
                icons::draw(
                    dc,
                    Icon::EyeOff,
                    rect(tx + 5.0, ty + 5.0, tx + tw - 5.0, ty + th - 5.0),
                    0xF4F4F6,
                    if on {
                        1.0
                    } else if card_hover {
                        0.90
                    } else {
                        0.72
                    },
                );
            }

            // Floating translucent bottom pill: live dot, source title, audio state, pop-out.
            let pill_pad = 6.0;
            let bar_h = 26.0;
            let bar_r = rect(
                px + pill_pad,
                py + ph - pill_pad - bar_h,
                px + pw - pill_pad,
                py + ph - pill_pad,
            );
            let dock_bg = g.solid_alpha(0x121317, if card_hover { 0.90 } else { 0.82 })?;
            let dock_edge = g.solid_alpha(0xFFFFFF, 0.11)?;
            fill_round(dc, bar_r, RADIUS_ITEM, &dock_bg);
            stroke_round(dc, bar_r, RADIUS_ITEM, &dock_edge);

            let dot_y = bar_r.top + (bar_h - 6.0) / 2.0;
            fill_round(
                dc,
                rect(bar_r.left + 8.0, dot_y, bar_r.left + 14.0, dot_y + 6.0),
                3.0,
                &g.solid(crate::theme::voice_green())?,
            );
            let right_icons_w = if *has_audio { 38.0 } else { 22.0 };
            let caption = if title.is_empty() {
                "Your screen"
            } else {
                title.as_str()
            };
            label(
                g,
                dc,
                caption,
                (
                    bar_r.left + 20.0,
                    bar_r.top,
                    (bar_r.right - bar_r.left - 24.0 - right_icons_w).max(1.0),
                    bar_h,
                ),
                0xF4F4F6,
            )?;
            if *has_audio {
                icons::draw(
                    dc,
                    Icon::Volume,
                    rect(
                        bar_r.right - 36.0,
                        bar_r.top + (bar_h - 12.0) / 2.0,
                        bar_r.right - 24.0,
                        bar_r.top + (bar_h + 12.0) / 2.0,
                    ),
                    crate::theme::voice_green(),
                    0.95,
                );
            }
            let expand_hover = self.voice_hover == Some(VPart::OwnPreview);
            icons::draw(
                dc,
                Icon::Maximize,
                rect(
                    bar_r.right - 19.0,
                    bar_r.top + (bar_h - 12.0) / 2.0,
                    bar_r.right - 7.0,
                    bar_r.top + (bar_h + 12.0) / 2.0,
                ),
                0xF4F4F6,
                if expand_hover { 1.0 } else { 0.78 },
            );

            let edge = g.solid_alpha(
                if expand_hover {
                    crate::theme::voice_green()
                } else {
                    0xFFFFFF
                },
                if expand_hover { 0.55 } else { 0.10 },
            )?;
            stroke_round(dc, pr, RADIUS_POPOVER, &edge);
        }
        if let Some(notice) = &call.share_notice {
            let top = shares_block_y
                + if call.own_share.is_some() && !self.call_ui.preview_hidden {
                    PREVIEW_H
                } else {
                    0.0
                };
            let l = g.layout(&gfx::wide(notice), &g.formats.direct_note, cw - 20.0)?;
            unsafe {
                dc.PushAxisAlignedClip(
                    &rect(x + 10.0, top, x + cw - 10.0, top + NOTICE_H),
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
            }
            text::draw(dc, &l, x + 10.0, top + 1.0, &g.brushes.muted);
            unsafe {
                dc.PopAxisAlignedClip();
            }
        }
        if let Some((title, has_audio)) = &call.own_share
            && self.call_ui.preview_hidden
            && let Some((tx, ty, tw, th)) = local(VPart::TogglePreview)
        {
            icons::draw(
                dc,
                Icon::ScreenShare,
                rect(
                    x + 10.0,
                    ty + (th - 15.0) / 2.0,
                    x + 25.0,
                    ty + (th + 15.0) / 2.0,
                ),
                crate::theme::voice_green(),
                1.0,
            );
            let who = if !title.is_empty() {
                format!("Sharing \u{b7} {title}")
            } else if *has_audio {
                "Sharing \u{b7} Sound on".to_owned()
            } else {
                "You are sharing".to_owned()
            };
            label(
                g,
                dc,
                &who,
                (x + 32.0, ty, (tx - 6.0 - (x + 32.0)).max(1.0), th),
                crate::theme::text(),
            )?;
            let on = self.voice_hover == Some(VPart::TogglePreview);
            let (fill_hex, fill_alpha) = call_button_fill(on);
            fill_round(
                dc,
                rect(tx, ty, tx + tw, ty + th),
                RADIUS,
                &g.solid_alpha(fill_hex, fill_alpha)?,
            );
            let (b_hex, b_alpha) = call_tray_border();
            stroke_round(
                dc,
                rect(tx, ty, tx + tw, ty + th),
                RADIUS,
                &g.solid_alpha(b_hex, b_alpha)?,
            );
            icons::draw(
                dc,
                Icon::Eye,
                rect(tx + 6.0, ty + 6.0, tx + tw - 6.0, ty + th - 6.0),
                crate::theme::text(),
                1.0,
            );
        }
        for (k, (_, name, own, watching)) in call.sharers.iter().enumerate() {
            if *own {
                continue;
            }
            let Some((bx, by, _, bh)) = local(VPart::Screen(k)) else {
                continue;
            };
            icons::draw(
                dc,
                Icon::ScreenShare,
                rect(
                    x + 10.0,
                    by + (bh - 15.0) / 2.0,
                    x + 25.0,
                    by + (bh + 15.0) / 2.0,
                ),
                crate::theme::voice_green(),
                1.0,
            );
            let who = format!("{name} is sharing");
            label(
                g,
                dc,
                &who,
                (x + 32.0, by, (bx - x - 38.0).max(1.0), bh),
                crate::theme::text(),
            )?;
            let (caption, primary) = if *watching {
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
            let r = rect(x + 10.0, top + 2.0, x + cw - 10.0, top + CHECK_H - 2.0);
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
                (x + 18.0, top + 8.0, cw - 36.0, 18.0),
                crate::theme::text(),
            )?;
            let detail = format!(
                "Your share stops in {seconds} {} unless you keep it going.",
                if seconds == 1 { "second" } else { "seconds" }
            );
            let l = g.layout(&gfx::wide(&detail), &g.formats.direct_note, cw - 36.0)?;
            unsafe {
                dc.PushAxisAlignedClip(
                    &rect(x + 18.0, top + 26.0, x + cw - 18.0, top + CHECK_H - 40.0),
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
            }
            text::draw(dc, &l, x + 18.0, top + 26.0, &g.brushes.muted);
            unsafe {
                dc.PopAxisAlignedClip();
            }
            button(VPart::StopCheck, "Stop sharing", false)?;
            button(VPart::KeepSharing, "Keep sharing", true)?;
        }
        if let (Some(sharing), Some((bx, by, bw, bh))) = (call.share, local(VPart::Share)) {
            let b = rect(bx, by, bx + bw, by + bh);
            let hover = self.voice_hover == Some(VPart::Share) && (sharing || !call.shares_full);
            if sharing {
                let fill =
                    g.solid_alpha(crate::theme::voice_green(), if hover { 0.20 } else { 0.14 })?;
                fill_round(dc, b, RADIUS_ITEM, &fill);
            } else if hover {
                fill_round(dc, b, RADIUS_ITEM, &g.brushes.hover);
            }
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
                } else if hover {
                    crate::theme::text()
                } else {
                    crate::theme::text_muted()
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

    /// Up to three overlapping faces from `x`, centred on `cy`, then a
    /// \u{201c}+N\u{201d} chip for the rest; returns where they end. Speaking
    /// rings show only for your own call's `channel`.
    fn draw_stack(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        people: &[VoiceOccupant],
        channel: &str,
        x: f32,
        cy: f32,
    ) -> Result<f32> {
        let Some(live) = &self.live else {
            return Ok(x);
        };
        let (shown, more) = layout::faces(people.len());
        let size = layout::FACE;
        let gap = g.solid(crate::theme::surface_sidebar())?;
        let mut end = x;
        for (k, p) in people.iter().take(shown).enumerate() {
            let fx = x + k as f32 * layout::FACE_STEP;
            let fy = cy - size / 2.0;
            if k > 0 {
                // A thin gap of sidebar between overlapping faces.
                fill_round(
                    dc,
                    rect(fx - 1.5, fy - 1.5, fx + size + 1.5, fy + size + 1.5),
                    size * 0.3 + 1.5,
                    &gap,
                );
            }
            face(
                g,
                dc,
                p,
                (fx, fy, size, size),
                live.voice_speaking(channel, p),
            )?;
            end = fx + size;
        }
        if more > 0 {
            let caption = format!("+{more}");
            let l = g.layout(&gfx::wide(&caption), &g.formats.admin_badge, 60.0)?;
            fill_bar::tabular(g, &l, caption.len());
            let m = gfx::metrics(&l);
            let w = (m.widthIncludingTrailingWhitespace + 8.0).max(size);
            let cx = end - 3.0;
            let chip = rect(cx, cy - size / 2.0, cx + w, cy + size / 2.0);
            fill_round(
                dc,
                rect(
                    chip.left - 1.5,
                    chip.top - 1.5,
                    chip.right + 1.5,
                    chip.bottom + 1.5,
                ),
                RADIUS_SMALL + 1.5,
                &gap,
            );
            fill_round(
                dc,
                chip,
                RADIUS_SMALL,
                &g.solid(crate::theme::surface_composer())?,
            );
            text::draw(
                dc,
                &l,
                cx + (w - m.widthIncludingTrailingWhitespace) / 2.0,
                cy - m.height / 2.0,
                &g.brushes.muted,
            );
            end = cx + w;
        }
        Ok(end)
    }

    /// The people list's rows, an open row's Fill bars, paging and the
    /// card's Hide, wherever the list is (your call's card or the drawer),
    /// on a surface whose left edge is `left` client DIPs.
    fn draw_people_list(&self, g: &Gfx, dc: &ID2D1DeviceContext, left: f32) -> Result<()> {
        let spots = self.list_spots();
        let Some(live) = self.live.as_ref().filter(|_| !spots.is_empty()) else {
            return Ok(());
        };
        let people = self.call_list();
        let channel = live.voice.state.active_channel().unwrap_or_default();
        let open = self
            .call_ui
            .audio
            .as_deref()
            .filter(|_| self.call_audio().is_some() || self.call_self_audio());
        for (p, (x, y, w, h)) in spots {
            let x = x - left;
            let hover = self.voice_hover == Some(p);
            match p {
                VPart::Person(k) => {
                    let Some(person) = people.get(k) else {
                        continue;
                    };
                    let own = person.id == live.voice.self_id;
                    if hover || open == Some(person.id.as_str()) {
                        fill_round(dc, rect(x, y, x + w, y + h), RADIUS_ITEM, &g.brushes.hover);
                    }
                    face(
                        g,
                        dc,
                        person,
                        (x + 4.0, y + (h - 18.0) / 2.0, 18.0, 18.0),
                        live.voice_speaking(channel, person),
                    )?;
                    let mut right = x + w - 6.0;
                    let mid = y + h / 2.0;
                    if person.muted {
                        icons::draw(
                            dc,
                            Icon::MicOff,
                            rect(right - 12.0, mid - 6.0, right, mid + 6.0),
                            crate::theme::voice_off(),
                            1.0,
                        );
                        right -= 18.0;
                    }
                    if person.sharing {
                        icons::draw(
                            dc,
                            Icon::ScreenShare,
                            rect(right - 12.0, mid - 6.0, right, mid + 6.0),
                            crate::theme::text_muted(),
                            1.0,
                        );
                        right -= 18.0;
                    }
                    label(
                        g,
                        dc,
                        if own { "You" } else { person.name.as_str() },
                        (x + 29.0, y, (right - x - 33.0).max(1.0), h),
                        crate::theme::text(),
                    )?;
                }
                VPart::Volume | VPart::InputVolume | VPart::OutputVolume => {
                    let Some(v) = self.call_slider(p) else {
                        continue;
                    };
                    let caption = match p {
                        VPart::InputVolume => "Input",
                        VPart::OutputVolume => "Output",
                        _ => "Volume",
                    };
                    let active = self.call_ui.dragging == Some(p)
                        || (self.call_ui.focus_visible && self.call_ui.focus == Some(p));
                    fill_bar::draw(g, dc, (x, y, w, h), caption, v, hover, active, true)?;
                }
                VPart::LocalMute => {
                    let Some(playback) = self.call_playback() else {
                        continue;
                    };
                    let mid = y + h / 2.0;
                    let check = rect(x + 4.0, mid - 7.0, x + 18.0, mid + 7.0);
                    stroke_round(
                        dc,
                        check,
                        RADIUS_SMALL,
                        if hover {
                            &g.brushes.text
                        } else {
                            &g.brushes.muted
                        },
                    );
                    if playback.muted {
                        fill_round(
                            dc,
                            rect(x + 7.5, mid - 3.5, x + 14.5, mid + 3.5),
                            2.0,
                            &g.brushes.text,
                        );
                    }
                    label(
                        g,
                        dc,
                        "Mute for me",
                        (x + 26.0, y, (w - 26.0).max(1.0), h),
                        crate::theme::text(),
                    )?;
                }
                VPart::Previous | VPart::Next => {
                    if hover && self.voice_enabled(p) {
                        fill_round(dc, rect(x, y, x + w, y + h), RADIUS_ITEM, &g.brushes.hover);
                    }
                    label(
                        g,
                        dc,
                        if p == VPart::Next { "Next" } else { "Previous" },
                        (x + 8.0, y, (w - 16.0).max(1.0), h),
                        if self.voice_enabled(p) {
                            crate::theme::text()
                        } else {
                            crate::theme::border()
                        },
                    )?;
                }
                // The card's Hide.
                VPart::People => label(
                    g,
                    dc,
                    "Hide",
                    (x + 4.0, y, (w - 4.0).max(1.0), h),
                    if hover {
                        crate::theme::text()
                    } else {
                        crate::theme::text_muted()
                    },
                )?,
                _ => {}
            }
        }
        Ok(())
    }

    /// The drawer's row of the others in your call (faces and names), which
    /// opens the people list under it, while your call's card isn't listed.
    fn draw_call_people(&self, g: &Gfx, dc: &ID2D1DeviceContext, left: f32) -> Result<()> {
        if !self.show_dock_people() {
            return Ok(());
        }
        let Some(live) = &self.live else {
            return Ok(());
        };
        let Some((x, y, w, h)) = self.voice_rect(VPart::People) else {
            return Ok(());
        };
        let x = x - left;
        if self.voice_hover == Some(VPart::People) {
            fill_round(dc, rect(x, y, x + w, y + h), RADIUS_ITEM, &g.brushes.hover);
        }
        let people = self.call_people();
        let channel = live.voice.state.active_channel().unwrap_or_default();
        let end = self.draw_stack(g, dc, &people, channel, x + 6.0, y + h / 2.0)?;
        let names: Vec<&str> = people.iter().map(|p| p.name.as_str()).collect();
        let fx = end + 8.0;
        label(
            g,
            dc,
            &caper_client::voice::room_names(&names),
            (fx, y, (x + w - 22.0 - fx).max(1.0), h),
            crate::theme::text_muted(),
        )?;
        icons::draw_posed(
            dc,
            Icon::ChevronDown,
            rect(
                x + w - 18.0,
                y + (h - 14.0) / 2.0,
                x + w - 4.0,
                y + (h + 14.0) / 2.0,
            ),
            crate::theme::text_muted(),
            1.0,
            crate::icon_motion::Pose {
                turn: if self.list_open() { 180.0 } else { 0.0 },
                ..Default::default()
            },
            0.5,
        );
        self.draw_people_list(g, dc, left)
    }

    /// Live channel `i`'s card behind its row (sidebar-local DIPs): a faint
    /// wash, or voice green (amber while it connects) for your own call.
    pub fn draw_channel_card_surface(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        i: usize,
    ) -> Result<()> {
        let Some((cx, cy, cw, ch)) = self.channel_card_rect(i) else {
            return Ok(());
        };
        let x = cx - RAIL_W;
        let r = rect(x, cy, x + cw, cy + ch);
        let light = crate::theme::is_light();
        let (wash, border) = match self.card_tone(i) {
            Some(tone) => ((tone, 0.06), (tone, 0.34)),
            None if light => ((0x0F172A, 0.03), (0x0F172A, 0.05)),
            None => ((0xFFFFFF, 0.03), (0xFFFFFF, 0.05)),
        };
        fill_round(dc, r, RADIUS, &g.solid_alpha(wash.0, wash.1)?);
        stroke_round(dc, r, RADIUS, &g.solid_alpha(border.0, border.1)?);
        Ok(())
    }

    /// Your own call's card colour: voice green, or amber while it joins or
    /// reconnects; None on anyone else's card.
    fn card_tone(&self, i: usize) -> Option<u32> {
        let live = self.live.as_ref()?;
        let id = self.ids.channels.get(i)?;
        if live.voice.state.active_channel() != Some(id.as_str()) {
            return None;
        }
        Some(
            if matches!(self.voice_card(), Some(Card::Call(c)) if c.status.is_some()) {
                VOICE_AMBER
            } else {
                crate::theme::voice_green()
            },
        )
    }

    /// Live channel `i`'s shared session timer, right-aligned before `right`
    /// on its row (sidebar-local DIPs, row top `y`, `h` tall): voice green on
    /// your own call's card, muted on others'. Returns the room left of it.
    pub fn draw_channel_timer(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        i: usize,
        right: f32,
        y: f32,
        h: f32,
    ) -> Result<f32> {
        let Some(started) = self
            .live
            .as_ref()
            .zip(self.ids.channels.get(i))
            .and_then(|(live, id)| live.voice_started(id))
        else {
            return Ok(right);
        };
        let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
        let shown = caper_client::voice::session_duration(started, now);
        let l = g.layout(&gfx::wide(&shown), &g.formats.direct_note, 120.0)?;
        fill_bar::tabular(g, &l, shown.len());
        let m = gfx::metrics(&l);
        let x = right - m.widthIncludingTrailingWhitespace;
        text::draw(
            dc,
            &l,
            x,
            y + (h - m.height) / 2.0,
            &g.solid(if self.card_tone(i).is_some() {
                crate::theme::voice_green()
            } else {
                crate::theme::text_muted()
            })?,
        );
        Ok(x - 8.0)
    }

    /// Live channel `i`'s card under its row (sidebar-local DIPs): faces,
    /// who is there and Join or Switch; or, on your own call's opened card,
    /// everyone with their volumes.
    pub fn draw_channel_card(&self, g: &Gfx, dc: &ID2D1DeviceContext, i: usize) -> Result<()> {
        let (Some(live), Some(id)) = (self.live.as_ref(), self.ids.channels.get(i)) else {
            return Ok(());
        };
        let own = self.card_tone(i).is_some();
        if own && self.list_open() {
            self.draw_people_list(g, dc, RAIL_W)?;
        } else if let Some((rx, ry, rw, rh)) = self.card_row_rect(i) {
            let x = rx - RAIL_W;
            let mut right = x + rw;
            if own && self.voice_hover == Some(VPart::People) {
                fill_round(
                    dc,
                    rect(x, ry, x + rw, ry + rh),
                    RADIUS_SMALL,
                    &g.brushes.hover,
                );
            }
            if let Some((switching, enabled)) = self.join_action(i) {
                let (jx, jy, jw, jh) = self.join_rect(i);
                let jx = jx - RAIL_W;
                let b = rect(jx, jy, jx + jw, jy + jh);
                let hover = self.voice_hover == Some(VPart::Join(i)) && enabled;
                let (fill_hex, fill_alpha) = if hover {
                    (
                        crate::theme::voice_green(),
                        if crate::theme::is_light() { 0.20 } else { 0.22 },
                    )
                } else {
                    call_button_fill(false)
                };
                let (b_hex, b_alpha) = if hover {
                    (crate::theme::voice_green(), 0.45)
                } else {
                    call_tray_border()
                };
                fill_round(dc, b, RADIUS_PILL, &g.solid_alpha(fill_hex, fill_alpha)?);
                stroke_round(dc, b, RADIUS_PILL, &g.solid_alpha(b_hex, b_alpha)?);
                let caption = if switching { "Switch" } else { "Join" };
                let l = g.layout(&gfx::wide(caption), &g.formats.direct_note, jw)?;
                let m = gfx::metrics(&l);
                let fg = if !enabled {
                    crate::theme::border()
                } else if hover {
                    crate::theme::voice_green()
                } else {
                    crate::theme::text()
                };
                text::draw(
                    dc,
                    &l,
                    jx + (jw - m.widthIncludingTrailingWhitespace) / 2.0,
                    jy + (jh - m.height) / 2.0,
                    &g.solid(fg)?,
                );
                right = jx - 6.0;
            }
            let people = live.voice_people(id);
            let people = if own {
                layout::you_first(people, |p| p.id == live.voice.self_id)
            } else {
                people
            };
            let end = self.draw_stack(g, dc, &people, id, x + 3.0, ry + rh / 2.0)?;
            let pending = match self.voice_card() {
                Some(Card::Call(c)) if own => c.status,
                _ => None,
            };
            let summary = match pending {
                Some(status) => status.to_owned(),
                None if own => {
                    let names: Vec<&str> = people
                        .iter()
                        .map(|p| {
                            if p.id == live.voice.self_id {
                                "You"
                            } else {
                                p.name.as_str()
                            }
                        })
                        .collect();
                    layout::own_summary(&names, caper_client::voice::room_names)
                }
                // Your account in this call on another device: said instead of names.
                None => caper_client::voice::room_line(
                    &people,
                    matches!(live.voice_action(id), VoiceAction::Joining),
                ),
            };
            let sx = end + 6.0;
            if right - sx >= 16.0 {
                label(
                    g,
                    dc,
                    &summary,
                    (sx, ry, right - sx, rh),
                    if pending.is_some() {
                        VOICE_AMBER
                    } else if own {
                        crate::theme::voice_green()
                    } else {
                        crate::theme::text_muted()
                    },
                )?;
            }
        }
        if own
            && self.call_ui.focus_visible
            && let Some(p) = self.call_ui.focus.filter(|&p| self.in_card(p))
            && let Some((x, y, w, h)) = self.voice_rect(p)
        {
            let x = x - RAIL_W;
            stroke_round(
                dc,
                rect(x, y, x + w, y + h),
                RADIUS_ITEM,
                &g.brushes.terracotta,
            );
        }
        Ok(())
    }

    pub fn space_voice(&self, i: usize) -> Option<bool> {
        self.live
            .as_ref()
            .filter(|_| self.c.is_live())?
            .voice_badge(self.ids.spaces.get(i)?)
    }

    /// Other people in your active call. Your own identity and audio controls
    /// live in the account footer directly beneath the drawer, so the dock
    /// hides the participant strip when you are alone.
    pub fn call_people(&self) -> Vec<VoiceOccupant> {
        let Some(live) = self.live.as_ref().filter(|_| self.c.is_live()) else {
            return vec![];
        };
        if matches!(
            live.voice.state.phase,
            caper_client::state::Phase::Joining(_)
        ) {
            return vec![];
        }
        live.voice
            .state
            .active_channel()
            .map_or_else(Vec::new, |id| {
                live.voice_people(id)
                    .into_iter()
                    .filter(|p| p.id != live.voice.self_id)
                    .collect()
            })
    }

    /// Show `call.space` as a muted subtitle only when viewing a different
    /// space than the call's space; hide it when already viewing that space.
    fn show_call_space(&self, call: &CallView) -> bool {
        if call.space.is_empty() {
            return false;
        }
        let current_id = self.ids.spaces.get(self.c.space).map(String::as_str);
        let same_id = self
            .live
            .as_ref()
            .and_then(|l| l.voice.active_space.as_deref())
            .is_some_and(|active| current_id == Some(active));
        let same_name = self
            .c
            .spaces
            .get(self.c.space)
            .is_some_and(|s| s.name == call.space);
        !(same_id || same_name)
    }

    /// The drawer's top: a slim row naming your call while its card is
    /// listed above, else where the call is, its state and time.
    fn call_header_h(&self, _call: &CallView) -> f32 {
        if self.call_card().is_some() {
            SLIM_H
        } else {
            HEADER_H_FIXED
        }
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

    /// Whether your own row's controls are open.
    fn call_self_audio(&self) -> bool {
        self.live.as_ref().is_some_and(|live| {
            live.in_voice()
                && !live.voice.self_id.is_empty()
                && self.call_ui.audio.as_deref() == Some(live.voice.self_id.as_str())
        })
    }

    pub fn call_playback(&self) -> Option<caper_client::voice_media::TrackPlayback> {
        Some(self.live.as_ref()?.voice.playback(self.call_audio()?))
    }

    /// Everyone in your call, you first: the people list's rows.
    fn call_list(&self) -> Vec<VoiceOccupant> {
        let Some(live) = self.live.as_ref().filter(|_| self.c.is_live()) else {
            return vec![];
        };
        if matches!(
            live.voice.state.phase,
            caper_client::state::Phase::Joining(_)
        ) {
            return vec![];
        }
        live.voice
            .state
            .active_channel()
            .map_or_else(Vec::new, |id| {
                layout::you_first(live.voice_people(id), |p| p.id == live.voice.self_id)
            })
    }

    /// Your call's channel `i` while its card is listed in the shown space
    /// (live channels are never hidden by a collapsed category), so the card
    /// carries the timer and people and the dock only names the call.
    pub fn call_card(&self) -> Option<usize> {
        if !self.navigation_shown() {
            return None;
        }
        let live = self.live.as_ref().filter(|_| self.c.is_live())?;
        if live.voice.direct {
            return None;
        }
        let active = live.voice.state.active_channel()?;
        let i = self.ids.channels.iter().position(|id| id == active)?;
        self.channel_live(i).then_some(i)
    }

    /// Whether part `p` is drawn on your call's card rather than the drawer.
    fn in_card(&self, p: VPart) -> bool {
        matches!(
            p,
            VPart::People
                | VPart::Person(_)
                | VPart::Volume
                | VPart::LocalMute
                | VPart::InputVolume
                | VPart::OutputVolume
                | VPart::Previous
                | VPart::Next
        ) && self.call_card().is_some()
    }

    /// Whether the people list shows: on your call's card, or under the
    /// drawer's row of the others.
    fn list_open(&self) -> bool {
        self.call_ui.open
            && !self.call_list().is_empty()
            && (self.call_card().is_some() || !self.call_people().is_empty())
    }

    fn call_slots(&self) -> usize {
        let n = self.call_list().len();
        if !self.list_open() {
            return 0;
        }
        if self.call_card().is_some() {
            return n.min(CARD_SLOTS);
        }
        let open = if self.call_audio().is_some() || self.call_self_audio() {
            layout::OPEN_H
        } else {
            0.0
        };
        let deck_h = if self.is_narrow() { NARROW_DECK_H } else { 0.0 };
        let available = self.h
            - crate::settings::FOOT_H
            - self.update_dock_h()
            - HEADER_H
            - 24.0
            - HEADER_H_FIXED
            - PEOPLE_ROW_H
            - 6.0
            - layout::PAGE_H
            - self.share_section_h()
            - deck_h
            - open;
        ((available / layout::PERSON_H).floor().clamp(1.0, 6.0) as usize).min(n)
    }

    fn call_paged(&self) -> bool {
        self.list_open() && self.call_list().len() > self.call_slots()
    }

    fn call_range(&self) -> std::ops::Range<usize> {
        let n = self.call_list().len();
        let slots = self.call_slots();
        let start = self.call_ui.start.min(n.saturating_sub(slots));
        start..start + slots
    }

    /// What the people list shows, wherever it is.
    fn list_spec(&self) -> layout::List {
        let people = self.call_list();
        let me = self.live.as_ref().map(|l| l.voice.self_id.as_str());
        let open = self
            .call_ui
            .audio
            .as_deref()
            .filter(|_| self.call_audio().is_some() || self.call_self_audio())
            .and_then(|id| people.iter().position(|p| p.id == id))
            .map(|k| (k, Some(people[k].id.as_str()) == me));
        layout::List {
            range: self.call_range(),
            open,
            paged: self.call_paged(),
            hide: self.call_card().is_some(),
        }
    }

    /// The open people list's height; 0 when closed.
    fn list_h(&self) -> f32 {
        if self.list_open() {
            layout::list(&self.list_spec(), 0.0, 0.0, 1.0).1
        } else {
            0.0
        }
    }

    /// The open people list's parts (client DIPs): rows, an open row's
    /// controls, paging, and the card's Hide (`People`).
    fn list_spots(&self) -> Vec<(VPart, Rect)> {
        if !self.list_open() {
            return Vec::new();
        }
        let (x, y, w) = if let Some(i) = self.call_card() {
            let Some((cx, cy, cw, _)) = self.channel_card_rect(i) else {
                return Vec::new();
            };
            (
                cx + layout::INSET,
                cy + layout::ROW1_H,
                cw - 2.0 * layout::INSET,
            )
        } else {
            let (Some((dx, dy, dw, _)), Some(Card::Call(call))) =
                (self.call_rect(), self.voice_card())
            else {
                return Vec::new();
            };
            (
                dx + 8.0,
                dy + self.call_header_h(&call) + PEOPLE_ROW_H + 2.0,
                dw - 16.0,
            )
        };
        let (spots, _) = layout::list(&self.list_spec(), x, y, w);
        spots
            .into_iter()
            .map(|(slot, r)| {
                (
                    match slot {
                        layout::Slot::Person(k) => VPart::Person(k),
                        layout::Slot::Input => VPart::InputVolume,
                        layout::Slot::Output => VPart::OutputVolume,
                        layout::Slot::Volume => VPart::Volume,
                        layout::Slot::LocalMute => VPart::LocalMute,
                        layout::Slot::Previous => VPart::Previous,
                        layout::Slot::Next => VPart::Next,
                        layout::Slot::Hide => VPart::People,
                    },
                    r,
                )
            })
            .collect()
    }

    /// How far live channel `i` reaches below its row: its card's second
    /// row, or (your own call's, opened) everyone in it; 0 while quiet.
    pub fn channel_extra(&self, i: usize) -> f32 {
        if !self.channel_live(i) {
            return 0.0;
        }
        let list = (self.call_card() == Some(i) && self.list_open()).then(|| self.list_h());
        layout::card_pitch(list) - CHANNEL_H
    }

    /// Live channel `i`'s card (client DIPs), from the top of its row; None
    /// while nobody is in voice there.
    pub fn channel_card_rect(&self, i: usize) -> Option<Rect> {
        if !self.channel_live(i) {
            return None;
        }
        let top = self.channel_top(i)?;
        Some((
            RAIL_W + 12.0,
            top,
            self.sidebar_w() - 24.0,
            CHANNEL_H + self.channel_extra(i) - layout::GAP,
        ))
    }

    /// A folded card's second row (client DIPs): faces, who is there, and
    /// Join or Switch on the right.
    fn card_row_rect(&self, i: usize) -> Option<Rect> {
        let (cx, cy, cw, _) = self.channel_card_rect(i)?;
        Some((
            cx + layout::INSET,
            cy + layout::ROW2_Y,
            cw - 2.0 * layout::INSET,
            layout::ROW2_H,
        ))
    }

    /// Whether the drawer shows the row of the others in your call: only
    /// while your call's card isn't listed to carry them.
    fn show_dock_people(&self) -> bool {
        self.call_card().is_none() && !self.call_people().is_empty()
    }

    fn call_people_h(&self) -> f32 {
        if !self.show_dock_people() {
            0.0
        } else if self.list_open() {
            PEOPLE_ROW_H + 4.0 + 2.0 + self.list_h()
        } else {
            PEOPLE_ROW_H + 4.0
        }
    }

    fn share_section_h(&self) -> f32 {
        let h = self.share_block_h();
        if h > 0.0 { h + 4.0 } else { 0.0 }
    }

    fn call_drawer_h(&self) -> f32 {
        match self.voice_card() {
            Some(Card::Call(call)) => {
                self.call_header_h(&call)
                    + self.call_people_h()
                    + self.share_section_h()
                    + if self.is_narrow() { NARROW_DECK_H } else { 0.0 }
            }
            Some(Card::Error(_)) => ERROR_H,
            None => 0.0,
        }
    }

    /// Height of the voice drawer attached to the top of the bottom account
    /// card; 0 without one or while a narrow chat shows an inline voice error.
    pub fn attached_call_h(&self) -> f32 {
        if !self.foot_shown() || self.inline_voice_error() {
            0.0
        } else {
            self.call_drawer_h()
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

    /// The attached voice drawer (client DIPs) inside the top of the bottom
    /// account card, or a narrow conversation's inline voice error above the
    /// composer.
    pub fn call_rect(&self) -> Option<Rect> {
        if self.inline_voice_error() {
            let (bx, by, bw, _) = self.box_rect();
            let y = by - self.reply_h() - self.note_h() - self.voice_error_h();
            return Some((bx, y, bw, ERROR_H));
        }
        let h = self.attached_call_h();
        if h <= 0.0 {
            return None;
        }
        let (x, w) = self.foot_span();
        Some((x, self.h - crate::settings::FOOT_H - h, w, h))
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

    /// Channel `i`'s Join/Switch button (client DIPs): a right-aligned pill
    /// on its card's second row while voice is active there, or the hover
    /// headphones icon left of its options button when quiet.
    pub fn join_rect(&self, i: usize) -> Rect {
        if let Some((px, py, pw, ph)) = self.card_row_rect(i) {
            let switching = self.join_action(i).is_some_and(|(s, _)| s);
            let bw = join_pill_w(switching);
            let bh = 20.0;
            return (px + pw - bw, py + (ph - bh) / 2.0, bw, bh);
        }
        let (x, y, w, h) = self.channel_rect(i);
        (x + w - 58.0, y + (h - 24.0) / 2.0, 24.0, 24.0)
    }

    /// The drawer's parts, in reading order.
    pub fn voice_parts(&self) -> Vec<VPart> {
        match self.voice_card() {
            None => Vec::new(),
            Some(Card::Call(call)) => {
                let mut parts = Vec::new();
                let card = self.call_card().is_some();
                // Your call's card in the channel list comes first: its
                // faces (which open everyone), or everyone and then Hide.
                if card && !self.call_list().is_empty() {
                    if self.list_open() {
                        parts.extend(self.list_spots().into_iter().map(|(p, _)| p));
                    } else {
                        parts.push(VPart::People);
                    }
                }
                // The slim row's name opens the call's chat; the drawer's
                // text says where the call is.
                parts.push(if card { VPart::Open } else { VPart::Status });
                if self.show_dock_people() {
                    parts.push(VPart::People);
                    parts.extend(self.list_spots().into_iter().map(|(p, _)| p));
                }
                if call.own_share.is_some() {
                    // Put TogglePreview before OwnPreview so hit-testing hits the eye button first.
                    parts.push(VPart::TogglePreview);
                    if !self.call_ui.preview_hidden {
                        parts.push(VPart::OwnPreview);
                    }
                }
                parts.extend(
                    call.sharers
                        .iter()
                        .enumerate()
                        .filter_map(|(k, (_, _, own, _))| (!*own).then_some(VPart::Screen(k))),
                );
                if call.share_check.is_some() {
                    parts.extend([VPart::StopCheck, VPart::KeepSharing]);
                }
                if self.is_narrow() {
                    parts.extend([VPart::Mute, VPart::Deafen]);
                }
                if call.share.is_some() {
                    parts.push(VPart::Share);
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
                .filter(|_| self.navigation_shown() && self.channel_shown(i))
                .map(|_| self.join_rect(i));
        }
        if self.in_card(p) {
            let i = self.call_card()?;
            if !self.list_open() {
                return if p == VPart::People {
                    self.card_row_rect(i)
                } else {
                    None
                };
            }
            return self
                .list_spots()
                .into_iter()
                .find(|(q, _)| *q == p)
                .map(|(_, r)| r);
        }
        let card = self.voice_card()?;
        let (x, y, w, h) = self.call_rect()?;
        let Card::Call(call) = card else {
            return Some(match p {
                VPart::Status => (x + 12.0, y + 8.0, (w - 52.0).max(1.0), h - 16.0),
                VPart::Dismiss => (x + w - 36.0, y + (h - 28.0) / 2.0, 28.0, 28.0),
                _ => return None,
            });
        };
        let narrow = self.is_narrow();
        let slim = self.call_card().is_some();
        let header_h = self.call_header_h(&call);
        let has_people = self.show_dock_people();
        let people_y = y + header_h;
        let shares_block_y = people_y + self.call_people_h();
        let own_share = call.own_share.is_some();
        let own_hidden_row = own_share && self.call_ui.preview_hidden;
        let remote_sharers = call.sharers.iter().filter(|(_, _, own, _)| !*own).count();
        let share_rows = usize::from(own_hidden_row) + remote_sharers;
        let preview_h = if own_share && !self.call_ui.preview_hidden {
            PREVIEW_H
        } else {
            0.0
        };
        let shares_top = shares_block_y
            + preview_h
            + if call.share_notice.is_some() {
                NOTICE_H
            } else {
                0.0
            };
        let check_top = shares_top + share_rows as f32 * SHARE_H;
        let deck_row = shares_block_y + self.share_section_h() + 4.0;
        let share = call.share.is_some();
        let small = if share { 3.0 } else { 2.0 };
        let leave_x = x + w - 8.0 - HEADER_BTN;
        let share_x = leave_x - 4.0 - HEADER_BTN;
        let btn_y = y + (header_h - HEADER_BTN) / 2.0;
        let status_w = if narrow {
            (w - 20.0).max(1.0)
        } else {
            ((if share { share_x } else { leave_x }) - 6.0 - (x + 10.0)).max(1.0)
        };
        Some(match p {
            VPart::Status if !slim => (x + 10.0, y, status_w, header_h),
            // Past the dot, up to Share (or Leave).
            VPart::Open if slim => (
                x + 20.0,
                y + 6.0,
                (status_w - 10.0).max(1.0),
                header_h - 12.0,
            ),
            VPart::People if has_people => (x + 8.0, people_y, w - 16.0, PEOPLE_ROW_H),
            VPart::Person(_)
            | VPart::Previous
            | VPart::Next
            | VPart::Volume
            | VPart::LocalMute
            | VPart::InputVolume
            | VPart::OutputVolume
                if has_people =>
            {
                return self
                    .list_spots()
                    .into_iter()
                    .find(|(q, _)| *q == p)
                    .map(|(_, r)| r);
            }
            VPart::OwnPreview if own_share && !self.call_ui.preview_hidden => {
                (x + 10.0, shares_block_y + 2.0, w - 20.0, PREVIEW_H - 8.0)
            }
            VPart::TogglePreview if own_share && !self.call_ui.preview_hidden => {
                (x + w - 10.0 - 30.0, shares_block_y + 8.0, 24.0, 24.0)
            }
            VPart::TogglePreview if own_hidden_row => {
                (x + w - 10.0 - 28.0, shares_top + 3.0, 28.0, 28.0)
            }
            VPart::Screen(k) if k < call.sharers.len() && !call.sharers[k].2 => {
                let slot = usize::from(own_hidden_row)
                    + call.sharers[..k]
                        .iter()
                        .filter(|(_, _, own, _)| !*own)
                        .count();
                (
                    x + w - 10.0 - 92.0,
                    shares_top + slot as f32 * SHARE_H + 3.0,
                    92.0,
                    28.0,
                )
            }
            VPart::StopCheck if call.share_check.is_some() => {
                (x + 18.0, check_top + CHECK_H - 38.0, (w - 42.0) / 2.0, 30.0)
            }
            VPart::KeepSharing if call.share_check.is_some() => (
                x + 24.0 + (w - 42.0) / 2.0,
                check_top + CHECK_H - 38.0,
                (w - 42.0) / 2.0,
                30.0,
            ),
            VPart::Mute if narrow => (
                x + 10.0,
                deck_row,
                (w - 20.0 - small * 36.0 - small * 6.0).max(56.0),
                32.0,
            ),
            VPart::Deafen if narrow => (x + w - 10.0 - small * 42.0 + 6.0, deck_row, 36.0, 32.0),
            VPart::Share if share && narrow => {
                (x + w - 10.0 - 36.0 - 6.0 - 36.0, deck_row, 36.0, 32.0)
            }
            VPart::Leave if narrow => (x + w - 10.0 - 36.0, deck_row, 36.0, 32.0),
            VPart::Share if share && !narrow => (share_x, btn_y, HEADER_BTN, HEADER_BTN),
            VPart::Leave if !narrow => (leave_x, btn_y, HEADER_BTN, HEADER_BTN),
            _ => return None,
        })
    }

    /// The control under (x, y): a drawer button, or a channel's Join/Switch.
    pub fn voice_at(&self, x: f32, y: f32) -> Option<VPart> {
        if let Some(card) = self.call_rect()
            && contains(card, x, y)
        {
            return self.voice_parts().into_iter().find(|&p| {
                p != VPart::Status && self.voice_rect(p).is_some_and(|r| contains(r, x, y))
            });
        }
        if !self.navigation_shown()
            || self.on_account_panel(x, y)
            || x < RAIL_W
            || x >= RAIL_W + self.sidebar_w()
        {
            return None;
        }
        // Your call's card: its faces, or everyone and their volumes.
        if let Some(p) = self
            .voice_parts()
            .into_iter()
            .find(|&p| self.in_card(p) && self.voice_rect(p).is_some_and(|r| contains(r, x, y)))
        {
            return Some(p);
        }
        (0..self.ids.channels.len())
            .find(|&i| {
                self.join_action(i).is_some()
                    && self.channel_shown(i)
                    && contains(self.join_rect(i), x, y)
            })
            .map(VPart::Join)
    }

    /// A press on your own call's card below its row (a right-click
    /// anywhere on it) opens everyone in it, with your own volumes open
    /// while you're alone. Returns whether it handled the press.
    pub fn open_call_people_at(&mut self, x: f32, y: f32, row_too: bool) -> bool {
        if !self.navigation_shown() || self.on_account_panel(x, y) {
            return false;
        }
        let Some((cx, cy, cw, ch)) = self.call_card().and_then(|i| self.channel_card_rect(i))
        else {
            return false;
        };
        let top = if row_too { cy } else { cy + CHANNEL_H - 2.0 };
        if !contains((cx, top, cw, cy + ch - top), x, y) {
            return false;
        }
        let people = self.call_list();
        if people.is_empty() {
            return false;
        }
        if !self.call_ui.open {
            self.call_ui.open = true;
            self.call_ui.start = 0;
            self.call_ui.audio = match people.as_slice() {
                [you] => Some(you.id.clone()),
                _ => None,
            };
            self.voice_changed();
        }
        true
    }

    /// Whether the pointer is on the voice drawer (or inline error card).
    pub fn on_call(&self, x: f32, y: f32) -> bool {
        self.call_rect().is_some_and(|r| contains(r, x, y))
    }

    pub fn voice_enabled(&self, p: VPart) -> bool {
        match p {
            VPart::Join(i) => self.join_action(i).is_some_and(|(_, on)| on),
            VPart::Person(k) => self.call_list().get(k).is_some(),
            VPart::Volume | VPart::LocalMute => self.call_audio().is_some(),
            VPart::InputVolume | VPart::OutputVolume => self.call_self_audio(),
            VPart::Share => matches!(
                self.voice_card(),
                Some(Card::Call(call)) if call.share == Some(true) || !call.shares_full
            ),
            VPart::Previous => self.call_range().start > 0,
            VPart::Next => self.call_range().end < self.call_list().len(),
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
                    let mut s = if call.space.is_empty() {
                        format!("Your call in {}", call.channel)
                    } else {
                        format!("Your call in {} \u{b7} {}", call.channel, call.space)
                    };
                    if let Some(status) = call.status.or(call.ring) {
                        s += &format!(", {status}");
                    }
                    if let Some(timer) = &call.timer {
                        s += &format!(", {timer}");
                    }
                    if call.count > 0 {
                        let noun = if call.count == 1 { "person" } else { "people" };
                        s += &format!(", {} {noun}", call.count);
                    }
                    if !call.names.is_empty() {
                        s += &format!(": {}", call.names);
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
            VPart::Open => call.map_or_else(String::new, |c| format!("Open {}", c.channel)),
            VPart::People => format!(
                "{} call participants",
                if self.call_ui.open { "Hide" } else { "Show" }
            ),
            VPart::Person(k) => self.call_list().get(k).map_or_else(String::new, |p| {
                let live = self.live.as_ref().unwrap();
                let speaking = live
                    .voice
                    .speaking(&p.id, p.muted, std::time::Instant::now());
                let own = p.id == live.voice.self_id;
                let local = !own && live.voice.playback(&p.id).muted;
                format!(
                    "{}, {}{}{}{}",
                    if own {
                        "Your audio settings".to_owned()
                    } else {
                        format!("{} audio controls", p.name)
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
                if p == VPart::Volume {
                    value::accessible_name(&name)
                } else {
                    format!("Mute for me: {name}")
                }
            }
            VPart::InputVolume => "Input volume".into(),
            VPart::OutputVolume => "Output volume".into(),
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
                if let Some(person) = self.call_list().get(k) {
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
            // Your call's chat, listed in the space shown.
            VPart::Open => {
                if let Some(i) = self.call_card() {
                    self.select_channel(i);
                }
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
            let timer_ms = self.call_ui.timer_ms.get();
            self.call_ui = People {
                generation,
                timer_ms: std::cell::Cell::new(timer_ms),
                room_timer: self.call_ui.room_timer.clone(),
                ..Default::default()
            };
        }
        if self.live.as_ref().is_none_or(|l| l.voice.share.is_none()) {
            self.call_ui.preview_bitmap = None;
            self.call_ui.preview_popout = false;
        }
        if self.call_list().is_empty() {
            self.call_ui.open = false;
            self.call_ui.audio = None;
            self.call_ui.dragging = None;
        } else if self.call_audio().is_none() && !self.call_self_audio() {
            self.call_ui.audio = None;
            self.call_ui.dragging = None;
        }
        if dragging.is_some() && self.call_ui.dragging.is_none() {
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
                Some(Card::Call(_)) => Some(if !self.show_dock_people() {
                    VPart::Leave
                } else {
                    VPart::People
                }),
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

    /// The call's clock and live share preview tick only while a call is under
    /// way and the window is visible and not minimized; speaking rings update
    /// immediately on `Update::VoiceSpeaking` so idle voice calls tick at 1 Hz
    /// instead of 12.5 Hz. While a live screen-share preview is visible, tick at
    /// ~30 fps so the mini-preview stays smooth.
    pub fn arm_call_timer(&self) {
        let calling = self.live.as_ref().is_some_and(|l| l.in_voice());
        let front = self.in_front();
        let sidebar_visible = self.navigation_shown()
            && self.settings.is_none()
            && self.viewer.is_none()
            && self.signin.is_none();
        let live_preview = front
            && sidebar_visible
            && self.live.as_ref().is_some_and(|l| {
                l.in_voice() && l.voice.share.is_some() && !self.call_ui.preview_hidden
            });
        let visible = calling
            && unsafe { !IsIconic(self.hwnd).as_bool() && IsWindowVisible(self.hwnd).as_bool() };
        let desired = visible.then_some(if live_preview { 33 } else { 1_000 });
        self.arm_room_timer();
        if self.call_ui.timer_ms.get() == desired {
            return;
        }
        unsafe {
            if let Some(interval) = desired {
                SetTimer(Some(self.hwnd), TIMER_CALL, interval, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_CALL);
            }
        }
        self.call_ui.timer_ms.set(desired);
    }

    /// Whether a listed channel's card, or a narrow chat's voice strip,
    /// shows a running session timer.
    fn rooms_timed(&self) -> bool {
        let Some(live) = &self.live else {
            return false;
        };
        let strip = self.is_narrow()
            && !self.browsing()
            && self.c.direct.is_none()
            && self
                .ids
                .channels
                .get(self.c.channel)
                .is_some_and(|id| live.voice_started(id).is_some());
        strip
            || (self.navigation_shown()
                && self.ids.channels.iter().enumerate().any(|(i, id)| {
                    self.channel_live(i)
                        && self.channel_shown(i)
                        && live.voice_started(id).is_some()
                }))
    }

    /// The cards' timers step once a second, only while one shows and the
    /// window is visible and not minimized.
    pub fn arm_room_timer(&self) {
        let want = self.rooms_timed()
            && unsafe { !IsIconic(self.hwnd).as_bool() && IsWindowVisible(self.hwnd).as_bool() };
        if want == self.call_ui.room_timer.get() {
            return;
        }
        self.call_ui.room_timer.set(want);
        unsafe {
            if want {
                SetTimer(Some(self.hwnd), TIMER_ROOMS, 1_000, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_ROOMS);
            }
        }
    }

    /// The cards' one-second step.
    pub fn room_tick(&mut self) {
        if self.rooms_timed()
            && unsafe { !IsIconic(self.hwnd).as_bool() && IsWindowVisible(self.hwnd).as_bool() }
        {
            self.dirty.sidebar = true;
            self.dirty.narrow |= self.is_narrow();
            self.need = true;
        } else {
            self.arm_room_timer();
        }
    }

    /// The 80 ms step: the sidebar redraws only when the drawer's clock or
    /// connection state, who is lit (including yourself), or your live share
    /// preview frame changed since the last step.
    pub fn call_tick(&mut self) {
        let now = std::time::Instant::now();
        let front = self.in_front();
        let speaking = self.live.as_ref().map_or_else(Vec::new, |live| {
            live.voice
                .state
                .active_channel()
                .map_or_else(Vec::new, |id| {
                    live.voice_people(id)
                        .iter()
                        .map(|p| live.voice.speaking(&p.id, p.muted, now))
                        .collect()
                })
        });
        let mut preview_updated = false;
        let sidebar_visible = self.navigation_shown()
            && self.settings.is_none()
            && self.viewer.is_none()
            && self.signin.is_none();
        if let Some(live) = &self.live {
            if front
                && sidebar_visible
                && live.voice.share.is_some()
                && !self.call_ui.preview_hidden
                && let Some(frame) = live.voice.own_screen_frame()
            {
                let prev_seq = self.call_ui.preview_bitmap.as_ref().map(|(seq, ..)| *seq);
                if prev_seq != Some(frame.sequence) {
                    let expected = (frame.width as usize) * (frame.height as usize) * 4;
                    let reused = if let Some((seq, w, h, bmp)) =
                        self.call_ui.preview_bitmap.as_mut()
                        && *w == frame.width
                        && *h == frame.height
                        && frame.width > 0
                        && frame.height > 0
                        && frame.pixels.len() >= expected
                    {
                        unsafe {
                            bmp.CopyFromMemory(None, frame.pixels.as_ptr().cast(), frame.width * 4)
                                .is_ok()
                        }
                        .then(|| {
                            *seq = frame.sequence;
                        })
                        .is_some()
                    } else {
                        false
                    };
                    if reused {
                        preview_updated = true;
                    } else if let Some(bmp) = crate::share_picker::bgra_bitmap(
                        &self.g.dc,
                        frame.width,
                        frame.height,
                        &frame.pixels,
                    ) {
                        self.call_ui.preview_bitmap =
                            Some((frame.sequence, frame.width, frame.height, bmp));
                        preview_updated = true;
                    }
                }
            } else if (live.voice.share.is_none() || self.call_ui.preview_hidden)
                && self.call_ui.preview_bitmap.is_some()
            {
                self.call_ui.preview_bitmap = None;
                preview_updated = true;
            }
        }
        self.sync_screen_views();
        self.arm_call_timer();
        let shown = Some((self.voice_card(), speaking));
        if shown != self.call_ui.shown || preview_updated {
            self.call_ui.shown = shown;
            self.dirty.sidebar = true;
            self.dirty.narrow |= self.browsing();
            self.need = true;
        }
    }

    /// The drawer's share block: your live preview, a notice, a row per sharer,
    /// and \u{201c}Still sharing?\u{201d}; 0 without any.
    fn share_block_h(&self) -> f32 {
        match self.voice_card() {
            Some(Card::Call(call)) => {
                let own_hidden_row = call.own_share.is_some() && self.call_ui.preview_hidden;
                let remote_sharers = call.sharers.iter().filter(|(_, _, own, _)| !*own).count();
                let share_rows = usize::from(own_hidden_row) + remote_sharers;
                (if call.own_share.is_some() && !self.call_ui.preview_hidden {
                    PREVIEW_H
                } else {
                    0.0
                }) + if call.share_notice.is_some() {
                    NOTICE_H
                } else {
                    0.0
                } + share_rows as f32 * SHARE_H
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
            let stop_share = view.stop_sharing_requested();
            self.own_screen_view = None;
            self.call_ui.preview_popout = false;
            if stop_share {
                live.voice.stop_sharing();
            }
        }
        if live.voice.share.is_none() || !self.call_ui.preview_popout {
            self.own_screen_view = None;
        } else if self.own_screen_view.is_none()
            && let (Some(share), Some(control)) =
                (live.voice.share.as_ref(), live.voice.screen_control())
        {
            match crate::screen_view::Viewer::open_self(
                self.hwnd,
                &self.g,
                control,
                &share.title,
                share.audio,
            ) {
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
            match crate::screen_view::Viewer::open(self.hwnd, &self.g, control, &id, &name) {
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
        self.dirty.narrow |= self.browsing() || self.inline_voice_error();
        self.need = true;
        if let Some(VPart::Join(i)) = hover
            && let Some(id) = self.ids.channels.get(i).cloned()
            && let Some(live) = &mut self.live
        {
            live.prepare_voice(&id);
        }
    }

    /// Draws the standalone inline voice error card above the narrow composer.
    pub fn draw_call(&self, g: &Gfx, dc: &ID2D1DeviceContext, left: f32) -> Result<()> {
        let Some((cx, cy, cw, ch)) = self.call_rect() else {
            return Ok(());
        };
        let x = cx - left;
        let r = rect(x, cy, x + cw, cy + ch);
        fill_round(dc, r, RADIUS_CARD, &g.brushes.surface);
        stroke_round(dc, r, RADIUS_CARD, &g.brushes.border);
        self.draw_call_drawer(g, dc, left)
    }

    /// Draws the voice drawer contents inside the unified bottom account card
    /// (or inside the standalone inline error card), on a surface whose left
    /// edge is `left` client DIPs.
    pub fn draw_call_drawer(&self, g: &Gfx, dc: &ID2D1DeviceContext, left: f32) -> Result<()> {
        let (Some(card), Some((cx, cy, cw, ch))) = (self.voice_card(), self.call_rect()) else {
            return Ok(());
        };
        let x = cx - left;
        let local = |p: VPart| {
            self.voice_rect(p)
                .map(|(px, py, pw, ph)| (px - left, py, pw, ph))
        };
        match card {
            Card::Error(e) => {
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
                        fill_round(
                            dc,
                            rect(bx, by, bx + bw, by + bh),
                            RADIUS_ITEM,
                            &g.brushes.hover,
                        );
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
                let show_space = self.show_call_space(&call);
                let narrow = self.is_narrow();
                let header_h = self.call_header_h(&call);
                let shares_block_y = cy + header_h + self.call_people_h();

                if let Some((tx, ty, tw, _th)) = local(VPart::Status) {
                    let line1_y = ty + 7.0;
                    let line2_y = ty + 26.0;
                    let name = call.channel.clone();
                    let nl = g.layout(&gfx::wide(&name), &g.formats.direct_unread, tw.max(1.0))?;
                    unsafe {
                        nl.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                        let sign = DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            delimiter: 0,
                            delimiterCount: 0,
                        };
                        let ellipsis = g
                            .dwrite
                            .CreateEllipsisTrimmingSign(&g.formats.direct_unread)?;
                        nl.SetTrimming(&sign, &ellipsis)?;
                    }
                    crate::emoji::apply(&nl, &name, 13.0, 1.0)?;
                    let nm = gfx::metrics(&nl);
                    unsafe {
                        dc.PushAxisAlignedClip(
                            &rect(tx, line1_y, tx + tw, line1_y + 19.0),
                            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                    }
                    text::draw(
                        dc,
                        &nl,
                        tx,
                        line1_y + (18.0 - nm.height) / 2.0,
                        &g.brushes.text,
                    );
                    unsafe {
                        dc.PopAxisAlignedClip();
                    }

                    let quiet = matches!(call.ring, Some(caper_client::voice::NO_ANSWER));
                    let dot_color = if quiet {
                        crate::theme::text_muted()
                    } else if pending {
                        VOICE_AMBER
                    } else {
                        crate::theme::voice_green()
                    };
                    unsafe {
                        dc.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 {
                                    X: tx + 3.0,
                                    Y: line2_y + 8.0,
                                },
                                radiusX: 3.0,
                                radiusY: 3.0,
                            },
                            &g.solid(dot_color)?,
                        );
                    }

                    let (primary, tone) = match (call.status, call.ring, &call.timer) {
                        (Some(s), _, _) => (s.to_owned(), VOICE_AMBER),
                        (None, Some(r @ caper_client::voice::NO_ANSWER), _) => {
                            (r.to_owned(), crate::theme::text_muted())
                        }
                        (None, Some(r), _) => (r.to_owned(), crate::theme::voice_green()),
                        (None, None, Some(t)) => (t.clone(), crate::theme::voice_green()),
                        (None, None, None) => ("In voice".to_owned(), crate::theme::voice_green()),
                    };
                    let mut mx = tx + 11.0;
                    let max_x = tx + tw;
                    if !primary.is_empty() && mx < max_x {
                        let pl = g.layout(
                            &gfx::wide(&primary),
                            &g.formats.direct_note,
                            (max_x - mx).max(1.0),
                        )?;
                        let pm = gfx::metrics(&pl);
                        text::draw(
                            dc,
                            &pl,
                            mx,
                            line2_y + (16.0 - pm.height) / 2.0,
                            &g.solid(tone)?,
                        );
                        mx += pm.widthIncludingTrailingWhitespace + 5.0;
                    }
                    if show_space && mx < max_x - 10.0 {
                        let suffix = format!("\u{b7} {}", call.space);
                        label(
                            g,
                            dc,
                            &suffix,
                            (mx, line2_y, (max_x - mx).max(1.0), 16.0),
                            crate::theme::text_muted(),
                        )?;
                    }
                }

                // While your call's card is listed: a dot and its name, which
                // opens its chat; the card carries the time and people.
                if let Some((nx, ny, nw, nh)) = local(VPart::Open) {
                    let mid = ny + nh / 2.0;
                    unsafe {
                        dc.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 {
                                    X: x + 13.0,
                                    Y: mid,
                                },
                                radiusX: 3.0,
                                radiusY: 3.0,
                            },
                            &g.solid(if pending {
                                VOICE_AMBER
                            } else {
                                crate::theme::voice_green()
                            })?,
                        );
                    }
                    let hover = self.voice_hover == Some(VPart::Open);
                    if hover {
                        fill_round(
                            dc,
                            rect(nx - 4.0, ny, nx + nw, ny + nh),
                            RADIUS_ITEM,
                            &g.brushes.hover,
                        );
                    }
                    let nl = g.layout(
                        &gfx::wide(&call.channel),
                        &g.formats.direct_unread,
                        nw.max(1.0),
                    )?;
                    unsafe {
                        nl.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                        let ellipsis = g
                            .dwrite
                            .CreateEllipsisTrimmingSign(&g.formats.direct_unread)?;
                        nl.SetTrimming(
                            &DWRITE_TRIMMING {
                                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                                delimiter: 0,
                                delimiterCount: 0,
                            },
                            &ellipsis,
                        )?;
                    }
                    crate::emoji::apply(&nl, &call.channel, 13.0, 1.0)?;
                    let nm = gfx::metrics(&nl);
                    unsafe {
                        dc.PushAxisAlignedClip(
                            &rect(nx, ny, nx + nw, ny + nh),
                            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                    }
                    text::draw(dc, &nl, nx, mid - nm.height / 2.0, &g.brushes.text);
                    unsafe {
                        dc.PopAxisAlignedClip();
                    }
                }
                self.draw_call_people(g, dc, left)?;
                if narrow {
                    let deck_y = cy + ch - NARROW_DECK_H;
                    let (tray_hex, tray_alpha) = call_tray_fill();
                    let tray_brush = g.solid_alpha(tray_hex, tray_alpha)?;
                    let (tb_hex, tb_alpha) = call_tray_border();
                    let tray_border = g.solid_alpha(tb_hex, tb_alpha)?;
                    unsafe {
                        dc.FillRectangle(
                            &rect(x + 1.0, deck_y, x + cw - 1.0, cy + ch),
                            &tray_brush,
                        );
                        dc.FillRectangle(
                            &rect(x + 1.0, deck_y, x + cw - 1.0, deck_y + 1.0),
                            &tray_border,
                        );
                    }
                }
                self.draw_shares(g, dc, &call, x, cw, left, shares_block_y)?;

                if narrow {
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
                        let fill = g.solid_alpha(fill_hex, fill_alpha)?;
                        let (b_hex, b_alpha) = if on {
                            (0xEB5265, 0.26)
                        } else {
                            call_tray_border()
                        };
                        let btn_border = g.solid_alpha(b_hex, b_alpha)?;
                        fill_round(dc, b, RADIUS_ITEM, &fill);
                        stroke_round(dc, b, RADIUS_ITEM, &btn_border);
                        let fg = if on { LEAVE_ICON } else { crate::theme::text() };
                        if let Some(label_text) = caption {
                            let ll =
                                g.layout(&gfx::wide(label_text), &g.formats.direct_note, bw)?;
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
                }

                if let Some((bx, by, bw, bh)) = local(VPart::Leave) {
                    let b = rect(bx, by, bx + bw, by + bh);
                    let hover = self.voice_hover == Some(VPart::Leave);
                    let fill = if hover {
                        g.solid(LEAVE_HOVER)?
                    } else {
                        g.solid_alpha(0xEB5265, 0.15)?
                    };
                    fill_round(dc, b, RADIUS_ITEM, &fill);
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
        if self.call_ui.focus_visible
            && let Some(p) = self.call_ui.focus.filter(|&p| !self.in_card(p))
            && !self.composer.focused
            && !self.thread.as_ref().is_some_and(|t| t.composer.focused)
            && let Some((x, y, w, h)) = local(p)
        {
            stroke_round(
                dc,
                rect(x, y, x + w, y + h),
                RADIUS_ITEM,
                &g.brushes.terracotta,
            );
        }
        Ok(())
    }
}
