//! Header-anchored hybrid Search popover (Ctrl+F): full parity with web's
//! `SearchDialog`, including scope dropdown menu, collapsible Filters panel,
//! active filter chips, inline typeahead suggestions, recent searches, and
//! rich media result cards.

use super::App;
use crate::ui::label;
use caper_client::model::AttachmentKind;
use caper_client::search::{
    SEARCH_HAS_OPTIONS, SearchFilters, SearchHistoryItem, SearchHistoryPage, SearchHit, SearchPage,
    SearchQuery, SearchScope, SearchSort, SearchSuggestionChannel, SearchSuggestionDirect,
    SearchSuggestionGroup, SearchSuggestionMember, apply_suggestion, format_hit_date,
    format_in_filter_token, iso_date_days_ago, search_suggestions,
};
use caper_client::worker::Command;
use gtk::{gdk, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScopePreset {
    All,
    Space,
    Channel,
    CurrentDm,
    Direct,
}

const AUTHOR_OPTIONS: &[(&str, &str)] = &[
    ("", "Any"),
    ("user", "Member"),
    ("guest", "Guest"),
    ("bot", "Bot"),
];

const PINNED_OPTIONS: &[(&str, &str)] = &[("", "Any"), ("true", "Pinned"), ("false", "Not pinned")];

pub(super) struct SearchView {
    popover: gtk::Popover,
    scope: Rc<Cell<SearchScope>>,
    request_id: Cell<u64>,
    hits: RefCell<Vec<SearchHit>>,
    history: RefCell<Vec<SearchHistoryItem>>,
    history_section: gtk::Box,
    history_list: gtk::Box,
    empty_box: gtk::Box,
    results_box: gtk::Box,
    list: gtk::ListBox,
    status: gtk::Label,
    did_you_mean_bar: gtk::Box,
    did_you_mean_btn: gtk::Button,
    did_you_mean_query: Rc<RefCell<Option<String>>>,
    load_more: gtk::Button,
    next_offset: Cell<Option<usize>>,
    render_history: Rc<dyn Fn()>,
}

impl App {
    pub(super) fn close_search(&self) {
        if let Some(view) = self.search.borrow_mut().take() {
            view.popover.popdown();
            view.popover.unparent();
        }
    }

    pub(super) fn open_search(self: &Rc<Self>) {
        if self.search.borrow().is_some() {
            return self.close_search();
        }

        let (
            current_space,
            current_channel,
            current_direct,
            members,
            channels,
            directs,
            epoch_token,
        ) = {
            let state = self.state.borrow();
            let space = if state.direct.is_some() {
                None
            } else {
                state
                    .detail
                    .as_ref()
                    .map(|d| (d.space.id.clone(), d.space.name.clone()))
            };
            let channel = if state.direct.is_some() {
                None
            } else {
                state.channel.as_deref().and_then(|cid| {
                    state
                        .detail
                        .as_ref()?
                        .channels
                        .iter()
                        .find(|c| c.id == cid)
                        .map(|c| (c.id.clone(), c.name.clone()))
                })
            };
            let to_direct = |d: &caper_client::model::DirectConversation| {
                if let Some(g) = &d.group {
                    Some(SearchSuggestionDirect {
                        id: d.id.clone(),
                        label: g.title.clone(),
                        username: None,
                        is_group: true,
                    })
                } else {
                    d.peer.as_ref().map(|p| SearchSuggestionDirect {
                        id: d.id.clone(),
                        label: p.display_name.clone(),
                        username: Some(p.username.clone()),
                        is_group: false,
                    })
                }
            };
            let cur_dm = state
                .direct
                .as_deref()
                .and_then(|did| state.directs.iter().find(|d| d.id == did))
                .and_then(to_direct);
            let members: Vec<SearchSuggestionMember> = state
                .detail
                .as_ref()
                .map(|d| {
                    d.members
                        .iter()
                        .map(|m| SearchSuggestionMember {
                            username: m.username.clone(),
                            display_name: m.display_name.clone(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let channels: Vec<SearchSuggestionChannel> = state
                .detail
                .as_ref()
                .map(|d| {
                    d.channels
                        .iter()
                        .map(|c| SearchSuggestionChannel {
                            name: c.name.clone(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let directs: Vec<SearchSuggestionDirect> =
                state.directs.iter().filter_map(to_direct).collect();
            let auth = state.token.clone().map(|t| (state.epoch, t));
            (space, channel, cur_dm, members, channels, directs, auth)
        };

        let current_channel_id = current_direct
            .as_ref()
            .map(|d| d.id.clone())
            .or_else(|| current_channel.as_ref().map(|(id, _)| id.clone()));
        let current_dm_token: Option<String> = current_direct.as_ref().map(|d| {
            d.username
                .as_deref()
                .filter(|u| !u.is_empty())
                .map_or_else(|| d.label.clone(), |u| format!("@{u}"))
        });

        let scope = Rc::new(Cell::new(SearchScope::All));
        let sort = Rc::new(Cell::new(SearchSort::Relevant));
        let sort_touched = Rc::new(Cell::new(false));
        let syncing_sort = Rc::new(Cell::new(false));
        let syncing_drawer = Rc::new(Cell::new(false));
        let filters: Rc<RefCell<SearchFilters>> = Rc::new(RefCell::new(SearchFilters::default()));
        let draft_filters: Rc<RefCell<SearchFilters>> =
            Rc::new(RefCell::new(SearchFilters::default()));
        let typeahead_group: Rc<RefCell<Option<SearchSuggestionGroup>>> =
            Rc::new(RefCell::new(None));
        let typeahead_dismissed = Rc::new(Cell::new(false));
        let debounce_source: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));

        // Anchor directly below the header search bar!
        let popover = gtk::Popover::new();
        popover.set_has_arrow(false);
        popover.set_autohide(true);
        popover.set_position(gtk::PositionType::Bottom);
        popover.add_css_class("search-popover");
        popover.set_parent(&self.ui.search_button);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.set_size_request(680, -1);
        root.add_css_class("search-shell");

        // 1. Header row: [Search entry] [Filters (count)] [Close ×]
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        header.add_css_class("search-header");
        let entry = gtk::SearchEntry::new();
        entry.set_placeholder_text(Some(
            "Search everywhere — try from:, in:, has:video, OR, -exclude",
        ));
        entry.set_hexpand(true);
        entry.add_css_class("search-input");
        header.append(&entry);

        let filters_btn = gtk::ToggleButton::new();
        filters_btn.add_css_class("search-filter-toggle");
        let filters_btn_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        filters_btn_box.append(&gtk::Image::from_icon_name("preferences-other-symbolic"));
        filters_btn_box.append(&label("Filters", &[]));
        let filters_count_lbl = label("", &["search-filter-count"]);
        filters_count_lbl.set_visible(false);
        filters_btn_box.append(&filters_count_lbl);
        filters_btn.set_child(Some(&filters_btn_box));
        header.append(&filters_btn);

        let close_btn = gtk::Button::from_icon_name("window-close-symbolic");
        close_btn.add_css_class("flat");
        close_btn.add_css_class("search-close-btn");
        close_btn.set_tooltip_text(Some("Close search (Esc)"));
        header.append(&close_btn);
        root.append(&header);

        // 1b. "Did you mean?" typo hint bar
        let did_you_mean_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        did_you_mean_bar.add_css_class("search-active-chips");
        did_you_mean_bar.set_visible(false);
        did_you_mean_bar.append(&label("Did you mean", &["dim"]));
        let did_you_mean_btn = gtk::Button::with_label("");
        did_you_mean_btn.add_css_class("search-has-pill");
        did_you_mean_bar.append(&did_you_mean_btn);
        did_you_mean_bar.append(&label("?", &["dim"]));
        let did_you_mean_query: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        {
            let entry_c = entry.clone();
            let bar_c = did_you_mean_bar.clone();
            let q_c = did_you_mean_query.clone();
            did_you_mean_btn.connect_clicked(move |_| {
                if let Some(fixed) = q_c.borrow_mut().take() {
                    bar_c.set_visible(false);
                    entry_c.set_text(&fixed);
                    entry_c.set_position(-1);
                    entry_c.grab_focus();
                }
            });
        }
        root.append(&did_you_mean_bar);

        // Inline Typeahead Suggestions Revealer (animated slide-down)
        let typeahead_revealer = gtk::Revealer::new();
        typeahead_revealer.set_transition_type(gtk::RevealerTransitionType::SlideDown);
        typeahead_revealer.set_transition_duration(140);
        let typeahead_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
        typeahead_box.add_css_class("search-typeahead");
        typeahead_revealer.set_child(Some(&typeahead_box));
        root.append(&typeahead_revealer);

        // 2. Controls row: [Scope MenuButton dropdown] <spacer> [Relevant | Newest | Oldest]
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        controls.add_css_class("search-controls");

        let scope_btn = gtk::MenuButton::new();
        scope_btn.add_css_class("search-scope-trigger");
        let scope_btn_icon = gtk::Image::from_icon_name("network-workgroup-symbolic");
        scope_btn_icon.set_pixel_size(14);
        let scope_btn_label = label("Everywhere", &[]);
        let scope_btn_inner = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        scope_btn_inner.append(&scope_btn_icon);
        scope_btn_inner.append(&scope_btn_label);
        scope_btn_inner.append(&gtk::Image::from_icon_name("pan-down-symbolic"));
        scope_btn.set_child(Some(&scope_btn_inner));

        let scope_menu_pop = gtk::Popover::new();
        scope_menu_pop.set_has_arrow(false);
        scope_menu_pop.add_css_class("search-scope-menu");
        let scope_menu_list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        scope_menu_pop.set_child(Some(&scope_menu_list));
        scope_btn.set_popover(Some(&scope_menu_pop));
        controls.append(&scope_btn);

        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        controls.append(&spacer);

        let sort_box = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        sort_box.add_css_class("search-segmented");
        let mut sort_buttons: Vec<(SearchSort, gtk::ToggleButton)> = Vec::new();
        for (mode, title) in [
            (SearchSort::Relevant, "Relevant"),
            (SearchSort::Newest, "Newest"),
            (SearchSort::Oldest, "Oldest"),
        ] {
            let btn = gtk::ToggleButton::with_label(title);
            btn.add_css_class("search-seg-btn");
            btn.set_active(mode == SearchSort::Newest);
            sort_box.append(&btn);
            sort_buttons.push((mode, btn));
        }
        controls.append(&sort_box);
        root.append(&controls);

        // 3. Active filter chips strip
        let chips_flow = gtk::FlowBox::new();
        chips_flow.set_selection_mode(gtk::SelectionMode::None);
        chips_flow.set_row_spacing(6);
        chips_flow.set_column_spacing(6);
        chips_flow.add_css_class("search-active-chips");
        chips_flow.set_visible(false);
        root.append(&chips_flow);

        // 4. Collapsible Filters panel (animated Revealer)
        let filters_revealer = gtk::Revealer::new();
        filters_revealer.set_transition_type(gtk::RevealerTransitionType::SlideDown);
        filters_revealer.set_transition_duration(160);
        let filters_panel = gtk::Box::new(gtk::Orientation::Vertical, 10);
        filters_panel.add_css_class("search-filters-panel");

        // From members (quick toggle pills when members loaded)
        let mut from_pills: Vec<(String, gtk::ToggleButton)> = Vec::new();
        let mut mentions_pills: Vec<(String, gtk::ToggleButton)> = Vec::new();
        if !members.is_empty() {
            filters_panel.append(&label("From", &["search-filter-heading"]));
            let flow = gtk::FlowBox::new();
            flow.set_selection_mode(gtk::SelectionMode::None);
            flow.set_row_spacing(6);
            flow.set_column_spacing(6);
            for m in members.iter().take(10) {
                let b = gtk::ToggleButton::with_label(&format!("@{}", m.username));
                b.add_css_class("search-has-pill");
                flow.append(&b);
                from_pills.push((m.username.clone(), b));
            }
            filters_panel.append(&flow);

            filters_panel.append(&label("Mentions", &["search-filter-heading"]));
            let mflow = gtk::FlowBox::new();
            mflow.set_selection_mode(gtk::SelectionMode::None);
            mflow.set_row_spacing(6);
            mflow.set_column_spacing(6);
            for m in members.iter().take(10) {
                let b = gtk::ToggleButton::with_label(&format!("@{}", m.username));
                b.add_css_class("search-has-pill");
                mflow.append(&b);
                mentions_pills.push((m.username.clone(), b));
            }
            filters_panel.append(&mflow);
        }

        // In channels/DMs
        let mut in_pills: Vec<(String, gtk::ToggleButton)> = Vec::new();
        if !channels.is_empty() || !directs.is_empty() {
            filters_panel.append(&label("In", &["search-filter-heading"]));
            let flow = gtk::FlowBox::new();
            flow.set_selection_mode(gtk::SelectionMode::None);
            flow.set_row_spacing(6);
            flow.set_column_spacing(6);
            for c in channels.iter().take(8) {
                let b = gtk::ToggleButton::with_label(&format!("#{}", c.name));
                b.add_css_class("search-has-pill");
                flow.append(&b);
                in_pills.push((c.name.clone(), b));
            }
            if !directs.is_empty() {
                let b = gtk::ToggleButton::with_label("All DMs");
                b.add_css_class("search-has-pill");
                flow.append(&b);
                in_pills.push(("dms".to_owned(), b));
            }
            filters_panel.append(&flow);
        }

        // Has (all 11 web options)
        filters_panel.append(&label("Has", &["search-filter-heading"]));
        let has_flow = gtk::FlowBox::new();
        has_flow.set_selection_mode(gtk::SelectionMode::None);
        has_flow.set_row_spacing(6);
        has_flow.set_column_spacing(6);
        let mut has_pills: Vec<(String, gtk::ToggleButton)> = Vec::new();
        for opt in SEARCH_HAS_OPTIONS {
            let b = gtk::ToggleButton::with_label(opt.label);
            b.add_css_class("search-has-pill");
            has_flow.append(&b);
            has_pills.push((opt.value.to_owned(), b));
        }
        filters_panel.append(&has_flow);

        // Date presets
        filters_panel.append(&label("Date", &["search-filter-heading"]));
        let date_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let date_7d = gtk::Button::with_label("Last 7 days");
        date_7d.add_css_class("search-has-pill");
        let date_30d = gtk::Button::with_label("Last 30 days");
        date_30d.add_css_class("search-has-pill");
        let date_clear = gtk::Button::with_label("Clear dates");
        date_clear.add_css_class("search-has-pill");
        let date_status = label("", &["dim"]);
        date_row.append(&date_7d);
        date_row.append(&date_30d);
        date_row.append(&date_clear);
        date_row.append(&date_status);
        filters_panel.append(&date_row);

        let custom_dates = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let after_entry = gtk::Entry::builder()
            .placeholder_text("After YYYY-MM-DD")
            .hexpand(true)
            .build();
        let before_entry = gtk::Entry::builder()
            .placeholder_text("Before YYYY-MM-DD")
            .hexpand(true)
            .build();
        custom_dates.append(&after_entry);
        custom_dates.append(&before_entry);
        filters_panel.append(&custom_dates);

        // Author type & Pinned
        let meta_filters = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        let author_col = gtk::Box::new(gtk::Orientation::Vertical, 6);
        author_col.append(&label("Author Type", &["search-filter-heading"]));
        let author_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let mut author_pills: Vec<(String, gtk::ToggleButton)> = Vec::new();
        for &(val, title) in AUTHOR_OPTIONS {
            let b = gtk::ToggleButton::with_label(title);
            b.add_css_class("search-has-pill");
            b.set_active(val.is_empty());
            author_row.append(&b);
            author_pills.push((val.to_owned(), b));
        }
        author_col.append(&author_row);
        meta_filters.append(&author_col);

        let pin_col = gtk::Box::new(gtk::Orientation::Vertical, 6);
        pin_col.append(&label("Pinned", &["search-filter-heading"]));
        let pin_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let mut pin_pills: Vec<(String, gtk::ToggleButton)> = Vec::new();
        for &(val, title) in PINNED_OPTIONS {
            let b = gtk::ToggleButton::with_label(title);
            b.add_css_class("search-has-pill");
            b.set_active(val.is_empty());
            pin_row.append(&b);
            pin_pills.push((val.to_owned(), b));
        }
        pin_col.append(&pin_row);
        meta_filters.append(&pin_col);
        filters_panel.append(&meta_filters);

        // Filters panel footer
        let f_footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        f_footer.add_css_class("search-filters-footer");
        let f_clear = gtk::Button::with_label("Clear Filters");
        f_clear.add_css_class("flat");
        let f_spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        f_spacer.set_hexpand(true);
        let f_cancel = gtk::Button::with_label("Cancel");
        let f_apply = gtk::Button::with_label("Apply Filters");
        f_apply.add_css_class("primary");
        f_footer.append(&f_clear);
        f_footer.append(&f_spacer);
        f_footer.append(&f_cancel);
        f_footer.append(&f_apply);
        filters_panel.append(&f_footer);

        filters_revealer.set_child(Some(&filters_panel));
        root.append(&filters_revealer);

        // 5. Scrollable body: Empty state (Recent searches + Quick tips) OR Results list.
        let body_box = gtk::Box::new(gtk::Orientation::Vertical, 0);

        let empty_box = gtk::Box::new(gtk::Orientation::Vertical, 12);
        empty_box.add_css_class("search-empty");

        let history_section = gtk::Box::new(gtk::Orientation::Vertical, 4);
        history_section.add_css_class("search-history");
        history_section.set_visible(false);
        let history_head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let history_title = label("Recent searches", &["search-history-title"]);
        history_title.set_hexpand(true);
        history_title.set_halign(gtk::Align::Start);
        let history_clear_btn = gtk::Button::with_label("Clear");
        history_clear_btn.add_css_class("flat");
        history_head.append(&history_title);
        history_head.append(&history_clear_btn);
        history_section.append(&history_head);
        let history_list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        history_section.append(&history_list);
        empty_box.append(&history_section);

        let prompt_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        prompt_box.add_css_class("search-empty-prompt");
        prompt_box.set_halign(gtk::Align::Center);
        let prompt_title = label(
            "Search messages, photos, videos, voice notes, and emoji",
            &["search-empty-title"],
        );
        let prompt_sub = label(
            "Try a phrase, describe a photo or emoji (like “red car”), or type a filter:",
            &["dim"],
        );
        let tips_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        tips_box.set_halign(gtk::Align::Center);
        tips_box.add_css_class("search-tips");
        let ch_tip = current_channel
            .as_ref()
            .map(|(_, n)| (format!("in:#{n} "), format!("in:#{n}")))
            .unwrap_or_else(|| ("in:".into(), "in:".into()));
        let tip_items = vec![
            ("from:".to_owned(), "from:".to_owned()),
            ch_tip,
            ("in:dms ".to_owned(), "in:dms".to_owned()),
            ("has:image ".to_owned(), "has:image".to_owned()),
            ("has:emoji ".to_owned(), "has:emoji".to_owned()),
            ("has:voice ".to_owned(), "has:voice".to_owned()),
            ("is:pinned ".to_owned(), "is:pinned".to_owned()),
        ];
        for (token, title) in tip_items {
            let b = gtk::Button::with_label(&title);
            b.add_css_class("search-tip-btn");
            let e = entry.clone();
            let dismissed = typeahead_dismissed.clone();
            b.connect_clicked(move |_| {
                let cur = e.text().to_string();
                let sep = if !cur.is_empty() && !cur.ends_with(' ') {
                    " "
                } else {
                    ""
                };
                dismissed.set(false);
                let next = format!("{cur}{sep}{token}");
                e.set_text(&next);
                e.set_position(-1);
                e.grab_focus();
            });
            tips_box.append(&b);
        }
        prompt_box.append(&prompt_title);
        prompt_box.append(&prompt_sub);
        prompt_box.append(&tips_box);
        empty_box.append(&prompt_box);
        body_box.append(&empty_box);

        let results_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        results_box.set_visible(false);
        let status = label("", &["dim", "search-status"]);
        status.set_halign(gtk::Align::Center);
        results_box.append(&status);

        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::Single);
        list.add_css_class("search-results");
        results_box.append(&list);

        let load_more = gtk::Button::with_label("Load more");
        load_more.set_halign(gtk::Align::Center);
        load_more.set_visible(false);
        results_box.append(&load_more);
        body_box.append(&results_box);

        let scroller = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .hexpand(true)
            .min_content_height(260)
            .max_content_height(460)
            .propagate_natural_height(true)
            .child(&body_box)
            .build();
        root.append(&scroller);

        // 6. Footer hints (matching web)
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        footer.add_css_class("search-footer");
        let left_hint = label("↑ ↓ navigate · Enter select · Esc close", &["dim"]);
        left_hint.set_hexpand(true);
        left_hint.set_halign(gtk::Align::Start);
        let guide_btn = gtk::Button::with_label("CaperQL guide");
        guide_btn.add_css_class("flat");
        guide_btn.add_css_class("dim");
        let docs_url = format!(
            "{}/docs/search",
            self.api.base().as_str().trim_end_matches('/')
        );
        guide_btn.connect_clicked(move |_| crate::media::open_uri(&docs_url));
        footer.append(&left_hint);
        footer.append(&guide_btn);
        root.append(&footer);

        popover.set_child(Some(&root));

        // Helper: active scope preset
        let active_preset = {
            let scope = scope.clone();
            let filters = filters.clone();
            let space_id = current_space.as_ref().map(|(id, _)| id.clone());
            let ch_name = current_channel.as_ref().map(|(_, n)| n.clone());
            let dm_tok = current_dm_token.clone();
            Rc::new(move || -> ScopePreset {
                let f = filters.borrow();
                if let Some(ref ch) = ch_name
                    && f.in_channels.iter().any(|c| c == ch)
                {
                    return ScopePreset::Channel;
                }
                if let Some(ref dm) = dm_tok
                    && f.in_channels.iter().any(|c| c == dm)
                {
                    return ScopePreset::CurrentDm;
                }
                if scope.get() == SearchScope::Space && space_id.is_some() {
                    return ScopePreset::Space;
                }
                if scope.get() == SearchScope::Direct {
                    return ScopePreset::Direct;
                }
                ScopePreset::All
            })
        };

        // Run search query closure
        let app_for_run = self.clone();
        let entry_for_run = entry.clone();
        let scope_for_run = scope.clone();
        let sort_for_run = sort.clone();
        let sort_touched_for_run = sort_touched.clone();
        let filters_for_run = filters.clone();
        let space_id_for_run = current_space.as_ref().map(|(id, _)| id.clone());
        let channel_id_for_run = current_channel_id.clone();
        let empty_for_run = empty_box.clone();
        let results_for_run = results_box.clone();
        let status_for_run = status.clone();
        let list_for_run = list.clone();
        let load_more_for_run = load_more.clone();
        let sort_buttons_rc = Rc::new(sort_buttons);
        let sort_btns_for_run = sort_buttons_rc.clone();
        let syncing_sort_for_run = syncing_sort.clone();

        let run_query: Rc<dyn Fn(bool, bool)> = Rc::new(move |append: bool, record: bool| {
            let text = entry_for_run.text().to_string();
            let trimmed = text.trim().to_owned();
            let active_filters = filters_for_run.borrow().clone();
            let effective_sort = if sort_touched_for_run.get() {
                sort_for_run.get()
            } else if trimmed.is_empty() {
                SearchSort::Newest
            } else {
                SearchSort::Relevant
            };
            syncing_sort_for_run.set(true);
            for (m, btn) in sort_btns_for_run.iter() {
                if btn.is_active() != (*m == effective_sort) {
                    btn.set_active(*m == effective_sort);
                }
            }
            syncing_sort_for_run.set(false);
            if trimmed.is_empty() && active_filters.is_empty() {
                while let Some(child) = list_for_run.first_child() {
                    list_for_run.remove(&child);
                }
                load_more_for_run.set_visible(false);
                results_for_run.set_visible(false);
                empty_for_run.set_visible(true);
                return;
            }
            empty_for_run.set_visible(false);
            results_for_run.set_visible(true);
            let (epoch, token) = {
                let st = app_for_run.state.borrow();
                let Some(token) = st.token.clone() else {
                    return;
                };
                (st.epoch, token)
            };
            let offset = if append {
                app_for_run
                    .search
                    .borrow()
                    .as_ref()
                    .and_then(|v| v.next_offset.get())
            } else {
                Some(0)
            };
            let Some(offset) = offset else {
                return;
            };
            let next_req = app_for_run
                .search
                .borrow()
                .as_ref()
                .map(|v| {
                    let id = v.request_id.get().wrapping_add(1);
                    v.request_id.set(id);
                    id
                })
                .unwrap_or(1);

            if !append {
                status_for_run.set_text("Searching…");
                status_for_run.set_visible(true);
            }
            let current_scope = scope_for_run.get();
            let mut query = SearchQuery {
                q: trimmed.clone(),
                scope: Some(current_scope),
                space_id: if current_scope == SearchScope::Space {
                    space_id_for_run.clone()
                } else {
                    None
                },
                prefer_space_id: if current_scope == SearchScope::All {
                    space_id_for_run.clone()
                } else {
                    None
                },
                prefer_channel_id: if current_scope == SearchScope::All {
                    channel_id_for_run.clone()
                } else {
                    None
                },
                sort: Some(effective_sort),
                limit: Some(25),
                offset: Some(offset),
                ..Default::default()
            };
            active_filters.apply_to(&mut query);
            app_for_run.worker.send(Command::Search {
                epoch,
                request: next_req,
                token: token.clone(),
                query: Box::new(query),
                append,
            });
            if record && (trimmed.chars().count() >= 2 || !active_filters.is_empty()) {
                app_for_run.worker.send(Command::RecordSearchHistory {
                    epoch,
                    token,
                    scope: current_scope,
                    space_id: if current_scope == SearchScope::Space {
                        space_id_for_run.clone()
                    } else {
                        None
                    },
                    query: trimmed,
                    filters: Box::new(active_filters),
                    sort: effective_sort,
                });
            }
        });

        // Refresh UI chrome (scope trigger label, active chips, filter count badge)
        let refresh_chrome: Rc<dyn Fn()> = {
            let filters = filters.clone();
            let draft_filters = draft_filters.clone();
            let chips_flow = chips_flow.clone();
            let filters_btn = filters_btn.clone();
            let filters_count_lbl = filters_count_lbl.clone();
            let scope = scope.clone();
            let entry = entry.clone();
            let scope_btn = scope_btn.clone();
            let scope_btn_icon = scope_btn_icon.clone();
            let scope_btn_label = scope_btn_label.clone();
            let active_preset = active_preset.clone();
            let current_space = current_space.clone();
            let current_channel = current_channel.clone();
            let current_direct = current_direct.clone();
            let run_query = run_query.clone();
            let filters_revealer = filters_revealer.clone();
            type RefreshSlot = Rc<RefCell<Option<Rc<dyn Fn()>>>>;
            let self_ref: RefreshSlot = Rc::new(RefCell::new(None));
            let self_ref_inner = self_ref.clone();
            let func: Rc<dyn Fn()> = Rc::new(move || {
                let placeholder = match scope.get() {
                    SearchScope::Space => current_space.as_ref().map_or_else(
                        || "Search everywhere — try from:, in:, has:video, OR, -exclude".into(),
                        |(_, n)| format!("Search {n} — try from:(alice OR bob), -has:emoji"),
                    ),
                    SearchScope::Direct => {
                        "Search direct messages — words, photos, videos, voice notes, files".into()
                    }
                    SearchScope::All => {
                        "Search everywhere — try from:, in:, has:video, OR, -exclude".into()
                    }
                };
                entry.set_placeholder_text(Some(&placeholder));

                let preset = active_preset();
                let (label_text, icon_name) = match preset {
                    ScopePreset::Channel => (
                        current_channel
                            .as_ref()
                            .map_or_else(|| "Everywhere".into(), |(_, n)| format!("#{n}")),
                        "text-x-generic-symbolic",
                    ),
                    ScopePreset::CurrentDm => (
                        current_direct
                            .as_ref()
                            .map_or_else(|| "Direct messages".into(), |d| d.label.clone()),
                        "mail-unread-symbolic",
                    ),
                    ScopePreset::Space => (
                        current_space
                            .as_ref()
                            .map_or_else(|| "This space".into(), |(_, n)| n.clone()),
                        "system-search-symbolic",
                    ),
                    ScopePreset::Direct => ("Direct messages".into(), "mail-unread-symbolic"),
                    ScopePreset::All => ("Everywhere".into(), "network-workgroup-symbolic"),
                };
                scope_btn_icon.set_icon_name(Some(icon_name));
                scope_btn_label.set_text(&label_text);
                if preset != ScopePreset::All {
                    scope_btn.add_css_class("narrowed");
                } else {
                    scope_btn.remove_css_class("narrowed");
                }

                let f = filters.borrow().clone();
                let count = f.active_count();
                if count > 0 {
                    filters_count_lbl.set_text(&count.to_string());
                    filters_count_lbl.set_visible(true);
                    filters_btn.add_css_class("has-active");
                } else {
                    filters_count_lbl.set_visible(false);
                    filters_btn.remove_css_class("has-active");
                }

                while let Some(child) = chips_flow.first_child() {
                    chips_flow.remove(&child);
                }
                let show_chips = count > 0 && !filters_revealer.reveals_child();
                chips_flow.set_visible(show_chips);
                if show_chips {
                    let add_chip = |text: String, on_remove: Box<dyn Fn()>| {
                        let btn = gtk::Button::with_label(&format!("{text} ×"));
                        btn.add_css_class("search-chip");
                        btn.connect_clicked(move |_| on_remove());
                        chips_flow.append(&btn);
                    };
                    for u in f.from.clone() {
                        let filters = filters.clone();
                        let draft = draft_filters.clone();
                        let run = run_query.clone();
                        let rc = self_ref_inner.clone();
                        add_chip(
                            format!("from:@{u}"),
                            Box::new(move || {
                                filters.borrow_mut().from.retain(|x| x != &u);
                                *draft.borrow_mut() = filters.borrow().clone();
                                if let Some(ref f) = *rc.borrow() {
                                    f();
                                }
                                run(false, false);
                            }),
                        );
                    }
                    for ch in f.in_channels.clone() {
                        let filters = filters.clone();
                        let draft = draft_filters.clone();
                        let run = run_query.clone();
                        let rc = self_ref_inner.clone();
                        add_chip(
                            format_in_filter_token(&ch),
                            Box::new(move || {
                                filters.borrow_mut().in_channels.retain(|x| x != &ch);
                                *draft.borrow_mut() = filters.borrow().clone();
                                if let Some(ref f) = *rc.borrow() {
                                    f();
                                }
                                run(false, false);
                            }),
                        );
                    }
                    for tag in f.has.clone() {
                        let filters = filters.clone();
                        let draft = draft_filters.clone();
                        let run = run_query.clone();
                        let rc = self_ref_inner.clone();
                        add_chip(
                            format!("has:{tag}"),
                            Box::new(move || {
                                filters.borrow_mut().has.retain(|x| x != &tag);
                                *draft.borrow_mut() = filters.borrow().clone();
                                if let Some(ref f) = *rc.borrow() {
                                    f();
                                }
                                run(false, false);
                            }),
                        );
                    }
                    for m in f.mentions.clone() {
                        let filters = filters.clone();
                        let draft = draft_filters.clone();
                        let run = run_query.clone();
                        let rc = self_ref_inner.clone();
                        add_chip(
                            format!("mentions:@{m}"),
                            Box::new(move || {
                                filters.borrow_mut().mentions.retain(|x| x != &m);
                                *draft.borrow_mut() = filters.borrow().clone();
                                if let Some(ref f) = *rc.borrow() {
                                    f();
                                }
                                run(false, false);
                            }),
                        );
                    }
                    if !f.after.is_empty() {
                        let filters = filters.clone();
                        let draft = draft_filters.clone();
                        let run = run_query.clone();
                        let rc = self_ref_inner.clone();
                        add_chip(
                            format!("after:{}", f.after),
                            Box::new(move || {
                                filters.borrow_mut().after.clear();
                                *draft.borrow_mut() = filters.borrow().clone();
                                if let Some(ref f) = *rc.borrow() {
                                    f();
                                }
                                run(false, false);
                            }),
                        );
                    }
                    if !f.before.is_empty() {
                        let filters = filters.clone();
                        let draft = draft_filters.clone();
                        let run = run_query.clone();
                        let rc = self_ref_inner.clone();
                        add_chip(
                            format!("before:{}", f.before),
                            Box::new(move || {
                                filters.borrow_mut().before.clear();
                                *draft.borrow_mut() = filters.borrow().clone();
                                if let Some(ref f) = *rc.borrow() {
                                    f();
                                }
                                run(false, false);
                            }),
                        );
                    }
                    if !f.author_type.is_empty() {
                        let filters = filters.clone();
                        let draft = draft_filters.clone();
                        let run = run_query.clone();
                        let rc = self_ref_inner.clone();
                        add_chip(
                            format!("author:{}", f.author_type),
                            Box::new(move || {
                                filters.borrow_mut().author_type.clear();
                                *draft.borrow_mut() = filters.borrow().clone();
                                if let Some(ref f) = *rc.borrow() {
                                    f();
                                }
                                run(false, false);
                            }),
                        );
                    }
                    if !f.pinned.is_empty() {
                        let filters = filters.clone();
                        let draft = draft_filters.clone();
                        let run = run_query.clone();
                        let rc = self_ref_inner.clone();
                        let lbl = if f.pinned == "true" {
                            "is:pinned".to_owned()
                        } else {
                            "pinned:false".to_owned()
                        };
                        add_chip(
                            lbl,
                            Box::new(move || {
                                filters.borrow_mut().pinned.clear();
                                *draft.borrow_mut() = filters.borrow().clone();
                                if let Some(ref f) = *rc.borrow() {
                                    f();
                                }
                                run(false, false);
                            }),
                        );
                    }
                    let clear_btn = gtk::Button::with_label("Clear all");
                    clear_btn.add_css_class("flat");
                    let filters = filters.clone();
                    let draft = draft_filters.clone();
                    let run = run_query.clone();
                    let rc = self_ref_inner.clone();
                    clear_btn.connect_clicked(move |_| {
                        filters.borrow_mut().clear();
                        draft.borrow_mut().clear();
                        if let Some(ref f) = *rc.borrow() {
                            f();
                        }
                        run(false, false);
                    });
                    chips_flow.append(&clear_btn);
                }
            });
            *self_ref.borrow_mut() = Some(func.clone());
            func
        };

        // Populate Scope dropdown menu items (with icons, subtitles, checkmarks)
        let rebuild_scope_menu: Rc<dyn Fn()> = {
            let scope_menu_list = scope_menu_list.clone();
            let scope_menu_pop = scope_menu_pop.clone();
            let scope = scope.clone();
            let filters = filters.clone();
            let draft_filters = draft_filters.clone();
            let active_preset = active_preset.clone();
            let current_space = current_space.clone();
            let current_channel = current_channel.clone();
            let current_direct = current_direct.clone();
            let current_dm_token = current_dm_token.clone();
            let refresh_chrome = refresh_chrome.clone();
            let run_query = run_query.clone();
            let app = self.clone();
            Rc::new(move || {
                while let Some(c) = scope_menu_list.first_child() {
                    scope_menu_list.remove(&c);
                }
                let active = active_preset();
                let mut opts: Vec<(ScopePreset, String, String)> = Vec::new();
                let all_sub = if let Some((_, ref sname)) = current_space {
                    format!("{sname} ranked first")
                } else if let Some(ref dm) = current_direct {
                    format!("{} ranked first", dm.label)
                } else {
                    "All spaces & DMs".into()
                };
                opts.push((ScopePreset::All, "Everywhere".into(), all_sub));
                if let Some((_, ref sname)) = current_space {
                    opts.push((ScopePreset::Space, sname.clone(), "Only this space".into()));
                }
                if let Some((_, ref cname)) = current_channel {
                    opts.push((
                        ScopePreset::Channel,
                        format!("#{cname}"),
                        "Only this channel".into(),
                    ));
                }
                if let Some(ref dm) = current_direct {
                    opts.push((
                        ScopePreset::CurrentDm,
                        dm.label.clone(),
                        "Only this DM".into(),
                    ));
                }
                opts.push((
                    ScopePreset::Direct,
                    "Direct messages".into(),
                    "All 1:1 and group DMs".into(),
                ));

                for (preset, title, sub) in opts {
                    let btn = gtk::Button::new();
                    btn.add_css_class("flat");
                    btn.add_css_class("search-scope-option");
                    if preset == active {
                        btn.add_css_class("active");
                    }
                    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                    let texts = gtk::Box::new(gtk::Orientation::Vertical, 1);
                    texts.set_hexpand(true);
                    let t_lbl = label(&title, &["search-scope-title"]);
                    t_lbl.set_halign(gtk::Align::Start);
                    let s_lbl = label(&sub, &["dim", "search-scope-sub"]);
                    s_lbl.set_halign(gtk::Align::Start);
                    texts.append(&t_lbl);
                    texts.append(&s_lbl);
                    row.append(&texts);
                    if preset == active {
                        let chk = gtk::Image::from_icon_name("object-select-symbolic");
                        chk.add_css_class("search-scope-check");
                        row.append(&chk);
                    }
                    btn.set_child(Some(&row));

                    let scope = scope.clone();
                    let filters = filters.clone();
                    let draft_filters = draft_filters.clone();
                    let ch_name = current_channel.as_ref().map(|(_, n)| n.clone());
                    let dm_tok = current_dm_token.clone();
                    let space_id = current_space.as_ref().map(|(id, _)| id.clone());
                    let pop = scope_menu_pop.clone();
                    let refresh = refresh_chrome.clone();
                    let run = run_query.clone();
                    let app = app.clone();
                    btn.connect_clicked(move |_| {
                        let strip_quick = |list: &mut Vec<String>| {
                            list.retain(|c| {
                                ch_name.as_deref() != Some(c.as_str())
                                    && dm_tok.as_deref() != Some(c.as_str())
                            });
                        };
                        match preset {
                            ScopePreset::All => {
                                scope.set(SearchScope::All);
                                strip_quick(&mut filters.borrow_mut().in_channels);
                            }
                            ScopePreset::Space if space_id.is_some() => {
                                scope.set(SearchScope::Space);
                                strip_quick(&mut filters.borrow_mut().in_channels);
                            }
                            ScopePreset::Channel => {
                                if let Some(ref name) = ch_name {
                                    scope.set(if space_id.is_some() {
                                        SearchScope::Space
                                    } else {
                                        SearchScope::All
                                    });
                                    let mut f = filters.borrow_mut();
                                    strip_quick(&mut f.in_channels);
                                    f.in_channels.push(name.clone());
                                }
                            }
                            ScopePreset::CurrentDm => {
                                if let Some(ref tok) = dm_tok {
                                    scope.set(SearchScope::Direct);
                                    let mut f = filters.borrow_mut();
                                    strip_quick(&mut f.in_channels);
                                    f.in_channels.push(tok.clone());
                                }
                            }
                            ScopePreset::Direct => {
                                scope.set(SearchScope::Direct);
                                strip_quick(&mut filters.borrow_mut().in_channels);
                            }
                            _ => {}
                        }
                        *draft_filters.borrow_mut() = filters.borrow().clone();
                        pop.popdown();
                        refresh();
                        if let Some((epoch, token)) = {
                            let st = app.state.borrow();
                            st.token.clone().map(|t| (st.epoch, t))
                        } {
                            let sc = scope.get();
                            app.worker.send(Command::LoadSearchHistory {
                                epoch,
                                token,
                                scope: sc,
                                space_id: if sc == SearchScope::Space {
                                    space_id.clone()
                                } else {
                                    None
                                },
                            });
                        }
                        run(false, false);
                    });
                    scope_menu_list.append(&btn);
                }
            })
        };
        {
            let rebuild = rebuild_scope_menu.clone();
            scope_menu_pop.connect_show(move |_| rebuild());
        }

        // Wire Filters drawer toggle & sync
        let from_pills_rc = Rc::new(from_pills);
        let mentions_pills_rc = Rc::new(mentions_pills);
        let in_pills_rc = Rc::new(in_pills);
        let has_pills_rc = Rc::new(has_pills);
        let author_pills_rc = Rc::new(author_pills);
        let pin_pills_rc = Rc::new(pin_pills);

        let sync_drawer_widgets: Rc<dyn Fn()> = {
            let draft = draft_filters.clone();
            let syncing_drawer = syncing_drawer.clone();
            let from_pills = from_pills_rc.clone();
            let mentions_pills = mentions_pills_rc.clone();
            let in_pills = in_pills_rc.clone();
            let has_pills = has_pills_rc.clone();
            let author_pills = author_pills_rc.clone();
            let pin_pills = pin_pills_rc.clone();
            let date_status = date_status.clone();
            let after_entry = after_entry.clone();
            let before_entry = before_entry.clone();
            Rc::new(move || {
                // Clone before calling `set_active` so `draft` is not borrowed while
                // GTK emits `toggled` signals, and suppress re-entrant handlers.
                let d = draft.borrow().clone();
                syncing_drawer.set(true);
                for (u, b) in from_pills.iter() {
                    b.set_active(d.from.iter().any(|x| x == u));
                }
                for (u, b) in mentions_pills.iter() {
                    b.set_active(d.mentions.iter().any(|x| x == u));
                }
                for (c, b) in in_pills.iter() {
                    b.set_active(d.in_channels.iter().any(|x| x == c));
                }
                for (h, b) in has_pills.iter() {
                    b.set_active(d.has.iter().any(|x| x == h));
                }
                for (a, b) in author_pills.iter() {
                    b.set_active(&d.author_type == a);
                }
                for (p, b) in pin_pills.iter() {
                    b.set_active(&d.pinned == p);
                }
                if after_entry.text().as_str() != d.after {
                    after_entry.set_text(&d.after);
                }
                if before_entry.text().as_str() != d.before {
                    before_entry.set_text(&d.before);
                }
                syncing_drawer.set(false);
                match (d.after.is_empty(), d.before.is_empty()) {
                    (false, false) => date_status.set_text(&format!("{} to {}", d.after, d.before)),
                    (false, true) => date_status.set_text(&format!("After {}", d.after)),
                    (true, false) => date_status.set_text(&format!("Before {}", d.before)),
                    (true, true) => date_status.set_text(""),
                }
            })
        };

        {
            let filters = filters.clone();
            let draft = draft_filters.clone();
            let revealer = filters_revealer.clone();
            let ta_rev = typeahead_revealer.clone();
            let sync = sync_drawer_widgets.clone();
            let refresh = refresh_chrome.clone();
            filters_btn.connect_toggled(move |b| {
                let open = b.is_active();
                if open {
                    *draft.borrow_mut() = filters.borrow().clone();
                    sync();
                    ta_rev.set_reveal_child(false);
                }
                revealer.set_reveal_child(open);
                refresh();
            });
        }

        for (u, btn) in from_pills_rc.iter() {
            let u = u.clone();
            let draft = draft_filters.clone();
            let syncing = syncing_drawer.clone();
            btn.connect_toggled(move |b| {
                if syncing.get() {
                    return;
                }
                let mut d = draft.borrow_mut();
                if b.is_active() {
                    d.add_from(&u);
                } else {
                    d.from.retain(|x| x != &u);
                }
            });
        }
        for (u, btn) in mentions_pills_rc.iter() {
            let u = u.clone();
            let draft = draft_filters.clone();
            let syncing = syncing_drawer.clone();
            btn.connect_toggled(move |b| {
                if syncing.get() {
                    return;
                }
                let mut d = draft.borrow_mut();
                if b.is_active() {
                    d.add_mention(&u);
                } else {
                    d.mentions.retain(|x| x != &u);
                }
            });
        }
        for (c, btn) in in_pills_rc.iter() {
            let c = c.clone();
            let draft = draft_filters.clone();
            let syncing = syncing_drawer.clone();
            btn.connect_toggled(move |b| {
                if syncing.get() {
                    return;
                }
                let mut d = draft.borrow_mut();
                if b.is_active() {
                    d.add_in(&c);
                } else {
                    d.in_channels.retain(|x| x != &c);
                }
            });
        }
        for (tag, btn) in has_pills_rc.iter() {
            let tag = tag.clone();
            let draft = draft_filters.clone();
            let syncing = syncing_drawer.clone();
            btn.connect_toggled(move |b| {
                if syncing.get() {
                    return;
                }
                let mut d = draft.borrow_mut();
                if b.is_active() {
                    if !d.has.contains(&tag) {
                        d.has.push(tag.clone());
                    }
                } else {
                    d.has.retain(|x| x != &tag);
                }
            });
        }
        {
            let draft = draft_filters.clone();
            let sync = sync_drawer_widgets.clone();
            date_7d.connect_clicked(move |_| {
                let mut d = draft.borrow_mut();
                d.after = iso_date_days_ago(7);
                d.before.clear();
                drop(d);
                sync();
            });
        }
        {
            let draft = draft_filters.clone();
            let sync = sync_drawer_widgets.clone();
            date_30d.connect_clicked(move |_| {
                let mut d = draft.borrow_mut();
                d.after = iso_date_days_ago(30);
                d.before.clear();
                drop(d);
                sync();
            });
        }
        {
            let draft = draft_filters.clone();
            let sync = sync_drawer_widgets.clone();
            date_clear.connect_clicked(move |_| {
                let mut d = draft.borrow_mut();
                d.after.clear();
                d.before.clear();
                drop(d);
                sync();
            });
        }
        {
            let draft = draft_filters.clone();
            let syncing = syncing_drawer.clone();
            let date_status = date_status.clone();
            after_entry.connect_changed(move |entry| {
                if syncing.get() {
                    return;
                }
                let mut d = draft.borrow_mut();
                d.after = entry.text().trim().to_owned();
                match (d.after.is_empty(), d.before.is_empty()) {
                    (false, false) => date_status.set_text(&format!("{} to {}", d.after, d.before)),
                    (false, true) => date_status.set_text(&format!("After {}", d.after)),
                    (true, false) => date_status.set_text(&format!("Before {}", d.before)),
                    (true, true) => date_status.set_text(""),
                }
            });
        }
        {
            let draft = draft_filters.clone();
            let syncing = syncing_drawer.clone();
            let date_status = date_status.clone();
            before_entry.connect_changed(move |entry| {
                if syncing.get() {
                    return;
                }
                let mut d = draft.borrow_mut();
                d.before = entry.text().trim().to_owned();
                match (d.after.is_empty(), d.before.is_empty()) {
                    (false, false) => date_status.set_text(&format!("{} to {}", d.after, d.before)),
                    (false, true) => date_status.set_text(&format!("After {}", d.after)),
                    (true, false) => date_status.set_text(&format!("Before {}", d.before)),
                    (true, true) => date_status.set_text(""),
                }
            });
        }
        for (val, btn) in author_pills_rc.iter() {
            let val = val.clone();
            let draft = draft_filters.clone();
            let all = author_pills_rc.clone();
            let syncing = syncing_drawer.clone();
            btn.connect_toggled(move |b| {
                if syncing.get() {
                    return;
                }
                if !b.is_active() {
                    if draft.borrow().author_type == val {
                        syncing.set(true);
                        b.set_active(true);
                        syncing.set(false);
                    }
                    return;
                }
                draft.borrow_mut().author_type = val.clone();
                syncing.set(true);
                for (other_v, other_b) in all.iter() {
                    if other_v != &val && other_b.is_active() {
                        other_b.set_active(false);
                    }
                }
                syncing.set(false);
            });
        }
        for (val, btn) in pin_pills_rc.iter() {
            let val = val.clone();
            let draft = draft_filters.clone();
            let all = pin_pills_rc.clone();
            let syncing = syncing_drawer.clone();
            btn.connect_toggled(move |b| {
                if syncing.get() {
                    return;
                }
                if !b.is_active() {
                    if draft.borrow().pinned == val {
                        syncing.set(true);
                        b.set_active(true);
                        syncing.set(false);
                    }
                    return;
                }
                draft.borrow_mut().pinned = val.clone();
                syncing.set(true);
                for (other_v, other_b) in all.iter() {
                    if other_v != &val && other_b.is_active() {
                        other_b.set_active(false);
                    }
                }
                syncing.set(false);
            });
        }
        {
            let filters = filters.clone();
            let draft = draft_filters.clone();
            let sync = sync_drawer_widgets.clone();
            let refresh = refresh_chrome.clone();
            let run = run_query.clone();
            f_clear.connect_clicked(move |_| {
                filters.borrow_mut().clear();
                draft.borrow_mut().clear();
                sync();
                refresh();
                run(false, false);
            });
        }
        {
            let filters_btn = filters_btn.clone();
            f_cancel.connect_clicked(move |_| filters_btn.set_active(false));
        }
        {
            let filters = filters.clone();
            let draft = draft_filters.clone();
            let filters_btn = filters_btn.clone();
            let refresh = refresh_chrome.clone();
            let run = run_query.clone();
            let entry = entry.clone();
            f_apply.connect_clicked(move |_| {
                *filters.borrow_mut() = draft.borrow().clone();
                filters_btn.set_active(false);
                refresh();
                run(false, true);
                entry.grab_focus();
            });
        }

        // Render recent searches list helper
        let render_history: Rc<dyn Fn()> = {
            let app = self.clone();
            let history_section = history_section.clone();
            let history_list = history_list.clone();
            let entry = entry.clone();
            let scope = scope.clone();
            let filters = filters.clone();
            let draft = draft_filters.clone();
            let sort = sort.clone();
            let sort_touched = sort_touched.clone();
            let filters_btn = filters_btn.clone();
            let dismissed = typeahead_dismissed.clone();
            let refresh = refresh_chrome.clone();
            let run = run_query.clone();
            let has_space = current_space.is_some();
            Rc::new(move || {
                while let Some(c) = history_list.first_child() {
                    history_list.remove(&c);
                }
                let items = app
                    .search
                    .borrow()
                    .as_ref()
                    .map(|v| v.history.borrow().clone())
                    .unwrap_or_default();
                history_section.set_visible(!items.is_empty());
                for item in items.into_iter().take(8) {
                    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                    row.add_css_class("search-history-row");

                    let main_btn = gtk::Button::new();
                    main_btn.add_css_class("flat");
                    main_btn.set_hexpand(true);
                    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                    inner.append(&gtk::Image::from_icon_name("document-open-recent-symbolic"));
                    let tokens = item.filters.describe_tokens();
                    let main_txt = if item.query.is_empty() {
                        tokens.join(" ")
                    } else {
                        item.query.clone()
                    };
                    let lbl = label(&main_txt, &["search-history-text"]);
                    lbl.set_halign(gtk::Align::Start);
                    inner.append(&lbl);
                    if !item.query.is_empty() && !tokens.is_empty() {
                        let tok_lbl = label(&tokens.join(" "), &["search-history-tokens"]);
                        inner.append(&tok_lbl);
                    }
                    main_btn.set_child(Some(&inner));

                    let item_click = item.clone();
                    let entry = entry.clone();
                    let scope = scope.clone();
                    let filters = filters.clone();
                    let draft = draft.clone();
                    let sort = sort.clone();
                    let sort_touched = sort_touched.clone();
                    let filters_btn = filters_btn.clone();
                    let dismissed = dismissed.clone();
                    let refresh = refresh.clone();
                    let run = run.clone();
                    main_btn.connect_clicked(move |_| {
                        let next_scope = if item_click.scope == "space" && !has_space {
                            SearchScope::All
                        } else {
                            SearchScope::from_wire(&item_click.scope)
                        };
                        scope.set(next_scope);
                        *filters.borrow_mut() = item_click.filters.clone();
                        *draft.borrow_mut() = item_click.filters.clone();
                        if let Some(so) = SearchSort::from_wire(&item_click.sort) {
                            sort.set(so);
                            sort_touched.set(true);
                        }
                        filters_btn.set_active(false);
                        dismissed.set(true);
                        entry.set_text(&item_click.query);
                        entry.set_position(-1);
                        refresh();
                        run(false, false);
                        entry.grab_focus();
                    });

                    let del_btn = gtk::Button::from_icon_name("window-close-symbolic");
                    del_btn.add_css_class("flat");
                    del_btn.add_css_class("search-history-remove");
                    let app_del = app.clone();
                    let id_del = item.id.clone();
                    del_btn.connect_clicked(move |_| {
                        if let Some(view) = app_del.search.borrow().as_ref() {
                            view.history.borrow_mut().retain(|i| i.id != id_del);
                            (view.render_history)();
                        }
                        let auth = {
                            let st = app_del.state.borrow();
                            st.token.clone().map(|t| (st.epoch, t))
                        };
                        if let Some((epoch, token)) = auth {
                            app_del.worker.send(Command::DeleteSearchHistory {
                                epoch,
                                token,
                                id: id_del.clone(),
                            });
                        }
                    });

                    row.append(&main_btn);
                    row.append(&del_btn);
                    history_list.append(&row);
                }
            })
        };

        {
            let app = self.clone();
            let scope = scope.clone();
            let space_id = current_space.as_ref().map(|(id, _)| id.clone());
            history_clear_btn.connect_clicked(move |_| {
                if let Some(view) = app.search.borrow().as_ref() {
                    view.history.borrow_mut().clear();
                    (view.render_history)();
                }
                let auth = {
                    let st = app.state.borrow();
                    st.token.clone().map(|t| (st.epoch, t))
                };
                if let Some((epoch, token)) = auth {
                    app.worker.send(Command::ClearSearchHistory {
                        epoch,
                        token,
                        space_id: if scope.get() == SearchScope::Space {
                            space_id.clone()
                        } else {
                            None
                        },
                    });
                }
            });
        }

        // Inline Typeahead update + Debounced search on typing
        {
            let run = run_query.clone();
            let deb = debounce_source.clone();
            let ta_rev = typeahead_revealer.clone();
            let ta_box = typeahead_box.clone();
            let ta_group = typeahead_group.clone();
            let dismissed = typeahead_dismissed.clone();
            let filters_rev = filters_revealer.clone();
            let cur_ch_name = current_channel.as_ref().map(|(_, n)| n.clone());
            let cur_dm_id = current_direct.as_ref().map(|d| d.id.clone());
            let members_ta = members.clone();
            let channels_ta = channels.clone();
            let directs_ta = directs.clone();
            let filters_ta = filters.clone();
            let empty_ta = empty_box.clone();
            let results_ta = results_box.clone();
            let list_ta = list.clone();
            let status_ta = status.clone();
            entry.connect_search_changed(move |e| {
                let text = e.text().to_string();
                let pos_chars = e.position().max(0) as usize;
                let cursor_bytes = text
                    .char_indices()
                    .nth(pos_chars)
                    .map_or(text.len(), |(b, _)| b);
                while let Some(c) = ta_box.first_child() {
                    ta_box.remove(&c);
                }
                if !dismissed.get() && !filters_rev.reveals_child() {
                    let group = search_suggestions(
                        &text,
                        cursor_bytes,
                        &members_ta,
                        &channels_ta,
                        &directs_ta,
                        cur_ch_name.as_deref(),
                        cur_dm_id.as_deref(),
                    );
                    if let Some(g) = group {
                        let head = label(g.heading, &["search-typeahead-head"]);
                        head.set_halign(gtk::Align::Start);
                        ta_box.append(&head);
                        for item in g.items.iter().take(8) {
                            let btn = gtk::Button::new();
                            btn.add_css_class("flat");
                            btn.add_css_class("search-typeahead-item");
                            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                            let lbl = label(&item.label, &["search-typeahead-label"]);
                            lbl.set_hexpand(true);
                            lbl.set_halign(gtk::Align::Start);
                            row.append(&lbl);
                            if let Some(ref d) = item.detail {
                                row.append(&label(d, &["dim", "search-typeahead-detail"]));
                            }
                            btn.set_child(Some(&row));
                            let g_clone = g.clone();
                            let item_clone = item.clone();
                            let e_clone = e.clone();
                            let rev_clone = ta_rev.clone();
                            btn.connect_clicked(move |_| {
                                let (next, _) =
                                    apply_suggestion(&e_clone.text(), &g_clone, &item_clone);
                                e_clone.set_text(&next);
                                e_clone.set_position(-1);
                                rev_clone.set_reveal_child(false);
                                e_clone.grab_focus();
                            });
                            ta_box.append(&btn);
                        }
                        *ta_group.borrow_mut() = Some(g);
                        ta_rev.set_reveal_child(true);
                    } else {
                        *ta_group.borrow_mut() = None;
                        ta_rev.set_reveal_child(false);
                    }
                } else {
                    *ta_group.borrow_mut() = None;
                    ta_rev.set_reveal_child(false);
                }

                if let Some(id) = deb.borrow_mut().take() {
                    id.remove();
                }
                if (!text.trim().is_empty() || !filters_ta.borrow().is_empty())
                    && list_ta.first_child().is_none()
                {
                    empty_ta.set_visible(false);
                    results_ta.set_visible(true);
                    status_ta.set_text("Searching…");
                    status_ta.set_visible(true);
                }
                let run_inner = run.clone();
                let deb_inner = deb.clone();
                let source = glib::timeout_add_local_once(Duration::from_millis(220), move || {
                    *deb_inner.borrow_mut() = None;
                    run_inner(false, false);
                });
                *deb.borrow_mut() = Some(source);
            });
        }

        // Sort segmented buttons
        for (target_sort, btn) in sort_buttons_rc.iter() {
            let m = *target_sort;
            let sort_cell = sort.clone();
            let touched = sort_touched.clone();
            let syncing = syncing_sort.clone();
            let all = sort_buttons_rc.clone();
            let run = run_query.clone();
            btn.connect_toggled(move |b| {
                if syncing.get() {
                    return;
                }
                if !b.is_active() {
                    if sort_cell.get() == m && touched.get() {
                        syncing.set(true);
                        b.set_active(true);
                        syncing.set(false);
                    }
                    return;
                }
                if sort_cell.get() == m && touched.get() {
                    return;
                }
                sort_cell.set(m);
                touched.set(true);
                syncing.set(true);
                for (other_m, other_btn) in all.iter() {
                    if *other_m != m && other_btn.is_active() {
                        other_btn.set_active(false);
                    }
                }
                syncing.set(false);
                run(false, false);
            });
        }

        {
            let run = run_query.clone();
            load_more.connect_clicked(move |_| run(true, false));
        }

        {
            let app = self.clone();
            close_btn.connect_clicked(move |_| app.close_search());
        }

        // Jump to message on row activation & save to history
        {
            let app = self.clone();
            let entry = entry.clone();
            let scope = scope.clone();
            let filters = filters.clone();
            let sort = sort.clone();
            let sort_touched = sort_touched.clone();
            let space_id = current_space.as_ref().map(|(id, _)| id.clone());
            list.connect_row_activated(move |_, row| {
                let idx = usize::try_from(row.index()).ok();
                let target = idx.and_then(|i| {
                    app.search
                        .borrow()
                        .as_ref()
                        .and_then(|v| v.hits.borrow().get(i).cloned())
                });
                if let Some(hit) = target {
                    let q = entry.text().to_string();
                    let trimmed = q.trim().to_owned();
                    let f = filters.borrow().clone();
                    let sc = scope.get();
                    let so = if sort_touched.get() {
                        sort.get()
                    } else if trimmed.is_empty() {
                        SearchSort::Newest
                    } else {
                        SearchSort::Relevant
                    };
                    app.close_search();
                    let (epoch, token) = {
                        let st = app.state.borrow();
                        let Some(token) = st.token.clone() else {
                            return;
                        };
                        (st.epoch, token)
                    };
                    if trimmed.chars().count() >= 2 || !f.is_empty() {
                        app.worker.send(Command::RecordSearchHistory {
                            epoch,
                            token: token.clone(),
                            scope: sc,
                            space_id: if sc == SearchScope::Space {
                                space_id.clone()
                            } else {
                                None
                            },
                            query: trimmed,
                            filters: Box::new(f),
                            sort: so,
                        });
                    }
                    app.worker.send(Command::ResolveMessageLink {
                        epoch,
                        token,
                        channel: hit.channel_id,
                        message: hit.message.id,
                        open: true,
                    });
                }
            });
        }

        // Keyboard handling (Tab/Enter accepts typeahead, Up/Down/Enter navigates hits,
        // Esc closes sub-panel or popover)
        let keys = gtk::EventControllerKey::new();
        {
            let app = self.clone();
            let ta_rev = typeahead_revealer.clone();
            let ta_group = typeahead_group.clone();
            let dismissed = typeahead_dismissed.clone();
            let filters_btn = filters_btn.clone();
            let entry = entry.clone();
            let list = list.clone();
            keys.connect_key_pressed(move |_, key, _, _| {
                if (key == gdk::Key::Tab || key == gdk::Key::Return)
                    && ta_rev.reveals_child()
                    && let Some(g) = ta_group.borrow().clone()
                    && let Some(first) = g.items.first()
                {
                    let (next, _) = apply_suggestion(&entry.text(), &g, first);
                    entry.set_text(&next);
                    entry.set_position(-1);
                    ta_rev.set_reveal_child(false);
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::Escape {
                    if ta_rev.reveals_child() {
                        dismissed.set(true);
                        ta_rev.set_reveal_child(false);
                        return glib::Propagation::Stop;
                    }
                    if filters_btn.is_active() {
                        filters_btn.set_active(false);
                        return glib::Propagation::Stop;
                    }
                    app.close_search();
                    return glib::Propagation::Stop;
                }
                dismissed.set(false);
                if !filters_btn.is_active() && !ta_rev.reveals_child() {
                    let count = app
                        .search
                        .borrow()
                        .as_ref()
                        .map_or(0, |v| v.hits.borrow().len());
                    if count > 0 {
                        if key == gdk::Key::Down || key == gdk::Key::Up {
                            let cur = list.selected_row().map_or(-1, |r| r.index());
                            let next = if key == gdk::Key::Down {
                                if cur < 0 || (cur + 1) as usize >= count {
                                    0
                                } else {
                                    cur + 1
                                }
                            } else if cur <= 0 {
                                (count - 1) as i32
                            } else {
                                cur - 1
                            };
                            if let Some(row) = list.row_at_index(next) {
                                list.select_row(Some(&row));
                            }
                            return glib::Propagation::Stop;
                        }
                        if key == gdk::Key::Return
                            && let Some(row) = list.selected_row().or_else(|| list.row_at_index(0))
                        {
                            row.emit_by_name::<()>("activate", &[]);
                            return glib::Propagation::Stop;
                        }
                    }
                }
                glib::Propagation::Proceed
            });
        }
        popover.add_controller(keys);

        {
            let app = self.clone();
            popover.connect_closed(move |p| {
                let is_same = app
                    .search
                    .borrow()
                    .as_ref()
                    .is_some_and(|v| v.popover == *p);
                if is_same && let Some(view) = app.search.borrow_mut().take() {
                    view.popover.unparent();
                }
            });
        }

        *self.search.borrow_mut() = Some(SearchView {
            popover: popover.clone(),
            scope: scope.clone(),
            request_id: Cell::new(0),
            hits: RefCell::new(Vec::new()),
            history: RefCell::new(Vec::new()),
            history_section,
            history_list,
            empty_box,
            results_box,
            list,
            status,
            did_you_mean_bar,
            did_you_mean_btn,
            did_you_mean_query,
            load_more,
            next_offset: Cell::new(None),
            render_history,
        });

        if let Some((epoch, token)) = epoch_token {
            self.worker.send(Command::LoadSearchHistory {
                epoch,
                token,
                scope: SearchScope::All,
                space_id: None,
            });
        }

        popover.popup();
        entry.grab_focus();
    }

    pub(super) fn on_search_history_loaded(&self, result: Result<SearchHistoryPage, String>) {
        let Ok(page) = result else {
            return;
        };
        if let Some(view) = self.search.borrow().as_ref() {
            *view.history.borrow_mut() = page.items;
            (view.render_history)();
        }
    }

    pub(super) fn on_search_history_recorded(&self, result: Result<SearchHistoryItem, String>) {
        let Ok(saved) = result else {
            return;
        };
        if let Some(view) = self.search.borrow().as_ref() {
            let mut list = view.history.borrow_mut();
            list.retain(|item| item.id != saved.id);
            list.insert(0, saved);
            list.truncate(12);
            drop(list);
            (view.render_history)();
        }
    }

    pub(super) fn on_search_completed(
        &self,
        request: u64,
        append: bool,
        result: Result<SearchPage, String>,
    ) {
        let borrow = self.search.borrow();
        let Some(view) = borrow.as_ref() else {
            return;
        };
        if view.request_id.get() != request {
            return;
        }
        match result {
            Err(err) => {
                view.status.set_text(&err);
                view.status.set_visible(true);
                view.load_more.set_visible(false);
            }
            Ok(page) => {
                if let Some(suggestion) = page.did_you_mean {
                    let display = if suggestion.corrections.len() == 1 {
                        suggestion.corrections[0].to.clone()
                    } else {
                        suggestion.query.clone()
                    };
                    view.did_you_mean_btn.set_label(&display);
                    *view.did_you_mean_query.borrow_mut() = Some(suggestion.query);
                    view.did_you_mean_bar.set_visible(true);
                } else {
                    *view.did_you_mean_query.borrow_mut() = None;
                    view.did_you_mean_bar.set_visible(false);
                }
                if !append {
                    while let Some(child) = view.list.first_child() {
                        view.list.remove(&child);
                    }
                    view.hits.borrow_mut().clear();
                }
                for hit in page.results {
                    let row_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
                    row_box.set_margin_top(9);
                    row_box.set_margin_bottom(9);
                    row_box.set_margin_start(12);
                    row_box.set_margin_end(12);

                    let current_space_id = if view.scope.get() == SearchScope::Space {
                        let st = self.state.borrow();
                        if st.direct.is_some() {
                            None
                        } else {
                            st.detail.as_ref().map(|d| d.space.id.clone())
                        }
                    } else {
                        None
                    };
                    let loc = hit.location_label_for(current_space_id.as_deref());

                    let meta_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                    let author_lbl = label(&hit.message.author.name, &["search-hit-author"]);
                    meta_row.append(&author_lbl);
                    let loc_lbl = label(&format!("in {loc}"), &["dim"]);
                    meta_row.append(&loc_lbl);
                    if let Some(badge) = hit.match_badge() {
                        let badge_lbl = label(&badge, &["search-hit-badge"]);
                        badge_lbl.set_valign(gtk::Align::Center);
                        meta_row.append(&badge_lbl);
                    }
                    let date_spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    date_spacer.set_hexpand(true);
                    meta_row.append(&date_spacer);
                    let date_str = format_hit_date(&hit.message.created_at);
                    if !date_str.is_empty() {
                        meta_row.append(&label(&date_str, &["dim", "search-hit-date"]));
                    }
                    row_box.append(&meta_row);

                    let (main_snippet, subtle_filename) = hit.display_snippet();
                    if !main_snippet.is_empty() {
                        let body = label(&main_snippet, &[]);
                        body.set_halign(gtk::Align::Start);
                        body.set_xalign(0.0);
                        body.set_wrap(true);
                        body.set_max_width_chars(78);
                        row_box.append(&body);
                    }

                    if let Some(thumb) = hit.thumbnail() {
                        let frame = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                        frame.set_halign(gtk::Align::Start);
                        frame.set_overflow(gtk::Overflow::Hidden);
                        frame.add_css_class("search-hit-thumb");
                        if thumb.emoji {
                            frame.add_css_class("search-hit-thumb-emoji");
                        }
                        if thumb.matched {
                            frame.add_css_class("matched");
                        }
                        let picture = gtk::Picture::new();
                        picture.set_content_fit(gtk::ContentFit::Cover);
                        picture.set_can_shrink(true);
                        let (tw, th) = if thumb.emoji { (44, 44) } else { (84, 64) };
                        picture.set_size_request(tw, th);
                        self.images.media.bind(&picture, &thumb.key, &thumb.url);
                        frame.append(&picture);
                        row_box.append(&frame);
                    }

                    let file_atts: Vec<_> = hit
                        .message
                        .content
                        .attachments
                        .iter()
                        .filter(|a| matches!(a.kind, AttachmentKind::File | AttachmentKind::Audio))
                        .take(3)
                        .collect();
                    if !file_atts.is_empty() {
                        let files_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                        for att in file_atts {
                            let text = if att.voice {
                                "Voice message"
                            } else {
                                att.name.as_str()
                            };
                            files_row.append(&label(text, &["search-hit-file"]));
                        }
                        row_box.append(&files_row);
                    }

                    if let Some(fname) = subtle_filename {
                        let fname_lbl = label(&fname, &["dim", "search-hit-filename"]);
                        fname_lbl.set_halign(gtk::Align::Start);
                        row_box.append(&fname_lbl);
                    }

                    view.list.append(&row_box);
                    view.hits.borrow_mut().push(hit);
                }
                let count = view.hits.borrow().len();
                if count == 0 {
                    view.status
                        .set_text("No matches. Try different words or clear a filter.");
                    view.status.set_visible(true);
                } else {
                    view.status.set_visible(false);
                    if !append && let Some(first) = view.list.row_at_index(0) {
                        view.list.select_row(Some(&first));
                    }
                }
                view.next_offset.set(page.next_offset);
                view.load_more.set_visible(page.has_more);
                let _ = (
                    &view.empty_box,
                    &view.results_box,
                    &view.history_section,
                    &view.history_list,
                );
            }
        }
    }
}
