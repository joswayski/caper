//! The member list, as on the egui desktop: "Members" with the count, a
//! search, then Online, Offline and Status unavailable sections. A private
//! channel's readers lead in their own group ("In #name"), then "Others in
//! this space". A row opens the person's profile card. A child of `app`.
//!
//! A large space lists one page at a time (`caper_client::member_pages`):
//! the list's end (or "Show more members") loads the next, search asks the
//! server once typing pauses ("Searching…" until it answers), and loaded
//! members past those watched live list under "More members".

use super::{App, State, clear_list};
use crate::images::{Avatar, AvatarView};
use crate::ui::label;
use caper_client::member_pages::{self, MemberPages};
use caper_client::model::{Member, MemberPage};
use caper_client::worker::AccountOperation;
use gtk::prelude::*;
use std::collections::HashSet;
use std::rc::Rc;

/// The sections, in order; members past the watched ones have no status.
const SECTIONS: [&str; 4] = [
    "Online",
    "Offline",
    "Status unavailable",
    member_pages::MORE_MEMBERS,
];
const UNWATCHED: usize = 3;

/// What the list shows, so it redraws only when this changes.
#[derive(Default, PartialEq, Eq)]
pub(super) struct Shown {
    groups: Vec<(String, Vec<(Member, usize)>)>,
    query: String,
    /// Which members' pictures had loaded: a picture arriving redraws the
    /// list, which otherwise kept the mascot or initial it first showed.
    pictures: Vec<bool>,
    /// A large space's search the server hasn't answered.
    searching: bool,
    /// A large space's "Show more members", and whether a page loads.
    more: Option<bool>,
    /// Each member's highest colored role's color, in the groups' order.
    colors: Vec<Option<u32>>,
}

/// A status's section: online (or idle), offline, or unknown.
fn section(status: Option<&String>) -> usize {
    match status.map(String::as_str) {
        Some("online" | "idle") => 0,
        Some("offline") => 1,
        _ => 2,
    }
}

/// Inputs that affect `render_members`; unchanged renders skip cloning and sorting.
#[derive(PartialEq, Eq)]
pub(super) struct RenderKey {
    layout: u64,
    members_revision: u64,
    query: String,
    active: bool,
    feedback_open: bool,
}

impl App {
    pub(super) fn render_members(self: &Rc<Self>) {
        let ui = &self.ui;
        let query = ui.member_search.text().to_string();
        let active = ui.members_toggle.is_active();
        {
            let state = self.state.borrow();
            let key = RenderKey {
                layout: state.layout,
                members_revision: state.members_revision,
                query,
                active,
                feedback_open: state.feedback_open,
            };
            if self.rendered_members.borrow().as_ref() == Some(&key) {
                return;
            }
            *self.rendered_members.borrow_mut() = Some(key);
        }
        self.sync_member_pages();
        let state = self.state.borrow();
        let detail = state
            .detail
            .as_ref()
            .filter(|detail| state.space.as_ref() == Some(&detail.space.id));
        let shown =
            state.direct.is_none() && detail.is_some_and(|detail| !detail.members.is_empty());
        ui.members_toggle.set_visible(shown);
        let Some(detail) = detail.filter(|_| shown) else {
            *self.members_shown.borrow_mut() = Shown::default();
            return;
        };
        ui.members_title.set_label("Members");
        ui.members_count
            .set_label(&member_pages::count(detail).to_string());
        // A closed list is built when it opens (the toggle renders), not on
        // every presence change while nobody can see it.
        if !active || state.feedback_open {
            return;
        }
        // Nor while the window is minimized or hidden: presence changes all
        // day there, and `room_resume` builds it on the way back.
        if !self.window_shown() {
            *self.rendered_members.borrow_mut() = None;
            return;
        }
        let query = ui.member_search.text().trim().to_lowercase();
        let pages = state.member_pages.as_ref();
        // A large space's search shows the server's answer, once it comes.
        let visible = member_pages::shown(detail, pages, &query);
        let searching = visible.is_none();
        let visible = visible.unwrap_or_default();
        let first: HashSet<&str> = detail.members.iter().map(|m| m.id.as_str()).collect();
        let watched = pages.map_or_else(Vec::new, |pages| pages.watched(&detail.members, &query));
        let watched: HashSet<&str> = watched.iter().map(String::as_str).collect();
        // The first page's status comes with the space; later pages' from
        // their own subscriptions, while there is room for them.
        let status = |member: &Member| -> Option<Option<&String>> {
            match pages {
                Some(pages) if !first.contains(member.id.as_str()) => watched
                    .contains(member.id.as_str())
                    .then(|| pages.statuses.get(&member.id)),
                _ => Some(state.presence.get(&member.id)),
            }
        };
        let sectioned = |members: Vec<&Member>| -> Vec<(Member, usize)> {
            members
                .into_iter()
                .map(|member| {
                    let at = status(member).map_or(UNWATCHED, section);
                    (member.clone(), at)
                })
                .collect()
        };
        let readers = state
            .channel
            .as_deref()
            .and_then(|channel| detail.channel_members.get(channel));
        let groups = match readers {
            Some(readers) => {
                let readers: HashSet<&str> = readers.iter().map(String::as_str).collect();
                let (inside, others): (Vec<&Member>, Vec<&Member>) = visible
                    .into_iter()
                    .partition(|member| readers.contains(member.id.as_str()));
                let name = detail
                    .channels
                    .iter()
                    .find(|channel| Some(&channel.id) == state.channel.as_ref())
                    .map_or_else(String::new, |channel| channel.name.clone());
                vec![
                    (format!("In #{name}"), sectioned(inside)),
                    ("Others in this space".to_owned(), sectioned(others)),
                ]
            }
            None => vec![(String::new(), sectioned(visible))],
        };
        let pictures = groups
            .iter()
            .flat_map(|(_, members)| members)
            .map(|(member, _)| {
                self.images.picture_ready(&Avatar::new(
                    &member.display_name,
                    member.avatar_id,
                    &member.avatar_asset,
                    &member.avatar_url,
                ))
            })
            .collect();
        let colors = groups
            .iter()
            .flat_map(|(_, members)| members)
            .map(|(member, _)| detail.member_color(member))
            .collect();
        let next = Shown {
            colors,
            groups,
            more: pages
                .filter(|pages| pages.next.is_some() && query.is_empty())
                .map(|pages| pages.loading),
            query,
            pictures,
            searching,
        };
        if *self.members_shown.borrow() == next {
            return;
        }
        clear_list(&ui.members);
        let empty = next.groups.iter().all(|(_, members)| members.is_empty());
        if empty {
            let note = label(
                if next.searching {
                    member_pages::SEARCHING
                } else if next.query.is_empty() {
                    "No members to show."
                } else {
                    "No members match your search."
                },
                &["muted", "small", "members-empty"],
            );
            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&note));
            row.set_activatable(false);
            ui.members.append(&row);
        }
        let grouped = next.groups.len() > 1;
        for (index, (title, members)) in next.groups.iter().enumerate() {
            if members.is_empty() {
                continue;
            }
            if grouped {
                let heading = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                heading.add_css_class("member-group");
                heading.append(&label(
                    title,
                    &[if index == 0 {
                        "member-heading"
                    } else {
                        "member-heading-quiet"
                    }],
                ));
                heading.append(&label(&members.len().to_string(), &["muted", "small"]));
                ui.members
                    .append(&heading_row(&heading, title, members.len()));
            }
            for (section, title) in SECTIONS.into_iter().enumerate() {
                let rows: Vec<&Member> = members
                    .iter()
                    .filter(|(_, at)| *at == section)
                    .map(|(member, _)| member)
                    .collect();
                if rows.is_empty() {
                    continue;
                }
                let heading = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                heading.add_css_class("member-section");
                heading.append(&label(title, &["member-heading-quiet"]));
                heading.append(&label(&rows.len().to_string(), &["muted", "small"]));
                ui.members.append(&heading_row(&heading, title, rows.len()));
                for member in rows {
                    let status =
                        status(member).map(|status| status.map_or("unknown", String::as_str));
                    ui.members.append(&self.member_row(
                        member,
                        detail.member_color(member),
                        status,
                        section == 1,
                        grouped && index == 1,
                    ));
                }
            }
        }
        if let Some(loading) = next.more {
            ui.members.append(&self.show_more_row(loading));
        }
        *self.members_shown.borrow_mut() = next;
    }

    /// `status` is `None` for a member nothing watches: no presence dot.
    fn member_row(
        self: &Rc<Self>,
        member: &Member,
        color: Option<u32>,
        status: Option<&str>,
        offline: bool,
        quiet: bool,
    ) -> gtk::ListBoxRow {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        line.add_css_class("member");
        if offline {
            line.add_css_class("offline");
        }
        let view = AvatarView::new(30, status.is_some());
        view.set(
            &self.images,
            &Avatar::new(
                &member.display_name,
                member.avatar_id,
                &member.avatar_asset,
                &member.avatar_url,
            ),
        );
        if let Some(status) = status {
            view.set_presence(status);
        }
        // Centred, so the highlight keeps 8px above and below it.
        view.root.set_valign(gtk::Align::Center);
        line.append(&view.root);
        let name = label(
            &member.display_name,
            if quiet || offline {
                &["member-name-quiet"]
            } else {
                &["member-name"]
            },
        );
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.set_hexpand(true);
        if let Some(color) = color {
            name.set_markup(&super::roles::colored(&member.display_name, color));
        }
        line.append(&name);
        if member.owner {
            line.append(&label("Owner", &["muted", "badge"]));
        }
        // As desktop: "Open profile for …", by click or by Enter (the
        // list's activation, `open_member`), the row's name its member id.
        let action = format!("Open profile for {}", member.display_name);
        line.set_tooltip_text(Some(&action));
        line.set_cursor_from_name(Some("pointer"));
        let row: gtk::ListBoxRow = super::named("GtkListBoxRow", &action);
        row.set_widget_name(&member.id);
        row.set_child(Some(&line));
        row
    }

    /// The end of a large space's list: "Show more members", for keyboards
    /// and screen readers (scrolling there loads it too).
    fn show_more_row(self: &Rc<Self>, loading: bool) -> gtk::ListBoxRow {
        let button = gtk::Button::with_label(if loading {
            member_pages::LOADING
        } else {
            member_pages::SHOW_MORE
        });
        button.add_css_class("member-more");
        button.set_sensitive(!loading);
        button.set_margin_top(6);
        button.set_margin_bottom(6);
        button.set_margin_start(8);
        button.set_margin_end(8);
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.load_more_members();
            }
        });
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&button));
        row.set_activatable(false);
        row
    }

    /// The Members list's activation: the member's profile, beside the row.
    pub(super) fn open_member(self: &Rc<Self>, row: &gtk::ListBoxRow) {
        if row.is_activatable() {
            self.open_profile(row.widget_name().to_string(), None, row.upcast_ref());
        }
    }

    /// Keeps a large space's pages with the open space, and the members
    /// watched by id with what the list shows.
    fn sync_member_pages(&self) {
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return;
        };
        let state = &mut *state;
        let detail = state.detail.as_ref().filter(|detail| {
            state.token.is_some() && state.space.as_ref() == Some(&detail.space.id)
        });
        MemberPages::follow(&mut state.member_pages, detail);
        let query = self.ui.member_search.text();
        let watch = match (&state.member_pages, detail) {
            (Some(pages), Some(detail)) => {
                Some((pages.space.clone(), pages.watched(&detail.members, &query)))
            }
            _ => None,
        }
        .filter(|(_, ids)| !ids.is_empty());
        if watch == state.member_watch {
            return;
        }
        let command = match (&watch, &state.member_watch) {
            (Some((space, ids)), _) => Some((space.clone(), ids.clone())),
            (None, Some((space, _))) => Some((space.clone(), Vec::new())),
            (None, None) => None,
        };
        if let Some((space, ids)) = command {
            self.worker
                .send(caper_client::worker::Command::WatchPresence { space, ids });
        }
        state.member_watch = watch;
    }

    /// The next page of a large space's members, unless one is loading,
    /// everyone loaded or a search shows instead.
    pub(super) fn load_more_members(self: &Rc<Self>) {
        {
            let Ok(mut state) = self.state.try_borrow_mut() else {
                return;
            };
            if !self.ui.member_search.text().trim().is_empty() {
                return;
            }
            let Some(pages) = state.member_pages.as_mut() else {
                return;
            };
            let space = pages.space.clone();
            let Some(after) = pages.load_more() else {
                return;
            };
            state.members_revision = state.members_revision.wrapping_add(1);
            self.account_op(
                &state,
                AccountOperation::LoadMemberPage {
                    space,
                    after: Some(after),
                    query: None,
                },
            );
        }
        self.render_members();
    }

    /// A large space's search, once typing pauses (`SEARCH_DELAY`).
    pub(super) fn schedule_member_search(self: &Rc<Self>) {
        if let Some(timer) = self.member_search_timer.take() {
            timer.remove();
        }
        if self
            .state
            .try_borrow()
            .map_or(true, |state| state.member_pages.is_none())
        {
            return;
        }
        let weak = Rc::downgrade(self);
        let timer = gtk::glib::timeout_add_local_once(member_pages::SEARCH_DELAY, move || {
            if let Some(app) = weak.upgrade() {
                app.member_search_timer.take();
                app.send_member_search();
            }
        });
        *self.member_search_timer.borrow_mut() = Some(timer);
    }

    fn send_member_search(self: &Rc<Self>) {
        {
            let Ok(mut state) = self.state.try_borrow_mut() else {
                return;
            };
            let query = self.ui.member_search.text();
            let Some(pages) = state.member_pages.as_mut() else {
                return;
            };
            let space = pages.space.clone();
            if let Some(key) = pages.search(&query) {
                state.members_revision = state.members_revision.wrapping_add(1);
                self.account_op(
                    &state,
                    AccountOperation::LoadMemberPage {
                        space,
                        after: None,
                        query: Some(key),
                    },
                );
            }
        }
        self.render_members();
    }

    /// A page or search asked for `space`'s member list answered.
    pub(super) fn member_page(
        &self,
        state: &mut State,
        space: &str,
        after: Option<String>,
        query: Option<String>,
        result: Result<MemberPage, String>,
    ) {
        let first = state
            .detail
            .as_ref()
            .filter(|detail| detail.space.id == space)
            .map_or(&[][..], |detail| detail.members.as_slice());
        let Some(pages) = state
            .member_pages
            .as_mut()
            .filter(|pages| pages.space == space)
        else {
            return;
        };
        match (query, after) {
            (Some(query), _) => {
                pages.search_answered(&query, result);
                state.members_revision = state.members_revision.wrapping_add(1);
            }
            (None, Some(after)) => {
                pages.page_loaded(first, &after, result);
                state.members_revision = state.members_revision.wrapping_add(1);
            }
            (None, None) => {}
        }
    }
}

/// A section's heading, named for assistive technologies ("Online, 3").
/// It stays focusable: a list whose first row can't take focus can't be
/// entered with Tab.
fn heading_row(heading: &gtk::Box, title: &str, count: usize) -> gtk::ListBoxRow {
    let row: gtk::ListBoxRow = super::named("GtkListBoxRow", &format!("{title}, {count}"));
    row.set_child(Some(heading));
    row.set_activatable(false);
    row
}
