//! Visual Alt-Tab style screen & window picker modal for Windows.
//! Lists screens and windows in a themed two-tab thumbnail grid with async
//! preview capture, keyboard navigation, double-click to share, and an
//! echo-free "Share audio" toggle.
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::overlay::Rect;
use crate::theme::*;
use crate::{App, WHEEL_STEP, WM_MOUSELEAVE, text};
use caper_client::voice_media::screen_share::{
    LiveThumbnails, PickerKind, ShareChoice, ShareSource, ShareThumbnail,
};
use std::sync::mpsc::{self, Receiver};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

/// Polls live thumbnail captures while the picker is open.
pub const TIMER_SHARE_PICKER: usize = 28;

const CARD_MAX_W: f32 = 720.0;
const CARD_MAX_H: f32 = 580.0;
const HEAD_H: f32 = 56.0;
const TABS_H: f32 = 46.0;
const FOOT_H: f32 = 66.0;
const PAD: f32 = 18.0;
const GAP: f32 = 12.0;
const CAPTION_H: f32 = 44.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Screens,
    Windows,
}

impl Tab {
    fn kind(self) -> PickerKind {
        match self {
            Self::Screens => PickerKind::Screens,
            Self::Windows => PickerKind::Windows,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Close,
    Refresh,
    Tab(Tab),
    /// Card `k` within the active tab's filtered list.
    Item(usize),
    AudioToggle,
    Cancel,
    Share,
}

struct Entry {
    choice: ShareChoice,
    thumb: Option<(u32, u32, ID2D1Bitmap1)>,
    loaded: bool,
}

type ThumbMsg = (usize, Option<ShareThumbnail>, String);

pub struct Picker {
    entries: Vec<Entry>,
    tab: Tab,
    /// Selected index into `entries`.
    selected: Option<usize>,
    scroll: f32,
    content_h: f32,
    hover: Option<Part>,
    pressed: Option<Part>,
    pub audio_supported: bool,
    pub audio_enabled: bool,
    card: Rect,
    body: Rect,
    live: LiveThumbnails,
    incoming: Option<Receiver<ThumbMsg>>,
}

fn contains((x, y, w, h): Rect, px: f32, py: f32) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

pub(crate) fn bgra_bitmap(
    dc: &ID2D1DeviceContext,
    w: u32,
    h: u32,
    pixels: &[u8],
) -> Option<ID2D1Bitmap1> {
    if w == 0 || h == 0 || pixels.len() < (w as usize) * (h as usize) * 4 {
        return None;
    }
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
        colorContext: std::mem::ManuallyDrop::new(None),
    };
    let size = D2D_SIZE_U {
        width: w,
        height: h,
    };
    unsafe {
        dc.CreateBitmap(size, Some(pixels.as_ptr().cast()), w * 4, &props)
            .ok()
    }
}

impl Picker {
    fn new(choices: Vec<ShareChoice>, audio_supported: bool, preferred_tab: Option<Tab>) -> Self {
        let has_screens = choices
            .iter()
            .any(|c| matches!(c.source, ShareSource::Screen(_)));
        let has_windows = choices
            .iter()
            .any(|c| matches!(c.source, ShareSource::Window(_)));
        let tab = match preferred_tab {
            Some(Tab::Screens) if has_screens => Tab::Screens,
            Some(Tab::Windows) if has_windows => Tab::Windows,
            _ if has_screens => Tab::Screens,
            _ => Tab::Windows,
        };
        let (tx, rx) = mpsc::channel();
        let sources: Vec<ShareSource> = choices.iter().map(|c| c.source.clone()).collect();
        let entries: Vec<Entry> = choices
            .into_iter()
            .map(|choice| Entry {
                choice,
                thumb: None,
                loaded: false,
            })
            .collect();
        let selected = entries.iter().position(|e| match tab {
            Tab::Screens => matches!(e.choice.source, ShareSource::Screen(_)),
            Tab::Windows => matches!(e.choice.source, ShareSource::Window(_)),
        });
        let live =
            LiveThumbnails::start(sources, tab.kind(), selected, move |idx, thumb, detail| {
                tx.send((idx, thumb, detail)).is_ok()
            });

        Self {
            entries,
            tab,
            selected,
            scroll: 0.0,
            content_h: 0.0,
            hover: None,
            pressed: None,
            audio_supported,
            audio_enabled: audio_supported,
            card: (0.0, 0.0, 0.0, 0.0),
            body: (0.0, 0.0, 0.0, 0.0),
            live,
            incoming: Some(rx),
        }
    }

    fn set_tab(&mut self, tab: Tab, w: f32, h: f32) {
        self.tab = tab;
        self.scroll = 0.0;
        self.selected = self.active_indices().first().copied();
        self.relayout(w, h);
        self.live.set_tab(tab.kind());
        self.live.set_selected(self.selected);
    }

    fn select(&mut self, idx: Option<usize>) {
        self.selected = idx;
        self.live.set_selected(idx);
    }

    fn clickable(&self, part: Part) -> bool {
        match part {
            Part::AudioToggle => self.audio_supported,
            Part::Share => self.selected.is_some(),
            Part::Close | Part::Refresh | Part::Tab(_) | Part::Item(_) | Part::Cancel => true,
        }
    }

    fn tab_indices(&self, tab: Tab) -> Vec<usize> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| match (tab, &e.choice.source) {
                (Tab::Screens, ShareSource::Screen(_)) => Some(i),
                (Tab::Windows, ShareSource::Window(_)) => Some(i),
                _ => None,
            })
            .collect()
    }

    fn active_indices(&self) -> Vec<usize> {
        self.tab_indices(self.tab)
    }

    fn cols(&self) -> usize {
        let inner_w = (self.body.2 - 2.0 * PAD).max(160.0);
        match self.tab {
            Tab::Screens => {
                if inner_w >= 460.0 {
                    2
                } else {
                    1
                }
            }
            Tab::Windows => {
                if inner_w >= 620.0 {
                    3
                } else if inner_w >= 380.0 {
                    2
                } else {
                    1
                }
            }
        }
    }

    fn tile_size(&self) -> (f32, f32) {
        let cols = self.cols() as f32;
        let inner_w = (self.body.2 - 2.0 * PAD).max(160.0);
        let tw = ((inner_w - GAP * (cols - 1.0)) / cols).floor().max(120.0);
        let thumb_h = ((tw - 12.0) * 9.0 / 16.0).round().max(68.0);
        (tw, 6.0 + thumb_h + CAPTION_H)
    }

    fn relayout(&mut self, w: f32, h: f32) {
        let cw = CARD_MAX_W.min(w - 48.0).max(320.0);
        let max_ch = CARD_MAX_H.min(h - 64.0).max(300.0);
        let body_max = (max_ch - HEAD_H - TABS_H - FOOT_H - 2.0).max(120.0);
        self.body = (0.0, 0.0, cw, body_max);
        let count = self.active_indices().len();
        let cols = self.cols();
        let (_, th) = self.tile_size();
        let rows = count.div_ceil(cols).max(1);
        self.content_h = PAD * 2.0 + rows as f32 * th + (rows.saturating_sub(1)) as f32 * GAP;
        let body_h = self.content_h.clamp(190.0, body_max);
        let ch = HEAD_H + TABS_H + 1.0 + body_h + 1.0 + FOOT_H;
        let (cx, cy) = (((w - cw) / 2.0).round(), ((h - ch) / 2.0).round());
        self.card = (cx, cy, cw, ch);
        self.body = (cx, cy + HEAD_H + TABS_H + 1.0, cw, body_h);
        self.scroll_by(0.0);
    }

    fn scroll_by(&mut self, dy: f32) {
        let max = (self.content_h - self.body.3).max(0.0);
        self.scroll = (self.scroll + dy).clamp(0.0, max);
    }

    fn ensure_visible(&mut self, slot: usize) {
        let cols = self.cols();
        let (_, th) = self.tile_size();
        let row = slot / cols;
        let top = PAD + row as f32 * (th + GAP);
        let bottom = top + th + PAD;
        if top < self.scroll {
            self.scroll = (top - PAD).max(0.0);
        } else if bottom > self.scroll + self.body.3 {
            self.scroll = (bottom - self.body.3).max(0.0);
        }
        self.scroll_by(0.0);
    }

    fn poll_thumbnails(&mut self, dc: &ID2D1DeviceContext) -> (bool, bool) {
        let Some(rx) = &self.incoming else {
            return (false, false);
        };
        let mut changed = false;
        let mut disconnected = false;
        loop {
            match rx.try_recv() {
                Ok((idx, thumb, detail)) => {
                    if let Some(entry) = self.entries.get_mut(idx) {
                        entry.loaded = true;
                        let minimized = detail.contains("Minimized");
                        if !detail.is_empty() {
                            entry.choice.detail = detail;
                        }
                        if let Some(t) = thumb {
                            entry.thumb = bgra_bitmap(dc, t.width, t.height, &t.pixels)
                                .map(|bmp| (t.width, t.height, bmp));
                        } else if minimized {
                            entry.thumb = None;
                        }
                        changed = true;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if disconnected {
            self.incoming = None;
        }
        (changed, self.incoming.is_some())
    }

    fn part_rect(&self, part: Part) -> Option<Rect> {
        let (cx, cy, cw, ch) = self.card;
        let foot_y = cy + ch - FOOT_H;
        match part {
            Part::Close => Some((cx + cw - PAD - 28.0, cy + (HEAD_H - 28.0) / 2.0, 28.0, 28.0)),
            Part::Refresh => Some((
                cx + cw - PAD - 28.0 - 8.0 - 28.0,
                cy + (HEAD_H - 28.0) / 2.0,
                28.0,
                28.0,
            )),
            Part::Tab(tab) => {
                let track_x = cx + PAD;
                let track_y = cy + HEAD_H + 4.0;
                let track_w = (cw - 2.0 * PAD).min(300.0);
                let half = (track_w - 6.0) / 2.0;
                let x = if tab == Tab::Screens {
                    track_x + 3.0
                } else {
                    track_x + 3.0 + half
                };
                Some((x, track_y + 3.0, half, 30.0))
            }
            Part::Item(slot) => {
                let cols = self.cols();
                let (tw, th) = self.tile_size();
                let col = slot % cols;
                let row = slot / cols;
                let x = self.body.0 + PAD + col as f32 * (tw + GAP);
                let y = self.body.1 + PAD + row as f32 * (th + GAP) - self.scroll;
                Some((x, y, tw, th))
            }
            Part::AudioToggle => {
                let left = cx + PAD - 6.0;
                let right = cx + cw - PAD - 92.0 - 8.0 - 84.0 - 12.0;
                let w = (right - left).max(120.0);
                Some((left, foot_y + 11.0, w, FOOT_H - 22.0))
            }
            Part::Cancel => Some((
                cx + cw - PAD - 92.0 - 8.0 - 84.0,
                foot_y + (FOOT_H - 36.0) / 2.0,
                84.0,
                36.0,
            )),
            Part::Share => Some((
                cx + cw - PAD - 92.0,
                foot_y + (FOOT_H - 36.0) / 2.0,
                92.0,
                36.0,
            )),
        }
    }

    fn hit(&self, px: f32, py: f32) -> Option<Part> {
        for part in [
            Part::Close,
            Part::Refresh,
            Part::Tab(Tab::Screens),
            Part::Tab(Tab::Windows),
            Part::AudioToggle,
            Part::Cancel,
            Part::Share,
        ] {
            if self.part_rect(part).is_some_and(|r| contains(r, px, py)) {
                return Some(part);
            }
        }
        if contains(self.body, px, py) {
            let count = self.active_indices().len();
            for slot in 0..count {
                if self
                    .part_rect(Part::Item(slot))
                    .is_some_and(|r| contains(r, px, py))
                {
                    return Some(Part::Item(slot));
                }
            }
        }
        None
    }

    fn selected_choice(&self) -> Option<(ShareSource, String, bool)> {
        let entry = self.entries.get(self.selected?)?;
        let audio = self.audio_supported && self.audio_enabled;
        Some((
            entry.choice.source.clone(),
            entry.choice.title.clone(),
            audio,
        ))
    }

    fn draw(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        let (scrim_hex, scrim_alpha) = scrim();
        unsafe {
            dc.Clear(Some(&gfx::color(scrim_hex, scrim_alpha)));
        }

        let (cx, cy, cw, ch) = self.card;
        let card_r = rect(cx, cy, cx + cw, cy + ch);
        fill_round(dc, card_r, RADIUS_DIALOG, &g.brushes.raised);
        stroke_round(dc, card_r, RADIUS_DIALOG, &g.brushes.border);

        // Header: icon badge, title, refresh and close buttons.
        let badge = rect(cx + PAD, cy + 14.0, cx + PAD + 28.0, cy + 42.0);
        let badge_fill =
            unsafe { dc.CreateSolidColorBrush(&gfx::color(voice_green(), 0.14), None)? };
        fill_round(dc, badge, RADIUS_ITEM, &badge_fill);
        icons::draw(
            dc,
            Icon::ScreenShare,
            rect(cx + PAD + 6.0, cy + 20.0, cx + PAD + 22.0, cy + 36.0),
            voice_green(),
            1.0,
        );
        let title_l = g.layout(
            &gfx::wide("Share your screen"),
            &g.formats.dialog_title,
            cw - 140.0,
        )?;
        let tm = gfx::metrics(&title_l);
        text::draw(
            dc,
            &title_l,
            cx + PAD + 38.0,
            cy + (HEAD_H - tm.height) / 2.0,
            &g.brushes.text,
        );

        for (part, icon) in [(Part::Refresh, Icon::Retry), (Part::Close, Icon::Close)] {
            if let Some((bx, by, bw, bh)) = self.part_rect(part) {
                let hovered = self.hover == Some(part);
                let pressed = hovered && self.pressed == Some(part);
                let r = rect(bx, by, bx + bw, by + bh);
                if pressed {
                    fill_round(dc, r, RADIUS, &g.brushes.pressed);
                } else if hovered {
                    fill_round(dc, r, RADIUS, &g.brushes.hover);
                }
                icons::draw(
                    dc,
                    icon,
                    rect(bx + 6.0, by + 6.0, bx + bw - 6.0, by + bh - 6.0),
                    if hovered {
                        crate::theme::text()
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                );
            }
        }

        // Segmented tabs: Screens (N) | Windows (M)
        let screens_n = self.tab_indices(Tab::Screens).len();
        let windows_n = self.tab_indices(Tab::Windows).len();
        let track_x = cx + PAD;
        let track_y = cy + HEAD_H + 4.0;
        let track_w = (cw - 2.0 * PAD).min(300.0);
        let track_r = rect(track_x, track_y, track_x + track_w, track_y + 36.0);
        fill_round(dc, track_r, RADIUS, &g.brushes.surface);
        stroke_round(dc, track_r, RADIUS, &g.brushes.border);
        for (tab, caption) in [
            (Tab::Screens, format!("Screens ({screens_n})")),
            (Tab::Windows, format!("Windows ({windows_n})")),
        ] {
            if let Some((tx, ty, tw, th)) = self.part_rect(Part::Tab(tab)) {
                let active = self.tab == tab;
                let hovered = self.hover == Some(Part::Tab(tab));
                let pressed = hovered && self.pressed == Some(Part::Tab(tab));
                let r = rect(tx, ty, tx + tw, ty + th);
                if active {
                    fill_round(dc, r, RADIUS_ITEM, &g.brushes.composer);
                    stroke_round(dc, r, RADIUS_ITEM, &g.brushes.border);
                } else if pressed {
                    fill_round(dc, r, RADIUS_ITEM, &g.brushes.pressed);
                } else if hovered {
                    fill_round(dc, r, RADIUS_ITEM, &g.brushes.hover);
                }
                let l = g.layout(&gfx::wide(&caption), &g.formats.button, tw)?;
                let m = gfx::metrics(&l);
                text::draw(
                    dc,
                    &l,
                    tx + (tw - m.widthIncludingTrailingWhitespace) / 2.0,
                    ty + (th - m.height) / 2.0,
                    if active || hovered {
                        &g.brushes.text
                    } else {
                        &g.brushes.muted
                    },
                );
            }
        }

        // Top separator above grid.
        unsafe {
            dc.FillRectangle(
                &rect(cx + 1.0, self.body.1 - 1.0, cx + cw - 1.0, self.body.1),
                &g.brushes.border,
            );
        }

        // Clipped scrollable Alt-Tab thumbnail grid.
        let body_clip = rect(
            self.body.0,
            self.body.1,
            self.body.0 + self.body.2,
            self.body.1 + self.body.3,
        );
        unsafe {
            dc.PushAxisAlignedClip(&body_clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let indices = self.active_indices();
        if indices.is_empty() {
            let empty = match self.tab {
                Tab::Screens => "No screens available to share.",
                Tab::Windows => "No open windows available to share.",
            };
            let l = g.layout(&gfx::wide(empty), &g.formats.body, self.body.2 - 2.0 * PAD)?;
            let m = gfx::metrics(&l);
            text::draw(
                dc,
                &l,
                self.body.0 + (self.body.2 - m.widthIncludingTrailingWhitespace) / 2.0,
                self.body.1 + (self.body.3 - m.height) / 2.0,
                &g.brushes.muted,
            );
        } else {
            let check_bg = g.solid(terracotta_bright())?;
            let sel_stroke = g.solid(terracotta_bright())?;
            let thumb_bg = g.solid(blackout())?;
            for (slot, &entry_idx) in indices.iter().enumerate() {
                let Some((tx, ty, tw, th)) = self.part_rect(Part::Item(slot)) else {
                    continue;
                };
                if ty + th < self.body.1 || ty > self.body.1 + self.body.3 {
                    continue;
                }
                let entry = &self.entries[entry_idx];
                let selected = self.selected == Some(entry_idx);
                let hovered = self.hover == Some(Part::Item(slot));
                let pressed = hovered && self.pressed == Some(Part::Item(slot));
                let tile_r = rect(tx, ty, tx + tw, ty + th);
                fill_round(
                    dc,
                    tile_r,
                    RADIUS_CARD - 4.0,
                    if pressed && !selected {
                        &g.brushes.pressed
                    } else if hovered || selected {
                        &g.brushes.composer
                    } else {
                        &g.brushes.surface
                    },
                );
                if selected {
                    unsafe {
                        dc.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: tile_r,
                                radiusX: RADIUS_CARD - 4.0,
                                radiusY: RADIUS_CARD - 4.0,
                            },
                            &sel_stroke,
                            2.0,
                            None,
                        );
                    }
                } else {
                    stroke_round(
                        dc,
                        tile_r,
                        RADIUS_CARD - 4.0,
                        if hovered {
                            &g.brushes.muted
                        } else {
                            &g.brushes.border
                        },
                    );
                }

                // 16:9 thumbnail frame.
                let thumb_x = tx + 6.0;
                let thumb_y = ty + 6.0;
                let thumb_w = tw - 12.0;
                let thumb_h = (th - 6.0 - CAPTION_H).max(40.0);
                let thumb_r = rect(thumb_x, thumb_y, thumb_x + thumb_w, thumb_y + thumb_h);
                fill_round(dc, thumb_r, RADIUS_ITEM, &thumb_bg);

                if let Some((bw, bh, bmp)) = &entry.thumb {
                    let scale = (thumb_w / *bw as f32).min(thumb_h / *bh as f32);
                    let dw = (*bw as f32 * scale).round();
                    let dh = (*bh as f32 * scale).round();
                    let dx = thumb_x + (thumb_w - dw) / 2.0;
                    let dy = thumb_y + (thumb_h - dh) / 2.0;
                    unsafe {
                        dc.PushAxisAlignedClip(&thumb_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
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
                    icons::draw(
                        dc,
                        Icon::ScreenShare,
                        rect(
                            thumb_x + (thumb_w - 22.0) / 2.0,
                            thumb_y + (thumb_h - 36.0) / 2.0,
                            thumb_x + (thumb_w + 22.0) / 2.0,
                            thumb_y + (thumb_h - 14.0) / 2.0,
                        ),
                        text_muted(),
                        0.55,
                    );
                    let status = if !entry.loaded {
                        "Loading preview\u{2026}"
                    } else if entry.choice.detail.contains("Minimized") {
                        "Minimized"
                    } else {
                        "Preview unavailable"
                    };
                    let sl =
                        g.layout(&gfx::wide(status), &g.formats.direct_note, thumb_w - 16.0)?;
                    let sm = gfx::metrics(&sl);
                    text::draw(
                        dc,
                        &sl,
                        thumb_x + (thumb_w - sm.widthIncludingTrailingWhitespace) / 2.0,
                        thumb_y + thumb_h / 2.0 + 4.0,
                        &g.brushes.muted,
                    );
                }

                // Selected checkmark badge in top-right corner of thumbnail.
                if selected {
                    let bx = thumb_x + thumb_w - 24.0;
                    let by = thumb_y + 6.0;
                    fill_round(dc, rect(bx, by, bx + 18.0, by + 18.0), 9.0, &check_bg);
                    icons::draw(
                        dc,
                        Icon::Check,
                        rect(bx + 3.0, by + 3.0, bx + 15.0, by + 15.0),
                        blackout(),
                        1.0,
                    );
                }

                // Caption: title + detail (resolution or app name).
                let cap_x = tx + 10.0;
                let cap_y = thumb_y + thumb_h + 6.0;
                let cap_w = (tw - 20.0).max(20.0);
                let title = g.layout(
                    &gfx::wide(&entry.choice.title),
                    &g.formats.direct_name,
                    cap_w,
                )?;
                unsafe {
                    title.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    dc.PushAxisAlignedClip(
                        &rect(cap_x, cap_y, cap_x + cap_w, cap_y + 18.0),
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                }
                text::draw(dc, &title, cap_x, cap_y, &g.brushes.text);
                unsafe {
                    dc.PopAxisAlignedClip();
                }

                let detail_str = if !entry.choice.detail.is_empty() {
                    entry.choice.detail.as_str()
                } else if matches!(entry.choice.source, ShareSource::Screen(_)) {
                    "Display"
                } else {
                    "Application window"
                };
                let detail = g.layout(&gfx::wide(detail_str), &g.formats.direct_note, cap_w)?;
                unsafe {
                    detail.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    dc.PushAxisAlignedClip(
                        &rect(cap_x, cap_y + 18.0, cap_x + cap_w, cap_y + 34.0),
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                }
                text::draw(dc, &detail, cap_x, cap_y + 18.0, &g.brushes.muted);
                unsafe {
                    dc.PopAxisAlignedClip();
                }
            }
        }

        // Subtle scrollbar thumb when scrollable.
        if self.content_h > self.body.3 + 1.0 {
            let ratio = self.body.3 / self.content_h;
            let thumb_h = (self.body.3 * ratio).max(28.0);
            let max_scroll = (self.content_h - self.body.3).max(1.0);
            let track = (self.body.3 - thumb_h - 8.0).max(1.0);
            let ty = self.body.1 + 4.0 + (self.scroll / max_scroll) * track;
            let tx = self.body.0 + self.body.2 - 7.0;
            fill_round(
                dc,
                rect(tx, ty, tx + 4.0, ty + thumb_h),
                2.0,
                &g.brushes.border,
            );
        }
        unsafe {
            dc.PopAxisAlignedClip();
        }

        // Bottom separator above footer.
        let foot_y = cy + ch - FOOT_H;
        unsafe {
            dc.FillRectangle(
                &rect(cx + 1.0, foot_y, cx + cw - 1.0, foot_y + 1.0),
                &g.brushes.border,
            );
        }

        // Footer left: Share audio toggle switch + description.
        if let Some((ax, ay, aw, ah)) = self.part_rect(Part::AudioToggle) {
            let on = self.audio_supported && self.audio_enabled;
            let hovered = self.hover == Some(Part::AudioToggle) && self.audio_supported;
            let pressed = hovered && self.pressed == Some(Part::AudioToggle);
            if pressed {
                fill_round(
                    dc,
                    rect(ax, ay, ax + aw, ay + ah),
                    RADIUS,
                    &g.brushes.pressed,
                );
            } else if hovered {
                fill_round(dc, rect(ax, ay, ax + aw, ay + ah), RADIUS, &g.brushes.hover);
            }
            let sw_x = ax + 6.0;
            let sw_y = ay + (ah - 20.0) / 2.0;
            let sw_r = rect(sw_x, sw_y, sw_x + 36.0, sw_y + 20.0);
            let track_brush = g.solid(if on { terracotta() } else { border() })?;
            fill_round(dc, sw_r, 10.0, &track_brush);
            let knob_x = if on { sw_x + 18.0 } else { sw_x + 2.0 };
            let knob_brush = g.solid(if on { action() } else { text_muted() })?;
            fill_round(
                dc,
                rect(knob_x, sw_y + 2.0, knob_x + 16.0, sw_y + 18.0),
                8.0,
                &knob_brush,
            );

            let icon_x = sw_x + 44.0;
            let icon_y = ay + (ah - 16.0) / 2.0;
            icons::draw(
                dc,
                if on { Icon::Volume } else { Icon::VolumeX },
                rect(icon_x, icon_y, icon_x + 16.0, icon_y + 16.0),
                if on { voice_green() } else { text_muted() },
                if self.audio_supported { 1.0 } else { 0.5 },
            );

            let lx = icon_x + 22.0;
            let lw = (ax + aw - 6.0 - lx).max(40.0);
            let title = g.layout(&gfx::wide("Share audio"), &g.formats.direct_name, lw)?;
            text::draw(
                dc,
                &title,
                lx,
                ay + 4.0,
                if self.audio_supported {
                    &g.brushes.text
                } else {
                    &g.brushes.muted
                },
            );
            let selected_is_window = self
                .selected
                .and_then(|i| self.entries.get(i))
                .is_some_and(|e| matches!(e.choice.source, ShareSource::Window(_)));
            let sub = if !self.audio_supported {
                "Requires Windows 10 20348+ or Windows 11"
            } else if !self.audio_enabled {
                "Muted for viewers"
            } else if selected_is_window {
                "App sound only (no call echo)"
            } else {
                "System sound (excluding Caper)"
            };
            let sub_l = g.layout(&gfx::wide(sub), &g.formats.direct_note, lw)?;
            unsafe {
                sub_l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                dc.PushAxisAlignedClip(
                    &rect(lx, ay + 22.0, lx + lw, ay + 40.0),
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
            }
            text::draw(dc, &sub_l, lx, ay + 22.0, &g.brushes.muted);
            unsafe {
                dc.PopAxisAlignedClip();
            }
        }

        // Footer right: Cancel + Share buttons.
        if let Some((bx, by, bw, bh)) = self.part_rect(Part::Cancel) {
            let hovered = self.hover == Some(Part::Cancel);
            let pressed = hovered && self.pressed == Some(Part::Cancel);
            let r = rect(bx, by, bx + bw, by + bh);
            if pressed {
                fill_round(dc, r, RADIUS, &g.brushes.pressed);
            } else if hovered {
                fill_round(dc, r, RADIUS, &g.brushes.hover);
            } else {
                fill_round(dc, r, RADIUS, &g.brushes.surface);
            }
            stroke_round(
                dc,
                r,
                RADIUS,
                if hovered {
                    &g.brushes.muted
                } else {
                    &g.brushes.border
                },
            );
            let l = g.layout(&gfx::wide("Cancel"), &g.formats.button, bw)?;
            let m = gfx::metrics(&l);
            text::draw(
                dc,
                &l,
                bx + (bw - m.widthIncludingTrailingWhitespace) / 2.0,
                by + (bh - m.height) / 2.0,
                &g.brushes.text,
            );
        }
        if let Some((bx, by, bw, bh)) = self.part_rect(Part::Share) {
            let enabled = self.selected.is_some();
            let hovered = enabled && self.hover == Some(Part::Share);
            let pressed = enabled && self.pressed == Some(Part::Share);
            let r = rect(bx, by, bx + bw, by + bh);
            let fill = if !enabled {
                g.solid(border())?
            } else if pressed {
                g.solid(palette().action_press)?
            } else if hovered {
                g.solid(action_hover())?
            } else {
                g.solid(action())?
            };
            fill_round(dc, r, RADIUS, &fill);
            let l = g.layout(&gfx::wide("Share"), &g.formats.button, bw)?;
            let m = gfx::metrics(&l);
            text::draw(
                dc,
                &l,
                bx + (bw - m.widthIncludingTrailingWhitespace) / 2.0,
                by + (bh - m.height) / 2.0,
                if enabled {
                    &g.brushes.on_action
                } else {
                    &g.brushes.muted
                },
            );
        }
        Ok(())
    }
}

impl App {
    /// Opens the visual screen/window picker modal.
    pub fn open_share_picker(&mut self) {
        let preferred_tab = self.share_picker.as_ref().map(|p| p.tab);
        let choices = self.share_choices();
        if choices.is_empty() {
            self.share_screen(None, true);
            return;
        }
        self.close_menu();
        self.close_dialog();
        self.close_picker();
        self.close_gifs(false);
        self.set_composer_focus(false);
        let audio_supported = self
            .live
            .as_ref()
            .is_some_and(|l| l.voice.supports_screen_audio());
        let mut picker = Picker::new(choices, audio_supported, preferred_tab);
        picker.relayout(self.w, self.h);
        picker.hover = self.pointer.and_then(|(px, py)| picker.hit(px, py));
        self.share_picker = Some(picker);
        self.clear_hover_under_modal();
        self.dirty.share_picker = true;
        self.need = true;
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_SHARE_PICKER, 50, None);
        }
    }

    pub fn close_share_picker(&mut self) {
        if self.share_picker.take().is_some() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_SHARE_PICKER);
            }
            if let Some((x, y)) = self.pointer {
                self.track_pointer(x, y);
            }
            self.dirty.share_picker = true;
            self.need = true;
        }
    }

    pub fn share_picker_changed(&mut self) {
        if let Some(p) = &mut self.share_picker {
            p.relayout(self.w, self.h);
            p.hover = self.pointer.and_then(|(px, py)| p.hit(px, py));
            self.dirty.share_picker = true;
            self.need = true;
        }
    }

    pub fn share_picker_tick(&mut self) {
        let Some(p) = &mut self.share_picker else {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_SHARE_PICKER);
            }
            return;
        };
        let (changed, more) = p.poll_thumbnails(&self.g.dc);
        if changed {
            self.dirty.share_picker = true;
            self.need = true;
        }
        if !more {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_SHARE_PICKER);
            }
        }
    }

    fn confirm_share_picker(&mut self) {
        let chosen = self.share_picker.as_ref().and_then(Picker::selected_choice);
        self.close_share_picker();
        if let Some(choice) = chosen {
            self.share_screen(Some(choice), false);
        }
    }

    pub fn share_picker_input(
        &mut self,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        x: f32,
        y: f32,
    ) -> Option<Option<LRESULT>> {
        self.share_picker.as_ref()?;
        if msg == WM_MOUSEMOVE {
            self.track_leave();
            self.pointer = Some((x, y));
        }
        let p = self.share_picker.as_mut()?;
        match msg {
            WM_MOUSEMOVE => {
                let hit = p.hit(x, y);
                if hit != p.hover {
                    p.hover = hit;
                    self.dirty.share_picker = true;
                    self.need = true;
                }
                Some(Some(LRESULT(0)))
            }
            WM_MOUSELEAVE => {
                self.tracking = false;
                self.pointer = None;
                if p.hover.take().is_some() {
                    self.dirty.share_picker = true;
                    self.need = true;
                }
                Some(Some(LRESULT(0)))
            }
            WM_SETCURSOR => {
                if (lp.0 & 0xffff) as u32 != HTCLIENT {
                    if p.hover.take().is_some() {
                        self.dirty.share_picker = true;
                        self.need = true;
                    }
                    return Some(None);
                }
                let hit = p.hit(x, y);
                if hit != p.hover {
                    p.hover = hit;
                    self.dirty.share_picker = true;
                    self.need = true;
                }
                let hand = hit.is_some_and(|part| p.clickable(part));
                unsafe {
                    SetCursor(LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }).ok());
                }
                Some(Some(LRESULT(1)))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xffff) as i16;
                p.scroll_by(-f32::from(delta) / 120.0 * WHEEL_STEP as f32);
                p.hover = p.hit(x, y);
                self.dirty.share_picker = true;
                self.need = true;
                Some(Some(LRESULT(0)))
            }
            WM_LBUTTONDOWN => {
                if !contains(p.card, x, y) {
                    self.close_share_picker();
                    return Some(Some(LRESULT(0)));
                }
                let hit = p.hit(x, y);
                p.pressed = hit;
                if let Some(Part::Item(slot)) = hit {
                    let indices = p.active_indices();
                    if let Some(&idx) = indices.get(slot) {
                        p.select(Some(idx));
                    }
                }
                self.dirty.share_picker = true;
                self.need = true;
                Some(Some(LRESULT(0)))
            }
            WM_LBUTTONDBLCLK => {
                match p.hit(x, y) {
                    Some(Part::Item(slot)) => {
                        let indices = p.active_indices();
                        if let Some(&idx) = indices.get(slot) {
                            p.select(Some(idx));
                            self.confirm_share_picker();
                        }
                    }
                    Some(_) => return self.share_picker_input(WM_LBUTTONDOWN, wp, lp, x, y),
                    None => {}
                }
                Some(Some(LRESULT(0)))
            }
            WM_LBUTTONUP => {
                let hit = p.hit(x, y);
                let pressed = p.pressed.take();
                if hit == pressed {
                    match hit {
                        Some(Part::Close | Part::Cancel) => {
                            self.close_share_picker();
                            return Some(Some(LRESULT(0)));
                        }
                        Some(Part::Refresh) => {
                            self.open_share_picker();
                            return Some(Some(LRESULT(0)));
                        }
                        Some(Part::Tab(tab)) if p.tab != tab => {
                            p.set_tab(tab, self.w, self.h);
                            p.hover = p.hit(x, y);
                        }
                        Some(Part::AudioToggle) if p.audio_supported => {
                            p.audio_enabled = !p.audio_enabled;
                        }
                        Some(Part::Share) if p.selected.is_some() => {
                            self.confirm_share_picker();
                            return Some(Some(LRESULT(0)));
                        }
                        _ => {}
                    }
                }
                self.dirty.share_picker = true;
                self.need = true;
                Some(Some(LRESULT(0)))
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                if p.pressed.take().is_some() {
                    self.dirty.share_picker = true;
                    self.need = true;
                }
                Some(Some(LRESULT(0)))
            }
            WM_KEYDOWN => {
                let key = VIRTUAL_KEY(wp.0 as u16);
                match key {
                    VK_ESCAPE => self.close_share_picker(),
                    VK_RETURN if p.selected.is_some() => self.confirm_share_picker(),
                    VK_TAB => {
                        let next = if p.tab == Tab::Screens {
                            Tab::Windows
                        } else {
                            Tab::Screens
                        };
                        p.set_tab(next, self.w, self.h);
                        p.hover = self.pointer.and_then(|(px, py)| p.hit(px, py));
                        self.dirty.share_picker = true;
                        self.need = true;
                    }
                    VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => {
                        let indices = p.active_indices();
                        if !indices.is_empty() {
                            let cols = p.cols();
                            let cur = p
                                .selected
                                .and_then(|sel| indices.iter().position(|&i| i == sel))
                                .unwrap_or(0);
                            let next = match key {
                                VK_LEFT => cur.saturating_sub(1),
                                VK_RIGHT => (cur + 1).min(indices.len() - 1),
                                VK_UP => cur.saturating_sub(cols),
                                _ => (cur + cols).min(indices.len() - 1),
                            };
                            p.select(Some(indices[next]));
                            p.ensure_visible(next);
                            self.dirty.share_picker = true;
                            self.need = true;
                        }
                    }
                    _ => {}
                }
                Some(Some(LRESULT(0)))
            }
            WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONDBLCLK | WM_MOUSEHWHEEL
            | WM_CONTEXTMENU | WM_CHAR => Some(Some(LRESULT(0))),
            _ => None,
        }
    }

    pub fn draw_share_picker(&mut self, modal_open_before: bool) -> Result<()> {
        if !std::mem::take(&mut self.dirty.share_picker) {
            return Ok(());
        }
        let s = self.scale;
        let px = |v: f32| (v * s).ceil().max(1.0) as u32;
        let g = &self.g;
        let Some(p) = &self.share_picker else {
            return self.share_picker_p.hide();
        };
        let settle = modal_open_before && self.share_picker_p.surface.is_none();
        self.share_picker_p.ensure(g, px(self.w), px(self.h))?;
        if settle {
            self.share_picker_p.offset_settled(0.0, 0.0)?;
        } else {
            self.share_picker_p.offset(0.0, 0.0)?;
        }
        self.share_picker_p.draw(s, |dc| p.draw(g, dc))
    }
}
