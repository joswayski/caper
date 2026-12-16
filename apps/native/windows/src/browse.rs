//! Browse channels, as web's dialog (egui lists the same channels in its
//! sidebar): every channel in the open space under a search, each row
//! opening it, as a preview while you haven't joined it. A row shows its
//! lock or hash, "Joined" under a joined channel's name, and the unread dot
//! of a channel with something new.
use crate::App;
use crate::composer::LINE;
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::overlay::{CARD_PAD, Dialog, Kind, Part};
use crate::theme::{RADIUS, RADIUS_ITEM, RADIUS_PILL};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::Result;

const WIDTH: f32 = 520.0;
const ROW_H: f32 = 48.0;
const FIELD_H: f32 = 42.0;
const FIELD_PAD_X: f32 = 10.0;
const CLOSE: f32 = 32.0;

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

/// One of the space's channels, or in the quick switcher, any destination.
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
}

/// What the dialog browses: the open space and its channels, or with
/// `switcher` (Ctrl+K), every channel, DM, space and person ranked as web's
/// quick switcher, with Up/Down and Enter.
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
}

fn layout(g: &Gfx, text: &str, format: &IDWriteTextFormat, w: f32) -> Result<IDWriteTextLayout> {
    g.layout(&gfx::wide(text), format, w.max(1.0))
}

fn height(l: &IDWriteTextLayout) -> f32 {
    gfx::metrics(l).height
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
        let top = self.switcher_selected() as f32 * ROW_H;
        let view = self.body.3;
        if top < self.scroll {
            self.scroll = top;
        } else if top + ROW_H > self.scroll + view {
            self.scroll = top + ROW_H - view;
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

    /// The note when no row is shown.
    pub fn browse_empty(&self) -> &'static str {
        if self.is_search() {
            return if self.draft().trim().is_empty() {
                "Type to search messages, photos, videos, voice notes, files, and emoji."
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

    /// Close, the heading and note, the search, then the rows in a body
    /// that scrolls once it fills the room. The body keeps the height the
    /// whole list needs, so the search stays put as it narrows the list.
    pub(crate) fn relayout_browse(&mut self, g: &Gfx, w: f32, h: f32) -> Result<()> {
        let max_w = if self.is_search() { 640.0 } else { WIDTH };
        let card_w = max_w.min(w - 48.0).max(240.0);
        let inner = card_w - 2.0 * CARD_PAD;
        let mut parts = Vec::new();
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
        y += height(&note) + 12.0;
        self.field
            .relayout_with(g, &g.formats.composer, 15.0, inner - 2.0 * FIELD_PAD_X)?;
        parts.push((Part::Field, (0.0, y, inner, FIELD_H)));
        y += FIELD_H + 12.0;
        let body_top = y;
        let shown = self.browse_shown().len();
        if shown == 0 {
            let l = layout(g, self.browse_empty(), &g.formats.dialog_note, inner)?;
            parts.push((Part::Hint, (0.0, y, inner, height(&l))));
        }
        // The owner's rows end with Manage, as on web.
        let owner = self.browse.as_ref().is_some_and(|b| b.owner);
        let row_w = if owner { inner - 44.0 } else { inner };
        for k in 0..shown {
            let ry = y + k as f32 * ROW_H;
            parts.push((Part::Channel(k), (0.0, ry, row_w, ROW_H)));
            if owner {
                parts.push((Part::ManageRow(k), (inner - 40.0, ry + 8.0, 32.0, 32.0)));
            }
        }
        let all = self.browse.as_ref().map_or(0, |b| b.rows.len()).max(1);
        let max_rows = if self.is_search() { 8.5 } else { 6.5 };
        let room = (h - 48.0 - 2.0 * CARD_PAD - body_top).clamp(ROW_H, max_rows * ROW_H);
        let view = (all as f32 * ROW_H).min(room);
        let content = shown as f32 * ROW_H;
        self.scroll = self.scroll.clamp(0.0, (content - view).max(0.0));
        let card_h = body_top + view + 2.0 * CARD_PAD;
        let cy = if self.is_search() {
            (h * 0.12)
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
            if matches!(p, Part::Channel(_) | Part::ManageRow(_)) {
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
        for (part, r) in &self.parts {
            let (x, y, w, h) = *r;
            match part {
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

    fn draw_rows(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        let (_, by, _, bh) = self.body;
        let shown = self.browse_shown();
        for (part, r) in &self.parts {
            let (x, y, w, h) = *r;
            let Part::Channel(k) = *part else { continue };
            let Some(row) = shown.get(k) else { continue };
            if y > by + bh || y + h < by {
                continue;
            }
            let manage = self.part_rect(Part::ManageRow(k));
            let full = manage.map_or(x + w, |(mx, _, mw, _)| mx + mw + 8.0);
            let selected = self.switcher() && k == self.switcher_selected();
            if self.hover == Some(*part) || self.hover == Some(Part::ManageRow(k)) || selected {
                fill_round(dc, rect(x, y, full, y + h), RADIUS, &g.brushes.hover);
            }
            // Private channels and search hits draw vector icons rather than emoji.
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
            // egui's small text-coloured dot for a channel with anything new.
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
        self.open_dialog(Dialog::browse(Browse {
            space,
            space_name,
            rows: Vec::new(),
            owner: false,
            switcher: true,
            help: false,
            search: true,
            searching: false,
        }));
    }

    /// Search results arrived from the worker: refresh the open Ctrl+F dialog.
    pub fn search_changed(&mut self) {
        let Some(rows) = self.live.as_ref().map(|l| l.search_rows()) else {
            return;
        };
        let (g, w, h) = (&self.g, self.w, self.h);
        let Some(dialog) = self.dialog.as_mut().filter(|d| d.is_search()) else {
            return;
        };
        if let Some(browse) = dialog.browse.as_mut() {
            browse.rows = rows;
            browse.searching = false;
        }
        dialog.selected = 0;
        dialog.scroll = 0.0;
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
