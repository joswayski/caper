//! Hybrid/multimodal search window (Ctrl+F): search messages, photos, voice
//! transcripts, and files across the current space, DMs, or all spaces.

use super::App;
use crate::ui::label;
use caper_client::search::{SearchHit, SearchPage, SearchQuery, SearchScope, SearchSort};
use caper_client::worker::Command;
use gtk::{gdk, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

const HAS_CHIPS: &[(&str, &str)] = &[
    ("image", "Image"),
    ("voice", "Voice"),
    ("video", "Video"),
    ("emoji", "Emoji"),
    ("file", "File"),
    ("link", "Link"),
    ("pin", "Pinned"),
];

pub(super) struct SearchView {
    window: gtk::Window,
    request_id: Cell<u64>,
    hits: RefCell<Vec<SearchHit>>,
    list: gtk::ListBox,
    status: gtk::Label,
    load_more: gtk::Button,
    next_offset: Cell<Option<usize>>,
    run_query: Rc<dyn Fn(bool)>,
}

impl App {
    pub(super) fn close_search(&self) {
        if let Some(view) = self.search.borrow_mut().take() {
            view.window.destroy();
        }
    }

    pub(super) fn open_search(self: &Rc<Self>) {
        if self.search.borrow().is_some() {
            return self.close_search();
        }
        let state = self.state.borrow();
        let current_space = if state.direct.is_some() {
            None
        } else {
            state
                .detail
                .as_ref()
                .map(|d| (d.space.id.clone(), d.space.name.clone()))
        };
        let current_channel_id = state.direct.clone().or_else(|| state.channel.clone());
        drop(state);

        let scope = Rc::new(Cell::new(SearchScope::All));
        let sort = Rc::new(Cell::new(SearchSort::Relevant));
        let sort_touched = Rc::new(Cell::new(false));
        let has_tags: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let debounce_source: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));

        let window = gtk::Window::builder()
            .transient_for(&self.ui.window)
            .modal(true)
            .decorated(false)
            .default_width(640)
            .default_height(560)
            .title("Search")
            .build();
        window.add_css_class("quick-switcher");

        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.set_margin_top(12);
        root.set_margin_bottom(12);
        root.set_margin_start(12);
        root.set_margin_end(12);

        let entry = gtk::SearchEntry::new();
        entry.set_placeholder_text(Some(
            "Search everywhere — words, photos, videos, voice notes, emoji — or from:@user, in:#channel, in:dms, has:emoji",
        ));
        entry.set_hexpand(true);
        root.append(&entry);

        // Optional narrow pills (off by default = global search biased to current space/DM) + sort
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let scope_box = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let mut scope_buttons: Vec<(SearchScope, gtk::ToggleButton)> = Vec::new();
        if let Some((_, ref space_name)) = current_space {
            let btn = gtk::ToggleButton::with_label(&format!("Only in {space_name}"));
            scope_box.append(&btn);
            scope_buttons.push((SearchScope::Space, btn));
        }
        let dm_btn = gtk::ToggleButton::with_label("DMs");
        scope_box.append(&dm_btn);
        scope_buttons.push((SearchScope::Direct, dm_btn));
        controls.append(&scope_box);

        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        controls.append(&spacer);

        let sort_box = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let mut sort_buttons: Vec<(SearchSort, gtk::ToggleButton)> = Vec::new();
        for (mode, title) in [
            (SearchSort::Relevant, "Relevant"),
            (SearchSort::Newest, "Newest"),
            (SearchSort::Oldest, "Oldest"),
        ] {
            let btn = gtk::ToggleButton::with_label(title);
            btn.set_active(mode == SearchSort::Relevant);
            sort_box.append(&btn);
            sort_buttons.push((mode, btn));
        }
        controls.append(&sort_box);
        root.append(&controls);

        // Quick `has:` filter pills
        let pills = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let mut has_buttons: Vec<(String, gtk::ToggleButton)> = Vec::new();
        for &(tag, title) in HAS_CHIPS {
            let btn = gtk::ToggleButton::with_label(title);
            pills.append(&btn);
            has_buttons.push((tag.to_owned(), btn));
        }
        root.append(&pills);

        let status = label("Type to search or pick a filter.", &["dim"]);
        status.set_halign(gtk::Align::Start);
        root.append(&status);

        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::Single);
        let scroller = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .hexpand(true)
            .child(&list)
            .build();
        root.append(&scroller);

        let load_more = gtk::Button::with_label("Load more");
        load_more.set_visible(false);
        root.append(&load_more);

        window.set_child(Some(&root));

        let app_for_run = self.clone();
        let entry_for_run = entry.clone();
        let scope_for_run = scope.clone();
        let sort_for_run = sort.clone();
        let sort_touched_for_run = sort_touched.clone();
        let has_for_run = has_tags.clone();
        let space_id_for_run = current_space.as_ref().map(|(id, _)| id.clone());
        let channel_id_for_run = current_channel_id;
        let status_for_run = status.clone();
        let list_for_run = list.clone();
        let load_more_for_run = load_more.clone();

        let run_query: Rc<dyn Fn(bool)> = Rc::new(move |append: bool| {
            let text = entry_for_run.text().to_string();
            let active_has = has_for_run.borrow().clone();
            if text.trim().is_empty() && active_has.is_empty() {
                while let Some(child) = list_for_run.first_child() {
                    list_for_run.remove(&child);
                }
                load_more_for_run.set_visible(false);
                status_for_run.set_text("Type to search or pick a filter.");
                return;
            }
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

            let effective_sort = if sort_touched_for_run.get() {
                sort_for_run.get()
            } else if text.trim().is_empty() {
                SearchSort::Newest
            } else {
                SearchSort::Relevant
            };

            if !append {
                status_for_run.set_text("Searching…");
            }
            let current_scope = scope_for_run.get();
            let query = SearchQuery {
                q: text,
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
                has: active_has,
                sort: Some(effective_sort),
                limit: Some(25),
                offset: Some(offset),
                ..Default::default()
            };
            app_for_run.worker.send(Command::Search {
                epoch,
                request: next_req,
                token,
                query: Box::new(query),
                append,
            });
        });

        // Wire debounced typing
        {
            let run = run_query.clone();
            let deb = debounce_source.clone();
            entry.connect_search_changed(move |_| {
                if let Some(id) = deb.borrow_mut().take() {
                    id.remove();
                }
                let run_inner = run.clone();
                let deb_inner = deb.clone();
                let source = glib::timeout_add_local_once(Duration::from_millis(240), move || {
                    *deb_inner.borrow_mut() = None;
                    run_inner(false);
                });
                *deb.borrow_mut() = Some(source);
            });
        }

        // Optional narrow toggle buttons (unselecting returns to global search)
        let scope_buttons_rc = Rc::new(scope_buttons);
        for (target_scope, btn) in scope_buttons_rc.iter() {
            let s = *target_scope;
            let scope_cell = scope.clone();
            let all = scope_buttons_rc.clone();
            let run = run_query.clone();
            btn.connect_toggled(move |b| {
                if !b.is_active() {
                    if scope_cell.get() == s {
                        scope_cell.set(SearchScope::All);
                        run(false);
                    }
                    return;
                }
                if scope_cell.get() == s {
                    return;
                }
                scope_cell.set(s);
                for (other_s, other_btn) in all.iter() {
                    if *other_s != s && other_btn.is_active() {
                        other_btn.set_active(false);
                    }
                }
                run(false);
            });
        }

        // Sort buttons
        let sort_buttons_rc = Rc::new(sort_buttons);
        for (target_sort, btn) in sort_buttons_rc.iter() {
            let m = *target_sort;
            let sort_cell = sort.clone();
            let touched = sort_touched.clone();
            let all = sort_buttons_rc.clone();
            let run = run_query.clone();
            btn.connect_toggled(move |b| {
                if !b.is_active() {
                    if sort_cell.get() == m {
                        b.set_active(true);
                    }
                    return;
                }
                if sort_cell.get() == m && touched.get() {
                    return;
                }
                sort_cell.set(m);
                touched.set(true);
                for (other_m, other_btn) in all.iter() {
                    if *other_m != m && other_btn.is_active() {
                        other_btn.set_active(false);
                    }
                }
                run(false);
            });
        }

        // Has pills
        for (tag, btn) in has_buttons {
            let has_ref = has_tags.clone();
            let run = run_query.clone();
            btn.connect_toggled(move |b| {
                let mut tags = has_ref.borrow_mut();
                if b.is_active() {
                    if !tags.contains(&tag) {
                        tags.push(tag.clone());
                    }
                } else {
                    tags.retain(|t| t != &tag);
                }
                drop(tags);
                run(false);
            });
        }

        // Load more button
        {
            let run = run_query.clone();
            load_more.connect_clicked(move |_| run(true));
        }

        // Jump to message on row activation
        {
            let app = self.clone();
            list.connect_row_activated(move |_, row| {
                let idx = usize::try_from(row.index()).ok();
                let target = idx.and_then(|i| {
                    app.search
                        .borrow()
                        .as_ref()
                        .and_then(|v| v.hits.borrow().get(i).cloned())
                });
                if let Some(hit) = target {
                    app.close_search();
                    let (epoch, token) = {
                        let st = app.state.borrow();
                        let Some(token) = st.token.clone() else {
                            return;
                        };
                        (st.epoch, token)
                    };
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

        // Escape closes
        let keys = gtk::EventControllerKey::new();
        {
            let app = self.clone();
            keys.connect_key_pressed(move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    app.close_search();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
        }
        window.add_controller(keys);

        {
            let app = self.clone();
            window.connect_close_request(move |_| {
                app.search.borrow_mut().take();
                glib::Propagation::Proceed
            });
        }

        *self.search.borrow_mut() = Some(SearchView {
            window: window.clone(),
            request_id: Cell::new(0),
            hits: RefCell::new(Vec::new()),
            list,
            status,
            load_more,
            next_offset: Cell::new(None),
            run_query,
        });
        window.present();
        entry.grab_focus();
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
                view.status.set_text(&format!("Search failed: {err}"));
                view.load_more.set_visible(false);
            }
            Ok(page) => {
                if !append {
                    while let Some(child) = view.list.first_child() {
                        view.list.remove(&child);
                    }
                    view.hits.borrow_mut().clear();
                }
                for hit in page.results {
                    let row_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
                    row_box.set_margin_top(8);
                    row_box.set_margin_bottom(8);
                    row_box.set_margin_start(10);
                    row_box.set_margin_end(10);

                    let current_space_id = {
                        let st = self.state.borrow();
                        if st.direct.is_some() {
                            None
                        } else {
                            st.detail.as_ref().map(|d| d.space.id.clone())
                        }
                    };
                    let loc = hit.location_label_for(current_space_id.as_deref());

                    let meta_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                    meta_row.set_halign(gtk::Align::Start);
                    let author_lbl = label(&hit.message.author.name, &["search-hit-author"]);
                    meta_row.append(&author_lbl);
                    let loc_lbl = label(&format!("in {loc}"), &["dim"]);
                    meta_row.append(&loc_lbl);
                    if let Some(badge) = hit.match_badge() {
                        let badge_lbl = label(&badge, &["search-hit-badge"]);
                        badge_lbl.set_valign(gtk::Align::Center);
                        meta_row.append(&badge_lbl);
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
                        let (tw, th) = if thumb.emoji { (44, 44) } else { (112, 72) };
                        picture.set_size_request(tw, th);
                        self.images.media.bind(&picture, &thumb.key, &thumb.url);
                        frame.append(&picture);
                        row_box.append(&frame);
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
                    view.status.set_text("No matches.");
                } else {
                    view.status.set_text(&format!(
                        "{count} {}",
                        if count == 1 { "match" } else { "matches" }
                    ));
                }
                view.next_offset.set(page.next_offset);
                view.load_more.set_visible(page.has_more);
                let _ = &view.run_query;
            }
        }
    }
}
