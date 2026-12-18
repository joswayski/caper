//! Member search, as egui's: the member list's heading has Search members,
//! which opens a field under it. The list then shows only members whose
//! display name or username contains the trimmed query, ignoring case, or
//! "No members match your search." Clear and close, or Escape, empties
//! and closes it; it also closes when the space changes or the list hides.
use crate::composer::{Composer, LINE};
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::model::{Conversation, Presence};
use crate::overlay::Rect;
use crate::theme::*;
use crate::{App, EV_FOCUS, EV_SCREEN, EV_TEXT, TIMER_CARET, TIMER_LIVE, live};
use windows::Win32::Foundation::{LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

/// The field's row under the heading, which moves the list down.
pub const ROW_H: f32 = 44.0;
const FIELD_Y: f32 = HEADER_H + 6.0;
const FIELD_H: f32 = 32.0;
const BUTTON: f32 = 28.0;
pub const PLACEHOLDER: &str = "Search members";
pub const NO_MATCH: &str = "No members match your search.";
/// Show more members' height, inside a member row's.
pub const MORE_H: f32 = 32.0;
/// A large space's search, once typing pauses (`member_pages::SEARCH_DELAY`).
pub const TIMER_MEMBER_SEARCH: usize = 58;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    /// Search members in the heading, while the search is closed.
    Open,
    Field,
    Close,
}

pub struct MemberSearch {
    pub field: Composer,
    hover: Option<Part>,
    /// The space it was opened in.
    space: Option<String>,
}

/// Whether a member shows for `query`, as egui filters its roster.
pub fn matches(query: &str, name: &str, username: Option<&str>) -> bool {
    let query = query.trim().to_lowercase();
    name.to_lowercase().contains(&query)
        || username.is_some_and(|u| u.to_lowercase().contains(&query))
}

fn contains((x, y, w, h): Rect, px: f32, py: f32) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

/// One member row placed inside the members panel.
pub struct MemberRowItem {
    /// Index into `Conversation::members`.
    pub index: usize,
    /// Quiet styling ("Others in this space" in a private channel).
    pub quiet: bool,
    /// Past the watched members ("More members": no presence dot).
    pub unwatched: bool,
    /// Row top in panel-local DIPs (unscrolled; subtract `member_scroll`).
    pub top: f32,
}

/// One section or group heading placed inside the members panel.
pub struct MemberHeading {
    pub text: String,
    /// Primary group heading ("In #channel"): drawn with `text` brush.
    pub primary: bool,
    /// Text baseline top in panel-local DIPs (unscrolled; subtract `member_scroll`).
    pub top: f32,
}

/// Complete laid-out members list (headings, rows, and bottom edge), unscrolled.
pub struct MemberLayout {
    pub headings: Vec<MemberHeading>,
    pub rows: Vec<MemberRowItem>,
    /// Panel-local top immediately after the last row (unscrolled).
    pub end_top: f32,
}

/// Cached unscrolled [`MemberLayout`] with its invalidation inputs so hover
/// hit-testing and scrolling don't re-partition and format every member.
pub struct MemberLayoutCache {
    listed: usize,
    presence: bool,
    search_open: bool,
    search_text: Vec<u16>,
    paging: Option<live::Paging>,
    channel_members: Option<(String, std::collections::HashSet<String>)>,
    members: Vec<(String, Presence)>,
    names: Vec<String>,
    usernames: Vec<Option<String>>,
    layout: std::rc::Rc<MemberLayout>,
}

impl MemberLayoutCache {
    fn matches(&self, app: &App) -> bool {
        let search_open = app.member_search.is_some();
        let search_text = app
            .member_search
            .as_ref()
            .map_or(&[][..], |s| s.field.text.as_slice());
        if self.listed != app.c.listed_members
            || self.presence != app.c.presence
            || self.search_open != search_open
            || self.search_text.as_slice() != search_text
            || self.paging != app.paging
            || self.channel_members != app.c.channel_members
            || self.members.len() != app.c.listed_members
        {
            return false;
        }
        let same_members = self.members.iter().enumerate().all(|(i, (id, presence))| {
            app.ids.members.get(i).map(String::as_str) == Some(id.as_str())
                && app
                    .c
                    .members
                    .get(i)
                    .is_some_and(|m| m.presence == *presence)
        });
        if !same_members {
            return false;
        }
        if search_open && !search_text.is_empty() {
            if self.names.len() != app.c.listed_members
                || self.usernames.len() != app.c.listed_members
            {
                return false;
            }
            let usernames = app
                .live
                .as_ref()
                .map(|l| l.member_usernames())
                .unwrap_or_default();
            return self.names.iter().enumerate().all(|(i, name)| {
                let current_username = app
                    .ids
                    .members
                    .get(i)
                    .and_then(|id| usernames.get(id.as_str()).copied());
                app.c
                    .members
                    .get(i)
                    .is_some_and(|m| m.name.as_str() == name.as_str())
                    && self.usernames[i].as_deref() == current_username
            });
        }
        true
    }
}

impl App {
    /// The member column's left edge (client DIPs).
    pub fn members_x(&self) -> f32 {
        self.w - self.member_width() - if self.is_narrow() { 8.0 } else { 0.0 }
    }

    /// Search members in the heading while the search is closed.
    pub fn member_search_button_rect(&self) -> Option<Rect> {
        (self.members_w() > 0.0 && self.c.is_live() && self.member_search.is_none()).then(|| {
            (
                self.members_x() + self.member_width()
                    - 16.0
                    - BUTTON
                    - if self.members_tiled() { 0.0 } else { 36.0 },
                self.members_y() + (HEADER_H - BUTTON) / 2.0,
                BUTTON,
                BUTTON,
            )
        })
    }

    pub fn member_search_rect(&self, p: Part) -> Option<Rect> {
        if p == Part::Open {
            return self.member_search_button_rect();
        }
        if self.member_search.is_none() || self.members_w() <= 0.0 {
            return None;
        }
        let x = self.members_x();
        Some(match p {
            Part::Open => return None,
            Part::Field => (
                x + 8.0,
                self.members_y() + FIELD_Y,
                self.member_width() - 16.0 - BUTTON - 4.0,
                FIELD_H,
            ),
            Part::Close => (
                x + self.member_width() - 8.0 - BUTTON,
                self.members_y() + FIELD_Y + (FIELD_H - BUTTON) / 2.0,
                BUTTON,
                BUTTON,
            ),
        })
    }

    fn member_search_hit(&self, x: f32, y: f32) -> Option<Part> {
        [Part::Open, Part::Field, Part::Close]
            .into_iter()
            .find(|p| {
                self.member_search_rect(*p)
                    .is_some_and(|r| contains(r, x, y))
            })
    }

    pub fn member_search_text_origin(&self) -> (f32, f32) {
        let (x, y, _, h) = self.member_search_rect(Part::Field).unwrap_or_default();
        (x + 10.0, y + (h - LINE) / 2.0)
    }

    /// How far the list moves down for the search field.
    pub fn members_top(&self) -> f32 {
        if self.member_search.is_some() {
            ROW_H
        } else {
            0.0
        }
    }

    /// The listed members laid out into headings and rows (matching web/Linux),
    /// cached unscrolled: callers subtract `self.member_scroll` for panel-local
    /// DIPs.
    pub fn member_layout(&self) -> std::rc::Rc<MemberLayout> {
        if let Some(cached) = self.member_layout_cache.borrow().as_ref()
            && cached.matches(self)
        {
            return std::rc::Rc::clone(&cached.layout);
        }
        let layout = std::rc::Rc::new(self.build_member_layout());
        let search_open = self.member_search.is_some();
        let search_text = self
            .member_search
            .as_ref()
            .map(|s| s.field.text.clone())
            .unwrap_or_default();
        let members = (0..self.c.listed_members)
            .map(|i| {
                (
                    self.ids.members.get(i).cloned().unwrap_or_default(),
                    self.c
                        .members
                        .get(i)
                        .map_or(Presence::Unknown, |m| m.presence),
                )
            })
            .collect();
        let (names, usernames) = if search_open && !search_text.is_empty() {
            let map = self
                .live
                .as_ref()
                .map(|l| l.member_usernames())
                .unwrap_or_default();
            let names = (0..self.c.listed_members)
                .map(|i| {
                    self.c
                        .members
                        .get(i)
                        .map(|m| m.name.clone())
                        .unwrap_or_default()
                })
                .collect();
            let usernames = (0..self.c.listed_members)
                .map(|i| {
                    self.ids
                        .members
                        .get(i)
                        .and_then(|id| map.get(id.as_str()).copied())
                        .map(str::to_owned)
                })
                .collect();
            (names, usernames)
        } else {
            (Vec::new(), Vec::new())
        };
        *self.member_layout_cache.borrow_mut() = Some(MemberLayoutCache {
            listed: self.c.listed_members,
            presence: self.c.presence,
            search_open,
            search_text,
            paging: self.paging.clone(),
            channel_members: self.c.channel_members.clone(),
            members,
            names,
            usernames,
            layout: std::rc::Rc::clone(&layout),
        });
        layout
    }

    fn build_member_layout(&self) -> MemberLayout {
        let matched = self.matching_members();
        let top0 = self.members_top();
        let mut headings = Vec::new();
        let mut rows = Vec::new();
        let mut y = SECTION_TOP + top0;
        let mut first_heading = true;

        let push_heading = |headings: &mut Vec<MemberHeading>,
                            y: &mut f32,
                            first: &mut bool,
                            text: String,
                            primary: bool| {
            if *first {
                headings.push(MemberHeading {
                    text,
                    primary,
                    top: *y + 4.0,
                });
                *y += MEMBER_TOP - SECTION_TOP;
                *first = false;
            } else {
                headings.push(MemberHeading {
                    text,
                    primary,
                    top: *y + 8.0,
                });
                *y += OFFLINE_H;
            }
        };

        let mut emit_group =
            |members: &[usize], quiet: bool, group_title: Option<(String, bool)>| {
                if members.is_empty() {
                    return;
                }
                if let Some((title, primary)) = group_title {
                    push_heading(
                        &mut headings,
                        &mut y,
                        &mut first_heading,
                        format!("{title}  {}", members.len()),
                        primary,
                    );
                }
                let mut online = Vec::new();
                let mut offline = Vec::new();
                let mut unknown = Vec::new();
                let mut unwatched = Vec::new();
                for &i in members {
                    if self.unwatched_member(i) {
                        unwatched.push(i);
                    } else if !self.c.presence {
                        online.push(i);
                    } else {
                        match self.c.members[i].presence {
                            Presence::Online | Presence::Idle | Presence::Dnd => online.push(i),
                            Presence::Offline => offline.push(i),
                            Presence::Unknown => unknown.push(i),
                        }
                    }
                }
                if !self.c.presence {
                    if !online.is_empty() {
                        if headings.is_empty() {
                            push_heading(
                                &mut headings,
                                &mut y,
                                &mut first_heading,
                                "Everyone".to_owned(),
                                false,
                            );
                        }
                        for i in online {
                            rows.push(MemberRowItem {
                                index: i,
                                quiet,
                                unwatched: false,
                                top: y,
                            });
                            y += MEMBER_H;
                        }
                    }
                } else {
                    for (label, bucket) in [
                        ("Online", online),
                        ("Offline", offline),
                        ("Status unavailable", unknown),
                    ] {
                        if bucket.is_empty() {
                            continue;
                        }
                        push_heading(
                            &mut headings,
                            &mut y,
                            &mut first_heading,
                            format!("{label}  {}", bucket.len()),
                            false,
                        );
                        for i in bucket {
                            rows.push(MemberRowItem {
                                index: i,
                                quiet,
                                unwatched: false,
                                top: y,
                            });
                            y += MEMBER_H;
                        }
                    }
                }
                if !unwatched.is_empty() {
                    push_heading(
                        &mut headings,
                        &mut y,
                        &mut first_heading,
                        format!(
                            "{}  {}",
                            caper_client::member_pages::MORE_MEMBERS,
                            unwatched.len()
                        ),
                        false,
                    );
                    for i in unwatched {
                        rows.push(MemberRowItem {
                            index: i,
                            quiet,
                            unwatched: true,
                            top: y,
                        });
                        y += MEMBER_H;
                    }
                }
            };

        if let Some((channel_name, readers)) = &self.c.channel_members {
            let mut inside = Vec::new();
            let mut others = Vec::new();
            for &i in &matched {
                if self
                    .ids
                    .members
                    .get(i)
                    .is_some_and(|id| readers.contains(id))
                {
                    inside.push(i);
                } else {
                    others.push(i);
                }
            }
            emit_group(&inside, false, Some((format!("In #{channel_name}"), true)));
            emit_group(
                &others,
                true,
                Some(("Others in this space".to_owned(), false)),
            );
        } else {
            emit_group(&matched, false, None);
        }

        if headings.is_empty() {
            let label = if self.c.presence {
                "Online  0".to_owned()
            } else {
                "Everyone".to_owned()
            };
            push_heading(&mut headings, &mut y, &mut first_heading, label, false);
        }

        MemberLayout {
            headings,
            rows,
            end_top: y,
        }
    }

    /// The listed members that show, in visual order (indices into `c.members`).
    pub fn shown_members(&self) -> Vec<usize> {
        self.member_layout().rows.iter().map(|r| r.index).collect()
    }

    /// Whether listed member `i` is past those a large space watches
    /// (`member_pages::EXTRA_WATCHED`): no status, under "More members".
    pub fn unwatched_member(&self, i: usize) -> bool {
        self.paging.as_ref().is_some_and(|p| {
            self.ids
                .members
                .get(i)
                .is_some_and(|id| p.unwatched.contains(id))
        })
    }

    /// Applies presence statuses for watched members in the open space
    /// (`live::Update::Presence`). A snapshot that changes nobody's status
    /// redraws nothing.
    pub fn apply_presence(&mut self, statuses: &std::collections::HashMap<String, Presence>) {
        let mut changed = !std::mem::replace(&mut self.c.presence, true);
        for (person, id) in self.c.members.iter_mut().zip(&self.ids.members) {
            let now = statuses.get(id).copied().unwrap_or(Presence::Unknown);
            changed |= std::mem::replace(&mut person.presence, now) != now;
        }
        if changed && self.members_w() > 0.0 {
            self.dirty.members = true;
            self.need = true;
        }
    }

    /// Your status changed here (`Live::presence` shows it on your own row),
    /// once the gateway has reported presence.
    pub fn own_status_changed(&mut self) {
        if let Some(statuses) = self
            .live
            .as_ref()
            .filter(|_| self.c.presence)
            .map(live::Live::presence)
        {
            self.apply_presence(&statuses);
        }
    }

    /// A large space's page or search answered (`live::Update::Members`):
    /// the rebuilt conversation lists them. When it shows the same
    /// messages, only the members change: the shown messages keep their
    /// state and take the new author indices; otherwise it applies as an
    /// older page would.
    pub fn members_loaded(&mut self, mut c: Conversation, ids: live::Ids) -> Result<()> {
        let same = c
            .messages
            .iter()
            .map(|m| &m.id)
            .eq(self.c.messages.iter().map(|m| &m.id));
        if !same {
            return self.prepend_history(c, ids);
        }
        for (new, old) in c.messages.iter_mut().zip(self.c.messages.drain(..)) {
            let author = new.author;
            *new = old;
            new.author = author;
        }
        c.presence = self.c.presence;
        let (channels, members) = crate::side_layouts(&self.g, &c)?;
        self.channel_layouts = channels;
        self.member_layouts = members;
        self.c = c;
        self.ids = ids;
        if let Some(statuses) = self.live.as_ref().map(live::Live::presence) {
            self.apply_presence(&statuses);
        }
        self.hover_member = None;
        self.dirty.members = true;
        self.need = true;
        Ok(())
    }

    /// Where the member list's rows start (client DIPs): they scroll
    /// under the heading and the search field above.
    pub fn members_list_top(&self) -> f32 {
        self.members_y() + HEADER_H + self.members_top()
    }

    /// Whether (`x`, `y`) is over the member list's rows.
    pub fn on_member_list(&self, x: f32, y: f32) -> bool {
        self.members_w() > 0.0
            && contains(
                (
                    self.members_x(),
                    self.members_list_top(),
                    self.member_width(),
                    self.members_y() + self.members_h() - self.members_list_top(),
                ),
                x,
                y,
            )
    }

    /// The listed members' whole height under the heading, unscrolled,
    /// with Show more members after them.
    fn members_content_h(&self) -> f32 {
        let layout = self.member_layout();
        let button = if self.member_more_shown() {
            MEMBER_H
        } else {
            0.0
        };
        layout.end_top + button + 8.0
    }

    /// The heading's count: everyone in a large space, else those listed.
    pub fn member_count(&self) -> usize {
        self.paging
            .as_ref()
            .map_or(self.c.listed_members, |p| p.count)
    }

    /// What an empty list says instead: a large space's search the server
    /// hasn't answered, or a search that matched nobody.
    pub fn members_note(&self, shown: &[usize]) -> Option<&'static str> {
        if !shown.is_empty() {
            return None;
        }
        if self
            .paging
            .as_ref()
            .is_some_and(|p| p.found.as_ref().is_some_and(Option::is_none))
        {
            Some(caper_client::member_pages::SEARCHING)
        } else {
            self.member_search.as_ref().map(|_| NO_MATCH)
        }
    }

    /// Whether (`x`, `y`) is on Show more members while it can load.
    pub fn on_member_more(&self, x: f32, y: f32) -> bool {
        self.paging.as_ref().is_some_and(|p| p.more == Some(false))
            && x >= self.members_x()
            && y >= self.members_list_top()
            && self.member_more_rect().is_some_and(|r| contains(r, x, y))
    }

    /// Show more members: a large space with another page, not searching.
    pub fn member_more_shown(&self) -> bool {
        self.paging.as_ref().is_some_and(|p| p.more.is_some())
    }

    /// Show more members' rect for an already-computed unscrolled `layout`.
    pub fn member_more_rect_for(&self, layout: &MemberLayout) -> Option<Rect> {
        if !self.member_more_shown() || self.members_w() <= 0.0 {
            return None;
        }
        let top = layout.end_top - self.member_scroll;
        Some((
            self.members_x() + 16.0,
            self.members_y() + top + 7.0,
            self.member_width() - 32.0,
            MORE_H,
        ))
    }

    /// Show more members' rect, after the last shown member.
    pub fn member_more_rect(&self) -> Option<Rect> {
        if !self.member_more_shown() || self.members_w() <= 0.0 {
            return None;
        }
        self.member_more_rect_for(&self.member_layout())
    }

    /// Scrolls the member list by `dy` DIPs; nearing its end loads a large
    /// space's next page.
    pub fn scroll_members(&mut self, dy: f32) {
        let max = (self.members_content_h() - self.members_h()).max(0.0);
        let to = (self.member_scroll + dy).clamp(0.0, max);
        if to != self.member_scroll {
            self.member_scroll = to;
            self.hover_member = None;
            self.dirty.members = true;
            self.need = true;
        }
        if self.member_scroll >= max - MEMBER_H * 4.0 {
            self.load_more_members();
        }
    }

    /// The next page of a large space's members.
    pub fn load_more_members(&mut self) {
        if self.live.as_mut().is_some_and(|l| l.load_more_members()) {
            self.refresh_paging();
        }
    }

    /// The member list's paging after its space, pages or search changed.
    pub fn refresh_paging(&mut self) {
        let query = self
            .member_search
            .as_ref()
            .map(|s| String::from_utf16_lossy(&s.field.text))
            .unwrap_or_default();
        let paging = self.live.as_mut().and_then(|l| l.paging(&query));
        if paging != self.paging {
            self.paging = paging;
            self.hover_member = None;
            self.dirty.members = true;
            self.need = true;
        }
        let max = (self.members_content_h() - self.members_h()).max(0.0);
        if self.member_scroll > max {
            self.member_scroll = max;
            self.dirty.members = true;
            self.need = true;
        }
    }

    fn matching_members(&self) -> Vec<usize> {
        let all = 0..self.c.listed_members;
        // A large space's search shows whom the server found.
        if let Some(found) = self.paging.as_ref().and_then(|p| p.found.as_ref()) {
            let Some(found) = found else {
                return Vec::new();
            };
            return all
                .filter(|&i| self.ids.members.get(i).is_some_and(|id| found.contains(id)))
                .collect();
        }
        let Some(s) = &self.member_search else {
            return all.collect();
        };
        let query = String::from_utf16_lossy(&s.field.text);
        if query.trim().is_empty() {
            return all.collect();
        }
        let usernames = self
            .live
            .as_ref()
            .map(|l| l.member_usernames())
            .unwrap_or_default();
        all.filter(|&i| {
            let username = self
                .ids
                .members
                .get(i)
                .and_then(|id| usernames.get(id.as_str()).copied());
            matches(&query, &self.c.members[i].name, username)
        })
        .collect()
    }

    pub fn open_member_search(&mut self) {
        if self.member_search.is_some() || self.members_w() <= 0.0 {
            return;
        }
        self.member_search = Some(MemberSearch {
            field: Composer {
                width: self.member_width() - 16.0 - BUTTON - 4.0 - 20.0,
                ..Default::default()
            },
            hover: None,
            space: self.ids.spaces.get(self.c.space).cloned(),
        });
        self.hover_member = None;
        self.set_member_search_focus(true);
        self.member_search_changed(true);
    }

    pub fn close_member_search(&mut self) {
        if self.member_search.is_none() {
            return;
        }
        self.set_member_search_focus(false);
        self.member_search = None;
        self.hover_member = None;
        self.dirty.members = true;
        self.events |= EV_SCREEN;
        self.need = true;
        if self.paging.is_some() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_MEMBER_SEARCH);
            }
            if let Some(live) = &mut self.live {
                live.search_members("");
            }
            self.refresh_paging();
            self.live_soon();
        }
    }

    /// Lets `Live`'s queued updates (a rebuilt member list) apply on the
    /// next turn of the message loop.
    fn live_soon(&self) {
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_LIVE, 1, None);
        }
    }

    /// Clear and close and Escape give the keyboard back to the composer,
    /// or to the narrow drawer's Close while the drawer covers it.
    fn close_member_search_refocus(&mut self) {
        self.close_member_search();
        if self.members_w() > 0.0 && !self.members_tiled() {
            self.focus_narrow(crate::narrow::Part::CloseMembers);
        } else {
            self.set_composer_focus(true);
        }
    }

    /// After the space or the list's visibility changed.
    pub fn member_search_follow(&mut self) {
        let space = self.ids.spaces.get(self.c.space);
        if self
            .member_search
            .as_ref()
            .is_some_and(|s| self.members_w() <= 0.0 || s.space.as_ref() != space)
        {
            self.close_member_search();
        }
    }

    pub fn set_member_search_focus(&mut self, focused: bool) {
        let hwnd = self.hwnd;
        let Some(s) = &mut self.member_search else {
            return;
        };
        if s.field.focused == focused {
            return;
        }
        s.field.focused = focused;
        s.field.caret_on = true;
        if focused {
            self.set_composer_focus(false);
            self.set_thread_focus(false);
        } else if let Some(s) = &mut self.member_search {
            s.field.end();
        }
        unsafe {
            if focused {
                SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime(), None);
            } else {
                let _ = KillTimer(Some(hwnd), TIMER_CARET);
            }
        }
        self.dirty.members = true;
        self.events |= EV_FOCUS;
        self.need = true;
    }

    /// The field's text or caret changed: laid out again, and the list
    /// filtered again.
    pub fn member_search_changed(&mut self, text: bool) {
        let g = &self.g;
        if let Some(s) = &mut self.member_search {
            s.field.caret_on = true;
            let w = s.field.width;
            if let Err(e) = s.field.relayout_with(g, &g.formats.composer, 15.0, w) {
                eprintln!("member search layout failed: {e:?}");
            }
        }
        if text {
            self.hover_member = None;
            self.events |= EV_TEXT | EV_SCREEN;
            // A large space asks the server once typing pauses; it shows
            // "Searching…" until then.
            if self.paging.is_some() {
                self.member_scroll = 0.0;
                unsafe {
                    SetTimer(
                        Some(self.hwnd),
                        TIMER_MEMBER_SEARCH,
                        caper_client::member_pages::SEARCH_DELAY.as_millis() as u32,
                        None,
                    );
                }
                self.refresh_paging();
            }
        }
        self.dirty.members = true;
        self.need = true;
    }

    /// Typing paused: a large space's search asks the server.
    pub fn member_search_tick(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_MEMBER_SEARCH);
        }
        let query = self
            .member_search
            .as_ref()
            .map(|s| String::from_utf16_lossy(&s.field.text))
            .unwrap_or_default();
        if let Some(live) = &mut self.live {
            live.search_members(&query);
        }
        self.refresh_paging();
        self.live_soon();
    }

    pub fn member_search_activate(&mut self, p: Part) {
        match p {
            Part::Open => self.open_member_search(),
            Part::Field => self.set_member_search_focus(true),
            Part::Close => self.close_member_search_refocus(),
        }
    }

    pub fn member_search_name(p: Part) -> &'static str {
        match p {
            Part::Open | Part::Field => PLACEHOLDER,
            Part::Close => "Clear and close member search",
        }
    }

    fn set_member_search_hover(&mut self, button: bool, hover: Option<Part>) {
        let mut changed = button != self.member_search_hover;
        self.member_search_hover = button;
        if let Some(s) = &mut self.member_search
            && s.hover != hover
        {
            s.hover = hover;
            changed = true;
        }
        if changed && self.members_w() > 0.0 {
            self.dirty.members = true;
            self.need = true;
        }
    }

    /// The heading's button, the field and its Clear and close; other
    /// input passes on.
    pub fn member_search_input(
        &mut self,
        msg: u32,
        wp: WPARAM,
        x: f32,
        y: f32,
        ctrl: bool,
        shift: bool,
    ) -> Option<Option<LRESULT>> {
        let done = Some(Some(LRESULT(0)));
        let focused = self.member_search.as_ref().is_some_and(|s| s.field.focused);
        match msg {
            WM_MOUSEMOVE => {
                let hover = self.member_search_hit(x, y);
                self.set_member_search_hover(hover == Some(Part::Open), hover);
                None
            }
            WM_LBUTTONDOWN => {
                match self.member_search_hit(x, y) {
                    Some(Part::Open) => {
                        self.open_member_search();
                        done
                    }
                    Some(Part::Close) => {
                        self.close_member_search_refocus();
                        done
                    }
                    Some(Part::Field) => {
                        let (ox, oy) = self.member_search_text_origin();
                        self.set_member_search_focus(true);
                        let s = self.member_search.as_mut()?;
                        let pos = s.field.hit(x - ox, y - oy);
                        s.field.move_to(pos, shift);
                        self.member_search_changed(false);
                        done
                    }
                    None => {
                        // Somewhere else takes the click and the keys.
                        self.set_member_search_focus(false);
                        None
                    }
                }
            }
            WM_LBUTTONDBLCLK => match self.member_search_hit(x, y) {
                Some(Part::Field) => done,
                Some(_) => self.member_search_input(WM_LBUTTONDOWN, wp, x, y, ctrl, shift),
                None => None,
            },
            WM_SETCURSOR => {
                let (px, py) = self.pointer?;
                let cursor = match self.member_search_hit(px, py)? {
                    Part::Field => IDC_IBEAM,
                    Part::Open | Part::Close => IDC_HAND,
                };
                unsafe {
                    SetCursor(LoadCursorW(None, cursor).ok());
                }
                Some(Some(LRESULT(1)))
            }
            WM_KEYDOWN if focused => {
                let hwnd = self.hwnd;
                let vk = VIRTUAL_KEY(wp.0 as u16);
                let s = self.member_search.as_mut()?;
                if vk == VK_ESCAPE {
                    self.close_member_search_refocus();
                } else if ctrl && vk == VIRTUAL_KEY('C' as u16) {
                    let (a, b) = s.field.selection();
                    if b > a {
                        crate::set_clipboard(hwnd, &s.field.text[a..b]);
                    }
                } else if s.field.edit_key(hwnd, vk, ctrl, shift, false) {
                    self.member_search_changed(true);
                }
                done
            }
            WM_CHAR if focused => {
                let c = wp.0 as u16;
                if !ctrl && c >= 0x20 && c != 0x7f {
                    let s = self.member_search.as_mut()?;
                    s.field.insert(&[c]);
                    self.member_search_changed(true);
                }
                done
            }
            _ => None,
        }
    }
}

/// Draws the heading's button or the field row on the member column's
/// surface (`x0` is the column's client left edge).
pub fn draw(g: &Gfx, dc: &ID2D1DeviceContext, a: &App, x0: f32) -> Result<()> {
    let y0 = a.members_y();
    let local = |(x, y, w, h): Rect| rect(x - x0, y - y0, x - x0 + w, y - y0 + h);
    if let Some(r) = a.member_search_button_rect() {
        let r = local(r);
        let lit = a.member_search_hover;
        if lit {
            fill_round(dc, r, RADIUS, &g.brushes.hover);
        }
        let icon = rect(r.left + 6.0, r.top + 6.0, r.right - 6.0, r.bottom - 6.0);
        icons::draw(
            dc,
            Icon::Search,
            icon,
            if lit {
                crate::theme::text()
            } else {
                crate::theme::text_muted()
            },
            1.0,
        );
    }
    let Some(s) = &a.member_search else {
        return Ok(());
    };
    if let Some(r) = a.member_search_rect(Part::Field) {
        let f = local(r);
        fill_round(dc, f, RADIUS, &g.brushes.composer);
        let stroke = if s.field.focused {
            &g.brushes.terracotta
        } else if s.hover == Some(Part::Field) {
            &g.brushes.terracotta_bright
        } else {
            &g.brushes.border
        };
        stroke_round(dc, f, RADIUS, stroke);
        unsafe {
            dc.PushAxisAlignedClip(
                &rect(f.left + 2.0, f.top + 1.0, f.right - 2.0, f.bottom - 1.0),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
        }
        let hint = g.layout(&gfx::wide(PLACEHOLDER), &g.formats.composer, 1e6)?;
        let (ox, oy) = a.member_search_text_origin();
        s.field
            .draw_text(g, dc, ox - x0, oy - y0, Some((&hint, &g.brushes.hint)));
        unsafe { dc.PopAxisAlignedClip() };
    }
    if let Some(r) = a.member_search_rect(Part::Close) {
        let r = local(r);
        let lit = s.hover == Some(Part::Close);
        if lit {
            fill_round(dc, r, RADIUS, &g.brushes.hover);
        }
        let icon = rect(r.left + 6.0, r.top + 6.0, r.right - 6.0, r.bottom - 6.0);
        icons::draw(
            dc,
            Icon::Close,
            icon,
            if lit {
                crate::theme::text()
            } else {
                crate::theme::text_muted()
            },
            1.0,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn matches_name_or_username_trimmed_and_ignoring_case() {
        // egui's cases: a padded, differently cased username and name.
        assert!(matches("  MEMBER_29  ", "Member 29", Some("member_29")));
        assert!(matches("  mEmBeR 29  ", "Member 29", Some("m29")));
        assert!(!matches("no such member", "Member 29", Some("member_29")));
        // A username alone matches, and a missing one never does.
        assert!(matches("ada", "Countess Lovelace", Some("ada")));
        assert!(!matches("ada", "Countess Lovelace", None));
        assert!(matches("   ", "Anyone", None));
    }
}
