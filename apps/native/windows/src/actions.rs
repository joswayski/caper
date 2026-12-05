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
const SLOT: f32 = 24.0;
pub const BAR_H: f32 = 30.0;
/// The widest toolbar: three quick reactions and four buttons.
pub const BAR_MAX_W: f32 = 7.0 * SLOT + 6.0;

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

pub fn bar_width(n: usize) -> f32 {
    n as f32 * SLOT + 6.0
}

pub fn slot_rect(k: usize) -> Rect {
    (3.0 + SLOT * k as f32, 3.0, SLOT, SLOT)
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
    fill_round(dc, body, RADIUS_POPOVER, &g.brushes.surface);
    stroke_round(dc, body, RADIUS_POPOVER, &g.brushes.border);
    for (k, t) in key.tools.iter().enumerate() {
        let (sx, sy, sw, sh) = slot_rect(k);
        let r = rect(x + sx, y + sy, x + sx + sw, y + sy + sh);
        let hovered = key.hover == Some(k);
        let open = key.open == Some(t.tool);
        match t.tool {
            Tool::Quick(q) => {
                if t.on || (t.enabled && hovered) {
                    let fill = if t.on {
                        &g.brushes.pressed
                    } else {
                        &g.brushes.raised
                    };
                    fill_round(dc, r, RADIUS, fill);
                    if t.on {
                        stroke_round(dc, r, RADIUS, &g.brushes.terracotta);
                    }
                }
                if let Some(entry) = emoji::find(&quick(q)) {
                    let alpha = if t.enabled { 1.0 } else { 0.5 };
                    let e = rect(r.left + 3.0, r.top + 3.0, r.right - 3.0, r.bottom - 3.0);
                    emoji::draw_with(dc, entry, e, alpha);
                }
            }
            tool => {
                if open || (t.enabled && hovered) {
                    fill_round(dc, r, RADIUS, &g.brushes.raised);
                    if open {
                        stroke_round(dc, r, RADIUS, &g.brushes.terracotta);
                    }
                }
                let (color, alpha) = if !t.enabled {
                    (crate::theme::text_muted(), 0.5)
                } else if open || hovered {
                    (crate::theme::text(), 1.0)
                } else {
                    (crate::theme::text_muted(), 1.0)
                };
                let i = rect(r.left + 5.0, r.top + 5.0, r.right - 5.0, r.bottom - 5.0);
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

const PICKER_W: f32 = 364.0;
const PICKER_H: f32 = 442.0;
const M: f32 = 6.0;
const INNER_W: f32 = PICKER_W - 2.0 * M;
const CAT_Y: f32 = M + 30.0 + 6.0;
const CAT_H: f32 = 40.0;
const SEARCH_Y: f32 = CAT_Y + CAT_H + 10.0;
const SEARCH_H: f32 = 26.0;
const LABEL_Y: f32 = SEARCH_Y + SEARCH_H + 6.0;
const GRID_Y: f32 = LABEL_Y + 17.0 + 6.0;
const CELL_H: f32 = 40.0;
const COLUMNS: usize = 8;
const CELL_W: f32 = INNER_W / COLUMNS as f32;
/// Add emoji's row at the bottom of a reaction picker.
const FOOTER_H: f32 = 36.0;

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
    /// The spaces with emoji, whose categories follow the standard ones
    /// (`category` past `CATEGORIES`), and whether Add emoji shows.
    pub spaces: Vec<EmojiSpace>,
    pub can_add: bool,
    /// "Insert emoji" instead of a reaction: the composer its choice goes
    /// into (channel, thread root, or profile recipient) and the selection
    /// it replaces, in UTF-16 units.
    pub insert: Option<(InsertTarget, usize, usize)>,
}

impl Picker {
    fn new(row: usize, id: String, anchor: (f32, f32), window: (f32, f32)) -> Self {
        let mut search = Composer {
            focused: true,
            caret_on: true,
            ..Default::default()
        };
        search.width = INNER_W - 12.0;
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
            spaces: Vec::new(),
            can_add: false,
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
        self.can_add = !custom::creatable(&catalog).is_empty();
        // The space shown stays chosen; one whose emoji were all removed
        // falls back to the first category.
        let shown = self.space().map(|space| space.id.clone());
        self.spaces = custom::picker_spaces(&catalog)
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
            custom::search(&self.spaces, &query)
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
        PICKER_H - M - GRID_Y - if self.can_add { FOOTER_H } else { 0.0 }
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
            PPart::Close => (M + INNER_W - 28.0, M + 1.0, 28.0, 28.0),
            PPart::Category(k) => {
                let w = INNER_W / self.tabs() as f32;
                (M + w * k as f32, CAT_Y, w, CAT_H)
            }
            PPart::Add => (M, PICKER_H - M - FOOTER_H + 4.0, INNER_W, FOOTER_H - 4.0),
            PPart::Search => (M, SEARCH_Y, INNER_W, SEARCH_H),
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
        let mut out = vec![PPart::Close];
        out.extend((0..self.tabs()).map(PPart::Category));
        out.push(PPart::Search);
        out.extend(self.visible().map(PPart::Emoji));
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
            self.x + M + 6.0,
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
            fill_round(dc, body, RADIUS_POPOVER, &g.brushes.surface);
            stroke_round(dc, body, RADIUS_POPOVER, &g.brushes.border);
            let title = g.layout(&gfx::wide(self.title()), &g.formats.section, 1e6)?;
            let th = gfx::metrics(&title).height;
            crate::text::draw(dc, &title, M, M + (30.0 - th) / 2.0, &g.brushes.text);
            let (cx, cy, cw, ch) = self.local(PPart::Close);
            let close_hover = self.hover == Some(PPart::Close);
            if close_hover {
                fill_round(dc, rect(cx, cy, cx + cw, cy + ch), RADIUS, &g.brushes.hover);
            }
            icons::draw(
                dc,
                Icon::Close,
                rect(cx + 5.0, cy + 5.0, cx + cw - 5.0, cy + ch - 5.0),
                if close_hover {
                    crate::theme::text()
                } else {
                    crate::theme::text_muted()
                },
                1.0,
            );
            for k in 0..self.tabs() {
                let (x, y, w, h) = self.local(PPart::Category(k));
                if self.hover == Some(PPart::Category(k)) {
                    fill_round(
                        dc,
                        rect(x + 2.0, y + 2.0, x + w - 2.0, y + h - 2.0),
                        RADIUS_ITEM,
                        &g.brushes.hover,
                    );
                }
                let (mx, my) = (x + w / 2.0, y + h / 2.0);
                let tile = rect(mx - 11.0, my - 11.0, mx + 11.0, my + 11.0);
                match CATEGORIES.get(k) {
                    Some((_, _, icon)) => {
                        if let Some(entry) = emoji::find(icon) {
                            emoji::draw(dc, entry, tile);
                        }
                    }
                    // A space's tab: its icon, else its initial.
                    None => {
                        let space = &self.spaces[k - CATEGORIES.len()];
                        let icon =
                            crate::avatars::Avatar::new(None, &space.icon_asset, &space.icon_url);
                        if !crate::avatars::draw(dc, &icon, tile, 6.0) {
                            fill_round(dc, tile, 6.0, &g.brushes.raised);
                            let l =
                                g.layout(&gfx::wide(&space.initial()), &g.formats.picker, 22.0)?;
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
                }
                if self.selected_category() == Some(k) {
                    dc.FillRectangle(
                        &rect(x + 2.0, y + h - 1.0, x + w - 2.0, y + h + 1.0),
                        &g.brushes.terracotta,
                    );
                }
            }
            let (sx, sy, sw, sh) = self.local(PPart::Search);
            let field = rect(sx, sy, sx + sw, sy + sh);
            fill_round(dc, field, RADIUS, &g.brushes.composer);
            let stroke = if self.search.focused {
                g.brushes.terracotta.clone()
            } else if self.hover == Some(PPart::Search) {
                g.brushes.terracotta_bright.clone()
            } else {
                g.brushes.border.clone()
            };
            stroke_round(dc, field, RADIUS, &stroke);
            dc.PushAxisAlignedClip(
                &rect(sx + 2.0, sy + 1.0, sx + sw - 2.0, sy + sh - 1.0),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            let hint = g.layout(&gfx::wide("Search emoji"), &g.formats.composer, 1e6)?;
            let (ox, oy) = (sx + 6.0, sy + (sh - LINE) / 2.0);
            self.search
                .draw_text(g, dc, ox, oy, Some((&hint, &g.brushes.hint)));
            dc.PopAxisAlignedClip();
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
            if self.can_add {
                let (x, y, w, h) = self.local(PPart::Add);
                dc.FillRectangle(&rect(x, y - 4.0, x + w, y - 3.0), &g.brushes.border);
                if self.hover == Some(PPart::Add) {
                    fill_round(dc, rect(x, y, x + w, y + h), 8.0, &g.brushes.hover);
                }
                icons::draw(
                    dc,
                    Icon::Plus,
                    rect(
                        x + 8.0,
                        y + (h - 16.0) / 2.0,
                        x + 24.0,
                        y + (h + 16.0) / 2.0,
                    ),
                    crate::theme::text_muted(),
                    1.0,
                );
                let l = g.layout(&gfx::wide(custom::TITLE), &g.formats.picker, w)?;
                let lh = gfx::metrics(&l).height;
                crate::text::draw(dc, &l, x + 30.0, y + (h - lh) / 2.0, &g.brushes.text);
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// The reply above the composer.

pub const REPLY_GAP: f32 = 6.0;
/// The panel's Cancel: a square target, flush with its trailing padding.
const REPLY_CANCEL: f32 = 28.0;
const REPLY_PAD: f32 = 8.0;

/// The "Replying to" panel's layouts at its current width.
pub struct ReplyBar {
    pub target: core::MessageReply,
    name: IDWriteTextLayout,
    text: Option<IDWriteTextLayout>,
    /// The excerpt's resolved mentions (UTF-16), highlighted quietly.
    mentions: Vec<(u32, u32)>,
    pub height: f32,
    pub cancel_hover: bool,
}

impl ReplyBar {
    pub fn new(g: &Gfx, target: core::MessageReply, width: f32) -> Result<Self> {
        let inner = (width - 18.0 - REPLY_CANCEL - REPLY_PAD).max(40.0);
        let name = g.layout(
            &gfx::wide(&format!("Replying to {}", target.author.name)),
            &g.formats.quote_name,
            inner,
        )?;
        // One line, ending in an ellipsis before Cancel.
        unsafe {
            name.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &g.dwrite.CreateEllipsisTrimmingSign(&g.formats.quote_name)?,
            )?;
        }
        let shown = target.full_text.as_deref().unwrap_or(&target.text);
        let mentions = gfx::mention_ranges(shown, &target.mentions);
        let shown = if shown.is_empty() {
            if target.has_attachments {
                core::attachments_label(&target.attachments).to_owned()
            } else {
                "Message".to_owned()
            }
        } else {
            shown.to_owned()
        };
        let text = g.layout(&gfx::wide(&shown), &g.formats.quote, inner)?;
        crate::emoji::apply(&text, &shown, 12.0, 1.0)?;
        // At most two lines, then an ellipsis.
        let mut lines = [DWRITE_LINE_METRICS::default(); 3];
        let mut count = 0;
        let text_h = unsafe {
            let _ = text.GetLineMetrics(Some(&mut lines), &mut count);
            let h: f32 = lines[..(count as usize).min(2)]
                .iter()
                .map(|l| l.height)
                .sum();
            if count > 2 {
                text.SetMaxHeight(h)?;
            }
            h
        };
        let column = gfx::metrics(&name).height + 3.0 + text_h;
        Ok(Self {
            target,
            name,
            text: Some(text),
            mentions,
            height: column.max(REPLY_CANCEL) + 2.0 * REPLY_PAD,
            cancel_hover: false,
        })
    }

    pub fn draw(&self, g: &Gfx, dc: &ID2D1DeviceContext, x: f32, y: f32, w: f32) -> Result<()> {
        // A card: 1px border, card corners, 3% white over the conversation,
        // and a 2px terracotta accent along its rounded left edge.
        let h = self.height;
        fill_round(
            dc,
            rect(x, y, x + w, y + h),
            RADIUS_CARD,
            &g.brushes.terracotta,
        );
        fill_round(
            dc,
            rect(x + 2.0, y, x + w, y + h),
            RADIUS_CARD,
            &g.brushes.border,
        );
        fill_round(
            dc,
            rect(x + 3.0, y + 1.0, x + w - 1.0, y + h - 1.0),
            RADIUS_CARD - 1.0,
            &g.solid(crate::theme::surface_raised())?,
        );
        crate::text::draw(dc, &self.name, x + 10.0, y + 8.0, &g.brushes.muted);
        if let Some(t) = &self.text {
            let y = y + 8.0 + gfx::metrics(&self.name).height + 3.0;
            gfx::fill_quiet_mentions(g, dc, t, &self.mentions, x + 10.0, y);
            crate::text::draw(dc, t, x + 10.0, y, &g.brushes.muted);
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
        let icon = (s - 16.0) / 2.0;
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

    /// Cancel's square inside the panel at `bar`: centred on its height,
    /// flush with its trailing padding.
    pub fn cancel_rect((x, y, w, h): Rect) -> Rect {
        (
            x + w - REPLY_PAD - REPLY_CANCEL,
            y + (h - REPLY_CANCEL) / 2.0,
            REPLY_CANCEL,
            REPLY_CANCEL,
        )
    }
}

// ---------------------------------------------------------------------------
// The window's side.

impl App {
    /// The row the toolbar shows on: the one whose menu or picker is open,
    /// else the hovered one. A thread row's or a composer's picker belongs
    /// to no channel row.
    pub fn bar_row(&self) -> Option<usize> {
        self.menu
            .as_ref()
            .filter(|m| !m.in_thread)
            .map(|m| m.row)
            .or_else(|| {
                let row = self.picker.as_ref()?.row;
                (row < self.c.messages.len()).then_some(row)
            })
            .or(self.hover_row)
            // Join lines and call records offer no actions.
            .filter(|&i| {
                self.c
                    .messages
                    .get(i)
                    .is_none_or(|m| m.join.is_none() && m.call.is_none())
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
            .filter(|m| m.join.is_none() && m.call.is_none())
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
        let y = ((self.rows.top[i] - self.scroll_top) as f32 + self.row_lead(i) - 12.0).max(0.0);
        (
            self.list_x() + self.list_w() - w - 16.0,
            self.history_y() + y,
            w,
            BAR_H,
        )
    }

    /// The shown toolbar's rectangle and its row.
    pub fn toolbar_rect(&self) -> Option<(usize, Rect)> {
        let i = self.bar_row()?;
        Some((i, self.bar_rect_for(i)))
    }

    /// Row `i`'s control `k` in client DIPs.
    pub fn tool_rect(&self, i: usize, k: usize) -> Rect {
        let (x, y, _, _) = self.bar_rect_for(i);
        (x + 3.0 + SLOT * k as f32, y + 3.0, SLOT, SLOT)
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
        let hover = self
            .pointer
            .and_then(|(x, y)| self.tool_at(x, y))
            .map(|(_, k)| k);
        if hover != self.tool_hover {
            self.tool_hover = hover;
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
                InsertTarget::Profile(_) | InsertTarget::Category | InsertTarget::TypingStatus => {
                    false
                }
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
        };
        let Some(c) = c else { return };
        let len = c.text.len();
        (c.anchor, c.caret) = (start.min(len), end.min(len));
        c.commit(&gfx::wide(emoji));
        match target {
            InsertTarget::Profile(_) => self.profile_changed(),
            InsertTarget::Thread(_) => self.thread_composer_changed(),
            InsertTarget::Channel => self.composer_changed(),
            InsertTarget::Category | InsertTarget::TypingStatus => {}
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
        let g = &self.g;
        if let Some(p) = &mut self.picker
            && text
        {
            p.search.caret_on = true;
            let w = p.search.width;
            if let Err(e) = p.search.relayout_with(g, &g.formats.composer, 15.0, w) {
                eprintln!("picker layout failed: {e:?}");
            }
            p.refresh();
            self.events |= EV_TEXT | EV_SCREEN;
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
                let space = p
                    .space()
                    .and_then(|space| {
                        custom::catalog()?
                            .into_iter()
                            .find(|s| s.id == space.id && s.can_create)
                    })
                    .map(|space| space.id);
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
                // The window under the picker still tracks the pointer.
                None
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
                        Some(InsertTarget::Category | InsertTarget::TypingStatus) => self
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
            WM_LBUTTONDBLCLK if contains(p.rect(), x, y) => done,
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
        match ReplyBar::new(&self.g, core::MessageReply::from_message(&m), bw) {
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

    /// The reply panel's height and the gap under it; 0 without a reply.
    pub fn reply_h(&self) -> f32 {
        self.reply.as_ref().map_or(0.0, |r| r.height + REPLY_GAP)
    }

    /// The reply panel's rectangle (client DIPs).
    pub fn reply_rect(&self) -> Option<Rect> {
        let r = self.reply.as_ref()?;
        let (bx, by, bw, _) = self.box_rect();
        Some((bx, by - REPLY_GAP - r.height, bw, r.height))
    }

    pub fn reply_cancel_rect(&self) -> Option<Rect> {
        Some(ReplyBar::cancel_rect(self.reply_rect()?))
    }

    /// Clicks on the reply panel: its Cancel. True when it took the click.
    pub fn reply_click(&mut self, x: f32, y: f32) -> bool {
        if self.reply_cancel_rect().is_some_and(|r| contains(r, x, y)) {
            self.cancel_reply();
            return true;
        }
        self.reply_rect().is_some_and(|r| contains(r, x, y))
    }

    pub fn track_reply_hover(&mut self) {
        let hover = self
            .pointer
            .filter(|&(x, y)| !self.covered(x, y))
            .zip(self.reply_cancel_rect())
            .is_some_and(|((x, y), r)| contains(r, x, y));
        if let Some(r) = &mut self.reply
            && r.cancel_hover != hover
        {
            r.cancel_hover = hover;
            self.dirty.reply = true;
            self.need = true;
        }
    }

    /// After the composer's width changed: lays the reply out again.
    pub fn relayout_reply(&mut self) {
        let (_, _, bw, _) = self.box_rect();
        if let Some(r) = self.reply.take() {
            match ReplyBar::new(&self.g, r.target, bw) {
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
            match (&self.reply, self.reply_rect()) {
                (Some(r), Some((x, y, w, h))) => {
                    self.reply_p.ensure(g, px(w), px(h))?;
                    self.reply_p.offset((x * s).round(), (y * s).round())?;
                    self.reply_p.draw(s, |dc| {
                        unsafe { dc.Clear(Some(&D2D1_COLOR_F::default())) };
                        r.draw(g, dc, 0.0, 0.0, w)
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
