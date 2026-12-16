//! Browse channels, quick switcher, keyboard shortcuts, and hybrid Search dialog.
use crate::App;
use crate::composer::LINE;
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::overlay::{CARD_PAD, Dialog, Kind, Part};
use crate::theme::{RADIUS, RADIUS_ITEM, RADIUS_PILL, RADIUS_SMALL};
use caper_client::search::{SearchScope, SearchSort, SearchThumbnail};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::Result;

const WIDTH: f32 = 520.0;
const SEARCH_WIDTH: f32 = 680.0;
const ROW_H: f32 = 48.0;
const FIELD_H: f32 = 42.0;
const FIELD_PAD_X: f32 = 10.0;
const CLOSE: f32 = 32.0;

pub const SEARCH_SCOPE: u8 = 0;
pub const SEARCH_SORT_BASE: u8 = 1;
pub const SEARCH_HAS_BASE: u8 = 10;
pub const SEARCH_MORE: u8 = 20;

const SEARCH_SORTS: &[(SearchSort, &str)] = &[
    (SearchSort::Relevant, "Relevant"),
    (SearchSort::Newest, "Newest"),
    (SearchSort::Oldest, "Oldest"),
];

const SEARCH_HAS: &[(&str, &str)] = &[
    ("image", "Image"),
    ("video", "Video"),
    ("voice", "Voice"),
    ("emoji", "Emoji"),
    ("file", "File"),
    ("link", "Link"),
    ("pin", "Pinned"),
];

/// What a row opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A channel, in this space.
    Channel(String),
    Direct,
    Space,
    /// Someone you have no DM with yet, by username: opening starts one.
    Person(String),
    /// A line of the keyboard shortcuts sheet (Ctrl+/): opening closes it.
    Shortcut,
    /// A message hit returned by hybrid search (Ctrl+F), holding its channel ID.
    Message(String),
}

/// Rich display metadata for a hybrid Search result card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchMeta {
    pub author: String,
    pub location: String,
    pub badge: Option<String>,
    pub snippet: String,
    pub filename: Option<String>,
    pub thumb: Option<SearchThumbnail>,
}

/// The keyboard shortcuts sheet's lines: what each does, and its keys.
const SHORTCUTS: &[(&str, &str)] = &[
    ("Search messages, media, and files", "Ctrl+F"),
    ("Quick switcher", "Ctrl+K"),
    (
        "Previous or next conversation",
        "Alt+\u{2191} / Alt+\u{2193}",
    ),
    (
        "Previous or next unread conversation",
        "Alt+Shift+\u{2191} / Alt+Shift+\u{2193}",
    ),
    ("Mark as read", "Esc"),
    (
        "Edit your last message (in an empty message box)",
        "\u{2191}",
    ),
    ("Jump to latest (from the messages)", "End"),
    ("New line", "Shift+Enter"),
    ("Bold, italic, underline, code", "Ctrl+B / I / U / E"),
    ("Mute or unmute (in a call)", "Ctrl+Shift+M"),
    ("Deafen or undeafen (in a call)", "Ctrl+Shift+D"),
    ("Settings", "Ctrl+,"),
    (
        "Zoom in, out, reset",
        "Ctrl+= / Ctrl+\u{2212} / Ctrl+scroll / Ctrl+0",
    ),
    ("Keyboard shortcuts", "Ctrl+/"),
];

/// One of the space's channels, or in the quick switcher / search, any hit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub private: bool,
    pub joined: bool,
    pub unread: bool,
    /// The switcher's second line: the space, a username, or "Space".
    pub detail: String,
    /// Other names the switcher matches, such as a username.
    pub alternates: Vec<String>,
    pub target: Target,
    /// Present on hybrid Search hits: structured author/location/badge/thumbnail.
    pub search: Option<SearchMeta>,
}

impl Row {
    fn height(&self) -> f32 {
        let Some(meta) = &self.search else {
            return ROW_H;
        };
        let mut h: f32 = 30.0; // top pad + meta line + gap
        if !meta.snippet.is_empty() {
            h += 24.0;
        }
        if let Some(thumb) = &meta.thumb {
            h += if thumb.emoji { 50.0 } else { 76.0 };
        }
        if meta.filename.is_some() {
            h += 18.0;
        }
        (h + 8.0).max(58.0)
    }
}

/// What the dialog browses: the open space and its channels, the quick
/// switcher (Ctrl+K), the keyboard shortcuts sheet (Ctrl+/), or hybrid Search (Ctrl+F).
pub struct Browse {
    pub space: String,
    pub space_name: String,
    pub rows: Vec<Row>,
    /// Whether you own the space: each row then has Manage.
    pub owner: bool,
    pub switcher: bool,
    /// The keyboard shortcuts sheet: the switcher's list of `SHORTCUTS`.
    pub help: bool,
    /// Hybrid message/media/file search (Ctrl+F); rows are supplied by the API.
    pub search: bool,
    /// Whether a hybrid search request is currently in flight.
    pub searching: bool,
    pub search_scope: SearchScope,
    pub search_sort: SearchSort,
    pub search_sort_touched: bool,
    pub search_has: Vec<String>,
    pub search_has_more: bool,
}

impl Browse {
    /// The rows the search shows, as web filters them: its text without a
    /// leading `#` (people type the name as it is shown), in the name.
    pub fn shown(&self, query: &str) -> Vec<&Row> {
        if self.search {
            return self.rows.iter().collect();
        }
        if self.switcher {
            let ranked = caper_client::switcher::rank(
                self.rows.iter().map(|r| {
                    (
                        std::iter::once(r.name.as_str())
                            .chain(r.alternates.iter().map(String::as_str)),
                        r.unread,
                    )
                }),
                query,
            );
            return ranked.into_iter().take(50).map(|k| &self.rows[k]).collect();
        }
        let query = query.trim().trim_start_matches('#').trim().to_lowercase();
        self.rows
            .iter()
            .filter(|r| r.name.to_lowercase().contains(&query))
            .collect()
    }

    pub fn scope_label(&self) -> String {
        match self.search_scope {
            SearchScope::All => "Everywhere \u{25BE}".into(),
            SearchScope::Space if !self.space_name.is_empty() => {
                format!("Only in {} \u{25BE}", self.space_name)
            }
            SearchScope::Space => "This space \u{25BE}".into(),
            SearchScope::Direct => "Direct messages \u{25BE}".into(),
        }
    }

    pub fn effective_sort(&self, query: &str) -> SearchSort {
        if self.search_sort_touched {
            self.search_sort
        } else if query.trim().is_empty() {
            SearchSort::Newest
        } else {
            SearchSort::Relevant
        }
    }
}

fn layout(g: &Gfx, text: &str, format: &IDWriteTextFormat, w: f32) -> Result<IDWriteTextLayout> {
    g.layout(&gfx::wide(text), format, w.max(1.0))
}

fn single_line(
    g: &Gfx,
    text: &str,
    format: &IDWriteTextFormat,
    w: f32,
) -> Result<IDWriteTextLayout> {
    let l = layout(g, text, format, w)?;
    unsafe {
        l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let sign = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        l.SetTrimming(&sign, &g.dwrite.CreateEllipsisTrimmingSign(format)?)?;
    }
    Ok(l)
}

fn height(l: &IDWriteTextLayout) -> f32 {
    gfx::metrics(l).height
}

fn width_of(l: &IDWriteTextLayout) -> f32 {
    gfx::metrics(l).widthIncludingTrailingWhitespace.ceil()
}

impl Dialog {
    pub fn browse(browse: Browse) -> Self {
        let field = crate::composer::Composer {
            focused: true,
            caret_on: true,
            ..Default::default()
        };
        let mut d = Self::new(Kind::Browse, None, field);
        d.browse = Some(Box::new(browse));
        d
    }

    /// Whether this is the keyboard shortcuts sheet.
    pub fn shortcut_help(&self) -> bool {
        self.switcher() && self.browse.as_ref().is_some_and(|b| b.help)
    }

    /// Whether this is hybrid message/media search (Ctrl+F).
    pub fn is_search(&self) -> bool {
        self.kind == Kind::Browse && self.browse.as_ref().is_some_and(|b| b.search)
    }

    /// Whether this is the quick switcher (or the shortcuts sheet, which
    /// lists and filters the same way) rather than Browse channels.
    pub fn switcher(&self) -> bool {
        self.kind == Kind::Browse && self.browse.as_ref().is_some_and(|b| b.switcher)
    }

    /// The switcher's highlighted row, kept on the list as it narrows.
    pub fn switcher_selected(&self) -> usize {
        self.selected
            .min(self.browse_shown().len().saturating_sub(1))
    }

    pub fn browse_target_count(&self) -> usize {
        self.browse_shown().len()
    }

    /// Scrolls the switcher's highlighted row into the list's view.
    pub fn reveal_switcher_row(&mut self) {
        let k = self.switcher_selected();
        let (top, row_h) = if self.is_search() {
            let shown = self.browse_shown();
            let y: f32 = shown.iter().take(k).map(|r| r.height() + 4.0).sum();
            let h = shown.get(k).map_or(ROW_H, |r| r.height());
            (y, h)
        } else {
            (k as f32 * ROW_H, ROW_H)
        };
        let view = self.body.3;
        if top < self.scroll {
            self.scroll = top;
        } else if top + row_h > self.scroll + view {
            self.scroll = top + row_h - view;
        }
    }

    /// Shown row `k`, for the switcher to open.
    pub fn browse_target(&self, k: usize) -> Option<Row> {
        self.browse_shown().get(k).map(|r| (*r).clone())
    }

    fn browse_shown(&self) -> Vec<&Row> {
        let query = self.draft();
        self.browse
            .as_ref()
            .map_or_else(Vec::new, |b| b.shown(&query))
    }

    /// Shown row `k`'s accessible name, as web's button.
    pub fn browse_row_name(&self, k: usize) -> String {
        if self.switcher() {
            return self.browse_shown().get(k).map_or_else(String::new, |r| {
                format!(
                    "{}, {}{}",
                    r.name,
                    r.detail,
                    if r.unread { ", unread" } else { "" }
                )
            });
        }
        self.browse_shown().get(k).map_or_else(String::new, |r| {
            format!(
                "Preview #{}{}{}",
                r.name,
                if r.private { ", private" } else { "" },
                if r.unread { ", unread activity" } else { "" }
            )
        })
    }

    /// Shown row `k`'s Manage button's name, as web's.
    pub fn browse_manage_name(&self, k: usize) -> String {
        self.browse_shown()
            .get(k)
            .map_or_else(String::new, |r| format!("Manage {}", r.name))
    }

    /// Accessible name for a hybrid Search control button.
    pub fn search_control_name(&self, slot: u8) -> String {
        let Some(b) = self.browse.as_ref() else {
            return String::new();
        };
        if slot == SEARCH_SCOPE {
            return format!("Search scope: {}", b.scope_label());
        }
        if slot >= SEARCH_SORT_BASE && (slot - SEARCH_SORT_BASE) < SEARCH_SORTS.len() as u8 {
            return format!(
                "Sort by {}",
                SEARCH_SORTS[(slot - SEARCH_SORT_BASE) as usize].1
            );
        }
        if slot >= SEARCH_HAS_BASE && (slot - SEARCH_HAS_BASE) < SEARCH_HAS.len() as u8 {
            return format!("Filter {}", SEARCH_HAS[(slot - SEARCH_HAS_BASE) as usize].1);
        }
        if slot == SEARCH_MORE {
            return "Load more results".into();
        }
        String::new()
    }

    /// The note when no row is shown.
    pub fn browse_empty(&self) -> &'static str {
        if self.is_search() {
            let has_filters = self
                .browse
                .as_ref()
                .is_some_and(|b| !b.search_has.is_empty());
            return if self.draft().trim().is_empty() && !has_filters {
                "Try a phrase, describe a photo (like \u{201C}red car\u{201D}), or pick a filter."
            } else if self.browse.as_ref().is_some_and(|b| b.searching) {
                "Searching\u{2026}"
            } else {
                "No matches."
            };
        }
        if self.switcher() {
            return if self.draft().trim().is_empty() {
                "Nothing to switch to yet."
            } else {
                "No matches."
            };
        }
        if self.draft().trim().is_empty() {
            "This space has no channels yet."
        } else {
            "No channels match your search."
        }
    }

    /// Shown row `k`'s channel, for opening it.
    pub fn browse_row(&self, k: usize) -> Option<(String, String)> {
        let b = self.browse.as_ref()?;
        let r = self.browse_shown().get(k).map(|r| r.id.clone())?;
        Some((b.space.clone(), r))
    }

    /// Close, the heading and note, the search input, controls (for Search),
    /// then the rows in a body that scrolls once it fills the room.
    pub(crate) fn relayout_browse(&mut self, g: &Gfx, w: f32, h: f32) -> Result<()> {
        let max_w = if self.is_search() {
            SEARCH_WIDTH
        } else {
            WIDTH
        };
        let card_w = max_w.min(w - 48.0).max(240.0);
        let inner = card_w - 2.0 * CARD_PAD;
        let mut parts = Vec::new();
        let mut y = if self.is_search() {
            // Like web's SearchDialog: input bar + Close button sit right at the top, no redundant title/subtitle.
            let field_w = (inner - CLOSE - 8.0).max(160.0);
            self.field
                .relayout_with(g, &g.formats.composer, 15.0, field_w - 2.0 * FIELD_PAD_X)?;
            parts.push((Part::Field, (0.0, 0.0, field_w, FIELD_H)));
            parts.push((
                Part::Close,
                (inner - CLOSE, (FIELD_H - CLOSE) / 2.0, CLOSE, CLOSE),
            ));
            FIELD_H + 10.0
        } else {
            parts.push((Part::Close, (inner - CLOSE, 0.0, CLOSE, CLOSE)));
            let title = layout(
                g,
                &self.title(),
                &g.formats.dialog_title,
                inner - CLOSE - 8.0,
            )?;
            parts.push((Part::Title, (0.0, 0.0, inner - CLOSE - 8.0, height(&title))));
            let mut y = height(&title).max(CLOSE) + 2.0;
            let note = layout(g, &self.note(), &g.formats.dialog_note, inner)?;
            parts.push((Part::Note, (0.0, y, inner, height(&note))));
            y += height(&note) + 10.0;
            self.field
                .relayout_with(g, &g.formats.composer, 15.0, inner - 2.0 * FIELD_PAD_X)?;
            parts.push((Part::Field, (0.0, y, inner, FIELD_H)));
            y + FIELD_H + 10.0
        };

        if self.is_search() {
            // Controls row 1: Scope pill on the left, Sort tabs on the right.
            let scope_label = self
                .browse
                .as_ref()
                .map_or_else(|| "Everywhere \u{25BE}".to_owned(), |b| b.scope_label());
            let scope_l = single_line(g, &scope_label, &g.formats.direct_note, inner * 0.5)?;
            let scope_w = (width_of(&scope_l) + 20.0).min(inner * 0.52).max(96.0);
            parts.push((Part::SearchControl(SEARCH_SCOPE), (0.0, y, scope_w, 26.0)));

            let mut sort_widths = Vec::with_capacity(SEARCH_SORTS.len());
            for &(_, label) in SEARCH_SORTS {
                let sl = single_line(g, label, &g.formats.direct_note, 120.0)?;
                sort_widths.push(width_of(&sl) + 16.0);
            }
            let total_sort_w: f32 = sort_widths.iter().sum::<f32>()
                + (SEARCH_SORTS.len().saturating_sub(1) as f32) * 4.0;
            let mut sx = (inner - total_sort_w).max(scope_w + 8.0);
            for (i, sw) in sort_widths.into_iter().enumerate() {
                if sx + sw <= inner + 1.0 {
                    parts.push((
                        Part::SearchControl(SEARCH_SORT_BASE + i as u8),
                        (sx, y, sw, 26.0),
                    ));
                }
                sx += sw + 4.0;
            }
            y += 34.0;

            // Controls row 2: Quick `has:` filter pills.
            let mut px = 0.0;
            for (i, &(_, label)) in SEARCH_HAS.iter().enumerate() {
                let pl = single_line(g, label, &g.formats.time, 100.0)?;
                let pw = width_of(&pl) + 16.0;
                if px + pw <= inner {
                    parts.push((
                        Part::SearchControl(SEARCH_HAS_BASE + i as u8),
                        (px, y, pw, 22.0),
                    ));
                    px += pw + 6.0;
                }
            }
            y += 30.0;
        }

        let body_top = y;
        let shown_heights: Vec<f32> = self.browse_shown().iter().map(|r| r.height()).collect();
        let shown = shown_heights.len();
        if shown == 0 {
            let l = layout(g, self.browse_empty(), &g.formats.dialog_note, inner)?;
            parts.push((Part::Hint, (0.0, y, inner, height(&l))));
        }
        // The owner's rows end with Manage, as on web.
        let owner = self.browse.as_ref().is_some_and(|b| b.owner);
        let row_w = if owner { inner - 44.0 } else { inner };
        let row_gap = if self.is_search() { 4.0 } else { 0.0 };
        let mut cursor_y = y;
        for (k, rh) in shown_heights.iter().copied().enumerate() {
            parts.push((Part::Channel(k), (0.0, cursor_y, row_w, rh)));
            if owner {
                parts.push((
                    Part::ManageRow(k),
                    (inner - 40.0, cursor_y + 8.0, 32.0, 32.0),
                ));
            }
            cursor_y += rh + row_gap;
        }
        let has_more = self
            .browse
            .as_ref()
            .is_some_and(|b| b.search && b.search_has_more && shown > 0);
        if has_more {
            parts.push((
                Part::SearchControl(SEARCH_MORE),
                (0.0, cursor_y + 4.0, inner, 32.0),
            ));
            cursor_y += 40.0;
        }
        let content = (cursor_y - y).max(0.0);
        let view = if self.is_search() {
            let max_body = (h - 64.0 - 2.0 * CARD_PAD - body_top).clamp(120.0, 480.0);
            if shown == 0 {
                44.0
            } else {
                content.min(max_body).max(80.0)
            }
        } else {
            let all = self.browse.as_ref().map_or(0, |b| b.rows.len()).max(1);
            let room = (h - 48.0 - 2.0 * CARD_PAD - body_top).clamp(ROW_H, 6.5 * ROW_H);
            (all as f32 * ROW_H).min(room)
        };
        self.scroll = self.scroll.clamp(0.0, (content - view).max(0.0));
        let card_h = body_top + view + 2.0 * CARD_PAD;
        let cy = if self.is_search() {
            (h * 0.10)
                .clamp(24.0, (h - card_h - 24.0).max(24.0))
                .round()
        } else {
            ((h - card_h) / 2.0).max(24.0).round()
        };
        let (cx, cy) = (((w - card_w) / 2.0).round(), cy);
        self.card = (cx, cy, card_w, card_h);
        for (p, r) in &mut parts {
            r.0 += cx + CARD_PAD;
            r.1 += cy + CARD_PAD;
            if matches!(
                p,
                Part::Channel(_) | Part::ManageRow(_) | Part::SearchControl(SEARCH_MORE)
            ) {
                r.1 -= self.scroll;
            }
        }
        self.body = (cx + CARD_PAD, cy + CARD_PAD + body_top, inner, view);
        self.parts = parts;
        if let Some((fx, fy, _, fh)) = self.part_rect(Part::Field) {
            self.field_origin = (fx + FIELD_PAD_X, fy + (fh - LINE) / 2.0);
        }
        Ok(())
    }

    pub(crate) fn draw_browse(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        let query = self.draft();
        for (part, r) in &self.parts {
            let (x, y, w, h) = *r;
            match *part {
                Part::Title => {
                    let l = layout(g, &self.title(), &g.formats.dialog_title, w)?;
                    crate::text::draw(dc, &l, x, y, &g.brushes.text);
                }
                Part::Note | Part::Hint => {
                    let text = if *part == Part::Note {
                        self.note()
                    } else {
                        self.browse_empty().into()
                    };
                    let l = layout(g, &text, &g.formats.dialog_note, w)?;
                    crate::text::draw(dc, &l, x, y, &g.brushes.muted);
                }
                Part::Close => {
                    let lit = self.hover == Some(Part::Close);
                    if lit {
                        fill_round(dc, rect(x, y, x + w, y + h), RADIUS, &g.brushes.hover);
                    }
                    icons::draw(
                        dc,
                        Icon::Close,
                        rect(x + 8.0, y + 8.0, x + w - 8.0, y + h - 8.0),
                        if lit {
                            crate::theme::text()
                        } else {
                            crate::theme::text_muted()
                        },
                        1.0,
                    );
                }
                Part::Field => {
                    let body = rect(x, y, x + w, y + h);
                    let stroke = if self.field.focused {
                        g.solid(crate::theme::terracotta())?
                    } else if self.hover == Some(Part::Field) {
                        g.solid(crate::theme::terracotta_bright())?
                    } else {
                        g.brushes.border.clone()
                    };
                    fill_round(dc, body, RADIUS, &g.brushes.composer);
                    stroke_round(dc, body, RADIUS, &stroke);
                    unsafe {
                        dc.PushAxisAlignedClip(
                            &rect(x + 2.0, y + 2.0, x + w - 2.0, y + h - 2.0),
                            D2D1_ANTIALIAS_MODE_ALIASED,
                        );
                    }
                    let (ox, oy) = self.text_origin();
                    let hint = if self.is_search() {
                        "Search everywhere — words, photos, videos, emoji\u{2026}"
                    } else if self.shortcut_help() {
                        "Search shortcuts"
                    } else if self.switcher() {
                        "Find a channel, DM, space or person"
                    } else {
                        "Search by name"
                    };
                    let hint = layout(g, hint, &g.formats.composer, 1e6)?;
                    self.field
                        .draw_text(g, dc, ox, oy, Some((&hint, &g.brushes.muted)));
                    unsafe { dc.PopAxisAlignedClip() };
                }
                Part::SearchControl(slot) if slot != SEARCH_MORE => {
                    self.draw_search_control(g, dc, slot, *r, &query)?;
                }
                _ => {}
            }
        }
        let (bx, by, bw, bh) = self.body;
        unsafe {
            dc.PushAxisAlignedClip(&rect(bx, by, bx + bw, by + bh), D2D1_ANTIALIAS_MODE_ALIASED);
        }
        let drawn = self.draw_rows(g, dc);
        unsafe { dc.PopAxisAlignedClip() };
        drawn
    }

    fn draw_search_control(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        slot: u8,
        (x, y, w, h): (f32, f32, f32, f32),
        query: &str,
    ) -> Result<()> {
        let Some(b) = self.browse.as_ref() else {
            return Ok(());
        };
        let hovered = self.hover == Some(Part::SearchControl(slot));
        let box_r = rect(x, y, x + w, y + h);
        if slot == SEARCH_SCOPE {
            let narrowed = b.search_scope != SearchScope::All;
            let fill = if narrowed {
                g.solid(crate::theme::accent_surface())?
            } else if hovered {
                g.brushes.hover.clone()
            } else {
                g.brushes.composer.clone()
            };
            let border = if narrowed {
                g.solid(crate::theme::terracotta())?
            } else {
                g.brushes.border.clone()
            };
            fill_round(dc, box_r, RADIUS_ITEM, &fill);
            stroke_round(dc, box_r, RADIUS_ITEM, &border);
            let label = b.scope_label();
            let l = single_line(g, &label, &g.formats.direct_note, w - 16.0)?;
            let brush = if narrowed {
                g.solid(crate::theme::terracotta_bright())?
            } else if hovered {
                g.brushes.text.clone()
            } else {
                g.brushes.muted.clone()
            };
            crate::text::draw(dc, &l, x + 10.0, y + (h - height(&l)) / 2.0, &brush);
        } else if slot >= SEARCH_SORT_BASE && (slot - SEARCH_SORT_BASE) < SEARCH_SORTS.len() as u8 {
            let (mode, label) = SEARCH_SORTS[(slot - SEARCH_SORT_BASE) as usize];
            let active = b.effective_sort(query) == mode;
            if active || hovered {
                fill_round(
                    dc,
                    box_r,
                    RADIUS_ITEM,
                    if active {
                        &g.brushes.raised
                    } else {
                        &g.brushes.hover
                    },
                );
            }
            if active {
                stroke_round(dc, box_r, RADIUS_ITEM, &g.brushes.border);
            }
            let l = single_line(g, label, &g.formats.direct_note, w - 8.0)?;
            let tw = width_of(&l);
            crate::text::draw(
                dc,
                &l,
                x + (w - tw) / 2.0,
                y + (h - height(&l)) / 2.0,
                if active || hovered {
                    &g.brushes.text
                } else {
                    &g.brushes.muted
                },
            );
        } else if slot >= SEARCH_HAS_BASE && (slot - SEARCH_HAS_BASE) < SEARCH_HAS.len() as u8 {
            let (tag, label) = SEARCH_HAS[(slot - SEARCH_HAS_BASE) as usize];
            let active = b.search_has.iter().any(|t| t == tag);
            let fill = if active {
                g.solid(crate::theme::accent_surface())?
            } else if hovered {
                g.brushes.hover.clone()
            } else {
                g.brushes.composer.clone()
            };
            let border = if active {
                g.solid(crate::theme::terracotta())?
            } else {
                g.brushes.border.clone()
            };
            fill_round(dc, box_r, RADIUS_PILL, &fill);
            stroke_round(dc, box_r, RADIUS_PILL, &border);
            let l = single_line(g, label, &g.formats.time, w - 8.0)?;
            let tw = width_of(&l);
            let brush = if active {
                g.solid(crate::theme::terracotta_bright())?
            } else if hovered {
                g.brushes.text.clone()
            } else {
                g.brushes.muted.clone()
            };
            crate::text::draw(
                dc,
                &l,
                x + (w - tw) / 2.0,
                y + (h - height(&l)) / 2.0,
                &brush,
            );
        }
        Ok(())
    }

    fn draw_rows(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        let (_, by, _, bh) = self.body;
        let shown = self.browse_shown();
        for (part, r) in &self.parts {
            let (x, y, w, h) = *r;
            if *part == Part::SearchControl(SEARCH_MORE) {
                if y > by + bh || y + h < by {
                    continue;
                }
                let hovered = self.hover == Some(*part);
                let box_r = rect(x, y, x + w, y + h);
                fill_round(
                    dc,
                    box_r,
                    RADIUS_ITEM,
                    if hovered {
                        &g.brushes.hover
                    } else {
                        &g.brushes.composer
                    },
                );
                stroke_round(dc, box_r, RADIUS_ITEM, &g.brushes.border);
                let label = if self.browse.as_ref().is_some_and(|b| b.searching) {
                    "Loading\u{2026}"
                } else {
                    "Load more"
                };
                let l = single_line(g, label, &g.formats.direct_note, w - 16.0)?;
                let tw = width_of(&l);
                crate::text::draw(
                    dc,
                    &l,
                    x + (w - tw) / 2.0,
                    y + (h - height(&l)) / 2.0,
                    if hovered {
                        &g.brushes.text
                    } else {
                        &g.brushes.muted
                    },
                );
                continue;
            }
            let Part::Channel(k) = *part else { continue };
            let Some(row) = shown.get(k) else { continue };
            if y > by + bh || y + h < by {
                continue;
            }
            if let Some(meta) = &row.search {
                self.draw_search_hit(g, dc, *part, k, *r, meta)?;
                continue;
            }
            let manage = self.part_rect(Part::ManageRow(k));
            let full = manage.map_or(x + w, |(mx, _, mw, _)| mx + mw + 8.0);
            let selected = self.switcher() && k == self.switcher_selected();
            if self.hover == Some(*part) || self.hover == Some(Part::ManageRow(k)) || selected {
                fill_round(dc, rect(x, y, full, y + h), RADIUS, &g.brushes.hover);
            }
            let icon = match row.target {
                Target::Channel(_) if row.private => Some(Icon::Lock),
                Target::Message(_) => Some(Icon::Search),
                _ => None,
            };
            if let Some(icon) = icon {
                let cy = y + h / 2.0;
                icons::draw(
                    dc,
                    icon,
                    rect(x + 12.0, cy - 7.0, x + 26.0, cy + 7.0),
                    crate::theme::text_muted(),
                    1.0,
                );
            } else {
                let mark = match row.target {
                    Target::Channel(_) => "#",
                    Target::Direct | Target::Person(_) => "@",
                    Target::Space => "\u{25C6}",
                    Target::Shortcut => "\u{2328}",
                    Target::Message(_) => "",
                };
                let l = layout(g, mark, &g.formats.channel, 40.0)?;
                crate::emoji::apply(&l, mark, 15.0, 0.9)?;
                crate::text::draw(
                    dc,
                    &l,
                    x + 12.0,
                    y + (h - height(&l)) / 2.0,
                    &g.brushes.muted,
                );
            }
            let right = if row.unread {
                x + w - 24.0
            } else {
                x + w - 12.0
            };
            let tw = (right - (x + 36.0)).max(1.0);
            let name = layout(g, &row.name, &g.formats.direct_name, tw)?;
            let status = if self.switcher() {
                row.detail.as_str()
            } else if row.joined {
                "Joined"
            } else {
                ""
            };
            if status.is_empty() {
                crate::text::draw(
                    dc,
                    &name,
                    x + 36.0,
                    y + (h - height(&name)) / 2.0,
                    &g.brushes.text,
                );
            } else {
                let note = layout(g, status, &g.formats.direct_note, tw)?;
                let top = y + (h - height(&name) - height(&note)) / 2.0;
                crate::text::draw(dc, &name, x + 36.0, top, &g.brushes.text);
                crate::text::draw(dc, &note, x + 36.0, top + height(&name), &g.brushes.muted);
            }
            if row.unread {
                let cy = y + h / 2.0;
                fill_round(
                    dc,
                    rect(x + w - 18.0, cy - 3.0, x + w - 12.0, cy + 3.0),
                    RADIUS_PILL,
                    &g.brushes.text,
                );
            }
            if let Some((mx, my, mw, mh)) = manage {
                let lit = self.hover == Some(Part::ManageRow(k));
                if lit {
                    fill_round(
                        dc,
                        rect(mx, my, mx + mw, my + mh),
                        RADIUS_ITEM,
                        &g.brushes.raised,
                    );
                }
                icons::draw(
                    dc,
                    Icon::Settings,
                    rect(mx + 8.0, my + 8.0, mx + mw - 8.0, my + mh - 8.0),
                    if lit {
                        crate::theme::text()
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                );
            }
        }
        Ok(())
    }

    fn draw_search_hit(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        part: Part,
        k: usize,
        (x, y, w, h): (f32, f32, f32, f32),
        meta: &SearchMeta,
    ) -> Result<()> {
        let selected = k == self.switcher_selected();
        let hovered = self.hover == Some(part);
        let card = rect(x, y, x + w, y + h);
        if hovered || selected {
            fill_round(dc, card, RADIUS_ITEM, &g.brushes.hover);
            stroke_round(dc, card, RADIUS_ITEM, &g.brushes.border);
        }
        let pad_x = 12.0;
        let content_x = x + pad_x;
        let content_w = (w - 2.0 * pad_x).max(40.0);
        let mut cy = y + 8.0;

        // Meta line: bold Author + muted " in <location>" + styled green badge pill.
        let mut mx = content_x;
        let author_l = single_line(g, &meta.author, &g.formats.direct_name, content_w * 0.45)?;
        let author_w = width_of(&author_l);
        let meta_h = height(&author_l).max(18.0);
        crate::text::draw(dc, &author_l, mx, cy, &g.brushes.text);
        mx += author_w + 5.0;

        let badge_w = if let Some(badge) = meta.badge.as_deref() {
            let bl = single_line(g, badge, &g.formats.badge, 160.0)?;
            width_of(&bl) + 14.0
        } else {
            0.0
        };
        let loc_max =
            (content_x + content_w - mx - if badge_w > 0.0 { badge_w + 8.0 } else { 0.0 })
                .max(24.0);
        let loc_text = format!("in {}", meta.location);
        let loc_l = single_line(g, &loc_text, &g.formats.direct_note, loc_max)?;
        let loc_w = width_of(&loc_l).min(loc_max);
        crate::text::draw(
            dc,
            &loc_l,
            mx,
            cy + (meta_h - height(&loc_l)) / 2.0,
            &g.brushes.muted,
        );
        mx += loc_w + 8.0;

        if let Some(badge) = meta.badge.as_deref() {
            let bl = single_line(g, badge, &g.formats.badge, 160.0)?;
            let bw = width_of(&bl) + 12.0;
            let bh = 18.0;
            if mx + bw <= content_x + content_w + 1.0 {
                let br = rect(
                    mx,
                    cy + (meta_h - bh) / 2.0,
                    mx + bw,
                    cy + (meta_h + bh) / 2.0,
                );
                fill_round(
                    dc,
                    br,
                    RADIUS_SMALL,
                    &g.solid(crate::theme::accent_surface())?,
                );
                stroke_round(dc, br, RADIUS_SMALL, &g.solid(crate::theme::terracotta())?);
                crate::text::draw(
                    dc,
                    &bl,
                    br.left + 6.0,
                    br.top + (bh - height(&bl)) / 2.0,
                    &g.solid(crate::theme::terracotta_bright())?,
                );
            }
        }
        cy += meta_h + 4.0;

        // Body snippet (only when non-empty; omitted on filename-only photo hits).
        if !meta.snippet.is_empty() {
            let sl = single_line(g, &meta.snippet, &g.formats.message, content_w)?;
            crate::text::draw(dc, &sl, content_x, cy, &g.brushes.text);
            cy += height(&sl) + 6.0;
        }

        // Visual thumbnail (photo / video preview / GIF / link embed / custom emoji).
        if let Some(thumb) = &meta.thumb {
            let (tw, th) = if thumb.emoji {
                (44.0, 44.0)
            } else {
                (104.0, 68.0)
            };
            let tr = rect(content_x, cy, content_x + tw, cy + th);
            fill_round(dc, tr, RADIUS_ITEM, &g.brushes.composer);
            let _ = crate::avatars::draw_thumbnail(dc, &thumb.key, &thumb.url, tr, RADIUS_ITEM);
            let border = if thumb.matched {
                g.solid(crate::theme::terracotta_bright())?
            } else {
                g.brushes.border.clone()
            };
            stroke_round(dc, tr, RADIUS_ITEM, &border);
            cy += th + 4.0;
        }

        // De-emphasized filename caption beneath the thumbnail when there was no text.
        if let Some(fname) = meta.filename.as_deref() {
            let fl = single_line(g, fname, &g.formats.time, content_w)?;
            crate::text::draw(dc, &fl, content_x, cy, &g.brushes.muted);
        }
        Ok(())
    }
}

impl App {
    /// Ctrl+K: the quick switcher; again closes it.
    pub fn open_switcher(&mut self) {
        if self
            .dialog
            .as_ref()
            .is_some_and(|d| d.switcher() && !d.is_search() && !d.shortcut_help())
        {
            return self.dismiss_dialog();
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        live.load_switcher_spaces();
        let switcher = live.switcher();
        self.open_dialog(Dialog::browse(switcher));
    }

    /// Ctrl+F: hybrid message, media, and file search; again closes it.
    pub fn open_search(&mut self) {
        if self.dialog.as_ref().is_some_and(|d| d.is_search()) {
            return self.dismiss_dialog();
        }
        let (space, space_name) = self
            .live
            .as_ref()
            .map(|l| l.search_context())
            .unwrap_or_default();
        if let Some(live) = self.live.as_mut() {
            live.clear_search();
        }
        self.open_dialog(Dialog::browse(Browse {
            space,
            space_name,
            rows: Vec::new(),
            owner: false,
            switcher: true,
            help: false,
            search: true,
            searching: false,
            search_scope: SearchScope::All,
            search_sort: SearchSort::Relevant,
            search_sort_touched: false,
            search_has: Vec::new(),
            search_has_more: false,
        }));
    }

    /// Activates a hybrid Search control button (scope, sort, `has:` pill, Load more).
    pub fn search_control(&mut self, slot: u8) {
        let (g, w, h) = (&self.g, self.w, self.h);
        let Some(dialog) = self.dialog.as_mut().filter(|d| d.is_search()) else {
            return;
        };
        let query = dialog.draft();
        let Some(b) = dialog.browse.as_mut() else {
            return;
        };
        let mut append = false;
        if slot == SEARCH_SCOPE {
            b.search_scope = match b.search_scope {
                SearchScope::All if !b.space.is_empty() => SearchScope::Space,
                SearchScope::All | SearchScope::Space => SearchScope::Direct,
                SearchScope::Direct => SearchScope::All,
            };
        } else if slot >= SEARCH_SORT_BASE && (slot - SEARCH_SORT_BASE) < SEARCH_SORTS.len() as u8 {
            b.search_sort = SEARCH_SORTS[(slot - SEARCH_SORT_BASE) as usize].0;
            b.search_sort_touched = true;
        } else if slot >= SEARCH_HAS_BASE && (slot - SEARCH_HAS_BASE) < SEARCH_HAS.len() as u8 {
            let tag = SEARCH_HAS[(slot - SEARCH_HAS_BASE) as usize].0;
            if let Some(pos) = b.search_has.iter().position(|t| t == tag) {
                b.search_has.remove(pos);
            } else {
                b.search_has.push(tag.to_owned());
            }
        } else if slot == SEARCH_MORE {
            append = true;
        } else {
            return;
        }

        let trimmed = query.trim().to_owned();
        let scope = b.search_scope;
        let sort = b.search_sort;
        let sort_touched = b.search_sort_touched;
        let has_tags = b.search_has.clone();

        if trimmed.is_empty() && has_tags.is_empty() {
            b.rows.clear();
            b.searching = false;
            b.search_has_more = false;
            if let Some(live) = &mut self.live {
                live.clear_search();
            }
        } else {
            b.searching = true;
            if let Some(live) = &mut self.live {
                live.run_search(&trimmed, scope, sort, sort_touched, &has_tags, append);
            }
        }
        dialog.field.focused = true;
        if let Err(e) = dialog.relayout(g, w, h) {
            eprintln!("search dialog layout failed: {e:?}");
        }
        self.dirty.overlay = true;
        self.events |= crate::EV_SCREEN;
        self.need = true;
    }

    /// Search results arrived from the worker: refresh the open Ctrl+F dialog.
    pub fn search_changed(&mut self) {
        let Some((rows, has_more)) = self
            .live
            .as_ref()
            .map(|l| (l.search_rows(), l.search_has_more()))
        else {
            return;
        };
        let (g, w, h) = (&self.g, self.w, self.h);
        let Some(dialog) = self.dialog.as_mut().filter(|d| d.is_search()) else {
            return;
        };
        let prev_len = dialog.browse.as_ref().map_or(0, |b| b.rows.len());
        let appended = rows.len() > prev_len && prev_len > 0;
        if let Some(browse) = dialog.browse.as_mut() {
            browse.rows = rows;
            browse.searching = false;
            browse.search_has_more = has_more;
        }
        if !appended {
            dialog.selected = 0;
            dialog.scroll = 0.0;
        }
        if let Err(e) = dialog.relayout(g, w, h) {
            eprintln!("search dialog layout failed: {e:?}");
        }
        self.dirty.overlay = true;
        self.events |= crate::EV_SCREEN;
        self.need = true;
    }

    /// Other spaces' channels arrived: the open switcher lists them too,
    /// keeping its query and highlighted row.
    pub fn switcher_changed(&mut self) {
        let Some(rows) = self.live.as_ref().map(|l| l.switcher().rows) else {
            return;
        };
        let Some(dialog) = self
            .dialog
            .as_mut()
            .filter(|d| d.switcher() && !d.shortcut_help() && !d.is_search())
        else {
            return;
        };
        let kept = dialog.browse_target(dialog.switcher_selected());
        if let Some(browse) = dialog.browse.as_mut() {
            browse.rows = rows;
        }
        if let Some(kept) = kept {
            let query = dialog.draft();
            if let Some(index) = dialog
                .browse
                .as_ref()
                .and_then(|b| b.shown(&query).iter().position(|r| **r == kept))
            {
                dialog.selected = index;
            }
        }
        self.dirty.overlay = true;
        self.need = true;
    }

    /// Ctrl+/: every keyboard shortcut; again closes it.
    pub fn open_shortcut_help(&mut self) {
        if self.dialog.as_ref().is_some_and(|d| d.shortcut_help()) {
            return self.dismiss_dialog();
        }
        let rows = SHORTCUTS
            .iter()
            .map(|(action, keys)| Row {
                id: (*action).into(),
                name: (*action).into(),
                private: false,
                joined: true,
                unread: false,
                detail: (*keys).into(),
                alternates: vec![(*keys).into()],
                target: Target::Shortcut,
                search: None,
            })
            .collect();
        self.open_dialog(Dialog::browse(Browse {
            space: String::new(),
            space_name: String::new(),
            rows,
            owner: false,
            switcher: true,
            help: true,
            search: false,
            searching: false,
            search_scope: SearchScope::All,
            search_sort: SearchSort::Relevant,
            search_sort_touched: false,
            search_has: Vec::new(),
            search_has_more: false,
        }));
    }

    /// The space menu's Browse channels.
    pub fn open_browse(&mut self) {
        let Some(browse) = self.live.as_ref().and_then(|l| l.browse()) else {
            return;
        };
        self.open_dialog(Dialog::browse(browse));
    }

    /// A row's Manage (the owner's) opens its Channel settings.
    pub fn browse_manage(&mut self, k: usize) {
        let Some((_, channel)) = self.dialog.as_ref().and_then(|d| d.browse_row(k)) else {
            return;
        };
        self.close_dialog();
        self.open_channel_settings(&channel);
    }

    /// A row opens its channel (a preview until you join it) and closes
    /// the dialog.
    pub fn browse_open(&mut self, k: usize) {
        if self.dialog.as_ref().is_some_and(|d| d.switcher()) {
            let row = self.dialog.as_ref().and_then(|d| d.browse_target(k));
            self.close_dialog();
            if let (Some(row), Some(live)) = (row, &mut self.live)
                && row.target != Target::Shortcut
            {
                live.switch_to(&row);
            }
            return;
        }
        let Some((space, channel)) = self.dialog.as_ref().and_then(|d| d.browse_row(k)) else {
            return;
        };
        self.close_dialog();
        if let Some(live) = &mut self.live {
            live.navigate(Some(space), Some(channel));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_ignores_leading_hashes_as_web_does() {
        let row = |name: &str| Row {
            id: name.into(),
            name: name.into(),
            private: false,
            joined: true,
            unread: false,
            detail: String::new(),
            alternates: Vec::new(),
            target: Target::Channel("s".into()),
            search: None,
        };
        let browse = Browse {
            space: "s".into(),
            space_name: "Studio".into(),
            rows: vec![row("design"), row("dev"), row("c#-tips")],
            owner: false,
            switcher: false,
            help: false,
            search: false,
            searching: false,
            search_scope: SearchScope::All,
            search_sort: SearchSort::Relevant,
            search_sort_touched: false,
            search_has: Vec::new(),
            search_has_more: false,
        };
        let names = |q: &str| {
            browse
                .shown(q)
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(""), ["design", "dev", "c#-tips"]);
        assert_eq!(names(" ##DES "), ["design"]);
        assert_eq!(names("#de"), ["design", "dev"]);
        // Only a leading `#` goes; one inside the name still has to match.
        assert_eq!(names("c#"), ["c#-tips"]);
        assert!(names("#c-").is_empty());
    }
}
