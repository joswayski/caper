//! The member list, as on the egui desktop: "Members" with the count, a
//! search, then Online, Offline and Status unavailable sections. A private
//! channel's readers lead in their own group ("In #name"), then "Others in
//! this space". A row opens the person's profile card. A child of `app`.
//!
//! A large space lists one page at a time (`caper_client::member_pages`):
//! the list's end (or "Show more members") loads the next, search asks the
//! server once typing pauses ("Searching…" until it answers), and loaded
//! members past those watched live list under "More members".

use super::{App, State};
use crate::images::{Avatar, AvatarView};
use crate::ui::label;
use caper_client::member_pages::{self, MemberPages};
use caper_client::model::{Member, MemberPage, SpaceDetail};
use caper_client::notifications::Status;
use caper_client::worker::AccountOperation;
use gtk::prelude::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// The sections, in order; members past the watched ones have no status.
const SECTIONS: [&str; 4] = [
    "Online",
    "Offline",
    "Status unavailable",
    member_pages::MORE_MEMBERS,
];
const UNWATCHED: usize = 3;

/// What the list shows, row by row, so a render changes only the rows that
/// differ: a status change updates its member's dot and moves that row to
/// its new section, and every other member row keeps its widgets.
#[derive(Default)]
pub(super) struct Shown {
    entries: Vec<Entry>,
    /// Each entry's row, and a member row's widgets that show their status.
    rows: Vec<(gtk::ListBoxRow, Option<Presence>)>,
}

/// One row of the list and everything it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Entry {
    /// An empty list's note: no members, none matching, or "Searching…".
    Note(&'static str),
    /// A private channel's group heading and its count; the first is louder.
    Group {
        title: String,
        count: usize,
        first: bool,
    },
    /// A section's heading and its count.
    Section {
        title: &'static str,
        count: usize,
    },
    Member(MemberEntry),
    /// A large space's "Show more members", and whether a page loads.
    More(bool),
}

/// A member's row.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MemberEntry {
    member: Member,
    /// Their highest colored role's color.
    color: Option<u32>,
    /// Whether their picture had loaded: a picture arriving rebuilds the
    /// row, which otherwise kept the mascot or initial it first showed.
    picture: bool,
    /// Listed under "Others in this space".
    quiet: bool,
    /// Their status ("unknown" when none came), `None` for a member nothing
    /// watches: no presence dot.
    status: Option<String>,
    /// Their place in `SECTIONS`.
    section: usize,
}

impl MemberEntry {
    /// Whether a row built for `self` shows `next` once `Presence::show`
    /// gives it `next`'s status.
    fn same_but_status(&self, next: &Self) -> bool {
        self.member == next.member
            && self.color == next.color
            && self.picture == next.picture
            && self.quiet == next.quiet
            && self.status.is_some() == next.status.is_some()
    }
}

/// The widgets of a member's row that show their status.
struct Presence {
    line: gtk::Box,
    name: gtk::Label,
    view: AvatarView,
    /// Over the dot while they have Do Not Disturb on.
    moon: gtk::Box,
}

impl Presence {
    /// Shows `member`'s status: the dot (or Do Not Disturb's moon), and an
    /// offline member's quieter row.
    fn show(&self, member: &MemberEntry) {
        if let Some(status) = &member.status {
            self.view.set_presence(status);
        }
        self.moon
            .set_visible(member.status.as_deref() == Some("dnd"));
        let offline = member.section == 1;
        let quiet = member.quiet || offline;
        for (widget, class, on) in [
            (self.line.upcast_ref::<gtk::Widget>(), "offline", offline),
            (self.name.upcast_ref(), "member-name-quiet", quiet),
            (self.name.upcast_ref(), "member-name", !quiet),
        ] {
            if on {
                widget.add_css_class(class);
            } else {
                widget.remove_css_class(class);
            }
        }
    }
}

/// The list's rows: `note` when no group has members, then each group's
/// heading (when there are two), its sections' headings with their members,
/// and a large space's "Show more members".
fn entries(
    groups: Vec<(String, Vec<MemberEntry>)>,
    note: &'static str,
    more: Option<bool>,
) -> Vec<Entry> {
    let mut entries = Vec::new();
    if groups.iter().all(|(_, members)| members.is_empty()) {
        entries.push(Entry::Note(note));
    }
    let grouped = groups.len() > 1;
    for (index, (title, mut members)) in groups.into_iter().enumerate() {
        if members.is_empty() {
            continue;
        }
        if grouped {
            entries.push(Entry::Group {
                title,
                count: members.len(),
                first: index == 0,
            });
        }
        let mut counts = [0; SECTIONS.len()];
        for member in &mut members {
            counts[member.section] += 1;
            member.quiet = grouped && index == 1;
        }
        // Stable: each section keeps the list's order.
        members.sort_by_key(|member| member.section);
        let mut section = None;
        for member in members {
            if section != Some(member.section) {
                section = Some(member.section);
                entries.push(Entry::Section {
                    title: SECTIONS[member.section],
                    count: counts[member.section],
                });
            }
            entries.push(Entry::Member(member));
        }
    }
    if let Some(loading) = more {
        entries.push(Entry::More(loading));
    }
    entries
}

/// How the rows shown for `old` serve `new`: for each new entry, the old
/// row that shows it (a member's perhaps with another status) and whether
/// that row stays where it is, or `None` for a new row. The rows that stay
/// are the most already in order, so a member whose section changed moves
/// alone.
fn plan(old: &[Entry], new: &[Entry]) -> Vec<Option<(usize, bool)>> {
    let mut members = HashMap::new();
    let mut others = Vec::new();
    for (index, entry) in old.iter().enumerate() {
        match entry {
            Entry::Member(member) => {
                members.entry(member.member.id.as_str()).or_insert(index);
            }
            _ => others.push(index),
        }
    }
    let mut taken = vec![false; old.len()];
    let mut reused = Vec::with_capacity(new.len());
    for entry in new {
        let found = match entry {
            Entry::Member(member) => members
                .get(member.member.id.as_str())
                .copied()
                .filter(|&index| {
                    matches!(&old[index], Entry::Member(shown) if shown.same_but_status(member))
                }),
            _ => others
                .iter()
                .copied()
                .find(|&index| !taken[index] && old[index] == *entry),
        }
        .filter(|&index| !taken[index]);
        if let Some(index) = found {
            taken[index] = true;
        }
        reused.push(found);
    }
    let order: Vec<usize> = reused.iter().flatten().copied().collect();
    let mut stays = increasing(&order).into_iter();
    reused
        .into_iter()
        .map(|found| found.map(|index| (index, stays.next().unwrap_or(false))))
        .collect()
}

/// Shows `next` in `list`, which shows `shown`: rows whose entry is
/// unchanged stay, a member's row whose status alone changed is updated and
/// moved to its place, and `build` makes the rest.
fn apply(
    list: &gtk::ListBox,
    shown: Shown,
    next: Vec<Entry>,
    mut build: impl FnMut(&Entry) -> (gtk::ListBoxRow, Option<Presence>),
) -> Shown {
    let plan = plan(&shown.entries, &next);
    // Rows leaving or moving come out first, so the rest are in order.
    let mut stays = vec![false; shown.rows.len()];
    for &(index, stay) in plan.iter().flatten() {
        stays[index] = stay;
    }
    let mut focused = None;
    for ((row, _), stay) in shown.rows.iter().zip(stays) {
        if !stay && row.parent().as_ref() == Some(list.upcast_ref()) {
            if row.is_focus() {
                focused = Some(row.clone());
            }
            list.remove(row);
        }
    }
    let mut old: Vec<_> = shown.rows.into_iter().map(Some).collect();
    let mut rows = Vec::with_capacity(next.len());
    for (position, (entry, plan)) in next.iter().zip(plan).enumerate() {
        let kept = plan.and_then(|(index, stay)| Some((index, stay, old[index].take()?)));
        let row = match kept {
            Some((index, stay, (row, presence))) => {
                if let (Entry::Member(member), Some(presence)) = (entry, &presence)
                    && shown.entries[index] != *entry
                {
                    presence.show(member);
                }
                if !stay {
                    list.insert(&row, position as i32);
                }
                (row, presence)
            }
            None => {
                let built = build(entry);
                list.insert(&built.0, position as i32);
                built
            }
        };
        rows.push(row);
    }
    // Rows still there from before `Shown` was last reset.
    while let Some(row) = list.row_at_index(rows.len() as i32) {
        list.remove(&row);
    }
    // A focused row that moved keeps the focus.
    if let Some(row) = focused.filter(|row| row.parent().as_ref() == Some(list.upcast_ref())) {
        row.grab_focus();
    }
    Shown {
        entries: next,
        rows,
    }
}

/// Which of `values` make up a longest increasing run of them, not
/// necessarily adjacent.
fn increasing(values: &[usize]) -> Vec<bool> {
    // `ends[n]`: the index of the least value ending a run of length n + 1.
    let mut ends: Vec<usize> = Vec::new();
    let mut before = vec![None; values.len()];
    for (index, &value) in values.iter().enumerate() {
        let length = ends.partition_point(|&end| values[end] < value);
        before[index] = length.checked_sub(1).map(|previous| ends[previous]);
        if length == ends.len() {
            ends.push(index);
        } else {
            ends[length] = index;
        }
    }
    let mut run = vec![false; values.len()];
    let mut at = ends.last().copied();
    while let Some(index) = at {
        run[index] = true;
        at = before[index];
    }
    run
}

/// A status's section: online (or idle, or Do Not Disturb), offline, or unknown.
fn section(status: Option<&str>) -> usize {
    match status {
        Some("online" | "idle" | "dnd") => 0,
        Some("offline") => 1,
        _ => 2,
    }
}

/// Your own row's status: what you `chosen` in the status menu, as the
/// account bar shows it, rather than the `server`'s, which follows only once
/// its snapshot echoes the choice. Online keeps the server's, but a
/// connected you is never offline or under the moon you just left.
fn own_status(chosen: Status, server: Option<&str>) -> Option<&str> {
    match chosen {
        Status::Invisible => Some("offline"),
        Status::DoNotDisturb => Some("dnd"),
        Status::Idle => Some("idle"),
        Status::Online => match server {
            Some("offline" | "dnd") => Some("online"),
            server => server,
        },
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
        // Your own row follows your status choice at once, once your
        // settings loaded.
        let me = state.account.as_ref().map(|account| account.id.as_str());
        let notifications = &state.settings.notifications;
        let chosen = notifications
            .ready()
            .then(|| notifications.status(chrono::Utc::now()));
        // The first page's status comes with the space; later pages' from
        // their own subscriptions, while there is room for them.
        let status = |member: &Member| -> Option<Option<&str>> {
            let seen = match pages {
                Some(pages) if !first.contains(member.id.as_str()) => watched
                    .contains(member.id.as_str())
                    .then(|| pages.statuses.get(&member.id)),
                _ => Some(state.presence.get(&member.id)),
            };
            seen.map(|status| {
                let status = status.map(String::as_str);
                match chosen.filter(|_| Some(member.id.as_str()) == me) {
                    Some(chosen) => own_status(chosen, status),
                    None => status,
                }
            })
        };
        let role_colors = detail.member_color_map();
        let sectioned = |members: Vec<&Member>| -> Vec<MemberEntry> {
            members
                .into_iter()
                .map(|member| {
                    let seen = status(member);
                    MemberEntry {
                        member: member.clone(),
                        color: SpaceDetail::member_color_with(&role_colors, member),
                        picture: self.images.picture_ready(&Avatar::new(
                            &member.display_name,
                            member.avatar_id,
                            &member.avatar_asset,
                            &member.avatar_url,
                        )),
                        quiet: false,
                        status: seen.map(|status| status.unwrap_or("unknown").to_owned()),
                        section: seen.map_or(UNWATCHED, section),
                    }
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
        let note = if searching {
            member_pages::SEARCHING
        } else if query.is_empty() {
            "No members to show."
        } else {
            "No members match your search."
        };
        let more = pages
            .filter(|pages| pages.next.is_some() && query.is_empty())
            .map(|pages| pages.loading);
        let next = entries(groups, note, more);
        if self.members_shown.borrow().entries == next {
            return;
        }
        let shown = std::mem::take(&mut *self.members_shown.borrow_mut());
        let shown = apply(&ui.members, shown, next, |entry| self.entry_row(entry));
        *self.members_shown.borrow_mut() = shown;
    }

    /// A new row showing `entry`, and a member row's status widgets.
    fn entry_row(self: &Rc<Self>, entry: &Entry) -> (gtk::ListBoxRow, Option<Presence>) {
        match entry {
            Entry::Note(note) => {
                let note = label(note, &["muted", "small", "members-empty"]);
                let row = gtk::ListBoxRow::new();
                row.set_child(Some(&note));
                row.set_activatable(false);
                (row, None)
            }
            Entry::Group {
                title,
                count,
                first,
            } => {
                let heading = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                heading.add_css_class("member-group");
                heading.append(&label(
                    title,
                    &[if *first {
                        "member-heading"
                    } else {
                        "member-heading-quiet"
                    }],
                ));
                heading.append(&label(&count.to_string(), &["muted", "small"]));
                (heading_row(&heading, title, *count), None)
            }
            Entry::Section { title, count } => {
                let heading = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                heading.add_css_class("member-section");
                heading.append(&label(title, &["member-heading-quiet"]));
                heading.append(&label(&count.to_string(), &["muted", "small"]));
                (heading_row(&heading, title, *count), None)
            }
            Entry::Member(member) => {
                let (row, presence) = self.member_row(member);
                (row, Some(presence))
            }
            Entry::More(loading) => (self.show_more_row(*loading), None),
        }
    }

    /// A member's row, its status shown by its `Presence`.
    fn member_row(&self, entry: &MemberEntry) -> (gtk::ListBoxRow, Presence) {
        let member = &entry.member;
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        line.add_css_class("member");
        let view = AvatarView::new(30, entry.status.is_some());
        view.set(
            &self.images,
            &Avatar::new(
                &member.display_name,
                member.avatar_id,
                &member.avatar_asset,
                &member.avatar_url,
            ),
        );
        // Centred, so the highlight keeps 8px above and below it.
        view.root.set_valign(gtk::Align::Center);
        line.append(&view.root);
        let name = label(&member.display_name, &[]);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.set_hexpand(true);
        if let Some(color) = entry.color {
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
        let moon = self.images.moon_badge();
        view.root.add_overlay(&moon);
        let presence = Presence {
            line,
            name,
            view,
            moon,
        };
        presence.show(entry);
        (row, presence)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A watched member with `status`, or one nothing watches.
    fn member(id: &str, status: Option<&str>) -> MemberEntry {
        let status = status.map(str::to_owned);
        MemberEntry {
            member: Member {
                admin: false,
                id: id.to_owned(),
                avatar_id: None,
                avatar_asset: None,
                avatar_url: None,
                username: id.to_owned(),
                display_name: id.to_uppercase(),
                owner: false,
                role_ids: Vec::new(),
            },
            color: None,
            picture: false,
            quiet: false,
            section: status
                .as_ref()
                .map_or(UNWATCHED, |status| section(Some(status.as_str()))),
            status,
        }
    }

    fn one(members: Vec<MemberEntry>) -> Vec<Entry> {
        entries(vec![(String::new(), members)], "No members to show.", None)
    }

    /// What `entries` shows, as `Heading, count` and member ids.
    fn shape(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|entry| match entry {
                Entry::Note(note) => (*note).to_owned(),
                Entry::Group { title, count, .. } => format!("{title}, {count}"),
                Entry::Section { title, count } => format!("{title}, {count}"),
                Entry::Member(member) => member.member.id.clone(),
                Entry::More(loading) => format!("More {loading}"),
            })
            .collect()
    }

    #[test]
    fn sections_keep_the_lists_order_and_count_their_members() {
        let shown = entries(
            vec![(
                String::new(),
                vec![
                    member("a", Some("online")),
                    member("b", Some("offline")),
                    member("c", Some("idle")),
                    member("d", Some("unknown")),
                    member("e", None),
                ],
            )],
            "No members to show.",
            Some(false),
        );
        assert_eq!(
            shape(&shown),
            [
                "Online, 2",
                "a",
                "c",
                "Offline, 1",
                "b",
                "Status unavailable, 1",
                "d",
                "More members, 1",
                "e",
                "More false",
            ]
        );
        assert_eq!(shape(&one(Vec::new())), ["No members to show."]);
    }

    #[test]
    fn a_private_channels_others_are_quiet() {
        let shown = entries(
            vec![
                ("In #team".to_owned(), vec![member("a", Some("online"))]),
                (
                    "Others in this space".to_owned(),
                    vec![member("b", Some("offline"))],
                ),
            ],
            "No members to show.",
            None,
        );
        assert_eq!(
            shape(&shown),
            [
                "In #team, 1",
                "Online, 1",
                "a",
                "Others in this space, 1",
                "Offline, 1",
                "b"
            ]
        );
        let quiet: Vec<bool> = shown
            .iter()
            .filter_map(|entry| match entry {
                Entry::Member(member) => Some(member.quiet),
                _ => None,
            })
            .collect();
        assert_eq!(quiet, [false, true]);
        assert!(matches!(shown[0], Entry::Group { first: true, .. }));
        assert!(matches!(shown[3], Entry::Group { first: false, .. }));
    }

    #[test]
    fn going_offline_keeps_every_member_row_and_moves_one() {
        let old = one(vec![
            member("a", Some("online")),
            member("b", Some("online")),
            member("c", Some("offline")),
        ]);
        let new = one(vec![
            member("a", Some("offline")),
            member("b", Some("online")),
            member("c", Some("offline")),
        ]);
        assert_eq!(shape(&new), ["Online, 1", "b", "Offline, 2", "a", "c"]);
        let plan = plan(&old, &new);
        // Both headings' counts changed: new rows. Every member keeps its row.
        assert_eq!(plan[0], None);
        assert_eq!(plan[2], None);
        let kept: Vec<usize> = [1, 3, 4].map(|at| plan[at].unwrap().0).into();
        assert_eq!(kept, [2, 1, 4]);
        // One row moves past the other; the third stays.
        let moved = [1, 3, 4].iter().filter(|&&at| !plan[at].unwrap().1).count();
        assert_eq!(moved, 1);
        assert_eq!(plan[4], Some((4, true)));
    }

    #[test]
    fn rows_are_built_again_when_more_than_their_status_changed() {
        let old = one(vec![
            member("a", Some("online")),
            member("b", Some("offline")),
        ]);
        let mut renamed = member("a", Some("online"));
        renamed.member.display_name = "Ada".to_owned();
        // Its picture loaded; and `b` left the watched members: no dot.
        renamed.picture = true;
        let new = one(vec![renamed, member("b", None)]);
        let plan = plan(&old, &new);
        assert_eq!(shape(&new), ["Online, 1", "a", "More members, 1", "b"]);
        assert_eq!(plan, [Some((0, true)), None, None, None]);
    }

    #[test]
    fn your_row_shows_your_chosen_status_before_the_server_echoes_it() {
        assert_eq!(
            own_status(Status::Invisible, Some("online")),
            Some("offline")
        );
        assert_eq!(section(own_status(Status::Invisible, Some("online"))), 1);
        assert_eq!(
            own_status(Status::DoNotDisturb, Some("online")),
            Some("dnd")
        );
        assert_eq!(own_status(Status::Idle, Some("online")), Some("idle"));
        // Online keeps the server's, unless it still shows the last choice.
        assert_eq!(own_status(Status::Online, Some("idle")), Some("idle"));
        assert_eq!(own_status(Status::Online, Some("offline")), Some("online"));
        assert_eq!(own_status(Status::Online, Some("dnd")), Some("online"));
        assert_eq!(own_status(Status::Online, None), None);
    }

    #[test]
    fn a_member_listed_twice_gets_a_row_for_each() {
        let old = one(vec![member("a", Some("online"))]);
        let new = one(vec![
            member("a", Some("online")),
            member("a", Some("online")),
        ]);
        let plan = plan(&old, &new);
        assert_eq!(plan, [None, Some((1, true)), None]);
    }
}
