//! Browse channels, quick switcher, keyboard shortcuts, and header-anchored hybrid Search.
use crate::App;
use crate::composer::LINE;
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::overlay::{CARD_PAD, Dialog, Kind, Part, Rect, contains};
use crate::theme::{RADIUS, RADIUS_ITEM, RADIUS_PILL, RADIUS_SMALL};
use caper_client::scheduled::{self, CalendarCell, Date, WEEKDAY_SHORT};
use caper_client::search::{
    SEARCH_HAS_OPTIONS, SearchFilters, SearchHistoryItem, SearchScope, SearchSort,
    SearchSuggestionChannel, SearchSuggestionDirect, SearchSuggestionGroup, SearchSuggestionMember,
    SearchThumbnail, apply_suggestion, format_in_filter_token, iso_date_days_ago,
    search_suggestions,
};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::Result;

const WIDTH: f32 = 520.0;
const SEARCH_MIN_WIDTH: f32 = 640.0;
const SEARCH_MAX_WIDTH: f32 = 760.0;
const ROW_H: f32 = 48.0;
const FIELD_H: f32 = 38.0;
const FIELD_PAD_X: f32 = 10.0;
const SEARCH_FIELD_ICON_PAD: f32 = 28.0;
const CLOSE: f32 = 30.0;
const FOOTER_H: f32 = 32.0;

pub const SEARCH_SCOPE: u8 = 0;
pub const SEARCH_CLEAR: u8 = 1;
pub const SEARCH_FILTERS_TOGGLE: u8 = 2;
pub const SEARCH_MORE: u8 = 3;
pub const SEARCH_CLEAR_ALL_FILTERS: u8 = 4;
pub const SEARCH_FILTERS_CANCEL: u8 = 5;
pub const SEARCH_FILTERS_APPLY: u8 = 6;
pub const SEARCH_HISTORY_CLEAR: u8 = 7;
pub const SEARCH_DATE_7D: u8 = 8;
pub const SEARCH_DATE_30D: u8 = 9;
pub const SEARCH_DATE_CLEAR: u8 = 10;
pub const SEARCH_IN_THIS: u8 = 11;
pub const SEARCH_DISMISS_POPOVER: u8 = 12;
pub const SEARCH_DATE_AFTER: u8 = 13;
pub const SEARCH_DATE_BEFORE: u8 = 14;
pub const SEARCH_CAL_PREV: u8 = 15;
pub const SEARCH_CAL_NEXT: u8 = 176;
pub const SEARCH_GUIDE: u8 = 177;
/// The date calendar's 7×6 day cells.
pub const SEARCH_CAL_DAY_BASE: u8 = 180;

pub const SEARCH_SORT_BASE: u8 = 16;
pub const SEARCH_SCOPE_OPT_BASE: u8 = 20;
pub const SEARCH_HAS_BASE: u8 = 28;
pub const SEARCH_AUTHOR_BASE: u8 = 44;
pub const SEARCH_PINNED_BASE: u8 = 48;
pub const SEARCH_FROM_BASE: u8 = 52;
pub const SEARCH_CHANNEL_BASE: u8 = 64;
pub const SEARCH_TIP_BASE: u8 = 80;
pub const SEARCH_HISTORY_ROW_BASE: u8 = 96;
pub const SEARCH_HISTORY_DEL_BASE: u8 = 112;
pub const SEARCH_CHIP_REMOVE_BASE: u8 = 128;
pub const SEARCH_SUGGEST_BASE: u8 = 160;

const SEARCH_SORTS: &[(SearchSort, &str)] = &[
    (SearchSort::Relevant, "Relevant"),
    (SearchSort::Newest, "Newest"),
    (SearchSort::Oldest, "Oldest"),
];

const AUTHOR_OPTIONS: &[(&str, &str)] = &[
    ("", "Any"),
    ("user", "Member"),
    ("guest", "Guest"),
    ("bot", "Bot"),
];

const PINNED_OPTIONS: &[(&str, &str)] = &[("", "Any"), ("true", "Pinned"), ("false", "Not pinned")];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopePreset {
    All,
    Space,
    Channel,
    CurrentDm,
    Direct,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChipKind {
    From(String),
    In(String),
    Has(String),
    Mention(String),
    After,
    Before,
    AuthorType,
    Pinned,
}

/// Complete state for the header-anchored hybrid Search dropdown, matching web's `SearchDialog`.
pub struct SearchState {
    pub anchor: Option<Rect>,
    pub channel_name: Option<String>,
    pub direct: Option<SearchSuggestionDirect>,
    pub members: Vec<SearchSuggestionMember>,
    pub channels: Vec<SearchSuggestionChannel>,
    pub directs: Vec<SearchSuggestionDirect>,
    pub scope: SearchScope,
    pub sort: SearchSort,
    pub sort_touched: bool,
    pub filters: SearchFilters,
    pub draft_filters: SearchFilters,
    pub filters_open: bool,
    pub scope_menu_open: bool,
    pub typeahead: Option<SearchSuggestionGroup>,
    pub typeahead_idx: usize,
    pub typeahead_dismissed: bool,
    pub history: Vec<SearchHistoryItem>,
    pub has_more: bool,
    pub searching: bool,
    pub error: Option<String>,

    // Layout geometry populated by `relayout_search`.
    pub header_bottom_y: f32,
    pub controls_bottom_y: f32,
    pub chips_bottom_y: Option<f32>,
    pub filters_rect: Option<Rect>,
    pub footer_rect: Rect,
    pub sort_group_rect: Rect,
    pub scope_menu_rect: Option<Rect>,
    pub scope_options: Vec<(ScopePreset, String, String, Rect)>,
    pub typeahead_rect: Option<Rect>,
    pub typeahead_rects: Vec<Rect>,
    pub active_chips: Vec<(ChipKind, String, Rect)>,
    pub quick_tips: Vec<(String, String, Rect)>,
    pub history_rows: Vec<(usize, Rect, Rect)>,
    pub empty_prompt_y: f32,
    pub filter_from_items: Vec<(String, String)>,
    pub filter_in_items: Vec<(String, String)>,
    pub filters_section_labels: Vec<(String, f32, f32)>,
    /// The Date filter's open calendar: whether it picks After (else
    /// Before), and the month it shows.
    pub date_picking: Option<(bool, i16, i8)>,
}

impl SearchState {
    pub fn new(
        anchor: Option<Rect>,
        channel_name: Option<String>,
        direct: Option<SearchSuggestionDirect>,
        members: Vec<SearchSuggestionMember>,
        channels: Vec<SearchSuggestionChannel>,
        directs: Vec<SearchSuggestionDirect>,
        history: Vec<SearchHistoryItem>,
    ) -> Self {
        let filter_from_items = members
            .iter()
            .take(8)
            .map(|m| (m.username.clone(), format!("@{}", m.username)))
            .collect();
        let mut filter_in_items: Vec<(String, String)> = channels
            .iter()
            .take(6)
            .map(|c| (c.name.clone(), format!("#{}", c.name)))
            .collect();
        if !directs.is_empty() {
            filter_in_items.push(("dms".into(), "All DMs".into()));
        }
        Self {
            anchor,
            channel_name,
            direct,
            members,
            channels,
            directs,
            scope: SearchScope::All,
            sort: SearchSort::Relevant,
            sort_touched: false,
            filters: SearchFilters::default(),
            draft_filters: SearchFilters::default(),
            filters_open: false,
            scope_menu_open: false,
            typeahead: None,
            typeahead_idx: 0,
            typeahead_dismissed: false,
            history,
            has_more: false,
            searching: false,
            error: None,
            header_bottom_y: 0.0,
            controls_bottom_y: 0.0,
            chips_bottom_y: None,
            filters_rect: None,
            footer_rect: (0.0, 0.0, 0.0, 0.0),
            sort_group_rect: (0.0, 0.0, 0.0, 0.0),
            scope_menu_rect: None,
            scope_options: Vec::new(),
            typeahead_rect: None,
            typeahead_rects: Vec::new(),
            active_chips: Vec::new(),
            quick_tips: Vec::new(),
            history_rows: Vec::new(),
            empty_prompt_y: 0.0,
            filter_from_items,
            filter_in_items,
            filters_section_labels: Vec::new(),
            date_picking: None,
        }
    }

    /// The draft After (`after`) or Before date.
    fn draft_date(&self, after: bool) -> &str {
        if after {
            &self.draft_filters.after
        } else {
            &self.draft_filters.before
        }
    }

    /// Opens the calendar for After or Before at its date's month (or this
    /// month), or closes it when it already picks that one.
    fn toggle_date_picker(&mut self, after: bool) {
        if self.date_picking.is_some_and(|(a, _, _)| a == after) {
            self.date_picking = None;
            return;
        }
        let day = self
            .draft_date(after)
            .parse::<Date>()
            .unwrap_or_else(|_| local_today());
        self.date_picking = Some((after, day.year(), day.month()));
    }

    /// The open calendar's cells; any day can be picked, as web's date fields.
    fn date_cells(&self) -> Option<[CalendarCell; 42]> {
        let (_, year, month) = self.date_picking?;
        Some(scheduled::calendar_cells(
            year,
            month,
            local_today(),
            Date::MIN,
            Date::MAX,
        ))
    }

    pub fn is_anchored(&self) -> bool {
        self.anchor.is_some_and(|(_, _, w, _)| w >= 120.0)
    }

    pub fn current_direct_token(&self) -> Option<String> {
        let d = self.direct.as_ref()?;
        Some(match d.username.as_deref() {
            Some(u) if !u.is_empty() => format!("@{u}"),
            _ => d.label.clone(),
        })
    }

    pub fn active_scope_preset(&self, space_id: &str) -> ScopePreset {
        if let Some(ch) = self.channel_name.as_deref()
            && self.filters.in_channels.iter().any(|c| c == ch)
        {
            return ScopePreset::Channel;
        }
        if let Some(dm_tok) = self.current_direct_token()
            && self.filters.in_channels.iter().any(|c| c == &dm_tok)
        {
            return ScopePreset::CurrentDm;
        }
        if self.scope == SearchScope::Space && !space_id.is_empty() {
            return ScopePreset::Space;
        }
        if self.scope == SearchScope::Direct {
            return ScopePreset::Direct;
        }
        ScopePreset::All
    }

    pub fn scope_trigger_label(&self, space_id: &str, space_name: &str) -> String {
        match self.active_scope_preset(space_id) {
            ScopePreset::Channel => self
                .channel_name
                .as_deref()
                .map_or_else(|| "Everywhere".into(), |c| format!("#{c}")),
            ScopePreset::CurrentDm => self
                .direct
                .as_ref()
                .map_or_else(|| "Direct messages".into(), |d| d.label.clone()),
            ScopePreset::Space if !space_name.is_empty() => space_name.to_owned(),
            ScopePreset::Space => "This space".into(),
            ScopePreset::Direct => "Direct messages".into(),
            ScopePreset::All => "Everywhere".into(),
        }
    }

    pub fn select_scope_preset(&mut self, preset: ScopePreset, space_id: &str) {
        let ch = self.channel_name.clone();
        let dm = self.current_direct_token();
        let strip_quick = |list: &mut Vec<String>| {
            list.retain(|c| ch.as_deref() != Some(c.as_str()) && dm.as_deref() != Some(c.as_str()));
        };
        match preset {
            ScopePreset::All => {
                self.scope = SearchScope::All;
                strip_quick(&mut self.filters.in_channels);
            }
            ScopePreset::Space if !space_id.is_empty() => {
                self.scope = SearchScope::Space;
                strip_quick(&mut self.filters.in_channels);
            }
            ScopePreset::Channel => {
                if let Some(name) = ch.clone() {
                    self.scope = if !space_id.is_empty() {
                        SearchScope::Space
                    } else {
                        SearchScope::All
                    };
                    strip_quick(&mut self.filters.in_channels);
                    self.filters.in_channels.push(name);
                }
            }
            ScopePreset::CurrentDm => {
                if let Some(tok) = dm.clone() {
                    self.scope = SearchScope::Direct;
                    strip_quick(&mut self.filters.in_channels);
                    self.filters.in_channels.push(tok);
                }
            }
            ScopePreset::Direct => {
                self.scope = SearchScope::Direct;
                strip_quick(&mut self.filters.in_channels);
            }
            _ => {}
        }
        self.scope_menu_open = false;
    }

    pub fn effective_sort(&self, query: &str) -> SearchSort {
        if self.sort_touched {
            self.sort
        } else if query.trim().is_empty() {
            SearchSort::Newest
        } else {
            SearchSort::Relevant
        }
    }

    pub fn has_criteria(&self, query: &str) -> bool {
        !query.trim().is_empty() || !self.filters.is_empty()
    }

    pub fn showing_typeahead(&self) -> bool {
        !self.typeahead_dismissed
            && !self.filters_open
            && !self.scope_menu_open
            && self.typeahead.as_ref().is_some_and(|g| !g.items.is_empty())
    }

    pub fn refresh_typeahead(&mut self, query: &str, cursor_bytes: usize) {
        if self.typeahead_dismissed || self.filters_open {
            self.typeahead = None;
            return;
        }
        let next = search_suggestions(
            query,
            cursor_bytes,
            &self.members,
            &self.channels,
            &self.directs,
            self.channel_name.as_deref(),
            self.direct.as_ref().map(|d| d.id.as_str()),
        );
        if let Some(ref g) = next {
            self.typeahead_idx = self.typeahead_idx.min(g.items.len().saturating_sub(1));
        } else {
            self.typeahead_idx = 0;
        }
        self.typeahead = next;
    }
}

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
    pub date: String,
    pub badge: Option<String>,
    pub snippet: String,
    pub filename: Option<String>,
    pub thumb: Option<SearchThumbnail>,
    pub files: Vec<(bool, String)>,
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
        let mut h: f32 = 30.0;
        if !meta.snippet.is_empty() {
            h += 24.0;
        }
        if let Some(thumb) = &meta.thumb {
            h += if thumb.emoji { 50.0 } else { 74.0 };
        }
        if !meta.files.is_empty() {
            h += 28.0;
        }
        if meta.filename.is_some() {
            h += 18.0;
        }
        (h + 10.0).max(58.0)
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
    /// Present for hybrid message/media/file search (Ctrl+F).
    pub search_state: Option<SearchState>,
}

impl Browse {
    pub fn shown(&self, query: &str) -> Vec<&Row> {
        if self.search_state.is_some() {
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

fn single_line(
    g: &Gfx,
    text: &str,
    format: &IDWriteTextFormat,
    w: f32,
) -> Result<IDWriteTextLayout> {
    let l = layout(g, text, format, w)?;
    unsafe {
        // Guard against centered formats (e.g. `formats.badge`) whose
        // paragraph alignment would place glyphs at y = 50_000 in `g.layout`.
        l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
        l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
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

/// "After" or "Before" with its chosen date, as the Date filter's buttons.
fn date_pill_label(label: &str, value: &str) -> String {
    if value.is_empty() {
        label.into()
    } else {
        format!("{label} {value}")
    }
}

/// Today on this device's calendar.
fn local_today() -> Date {
    use chrono::Datelike;
    let now = chrono::Local::now().date_naive();
    Date::new(now.year() as i16, now.month() as i8, now.day() as i8).unwrap_or(Date::MIN)
}

pub(crate) fn is_search_body_part(p: Part) -> bool {
    match p {
        Part::Channel(_) | Part::ManageRow(_) => true,
        Part::SearchControl(slot) => {
            slot == SEARCH_MORE
                || slot == SEARCH_HISTORY_CLEAR
                || (SEARCH_TIP_BASE..SEARCH_TIP_BASE + 16).contains(&slot)
                || (SEARCH_HISTORY_ROW_BASE..SEARCH_HISTORY_ROW_BASE + 16).contains(&slot)
                || (SEARCH_HISTORY_DEL_BASE..SEARCH_HISTORY_DEL_BASE + 16).contains(&slot)
        }
        _ => false,
    }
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

    pub fn shortcut_help(&self) -> bool {
        self.switcher() && self.browse.as_ref().is_some_and(|b| b.help)
    }

    pub fn is_search(&self) -> bool {
        self.kind == Kind::Browse
            && self
                .browse
                .as_ref()
                .is_some_and(|b| b.search_state.is_some())
    }

    pub fn is_search_anchored(&self) -> bool {
        self.browse
            .as_ref()
            .and_then(|b| b.search_state.as_ref())
            .is_some_and(SearchState::is_anchored)
    }

    pub fn switcher(&self) -> bool {
        self.kind == Kind::Browse && self.browse.as_ref().is_some_and(|b| b.switcher)
    }

    pub fn switcher_selected(&self) -> usize {
        self.selected
            .min(self.browse_shown().len().saturating_sub(1))
    }

    pub fn browse_target_count(&self) -> usize {
        self.browse_shown().len()
    }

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

    pub fn browse_target(&self, k: usize) -> Option<Row> {
        self.browse_shown().get(k).map(|r| (*r).clone())
    }

    fn browse_shown(&self) -> Vec<&Row> {
        let query = self.draft();
        self.browse
            .as_ref()
            .map_or_else(Vec::new, |b| b.shown(&query))
    }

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

    pub fn browse_manage_name(&self, k: usize) -> String {
        self.browse_shown()
            .get(k)
            .map_or_else(String::new, |r| format!("Manage {}", r.name))
    }

    pub fn search_control_name(&self, slot: u8) -> String {
        let Some(b) = self.browse.as_ref() else {
            return String::new();
        };
        let Some(st) = b.search_state.as_ref() else {
            return String::new();
        };
        match slot {
            SEARCH_SCOPE => format!(
                "Search scope: {}",
                st.scope_trigger_label(&b.space, &b.space_name)
            ),
            SEARCH_CLEAR => "Clear search".into(),
            SEARCH_FILTERS_TOGGLE => "Filters".into(),
            SEARCH_MORE => "Load more results".into(),
            SEARCH_CLEAR_ALL_FILTERS => "Clear filters".into(),
            SEARCH_FILTERS_CANCEL => "Cancel".into(),
            SEARCH_FILTERS_APPLY => "Apply Filters".into(),
            SEARCH_HISTORY_CLEAR => "Clear recent searches".into(),
            SEARCH_DATE_7D => "Last 7 days".into(),
            SEARCH_DATE_30D => "Last 30 days".into(),
            SEARCH_DATE_CLEAR => "Clear dates".into(),
            SEARCH_DATE_AFTER => date_pill_label("After", &st.draft_filters.after),
            SEARCH_DATE_BEFORE => date_pill_label("Before", &st.draft_filters.before),
            SEARCH_CAL_PREV => "Previous month".into(),
            SEARCH_CAL_NEXT => "Next month".into(),
            SEARCH_GUIDE => "CaperQL guide".into(),
            s if (SEARCH_CAL_DAY_BASE..SEARCH_CAL_DAY_BASE + 42).contains(&s) => st
                .date_cells()
                .map(|cells| cells[(s - SEARCH_CAL_DAY_BASE) as usize].date.to_string())
                .unwrap_or_default(),
            SEARCH_IN_THIS => "This conversation".into(),
            s if (SEARCH_SORT_BASE..SEARCH_SORT_BASE + SEARCH_SORTS.len() as u8).contains(&s) => {
                format!(
                    "Sort by {}",
                    SEARCH_SORTS[(s - SEARCH_SORT_BASE) as usize].1
                )
            }
            s if (SEARCH_SCOPE_OPT_BASE..SEARCH_SCOPE_OPT_BASE + st.scope_options.len() as u8)
                .contains(&s) =>
            {
                st.scope_options[(s - SEARCH_SCOPE_OPT_BASE) as usize]
                    .1
                    .clone()
            }
            s if (SEARCH_HAS_BASE..SEARCH_HAS_BASE + SEARCH_HAS_OPTIONS.len() as u8)
                .contains(&s) =>
            {
                format!(
                    "Has {}",
                    SEARCH_HAS_OPTIONS[(s - SEARCH_HAS_BASE) as usize].label
                )
            }
            s if (SEARCH_AUTHOR_BASE..SEARCH_AUTHOR_BASE + AUTHOR_OPTIONS.len() as u8)
                .contains(&s) =>
            {
                format!(
                    "Author type: {}",
                    AUTHOR_OPTIONS[(s - SEARCH_AUTHOR_BASE) as usize].1
                )
            }
            s if (SEARCH_PINNED_BASE..SEARCH_PINNED_BASE + PINNED_OPTIONS.len() as u8)
                .contains(&s) =>
            {
                format!(
                    "Pinned: {}",
                    PINNED_OPTIONS[(s - SEARCH_PINNED_BASE) as usize].1
                )
            }
            s if (SEARCH_TIP_BASE..SEARCH_TIP_BASE + st.quick_tips.len() as u8).contains(&s) => {
                format!(
                    "Insert filter {}",
                    st.quick_tips[(s - SEARCH_TIP_BASE) as usize].1
                )
            }
            s if (SEARCH_SUGGEST_BASE..SEARCH_SUGGEST_BASE + 16).contains(&s) => st
                .typeahead
                .as_ref()
                .and_then(|g| g.items.get((s - SEARCH_SUGGEST_BASE) as usize))
                .map_or_else(String::new, |item| item.label.clone()),
            _ => String::new(),
        }
    }

    pub fn browse_empty(&self) -> &'static str {
        if let Some(st) = self.browse.as_ref().and_then(|b| b.search_state.as_ref()) {
            return if !st.has_criteria(&self.draft()) {
                "Search messages, photos, videos, voice notes, and emoji"
            } else if st.searching {
                "Searching\u{2026}"
            } else {
                "No matches"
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

    pub fn browse_row(&self, k: usize) -> Option<(String, String)> {
        let b = self.browse.as_ref()?;
        let r = self.browse_shown().get(k).map(|r| r.id.clone())?;
        Some((b.space.clone(), r))
    }

    /// Z-ordered hit test for hybrid Search so floating popovers (Scope menu and
    /// Typeahead suggestions) always intercept pointer events above controls and rows.
    pub(crate) fn search_hit(&self, x: f32, y: f32) -> Option<Part> {
        let st = self.browse.as_ref()?.search_state.as_ref()?;
        if st.scope_menu_open {
            if let Some(menu_r) = st.scope_menu_rect
                && contains(menu_r, x, y)
            {
                for (i, (_, _, _, opt_r)) in st.scope_options.iter().enumerate() {
                    if contains(*opt_r, x, y) {
                        return Some(Part::SearchControl(SEARCH_SCOPE_OPT_BASE + i as u8));
                    }
                }
                return None;
            }
            if let Some(trig) = self.part_rect(Part::SearchControl(SEARCH_SCOPE))
                && contains(trig, x, y)
            {
                return Some(Part::SearchControl(SEARCH_SCOPE));
            }
            if contains(self.card, x, y) {
                return Some(Part::SearchControl(SEARCH_DISMISS_POPOVER));
            }
            return None;
        }
        if st.showing_typeahead()
            && let Some(ta_r) = st.typeahead_rect
            && contains(ta_r, x, y)
        {
            for (i, item_r) in st.typeahead_rects.iter().enumerate() {
                if contains(*item_r, x, y) {
                    return Some(Part::SearchControl(SEARCH_SUGGEST_BASE + i as u8));
                }
            }
            return None;
        }
        // Check clear button inside Field before Field itself.
        if let Some(clear_r) = self.part_rect(Part::SearchControl(SEARCH_CLEAR))
            && contains(clear_r, x, y)
        {
            return Some(Part::SearchControl(SEARCH_CLEAR));
        }
        // Check history delete `×` buttons before history row buttons.
        for &(p, r) in &self.parts {
            if let Part::SearchControl(s) = p
                && (SEARCH_HISTORY_DEL_BASE..SEARCH_HISTORY_DEL_BASE + 16).contains(&s)
                && contains(self.body, x, y)
                && contains(r, x, y)
            {
                return Some(p);
            }
        }
        self.parts
            .iter()
            .find(|(p, r)| {
                matches!(
                    p,
                    Part::Field | Part::Close | Part::Channel(_) | Part::SearchControl(_)
                ) && contains(*r, x, y)
                    && (!is_search_body_part(*p) || contains(self.body, x, y))
            })
            .map(|(p, _)| *p)
    }

    pub(crate) fn relayout_browse(&mut self, g: &Gfx, w: f32, h: f32) -> Result<()> {
        if self.is_search() {
            return self.relayout_search(g, w, h);
        }
        let card_w = WIDTH.min(w - 48.0).max(240.0);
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
        y += height(&note) + 10.0;
        self.field
            .relayout_with(g, &g.formats.composer, 15.0, inner - 2.0 * FIELD_PAD_X)?;
        parts.push((Part::Field, (0.0, y, inner, 42.0)));
        y += 52.0;

        let body_top = y;
        let shown = self.browse_shown().len();
        if shown == 0 {
            let l = layout(g, self.browse_empty(), &g.formats.dialog_note, inner)?;
            parts.push((Part::Hint, (0.0, y, inner, height(&l))));
        }
        let owner = self.browse.as_ref().is_some_and(|b| b.owner);
        let row_w = if owner { inner - 44.0 } else { inner };
        for k in 0..shown {
            let ry = y + k as f32 * ROW_H;
            parts.push((Part::Channel(k), (0.0, ry, row_w, ROW_H)));
            if owner {
                parts.push((Part::ManageRow(k), (inner - 40.0, ry + 8.0, 32.0, 32.0)));
            }
        }
        let content = shown as f32 * ROW_H;
        let all = self.browse.as_ref().map_or(0, |b| b.rows.len()).max(1);
        let room = (h - 48.0 - 2.0 * CARD_PAD - body_top).clamp(ROW_H, 6.5 * ROW_H);
        let view = (all as f32 * ROW_H).min(room);
        self.scroll = self.scroll.clamp(0.0, (content - view).max(0.0));
        let card_h = body_top + view + 2.0 * CARD_PAD;
        let (cx, cy) = (
            ((w - card_w) / 2.0).round(),
            ((h - card_h) / 2.0).max(24.0).round(),
        );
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

    /// Layout for the header-anchored Search dropdown matching web's `SearchDialog`.
    fn relayout_search(&mut self, g: &Gfx, w: f32, h: f32) -> Result<()> {
        let query = self.draft();
        let pad_x = 12.0;
        let (anchor, space_id, space_name) = {
            let b = self.browse.as_ref().unwrap();
            (
                b.search_state.as_ref().and_then(|s| s.anchor),
                b.space.clone(),
                b.space_name.clone(),
            )
        };
        let (card_w, cx, cy, max_card_h) =
            if let Some((ax, ay, aw, _)) = anchor.filter(|a| a.2 >= 120.0) {
                let cw = (aw + 24.0)
                    .clamp(SEARCH_MIN_WIDTH, SEARCH_MAX_WIDTH)
                    .min(w - 24.0)
                    .max(280.0);
                let left = (ax - 12.0).clamp(12.0, (w - cw - 12.0).max(12.0)).round();
                let top = (ay - 10.0).max(4.0).round();
                let max_h = (h - top - 16.0).clamp(280.0, 740.0);
                (cw, left, top, max_h)
            } else {
                let cw = SEARCH_MAX_WIDTH.min(w - 24.0).max(280.0);
                let left = ((w - cw) / 2.0).round();
                let top = (h * 0.08).clamp(16.0, 72.0).round();
                let max_h = (h - top - 24.0).clamp(280.0, 740.0);
                (cw, left, top, max_h)
            };
        let inner = card_w - 2.0 * pad_x;
        let mut parts = Vec::new();

        // 1. Header row: [Search input + clear ×] [Filters (count)] [Close ×]
        let mut y = 10.0;
        let active_count = self
            .browse
            .as_ref()
            .and_then(|b| b.search_state.as_ref())
            .map_or(0, |s| s.filters.active_count());
        let filters_label = single_line(g, "Filters", &g.formats.direct_note, 100.0)?;
        let count_extra = if active_count > 0 { 24.0 } else { 0.0 };
        let filters_w = (width_of(&filters_label) + 38.0 + count_extra).ceil();
        let field_w = (inner - filters_w - CLOSE - 16.0).max(160.0);
        let clear_space = if query.is_empty() { 0.0 } else { 28.0 };
        self.field.relayout_with(
            g,
            &g.formats.composer,
            15.0,
            (field_w - SEARCH_FIELD_ICON_PAD - FIELD_PAD_X - clear_space).max(40.0),
        )?;
        parts.push((Part::Field, (pad_x, y, field_w, FIELD_H)));
        if !query.is_empty() {
            parts.push((
                Part::SearchControl(SEARCH_CLEAR),
                (
                    pad_x + field_w - 30.0,
                    y + (FIELD_H - 26.0) / 2.0,
                    26.0,
                    26.0,
                ),
            ));
        }
        parts.push((
            Part::SearchControl(SEARCH_FILTERS_TOGGLE),
            (pad_x + field_w + 8.0, y, filters_w, FIELD_H),
        ));
        parts.push((
            Part::Close,
            (
                pad_x + inner - CLOSE,
                y + (FIELD_H - CLOSE) / 2.0,
                CLOSE,
                CLOSE,
            ),
        ));
        y += FIELD_H + 10.0;
        let header_bottom_y = y;

        // 2. Controls row: [🌐 Everywhere ⌄] on left, segmented [Relevant | Newest | Oldest] on right.
        y += 8.0;
        let scope_label = self
            .browse
            .as_ref()
            .and_then(|b| b.search_state.as_ref())
            .map_or_else(
                || "Everywhere".into(),
                |s| s.scope_trigger_label(&space_id, &space_name),
            );
        let scope_l = single_line(g, &scope_label, &g.formats.direct_note, inner * 0.45)?;
        let scope_w = (width_of(&scope_l) + 58.0).clamp(116.0, inner * 0.5);
        parts.push((Part::SearchControl(SEARCH_SCOPE), (pad_x, y, scope_w, 30.0)));

        let mut sort_widths = Vec::with_capacity(SEARCH_SORTS.len());
        for &(_, label) in SEARCH_SORTS {
            let sl = single_line(g, label, &g.formats.direct_note, 100.0)?;
            sort_widths.push(width_of(&sl) + 20.0);
        }
        let sort_inner_w: f32 = sort_widths.iter().sum();
        let sort_group_w = sort_inner_w + 6.0;
        let sort_group_x = (pad_x + inner - sort_group_w).max(pad_x + scope_w + 8.0);
        let sort_group_rect = (sort_group_x, y, sort_group_w, 30.0);
        let mut sx = sort_group_x + 3.0;
        for (i, sw) in sort_widths.into_iter().enumerate() {
            parts.push((
                Part::SearchControl(SEARCH_SORT_BASE + i as u8),
                (sx, y + 3.0, sw, 24.0),
            ));
            sx += sw;
        }
        y += 30.0 + 8.0;
        let controls_bottom_y = y;

        // 3. Active filter chips (when filters active and Filters drawer closed).
        let (filters_open, active_chips_data) = {
            let st = self.browse.as_ref().unwrap().search_state.as_ref().unwrap();
            let mut chips = Vec::new();
            if !st.filters_open && !st.filters.is_empty() {
                for u in &st.filters.from {
                    chips.push((ChipKind::From(u.clone()), format!("from:@{u}")));
                }
                for ch in &st.filters.in_channels {
                    chips.push((ChipKind::In(ch.clone()), format_in_filter_token(ch)));
                }
                for h in &st.filters.has {
                    chips.push((ChipKind::Has(h.clone()), format!("has:{h}")));
                }
                for m in &st.filters.mentions {
                    chips.push((ChipKind::Mention(m.clone()), format!("mentions:@{m}")));
                }
                if !st.filters.after.is_empty() {
                    chips.push((ChipKind::After, format!("after:{}", st.filters.after)));
                }
                if !st.filters.before.is_empty() {
                    chips.push((ChipKind::Before, format!("before:{}", st.filters.before)));
                }
                if !st.filters.author_type.is_empty() {
                    chips.push((
                        ChipKind::AuthorType,
                        format!("author:{}", st.filters.author_type),
                    ));
                }
                if !st.filters.pinned.is_empty() {
                    chips.push((
                        ChipKind::Pinned,
                        if st.filters.pinned == "true" {
                            "is:pinned".into()
                        } else {
                            "pinned:false".into()
                        },
                    ));
                }
            }
            (st.filters_open, chips)
        };

        let mut active_chips_layout = Vec::new();
        let mut chips_bottom_y = None;
        if !active_chips_data.is_empty() {
            y += 8.0;
            let mut cx_chip = pad_x;
            for (i, (kind, label)) in active_chips_data.into_iter().take(16).enumerate() {
                let cl = single_line(g, &label, &g.formats.time, 200.0)?;
                let cw = width_of(&cl) + 28.0;
                if cx_chip + cw > pad_x + inner && cx_chip > pad_x {
                    cx_chip = pad_x;
                    y += 28.0;
                }
                let r = (cx_chip, y, cw, 22.0);
                parts.push((Part::SearchControl(SEARCH_CHIP_REMOVE_BASE + i as u8), r));
                active_chips_layout.push((kind, label, r));
                cx_chip += cw + 6.0;
            }
            let clear_l = single_line(g, "Clear all", &g.formats.time, 90.0)?;
            let clear_w = width_of(&clear_l) + 14.0;
            if cx_chip + clear_w > pad_x + inner && cx_chip > pad_x {
                cx_chip = pad_x;
                y += 28.0;
            }
            parts.push((
                Part::SearchControl(SEARCH_CLEAR_ALL_FILTERS),
                (cx_chip, y, clear_w, 22.0),
            ));
            y += 30.0;
            chips_bottom_y = Some(y);
        }

        // 4. Collapsible Filters panel (matching web's SearchDialog Filters panel).
        let mut filters_rect = None;
        let mut filters_section_labels = Vec::new();
        if filters_open {
            let panel_top = y;
            y += 12.0;

            let (from_items, in_items, cur_ch, cur_dm, has_dates, date_values, date_picking) = {
                let st = self.browse.as_ref().unwrap().search_state.as_ref().unwrap();
                (
                    st.filter_from_items.clone(),
                    st.filter_in_items.clone(),
                    st.channel_name.clone(),
                    st.direct.as_ref().map(|d| d.label.clone()),
                    !st.draft_filters.after.is_empty() || !st.draft_filters.before.is_empty(),
                    (
                        st.draft_filters.after.clone(),
                        st.draft_filters.before.clone(),
                    ),
                    st.date_picking,
                )
            };

            // From (quick member pills when space members are loaded)
            if !from_items.is_empty() {
                filters_section_labels.push(("From".into(), pad_x, y));
                y += 20.0;
                let mut px = pad_x;
                for (i, (_, label)) in from_items.iter().take(8).enumerate() {
                    let pl = single_line(g, label, &g.formats.time, 140.0)?;
                    let pw = width_of(&pl) + 18.0;
                    if px + pw > pad_x + inner && px > pad_x {
                        px = pad_x;
                        y += 28.0;
                    }
                    parts.push((
                        Part::SearchControl(SEARCH_FROM_BASE + i as u8),
                        (px, y, pw, 24.0),
                    ));
                    px += pw + 6.0;
                }
                y += 32.0;
            }

            // In (current channel/DM toggle + channels/DMs)
            if !in_items.is_empty() || cur_ch.is_some() || cur_dm.is_some() {
                filters_section_labels.push(("In".into(), pad_x, y));
                if let Some(ref ch_name) = cur_ch {
                    let t = format!("This channel (#{ch_name})");
                    let tl = single_line(g, &t, &g.formats.time, 220.0)?;
                    let tw = width_of(&tl) + 18.0;
                    parts.push((
                        Part::SearchControl(SEARCH_IN_THIS),
                        (pad_x + inner - tw, y - 2.0, tw, 22.0),
                    ));
                } else if let Some(ref dm_name) = cur_dm {
                    let t = format!("This DM ({dm_name})");
                    let tl = single_line(g, &t, &g.formats.time, 220.0)?;
                    let tw = width_of(&tl) + 18.0;
                    parts.push((
                        Part::SearchControl(SEARCH_IN_THIS),
                        (pad_x + inner - tw, y - 2.0, tw, 22.0),
                    ));
                }
                y += 22.0;
                if !in_items.is_empty() {
                    let mut px = pad_x;
                    for (i, (_, label)) in in_items.iter().take(8).enumerate() {
                        let pl = single_line(g, label, &g.formats.time, 140.0)?;
                        let pw = width_of(&pl) + 18.0;
                        if px + pw > pad_x + inner && px > pad_x {
                            px = pad_x;
                            y += 28.0;
                        }
                        parts.push((
                            Part::SearchControl(SEARCH_CHANNEL_BASE + i as u8),
                            (px, y, pw, 24.0),
                        ));
                        px += pw + 6.0;
                    }
                    y += 32.0;
                }
            }

            // Has (all 11 options)
            filters_section_labels.push(("Has".into(), pad_x, y));
            y += 20.0;
            let mut px = pad_x;
            for (i, opt) in SEARCH_HAS_OPTIONS.iter().enumerate() {
                let pl = single_line(g, opt.label, &g.formats.time, 140.0)?;
                let pw = width_of(&pl) + 18.0;
                if px + pw > pad_x + inner && px > pad_x {
                    px = pad_x;
                    y += 28.0;
                }
                parts.push((
                    Part::SearchControl(SEARCH_HAS_BASE + i as u8),
                    (px, y, pw, 24.0),
                ));
                px += pw + 6.0;
            }
            y += 32.0;

            // Date: After and Before open a calendar for any day, as web's
            // date fields; the presets follow.
            filters_section_labels.push(("Date".into(), pad_x, y));
            y += 20.0;
            let mut dx = pad_x;
            for (slot, label, value) in [
                (SEARCH_DATE_AFTER, "After", &date_values.0),
                (SEARCH_DATE_BEFORE, "Before", &date_values.1),
            ] {
                let dl = single_line(g, &date_pill_label(label, value), &g.formats.time, 160.0)?;
                let dw = width_of(&dl) + 18.0;
                parts.push((Part::SearchControl(slot), (dx, y, dw, 24.0)));
                dx += dw + 6.0;
            }
            y += 32.0;
            if let Some((_, year, month)) = date_picking {
                filters_section_labels.push((
                    scheduled::month_year_label(year, month),
                    pad_x,
                    y + 4.0,
                ));
                let cell_w = (inner / 7.0).min(36.0).floor();
                let grid_w = cell_w * 7.0;
                parts.push((
                    Part::SearchControl(SEARCH_CAL_PREV),
                    (pad_x + grid_w - 60.0, y, 28.0, 28.0),
                ));
                parts.push((
                    Part::SearchControl(SEARCH_CAL_NEXT),
                    (pad_x + grid_w - 28.0, y, 28.0, 28.0),
                ));
                y += 34.0;
                for (i, day) in WEEKDAY_SHORT.iter().enumerate() {
                    filters_section_labels.push((
                        (*day).into(),
                        pad_x + cell_w * i as f32 + 8.0,
                        y,
                    ));
                }
                y += 22.0;
                for i in 0..42u8 {
                    let (col, row) = (f32::from(i % 7), f32::from(i / 7));
                    parts.push((
                        Part::SearchControl(SEARCH_CAL_DAY_BASE + i),
                        (pad_x + col * cell_w, y + row * 30.0, cell_w, 28.0),
                    ));
                }
                y += 6.0 * 30.0 + 8.0;
            }
            let mut dx = pad_x;
            for (slot, label) in [
                (SEARCH_DATE_7D, "Last 7 days"),
                (SEARCH_DATE_30D, "Last 30 days"),
            ] {
                let dl = single_line(g, label, &g.formats.time, 120.0)?;
                let dw = width_of(&dl) + 18.0;
                parts.push((Part::SearchControl(slot), (dx, y, dw, 24.0)));
                dx += dw + 6.0;
            }
            if has_dates {
                let cl = single_line(g, "Clear dates", &g.formats.time, 120.0)?;
                let cw = width_of(&cl) + 18.0;
                parts.push((Part::SearchControl(SEARCH_DATE_CLEAR), (dx, y, cw, 24.0)));
            }
            y += 32.0;

            // Author Type + Pinned side by side
            let half_x = pad_x + (inner * 0.52).round();
            filters_section_labels.push(("Author Type".into(), pad_x, y));
            filters_section_labels.push(("Pinned".into(), half_x, y));
            y += 20.0;
            let mut ax = pad_x;
            for (i, &(_, label)) in AUTHOR_OPTIONS.iter().enumerate() {
                let al = single_line(g, label, &g.formats.time, 90.0)?;
                let aw = width_of(&al) + 16.0;
                parts.push((
                    Part::SearchControl(SEARCH_AUTHOR_BASE + i as u8),
                    (ax, y, aw, 24.0),
                ));
                ax += aw + 5.0;
            }
            let mut pinx = half_x;
            for (i, &(_, label)) in PINNED_OPTIONS.iter().enumerate() {
                let pl = single_line(g, label, &g.formats.time, 100.0)?;
                let pw = width_of(&pl) + 16.0;
                parts.push((
                    Part::SearchControl(SEARCH_PINNED_BASE + i as u8),
                    (pinx, y, pw, 24.0),
                ));
                pinx += pw + 5.0;
            }
            y += 36.0;

            // Filters drawer footer: Clear Filters | Cancel + Apply Filters
            let clear_l = single_line(g, "Clear Filters", &g.formats.direct_note, 120.0)?;
            let clear_w = width_of(&clear_l) + 18.0;
            parts.push((
                Part::SearchControl(SEARCH_CLEAR_ALL_FILTERS),
                (pad_x, y + 2.0, clear_w, 30.0),
            ));
            let apply_l = single_line(g, "Apply Filters", &g.formats.button, 140.0)?;
            let apply_w = width_of(&apply_l) + 26.0;
            let cancel_l = single_line(g, "Cancel", &g.formats.button, 100.0)?;
            let cancel_w = width_of(&cancel_l) + 24.0;
            parts.push((
                Part::SearchControl(SEARCH_FILTERS_APPLY),
                (pad_x + inner - apply_w, y, apply_w, 32.0),
            ));
            parts.push((
                Part::SearchControl(SEARCH_FILTERS_CANCEL),
                (pad_x + inner - apply_w - 8.0 - cancel_w, y, cancel_w, 32.0),
            ));
            y += 44.0;
            filters_rect = Some((0.0, panel_top, card_w, y - panel_top));
        }

        // 5. Scrollable body: either Empty state (Recent searches + Quick tips) OR Results list.
        let body_top = y;
        let (has_criteria, history_len, has_more, channel_name_opt) = {
            let b = self.browse.as_ref().unwrap();
            let st = b.search_state.as_ref().unwrap();
            (
                st.has_criteria(&query),
                st.history.len().min(8),
                st.has_more,
                st.channel_name.clone(),
            )
        };
        let mut history_rows_layout = Vec::new();
        let mut quick_tips_layout = Vec::new();
        let mut empty_prompt_y = body_top + 24.0;
        let content_h = if !has_criteria {
            let mut cy_body = body_top + 10.0;
            if history_len > 0 {
                let cl = single_line(g, "Clear", &g.formats.direct_note, 60.0)?;
                let cw = width_of(&cl) + 14.0;
                parts.push((
                    Part::SearchControl(SEARCH_HISTORY_CLEAR),
                    (pad_x + inner - cw, cy_body, cw, 24.0),
                ));
                cy_body += 28.0;
                for i in 0..history_len {
                    let row_r = (pad_x, cy_body, inner - 32.0, 32.0);
                    let del_r = (pad_x + inner - 28.0, cy_body + 3.0, 26.0, 26.0);
                    parts.push((
                        Part::SearchControl(SEARCH_HISTORY_ROW_BASE + i as u8),
                        row_r,
                    ));
                    parts.push((
                        Part::SearchControl(SEARCH_HISTORY_DEL_BASE + i as u8),
                        del_r,
                    ));
                    history_rows_layout.push((i, row_r, del_r));
                    cy_body += 34.0;
                }
                cy_body += 14.0;
            }
            empty_prompt_y = cy_body + 10.0;
            let tips_y = empty_prompt_y + 52.0;
            let channel_chip = channel_name_opt
                .as_deref()
                .map(|c| (format!("in:#{c} "), format!("in:#{c}")))
                .unwrap_or_else(|| ("in:".into(), "in:".into()));
            let raw_tips = vec![
                ("from:".to_owned(), "from:".to_owned()),
                channel_chip,
                ("in:dms ".to_owned(), "in:dms".to_owned()),
                ("has:image ".to_owned(), "has:image".to_owned()),
                ("has:emoji ".to_owned(), "has:emoji".to_owned()),
                ("has:voice ".to_owned(), "has:voice".to_owned()),
                ("is:pinned ".to_owned(), "is:pinned".to_owned()),
            ];
            let mut tip_widths = Vec::with_capacity(raw_tips.len());
            for (_, label) in &raw_tips {
                let tl = single_line(g, label, &g.formats.time, 150.0)?;
                tip_widths.push(width_of(&tl) + 20.0);
            }
            let total_tips_w: f32 =
                tip_widths.iter().sum::<f32>() + (raw_tips.len().saturating_sub(1) as f32) * 6.0;
            let mut tx = if total_tips_w <= inner {
                pad_x + (inner - total_tips_w) / 2.0
            } else {
                pad_x
            };
            let mut ty = tips_y;
            for (i, ((token, label), tw)) in raw_tips.into_iter().zip(tip_widths).enumerate() {
                if tx + tw > pad_x + inner && tx > pad_x {
                    tx = pad_x;
                    ty += 30.0;
                }
                let tr = (tx, ty, tw, 26.0);
                parts.push((Part::SearchControl(SEARCH_TIP_BASE + i as u8), tr));
                quick_tips_layout.push((token, label, tr));
                tx += tw + 6.0;
            }
            (ty + 46.0 - body_top).max(160.0)
        } else {
            let shown_heights: Vec<f32> = self.browse_shown().iter().map(|r| r.height()).collect();
            let shown = shown_heights.len();
            let mut cy_body = body_top + 8.0;
            for (k, rh) in shown_heights.iter().copied().enumerate() {
                parts.push((Part::Channel(k), (pad_x, cy_body, inner, rh)));
                cy_body += rh + 4.0;
            }
            if has_more && shown > 0 {
                parts.push((
                    Part::SearchControl(SEARCH_MORE),
                    (pad_x + (inner - 120.0) / 2.0, cy_body + 6.0, 120.0, 32.0),
                ));
                cy_body += 46.0;
            }
            if shown == 0 {
                120.0
            } else {
                (cy_body + 6.0 - body_top).max(100.0)
            }
        };

        let max_body = (max_card_h - body_top - FOOTER_H).max(0.0);
        let min_body: f32 = if filters_open { 0.0 } else { 180.0 };
        let view = content_h.min(max_body).max(min_body.min(max_body));
        self.scroll = self.scroll.clamp(0.0, (content_h - view).max(0.0));
        let card_h = body_top + view + FOOTER_H;
        let footer_rect = (0.0, body_top + view, card_w, FOOTER_H);
        let guide_w = 96.0_f32.min((card_w - 28.0).max(0.0));
        if card_w >= 380.0 {
            parts.push((
                Part::SearchControl(SEARCH_GUIDE),
                (card_w - 14.0 - guide_w, body_top + view, guide_w, FOOTER_H),
            ));
        }

        // 6. Floating Scope dropdown menu & Typeahead menu geometry (in card coordinates).
        let (scope_menu_rect, scope_options, typeahead_rect, typeahead_rects) = {
            let b = self.browse.as_ref().unwrap();
            let st = b.search_state.as_ref().unwrap();

            let mut s_rect = None;
            let mut s_opts = Vec::new();
            if st.scope_menu_open {
                let menu_x = pad_x;
                let menu_y = controls_bottom_y - 2.0;
                let menu_w = 256.0_f32.min(inner);
                let mut items = Vec::new();
                let all_sub = if !b.space_name.is_empty() {
                    format!("{} ranked first", b.space_name)
                } else if let Some(ref d) = st.direct {
                    format!("{} ranked first", d.label)
                } else {
                    "All spaces & DMs".into()
                };
                items.push((ScopePreset::All, "Everywhere".into(), all_sub));
                if !b.space.is_empty() {
                    items.push((
                        ScopePreset::Space,
                        if b.space_name.is_empty() {
                            "This space".into()
                        } else {
                            b.space_name.clone()
                        },
                        "Only this space".into(),
                    ));
                }
                if let Some(ref ch) = st.channel_name {
                    items.push((
                        ScopePreset::Channel,
                        format!("#{ch}"),
                        "Only this channel".into(),
                    ));
                }
                if let Some(ref dm) = st.direct {
                    items.push((
                        ScopePreset::CurrentDm,
                        dm.label.clone(),
                        "Only this DM".into(),
                    ));
                }
                items.push((
                    ScopePreset::Direct,
                    "Direct messages".into(),
                    "All 1:1 and group DMs".into(),
                ));
                let mut oy = menu_y + 4.0;
                for (preset, title, sub) in items {
                    let r = (menu_x + 4.0, oy, menu_w - 8.0, 40.0);
                    s_opts.push((preset, title, sub, r));
                    oy += 42.0;
                }
                s_rect = Some((menu_x, menu_y, menu_w, oy - menu_y + 2.0));
            }

            let mut t_rect = None;
            let mut t_rects = Vec::new();
            if st.showing_typeahead()
                && let Some(ref group) = st.typeahead
            {
                let tx = pad_x;
                let ty = 10.0 + FIELD_H + 6.0;
                let tw = field_w;
                let mut iy = ty + 28.0;
                for _ in group.items.iter().take(8) {
                    t_rects.push((tx + 6.0, iy, tw - 12.0, 30.0));
                    iy += 32.0;
                }
                t_rect = Some((tx, ty, tw, iy - ty + 4.0));
            }
            (s_rect, s_opts, t_rect, t_rects)
        };

        self.card = (cx, cy, card_w, card_h);
        for (p, r) in &mut parts {
            r.0 += cx;
            r.1 += cy;
            if is_search_body_part(*p) {
                r.1 -= self.scroll;
            }
        }
        self.body = (cx, cy + body_top, card_w, view);
        self.parts = parts;

        let scroll = self.scroll;
        if let Some(st) = self.browse.as_mut().and_then(|b| b.search_state.as_mut()) {
            st.header_bottom_y = cy + header_bottom_y;
            st.controls_bottom_y = cy + controls_bottom_y;
            st.chips_bottom_y = chips_bottom_y.map(|v| cy + v);
            st.filters_rect = filters_rect.map(|(fx, fy, fw, fh)| (cx + fx, cy + fy, fw, fh));
            st.footer_rect = (
                cx + footer_rect.0,
                cy + footer_rect.1,
                footer_rect.2,
                footer_rect.3,
            );
            st.sort_group_rect = (
                cx + sort_group_rect.0,
                cy + sort_group_rect.1,
                sort_group_rect.2,
                sort_group_rect.3,
            );
            st.scope_menu_rect = scope_menu_rect.map(|(x, y, w, h)| (cx + x, cy + y, w, h));
            st.scope_options = scope_options
                .into_iter()
                .map(|(p, t, s, (x, y, w, h))| (p, t, s, (cx + x, cy + y, w, h)))
                .collect();
            st.typeahead_rect = typeahead_rect.map(|(x, y, w, h)| (cx + x, cy + y, w, h));
            st.typeahead_rects = typeahead_rects
                .into_iter()
                .map(|(x, y, w, h)| (cx + x, cy + y, w, h))
                .collect();
            st.active_chips = active_chips_layout
                .into_iter()
                .map(|(k, l, (x, y, w, h))| (k, l, (cx + x, cy + y, w, h)))
                .collect();
            st.quick_tips = quick_tips_layout
                .into_iter()
                .map(|(tok, lbl, (x, y, w, h))| (tok, lbl, (cx + x, cy + y - scroll, w, h)))
                .collect();
            st.history_rows = history_rows_layout
                .into_iter()
                .map(|(i, (rx, ry, rw, rh), (dx, dy, dw, dh))| {
                    (
                        i,
                        (cx + rx, cy + ry - scroll, rw, rh),
                        (cx + dx, cy + dy - scroll, dw, dh),
                    )
                })
                .collect();
            st.empty_prompt_y = cy + empty_prompt_y - scroll;
            st.filters_section_labels = filters_section_labels
                .into_iter()
                .map(|(lbl, lx, ly)| (lbl, cx + lx, cy + ly))
                .collect();
        }

        if let Some((fx, fy, _, fh)) = self.part_rect(Part::Field) {
            self.field_origin = (fx + SEARCH_FIELD_ICON_PAD, fy + (fh - LINE) / 2.0);
        }
        Ok(())
    }

    pub(crate) fn draw_browse(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        if self.is_search() {
            return self.draw_search(g, dc);
        }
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
                Part::Close => self.draw_close_button(g, dc, *r),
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
                    let hint = if self.shortcut_help() {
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

    fn draw_close_button(&self, g: &Gfx, dc: &ID2D1DeviceContext, (x, y, w, h): Rect) {
        let lit = self.hover == Some(Part::Close);
        if lit {
            fill_round(dc, rect(x, y, x + w, y + h), RADIUS_ITEM, &g.brushes.hover);
        }
        icons::draw(
            dc,
            Icon::Close,
            rect(x + 7.0, y + 7.0, x + w - 7.0, y + h - 7.0),
            if lit {
                crate::theme::text()
            } else {
                crate::theme::text_muted()
            },
            1.0,
        );
    }

    fn draw_search(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        let Some(b) = self.browse.as_ref() else {
            return Ok(());
        };
        let Some(st) = b.search_state.as_ref() else {
            return Ok(());
        };
        let query = self.draft();
        let (cx, cy, cw, _ch) = self.card;

        // Raised header band + hairline border
        unsafe {
            dc.PushAxisAlignedClip(
                &rect(cx + 1.0, cy + 1.0, cx + cw - 1.0, st.header_bottom_y),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            fill_round(
                dc,
                rect(cx + 1.0, cy + 1.0, cx + cw - 1.0, st.header_bottom_y + 12.0),
                crate::theme::RADIUS_DIALOG,
                &g.brushes.raised,
            );
            dc.PopAxisAlignedClip();
            dc.FillRectangle(
                &rect(
                    cx + 1.0,
                    st.header_bottom_y - 1.0,
                    cx + cw - 1.0,
                    st.header_bottom_y,
                ),
                &g.brushes.border_soft,
            );
            // Controls row bottom hairline
            dc.FillRectangle(
                &rect(
                    cx + 1.0,
                    st.controls_bottom_y - 1.0,
                    cx + cw - 1.0,
                    st.controls_bottom_y,
                ),
                &g.brushes.border_soft,
            );
            if let Some(chy) = st.chips_bottom_y {
                dc.FillRectangle(
                    &rect(cx + 1.0, chy - 1.0, cx + cw - 1.0, chy),
                    &g.brushes.border_soft,
                );
            }
        }

        // Recessed container for segmented sort control
        let (sgx, sgy, sgw, sgh) = st.sort_group_rect;
        let sg_rect = rect(sgx, sgy, sgx + sgw, sgy + sgh);
        fill_round(
            dc,
            sg_rect,
            RADIUS,
            &g.solid(crate::theme::surface_sidebar())?,
        );
        stroke_round(dc, sg_rect, RADIUS, &g.brushes.border_soft);

        // Collapsible Filters panel background + section titles
        if let Some((fx, fy, fw, fh)) = st.filters_rect {
            unsafe {
                dc.FillRectangle(
                    &rect(fx + 1.0, fy, fx + fw - 1.0, fy + fh),
                    &g.solid(crate::theme::surface_sidebar())?,
                );
                dc.FillRectangle(
                    &rect(fx + 1.0, fy + fh - 1.0, fx + fw - 1.0, fy + fh),
                    &g.brushes.border,
                );
            }
            for (lbl, lx, ly) in &st.filters_section_labels {
                let l = single_line(g, lbl, &g.formats.direct_name, 180.0)?;
                crate::text::draw(dc, &l, *lx, *ly, &g.brushes.text);
            }
        }

        // Draw non-body controls (Header, Controls, Active chips, Filters drawer)
        for &(part, r) in &self.parts {
            if is_search_body_part(part) {
                continue;
            }
            let (x, y, w, h) = r;
            match part {
                Part::Close => {
                    let lit = self.hover == Some(Part::Close);
                    if lit {
                        fill_round(dc, rect(x, y, x + w, y + h), RADIUS_ITEM, &g.brushes.hover);
                    }
                    icons::draw(
                        dc,
                        Icon::Close,
                        rect(x + 7.0, y + 7.0, x + w - 7.0, y + h - 7.0),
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
                        g.solid(crate::theme::terracotta_bright())?
                    } else if self.hover == Some(Part::Field) {
                        g.solid(crate::theme::terracotta())?
                    } else {
                        g.brushes.border.clone()
                    };
                    fill_round(dc, body, RADIUS, &g.brushes.composer);
                    stroke_round(dc, body, RADIUS, &stroke);
                    let icy = y + h * 0.5;
                    icons::draw(
                        dc,
                        Icon::Search,
                        rect(x + 9.0, icy - 7.0, x + 23.0, icy + 7.0),
                        crate::theme::text_muted(),
                        1.0,
                    );
                    let right_clip = if query.is_empty() {
                        x + w - 6.0
                    } else {
                        x + w - 32.0
                    };
                    unsafe {
                        dc.PushAxisAlignedClip(
                            &rect(
                                x + SEARCH_FIELD_ICON_PAD - 2.0,
                                y + 2.0,
                                right_clip,
                                y + h - 2.0,
                            ),
                            D2D1_ANTIALIAS_MODE_ALIASED,
                        );
                    }
                    let (ox, oy) = self.text_origin();
                    let hint_str = match st.scope {
                        SearchScope::Space if !b.space_name.is_empty() => format!(
                            "Search {} — try from:(alice OR bob), -has:emoji",
                            b.space_name
                        ),
                        SearchScope::Direct => {
                            "Search direct messages — words, photos, videos, voice notes, files"
                                .into()
                        }
                        _ => "Search everywhere — try from:, in:, has:video, OR, -exclude".into(),
                    };
                    let hint = layout(g, &hint_str, &g.formats.composer, 1e6)?;
                    self.field
                        .draw_text(g, dc, ox, oy, Some((&hint, &g.brushes.muted)));
                    unsafe { dc.PopAxisAlignedClip() };
                }
                Part::SearchControl(slot) => {
                    self.draw_search_control(g, dc, b, st, slot, r, &query)?;
                }
                _ => {}
            }
        }

        // Scrollable Body area
        let (bx, by, bw, bh) = self.body;
        unsafe {
            dc.PushAxisAlignedClip(&rect(bx, by, bx + bw, by + bh), D2D1_ANTIALIAS_MODE_ALIASED);
        }
        let body_res = self.draw_search_body(g, dc, b, st, &query);
        unsafe { dc.PopAxisAlignedClip() };
        body_res?;

        // Footer bar (keyboard hints matching web)
        let (fx, fy, fw, fh) = st.footer_rect;
        unsafe {
            dc.PushAxisAlignedClip(
                &rect(fx + 1.0, fy, fx + fw - 1.0, fy + fh - 1.0),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            fill_round(
                dc,
                rect(fx + 1.0, fy - 12.0, fx + fw - 1.0, fy + fh - 1.0),
                crate::theme::RADIUS_DIALOG,
                &g.solid(crate::theme::surface_sidebar())?,
            );
            dc.PopAxisAlignedClip();
            dc.FillRectangle(
                &rect(fx + 1.0, fy, fx + fw - 1.0, fy + 1.0),
                &g.brushes.border_soft,
            );
        }
        let left_hint = single_line(
            g,
            "\u{2191} \u{2193} navigate  \u{00B7}  Enter select  \u{00B7}  Esc close",
            &g.formats.time,
            fw * 0.55,
        )?;
        crate::text::draw(
            dc,
            &left_hint,
            fx + 14.0,
            fy + (fh - height(&left_hint)) / 2.0,
            &g.brushes.muted,
        );
        let right_hint = single_line(g, "CaperQL guide", &g.formats.time, fw * 0.45)?;
        let rw = width_of(&right_hint);
        if fw > rw + width_of(&left_hint) + 36.0 {
            let guide_hover = self.hover == Some(Part::SearchControl(SEARCH_GUIDE));
            crate::text::draw(
                dc,
                &right_hint,
                fx + fw - 14.0 - rw,
                fy + (fh - height(&right_hint)) / 2.0,
                if guide_hover {
                    &g.brushes.text
                } else {
                    &g.brushes.muted
                },
            );
        }

        // Floating Scope Dropdown Menu (drawn last, on top of everything)
        if st.scope_menu_open
            && let Some((mx, my, mw, mh)) = st.scope_menu_rect
        {
            self.draw_scope_dropdown(g, dc, b, st, (mx, my, mw, mh))?;
        }

        // Floating Typeahead Suggestions Dropdown (drawn last, on top of everything)
        if st.showing_typeahead()
            && let Some(ta_r) = st.typeahead_rect
        {
            self.draw_typeahead_dropdown(g, dc, st, ta_r)?;
        }

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_search_control(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        b: &Browse,
        st: &SearchState,
        slot: u8,
        (x, y, w, h): Rect,
        query: &str,
    ) -> Result<()> {
        let hovered = self.hover == Some(Part::SearchControl(slot));
        let box_r = rect(x, y, x + w, y + h);

        match slot {
            SEARCH_CLEAR => {
                if hovered {
                    fill_round(dc, box_r, RADIUS_ITEM, &g.brushes.hover);
                }
                icons::draw(
                    dc,
                    Icon::Close,
                    rect(x + 6.0, y + 6.0, x + w - 6.0, y + h - 6.0),
                    if hovered {
                        crate::theme::text()
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                );
            }
            SEARCH_FILTERS_TOGGLE => {
                let count = st.filters.active_count();
                let active = st.filters_open || count > 0;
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
                fill_round(dc, box_r, RADIUS, &fill);
                stroke_round(dc, box_r, RADIUS, &border);
                let fg_color = if active {
                    crate::theme::palette().accent_soft_text
                } else {
                    crate::theme::text()
                };
                let fg_brush = g.solid(fg_color)?;
                let icy = y + h * 0.5;
                icons::draw(
                    dc,
                    Icon::SlidersHorizontal,
                    rect(x + 11.0, icy - 7.0, x + 25.0, icy + 7.0),
                    fg_color,
                    1.0,
                );
                let l = single_line(g, "Filters", &g.formats.direct_note, 80.0)?;
                crate::text::draw(dc, &l, x + 31.0, y + (h - height(&l)) / 2.0, &fg_brush);
                if count > 0 {
                    let badge_str = count.to_string();
                    let bl = single_line(g, &badge_str, &g.formats.badge, 32.0)?;
                    let bw = (width_of(&bl) + 10.0).max(18.0);
                    let bh = 18.0;
                    let bx = x + w - 10.0 - bw;
                    let by = y + (h - bh) / 2.0;
                    fill_round(
                        dc,
                        rect(bx, by, bx + bw, by + bh),
                        RADIUS_PILL,
                        &g.solid(crate::theme::terracotta())?,
                    );
                    crate::text::draw(
                        dc,
                        &bl,
                        bx + (bw - width_of(&bl)) / 2.0,
                        by + (bh - height(&bl)) / 2.0,
                        &g.solid(0xFF_FF_FF)?,
                    );
                }
            }
            SEARCH_SCOPE => {
                let preset = st.active_scope_preset(&b.space);
                let narrowed = preset != ScopePreset::All;
                let fill = if narrowed {
                    g.solid(crate::theme::accent_surface())?
                } else if hovered || st.scope_menu_open {
                    g.brushes.hover.clone()
                } else {
                    g.solid(crate::theme::surface_sidebar())?
                };
                let border = if narrowed {
                    g.solid(crate::theme::terracotta())?
                } else {
                    g.brushes.border.clone()
                };
                fill_round(dc, box_r, RADIUS, &fill);
                stroke_round(dc, box_r, RADIUS, &border);
                let fg_color = if narrowed {
                    crate::theme::palette().accent_soft_text
                } else {
                    crate::theme::text()
                };
                let fg_brush = g.solid(fg_color)?;
                let icon = match preset {
                    ScopePreset::Channel => Icon::Hash,
                    ScopePreset::Direct | ScopePreset::CurrentDm => Icon::MessageCircle,
                    _ => Icon::Globe,
                };
                let icy = y + h * 0.5;
                icons::draw(
                    dc,
                    icon,
                    rect(x + 9.0, icy - 6.5, x + 22.0, icy + 6.5),
                    if narrowed {
                        crate::theme::palette().accent_soft_text
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                );
                let label = st.scope_trigger_label(&b.space, &b.space_name);
                let l = single_line(g, &label, &g.formats.direct_note, (w - 56.0).max(24.0))?;
                crate::text::draw(dc, &l, x + 28.0, y + (h - height(&l)) / 2.0, &fg_brush);
                icons::draw(
                    dc,
                    Icon::ChevronDown,
                    rect(x + w - 21.0, icy - 6.0, x + w - 9.0, icy + 6.0),
                    if narrowed {
                        crate::theme::palette().accent_soft_text
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                );
            }
            s if (SEARCH_SORT_BASE..SEARCH_SORT_BASE + SEARCH_SORTS.len() as u8).contains(&s) => {
                let (mode, label) = SEARCH_SORTS[(s - SEARCH_SORT_BASE) as usize];
                let active = st.effective_sort(query) == mode;
                if active {
                    fill_round(dc, box_r, RADIUS_ITEM, &g.brushes.raised);
                } else if hovered {
                    fill_round(dc, box_r, RADIUS_ITEM, &g.brushes.hover);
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
            }
            SEARCH_CLEAR_ALL_FILTERS => {
                if hovered {
                    fill_round(dc, box_r, RADIUS_ITEM, &g.brushes.hover);
                }
                let label = if st.filters_open {
                    "Clear Filters"
                } else {
                    "Clear all"
                };
                let fmt = if st.filters_open {
                    &g.formats.direct_note
                } else {
                    &g.formats.time
                };
                let l = single_line(g, label, fmt, w)?;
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
            }
            SEARCH_FILTERS_CANCEL => {
                fill_round(
                    dc,
                    box_r,
                    RADIUS,
                    if hovered {
                        &g.brushes.hover
                    } else {
                        &g.brushes.raised
                    },
                );
                stroke_round(dc, box_r, RADIUS, &g.brushes.border);
                let l = single_line(g, "Cancel", &g.formats.button, w)?;
                let tw = width_of(&l);
                crate::text::draw(
                    dc,
                    &l,
                    x + (w - tw) / 2.0,
                    y + (h - height(&l)) / 2.0,
                    &g.brushes.text,
                );
            }
            SEARCH_FILTERS_APPLY => {
                let bg = if hovered {
                    g.solid(crate::theme::action_hover())?
                } else {
                    g.brushes.eggshell.clone()
                };
                fill_round(dc, box_r, RADIUS, &bg);
                let l = single_line(g, "Apply Filters", &g.formats.button, w)?;
                let tw = width_of(&l);
                crate::text::draw(
                    dc,
                    &l,
                    x + (w - tw) / 2.0,
                    y + (h - height(&l)) / 2.0,
                    &g.brushes.on_action,
                );
            }
            SEARCH_IN_THIS => {
                let (label, active) = if let Some(ref ch) = st.channel_name {
                    (
                        format!("This channel (#{ch})"),
                        st.draft_filters.in_channels.iter().any(|c| c == ch),
                    )
                } else if let Some(ref dm) = st.direct {
                    let tok = st.current_direct_token().unwrap_or_default();
                    (
                        format!("This DM ({})", dm.label),
                        st.draft_filters.in_channels.iter().any(|c| c == &tok),
                    )
                } else {
                    return Ok(());
                };
                self.draw_filter_pill(g, dc, box_r, &label, active, hovered)?;
            }
            SEARCH_DATE_7D => {
                let d7 = iso_date_days_ago(7);
                let active = st.draft_filters.after == d7 && st.draft_filters.before.is_empty();
                self.draw_filter_pill(g, dc, box_r, "Last 7 days", active, hovered)?;
            }
            SEARCH_DATE_30D => {
                let d30 = iso_date_days_ago(30);
                let active = st.draft_filters.after == d30 && st.draft_filters.before.is_empty();
                self.draw_filter_pill(g, dc, box_r, "Last 30 days", active, hovered)?;
            }
            SEARCH_DATE_CLEAR => {
                self.draw_filter_pill(g, dc, box_r, "Clear dates", false, hovered)?;
            }
            SEARCH_DATE_AFTER | SEARCH_DATE_BEFORE => {
                let after = slot == SEARCH_DATE_AFTER;
                let value = st.draft_date(after);
                let label = date_pill_label(if after { "After" } else { "Before" }, value);
                let open = st.date_picking.is_some_and(|(a, _, _)| a == after);
                self.draw_filter_pill(g, dc, box_r, &label, open || !value.is_empty(), hovered)?;
            }
            SEARCH_CAL_PREV | SEARCH_CAL_NEXT => {
                if hovered {
                    fill_round(dc, box_r, RADIUS_ITEM, &g.brushes.hover);
                }
                stroke_round(dc, box_r, RADIUS_ITEM, &g.brushes.border);
                let icon = if slot == SEARCH_CAL_PREV {
                    Icon::ChevronLeft
                } else {
                    Icon::ChevronRight
                };
                let (icx, icy) = (x + w / 2.0, y + h / 2.0);
                icons::draw(
                    dc,
                    icon,
                    rect(icx - 7.0, icy - 7.0, icx + 7.0, icy + 7.0),
                    crate::theme::text(),
                    1.0,
                );
            }
            s if (SEARCH_CAL_DAY_BASE..SEARCH_CAL_DAY_BASE + 42).contains(&s) => {
                let Some(cells) = st.date_cells() else {
                    return Ok(());
                };
                let cell = cells[(s - SEARCH_CAL_DAY_BASE) as usize];
                let after = st.date_picking.is_some_and(|(a, _, _)| a);
                let selected = st.draft_date(after) == cell.date.to_string();
                let pill = rect(x + 3.0, y + 1.0, x + w - 3.0, y + h - 1.0);
                if selected {
                    fill_round(dc, pill, RADIUS_ITEM, &g.brushes.eggshell);
                } else if hovered {
                    fill_round(dc, pill, RADIUS_ITEM, &g.brushes.hover);
                }
                let fmt = if selected || cell.is_today {
                    &g.formats.direct_unread
                } else {
                    &g.formats.direct_name
                };
                let outside;
                let brush = if selected {
                    &g.brushes.on_action
                } else if cell.is_today {
                    &g.brushes.terracotta_bright
                } else if cell.outside {
                    outside = g.solid(crate::theme::text_muted())?;
                    &outside
                } else {
                    &g.brushes.text
                };
                let l = single_line(g, &cell.date.day().to_string(), fmt, w)?;
                crate::text::draw(
                    dc,
                    &l,
                    x + (w - width_of(&l)) / 2.0,
                    y + (h - height(&l)) / 2.0,
                    brush,
                );
            }
            s if (SEARCH_HAS_BASE..SEARCH_HAS_BASE + SEARCH_HAS_OPTIONS.len() as u8)
                .contains(&s) =>
            {
                let opt = SEARCH_HAS_OPTIONS[(s - SEARCH_HAS_BASE) as usize];
                let active = st.draft_filters.has.iter().any(|t| t == opt.value);
                self.draw_filter_pill(g, dc, box_r, opt.label, active, hovered)?;
            }
            s if (SEARCH_AUTHOR_BASE..SEARCH_AUTHOR_BASE + AUTHOR_OPTIONS.len() as u8)
                .contains(&s) =>
            {
                let (val, label) = AUTHOR_OPTIONS[(s - SEARCH_AUTHOR_BASE) as usize];
                let active = st.draft_filters.author_type == val;
                self.draw_filter_pill(g, dc, box_r, label, active, hovered)?;
            }
            s if (SEARCH_PINNED_BASE..SEARCH_PINNED_BASE + PINNED_OPTIONS.len() as u8)
                .contains(&s) =>
            {
                let (val, label) = PINNED_OPTIONS[(s - SEARCH_PINNED_BASE) as usize];
                let active = st.draft_filters.pinned == val;
                self.draw_filter_pill(g, dc, box_r, label, active, hovered)?;
            }
            s if (SEARCH_FROM_BASE..SEARCH_FROM_BASE + st.filter_from_items.len() as u8)
                .contains(&s) =>
            {
                let (username, label) = &st.filter_from_items[(s - SEARCH_FROM_BASE) as usize];
                let active = st.draft_filters.from.iter().any(|u| u == username);
                self.draw_filter_pill(g, dc, box_r, label, active, hovered)?;
            }
            s if (SEARCH_CHANNEL_BASE..SEARCH_CHANNEL_BASE + st.filter_in_items.len() as u8)
                .contains(&s) =>
            {
                let (val, label) = &st.filter_in_items[(s - SEARCH_CHANNEL_BASE) as usize];
                let active = st.draft_filters.in_channels.iter().any(|c| c == val);
                self.draw_filter_pill(g, dc, box_r, label, active, hovered)?;
            }
            s if (SEARCH_CHIP_REMOVE_BASE
                ..SEARCH_CHIP_REMOVE_BASE + st.active_chips.len() as u8)
                .contains(&s) =>
            {
                let (_, label, _) = &st.active_chips[(s - SEARCH_CHIP_REMOVE_BASE) as usize];
                fill_round(
                    dc,
                    box_r,
                    RADIUS_PILL,
                    &g.solid(crate::theme::accent_surface())?,
                );
                stroke_round(
                    dc,
                    box_r,
                    RADIUS_PILL,
                    &g.solid(crate::theme::terracotta())?,
                );
                let l = single_line(g, label, &g.formats.time, w - 22.0)?;
                crate::text::draw(dc, &l, x + 9.0, y + (h - height(&l)) / 2.0, &g.brushes.own);
                let icy = y + h * 0.5;
                icons::draw(
                    dc,
                    Icon::Close,
                    rect(x + w - 16.0, icy - 5.0, x + w - 6.0, icy + 5.0),
                    if hovered {
                        crate::theme::text()
                    } else {
                        crate::theme::palette().accent_soft_text
                    },
                    1.0,
                );
            }
            _ => {}
        }
        Ok(())
    }

    fn draw_filter_pill(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        box_r: D2D_RECT_F,
        label: &str,
        active: bool,
        hovered: bool,
    ) -> Result<()> {
        let fill = if active {
            g.solid(crate::theme::accent_surface())?
        } else if hovered {
            g.brushes.hover.clone()
        } else {
            g.brushes.raised.clone()
        };
        let border = if active {
            g.solid(crate::theme::terracotta())?
        } else {
            g.brushes.border.clone()
        };
        fill_round(dc, box_r, RADIUS_ITEM, &fill);
        stroke_round(dc, box_r, RADIUS_ITEM, &border);
        let w = box_r.right - box_r.left;
        let h = box_r.bottom - box_r.top;
        let l = single_line(g, label, &g.formats.time, (w - 10.0).max(12.0))?;
        let tw = width_of(&l);
        let brush = if active {
            g.brushes.own.clone()
        } else if hovered {
            g.brushes.text.clone()
        } else {
            g.brushes.muted.clone()
        };
        crate::text::draw(
            dc,
            &l,
            box_r.left + (w - tw) / 2.0,
            box_r.top + (h - height(&l)) / 2.0,
            &brush,
        );
        Ok(())
    }

    fn draw_search_body(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        b: &Browse,
        st: &SearchState,
        query: &str,
    ) -> Result<()> {
        let (bx, by, bw, bh) = self.body;

        if !st.has_criteria(query) {
            // Recent searches section
            if !st.history_rows.is_empty() {
                let head_y = st.history_rows[0].1.1 - 26.0;
                let head = single_line(g, "Recent searches", &g.formats.direct_note, 180.0)?;
                crate::text::draw(dc, &head, bx + 16.0, head_y + 3.0, &g.brushes.muted);

                if let Some((cx, cy, cw, ch)) =
                    self.part_rect(Part::SearchControl(SEARCH_HISTORY_CLEAR))
                {
                    let hov = self.hover == Some(Part::SearchControl(SEARCH_HISTORY_CLEAR));
                    if hov {
                        fill_round(
                            dc,
                            rect(cx, cy, cx + cw, cy + ch),
                            RADIUS_ITEM,
                            &g.brushes.hover,
                        );
                    }
                    let cl = single_line(g, "Clear", &g.formats.direct_note, cw)?;
                    crate::text::draw(
                        dc,
                        &cl,
                        cx + (cw - width_of(&cl)) / 2.0,
                        cy + (ch - height(&cl)) / 2.0,
                        if hov {
                            &g.brushes.text
                        } else {
                            &g.brushes.muted
                        },
                    );
                }

                for &(idx, row_r, del_r) in &st.history_rows {
                    let Some(item) = st.history.get(idx) else {
                        continue;
                    };
                    let row_part = Part::SearchControl(SEARCH_HISTORY_ROW_BASE + idx as u8);
                    let del_part = Part::SearchControl(SEARCH_HISTORY_DEL_BASE + idx as u8);
                    let row_hov = self.hover == Some(row_part) || self.hover == Some(del_part);
                    let full_r = rect(row_r.0, row_r.1, del_r.0 + del_r.2 + 2.0, row_r.1 + row_r.3);
                    if row_hov {
                        fill_round(dc, full_r, RADIUS_ITEM, &g.brushes.raised);
                    }
                    let icy = row_r.1 + row_r.3 * 0.5;
                    icons::draw(
                        dc,
                        Icon::Clock,
                        rect(row_r.0 + 8.0, icy - 7.0, row_r.0 + 22.0, icy + 7.0),
                        crate::theme::text_muted(),
                        1.0,
                    );
                    let tokens = item.filters.describe_tokens();
                    let main_str = if !item.query.is_empty() {
                        item.query.as_str()
                    } else {
                        ""
                    };
                    let display_main = if main_str.is_empty() {
                        tokens.join(" ")
                    } else {
                        main_str.to_owned()
                    };
                    let ml = single_line(g, &display_main, &g.formats.direct_name, row_r.2 - 44.0)?;
                    crate::text::draw(
                        dc,
                        &ml,
                        row_r.0 + 30.0,
                        row_r.1 + (row_r.3 - height(&ml)) / 2.0,
                        &g.brushes.text,
                    );
                    if !main_str.is_empty() && !tokens.is_empty() {
                        let tx = row_r.0 + 38.0 + width_of(&ml);
                        let avail = (row_r.0 + row_r.2 - tx - 6.0).max(0.0);
                        if avail > 24.0 {
                            let tl = single_line(g, &tokens.join(" "), &g.formats.time, avail)?;
                            crate::text::draw(
                                dc,
                                &tl,
                                tx,
                                row_r.1 + (row_r.3 - height(&tl)) / 2.0,
                                &g.brushes.own,
                            );
                        }
                    }
                    let del_hov = self.hover == Some(del_part);
                    if del_hov {
                        fill_round(
                            dc,
                            rect(del_r.0, del_r.1, del_r.0 + del_r.2, del_r.1 + del_r.3),
                            RADIUS_ITEM,
                            &g.brushes.hover,
                        );
                    }
                    icons::draw(
                        dc,
                        Icon::Close,
                        rect(
                            del_r.0 + 6.5,
                            del_r.1 + 6.5,
                            del_r.0 + del_r.2 - 6.5,
                            del_r.1 + del_r.3 - 6.5,
                        ),
                        if del_hov {
                            crate::theme::text()
                        } else {
                            crate::theme::text_muted()
                        },
                        1.0,
                    );
                }
                let div_y = st.empty_prompt_y - 16.0;
                unsafe {
                    dc.FillRectangle(
                        &rect(bx + 14.0, div_y, bx + bw - 14.0, div_y + 1.0),
                        &g.brushes.border_soft,
                    );
                }
            }

            // Centered empty state prompt + filter tips (matching web screenshot)
            let title = single_line(
                g,
                "Search messages, photos, videos, voice notes, and emoji",
                &g.formats.direct_name,
                bw - 32.0,
            )?;
            crate::text::draw(
                dc,
                &title,
                bx + (bw - width_of(&title)) / 2.0,
                st.empty_prompt_y,
                &g.brushes.text,
            );
            let sub = single_line(
                g,
                "Try a phrase, describe a photo or emoji (like \u{201C}red car\u{201D}), or type a filter:",
                &g.formats.dialog_note,
                bw - 32.0,
            )?;
            crate::text::draw(
                dc,
                &sub,
                bx + (bw - width_of(&sub)) / 2.0,
                st.empty_prompt_y + 24.0,
                &g.brushes.muted,
            );

            for (i, (_, label, (tx, ty, tw, th))) in st.quick_tips.iter().enumerate() {
                let hov = self.hover == Some(Part::SearchControl(SEARCH_TIP_BASE + i as u8));
                let tr = rect(*tx, *ty, *tx + *tw, *ty + *th);
                fill_round(
                    dc,
                    tr,
                    RADIUS_ITEM,
                    if hov {
                        &g.brushes.hover
                    } else {
                        &g.brushes.raised
                    },
                );
                let tip_border = if hov {
                    g.solid(crate::theme::terracotta())?
                } else {
                    g.brushes.border.clone()
                };
                stroke_round(dc, tr, RADIUS_ITEM, &tip_border);
                let tl = single_line(g, label, &g.formats.time, *tw - 8.0)?;
                crate::text::draw(
                    dc,
                    &tl,
                    *tx + (*tw - width_of(&tl)) / 2.0,
                    *ty + (*th - height(&tl)) / 2.0,
                    if hov {
                        &g.brushes.text
                    } else {
                        &g.brushes.muted
                    },
                );
            }
            return Ok(());
        }

        if st.searching && b.rows.is_empty() {
            let l = single_line(g, "Searching\u{2026}", &g.formats.dialog_note, bw - 32.0)?;
            crate::text::draw(
                dc,
                &l,
                bx + (bw - width_of(&l)) / 2.0,
                by + 40.0,
                &g.brushes.muted,
            );
            return Ok(());
        }

        if let Some(ref err) = st.error
            && b.rows.is_empty()
        {
            let l = single_line(g, err, &g.formats.dialog_note, bw - 32.0)?;
            crate::text::draw(
                dc,
                &l,
                bx + (bw - width_of(&l)) / 2.0,
                by + 40.0,
                &g.brushes.error,
            );
            return Ok(());
        }

        if b.rows.is_empty() {
            let t = single_line(g, "No matches", &g.formats.direct_name, bw - 32.0)?;
            crate::text::draw(
                dc,
                &t,
                bx + (bw - width_of(&t)) / 2.0,
                by + 34.0,
                &g.brushes.text,
            );
            let narrowed = st.active_scope_preset(&b.space) != ScopePreset::All;
            let hint_text = if narrowed {
                "Try different words, switch the scope menu back to Everywhere, or clear a filter."
            } else {
                "Try different words or clear a filter."
            };
            let s = single_line(g, hint_text, &g.formats.dialog_note, bw - 32.0)?;
            crate::text::draw(
                dc,
                &s,
                bx + (bw - width_of(&s)) / 2.0,
                by + 58.0,
                &g.brushes.muted,
            );
            return Ok(());
        }

        let _ = bh;
        self.draw_rows(g, dc)
    }

    fn draw_scope_dropdown(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        b: &Browse,
        st: &SearchState,
        (mx, my, mw, mh): Rect,
    ) -> Result<()> {
        let menu_r = rect(mx, my, mx + mw, my + mh);
        let shadow = unsafe { dc.CreateSolidColorBrush(&gfx::color(0x00_00_00, 0.28), None)? };
        fill_round(
            dc,
            rect(mx + 2.0, my + 4.0, mx + mw + 2.0, my + mh + 6.0),
            crate::theme::RADIUS_POPOVER,
            &shadow,
        );
        fill_round(dc, menu_r, crate::theme::RADIUS_POPOVER, &g.brushes.raised);
        stroke_round(dc, menu_r, crate::theme::RADIUS_POPOVER, &g.brushes.border);

        let active_preset = st.active_scope_preset(&b.space);
        for (i, (preset, title, sub, opt_r)) in st.scope_options.iter().enumerate() {
            let (ox, oy, ow, oh) = *opt_r;
            let active = *preset == active_preset;
            let hovered = self.hover == Some(Part::SearchControl(SEARCH_SCOPE_OPT_BASE + i as u8));
            if hovered || active {
                fill_round(
                    dc,
                    rect(ox, oy, ox + ow, oy + oh),
                    RADIUS_ITEM,
                    &g.brushes.hover,
                );
            }
            let icon = match preset {
                ScopePreset::All => Icon::Globe,
                ScopePreset::Space => Icon::Search,
                ScopePreset::Channel => Icon::Hash,
                ScopePreset::CurrentDm | ScopePreset::Direct => Icon::MessageCircle,
            };
            let icy = oy + oh * 0.5;
            icons::draw(
                dc,
                icon,
                rect(ox + 9.0, icy - 7.0, ox + 23.0, icy + 7.0),
                crate::theme::text_muted(),
                1.0,
            );
            let tw = (ow - 56.0).max(40.0);
            let tl = single_line(g, title, &g.formats.direct_name, tw)?;
            let sl = single_line(g, sub, &g.formats.time, tw)?;
            let top = oy + (oh - height(&tl) - height(&sl) - 1.0) / 2.0;
            crate::text::draw(dc, &tl, ox + 30.0, top, &g.brushes.text);
            crate::text::draw(
                dc,
                &sl,
                ox + 30.0,
                top + height(&tl) + 1.0,
                &g.brushes.muted,
            );
            if active {
                icons::draw(
                    dc,
                    Icon::Check,
                    rect(ox + ow - 22.0, icy - 7.0, ox + ow - 8.0, icy + 7.0),
                    crate::theme::terracotta_bright(),
                    1.0,
                );
            }
        }
        Ok(())
    }

    fn draw_typeahead_dropdown(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        st: &SearchState,
        (tx, ty, tw, th): Rect,
    ) -> Result<()> {
        let Some(ref group) = st.typeahead else {
            return Ok(());
        };
        let box_r = rect(tx, ty, tx + tw, ty + th);
        let shadow = unsafe { dc.CreateSolidColorBrush(&gfx::color(0x00_00_00, 0.28), None)? };
        fill_round(
            dc,
            rect(tx + 2.0, ty + 4.0, tx + tw + 2.0, ty + th + 6.0),
            crate::theme::RADIUS_POPOVER,
            &shadow,
        );
        fill_round(dc, box_r, crate::theme::RADIUS_POPOVER, &g.brushes.raised);
        stroke_round(dc, box_r, crate::theme::RADIUS_POPOVER, &g.brushes.border);

        let head = single_line(g, group.heading, &g.formats.time, tw - 20.0)?;
        crate::text::draw(dc, &head, tx + 12.0, ty + 7.0, &g.brushes.muted);

        for (i, (item, r)) in group
            .items
            .iter()
            .zip(st.typeahead_rects.iter())
            .enumerate()
        {
            let (ix, iy, iw, ih) = *r;
            let selected = i == st.typeahead_idx
                || self.hover == Some(Part::SearchControl(SEARCH_SUGGEST_BASE + i as u8));
            if selected {
                fill_round(
                    dc,
                    rect(ix, iy, ix + iw, iy + ih),
                    RADIUS_ITEM,
                    &g.brushes.hover,
                );
            }
            let detail_w = if let Some(ref d) = item.detail {
                let dl = single_line(g, d, &g.formats.time, iw * 0.45)?;
                let dw = width_of(&dl);
                crate::text::draw(
                    dc,
                    &dl,
                    ix + iw - 10.0 - dw,
                    iy + (ih - height(&dl)) / 2.0,
                    &g.brushes.muted,
                );
                dw + 16.0
            } else {
                0.0
            };
            let ll = single_line(
                g,
                &item.label,
                &g.formats.direct_name,
                (iw - 20.0 - detail_w).max(40.0),
            )?;
            crate::text::draw(
                dc,
                &ll,
                ix + 10.0,
                iy + (ih - height(&ll)) / 2.0,
                &g.brushes.text,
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
                    RADIUS,
                    if hovered {
                        &g.brushes.hover
                    } else {
                        &g.brushes.raised
                    },
                );
                stroke_round(dc, box_r, RADIUS, &g.brushes.border);
                let label = if self
                    .browse
                    .as_ref()
                    .and_then(|b| b.search_state.as_ref())
                    .is_some_and(|s| s.searching)
                {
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
                    &g.brushes.text,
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
        (x, y, w, h): Rect,
        meta: &SearchMeta,
    ) -> Result<()> {
        let selected = k == self.switcher_selected();
        let hovered = self.hover == Some(part);
        let card = rect(x, y, x + w, y + h);
        if hovered || selected {
            fill_round(dc, card, RADIUS, &g.brushes.hover);
            stroke_round(dc, card, RADIUS, &g.brushes.border);
        }
        let pad_x = 12.0;
        let content_x = x + pad_x;
        let content_w = (w - 2.0 * pad_x).max(40.0);
        let mut cy = y + 9.0;

        // Right-aligned date + subtle hover arrow
        let mut right_edge = content_x + content_w;
        if hovered || selected {
            icons::draw(
                dc,
                Icon::ArrowRight,
                rect(right_edge - 14.0, cy + 2.0, right_edge, cy + 16.0),
                crate::theme::text(),
                1.0,
            );
            right_edge -= 20.0;
        }
        if !meta.date.is_empty() {
            let dl = single_line(g, &meta.date, &g.formats.time, 100.0)?;
            let dw = width_of(&dl);
            crate::text::draw(dc, &dl, right_edge - dw, cy + 1.0, &g.brushes.muted);
            right_edge -= dw + 10.0;
        }

        // Meta line: bold Author + muted " in <location>" + styled green match badge.
        let mut mx = content_x;
        let left_max = (right_edge - content_x).max(40.0);
        let author_l = single_line(g, &meta.author, &g.formats.direct_name, left_max * 0.45)?;
        let author_w = width_of(&author_l);
        let meta_h = height(&author_l).max(18.0);
        crate::text::draw(dc, &author_l, mx, cy, &g.brushes.text);
        mx += author_w + 5.0;

        let badge_layout = if let Some(badge) = meta.badge.as_deref() {
            let bl = single_line(g, badge, &g.formats.badge, 180.0)?;
            let bw = width_of(&bl) + 12.0;
            Some((bl, bw))
        } else {
            None
        };
        let badge_reserve = badge_layout.as_ref().map_or(0.0, |(_, bw)| *bw + 8.0);
        let loc_max = (right_edge - mx - badge_reserve).max(24.0);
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

        if let Some((bl, bw)) = badge_layout {
            let bh = 18.0;
            if mx + bw <= right_edge + 2.0 {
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
                    &g.brushes.own,
                );
            }
        }
        cy += meta_h + 4.0;

        if !meta.snippet.is_empty() {
            let sl = single_line(g, &meta.snippet, &g.formats.message, content_w)?;
            crate::text::draw(dc, &sl, content_x, cy, &g.brushes.text);
            cy += height(&sl) + 6.0;
        }

        if let Some(thumb) = &meta.thumb {
            let (tw, th) = if thumb.emoji {
                (44.0, 44.0)
            } else {
                (84.0, 64.0)
            };
            let tr = rect(content_x, cy, content_x + tw, cy + th);
            fill_round(dc, tr, RADIUS_ITEM, &g.brushes.composer);
            let draw_r = if thumb.emoji {
                rect(tr.left + 3.0, tr.top + 3.0, tr.right - 3.0, tr.bottom - 3.0)
            } else {
                tr
            };
            let draw_radius = if thumb.emoji {
                (RADIUS_ITEM - 2.0).max(2.0)
            } else {
                RADIUS_ITEM
            };
            let _ = crate::avatars::draw_thumbnail(
                dc,
                &thumb.key,
                &thumb.url,
                draw_r,
                draw_radius,
                thumb.emoji,
            );
            let border = if thumb.matched {
                g.solid(crate::theme::terracotta_bright())?
            } else {
                g.brushes.border.clone()
            };
            stroke_round(dc, tr, RADIUS_ITEM, &border);
            cy += th + 4.0;
        }

        if !meta.files.is_empty() {
            let mut fx = content_x;
            for (is_voice, fname) in meta.files.iter().take(3) {
                let fl = single_line(g, fname, &g.formats.time, 200.0)?;
                let fw = width_of(&fl) + 30.0;
                if fx + fw > content_x + content_w {
                    break;
                }
                let fr = rect(fx, cy, fx + fw, cy + 24.0);
                fill_round(
                    dc,
                    fr,
                    RADIUS_ITEM,
                    &g.solid(crate::theme::surface_sidebar())?,
                );
                stroke_round(dc, fr, RADIUS_ITEM, &g.brushes.border);
                icons::draw(
                    dc,
                    if *is_voice { Icon::Mic } else { Icon::FileText },
                    rect(fx + 7.0, cy + 5.5, fx + 20.0, cy + 18.5),
                    crate::theme::text_muted(),
                    1.0,
                );
                crate::text::draw(
                    dc,
                    &fl,
                    fx + 24.0,
                    cy + (24.0 - height(&fl)) / 2.0,
                    &g.brushes.muted,
                );
                fx += fw + 6.0;
            }
            cy += 28.0;
        }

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

    /// Ctrl+F: header-anchored hybrid Search dropdown; again closes it.
    pub fn open_search(&mut self) {
        if self.dialog.as_ref().is_some_and(|d| d.is_search()) {
            self.dirty.header = true;
            return self.dismiss_dialog();
        }
        let anchor = self.search_button_rect();
        let (space, space_name, channel_name, direct, members, channels, directs, history) =
            if let Some(live) = self.live.as_mut() {
                live.clear_search();
                live.load_search_history(SearchScope::All);
                live.search_context_full()
            } else {
                (
                    String::new(),
                    String::new(),
                    None,
                    None,
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                )
            };
        let state = SearchState::new(
            anchor,
            channel_name,
            direct,
            members,
            channels,
            directs,
            history,
        );
        self.dirty.header = true;
        self.open_dialog(Dialog::browse(Browse {
            space,
            space_name,
            rows: Vec::new(),
            owner: false,
            switcher: true,
            help: false,
            search_state: Some(state),
        }));
    }

    /// Executes the current Search state against the worker API.
    pub(crate) fn trigger_search(&mut self, append: bool, record_history: bool) {
        let Some(dialog) = self.dialog.as_mut().filter(|d| d.is_search()) else {
            return;
        };
        let query = dialog.draft();
        let trimmed = query.trim().to_owned();
        let Some(b) = dialog.browse.as_mut() else {
            return;
        };
        let Some(st) = b.search_state.as_mut() else {
            return;
        };
        let scope = st.scope;
        let sort = st.sort;
        let sort_touched = st.sort_touched;
        let effective_sort = st.effective_sort(&trimmed);
        let filters = st.filters.clone();

        if !st.has_criteria(&trimmed) {
            b.rows.clear();
            st.searching = false;
            st.has_more = false;
            st.error = None;
            if let Some(live) = &mut self.live {
                live.clear_search();
            }
            return;
        }
        st.searching = true;
        st.error = None;
        if let Some(live) = &mut self.live {
            live.run_search(&trimmed, scope, sort, sort_touched, &filters, append);
            if record_history && (trimmed.chars().count() >= 2 || !filters.is_empty()) {
                live.record_search_history(scope, &trimmed, &filters, effective_sort);
            }
        }
    }

    /// Activates any interactive control inside the hybrid Search dropdown.
    pub fn search_control(&mut self, slot: u8) {
        let Some(dialog) = self.dialog.as_mut().filter(|d| d.is_search()) else {
            return;
        };
        let cur_draft = dialog.draft();
        let mut run_query = false;
        let mut append = false;
        let mut record_history = false;
        let mut load_history_scope: Option<SearchScope> = None;
        let mut delete_history_id: Option<String> = None;
        let mut clear_history_scope: Option<SearchScope> = None;
        let mut set_query_text: Option<(String, bool)> = None;

        if let Some(b) = dialog.browse.as_mut() {
            let space_id = b.space.clone();
            if let Some(st) = b.search_state.as_mut() {
                match slot {
                    SEARCH_DISMISS_POPOVER => {
                        st.scope_menu_open = false;
                    }
                    SEARCH_SCOPE => {
                        st.scope_menu_open = !st.scope_menu_open;
                    }
                    SEARCH_CLEAR => {
                        set_query_text = Some((String::new(), true));
                        st.typeahead_dismissed = false;
                        st.typeahead = None;
                        run_query = true;
                    }
                    SEARCH_FILTERS_TOGGLE => {
                        if !st.filters_open {
                            st.draft_filters = st.filters.clone();
                        }
                        st.filters_open = !st.filters_open;
                        st.date_picking = None;
                        st.scope_menu_open = false;
                        st.typeahead = None;
                    }
                    SEARCH_FILTERS_CANCEL => {
                        st.filters_open = false;
                    }
                    SEARCH_FILTERS_APPLY => {
                        st.filters = st.draft_filters.clone();
                        st.filters_open = false;
                        run_query = true;
                        record_history = true;
                    }
                    SEARCH_CLEAR_ALL_FILTERS => {
                        st.draft_filters.clear();
                        st.filters.clear();
                        run_query = true;
                    }
                    SEARCH_MORE => {
                        run_query = true;
                        append = true;
                    }
                    SEARCH_GUIDE => {
                        crate::open_link("https://caper.chat/docs/search");
                    }
                    SEARCH_IN_THIS => {
                        if let Some(ch) = st.channel_name.clone() {
                            if let Some(pos) =
                                st.draft_filters.in_channels.iter().position(|c| c == &ch)
                            {
                                st.draft_filters.in_channels.remove(pos);
                            } else {
                                st.draft_filters.in_channels.push(ch);
                            }
                        } else if let Some(tok) = st.current_direct_token() {
                            if let Some(pos) =
                                st.draft_filters.in_channels.iter().position(|c| c == &tok)
                            {
                                st.draft_filters.in_channels.remove(pos);
                            } else {
                                st.draft_filters.in_channels.push(tok);
                            }
                        }
                    }
                    SEARCH_DATE_7D => {
                        st.draft_filters.after = iso_date_days_ago(7);
                        st.draft_filters.before.clear();
                        st.date_picking = None;
                    }
                    SEARCH_DATE_30D => {
                        st.draft_filters.after = iso_date_days_ago(30);
                        st.draft_filters.before.clear();
                        st.date_picking = None;
                    }
                    SEARCH_DATE_CLEAR => {
                        st.draft_filters.after.clear();
                        st.draft_filters.before.clear();
                        st.date_picking = None;
                    }
                    SEARCH_DATE_AFTER => st.toggle_date_picker(true),
                    SEARCH_DATE_BEFORE => st.toggle_date_picker(false),
                    SEARCH_CAL_PREV | SEARCH_CAL_NEXT => {
                        if let Some((_, year, month)) = st.date_picking.as_mut() {
                            let delta = if slot == SEARCH_CAL_PREV { -1 } else { 1 };
                            (*year, *month) = scheduled::shift_month(*year, *month, delta);
                        }
                    }
                    s if (SEARCH_CAL_DAY_BASE..SEARCH_CAL_DAY_BASE + 42).contains(&s) => {
                        if let (Some(cells), Some((after, _, _))) =
                            (st.date_cells(), st.date_picking)
                        {
                            let day = cells[(s - SEARCH_CAL_DAY_BASE) as usize].date.to_string();
                            if after {
                                st.draft_filters.after = day;
                            } else {
                                st.draft_filters.before = day;
                            }
                            st.date_picking = None;
                        }
                    }
                    SEARCH_HISTORY_CLEAR => {
                        st.history.clear();
                        clear_history_scope = Some(st.scope);
                    }
                    s if (SEARCH_SORT_BASE..SEARCH_SORT_BASE + SEARCH_SORTS.len() as u8)
                        .contains(&s) =>
                    {
                        st.sort = SEARCH_SORTS[(s - SEARCH_SORT_BASE) as usize].0;
                        st.sort_touched = true;
                        st.scope_menu_open = false;
                        run_query = true;
                    }
                    s if (SEARCH_SCOPE_OPT_BASE
                        ..SEARCH_SCOPE_OPT_BASE + st.scope_options.len() as u8)
                        .contains(&s) =>
                    {
                        let preset = st.scope_options[(s - SEARCH_SCOPE_OPT_BASE) as usize].0;
                        st.select_scope_preset(preset, &space_id);
                        load_history_scope = Some(st.scope);
                        run_query = true;
                    }
                    s if (SEARCH_HAS_BASE..SEARCH_HAS_BASE + SEARCH_HAS_OPTIONS.len() as u8)
                        .contains(&s) =>
                    {
                        let tag = SEARCH_HAS_OPTIONS[(s - SEARCH_HAS_BASE) as usize].value;
                        st.draft_filters.toggle_has(tag);
                    }
                    s if (SEARCH_AUTHOR_BASE..SEARCH_AUTHOR_BASE + AUTHOR_OPTIONS.len() as u8)
                        .contains(&s) =>
                    {
                        st.draft_filters.author_type = AUTHOR_OPTIONS
                            [(s - SEARCH_AUTHOR_BASE) as usize]
                            .0
                            .to_owned();
                    }
                    s if (SEARCH_PINNED_BASE..SEARCH_PINNED_BASE + PINNED_OPTIONS.len() as u8)
                        .contains(&s) =>
                    {
                        st.draft_filters.pinned = PINNED_OPTIONS[(s - SEARCH_PINNED_BASE) as usize]
                            .0
                            .to_owned();
                    }
                    s if (SEARCH_FROM_BASE
                        ..SEARCH_FROM_BASE + st.filter_from_items.len() as u8)
                        .contains(&s) =>
                    {
                        let u = st.filter_from_items[(s - SEARCH_FROM_BASE) as usize]
                            .0
                            .clone();
                        if let Some(pos) = st.draft_filters.from.iter().position(|x| x == &u) {
                            st.draft_filters.from.remove(pos);
                        } else {
                            st.draft_filters.from.push(u);
                        }
                    }
                    s if (SEARCH_CHANNEL_BASE
                        ..SEARCH_CHANNEL_BASE + st.filter_in_items.len() as u8)
                        .contains(&s) =>
                    {
                        let val = st.filter_in_items[(s - SEARCH_CHANNEL_BASE) as usize]
                            .0
                            .clone();
                        if let Some(pos) =
                            st.draft_filters.in_channels.iter().position(|x| x == &val)
                        {
                            st.draft_filters.in_channels.remove(pos);
                        } else {
                            st.draft_filters.in_channels.push(val);
                        }
                    }
                    s if (SEARCH_CHIP_REMOVE_BASE
                        ..SEARCH_CHIP_REMOVE_BASE + st.active_chips.len() as u8)
                        .contains(&s) =>
                    {
                        let kind = st.active_chips[(s - SEARCH_CHIP_REMOVE_BASE) as usize]
                            .0
                            .clone();
                        match kind {
                            ChipKind::From(u) => st.filters.from.retain(|x| x != &u),
                            ChipKind::In(c) => st.filters.in_channels.retain(|x| x != &c),
                            ChipKind::Has(h) => st.filters.has.retain(|x| x != &h),
                            ChipKind::Mention(m) => st.filters.mentions.retain(|x| x != &m),
                            ChipKind::After => st.filters.after.clear(),
                            ChipKind::Before => st.filters.before.clear(),
                            ChipKind::AuthorType => st.filters.author_type.clear(),
                            ChipKind::Pinned => st.filters.pinned.clear(),
                        }
                        st.draft_filters = st.filters.clone();
                        run_query = true;
                    }
                    s if (SEARCH_TIP_BASE..SEARCH_TIP_BASE + st.quick_tips.len() as u8)
                        .contains(&s) =>
                    {
                        let token = st.quick_tips[(s - SEARCH_TIP_BASE) as usize].0.clone();
                        let sep = if !cur_draft.is_empty() && !cur_draft.ends_with(' ') {
                            " "
                        } else {
                            ""
                        };
                        let next = format!("{cur_draft}{sep}{token}");
                        st.typeahead_dismissed = false;
                        // Incomplete prefixes like `from:` / `in:` open typeahead without
                        // immediately replacing the empty state with "No matches".
                        let incomplete_prefix = token.ends_with(':');
                        set_query_text = Some((next, true));
                        run_query = !incomplete_prefix;
                    }
                    s if (SEARCH_HISTORY_ROW_BASE
                        ..SEARCH_HISTORY_ROW_BASE + st.history.len() as u8)
                        .contains(&s) =>
                    {
                        let item = st.history[(s - SEARCH_HISTORY_ROW_BASE) as usize].clone();
                        let next_scope = if item.scope == "space" && space_id.is_empty() {
                            SearchScope::All
                        } else {
                            SearchScope::from_wire(&item.scope)
                        };
                        st.scope = next_scope;
                        st.filters = item.filters.clone();
                        st.draft_filters = item.filters;
                        if let Some(so) = SearchSort::from_wire(&item.sort) {
                            st.sort = so;
                            st.sort_touched = true;
                        }
                        st.filters_open = false;
                        st.typeahead_dismissed = true;
                        st.typeahead = None;
                        set_query_text = Some((item.query, false));
                        run_query = true;
                    }
                    s if (SEARCH_HISTORY_DEL_BASE
                        ..SEARCH_HISTORY_DEL_BASE + st.history.len() as u8)
                        .contains(&s) =>
                    {
                        let idx = (s - SEARCH_HISTORY_DEL_BASE) as usize;
                        let removed = st.history.remove(idx);
                        delete_history_id = Some(removed.id);
                    }
                    s if (SEARCH_SUGGEST_BASE..SEARCH_SUGGEST_BASE + 16).contains(&s) => {
                        let idx = (s - SEARCH_SUGGEST_BASE) as usize;
                        if let Some(group) = st.typeahead.clone()
                            && let Some(item) = group.items.get(idx)
                        {
                            let (next, _) = apply_suggestion(&cur_draft, &group, item);
                            st.typeahead_dismissed = false;
                            st.typeahead_idx = 0;
                            set_query_text = Some((next, true));
                            run_query = true;
                        }
                    }
                    _ => return,
                }
            }
        }

        if let Some((next_text, refresh_ta)) = set_query_text {
            dialog.field.set_text(gfx::wide(&next_text));
            dialog.field.end();
            dialog.resolved = next_text.clone();
            if refresh_ta
                && let Some(st) = dialog.browse.as_mut().and_then(|b| b.search_state.as_mut())
            {
                st.refresh_typeahead(&next_text, next_text.len());
            }
        }
        dialog.field.focused = true;
        if let Some(live) = &mut self.live {
            if let Some(sc) = load_history_scope {
                live.load_search_history(sc);
            }
            if let Some(id) = delete_history_id {
                live.delete_search_history(&id);
            }
            if let Some(sc) = clear_history_scope {
                live.clear_search_history(sc);
            }
        }
        if run_query {
            self.trigger_search(append, record_history);
        }
        let (g, w, h) = (&self.g, self.w, self.h);
        if let Some(dialog) = self.dialog.as_mut()
            && let Err(e) = dialog.relayout(g, w, h)
        {
            eprintln!("search dialog layout failed: {e:?}");
        }
        self.dirty.overlay = true;
        self.events |= crate::EV_SCREEN;
        self.need = true;
    }

    pub fn search_changed(&mut self) {
        let hide_current_space = self
            .dialog
            .as_ref()
            .filter(|d| d.is_search())
            .and_then(|d| d.browse.as_ref())
            .and_then(|b| b.search_state.as_ref())
            .is_some_and(|st| st.scope == SearchScope::Space);
        let Some((rows, has_more, error)) = self.live.as_ref().map(|l| {
            (
                l.search_rows(hide_current_space),
                l.search_has_more(),
                l.search_error(),
            )
        }) else {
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
            if let Some(st) = browse.search_state.as_mut() {
                st.searching = false;
                st.has_more = has_more;
                st.error = error;
            }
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

    pub fn search_history_changed(&mut self) {
        let Some(history) = self.live.as_ref().map(|l| l.search_history()) else {
            return;
        };
        let (g, w, h) = (&self.g, self.w, self.h);
        let Some(dialog) = self.dialog.as_mut().filter(|d| d.is_search()) else {
            return;
        };
        if let Some(st) = dialog.browse.as_mut().and_then(|b| b.search_state.as_mut()) {
            st.history = history;
        }
        if let Err(e) = dialog.relayout(g, w, h) {
            eprintln!("search dialog layout failed: {e:?}");
        }
        self.dirty.overlay = true;
        self.need = true;
    }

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
            search_state: None,
        }));
    }

    pub fn open_browse(&mut self) {
        let Some(browse) = self.live.as_ref().and_then(|l| l.browse()) else {
            return;
        };
        self.open_dialog(Dialog::browse(browse));
    }

    pub fn browse_manage(&mut self, k: usize) {
        let Some((_, channel)) = self.dialog.as_ref().and_then(|d| d.browse_row(k)) else {
            return;
        };
        self.close_dialog();
        self.open_channel_settings(&channel);
    }

    pub fn browse_open(&mut self, k: usize) {
        if self.dialog.as_ref().is_some_and(|d| d.switcher()) {
            let is_search = self.dialog.as_ref().is_some_and(|d| d.is_search());
            if is_search {
                // Record search in history when opening a result hit.
                if let Some(dialog) = self.dialog.as_ref()
                    && let Some(st) = dialog.browse.as_ref().and_then(|b| b.search_state.as_ref())
                {
                    let q = dialog.draft();
                    let trimmed = q.trim();
                    if trimmed.chars().count() >= 2 || !st.filters.is_empty() {
                        let scope = st.scope;
                        let filters = st.filters.clone();
                        let sort = st.effective_sort(trimmed);
                        if let Some(live) = &mut self.live {
                            live.record_search_history(scope, trimmed, &filters, sort);
                        }
                    }
                }
                self.dirty.header = true;
            }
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
            search_state: None,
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
        assert_eq!(names("c#"), ["c#-tips"]);
        assert!(names("#c-").is_empty());
    }
}
