//! The hover toolbar over a message (quick reactions, Reply in thread,
//! Reply, Add reaction and More), the reaction picker it opens, and the
//! reply shown above the composer. Each looks and behaves like egui's: the same
//! controls in the same order, the same picker categories, order and search
//! (`caper_client::emoji`), and the same "Replying to" panel.
use crate::composer::{Composer, LINE};
use crate::emoji::{self, CATEGORIES, Entry};
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::theme::*;
use crate::{App, EV_FOCUS, EV_SCREEN, EV_TEXT};
use caper_client::custom_emoji::{self as custom, CustomEmoji, EmojiSpace};
use caper_client::model as core;
use windows::Win32::Foundation::{LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

/// (x, y, width, height) in client DIPs.
pub type Rect = (f32, f32, f32, f32);

fn contains((x, y, w, h): Rect, px: f32, py: f32) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

// ---------------------------------------------------------------------------
// The hover toolbar.

/// The account's quick reactions at the start of the toolbar: its most used
/// (`Account::quick_reactions`). UI Automation reads labels off the UI thread.
static QUICK: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());
/// A newer list, shown once the toolbar leaves its row (`settle_quick`), so a
/// button never changes under the pointer.
static PENDING: std::sync::Mutex<Option<Vec<String>>> = std::sync::Mutex::new(None);

/// `Live` sets the list when the account loads and after each reaction you add.
pub fn set_quick(quick: Vec<String>) {
    crate::emoji::warm(quick.clone());
    *PENDING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(quick);
}

/// Shows a pending list; called when the toolbar moves or hides.
pub fn settle_quick() {
    if let Some(quick) = PENDING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
    {
        *QUICK
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = quick;
    }
}

/// Quick reaction `k` of the three.
pub fn quick(k: usize) -> String {
    QUICK
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(k)
        .cloned()
        .unwrap_or_else(|| {
            caper_client::model::DEFAULT_QUICK_REACTIONS
                .get(k)
                .copied()
                .unwrap_or_default()
                .to_owned()
        })
}
/// A toolbar button, the gap between buttons, and the bar's 1-DIP border
/// plus 1-DIP inner padding around them: a 26-DIP bar that fits inside a
/// one-line follow-up's highlight.
const SLOT: f32 = 22.0;
const SLOT_GAP: f32 = 1.0;
const BAR_INSET: f32 = 2.0;
pub const BAR_H: f32 = SLOT + 2.0 * BAR_INSET;
/// The widest toolbar: three quick reactions and four buttons.
pub const BAR_MAX_W: f32 = bar_width(7);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Tool {
    Quick(usize),
    Thread,
    Reply,
    Emoji,
    More,
}

impl Tool {
    pub fn label(self) -> String {
        match self {
            Self::Quick(k) => format!("React with {}", quick(k)),
            Self::Thread => "Reply in thread".into(),
            Self::Reply => "Reply".into(),
            Self::Emoji => "Add reaction".into(),
            Self::More => "Message actions".into(),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Quick(_) | Self::Emoji => Icon::SmilePlus,
            Self::Thread => Icon::Thread,
            Self::Reply => Icon::Reply,
            Self::More => Icon::More,
        }
    }
}

/// One toolbar control: what it does, whether it can be used, and (for a
/// quick reaction) whether it is yours.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ToolState {
    pub tool: Tool,
    pub enabled: bool,
    pub on: bool,
}

/// What the toolbar surface shows; it is redrawn only when this changes.
#[derive(Clone, PartialEq, Debug)]
pub struct BarKey {
    pub tools: Vec<ToolState>,
    pub hover: Option<usize>,
    pub open: Option<Tool>,
}

pub const fn bar_width(n: usize) -> f32 {
    let gaps = if n > 0 { n - 1 } else { 0 };
    n as f32 * SLOT + gaps as f32 * SLOT_GAP + 2.0 * BAR_INSET
}

pub fn slot_rect(k: usize) -> Rect {
    (
        BAR_INSET + (SLOT + SLOT_GAP) * k as f32,
        BAR_INSET,
        SLOT,
        SLOT,
    )
}

/// The toolbar at (x, y) on `surface`, whose glyphs move there.
pub fn draw_bar(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    key: &BarKey,
    (x, y): (f32, f32),
    surface: crate::icon_motion::Surface,
) {
    let body = rect(x, y, x + bar_width(key.tools.len()), y + BAR_H);
    fill_round(dc, body, RADIUS, &g.brushes.surface);
    stroke_round(dc, body, RADIUS, &g.brushes.border);
    for (k, t) in key.tools.iter().enumerate() {
        let (sx, sy, sw, sh) = slot_rect(k);
        let r = rect(x + sx, y + sy, x + sx + sw, y + sy + sh);
        let hovered = key.hover == Some(k);
        let open = key.open == Some(t.tool);
        match t.tool {
            Tool::Quick(q) => {
                // `on` is only for UI Automation: the reaction chip shows that
                // it's yours, and an outline here reads as leftover focus.
                if t.enabled && hovered {
                    fill_round(dc, r, RADIUS_ITEM, &g.brushes.raised);
                }
                if let Some(entry) = emoji::find(&quick(q)) {
                    let alpha = if t.enabled { 1.0 } else { 0.5 };
                    // 18-DIP emoji.
                    let e = rect(r.left + 2.0, r.top + 2.0, r.right - 2.0, r.bottom - 2.0);
                    emoji::draw_with(dc, entry, e, alpha);
                }
            }
            tool => {
                if open || (t.enabled && hovered) {
                    fill_round(dc, r, RADIUS_ITEM, &g.brushes.raised);
                    if open {
                        stroke_round(dc, r, RADIUS_ITEM, &g.brushes.terracotta);
                    }
                }
                let (color, alpha) = if !t.enabled {
                    (crate::theme::text_muted(), 0.5)
                } else if open || hovered {
                    (crate::theme::text(), 1.0)
                } else {
                    (crate::theme::text_muted(), 1.0)
                };
                // 16-DIP glyphs.
                let i = rect(r.left + 3.0, r.top + 3.0, r.right - 3.0, r.bottom - 3.0);
                let kind = match tool {
                    Tool::Thread => crate::icon_motion::Kind::Thread,
                    Tool::Reply => crate::icon_motion::Kind::Reply,
                    Tool::More => crate::icon_motion::Kind::More,
                    Tool::Quick(_) | Tool::Emoji => crate::icon_motion::Kind::Emoji,
                };
                crate::icon_motion::draw(
                    dc,
                    tool.icon(),
                    i,
                    color,
                    alpha,
                    (surface, kind, 0),
                    t.enabled && hovered,
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The reaction picker.

const PICKER_W: f32 = 368.0;
const PICKER_H: f32 = 442.0;
const M: f32 = 10.0;
const INNER_W: f32 = PICKER_W - 2.0 * M;
const CLOSE_S: f32 = 28.0;
const SEARCH_Y: f32 = M;
const SEARCH_H: f32 = 34.0;
const SEARCH_W: f32 = INNER_W - CLOSE_S - 6.0;
const SEARCH_ICON_PAD: f32 = 30.0;
const CANVAS_Y: f32 = SEARCH_Y + SEARCH_H + 10.0;
const LABEL_Y: f32 = CANVAS_Y + 8.0;
const GRID_Y: f32 = LABEL_Y + 20.0;
const CELL_H: f32 = 40.0;
const COLUMNS: usize = 8;
const CELL_W: f32 = INNER_W / COLUMNS as f32;
/// Bottom docked category rail + compact Add emoji button.
const DOCK_H: f32 = 48.0;
const DOCK_Y: f32 = PICKER_H - DOCK_H;
const RAIL_H: f32 = 34.0;
const RAIL_Y: f32 = DOCK_Y + (DOCK_H - RAIL_H) / 2.0;
const ADD_S: f32 = 34.0;

fn category_icon(k: usize) -> Icon {
    match CATEGORIES.get(k).map(|c| c.0) {
        Some("smileys_people") => Icon::Smile,
        Some("animals_nature") => Icon::PawPrint,
        Some("food_drink") => Icon::Utensils,
        Some("travel_places") => Icon::Plane,
        Some("activities") => Icon::Trophy,
        Some("objects") => Icon::Lightbulb,
        Some("symbols") => Icon::Hash,
        Some("flags") => Icon::Flag,
        _ => Icon::Smile,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum PPart {
    Close,
    Category(usize),
    Search,
    /// An emoji of the current choices, by its index.
    Emoji(usize),
    /// Add emoji, in a reaction picker when you may add some.
    Add,
}

/// One emoji the picker offers: a standard one, or a space's custom emoji
/// (reaction pickers only).
#[derive(Clone)]
pub enum Choice {
    Standard(&'static Entry),
    Custom(CustomEmoji),
}

impl Choice {
    /// What choosing it reacts with or inserts.
    pub fn emoji(&self) -> String {
        match self {
            Self::Standard(entry) => entry.emoji.clone(),
            Self::Custom(c) => c.key(),
        }
    }

    pub fn name(&self) -> String {
        match self {
            Self::Standard(entry) => entry.name.clone(),
            Self::Custom(c) => c.label(),
        }
    }
}

/// The draft that owns an emoji insertion, independent of later navigation.
#[derive(Clone, PartialEq)]
pub enum InsertTarget {
    Channel,
    Thread(String),
    Profile(String),
    /// The category dialog's emoji (`categories`): the choice becomes it.
    Category,
    /// Typing status's Add emoji (`typing_settings`): the choice joins it.
    TypingStatus,
    /// An inbox row's Add reaction (`inbox_reply`): the choice reacts.
    InboxReact,
}

/// "Add a reaction" for message `id`, or insert into a composer's selection.
pub struct Picker {
    pub row: usize,
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub category: usize,
    pub search: Composer,
    pub scroll: f32,
    pub hover: Option<PPart>,
    pub choices: Vec<Choice>,
    /// A reaction picker: your spaces' custom emoji join the standard ones.
    pub custom: bool,
    /// The message's space, or `None` for a DM / group DM.
    pub space_id: Option<String>,
    /// The spaces with emoji, whose categories follow the standard ones
    /// (`category` past `CATEGORIES`), and whether Add emoji shows.
    pub spaces: Vec<EmojiSpace>,
    pub can_add: bool,
    /// Latest semantic custom emoji search response for the active query.
    pub semantic_query: String,
    pub semantic_ids: Vec<String>,
    pub last_sent_query: String,
    /// "Insert emoji" instead of a reaction: the composer its choice goes
    /// into (channel, thread root, or profile recipient) and the selection
    /// it replaces, in UTF-16 units.
    pub insert: Option<(InsertTarget, usize, usize)>,
}

/// Closing (or replacing) the picker frees the emoji sheets its pages kept
/// decoded (`emoji::batch`).
impl Drop for Picker {
    fn drop(&mut self) {
        emoji::release_sheets();
    }
}

impl Picker {
    fn new(row: usize, id: String, anchor: (f32, f32), window: (f32, f32)) -> Self {
        let mut search = Composer {
            focused: true,
            caret_on: true,
            ..Default::default()
        };
        search.width = SEARCH_W - SEARCH_ICON_PAD - 8.0;
        let mut p = Self {
            row,
            id,
            // egui keeps windows inside the viewport.
            x: anchor.0.min(window.0 - PICKER_W).max(0.0),
            y: anchor.1.min(window.1 - PICKER_H).max(0.0),
            category: 0,
            search,
            scroll: 0.0,
            hover: None,
            choices: Vec::new(),
            custom: false,
            space_id: None,
            spaces: Vec::new(),
            can_add: false,
            semantic_query: String::new(),
            semantic_ids: Vec::new(),
            last_sent_query: String::new(),
            insert: None,
        };
        p.refresh();
        p
    }

    pub fn title(&self) -> &'static str {
        if matches!(
            self.insert,
            Some((InsertTarget::Category | InsertTarget::TypingStatus, ..))
        ) {
            "Choose an emoji"
        } else if matches!(self.insert, Some((InsertTarget::InboxReact, ..))) {
            "Add a reaction"
        } else if self.insert.is_some() {
            "Insert emoji"
        } else {
            "Add a reaction"
        }
    }

    pub fn query(&self) -> String {
        String::from_utf16_lossy(&self.search.text)
            .trim()
            .to_lowercase()
    }

    /// The choices for the current category or search, in web's order;
    /// a reaction picker's custom emoji from the catalog as last loaded.
    pub fn refresh(&mut self) {
        let catalog = if self.custom {
            custom::catalog().unwrap_or_default()
        } else {
            Vec::new()
        };
        self.can_add = !custom::picker_creatable(&catalog, self.space_id.as_deref()).is_empty();
        // The space shown stays chosen; one whose emoji were all removed
        // falls back to the first category.
        let shown = self.space().map(|space| space.id.clone());
        self.spaces = custom::picker_spaces(&catalog, self.space_id.as_deref())
            .into_iter()
            .cloned()
            .collect();
        if let Some(id) = shown {
            self.category = self
                .spaces
                .iter()
                .position(|space| space.id == id)
                .map_or(0, |k| CATEGORIES.len() + k);
        }
        let query = self.query();
        self.choices = if !query.is_empty() {
            let semantic: &[String] = if self.semantic_query == query {
                &self.semantic_ids
            } else {
                &[]
            };
            custom::search_with_semantic(&self.spaces, &query, semantic)
                .into_iter()
                .cloned()
                .map(Choice::Custom)
                .chain(
                    emoji::picker_choices(CATEGORIES[0].0, &query)
                        .iter()
                        .map(|entry| Choice::Standard(entry)),
                )
                .collect()
        } else if let Some(space) = self.space() {
            space.emojis.iter().cloned().map(Choice::Custom).collect()
        } else {
            emoji::picker_choices(CATEGORIES[self.category].0, "")
                .iter()
                .map(|entry| Choice::Standard(entry))
                .collect()
        };
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// The space whose category shows, if one does.
    pub fn space(&self) -> Option<&EmojiSpace> {
        self.category
            .checked_sub(CATEGORIES.len())
            .and_then(|k| self.spaces.get(k))
    }

    /// The category tabs: the standard ones, then a space's each.
    fn tabs(&self) -> usize {
        CATEGORIES.len() + self.spaces.len()
    }

    pub fn rect(&self) -> Rect {
        (self.x, self.y, PICKER_W, PICKER_H)
    }

    fn grid_h(&self) -> f32 {
        DOCK_Y - GRID_Y - 4.0
    }

    fn rail_w(&self) -> f32 {
        if self.can_add {
            INNER_W - ADD_S - 6.0
        } else {
            INNER_W
        }
    }

    fn max_scroll(&self) -> f32 {
        let rows = self.choices.len().div_ceil(COLUMNS);
        (rows as f32 * CELL_H - self.grid_h()).max(0.0)
    }

    /// The choices whose cells are at least partly visible.
    pub fn visible(&self) -> std::ops::Range<usize> {
        let first = (self.scroll / CELL_H).floor() as usize * COLUMNS;
        let last = (((self.scroll + self.grid_h()) / CELL_H).ceil() as usize * COLUMNS)
            .min(self.choices.len());
        first.min(last)..last
    }

    /// A part's rectangle relative to the picker's top-left.
    fn local(&self, part: PPart) -> Rect {
        match part {
            PPart::Close => (
                M + INNER_W - CLOSE_S,
                SEARCH_Y + (SEARCH_H - CLOSE_S) / 2.0,
                CLOSE_S,
                CLOSE_S,
            ),
            PPart::Category(k) => {
                let inner_rail = self.rail_w() - 6.0;
                let w = inner_rail / self.tabs().max(1) as f32;
                (M + 3.0 + w * k as f32, RAIL_Y + 3.0, w, RAIL_H - 6.0)
            }
            PPart::Add => (M + INNER_W - ADD_S, RAIL_Y, ADD_S, ADD_S),
            PPart::Search => (M, SEARCH_Y, SEARCH_W, SEARCH_H),
            PPart::Emoji(i) => (
                M + CELL_W * (i % COLUMNS) as f32,
                GRID_Y + CELL_H * (i / COLUMNS) as f32 - self.scroll,
                CELL_W,
                CELL_H,
            ),
        }
    }

    pub fn part_rect(&self, part: PPart) -> Rect {
        let (x, y, w, h) = self.local(part);
        (self.x + x, self.y + y, w, h)
    }

    pub fn parts(&self) -> Vec<PPart> {
        let mut out = vec![PPart::Search, PPart::Close];
        out.extend(self.visible().map(PPart::Emoji));
        out.extend((0..self.tabs()).map(PPart::Category));
        if self.can_add {
            out.push(PPart::Add);
        }
        out
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<PPart> {
        let (lx, ly) = (x - self.x, y - self.y);
        if (GRID_Y..GRID_Y + self.grid_h()).contains(&ly) {
            return self
                .visible()
                .map(PPart::Emoji)
                .find(|p| contains(self.local(*p), lx, ly));
        }
        self.parts()
            .into_iter()
            .filter(|p| !matches!(p, PPart::Emoji(_)))
            .find(|p| contains(self.local(*p), lx, ly))
    }

    /// Client DIP origin of the search text.
    pub fn text_origin(&self) -> (f32, f32) {
        (
            self.x + M + SEARCH_ICON_PAD,
            self.y + SEARCH_Y + (SEARCH_H - LINE) / 2.0,
        )
    }

    pub fn name(&self, part: PPart) -> String {
        match part {
            PPart::Close => "Close emoji picker".into(),
            PPart::Category(k) => match CATEGORIES.get(k) {
                Some(category) => category.1.into(),
                None => self
                    .spaces
                    .get(k - CATEGORIES.len())
                    .map_or_else(String::new, |space| space.name.clone()),
            },
            PPart::Search => "Search emoji".into(),
            PPart::Emoji(i) => self.choices.get(i).map_or_else(String::new, Choice::name),
            PPart::Add => custom::TITLE.into(),
        }
    }

    pub fn selected_category(&self) -> Option<usize> {
        self.search.text.is_empty().then_some(self.category)
    }

    fn draw(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        unsafe {
            dc.Clear(Some(&D2D1_COLOR_F::default()));
            let body = rect(0.0, 0.0, PICKER_W, PICKER_H);
            fill_round(dc, body, RADIUS_POPOVER, &g.brushes.raised);
            // Recessed conversation canvas in the middle.
            dc.FillRectangle(
                &rect(1.0, CANVAS_Y, PICKER_W - 1.0, DOCK_Y),
                &g.brushes.surface,
            );
            dc.FillRectangle(
                &rect(1.0, CANVAS_Y, PICKER_W - 1.0, CANVAS_Y + 1.0),
                &g.brushes.border,
            );
            dc.FillRectangle(
                &rect(1.0, DOCK_Y, PICKER_W - 1.0, DOCK_Y + 1.0),
                &g.brushes.border,
            );
            stroke_round(dc, body, RADIUS_POPOVER, &g.brushes.border);

            // Top search-first well + close button.
            let (sx, sy, sw, sh) = self.local(PPart::Search);
            let field = rect(sx, sy, sx + sw, sy + sh);
            fill_round(dc, field, RADIUS, &g.brushes.blackout);
            let stroke = if self.search.focused {
                g.brushes.terracotta_bright.clone()
            } else if self.hover == Some(PPart::Search) {
                g.brushes.terracotta.clone()
            } else {
                g.brushes.border.clone()
            };
            stroke_round(dc, field, RADIUS, &stroke);
            icons::draw(
                dc,
                Icon::Search,
                rect(
                    sx + 9.0,
                    sy + (sh - 15.0) / 2.0,
                    sx + 24.0,
                    sy + (sh + 15.0) / 2.0,
                ),
                crate::theme::text_muted(),
                1.0,
            );
            dc.PushAxisAlignedClip(
                &rect(
                    sx + SEARCH_ICON_PAD - 2.0,
                    sy + 1.0,
                    sx + sw - 6.0,
                    sy + sh - 1.0,
                ),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            let hint = g.layout(&gfx::wide("Search emoji"), &g.formats.composer, 1e6)?;
            let (ox, oy) = (sx + SEARCH_ICON_PAD, sy + (sh - LINE) / 2.0);
            self.search
                .draw_text(g, dc, ox, oy, Some((&hint, &g.brushes.hint)));
            dc.PopAxisAlignedClip();

            let (cx, cy, cw, ch) = self.local(PPart::Close);
            let close_hover = self.hover == Some(PPart::Close);
            if close_hover {
                fill_round(dc, rect(cx, cy, cx + cw, cy + ch), RADIUS, &g.brushes.hover);
            }
            icons::draw(
                dc,
                Icon::Close,
                rect(cx + 6.0, cy + 6.0, cx + cw - 6.0, cy + ch - 6.0),
                if close_hover {
                    crate::theme::text()
                } else {
                    crate::theme::text_muted()
                },
                1.0,
            );

            // Section heading and emoji grid inside the recessed canvas.
            let label = if !self.search.text.is_empty() {
                "Search results"
            } else if let Some(space) = self.space() {
                space.name.as_str()
            } else {
                CATEGORIES[self.category].1
            };
            let l = g.layout(&gfx::wide(label), &g.formats.picker, 1e6)?;
            crate::text::draw(dc, &l, M, LABEL_Y, &g.brushes.muted);
            if self.choices.is_empty() {
                let l = g.layout(
                    &gfx::wide("No results. Try another search."),
                    &g.formats.picker,
                    1e6,
                )?;
                crate::text::draw(dc, &l, M, GRID_Y, &g.brushes.muted);
            }
            dc.PushAxisAlignedClip(
                &rect(M, GRID_Y, PICKER_W - M, GRID_Y + self.grid_h()),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            emoji::batch(|| {
                for i in self.visible() {
                    let (x, y, w, h) = self.local(PPart::Emoji(i));
                    if self.hover == Some(PPart::Emoji(i)) {
                        fill_round(
                            dc,
                            rect(x + 2.0, y + 2.0, x + w - 2.0, y + h - 2.0),
                            RADIUS_ITEM,
                            &g.brushes.hover,
                        );
                    }
                    let (mx, my) = (x + w / 2.0, y + h / 2.0);
                    let cell = rect(mx - 15.0, my - 15.0, mx + 15.0, my + 15.0);
                    match &self.choices[i] {
                        Choice::Standard(entry) => emoji::draw(dc, entry, cell),
                        // Its picture, else `:name:` until it loads.
                        Choice::Custom(c) => {
                            if !crate::avatars::draw_emoji(dc, c, cell)
                                && let Ok(l) =
                                    g.layout(&gfx::wide(&c.label()), &g.formats.picker, w - 4.0)
                            {
                                let _ = l.SetMaxHeight(h - 4.0);
                                crate::text::draw(dc, &l, x + 2.0, y + 2.0, &g.brushes.muted);
                            }
                        }
                    }
                }
            });
            dc.PopAxisAlignedClip();

            // Bottom docked category rail: recessed track + monochrome Lucide icons + space tabs.
            let rail = rect(M, RAIL_Y, M + self.rail_w(), RAIL_Y + RAIL_H);
            fill_round(dc, rail, RADIUS, &g.brushes.blackout);
            stroke_round(dc, rail, RADIUS, &g.brushes.border);
            for k in 0..self.tabs() {
                let (x, y, w, h) = self.local(PPart::Category(k));
                let is_selected = self.selected_category() == Some(k);
                let is_hovered = self.hover == Some(PPart::Category(k));
                if is_selected {
                    fill_round(
                        dc,
                        rect(x + 1.0, y, x + w - 1.0, y + h),
                        RADIUS_ITEM,
                        &g.brushes.composer,
                    );
                } else if is_hovered {
                    fill_round(
                        dc,
                        rect(x + 1.0, y, x + w - 1.0, y + h),
                        RADIUS_ITEM,
                        &g.brushes.hover,
                    );
                }
                let (mx, my) = (x + w / 2.0, y + h / 2.0);
                if k < CATEGORIES.len() {
                    let glyph = rect(mx - 8.0, my - 8.0, mx + 8.0, my + 8.0);
                    icons::draw(
                        dc,
                        category_icon(k),
                        glyph,
                        if is_selected || is_hovered {
                            crate::theme::text()
                        } else {
                            crate::theme::text_muted()
                        },
                        1.0,
                    );
                } else {
                    if k == CATEGORIES.len() {
                        dc.FillRectangle(
                            &rect(x - 0.5, y + 5.0, x + 0.5, y + h - 5.0),
                            &g.brushes.border,
                        );
                    }
                    let tile = rect(mx - 10.0, my - 10.0, mx + 10.0, my + 10.0);
                    let space = &self.spaces[k - CATEGORIES.len()];
                    let icon =
                        crate::avatars::Avatar::new(None, &space.icon_asset, &space.icon_url);
                    if !crate::avatars::draw(dc, &icon, tile, 5.0) {
                        fill_round(dc, tile, 5.0, &g.brushes.raised);
                        let l = g.layout(&gfx::wide(&space.initial()), &g.formats.picker, 20.0)?;
                        let m = gfx::metrics(&l);
                        crate::text::draw(
                            dc,
                            &l,
                            mx - m.widthIncludingTrailingWhitespace / 2.0,
                            my - m.height / 2.0,
                            &g.brushes.text,
                        );
                    }
                }
                if is_selected {
                    dc.FillRectangle(
                        &rect(mx - 6.0, y + h - 2.0, mx + 6.0, y + h),
                        &g.brushes.terracotta_bright,
                    );
                }
            }
            if self.can_add {
                let (x, y, w, h) = self.local(PPart::Add);
                let pill = rect(x, y, x + w, y + h);
                fill_round(
                    dc,
                    pill,
                    RADIUS,
                    if self.hover == Some(PPart::Add) {
                        &g.brushes.pressed
                    } else {
                        &g.brushes.selected
                    },
                );
                stroke_round(dc, pill, RADIUS, &g.brushes.terracotta);
                icons::draw(
                    dc,
                    Icon::Plus,
                    rect(
                        x + (w - 16.0) / 2.0,
                        y + (h - 16.0) / 2.0,
                        x + (w + 16.0) / 2.0,
                        y + (h + 16.0) / 2.0,
                    ),
                    crate::theme::text(),
                    1.0,
                );
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// The reply above the composer.

pub const REPLY_GAP: f32 = 6.0;
/// Outer composer-shell padding around the recessed quote card (20 - 8 = 12px concentric).
const REPLY_SHELL_PAD: f32 = 8.0;
const REPLY_CARD_RADIUS: f32 = RADIUS_COMPOSER - REPLY_SHELL_PAD;
const REPLY_CARD_PAD_X: f32 = 10.0;
const REPLY_CARD_PAD_Y: f32 = 7.0;
const REPLY_CANCEL: f32 = 24.0;
const REPLY_AVATAR: f32 = 16.0;
const REPLY_ARROW: f32 = 14.0;
const REPLY_HEAD_H: f32 = 20.0;
const REPLY_THUMB: f32 = 48.0;
const REPLY_GAP_ITEM: f32 = 6.0;
const REPLY_CHIP_H: f32 = 26.0;
const REPLY_EMBED_H: f32 = 44.0;

fn format_voice_ms(ms: u64) -> String {
    let secs = (ms + 500) / 1000;
    format!("{}:{:02}", secs / 60, secs % 60)
}

#[derive(Clone)]
pub enum ReplyAction {
    Viewer {
        items: Vec<core::Attachment>,
        index: usize,
    },
    Voice(core::Attachment),
    File(core::Attachment),
    Url(String),
}

enum ReplyItemKind {
    Visual(core::Attachment),
    Gif(caper_client::klipy::Gif),
    Voice {
        attachment: core::Attachment,
        label: IDWriteTextLayout,
    },
    File {
        attachment: core::Attachment,
        label: IDWriteTextLayout,
    },
    Embed {
        url: String,
        thumb_url: Option<String>,
        site: IDWriteTextLayout,
        title: IDWriteTextLayout,
    },
}

struct ReplyItem {
    rect: Rect,
    clickable: bool,
    kind: ReplyItemKind,
}

/// The recessed "Replying to" card above the composer: no side stripe, thicker
/// green reply arrow, author avatar, inline join notices, and all attachments,
/// voice messages, files, GIFs and link embeds laid out clickably along the bottom.
pub struct ReplyBar {
    pub target: core::MessageReply,
    person: crate::model::Person,
    initials: IDWriteTextLayout,
    prefix: Option<IDWriteTextLayout>,
    prefix_w: f32,
    name: IDWriteTextLayout,
    name_w: f32,
    inline_tail: Option<IDWriteTextLayout>,
    text: Option<IDWriteTextLayout>,
    text_y: f32,
    /// The excerpt's resolved mentions (UTF-16), highlighted quietly.
    mentions: Vec<(u32, u32)>,
    items: Vec<ReplyItem>,
    pub height: f32,
    pub cancel_hover: bool,
    pub hover_item: Option<usize>,
}

impl ReplyBar {
    pub fn new(g: &Gfx, target: core::MessageReply, width: f32) -> Result<Self> {
        use crate::avatars::Face;
        let person = crate::live::person(
            &target.author.id,
            &target.author.name,
            target.author.avatar(),
        );
        let initials = g.layout(
            &gfx::wide(&person.initials),
            &g.formats.quote_initials,
            REPLY_AVATAR,
        )?;
        let card_x = REPLY_SHELL_PAD;
        let card_w = (width - 2.0 * REPLY_SHELL_PAD).max(80.0);
        let content_x = card_x + REPLY_CARD_PAD_X;
        let content_w = (card_w - 2.0 * REPLY_CARD_PAD_X).max(40.0);
        let is_join = target.is_join();
        let pad_y = if is_join { 5.0 } else { REPLY_CARD_PAD_Y };
        let head_left = REPLY_ARROW + 6.0 + REPLY_AVATAR + 6.0;
        let head_avail = (content_w - head_left - REPLY_CANCEL - 6.0).max(32.0);

        let trim = |layout: &IDWriteTextLayout, fmt: &IDWriteTextFormat| -> Result<()> {
            unsafe {
                layout.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    &g.dwrite.CreateEllipsisTrimmingSign(fmt)?,
                )?;
            }
            Ok(())
        };

        let (prefix, prefix_w, name, name_w, inline_tail) = if is_join {
            let name = g.layout(
                &gfx::wide(&target.author.name),
                &g.formats.quote_name,
                head_avail,
            )?;
            trim(&name, &g.formats.quote_name)?;
            let nw = gfx::metrics(&name)
                .widthIncludingTrailingWhitespace
                .min(head_avail);
            let tail_avail = (head_avail - nw - 5.0).max(0.0);
            let tail_text = if target.text.is_empty() {
                "joined the space."
            } else {
                &target.text
            };
            let tail = if tail_avail > 16.0 {
                let l = g.layout(&gfx::wide(tail_text), &g.formats.quote, tail_avail)?;
                trim(&l, &g.formats.quote)?;
                Some(l)
            } else {
                None
            };
            (None, 0.0, name, nw, tail)
        } else {
            let pfx = g.layout(&gfx::wide("Replying to "), &g.formats.quote, head_avail)?;
            let pw = gfx::metrics(&pfx).widthIncludingTrailingWhitespace;
            let name_avail = (head_avail - pw).max(24.0);
            let name = g.layout(
                &gfx::wide(&target.author.name),
                &g.formats.quote_name,
                name_avail,
            )?;
            trim(&name, &g.formats.quote_name)?;
            let nw = gfx::metrics(&name)
                .widthIncludingTrailingWhitespace
                .min(name_avail);
            (Some(pfx), pw, name, nw, None)
        };

        let mut cursor_y = REPLY_SHELL_PAD + pad_y + REPLY_HEAD_H;
        let raw_text = target.full_text.as_deref().unwrap_or(&target.text);
        let has_shelf = !target.deleted
            && (!target.attachments.is_empty()
                || target.gif.is_some()
                || !target.embeds.is_empty());
        let mentions = if is_join {
            Vec::new()
        } else {
            gfx::mention_ranges(raw_text, &target.mentions)
        };
        let shown = if is_join {
            String::new()
        } else if !raw_text.is_empty() {
            raw_text.to_owned()
        } else if target.has_attachments {
            core::attachments_label(&target.attachments).to_owned()
        } else if !has_shelf {
            "Message".to_owned()
        } else {
            String::new()
        };

        let text_y = cursor_y + 3.0;
        let text = if !shown.is_empty() {
            let t = g.layout(&gfx::wide(&shown), &g.formats.quote, content_w)?;
            crate::emoji::apply(&t, &shown, 12.0, 1.0)?;
            let mut lines = [DWRITE_LINE_METRICS::default(); 3];
            let mut count = 0;
            let text_h = unsafe {
                let _ = t.GetLineMetrics(Some(&mut lines), &mut count);
                let h: f32 = lines[..(count as usize).min(2)]
                    .iter()
                    .map(|l| l.height)
                    .sum();
                if count > 2 {
                    t.SetMaxHeight(h)?;
                }
                h
            };
            cursor_y = text_y + text_h;
            Some(t)
        } else {
            None
        };

        // Lay out all attachments, GIFs, voice notes, files and embeds along the bottom (no +N).
        let mut items = Vec::new();
        if !target.deleted {
            let visuals: Vec<&core::Attachment> = target
                .attachments
                .iter()
                .filter(|a| {
                    matches!(
                        a.kind,
                        core::AttachmentKind::Image | core::AttachmentKind::Video
                    )
                })
                .collect();
            if !visuals.is_empty() || target.gif.is_some() {
                cursor_y += REPLY_GAP_ITEM;
                let mut ix = content_x;
                let mut iy = cursor_y;
                let max_x = content_x + content_w;
                for &a in &visuals {
                    if ix + REPLY_THUMB > max_x + 0.5 && ix > content_x {
                        ix = content_x;
                        iy += REPLY_THUMB + REPLY_GAP_ITEM;
                    }
                    let ready = !a.unavailable
                        && a.status == core::AttachmentStatus::Ready
                        && a.url.is_some();
                    items.push(ReplyItem {
                        rect: (ix, iy, REPLY_THUMB, REPLY_THUMB),
                        clickable: ready,
                        kind: ReplyItemKind::Visual(a.clone()),
                    });
                    ix += REPLY_THUMB + REPLY_GAP_ITEM;
                }
                if let Some(gif) = &target.gif {
                    if ix + REPLY_THUMB > max_x + 0.5 && ix > content_x {
                        ix = content_x;
                        iy += REPLY_THUMB + REPLY_GAP_ITEM;
                    }
                    items.push(ReplyItem {
                        rect: (ix, iy, REPLY_THUMB, REPLY_THUMB),
                        clickable: true,
                        kind: ReplyItemKind::Gif(gif.clone()),
                    });
                }
                cursor_y = iy + REPLY_THUMB;
            }

            let voices: Vec<&core::Attachment> = target
                .attachments
                .iter()
                .filter(|a| crate::playback::is_voice(a))
                .collect();
            let others: Vec<&core::Attachment> = target
                .attachments
                .iter()
                .filter(|a| {
                    !matches!(
                        a.kind,
                        core::AttachmentKind::Image | core::AttachmentKind::Video
                    ) && !crate::playback::is_voice(a)
                })
                .collect();
            if !voices.is_empty() || !others.is_empty() {
                cursor_y += REPLY_GAP_ITEM;
                let mut ix = content_x;
                let mut iy = cursor_y;
                let max_x = content_x + content_w;
                let max_chip = content_w.min(240.0);
                for &a in &voices {
                    let text_label = if a.spoiler {
                        "Spoiler voice message".to_owned()
                    } else if a.unavailable {
                        "Unavailable voice message".to_owned()
                    } else if let Some(ms) = a.duration_ms {
                        format!("Voice message · {}", format_voice_ms(ms))
                    } else {
                        "Voice message".to_owned()
                    };
                    let l = g.layout(
                        &gfx::wide(&text_label),
                        &g.formats.quote,
                        (max_chip - 34.0).max(40.0),
                    )?;
                    trim(&l, &g.formats.quote)?;
                    let w =
                        (gfx::metrics(&l).widthIncludingTrailingWhitespace + 34.0).min(max_chip);
                    if ix + w > max_x + 0.5 && ix > content_x {
                        ix = content_x;
                        iy += REPLY_CHIP_H + REPLY_GAP_ITEM;
                    }
                    let playable = !a.spoiler
                        && !a.unavailable
                        && a.status == core::AttachmentStatus::Ready
                        && a.url.is_some();
                    items.push(ReplyItem {
                        rect: (ix, iy, w, REPLY_CHIP_H),
                        clickable: playable,
                        kind: ReplyItemKind::Voice {
                            attachment: a.clone(),
                            label: l,
                        },
                    });
                    ix += w + REPLY_GAP_ITEM;
                }
                for &a in &others {
                    let text_label = if a.spoiler {
                        "Spoiler attachment".to_owned()
                    } else if a.unavailable {
                        "Unavailable attachment".to_owned()
                    } else if a.size > 0 {
                        format!(
                            "{} · {}",
                            a.name,
                            caper_client::uploads::format_bytes(a.size)
                        )
                    } else {
                        a.name.clone()
                    };
                    let l = g.layout(
                        &gfx::wide(&text_label),
                        &g.formats.quote,
                        (max_chip - 30.0).max(40.0),
                    )?;
                    trim(&l, &g.formats.quote)?;
                    let w =
                        (gfx::metrics(&l).widthIncludingTrailingWhitespace + 30.0).min(max_chip);
                    if ix + w > max_x + 0.5 && ix > content_x {
                        ix = content_x;
                        iy += REPLY_CHIP_H + REPLY_GAP_ITEM;
                    }
                    let openable = !a.spoiler
                        && !a.unavailable
                        && a.status == core::AttachmentStatus::Ready
                        && a.url.is_some();
                    items.push(ReplyItem {
                        rect: (ix, iy, w, REPLY_CHIP_H),
                        clickable: openable,
                        kind: ReplyItemKind::File {
                            attachment: a.clone(),
                            label: l,
                        },
                    });
                    ix += w + REPLY_GAP_ITEM;
                }
                cursor_y = iy + REPLY_CHIP_H;
            }

            if !target.embeds.is_empty() {
                cursor_y += REPLY_GAP_ITEM;
                let ew = content_w.min(400.0);
                for embed in &target.embeds {
                    let thumb_url = crate::preview::image(embed).map(str::to_owned);
                    let site_text = if embed.site.name == embed.site.domain {
                        embed.site.name.clone()
                    } else {
                        format!("{} · {}", embed.site.name, embed.site.domain)
                    };
                    let title_text = caper_client::embeds::heading(embed);
                    let text_w =
                        (ew - if thumb_url.is_some() { 52.0 } else { 18.0 } - 22.0).max(40.0);
                    let site = g.layout(&gfx::wide(&site_text), &g.formats.quote_meta, text_w)?;
                    trim(&site, &g.formats.quote_meta)?;
                    let title = g.layout(&gfx::wide(title_text), &g.formats.quote_name, text_w)?;
                    trim(&title, &g.formats.quote_name)?;
                    items.push(ReplyItem {
                        rect: (content_x, cursor_y, ew, REPLY_EMBED_H),
                        clickable: true,
                        kind: ReplyItemKind::Embed {
                            url: embed.url.clone(),
                            thumb_url,
                            site,
                            title,
                        },
                    });
                    cursor_y += REPLY_EMBED_H + 5.0;
                }
                cursor_y -= 5.0;
            }
        }

        let height = cursor_y + pad_y + REPLY_SHELL_PAD;
        Ok(Self {
            target,
            person,
            initials,
            prefix,
            prefix_w,
            name,
            name_w,
            inline_tail,
            text,
            text_y,
            mentions,
            items,
            height,
            cancel_hover: false,
            hover_item: None,
        })
    }

    pub fn draw(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        x: f32,
        y: f32,
        w: f32,
        mut media: Option<&mut caper_client::media::Media<crate::files::D2d>>,
        playing_voice: Option<&str>,
    ) -> Result<()> {
        let h = self.height;
        // Outer composer-shell frame matching the composer pill below.
        let shell = rect(x, y, x + w, y + h);
        fill_round(dc, shell, RADIUS_COMPOSER, &g.brushes.composer);
        stroke_round(dc, shell, RADIUS_COMPOSER, &g.brushes.border);
        // Inner recessed concentric quote card (no left accent stripe).
        let card = rect(
            x + REPLY_SHELL_PAD,
            y + REPLY_SHELL_PAD,
            x + w - REPLY_SHELL_PAD,
            y + h - REPLY_SHELL_PAD,
        );
        fill_round(
            dc,
            card,
            REPLY_CARD_RADIUS,
            &g.solid(crate::theme::surface_conversation())?,
        );
        stroke_round(dc, card, REPLY_CARD_RADIUS, &g.brushes.border);

        let is_join = self.target.is_join();
        let pad_y = if is_join { 5.0 } else { REPLY_CARD_PAD_Y };
        let hx = card.left + REPLY_CARD_PAD_X;
        let hy = card.top + pad_y;
        // Slightly thicker botanical-green reply arrow.
        let ay = hy + (REPLY_HEAD_H - REPLY_ARROW) / 2.0;
        icons::draw(
            dc,
            Icon::ReplyBold,
            rect(hx, ay, hx + REPLY_ARROW, ay + REPLY_ARROW),
            crate::theme::terracotta_bright(),
            1.0,
        );
        let av_x = hx + REPLY_ARROW + 6.0;
        let av_y = hy + (REPLY_HEAD_H - REPLY_AVATAR) / 2.0;
        let av_r = rect(av_x, av_y, av_x + REPLY_AVATAR, av_y + REPLY_AVATAR);
        if !crate::avatars::draw(dc, &self.person.avatar, av_r, REPLY_AVATAR * 0.32) {
            fill_round(dc, av_r, REPLY_AVATAR * 0.32, &g.solid(self.person.color)?);
            crate::text::draw(
                dc,
                &self.initials,
                av_r.left,
                av_r.top + 2.0,
                &g.brushes.text,
            );
        }
        let mut tx = av_r.right + 6.0;
        let ty = hy + 2.0;
        if let Some(pfx) = &self.prefix {
            crate::text::draw(dc, pfx, tx, ty, &g.brushes.muted);
            tx += self.prefix_w;
        }
        crate::text::draw(dc, &self.name, tx, ty, &g.brushes.text);
        if let Some(tail) = &self.inline_tail {
            crate::text::draw(dc, tail, tx + self.name_w + 5.0, ty, &g.brushes.muted);
        }

        if let Some(t) = &self.text {
            let ey = y + self.text_y;
            gfx::fill_quiet_mentions(g, dc, t, &self.mentions, hx, ey);
            crate::text::draw(dc, t, hx, ey, &g.brushes.muted);
        }

        // Bottom clickable shelf: all visual tiles, voice chips, file chips, embed cards.
        for (idx, item) in self.items.iter().enumerate() {
            let (ix, iy, iw, ih) = item.rect;
            let r = rect(x + ix, y + iy, x + ix + iw, y + iy + ih);
            let lit = self.hover_item == Some(idx) && item.clickable;
            match &item.kind {
                ReplyItemKind::Visual(a) => {
                    fill_round(dc, r, RADIUS_ITEM, &g.brushes.raised);
                    let concealed =
                        a.spoiler || a.unavailable || a.status != core::AttachmentStatus::Ready;
                    let mut drawn = false;
                    if !concealed && let Some(m) = media.as_deref_mut() {
                        let resolved = m.resolve(a);
                        if matches!(
                            m.image(
                                &resolved.id,
                                caper_client::attachments::inline_source(&resolved)
                            ),
                            caper_client::media::ImageState::Ready(_)
                        ) && let Some(bmp) = m.texture(&resolved.id)
                        {
                            crate::files::cover(dc, bmp, r, RADIUS_ITEM)?;
                            drawn = true;
                        }
                    }
                    if !drawn {
                        let ic = if a.spoiler {
                            Icon::EyeOff
                        } else if matches!(a.kind, core::AttachmentKind::Video) {
                            Icon::Play
                        } else {
                            Icon::FileText
                        };
                        let s = 16.0;
                        icons::draw(
                            dc,
                            ic,
                            rect(
                                r.left + (iw - s) / 2.0,
                                r.top + (ih - s) / 2.0,
                                r.left + (iw + s) / 2.0,
                                r.top + (ih + s) / 2.0,
                            ),
                            crate::theme::text_muted(),
                            1.0,
                        );
                    } else if matches!(a.kind, core::AttachmentKind::Video) {
                        let cx = (r.left + r.right) / 2.0;
                        let cy = (r.top + r.bottom) / 2.0;
                        fill_round(
                            dc,
                            rect(cx - 10.0, cy - 10.0, cx + 10.0, cy + 10.0),
                            10.0,
                            &crate::files::alpha(dc, 0x090A0C, 0.74)?,
                        );
                        icons::draw(
                            dc,
                            Icon::Play,
                            rect(cx - 5.0, cy - 5.0, cx + 5.0, cy + 5.0),
                            0xFFFFFF,
                            1.0,
                        );
                    }
                    stroke_round(
                        dc,
                        r,
                        RADIUS_ITEM,
                        if lit {
                            &g.brushes.terracotta
                        } else {
                            &g.brushes.border
                        },
                    );
                }
                ReplyItemKind::Gif(gif) => {
                    fill_round(dc, r, RADIUS_ITEM, &g.brushes.raised);
                    let src = gif
                        .still
                        .as_deref()
                        .or(gif.webp.as_deref())
                        .or(gif.gif.as_deref());
                    let mut drawn = false;
                    if let (Some(url), Some(m)) = (src, media.as_deref_mut()) {
                        let k = caper_client::klipy::media_key(url);
                        if matches!(
                            m.image(&k, Some(url)),
                            caper_client::media::ImageState::Ready(_)
                        ) && let Some(bmp) = m.texture(&k)
                        {
                            crate::files::cover(dc, bmp, r, RADIUS_ITEM)?;
                            drawn = true;
                        }
                    }
                    if !drawn {
                        icons::draw(
                            dc,
                            Icon::Gif,
                            rect(r.left + 14.0, r.top + 14.0, r.right - 14.0, r.bottom - 14.0),
                            crate::theme::text_muted(),
                            1.0,
                        );
                    }
                    stroke_round(
                        dc,
                        r,
                        RADIUS_ITEM,
                        if lit {
                            &g.brushes.terracotta
                        } else {
                            &g.brushes.border
                        },
                    );
                }
                ReplyItemKind::Voice { attachment, label } => {
                    fill_round(
                        dc,
                        r,
                        RADIUS_ITEM,
                        if lit {
                            &g.brushes.hover
                        } else {
                            &g.brushes.raised
                        },
                    );
                    stroke_round(
                        dc,
                        r,
                        RADIUS_ITEM,
                        if lit {
                            &g.brushes.terracotta
                        } else {
                            &g.brushes.border
                        },
                    );
                    let playing = playing_voice == Some(attachment.id.as_str());
                    let ic = if attachment.spoiler {
                        Icon::EyeOff
                    } else if playing {
                        Icon::Pause
                    } else if item.clickable {
                        Icon::Play
                    } else {
                        Icon::Mic
                    };
                    let icon_col = if item.clickable {
                        crate::theme::terracotta_bright()
                    } else {
                        crate::theme::text_muted()
                    };
                    icons::draw(
                        dc,
                        ic,
                        rect(r.left + 8.0, r.top + 7.0, r.left + 20.0, r.top + 19.0),
                        icon_col,
                        1.0,
                    );
                    crate::text::draw(
                        dc,
                        label,
                        r.left + 25.0,
                        r.top + 5.0,
                        if item.clickable {
                            &g.brushes.text
                        } else {
                            &g.brushes.muted
                        },
                    );
                }
                ReplyItemKind::File { attachment, label } => {
                    fill_round(
                        dc,
                        r,
                        RADIUS_ITEM,
                        if lit {
                            &g.brushes.hover
                        } else {
                            &g.brushes.raised
                        },
                    );
                    stroke_round(
                        dc,
                        r,
                        RADIUS_ITEM,
                        if lit {
                            &g.brushes.quote_edge
                        } else {
                            &g.brushes.border
                        },
                    );
                    let ic = if attachment.spoiler {
                        Icon::EyeOff
                    } else {
                        Icon::FileText
                    };
                    icons::draw(
                        dc,
                        ic,
                        rect(r.left + 8.0, r.top + 6.5, r.left + 21.0, r.top + 19.5),
                        crate::theme::text_muted(),
                        1.0,
                    );
                    crate::text::draw(
                        dc,
                        label,
                        r.left + 25.0,
                        r.top + 5.0,
                        if item.clickable {
                            &g.brushes.text
                        } else {
                            &g.brushes.muted
                        },
                    );
                }
                ReplyItemKind::Embed {
                    thumb_url,
                    site,
                    title,
                    ..
                } => {
                    fill_round(
                        dc,
                        r,
                        RADIUS_ITEM,
                        if lit {
                            &g.brushes.hover
                        } else {
                            &g.brushes.raised
                        },
                    );
                    stroke_round(
                        dc,
                        r,
                        RADIUS_ITEM,
                        if lit {
                            &g.brushes.quote_edge
                        } else {
                            &g.brushes.border
                        },
                    );
                    let mut ex = r.left + 6.0;
                    if let Some(url) = thumb_url {
                        let tr = rect(ex, r.top + 5.0, ex + 34.0, r.top + 39.0);
                        fill_round(dc, tr, RADIUS_SMALL + 2.0, &g.brushes.surface);
                        if let Some(m) = media.as_deref_mut() {
                            let k = caper_client::embeds::key(url);
                            if matches!(
                                m.image(&k, Some(url)),
                                caper_client::media::ImageState::Ready(_)
                            ) && let Some(bmp) = m.texture(&k)
                            {
                                crate::files::cover(dc, bmp, tr, RADIUS_SMALL + 2.0)?;
                            }
                        }
                        ex = tr.right + 8.0;
                    }
                    crate::text::draw(dc, site, ex, r.top + 6.0, &g.brushes.muted);
                    crate::text::draw(dc, title, ex, r.top + 21.0, &g.brushes.text);
                    icons::draw(
                        dc,
                        Icon::ExternalLink,
                        rect(r.right - 18.0, r.top + 16.0, r.right - 6.0, r.top + 28.0),
                        crate::theme::text_muted(),
                        1.0,
                    );
                }
            }
        }

        let (cx, cy, s, _) = Self::cancel_rect((x, y, w, h));
        if self.cancel_hover {
            fill_round(
                dc,
                rect(cx, cy, cx + s, cy + s),
                RADIUS_ITEM,
                &g.brushes.hover,
            );
        }
        let icon = (s - 14.0) / 2.0;
        icons::draw(
            dc,
            Icon::Close,
            rect(cx + icon, cy + icon, cx + s - icon, cy + s - icon),
            if self.cancel_hover {
                crate::theme::text()
            } else {
                crate::theme::text_muted()
            },
            1.0,
        );
        Ok(())
    }

    pub fn cancel_rect((x, y, w, _h): Rect) -> Rect {
        (
            x + w - REPLY_SHELL_PAD - REPLY_CARD_PAD_X + 4.0 - REPLY_CANCEL,
            y + REPLY_SHELL_PAD + 4.0,
            REPLY_CANCEL,
            REPLY_CANCEL,
        )
    }

    pub fn item_count(&self) -> usize {
        self.items.len()
    }

    pub fn item_rect(&self, (x, y, _, _): Rect, idx: usize) -> Option<Rect> {
        let item = self.items.get(idx)?;
        if !item.clickable {
            return None;
        }
        Some((x + item.rect.0, y + item.rect.1, item.rect.2, item.rect.3))
    }

    pub fn hit_item(&self, (x, y, _, _): Rect, px: f32, py: f32) -> Option<usize> {
        self.items.iter().enumerate().find_map(|(idx, item)| {
            (item.clickable
                && contains(
                    (x + item.rect.0, y + item.rect.1, item.rect.2, item.rect.3),
                    px,
                    py,
                ))
            .then_some(idx)
        })
    }

    pub fn action_for(&self, idx: usize) -> Option<ReplyAction> {
        let item = self.items.get(idx)?;
        if !item.clickable {
            return None;
        }
        match &item.kind {
            ReplyItemKind::Visual(a) => {
                let mut gallery: Vec<core::Attachment> = self
                    .target
                    .attachments
                    .iter()
                    .filter(|f| {
                        matches!(
                            f.kind,
                            core::AttachmentKind::Image | core::AttachmentKind::Video
                        ) && !f.unavailable
                            && f.status == core::AttachmentStatus::Ready
                            && f.url.is_some()
                    })
                    .cloned()
                    .collect();
                if let Some(gif) = &self.target.gif {
                    gallery.push(caper_client::klipy::viewer_file(gif));
                }
                let index = gallery.iter().position(|f| f.id == a.id).unwrap_or(0);
                Some(ReplyAction::Viewer {
                    items: gallery,
                    index,
                })
            }
            ReplyItemKind::Gif(gif) => {
                let mut gallery: Vec<core::Attachment> = self
                    .target
                    .attachments
                    .iter()
                    .filter(|f| {
                        matches!(
                            f.kind,
                            core::AttachmentKind::Image | core::AttachmentKind::Video
                        ) && !f.unavailable
                            && f.status == core::AttachmentStatus::Ready
                            && f.url.is_some()
                    })
                    .cloned()
                    .collect();
                let gf = caper_client::klipy::viewer_file(gif);
                let index = gallery.len();
                gallery.push(gf);
                Some(ReplyAction::Viewer {
                    items: gallery,
                    index,
                })
            }
            ReplyItemKind::Voice { attachment, .. } => Some(ReplyAction::Voice(attachment.clone())),
            ReplyItemKind::File { attachment, .. } => Some(ReplyAction::File(attachment.clone())),
            ReplyItemKind::Embed { url, .. } => Some(ReplyAction::Url(url.clone())),
        }
    }
}

/// Recessed "Editing message" banner docked above the main composer, matching
/// `ReplyBar`'s concentric shell. Shows inline edit errors and a reload action
/// when a save fails.
pub struct EditBar {
    title: IDWriteTextLayout,
    title_w: f32,
    hint: IDWriteTextLayout,
    reply_line: Option<IDWriteTextLayout>,
    reply_y: f32,
    gif_label: Option<IDWriteTextLayout>,
    gif_rect: Option<Rect>,
    gif_remove_rect: Option<Rect>,
    error: Option<IDWriteTextLayout>,
    error_y: f32,
    reload_label: Option<IDWriteTextLayout>,
    reload_rect: Option<Rect>,
    pub height: f32,
    pub cancel_hover: bool,
    pub reload_hover: bool,
    pub gif_remove_hover: bool,
}

impl EditBar {
    pub fn new(
        g: &Gfx,
        width: f32,
        busy: bool,
        error: Option<&str>,
        reply: Option<&caper_client::model::MessageReply>,
        gif: Option<&caper_client::klipy::Gif>,
    ) -> Result<Self> {
        let card_x = REPLY_SHELL_PAD;
        let card_w = (width - 2.0 * REPLY_SHELL_PAD).max(80.0);
        let content_x = card_x + REPLY_CARD_PAD_X;
        let content_w = (card_w - 2.0 * REPLY_CARD_PAD_X).max(40.0);
        let pad_y = 5.0;
        let head_left = REPLY_ARROW + 6.0;
        let head_avail = (content_w - head_left - REPLY_CANCEL - 6.0).max(32.0);
        let title = g.layout(
            &gfx::wide("Editing message"),
            &g.formats.quote_name,
            head_avail,
        )?;
        let title_w = gfx::metrics(&title).widthIncludingTrailingWhitespace;
        let hint_text = if busy {
            " \u{b7} Saving\u{2026}"
        } else {
            " \u{b7} Previous versions remain visible"
        };
        let hint = g.layout(
            &gfx::wide(hint_text),
            &g.formats.quote_meta,
            (head_avail - title_w).max(16.0),
        )?;
        let mut cursor_y = REPLY_SHELL_PAD + pad_y + REPLY_HEAD_H;
        let mut reply_line = None;
        let mut reply_y = cursor_y;
        if let Some(reply) = reply {
            reply_y = cursor_y + 5.0;
            let raw = reply
                .full_text
                .as_deref()
                .unwrap_or(&reply.text)
                .replace(['\n', '\r'], " ");
            let excerpt = if !raw.trim().is_empty() {
                raw.trim().to_string()
            } else if reply.gif.is_some() {
                "GIF".to_string()
            } else if reply.has_attachments {
                caper_client::model::attachments_label(&reply.attachments).to_string()
            } else {
                "Message".to_string()
            };
            let line_text = format!("Replying to {} \u{b7} {}", reply.author.name, excerpt);
            let layout = g.layout(
                &gfx::wide(&line_text),
                &g.formats.quote_meta,
                (content_w - head_left).max(32.0),
            )?;
            let lh = gfx::metrics(&layout).height.min(18.0);
            cursor_y = reply_y + lh + 2.0;
            reply_line = Some(layout);
        }
        let mut gif_label = None;
        let mut gif_rect = None;
        let mut gif_remove_rect = None;
        if let Some(gif) = gif {
            let gy = cursor_y + 5.0;
            let kind = if gif.kind == caper_client::klipy::Kind::Sticker {
                "Sticker"
            } else {
                "GIF"
            };
            let label_text = if gif.title.trim().is_empty() {
                kind.to_string()
            } else {
                format!("{kind}: {}", gif.title.trim())
            };
            let max_label_w = (content_w - 36.0).max(40.0);
            let layout = g.layout(&gfx::wide(&label_text), &g.formats.quote_name, max_label_w)?;
            let lm = gfx::metrics(&layout);
            let chip_h = 22.0;
            let chip_w = (lm.widthIncludingTrailingWhitespace + 32.0).min(content_w);
            gif_rect = Some((content_x, gy, chip_w, chip_h));
            gif_remove_rect = Some((content_x + chip_w - 22.0, gy, 22.0, chip_h));
            cursor_y = gy + chip_h;
            gif_label = Some(layout);
        }
        let mut error_layout = None;
        let mut error_y = cursor_y;
        let mut reload_label = None;
        let mut reload_rect = None;
        if let Some(msg) = error {
            error_y = cursor_y + 4.0;
            let err = g.layout(&gfx::wide(msg), &g.formats.quote_meta, content_w)?;
            let eh = gfx::metrics(&err).height;
            cursor_y = error_y + eh + 6.0;
            let label = g.layout(
                &gfx::wide("Discard draft and load latest"),
                &g.formats.quote_name,
                content_w,
            )?;
            let lm = gfx::metrics(&label);
            let rw = (lm.widthIncludingTrailingWhitespace + 16.0).min(content_w);
            let rh = 24.0;
            reload_rect = Some((content_x, cursor_y, rw, rh));
            cursor_y += rh;
            error_layout = Some(err);
            reload_label = Some(label);
        }
        let height = cursor_y + pad_y + REPLY_SHELL_PAD;
        Ok(Self {
            title,
            title_w,
            hint,
            reply_line,
            reply_y,
            gif_label,
            gif_rect,
            gif_remove_rect,
            error: error_layout,
            error_y,
            reload_label,
            reload_rect,
            height,
            cancel_hover: false,
            reload_hover: false,
            gif_remove_hover: false,
        })
    }

    pub fn cancel_rect(bar: Rect) -> Rect {
        ReplyBar::cancel_rect(bar)
    }

    pub fn reload_rect(&self, (x, y, _, _): Rect) -> Option<Rect> {
        let (rx, ry, rw, rh) = self.reload_rect?;
        Some((x + rx, y + ry, rw, rh))
    }

    pub fn gif_remove_rect(&self, (x, y, _, _): Rect) -> Option<Rect> {
        let (rx, ry, rw, rh) = self.gif_remove_rect?;
        Some((x + rx, y + ry, rw, rh))
    }

    pub fn draw(&self, g: &Gfx, dc: &ID2D1DeviceContext, x: f32, y: f32, w: f32) -> Result<()> {
        let h = self.height;
        let shell = rect(x, y, x + w, y + h);
        fill_round(dc, shell, RADIUS_COMPOSER, &g.brushes.composer);
        stroke_round(dc, shell, RADIUS_COMPOSER, &g.brushes.border);
        let card = rect(
            x + REPLY_SHELL_PAD,
            y + REPLY_SHELL_PAD,
            x + w - REPLY_SHELL_PAD,
            y + h - REPLY_SHELL_PAD,
        );
        fill_round(
            dc,
            card,
            REPLY_CARD_RADIUS,
            &g.solid(crate::theme::surface_conversation())?,
        );
        stroke_round(dc, card, REPLY_CARD_RADIUS, &g.brushes.border);

        let pad_y = 5.0;
        let hx = card.left + REPLY_CARD_PAD_X;
        let hy = card.top + pad_y;
        let iy = hy + (REPLY_HEAD_H - REPLY_ARROW) / 2.0;
        icons::draw(
            dc,
            Icon::Pencil,
            rect(hx, iy, hx + REPLY_ARROW, iy + REPLY_ARROW),
            crate::theme::terracotta_bright(),
            1.0,
        );
        let tx = hx + REPLY_ARROW + 6.0;
        let ty = hy + 2.0;
        crate::text::draw(dc, &self.title, tx, ty, &g.brushes.text);
        crate::text::draw(dc, &self.hint, tx + self.title_w, ty, &g.brushes.muted);

        if let Some(reply_line) = &self.reply_line {
            let dy = y + self.reply_y - 3.0;
            unsafe {
                dc.DrawLine(
                    windows_numerics::Vector2 { X: hx, Y: dy },
                    windows_numerics::Vector2 {
                        X: card.right - REPLY_CARD_PAD_X,
                        Y: dy,
                    },
                    &g.brushes.border,
                    1.0,
                    None,
                );
            }
            let riy = y + self.reply_y + 1.0;
            icons::draw(
                dc,
                Icon::Reply,
                rect(hx, riy, hx + REPLY_ARROW, riy + REPLY_ARROW),
                crate::theme::text_muted(),
                1.0,
            );
            crate::text::draw(dc, reply_line, tx, y + self.reply_y, &g.brushes.muted);
        }

        if let (Some(label), Some((gx, gy, gw, gh))) = (&self.gif_label, self.gif_rect) {
            let gr = rect(x + gx, y + gy, x + gx + gw, y + gy + gh);
            fill_round(dc, gr, RADIUS_ITEM, &g.brushes.raised);
            stroke_round(dc, gr, RADIUS_ITEM, &g.brushes.border);
            let lm = gfx::metrics(label);
            crate::text::draw(
                dc,
                label,
                gr.left + 8.0,
                gr.top + (gh - lm.height) / 2.0,
                &g.brushes.text,
            );
            if let Some((rx, ry, rw, rh)) = self.gif_remove_rect {
                let rr = rect(x + rx, y + ry, x + rx + rw, y + ry + rh);
                if self.gif_remove_hover {
                    fill_round(dc, rr, RADIUS_ITEM, &g.brushes.hover);
                }
                let pad = (rw - 11.0) / 2.0;
                let vpad = (rh - 11.0) / 2.0;
                icons::draw(
                    dc,
                    Icon::Close,
                    rect(
                        rr.left + pad,
                        rr.top + vpad,
                        rr.right - pad,
                        rr.bottom - vpad,
                    ),
                    if self.gif_remove_hover {
                        crate::theme::text()
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                );
            }
        }

        if let Some(err) = &self.error {
            crate::text::draw(dc, err, hx, y + self.error_y, &g.brushes.error);
        }
        if let (Some(label), Some((rx, ry, rw, rh))) = (&self.reload_label, self.reload_rect) {
            let rr = rect(x + rx, y + ry, x + rx + rw, y + ry + rh);
            fill_round(
                dc,
                rr,
                RADIUS_ITEM,
                if self.reload_hover {
                    &g.brushes.hover
                } else {
                    &g.brushes.raised
                },
            );
            stroke_round(dc, rr, RADIUS_ITEM, &g.brushes.border);
            let lm = gfx::metrics(label);
            crate::text::draw(
                dc,
                label,
                rr.left + 8.0,
                rr.top + (rh - lm.height) / 2.0,
                &g.brushes.text,
            );
        }

        let (cx, cy, s, _) = Self::cancel_rect((x, y, w, h));
        if self.cancel_hover {
            fill_round(
                dc,
                rect(cx, cy, cx + s, cy + s),
                RADIUS_ITEM,
                &g.brushes.hover,
            );
        }
        let icon = (s - 14.0) / 2.0;
        icons::draw(
            dc,
            Icon::Close,
            rect(cx + icon, cy + icon, cx + s - icon, cy + s - icon),
            if self.cancel_hover {
                crate::theme::text()
            } else {
                crate::theme::text_muted()
            },
            1.0,
        );
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// The window's side.

impl App {
    /// The row the toolbar shows on: the one whose menu or picker is open,
    /// else the hovered one. A thread row's or a composer's picker belongs
    /// to no channel row.
    pub fn bar_row(&self) -> Option<usize> {
        if self.modal_open() {
            return None;
        }
        self.menu
            .as_ref()
            .filter(|m| !m.in_thread)
            .map(|m| m.row)
            .or_else(|| {
                let row = self.picker.as_ref()?.row;
                (row < self.c.messages.len()).then_some(row)
            })
            .or(self.hover_row)
            // Call records and sending messages offer no actions.
            .filter(|&i| {
                self.c
                    .messages
                    .get(i)
                    .is_none_or(|m| m.call.is_none() && !m.pending)
            })
    }

    /// Row `i`'s toolbar controls, as the egui client offers them: quick
    /// reactions, Reply in thread, Reply and Add reaction, then More.
    /// A deleted message's existing thread remains reachable.
    pub fn tools(&self, i: usize) -> Vec<ToolState> {
        let Some(m) = self
            .c
            .messages
            .get(i)
            .filter(|m| m.call.is_none() && !m.pending)
        else {
            return Vec::new();
        };
        let deleted = m.deleted;
        // The development mock offers everything, like the recreations.
        let can_react = !deleted && self.live.as_ref().is_none_or(|l| l.can_react());
        let can_add = !deleted && self.live.as_ref().is_none_or(|l| l.can_add_reactions());
        let mut out = Vec::new();
        if !deleted {
            for k in 0..3 {
                let q = quick(k);
                let on = m
                    .reactions
                    .iter()
                    .any(|r| r.mine && same_emoji(&r.emoji, &q));
                // Your own reaction can always be taken back.
                out.push(ToolState {
                    tool: Tool::Quick(k),
                    enabled: can_add || on,
                    on,
                });
            }
        }
        if !deleted
            || self
                .live
                .as_ref()
                .and_then(|l| l.message(&m.id))
                .is_some_and(|m| m.thread.is_some() || m.thread_root_id.is_some())
        {
            out.push(ToolState {
                tool: Tool::Thread,
                enabled: self.live.is_some(),
                on: false,
            });
        }
        if can_react {
            out.push(ToolState {
                tool: Tool::Reply,
                enabled: true,
                on: false,
            });
        }
        if !deleted {
            out.push(ToolState {
                tool: Tool::Emoji,
                enabled: can_add,
                on: false,
            });
        }
        out.push(ToolState {
            tool: Tool::More,
            enabled: self.live.is_some(),
            on: false,
        });
        out
    }

    /// Row `i`'s toolbar rectangle in client DIPs, where it shows on hover.
    pub fn bar_rect_for(&self, i: usize) -> Rect {
        let w = bar_width(self.tools(i).len());
        let max_y = (self.typing_rect().1 - self.history_y() - BAR_H).max(0.0);
        let y =
            ((self.rows.top[i] - self.scroll_top) as f32 + self.row_bar_top(i)).clamp(0.0, max_y);
        let x = (self.chat_width().min(self.list_w()) - w - 16.0).max(0.0);
        (self.list_x() + x, self.history_y() + y, w, BAR_H)
    }

    /// The shown toolbar's rectangle and its row.
    pub fn toolbar_rect(&self) -> Option<(usize, Rect)> {
        let i = self.bar_row()?;
        Some((i, self.bar_rect_for(i)))
    }

    /// Row `i`'s control `k` in client DIPs.
    pub fn tool_rect(&self, i: usize, k: usize) -> Rect {
        let (x, y, _, _) = self.bar_rect_for(i);
        let (sx, sy, w, h) = slot_rect(k);
        (x + sx, y + sy, w, h)
    }

    /// The shown toolbar's control under (x, y): its row and index.
    pub fn tool_at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        if self.covered(x, y) {
            return None;
        }
        let (i, _) = self.toolbar_rect()?;
        (0..self.tools(i).len())
            .find(|&k| contains(self.tool_rect(i, k), x, y))
            .map(|k| (i, k))
    }

    /// Tracks the hovered toolbar control; true when it changed.
    pub fn track_tool_hover(&mut self) {
        let hit = self.pointer.and_then(|(x, y)| self.tool_at(x, y));
        let hover = hit.map(|(_, k)| k);
        if hover != self.tool_hover {
            self.tool_hover = hover;
            if let Some((i, k)) = hit
                && self
                    .tools(i)
                    .get(k)
                    .is_some_and(|t| t.enabled && t.tool == Tool::Thread)
                && let Some(id) = self.c.messages.get(i).map(|m| m.id.clone())
                && let Some(live) = &mut self.live
            {
                live.prefetch_thread(&id);
            }
            self.need = true;
        }
    }

    /// Clicks and UIA Invoke on row `i`'s toolbar control.
    pub fn tool_activate(&mut self, i: usize, tool: Tool) {
        let Some(t) = self.tools(i).into_iter().find(|t| t.tool == tool) else {
            return;
        };
        if !t.enabled {
            return;
        }
        match tool {
            Tool::Quick(k) => {
                let id = self.c.messages[i].id.clone();
                if let Some(live) = &mut self.live {
                    live.react(&id, &quick(k), !t.on);
                }
                if let Err(e) = self.drain_live() {
                    eprintln!("reaction update failed: {e:?}");
                }
            }
            Tool::Thread => self.reply_in_thread(&self.c.messages[i].id.clone()),
            Tool::Reply => self.select_reply(i),
            Tool::Emoji => self.open_picker(i),
            Tool::More => self.open_menu(i),
        }
    }

    // ---- picker ----

    /// Opens "Add a reaction" for row `i` under its toolbar's button; a
    /// second click on the same button closes it.
    pub fn open_picker(&mut self, i: usize) {
        let k = self
            .tools(i)
            .iter()
            .position(|t| t.tool == Tool::Emoji)
            .unwrap_or(0);
        let (x, y, _, h) = self.tool_rect(i, k);
        self.open_picker_at(i, (x, y + h + 4.0));
    }

    /// Opens "Add a reaction" for row `i` under the Add reaction button
    /// after its chips.
    pub fn open_add_picker(&mut self, i: usize) {
        if !self
            .live
            .as_ref()
            .is_some_and(crate::live::Live::can_add_reactions)
        {
            return;
        }
        let (_, ry, _, _) = self.row_rect(i);
        let Some((_, r)) = self
            .row_controls(i)
            .into_iter()
            .find(|(a, _)| *a == crate::list::Action::Add)
        else {
            return;
        };
        self.open_picker_at(i, (self.list_x() + r.left, ry + r.bottom + 4.0));
    }

    fn open_picker_at(&mut self, i: usize, anchor: (f32, f32)) {
        let Some(id) = self.c.messages.get(i).map(|m| m.id.clone()) else {
            return;
        };
        self.open_picker_for(i, id, anchor);
    }

    /// Opens "Add a reaction" for message `id` at `anchor`; `row` is its
    /// channel row (the thread pane passes one past the rows).
    pub fn open_picker_for(&mut self, row: usize, id: String, anchor: (f32, f32)) {
        let i = row;
        if self.picker.as_ref().is_some_and(|p| p.id == id) {
            return self.close_picker();
        }
        self.close_menu();
        self.close_gifs(false);
        self.set_composer_focus(false);
        let mut picker = Picker::new(i, id, anchor, (self.w, self.h));
        // Reactions add your spaces' emoji: the last list now, refreshed.
        picker.custom = true;
        picker.space_id = self
            .c
            .direct
            .is_none()
            .then(|| self.ids.spaces.get(self.c.space).cloned())
            .flatten();
        picker.refresh();
        if let Some(live) = &mut self.live {
            live.emoji(custom::Operation::Catalog);
        }
        self.picker = Some(picker);
        self.picker_changed(true);
        self.events |= EV_SCREEN | EV_FOCUS;
    }

    /// A composer's Emoji button toggles "Insert emoji" above it, as in
    /// egui: the channel's (`root` None) or thread `root`'s reply box. The
    /// choice replaces the selection the draft had.
    pub fn toggle_composer_emoji(&mut self, root: Option<String>) {
        if self.emoji_open_for(root.as_deref()) {
            return self.close_picker_refocus();
        }
        let (button, composer) = match &root {
            Some(_) => (
                self.thread_part_rect(crate::thread::Part::Emoji),
                self.thread.as_ref().map(|t| &t.composer),
            ),
            None => (
                self.box_part_rect(crate::uploads::Part::Emoji),
                Some(&self.composer),
            ),
        };
        let (Some((x, y, w, h)), Some(c)) = (button, composer) else {
            return;
        };
        let (start, end) = c.selection();
        self.close_picker();
        self.close_menu();
        self.close_gifs(false);
        self.set_composer_focus(false);
        self.set_thread_focus(false);
        // Above the button, ending at it (egui's right-bottom pivot).
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let anchor = (cx + 14.0 - PICKER_W, cy - 18.0 - PICKER_H);
        let mut picker = Picker::new(usize::MAX, String::new(), anchor, (self.w, self.h));
        picker.insert = Some((
            root.map_or(InsertTarget::Channel, InsertTarget::Thread),
            start,
            end,
        ));
        self.picker = Some(picker);
        self.picker_changed(true);
        self.events |= EV_SCREEN | EV_FOCUS;
    }

    /// Whether "Insert emoji" is open for that composer (`root` None is
    /// the channel's), which lights its button.
    pub fn emoji_open_for(&self, root: Option<&str>) -> bool {
        self.picker
            .as_ref()
            .and_then(|p| p.insert.as_ref())
            .is_some_and(|(r, ..)| match r {
                InsertTarget::Channel => root.is_none(),
                InsertTarget::Thread(id) => root == Some(id),
                InsertTarget::Profile(_)
                | InsertTarget::Category
                | InsertTarget::TypingStatus
                | InsertTarget::InboxReact => false,
            })
    }

    pub fn profile_emoji_open(&self) -> bool {
        self.picker
            .as_ref()
            .and_then(|p| p.insert.as_ref())
            .is_some_and(|(target, ..)| matches!(target, InsertTarget::Profile(_)))
    }

    pub fn toggle_profile_emoji(&mut self) {
        if self.profile_emoji_open() {
            return self.close_picker_refocus();
        }
        let Some(card) = &self.profile else { return };
        let id = card.id.clone();
        let (start, end) = card.field.selection();
        let Some((_, (x, y, w, _))) = self
            .profile_parts()
            .into_iter()
            .find(|(p, _)| *p == crate::profile::PPart::Emoji)
        else {
            return;
        };
        self.close_picker();
        self.close_menu();
        self.close_gifs(false);
        self.set_profile_focus(false);
        let mut picker = Picker::new(
            usize::MAX,
            String::new(),
            (x + w - PICKER_W, y - PICKER_H - 6.0),
            (self.w, self.h),
        );
        picker.insert = Some((InsertTarget::Profile(id), start, end));
        self.picker = Some(picker);
        self.picker_changed(true);
        self.events |= EV_SCREEN | EV_FOCUS;
    }

    /// Opens the reaction picker at `anchor` choosing for `target`.
    pub fn open_insert_picker(&mut self, target: InsertTarget, anchor: (f32, f32)) {
        self.close_picker();
        self.close_menu();
        self.close_gifs(false);
        let mut picker = Picker::new(usize::MAX, String::new(), anchor, (self.w, self.h));
        picker.insert = Some((target, 0, 0));
        self.picker = Some(picker);
        self.picker_changed(true);
        self.events |= EV_SCREEN | EV_FOCUS;
    }

    /// Closes the picker; "Insert emoji" returns focus to its composer.
    fn close_picker_refocus(&mut self) {
        let target = self.picker.as_ref().and_then(|p| p.insert.clone());
        self.close_picker();
        match target {
            Some((InsertTarget::Profile(_), ..)) => self.set_profile_focus(true),
            Some((InsertTarget::Thread(_), ..)) => self.set_thread_focus(true),
            Some((InsertTarget::Channel, ..)) => self.set_composer_focus(true),
            Some((InsertTarget::Category, ..)) => self.focus_category_field(),
            Some((InsertTarget::TypingStatus, ..)) => self.focus_typing_field(),
            Some((InsertTarget::InboxReact, ..)) => self.focus_inbox_field(),
            None => {}
        }
    }

    /// Puts `emoji` in place of `start..end` in that composer's draft.
    fn insert_composer_emoji(
        &mut self,
        target: InsertTarget,
        start: usize,
        end: usize,
        emoji: &str,
    ) {
        let c = match &target {
            InsertTarget::Profile(id) => {
                if !self.profile_part_enabled(crate::profile::PPart::Field) {
                    return;
                }
                self.profile
                    .as_mut()
                    .filter(|c| c.id == *id)
                    .map(|c| &mut c.field)
            }
            InsertTarget::Thread(root) => self
                .thread
                .as_mut()
                .filter(|t| t.root == *root)
                .map(|t| &mut t.composer),
            InsertTarget::Channel => Some(&mut self.composer),
            InsertTarget::Category => return self.choose_category_emoji(emoji),
            InsertTarget::TypingStatus => return self.choose_typing_emoji(emoji),
            InsertTarget::InboxReact => return self.choose_inbox_react(emoji),
        };
        let Some(c) = c else { return };
        let len = c.text.len();
        (c.anchor, c.caret) = (start.min(len), end.min(len));
        c.commit(&gfx::wide(emoji));
        match target {
            InsertTarget::Profile(_) => self.profile_changed(),
            InsertTarget::Thread(_) => self.thread_composer_changed(),
            InsertTarget::Channel => self.composer_changed(),
            InsertTarget::Category | InsertTarget::TypingStatus | InsertTarget::InboxReact => {}
        }
    }

    pub fn close_picker(&mut self) {
        if self.picker.take().is_some() {
            // An Insert emoji button stops being lit.
            self.dirty.composer = true;
            self.dirty.thread_box = true;
            self.dirty.profile = true;
            self.picker_changed(false);
            self.events |= EV_SCREEN | EV_FOCUS;
        }
    }

    /// After the picker's search, category, scroll or hover changed.
    pub fn picker_changed(&mut self, text: bool) {
        let mut search_req: Option<String> = None;
        let g = &self.g;
        if let Some(p) = &mut self.picker
            && text
        {
            p.search.caret_on = true;
            let w = p.search.width;
            if let Err(e) = p.search.relayout_with(g, &g.formats.composer, 15.0, w) {
                eprintln!("picker layout failed: {e:?}");
            }
            let q = p.query();
            if q.chars().count() < 2 {
                p.semantic_query.clear();
                p.semantic_ids.clear();
                p.last_sent_query.clear();
            } else if p.custom && !p.spaces.is_empty() && p.last_sent_query != q {
                p.last_sent_query = q.clone();
                search_req = Some(q);
            }
            p.refresh();
            self.events |= EV_TEXT | EV_SCREEN;
        }
        if let Some(query) = search_req {
            let space = self
                .c
                .direct
                .is_none()
                .then(|| self.ids.spaces.get(self.c.space).cloned())
                .flatten();
            if let Some(live) = &mut self.live {
                live.emoji(custom::Operation::Search { query, space });
            }
        }
        self.dirty.picker = true;
        self.need = true;
        self.ime_position();
    }

    pub fn picker_activate(&mut self, part: PPart) {
        let Some(p) = &mut self.picker else { return };
        match part {
            PPart::Close => return self.close_picker_refocus(),
            PPart::Category(k) => {
                p.category = k;
                p.search.text.clear();
                p.search.caret = 0;
                p.search.anchor = 0;
                p.scroll = 0.0;
            }
            PPart::Search => {
                p.search.focused = true;
                self.events |= EV_FOCUS;
            }
            PPart::Add => {
                // The message's space first, then the one whose emoji show.
                let here = self
                    .c
                    .direct
                    .is_none()
                    .then(|| self.ids.spaces.get(self.c.space))
                    .flatten();
                let shown = p.space().map(|space| space.id.as_str());
                let spaces = custom::catalog().unwrap_or_default();
                let space = custom::add_space(&spaces, here.map(String::as_str), shown);
                self.close_picker();
                return self.open_add_emoji(space);
            }
            PPart::Emoji(i) => {
                let Some(choice) = p.choices.get(i) else {
                    return;
                };
                let (id, emoji) = (p.id.clone(), choice.emoji());
                if let Some((root, start, end)) = p.insert.clone() {
                    self.close_picker_refocus();
                    return self.insert_composer_emoji(root, start, end, &emoji);
                }
                if let Some(live) = &mut self.live {
                    live.react(&id, &emoji, true);
                }
                self.close_picker();
                if let Err(e) = self.drain_live() {
                    eprintln!("reaction update failed: {e:?}");
                }
                return;
            }
        }
        self.picker_changed(true);
    }

    /// Input while the picker is open. None leaves it to the normal handler.
    pub fn picker_input(
        &mut self,
        msg: u32,
        wp: WPARAM,
        x: f32,
        y: f32,
        ctrl: bool,
        shift: bool,
    ) -> Option<Option<LRESULT>> {
        let done = Some(Some(LRESULT(0)));
        let hwnd = self.hwnd;
        // Wheel messages carry screen coordinates; the pointer is in client DIPs.
        let in_picker = self.pointer_in_picker();
        let p = self.picker.as_mut()?;
        match msg {
            WM_MOUSEMOVE => {
                let hover = p.hit(x, y);
                if hover != p.hover {
                    p.hover = hover;
                    self.dirty.picker = true;
                    self.need = true;
                }
                if contains(p.rect(), x, y) { done } else { None }
            }
            WM_LBUTTONDOWN => {
                if !contains(p.rect(), x, y) {
                    // An outside click closes only the picker and still
                    // reaches what it landed on, as in the egui client;
                    // its own Insert emoji button toggles it.
                    let own = match p.insert.as_ref().map(|(target, ..)| target) {
                        Some(InsertTarget::Profile(_)) => {
                            self.profile_parts().iter().any(|(part, r)| {
                                *part == crate::profile::PPart::Emoji && contains(*r, x, y)
                            })
                        }
                        Some(InsertTarget::Thread(_)) => {
                            self.in_thread(x, y)
                                && self.thread_hit(x, y) == Some(crate::thread::Part::Emoji)
                        }
                        Some(InsertTarget::Channel) => {
                            self.box_part_at(x, y) == Some(crate::uploads::Part::Emoji)
                        }
                        Some(
                            InsertTarget::Category
                            | InsertTarget::TypingStatus
                            | InsertTarget::InboxReact,
                        ) => self
                            .dialog
                            .as_ref()
                            .is_some_and(|d| d.hit(x, y) == Some(crate::overlay::Part::Emoji)),
                        None => false,
                    };
                    if own {
                        self.close_picker_refocus();
                        return done;
                    }
                    let over_dialog_backdrop = self.dialog_emoji_open()
                        && !self.dialog.as_ref().is_some_and(|d| d.on_card(x, y));
                    self.close_picker();
                    if over_dialog_backdrop {
                        return done;
                    }
                    return None;
                }
                match p.hit(x, y) {
                    Some(PPart::Search) => {
                        let (ox, oy) = p.text_origin();
                        let pos = p.search.hit(x - ox, y - oy);
                        p.search.move_to(pos, shift);
                        p.search.focused = true;
                        self.picker_changed(false);
                    }
                    Some(part) => self.picker_activate(part),
                    None => {}
                }
                done
            }
            WM_MOUSEWHEEL if in_picker => {
                let delta = ((wp.0 >> 16) & 0xffff) as i16 as f32;
                p.scroll = (p.scroll - delta / 120.0 * 48.0).clamp(0.0, p.max_scroll());
                p.hover = self.pointer.and_then(|(x, y)| p.hit(x, y));
                self.picker_changed(false);
                self.events |= EV_SCREEN;
                done
            }
            WM_LBUTTONDBLCLK => {
                if p.hit(x, y) == Some(PPart::Search) {
                    done
                } else {
                    self.picker_input(WM_LBUTTONDOWN, wp, x, y, ctrl, shift)
                }
            }
            WM_SETCURSOR => {
                let (px, py) = self.pointer.filter(|(x, y)| contains(p.rect(), *x, *y))?;
                let cursor = match p.hit(px, py) {
                    Some(PPart::Search) => IDC_IBEAM,
                    Some(_) => IDC_HAND,
                    None => IDC_ARROW,
                };
                unsafe {
                    SetCursor(LoadCursorW(None, cursor).ok());
                }
                Some(Some(LRESULT(1)))
            }
            WM_KEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                match vk {
                    VK_ESCAPE => self.close_picker_refocus(),
                    // The grid takes no keyboard focus, so Enter picks the
                    // best search match; otherwise a keyboard could only
                    // search, never choose.
                    VK_RETURN
                        if p.search.focused
                            && !p.search.composing
                            && !p.search.text.is_empty()
                            && !p.choices.is_empty() =>
                    {
                        self.picker_activate(PPart::Emoji(0));
                    }
                    _ if ctrl && vk == VIRTUAL_KEY('C' as u16) => {
                        let (a, b) = p.search.selection();
                        if b > a {
                            crate::set_clipboard(hwnd, &p.search.text[a..b]);
                        }
                    }
                    _ if p.search.focused && p.search.edit_key(hwnd, vk, ctrl, shift, false) => {
                        self.picker_changed(true);
                    }
                    _ => return Some(None),
                }
                done
            }
            WM_CHAR => {
                let c = wp.0 as u16;
                if p.search.focused && !ctrl && c >= 0x20 && c != 0x7f {
                    p.search.insert(&[c]);
                    self.picker_changed(true);
                }
                done
            }
            _ => None,
        }
    }

    fn pointer_in_picker(&self) -> bool {
        let (Some(p), Some((x, y))) = (&self.picker, self.pointer) else {
            return false;
        };
        contains(p.rect(), x, y)
    }

    // ---- reply ----

    /// Replies to row `i` from the composer, as the egui client's Reply does.
    pub fn select_reply(&mut self, i: usize) {
        let Some(m) = self
            .c
            .messages
            .get(i)
            .and_then(|r| self.live.as_ref()?.message(&r.id))
        else {
            return;
        };
        let (_, _, bw, _) = self.box_rect();
        match ReplyBar::new(&self.g, core::MessageReply::from_message(&m), bw.max(80.0)) {
            Ok(bar) => self.reply = Some(bar),
            Err(e) => eprintln!("reply layout failed: {e:?}"),
        }
        self.close_menu();
        self.set_composer_focus(true);
        self.reply_changed();
    }

    pub fn cancel_reply(&mut self) {
        if self.reply.take().is_some() {
            self.reply_changed();
        }
    }

    fn reply_changed(&mut self) {
        self.dirty.layout = true;
        self.dirty.reply = true;
        self.events |= EV_SCREEN;
        self.need = true;
    }

    /// The reply or edit banner's height and the gap under it; 0 without one.
    pub fn reply_h(&self) -> f32 {
        if let Some(b) = &self.edit_bar {
            b.height + REPLY_GAP
        } else {
            self.reply.as_ref().map_or(0.0, |r| r.height + REPLY_GAP)
        }
    }

    /// The reply or edit banner's rectangle (client DIPs), flush with the composer pill.
    pub fn reply_rect(&self) -> Option<Rect> {
        let height = self
            .edit_bar
            .as_ref()
            .map(|b| b.height)
            .or_else(|| self.reply.as_ref().map(|r| r.height))?;
        let (bx, by, bw, _) = self.box_rect();
        Some((bx, by - REPLY_GAP - height, bw.max(80.0), height))
    }

    pub fn reply_cancel_rect(&self) -> Option<Rect> {
        Some(ReplyBar::cancel_rect(self.reply_rect()?))
    }

    pub fn reply_item_at(&self, x: f32, y: f32) -> Option<usize> {
        if self.edit_bar.is_some() {
            return None;
        }
        let bar = self.reply_rect()?;
        self.reply.as_ref()?.hit_item(bar, x, y)
    }

    pub fn activate_reply_action(&mut self, action: ReplyAction) {
        match action {
            ReplyAction::Viewer { items, index } => self.open_viewer(items, index),
            ReplyAction::Voice(a) => {
                self.play_attachment(&a, None);
                self.dirty.reply = true;
                self.need = true;
            }
            ReplyAction::File(a) => {
                if let Some(live) = &mut self.live {
                    let resolved = live.media.resolve(&a);
                    let unix = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs() as i64);
                    if let Some(url) = live.media.open(&resolved, unix) {
                        crate::open_link(&url);
                    }
                }
                let _ = self.drain_live();
            }
            ReplyAction::Url(url) => crate::open_link(&url),
        }
    }

    /// Clicks on the reply or edit banner: Cancel, Reload, or any reply item.
    pub fn reply_click(&mut self, x: f32, y: f32) -> bool {
        if self.edit_bar.is_some() {
            if self.reply_cancel_rect().is_some_and(|r| contains(r, x, y)) {
                self.cancel_edit();
                return true;
            }
            if let Some(bar) = self.reply_rect()
                && self
                    .edit_bar
                    .as_ref()
                    .and_then(|b| b.gif_remove_rect(bar))
                    .is_some_and(|r| contains(r, x, y))
            {
                if let Some(e) = &mut self.edit {
                    e.gif = None;
                    e.gif_share = None;
                }
                self.rebuild_edit_bar();
                return true;
            }
            if let Some(bar) = self.reply_rect()
                && self
                    .edit_bar
                    .as_ref()
                    .and_then(|b| b.reload_rect(bar))
                    .is_some_and(|r| contains(r, x, y))
            {
                self.reload_edit();
                return true;
            }
            return self.reply_rect().is_some_and(|r| contains(r, x, y));
        }
        if self.reply_cancel_rect().is_some_and(|r| contains(r, x, y)) {
            self.cancel_reply();
            return true;
        }
        if let Some(idx) = self.reply_item_at(x, y)
            && let Some(action) = self.reply.as_ref().and_then(|r| r.action_for(idx))
        {
            self.activate_reply_action(action);
            return true;
        }
        self.reply_rect().is_some_and(|r| contains(r, x, y))
    }

    pub fn track_reply_hover(&mut self) {
        let pointer = self.pointer.filter(|&(x, y)| !self.covered(x, y));
        let cancel_hover = pointer
            .zip(self.reply_cancel_rect())
            .is_some_and(|((x, y), r)| contains(r, x, y));
        if self.edit_bar.is_some() {
            let reload_rect = self
                .reply_rect()
                .and_then(|bar| self.edit_bar.as_ref()?.reload_rect(bar));
            let reload_hover = pointer
                .zip(reload_rect)
                .is_some_and(|((x, y), r)| contains(r, x, y));
            let gif_remove_rect = self
                .reply_rect()
                .and_then(|bar| self.edit_bar.as_ref()?.gif_remove_rect(bar));
            let gif_remove_hover = pointer
                .zip(gif_remove_rect)
                .is_some_and(|((x, y), r)| contains(r, x, y));
            if let Some(b) = &mut self.edit_bar
                && (b.cancel_hover != cancel_hover
                    || b.reload_hover != reload_hover
                    || b.gif_remove_hover != gif_remove_hover)
            {
                b.cancel_hover = cancel_hover;
                b.reload_hover = reload_hover;
                b.gif_remove_hover = gif_remove_hover;
                self.dirty.reply = true;
                self.need = true;
            }
            return;
        }
        let hover_item = pointer.and_then(|(x, y)| self.reply_item_at(x, y));
        if let Some(r) = &mut self.reply
            && (r.cancel_hover != cancel_hover || r.hover_item != hover_item)
        {
            r.cancel_hover = cancel_hover;
            r.hover_item = hover_item;
            self.dirty.reply = true;
            self.need = true;
        }
    }

    /// After the composer's width changed: lays the reply or edit banner out again.
    pub fn relayout_reply(&mut self) {
        if self.edit.is_some() {
            self.rebuild_edit_bar();
            return;
        }
        let (_, _, bw, _) = self.box_rect();
        if let Some(r) = self.reply.take() {
            match ReplyBar::new(&self.g, r.target, bw.max(80.0)) {
                Ok(bar) => self.reply = Some(bar),
                Err(e) => eprintln!("reply layout failed: {e:?}"),
            }
        }
    }

    // ---- drawing ----

    /// Redraws the toolbar, picker and reply surfaces when they changed.
    pub fn draw_actions(&mut self) -> Result<()> {
        let s = self.scale;
        let px = |v: f32| (v * s).ceil().max(1.0) as u32;
        let g = &self.g;
        let key = self.bar_row().map(|i| BarKey {
            tools: self.tools(i),
            hover: self.tool_hover,
            open: if self
                .menu
                .as_ref()
                .is_some_and(|m| !m.in_thread && m.row == i)
            {
                Some(Tool::More)
            } else if self.picker.as_ref().is_some_and(|p| p.row == i) {
                Some(Tool::Emoji)
            } else {
                None
            },
        });
        let fresh = self.toolbar.ensure(g, px(BAR_MAX_W), px(BAR_H))?;
        if let Some(key) = &key
            && (fresh
                || std::mem::take(&mut self.dirty.toolbar)
                || self.bar_drawn.as_ref() != Some(key))
        {
            self.toolbar.draw(s, |dc| {
                unsafe { dc.Clear(Some(&D2D1_COLOR_F::default())) };
                draw_bar(g, dc, key, (0.0, 0.0), crate::icon_motion::Surface::Toolbar);
                Ok(())
            })?;
            self.bar_drawn = Some(key.clone());
        }
        if std::mem::take(&mut self.dirty.picker) {
            match &self.picker {
                Some(p) => {
                    self.picker_p.ensure(g, px(PICKER_W), px(PICKER_H))?;
                    self.picker_p.offset((p.x * s).round(), (p.y * s).round())?;
                    self.picker_p.draw(s, |dc| p.draw(g, dc))?;
                }
                None => self.picker_p.hide()?,
            }
        }
        if std::mem::take(&mut self.dirty.reply) {
            let reply_rect = self.reply_rect();
            let playing_voice = self.playback.view().filter(|v| v.playing).map(|v| v.id);
            match (&self.edit_bar, &self.reply, reply_rect) {
                (Some(b), _, Some((x, y, w, h))) => {
                    self.reply_p.ensure(g, px(w), px(h))?;
                    self.reply_p.offset((x * s).round(), (y * s).round())?;
                    self.reply_p.draw(s, |dc| {
                        unsafe { dc.Clear(Some(&D2D1_COLOR_F::default())) };
                        b.draw(g, dc, 0.0, 0.0, w)
                    })?;
                }
                (None, Some(r), Some((x, y, w, h))) => {
                    let media = self.live.as_mut().map(|live| &mut live.media);
                    self.reply_p.ensure(g, px(w), px(h))?;
                    self.reply_p.offset((x * s).round(), (y * s).round())?;
                    self.reply_p.draw(s, |dc| {
                        unsafe { dc.Clear(Some(&D2D1_COLOR_F::default())) };
                        r.draw(g, dc, 0.0, 0.0, w, media, playing_voice.as_deref())
                    })?;
                }
                _ => self.reply_p.offset(-10_000.0, 0.0)?,
            }
        }
        Ok(())
    }
}

/// Whether two reaction emoji are the same, ignoring U+FE0F.
pub fn same_emoji(a: &str, b: &str) -> bool {
    a.replace('\u{fe0f}', "") == b.replace('\u{fe0f}', "")
}
