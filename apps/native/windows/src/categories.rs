//! Channel categories, as web's (`Spaces.tsx`: `channel-category`,
//! `CategoryDialog`, `CategorySelect`): owner-named headings that group the
//! sidebar's channels, each with an optional emoji before its name.
//! Channels outside any category stay under Channels; each category
//! follows as a collapsible heading with its count, and an owner's Create
//! channel in it and Edit category. Collapsed headings are remembered on
//! this device (`Live::set_category_collapsed`) and keep the open channel
//! and their live voice rows. "Create a category" and "Edit category" take a name and an emoji
//! from the reaction picker; editing offers Delete category, whose channels
//! stay, listed without one. Create a channel and Channel settings choose a
//! channel's category once the space has any.
use crate::App;
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::invites::Spot;
use crate::overlay::{
    BUTTON_ICON_W, DIRECT_FIELD_H, Dialog, FIELD_PAD_X, Kind, Part, Rect, Tone, height, layout,
    width,
};
use crate::theme::*;
use crate::{EV_FOCUS, EV_SCREEN, text};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::core::Result;

/// A category heading's band: 6 DIPs above its 30 DIP line, the Channels
/// heading's height.
pub const HEADING_H: f32 = 36.0;
/// web's `CATEGORY_LIMIT` and the name's `maxLength`.
pub const LIMIT: usize = 50;
const NAME_MAX: usize = 50;
/// An owner's heading buttons: 28 DIPs each, ending 12 DIPs in.
pub const BUTTON: f32 = 28.0;
/// A category choice's pill, and the emoji buttons beside the name.
const CHOICE_H: f32 = 32.0;
const BUTTON_H: f32 = 36.0;

pub const NOTE: &str = "Group related channels under a heading in the sidebar.";
pub const EMPTY_NAME: &str = "Enter a category name.";
const DANGER_HEAD: &str = "Delete category";
const DANGER_NOTE: &str = "Its channels stay in the space, listed without a category.";

/// Create a category's or Edit category's draft: the category edited
/// (None creates one), its saved name, the emoji chosen, and whether
/// Delete category's confirmation shows.
#[derive(Default)]
pub struct Draft {
    pub id: Option<String>,
    pub name: String,
    pub emoji: Option<String>,
    pub confirm: bool,
}

/// The sidebar's channel list as laid out (client DIPs): each shown
/// category's index and heading top, each channel row's top (None while
/// its collapsed category hides it), and where the list ends.
pub struct Layout {
    pub headings: Vec<(usize, f32)>,
    pub rows: Vec<Option<f32>>,
    pub bottom: f32,
}

impl App {
    fn owner(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|l| l.can(caper_client::permissions::MANAGE_CHANNELS))
    }

    /// Categories the sidebar shows: those with joined channels, and for
    /// the owner the empty ones too, to fill.
    pub fn shown_categories(&self) -> Vec<usize> {
        if !self.c.is_live() {
            return Vec::new();
        }
        let owner = self.owner();
        (0..self.c.categories.len())
            .filter(|&k| owner || self.c.categories[k].count > 0)
            .collect()
    }

    pub fn category_collapsed(&self, k: usize) -> bool {
        let (Some(live), Some(c)) = (&self.live, self.c.categories.get(k)) else {
            return false;
        };
        live.category_collapsed(&c.id)
    }

    /// Whether channel `i` has people in voice: it stays shown in a
    /// collapsed category, as web keeps live rows, and allocates a nested
    /// presence sub-row underneath its main channel row.
    pub fn channel_live(&self, i: usize) -> bool {
        let Some(live) = self.live.as_ref().filter(|_| self.c.is_live()) else {
            return false;
        };
        let Some(id) = self.ids.channels.get(i) else {
            return false;
        };
        live.has_voice_people(id)
    }

    pub fn channel_layout(&self) -> Layout {
        let n = self.c.channels.len();
        let mut rows = vec![None; n];
        let first = self.c.categories.first().map_or(n, |c| c.start.min(n));
        let mut y = CHANNEL_TOP;
        for (i, row) in rows.iter_mut().enumerate().take(first) {
            *row = Some(y);
            y += CHANNEL_H;
            if self.channel_live(i) {
                y += CHANNEL_PRESENCE_H;
            }
        }
        let mut headings = Vec::new();
        for k in self.shown_categories() {
            let c = &self.c.categories[k];
            headings.push((k, y));
            y += HEADING_H;
            let collapsed = self.category_collapsed(k);
            let end = (c.start + c.count).min(n);
            for (i, row) in rows.iter_mut().enumerate().take(end).skip(c.start) {
                let live = self.channel_live(i);
                // The open channel stays too, so collapsing never hides where
                // you are (web's `data-open`).
                let open = i == self.c.channel && self.c.direct.is_none();
                if !collapsed || live || open {
                    *row = Some(y);
                    y += CHANNEL_H;
                    if live {
                        y += CHANNEL_PRESENCE_H;
                    }
                }
            }
        }
        Layout {
            headings,
            rows,
            bottom: y,
        }
    }

    /// Channel row `i`'s top, None while a collapsed category hides it.
    pub fn channel_top(&self, i: usize) -> Option<f32> {
        self.channel_layout().rows.get(i).copied().flatten()
    }

    pub fn channel_shown(&self, i: usize) -> bool {
        self.channel_top(i).is_some()
    }

    /// A category spot's rectangle (client DIPs); empty when not shown.
    pub fn category_rect(&self, spot: Spot) -> Rect {
        let sw = self.sidebar_w();
        let right = RAIL_W + sw;
        if spot == Spot::NewCategory {
            return (
                right - 40.0 - BUTTON - 4.0,
                SECTION_TOP - 2.0,
                BUTTON,
                BUTTON,
            );
        }
        let Some(k) = spot.category() else {
            return (0.0, 0.0, 0.0, 0.0);
        };
        let Some(&(_, y)) = self.channel_layout().headings.iter().find(|(c, _)| *c == k) else {
            return (0.0, 0.0, 0.0, 0.0);
        };
        let top = y + 4.0;
        match spot {
            Spot::CategoryEdit(_) => (right - 40.0, top, BUTTON, BUTTON),
            Spot::CategoryChannel(_) => (right - 40.0 - BUTTON - 4.0, top, BUTTON, BUTTON),
            _ => {
                let owner = if self.owner() {
                    2.0 * BUTTON + 8.0
                } else {
                    0.0
                };
                (RAIL_W + 12.0, top, (sw - 24.0 - owner).max(40.0), BUTTON)
            }
        }
    }

    /// A heading's accessible name: its title, count and state.
    pub fn category_name(&self, spot: Spot) -> String {
        let Some(c) = spot.category().and_then(|k| self.c.categories.get(k)) else {
            return match &self.live {
                Some(l) if l.categories().len() >= LIMIT => {
                    format!("Category limit reached ({LIMIT})")
                }
                _ => "Create category".into(),
            };
        };
        match spot {
            Spot::CategoryChannel(_) => match &self.live {
                Some(l) if !l.can_create(false) => l.create_label(false),
                _ => format!("Create channel in {}", c.name),
            },
            Spot::CategoryEdit(_) => format!("Edit {}", c.name),
            _ => {
                let state = if self.channels_hidden_in(spot) {
                    "collapsed"
                } else {
                    "expanded"
                };
                let n = c.count;
                let noun = if n == 1 { "channel" } else { "channels" };
                format!("{}, {n} {noun}, {state}", c.title())
            }
        }
    }

    fn channels_hidden_in(&self, spot: Spot) -> bool {
        spot.category().is_some_and(|k| self.category_collapsed(k))
    }

    pub fn category_enabled(&self, spot: Spot) -> bool {
        let Some(live) = &self.live else { return false };
        match spot {
            Spot::NewCategory => live.categories().len() < LIMIT,
            Spot::CategoryChannel(_) => live.can_create(false),
            _ => true,
        }
    }

    /// Clicks and UIA Invoke on a category spot.
    pub fn category_activate(&mut self, spot: Spot) {
        if !self.category_enabled(spot) {
            return;
        }
        let id = spot
            .category()
            .and_then(|k| self.c.categories.get(k))
            .map(|c| c.id.clone());
        match spot {
            Spot::NewCategory => self.open_dialog(Dialog::category(Draft::default())),
            Spot::CategoryEdit(_) => {
                let Some((id, (name, emoji))) =
                    id.and_then(|id| Some((id.clone(), self.live.as_ref()?.category(&id)?)))
                else {
                    return;
                };
                let mut d = Dialog::category(Draft {
                    id: Some(id),
                    name: name.clone(),
                    emoji,
                    confirm: false,
                });
                d.field.text = gfx::wide(&name);
                d.field.caret = d.field.text.len();
                d.field.anchor = d.field.caret;
                self.open_dialog(d);
            }
            Spot::CategoryChannel(_) => self.open_create_channel(id),
            Spot::Category(k) => {
                let collapsed = self.category_collapsed(k);
                if let (Some(live), Some(id)) = (&mut self.live, id) {
                    live.set_category_collapsed(&id, !collapsed);
                }
                self.dirty.sidebar = true;
                self.events |= EV_SCREEN;
                self.need = true;
                self.update_hover();
            }
            _ => {}
        }
    }

    /// Create a channel, in `category` when one is given.
    pub fn open_create_channel(&mut self, category: Option<String>) {
        let Some(live) = &self.live else { return };
        if !live.can_create(false) {
            return;
        }
        let mut d = Dialog::create_channel(live.space_name());
        d.categories = live.categories();
        d.category_choice = category;
        self.open_dialog(d);
    }

    /// A category change saved: the sidebar lists the channels in their
    /// new order; Create a category or Edit category closes, and Channel
    /// settings finishes its save.
    pub fn categories_changed(&mut self, c: crate::model::Conversation, ids: crate::live::Ids) {
        self.channels_changed(c, ids);
        let categories = self.live.as_ref().map(|l| l.categories());
        match self.dialog.as_mut() {
            Some(d) if d.kind == Kind::Category && d.busy => self.close_dialog(),
            Some(d) if d.settings_channel().is_some() => {
                let id = d.settings_channel().map(|c| c.id.clone());
                let saved = id.and_then(|id| self.live.as_ref()?.channel_category(&id));
                d.categories = categories.unwrap_or_default();
                if let Some(op) = d.category_saved(saved)
                    && let Some(live) = &self.live
                {
                    live.admin(op);
                }
                self.dialog_changed();
            }
            _ => {}
        }
    }

    /// The sidebar lists the open space's channels as `sidebar` built
    /// them (a category change, or what Hide muted channels leaves out),
    /// keeping the open one selected.
    pub fn channels_changed(&mut self, c: crate::model::Conversation, ids: crate::live::Ids) {
        if self.c.direct.is_none() && self.c.preview.is_none() {
            let open = self.ids.channels.get(self.c.channel).cloned();
            self.c.channel = open
                .and_then(|id| ids.channels.iter().position(|c| *c == id))
                .unwrap_or(c.channels.len());
        }
        self.ids.channels = ids.channels;
        self.c.channels = c.channels;
        self.c.categories = c.categories;
        if let Ok((channels, _)) = crate::side_layouts(&self.g, &self.c) {
            self.channel_layouts = channels;
        }
        self.dirty.sidebar = true;
        self.events |= EV_SCREEN;
        self.need = true;
        self.update_hover();
    }

    /// Whether the category dialog's emoji picker is open.
    pub fn category_emoji_open(&self) -> bool {
        self.picker
            .as_ref()
            .and_then(|p| p.insert.as_ref())
            .is_some_and(|(t, ..)| *t == crate::actions::InsertTarget::Category)
    }

    /// The dialog's emoji button: the reaction picker under it, choosing
    /// the category's emoji; a second press closes it.
    pub fn toggle_category_emoji(&mut self) {
        if self.category_emoji_open() {
            self.close_picker();
            return self.focus_category_field();
        }
        let Some((x, y, _, h)) = self.dialog.as_ref().and_then(|d| d.part_rect(Part::Emoji)) else {
            return;
        };
        if let Some(d) = &mut self.dialog {
            d.field.focused = false;
        }
        self.open_insert_picker(crate::actions::InsertTarget::Category, (x, y + h + 4.0));
    }

    pub fn focus_category_field(&mut self) {
        if let Some(d) = self.dialog.as_mut().filter(|d| d.kind == Kind::Category) {
            d.field.focused = !d.category.as_ref().is_some_and(|c| c.confirm);
            self.events |= EV_FOCUS;
            self.dialog_changed();
        }
    }

    /// The picker chose `emoji` for the category.
    pub fn choose_category_emoji(&mut self, emoji: &str) {
        if let Some(c) = self.dialog.as_mut().and_then(|d| d.category.as_mut()) {
            c.emoji = Some(emoji.to_owned());
        }
        if let Some(d) = &mut self.dialog {
            d.error = None;
        }
        self.focus_category_field();
    }

    /// The category headings and the Channels heading's Create category
    /// (sidebar-local DIPs).
    pub(crate) fn draw_category_headings(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        list: &Layout,
        hover: Option<Spot>,
    ) -> Result<()> {
        let owner = self.owner() && self.c.is_live();
        let button = |spot: Spot, icon: Icon| {
            let (x, y, w, h) = self.category_rect(spot);
            let b = rect(x - RAIL_W, y, x - RAIL_W + w, y + h);
            let enabled = self.category_enabled(spot);
            let lit = enabled && hover == Some(spot);
            if lit {
                fill_round(dc, b, RADIUS, &g.brushes.hover);
            }
            icons::draw(
                dc,
                icon,
                rect(b.left + 6.0, b.top + 6.0, b.right - 6.0, b.bottom - 6.0),
                if lit { text() } else { text_muted() },
                if enabled { 1.0 } else { 0.4 },
            );
        };
        if owner {
            button(Spot::NewCategory, Icon::FolderPlus);
        }
        for &(k, _) in &list.headings {
            let Some(c) = self.c.categories.get(k) else {
                continue;
            };
            let spot = Spot::Category(k);
            let (x, y, w, h) = self.category_rect(spot);
            let (x, cy) = (x - RAIL_W, y + h / 2.0);
            let lit = hover == Some(spot);
            if lit {
                fill_round(dc, rect(x, y, x + w, y + h), RADIUS, &g.brushes.hover);
            }
            let brush = if lit {
                &g.brushes.text
            } else {
                &g.brushes.muted
            };
            icons::draw(
                dc,
                if self.category_collapsed(k) {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronDown
                },
                rect(18.0, cy - 6.0, 30.0, cy + 6.0),
                if lit { text() } else { text_muted() },
                1.0,
            );
            // The count after the name, which ends in an ellipsis before it.
            let count = g.layout(
                &gfx::wide(&c.count.to_string()),
                &g.formats.section,
                10_000.0,
            )?;
            let cw = gfx::metrics(&count).widthIncludingTrailingWhitespace;
            let title = c.title();
            let room = (x + w - 8.0 - cw - 8.0 - 36.0).max(1.0);
            let l = g.layout(&gfx::wide(&title), &g.formats.section, room)?;
            crate::emoji::apply(&l, &title, 14.0, 1.0)?;
            unsafe {
                l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                l.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    &g.dwrite.CreateEllipsisTrimmingSign(&g.formats.section)?,
                )?;
            }
            let lh = gfx::metrics(&l).height;
            text::draw(dc, &l, 36.0, cy - lh / 2.0, brush);
            let nx = 36.0 + gfx::metrics(&l).widthIncludingTrailingWhitespace.min(room) + 8.0;
            text::draw(
                dc,
                &count,
                nx,
                cy - gfx::metrics(&count).height / 2.0,
                &g.brushes.muted,
            );
            if owner {
                button(Spot::CategoryChannel(k), Icon::Plus);
                button(Spot::CategoryEdit(k), Icon::Settings);
            }
        }
        Ok(())
    }
}

impl Dialog {
    pub fn category(draft: Draft) -> Self {
        let field = crate::composer::Composer {
            focused: true,
            caret_on: true,
            ..Default::default()
        };
        let mut d = Self::new(Kind::Category, None, field);
        d.category = Some(Box::new(draft));
        d
    }

    pub(crate) fn category_confirming(&self) -> bool {
        self.category.as_ref().is_some_and(|c| c.confirm)
    }

    pub(crate) fn category_title(&self) -> String {
        match self.category.as_deref() {
            Some(c) if c.confirm => "Delete category".into(),
            Some(c) if c.id.is_some() => "Edit category".into(),
            _ => "Create a category".into(),
        }
    }

    pub(crate) fn category_note(&self) -> String {
        match self.category.as_deref() {
            Some(c) if c.confirm => format!(
                "Delete {} for everyone? Its channels stay, listed without a category.",
                c.name
            ),
            _ => NOTE.into(),
        }
    }

    pub(crate) fn category_primary(&self) -> &'static str {
        let (edit, confirm) = self
            .category
            .as_deref()
            .map_or((false, false), |c| (c.id.is_some(), c.confirm));
        match (confirm, edit, self.busy) {
            (true, _, false) => "Delete category",
            (true, _, true) => "Deleting\u{2026}",
            (false, true, false) => "Save",
            (false, true, true) => "Saving\u{2026}",
            (false, false, false) => "Create category",
            (false, false, true) => "Creating\u{2026}",
        }
    }

    /// The name keeps web's 50 characters.
    pub(crate) fn limit_category_name(&mut self) {
        if self.draft().chars().count() > NAME_MAX {
            let name: String = self.draft().chars().take(NAME_MAX).collect();
            self.field.text = gfx::wide(&name);
            self.field.caret = self.field.caret.min(self.field.text.len());
            self.field.anchor = self.field.anchor.min(self.field.text.len());
        }
    }

    /// The emoji button's and chosen emoji's accessible names.
    pub fn category_part_name(&self, part: Part) -> String {
        let emoji = self.category.as_ref().and_then(|c| c.emoji.clone());
        match part {
            Part::Emoji if emoji.is_some() => "Change emoji".into(),
            Part::Emoji => "Add emoji".into(),
            Part::EmojiRemove => format!("Remove emoji {}", emoji.unwrap_or_default()),
            Part::Heading(_) => DANGER_HEAD.into(),
            Part::Line(_) => DANGER_NOTE.into(),
            Part::DeleteOpen => DANGER_HEAD.into(),
            _ => String::new(),
        }
    }

    /// The name's label, then the emoji button, the chosen emoji and the
    /// name's field in a row, from `y`.
    pub(crate) fn relayout_category(
        &mut self,
        g: &Gfx,
        inner: f32,
        mut y: f32,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<f32> {
        if self.category_confirming() {
            return Ok(y);
        }
        y += 12.0;
        let h = height(&layout(g, "Category name", &g.formats.dialog_note, inner)?);
        parts.push((Part::Label, (0.0, y, inner, h)));
        y += h + 6.0;
        let mut x = 0.0;
        parts.push((Part::Emoji, (x, y, DIRECT_FIELD_H, DIRECT_FIELD_H)));
        x += DIRECT_FIELD_H + 6.0;
        if self.category.as_ref().is_some_and(|c| c.emoji.is_some()) {
            parts.push((Part::EmojiRemove, (x, y, DIRECT_FIELD_H, DIRECT_FIELD_H)));
            x += DIRECT_FIELD_H + 6.0;
        }
        let fw = (inner - x).max(60.0);
        self.field
            .relayout_with(g, &g.formats.composer, 15.0, fw - 2.0 * FIELD_PAD_X)?;
        parts.push((Part::Field, (x, y, fw, DIRECT_FIELD_H)));
        Ok(y + DIRECT_FIELD_H)
    }

    /// Edit category's danger zone under its buttons, from `y`.
    pub(crate) fn relayout_category_danger(
        &self,
        g: &Gfx,
        inner: f32,
        mut y: f32,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<f32> {
        if self.category_confirming() || self.category.as_ref().is_none_or(|c| c.id.is_none()) {
            return Ok(y);
        }
        y += 24.0;
        let h = height(&layout(g, DANGER_HEAD, &g.formats.direct_name, inner)?);
        parts.push((Part::Heading(0), (0.0, y, inner, h)));
        y += h + 6.0;
        let h = height(&layout(g, DANGER_NOTE, &g.formats.direct_note, inner)?);
        parts.push((Part::Line(0), (0.0, y, inner, h)));
        y += h + 10.0;
        let l = layout(g, DANGER_HEAD, &g.formats.button, 1e6)?;
        parts.push((
            Part::DeleteOpen,
            (0.0, y, width(&l) + 24.0 + BUTTON_ICON_W, BUTTON_H),
        ));
        Ok(y + BUTTON_H)
    }

    /// "No category" (`k` 0), then each category's title.
    pub fn category_choice_label(&self, k: usize) -> String {
        match k {
            0 => "No category".into(),
            _ => self
                .categories
                .get(k - 1)
                .map_or_else(String::new, |(_, t)| t.clone()),
        }
    }

    pub fn category_choice_selected(&self, k: usize) -> bool {
        match k {
            0 => self.category_choice.is_none(),
            _ => self
                .categories
                .get(k - 1)
                .is_some_and(|(id, _)| self.category_choice.as_ref() == Some(id)),
        }
    }

    /// A choice's accessible name.
    pub fn category_choice_name(&self, k: usize) -> String {
        let selected = if self.category_choice_selected(k) {
            ", selected"
        } else {
            ""
        };
        format!("Category: {}{selected}", self.category_choice_label(k))
    }

    pub(crate) fn choose_category(&mut self, k: usize) {
        self.category_choice = match k {
            0 => None,
            _ => self.categories.get(k - 1).map(|(id, _)| id.clone()),
        };
    }

    /// Create a channel's and Channel settings' Category: a pill per
    /// choice, wrapping, from `y`; nothing while the space has none.
    pub(crate) fn relayout_category_choices(
        &self,
        g: &Gfx,
        inner: f32,
        mut y: f32,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<f32> {
        if self.categories.is_empty() {
            return Ok(y);
        }
        let h = height(&layout(g, "Category", &g.formats.dialog_note, inner)?);
        parts.push((Part::CategoryLabel, (0.0, y, inner, h)));
        y += h + 6.0;
        let mut x = 0.0;
        for k in 0..=self.categories.len() {
            let l = layout(g, &self.category_choice_label(k), &g.formats.button, 1e6)?;
            let bw = (width(&l) + 24.0).min(inner);
            if x > 0.0 && x + bw > inner {
                x = 0.0;
                y += CHOICE_H + 6.0;
            }
            parts.push((Part::CategoryChoice(k), (x, y, bw, CHOICE_H)));
            x += bw + 6.0;
        }
        Ok(y + CHOICE_H)
    }

    pub(crate) fn draw_category_part(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        part: Part,
        (x, y, w, h): Rect,
    ) -> Result<()> {
        let lit = self.hover == Some(part) && self.enabled(part);
        match part {
            Part::CategoryLabel => {
                let l = layout(g, "Category", &g.formats.dialog_note, w.max(1.0))?;
                text::draw(dc, &l, x, y, &g.brushes.text);
            }
            Part::CategoryChoice(k) => {
                let selected = self.category_choice_selected(k);
                let body = rect(x, y, x + w, y + h);
                let fill = if selected || lit {
                    &g.brushes.raised
                } else {
                    &g.brushes.composer
                };
                fill_round(dc, body, RADIUS, fill);
                let stroke = if selected {
                    g.solid(terracotta())?
                } else {
                    g.brushes.border.clone()
                };
                stroke_round(dc, body, RADIUS, &stroke);
                let label = self.category_choice_label(k);
                let l = layout(g, &label, &g.formats.button, (w - 12.0).max(1.0))?;
                unsafe { l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
                let brush = if selected {
                    &g.brushes.text
                } else {
                    &g.brushes.muted
                };
                text::draw(
                    dc,
                    &l,
                    x + ((w - width(&l)) / 2.0).max(6.0),
                    y + (h - height(&l)) / 2.0,
                    brush,
                );
            }
            Part::Emoji | Part::EmojiRemove => {
                let body = rect(x, y, x + w, y + h);
                fill_round(
                    dc,
                    body,
                    RADIUS,
                    if lit {
                        &g.brushes.raised
                    } else {
                        &g.brushes.composer
                    },
                );
                stroke_round(dc, body, RADIUS, &g.brushes.border);
                let (cx, cy) = (x + w / 2.0, y + h / 2.0);
                let alpha = if self.enabled(part) { 1.0 } else { 0.5 };
                if part == Part::Emoji {
                    icons::draw(
                        dc,
                        Icon::SmilePlus,
                        rect(cx - 9.0, cy - 9.0, cx + 9.0, cy + 9.0),
                        if lit { text() } else { text_muted() },
                        alpha,
                    );
                } else if let Some(emoji) = self.category.as_ref().and_then(|c| c.emoji.clone()) {
                    // The chosen emoji, as web's 20 DIP image; hovered, the
                    // remove mark shows in its corner.
                    let l = layout(g, &emoji, &g.formats.composer, 1e6)?;
                    crate::emoji::apply(&l, &emoji, 20.0, 1.0)?;
                    text::draw(
                        dc,
                        &l,
                        cx - width(&l) / 2.0,
                        cy - height(&l) / 2.0,
                        &g.brushes.text,
                    );
                    if lit {
                        icons::draw(
                            dc,
                            Icon::Close,
                            rect(x + w - 15.0, y + 3.0, x + w - 3.0, y + 15.0),
                            text(),
                            1.0,
                        );
                    }
                }
            }
            Part::Heading(_) => {
                let l = layout(g, DANGER_HEAD, &g.formats.direct_name, w.max(1.0))?;
                text::draw(dc, &l, x, y, &g.brushes.text);
            }
            Part::Line(_) => {
                let l = layout(g, DANGER_NOTE, &g.formats.direct_note, w.max(1.0))?;
                text::draw(dc, &l, x, y, &g.brushes.muted);
            }
            Part::DeleteOpen => self.icon_button(
                g,
                dc,
                part,
                Some(Icon::Trash),
                DANGER_HEAD,
                (x, y, w, h),
                Tone::DangerOutline,
            )?,
            _ => {}
        }
        Ok(())
    }

    /// Channel settings' category save answered with `saved` (the
    /// channel's category now): what else the save sends, its name or
    /// privacy, if those changed too.
    pub(crate) fn category_saved(
        &mut self,
        saved: Option<String>,
    ) -> Option<caper_client::worker::AdminOperation> {
        let busy = self.busy;
        if let Some(crate::space_settings::Manage::Channel(c)) = self
            .inviting
            .as_deref_mut()
            .and_then(|ip| ip.manage.as_mut())
        {
            c.category = saved;
        }
        // A choice whose category went away falls back to none.
        if self
            .category_choice
            .as_ref()
            .is_some_and(|id| !self.categories.iter().any(|(c, _)| c == id))
        {
            self.category_choice = None;
        }
        if !busy {
            return None;
        }
        self.busy = false;
        if let Some(ip) = self.inviting.as_deref_mut() {
            ip.saving = false;
        }
        if self.unsaved() {
            return self.manage_activate(Part::SaveChanges);
        }
        None
    }
}
