//! The notifications inbox, as on the egui desktop: "Notifications" (with
//! the unread count) in the account panel, above the account row, opens a
//! window with filter tabs and "Unread only (N)", the rows newest first,
//! Load more, and loading, empty and Retry states. A row names who and
//! when, says what happened, and opens where it came from (an invitation
//! shows the invitation); opening or its check marks it read. Rows you can
//! answer have Reply (an inline composer with files, attachment editing and
//! a GIF option) and React. It refreshes every 15 seconds while open.
//! Paging and reads are `caper_client::activity`. A child of `app`.

use super::{App, State, clear};
use crate::images::Icon;
use crate::ui::label;
use caper_client::activity::{Filter, Group, Item};
use caper_client::model::DirectStatus;
use caper_client::worker::Command;
use gtk::{gdk, glib, prelude::*};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// An inline reply's send, by the row's draft key.
#[derive(Default)]
pub(super) struct Reply {
    pub text: String,
    pub files: Vec<super::inbox_files::File>,
    pub cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub sending: bool,
    pub status: Option<String>,
    pub error: Option<String>,
    /// An uncertain failed send retries with the same message id.
    pub retry_id: Option<String>,
    /// A GIF on its way, and what to tell KLIPY once it is sent.
    pub share: Option<caper_client::klipy::Share>,
}

impl Reply {
    pub(super) fn editable(&self) -> bool {
        !self.sending && self.retry_id.is_none()
    }
}

/// The open window's widgets.
pub(super) struct InboxWindow {
    pub window: gtk::Window,
    pub chooser: std::cell::RefCell<Option<gtk::FileChooserNative>>,
    tabs: Vec<(Filter, gtk::ToggleButton)>,
    unread: gtk::Switch,
    unread_label: gtk::Label,
    error: gtk::Label,
    retry: gtk::Button,
    empty_caper: gtk::DrawingArea,
    empty_title: gtk::Label,
    empty_detail: gtk::Label,
    status: gtk::Label,
    list: gtk::Box,
    more: gtk::Button,
    /// Each reply's text, kept while the window is open so a redraw or
    /// closing the reply keeps it.
    composers: HashMap<String, (gtk::Overlay, gtk::TextView)>,
    shown: Option<Shown>,
}

/// What the rows show, so they redraw only when it changes.
#[derive(PartialEq)]
struct Shown {
    rows: Vec<(Vec<String>, bool, bool, bool, String)>,
    replies: Vec<(String, bool, Option<String>, Option<String>)>,
    files: Vec<(String, u64, bool, bool, String)>,
    stale: bool,
    gifs: bool,
    uploads: bool,
}

impl State {
    /// You can write to `item`'s conversation: it takes replies and is not
    /// a blocked DM or an unanswered request.
    pub(super) fn inbox_writable(&self, item: &Item) -> bool {
        item.can_reply()
            && !self.directs.iter().any(|direct| {
                Some(&direct.id) == item.conversation_id.as_ref()
                    && (direct.blocked || direct.status == DirectStatus::Incoming)
            })
    }

    /// The unread count as the web's entry shows it: blank at zero, then
    /// up to "99+".
    pub(super) fn inbox_count(&self) -> String {
        match self.inbox.unread_count {
            0 => String::new(),
            count @ 1..=99 => count.to_string(),
            _ => "99+".into(),
        }
    }
}

impl App {
    pub(super) fn connect_inbox(self: &Rc<Self>) {
        for button in [&self.ui.inbox, &self.ui.first_inbox] {
            let app = self.clone();
            button.connect_clicked(move |_| app.open_inbox());
        }
    }

    /// Asks for the first page (`more`: the next), or a refresh that keeps
    /// the shown rows (`poll`).
    pub(super) fn load_inbox(&self, state: &mut State, more: bool, poll: bool) {
        let Some(token) = state.token.clone() else {
            return;
        };
        let inbox = &mut state.inbox;
        if !inbox.begin(more, poll) {
            return;
        }
        self.worker.send(Command::LoadActivity {
            epoch: state.epoch,
            request: inbox.request,
            token,
            more,
            filter: inbox.filter,
            unread: inbox.unread_only,
            cursor: more.then(|| inbox.cursor.clone()).flatten(),
            through: poll.then(|| inbox.items.last().cloned()).flatten(),
        });
    }

    /// `filter`'s first page, loaded ahead into its window.
    fn prefetch_inbox(&self, filter: Filter) {
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return;
        };
        let Some(token) = state.token.clone() else {
            return;
        };
        let Some(request) = state.inbox.prefetch(filter) else {
            return;
        };
        self.worker.send(Command::LoadActivity {
            epoch: state.epoch,
            request,
            token,
            more: false,
            filter,
            unread: state.inbox.unread_only,
            cursor: None,
            through: None,
        });
    }

    pub(super) fn open_inbox(self: &Rc<Self>) {
        {
            let mut state = self.state.borrow_mut();
            if state.token.is_none() {
                return;
            }
            state.inbox.shown = true;
            // Rows loaded ahead show at once and refresh in place.
            let ready = state.inbox.ready();
            self.load_inbox(&mut state, false, ready);
        }
        if self.inbox_window.borrow().is_some() {
            self.render_inbox();
            return;
        }
        let window = gtk::Window::builder()
            .transient_for(&self.ui.window)
            .modal(true)
            .title("Notifications")
            .default_width(600)
            .default_height(640)
            .build();
        crate::app::close_on_escape(&window);
        window.add_css_class("caper");
        window.add_css_class("dialog");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
        root.add_css_class("dialog-body");
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let title = label("Notifications", &["dialog-title"]);
        title.set_hexpand(true);
        title.set_xalign(0.0);
        top.append(&title);
        let done = gtk::Button::with_label("Done");
        top.append(&done);
        root.append(&top);
        // Packed at the start, as desktop's row of filters.
        let filters = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let mut tabs = Vec::new();
        let mut group: Option<gtk::ToggleButton> = None;
        for filter in Filter::ALL {
            let tab = gtk::ToggleButton::with_label(filter.label());
            tab.add_css_class("inbox-tab");
            if let Some(first) = &group {
                tab.set_group(Some(first));
            } else {
                group = Some(tab.clone());
            }
            filters.append(&tab);
            tabs.push((filter, tab));
        }
        root.append(&filters);
        // As desktop: "Unread only (N)" with its switch at the right, 210px.
        let unread_line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        unread_line.set_size_request(210, -1);
        unread_line.set_halign(gtk::Align::Start);
        let unread: gtk::Switch = super::named("GtkSwitch", "Unread only");
        unread.set_valign(gtk::Align::Center);
        let unread_label = label("", &["settings-label"]);
        unread_label.set_xalign(0.0);
        unread_label.set_hexpand(true);
        unread_line.append(&unread_label);
        unread_line.append(&unread);
        root.append(&unread_line);
        let error_line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let error = label("", &["error"]);
        error.set_wrap(true);
        error.set_xalign(0.0);
        error.set_hexpand(true);
        let retry = gtk::Button::with_label("Retry");
        error_line.append(&error);
        error_line.append(&retry);
        // As web, loading, empty and error states sit in the results, which
        // keep their height, so nothing above or below them moves.
        let empty_caper = crate::squishy::build_squishy_area(124, self.squish_reporter());
        empty_caper.set_visible(false);
        let empty_title = label("", &["strong"]);
        let empty_detail = label("", &["muted"]);
        for line in [&empty_title, &empty_detail] {
            line.set_halign(gtk::Align::Center);
            line.set_justify(gtk::Justification::Center);
            line.set_wrap(true);
            line.set_visible(false);
        }
        let status = label("", &["muted"]);
        status.set_vexpand(true);
        status.set_valign(gtk::Align::Center);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        list.add_css_class("inbox-list");
        let more = gtk::Button::with_label("Load more");
        more.set_halign(gtk::Align::Start);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
        content.append(&error_line);
        content.append(&empty_caper);
        content.append(&empty_title);
        content.append(&empty_detail);
        content.append(&status);
        content.append(&list);
        content.append(&more);
        root.append(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .vexpand(true)
                .child(&content)
                .build(),
        );
        window.set_child(Some(&root));

        let weak = window.downgrade();
        done.connect_clicked(move |_| {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
        });
        for (filter, tab) in &tabs {
            let (app, filter) = (Rc::downgrade(self), *filter);
            tab.connect_toggled(move |tab| {
                let Some(app) = app.upgrade() else { return };
                if !tab.is_active() {
                    return;
                }
                let Ok(mut state) = app.state.try_borrow_mut() else {
                    return;
                };
                if state.inbox.filter != filter {
                    state.inbox.filter = filter;
                    if state.inbox.switched() {
                        app.load_inbox(&mut state, false, false);
                    }
                    drop(state);
                    let app = app.clone();
                    glib::idle_add_local_once(move || app.render_inbox());
                }
            });
        }
        // As web, a hovered or focused filter loads ahead.
        for (filter, tab) in &tabs {
            let motion = gtk::EventControllerMotion::new();
            let focus = gtk::EventControllerFocus::new();
            for controller in [
                motion.upcast_ref::<gtk::EventController>(),
                focus.upcast_ref(),
            ] {
                let (app, filter) = (Rc::downgrade(self), *filter);
                controller.connect_local("enter", false, move |_| {
                    if let Some(app) = app.upgrade() {
                        app.prefetch_inbox(filter);
                    }
                    None
                });
            }
            tab.add_controller(motion);
            tab.add_controller(focus);
        }
        let app = Rc::downgrade(self);
        unread.connect_active_notify(move |switch| {
            let Some(app) = app.upgrade() else { return };
            let Ok(mut state) = app.state.try_borrow_mut() else {
                return;
            };
            if state.inbox.unread_only != switch.is_active() {
                state.inbox.unread_only = switch.is_active();
                if state.inbox.switched() {
                    app.load_inbox(&mut state, false, false);
                }
                drop(state);
                let app = app.clone();
                glib::idle_add_local_once(move || app.render_inbox());
            }
        });
        let app = Rc::downgrade(self);
        retry.connect_clicked(move |_| {
            let Some(app) = app.upgrade() else { return };
            app.load_inbox(&mut app.state.borrow_mut(), false, true);
            app.render_inbox();
        });
        let app = Rc::downgrade(self);
        more.connect_clicked(move |_| {
            let Some(app) = app.upgrade() else { return };
            app.load_inbox(&mut app.state.borrow_mut(), true, false);
            app.render_inbox();
        });
        let app = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            if let Some(app) = app.upgrade() {
                let app = app.clone();
                glib::idle_add_local_once(move || app.close_inbox());
            }
            glib::Propagation::Proceed
        });
        // Refresh every 15s only while open and active; park when unfocused or
        // minimized and catch up immediately on focus return.
        let timer: Rc<std::cell::RefCell<Option<glib::SourceId>>> =
            Rc::new(std::cell::RefCell::new(None));
        let arm_inbox_timer = {
            let app = Rc::downgrade(self);
            let own = window.downgrade();
            let timer = timer.clone();
            Rc::new(move || {
                if timer.borrow().is_some() {
                    return;
                }
                let app = app.clone();
                let own = own.clone();
                let timer_ref = timer.clone();
                let id = glib::timeout_add_seconds_local(15, move || {
                    let Some(app) = app.upgrade() else {
                        *timer_ref.borrow_mut() = None;
                        return glib::ControlFlow::Break;
                    };
                    let still_open = app
                        .inbox_window
                        .borrow()
                        .as_ref()
                        .is_some_and(|open| own.upgrade().is_some_and(|w| w == open.window));
                    if !still_open
                        || own
                            .upgrade()
                            .is_none_or(|w| !crate::animate::visible(w.upcast_ref()))
                    {
                        *timer_ref.borrow_mut() = None;
                        return glib::ControlFlow::Break;
                    }
                    if let Ok(mut state) = app.state.try_borrow_mut()
                        && state.inbox.due()
                    {
                        app.load_inbox(&mut state, false, true);
                        drop(state);
                        app.render_inbox();
                    }
                    glib::ControlFlow::Continue
                });
                *timer.borrow_mut() = Some(id);
            })
        };
        {
            let app = Rc::downgrade(self);
            let timer = timer.clone();
            let arm = arm_inbox_timer.clone();
            window.connect_is_active_notify(move |w| {
                if w.is_active() {
                    if let Some(app) = app.upgrade()
                        && let Ok(mut state) = app.state.try_borrow_mut()
                        && state.inbox.due()
                    {
                        app.load_inbox(&mut state, false, true);
                        drop(state);
                        app.render_inbox();
                    }
                    arm();
                } else if let Some(id) = timer.borrow_mut().take() {
                    id.remove();
                }
            });
        }
        arm_inbox_timer();
        *self.inbox_window.borrow_mut() = Some(InboxWindow {
            window: window.clone(),
            chooser: Default::default(),
            tabs,
            unread,
            unread_label,
            error,
            retry,
            empty_caper,
            empty_title,
            empty_detail,
            status,
            list,
            more,
            composers: HashMap::new(),
            shown: None,
        });
        self.render_inbox();
        window.present();
    }

    pub(super) fn close_inbox(&self) {
        self.close_inbox_editor();
        let open = self.inbox_window.borrow_mut().take();
        if let Some(open) = open {
            if let Some(chooser) = open.chooser.take() {
                #[allow(deprecated)]
                chooser.destroy();
            }
            open.window.destroy();
        }
        self.close_activity_gifs();
        if let Ok(mut state) = self.state.try_borrow_mut() {
            state.inbox.close();
        }
    }

    /// Redraws the open window from the state.
    pub(super) fn render_inbox(self: &Rc<Self>) {
        let label = self
            .state
            .try_borrow()
            .ok()
            .map(|state| state.inbox_count());
        if let Some(count) = label {
            if self.ui.inbox_count.label() != count {
                self.ui.inbox_count.set_label(&count);
                self.ui.inbox_count.set_visible(!count.is_empty());
            }
            let label = match count.as_str() {
                "" => "Notifications".to_string(),
                count => format!("Notifications · {count}"),
            };
            if self.ui.first_inbox.label().as_deref() != Some(label.as_str()) {
                self.ui.first_inbox.set_label(&label);
            }
        }
        let Ok(mut open) = self.inbox_window.try_borrow_mut() else {
            return;
        };
        let Some(open) = open.as_mut() else {
            return;
        };
        let Ok(state) = self.state.try_borrow() else {
            return;
        };
        let inbox = &state.inbox;
        for (filter, tab) in &open.tabs {
            if tab.is_active() != (*filter == inbox.filter) && *filter == inbox.filter {
                tab.set_active(true);
            }
        }
        if open.unread.is_active() != inbox.unread_only {
            open.unread.set_active(inbox.unread_only);
        }
        open.unread_label
            .set_label(&format!("Unread only ({})", inbox.unread_count));
        open.error
            .set_label(inbox.error.as_deref().unwrap_or_default());
        open.error
            .parent()
            .inspect(|line| line.set_visible(inbox.error.is_some()));
        open.retry
            .set_sensitive(!inbox.loading && inbox.reads.is_empty());
        // One row per group of neighbouring notifications.
        let visible = inbox.visible_groups();
        // Loading until this filter first answers; a poll keeps the empty state.
        let placeholder = inbox.placeholder().unwrap_or_default();
        let detail = inbox.empty_detail();
        let empty = detail.is_some();
        open.empty_caper.set_visible(empty);
        open.empty_title
            .set_label(if empty { placeholder } else { "" });
        open.empty_title.set_visible(empty);
        open.empty_detail.set_label(detail.unwrap_or_default());
        open.empty_detail.set_visible(empty);
        let status = if empty { "" } else { placeholder };
        open.status.set_label(status);
        open.status.set_visible(!status.is_empty());
        open.more.set_visible(inbox.cursor.is_some());
        open.more.set_sensitive(!inbox.loading);
        let now = chrono::Utc::now();
        let shown = Shown {
            rows: visible
                .iter()
                .map(|group| {
                    let item = group.newest();
                    (
                        group.ids().into_iter().map(str::to_owned).collect(),
                        item.unread,
                        inbox.expanded.contains_key(&item.id),
                        state.inbox_writable(item),
                        caper_client::feedback::relative_time(&item.created_at, now),
                    )
                })
                .collect(),
            replies: visible
                .iter()
                .map(Group::newest)
                .filter(|item| inbox.expanded.contains_key(&item.id))
                .map(|item| {
                    let key = item.draft_key();
                    let reply = state.replies.get(&key);
                    (
                        key,
                        reply.is_some_and(|reply| reply.sending),
                        reply.and_then(|reply| reply.status.clone()),
                        reply.and_then(|reply| reply.error.clone()),
                    )
                })
                .collect(),
            files: state
                .replies
                .iter()
                .flat_map(|(key, reply)| {
                    reply.files.iter().map(move |file| {
                        (
                            key.clone(),
                            file.key,
                            file.file.spoiler,
                            file.preview.is_some(),
                            file.file.upload_status().0.to_owned(),
                        )
                    })
                })
                .collect(),
            stale: inbox.stale,
            gifs: state.klipy.is_some(),
            uploads: state.uploads.is_some(),
        };
        if open.shown.as_ref() == Some(&shown) {
            return;
        }
        let focused = open
            .composers
            .iter()
            .find(|(_, (_, view))| view.has_focus())
            .map(|(key, _)| key.clone());
        // Clear inherited INSENSITIVE before detaching the cached fields:
        // GTK 4.8 reparenting adds the new parent's flags but keeps old ones.
        open.list.set_sensitive(true);
        clear(&open.list);
        // Inert at once, dimmed only if the new page takes over 150 ms, as
        // web: fast answers swap rows without a visible dim.
        open.list.set_sensitive(!inbox.stale);
        open.list.set_opacity(1.0);
        if inbox.stale {
            let list = open.list.downgrade();
            glib::timeout_add_local_once(Duration::from_millis(150), move || {
                if let Some(list) = list.upgrade().filter(|list| !list.is_sensitive()) {
                    list.set_opacity(0.5);
                }
            });
        }
        for group in &visible {
            let row = self.inbox_row(&state, group, &mut open.composers);
            open.list.append(&row);
        }
        open.shown = Some(shown);
        if let Some((_, view)) = focused.and_then(|key| open.composers.get(&key)) {
            view.grab_focus();
        }
    }

    /// A group's row: it shows, replies to and reacts to the newest item;
    /// opening or its check reads the whole group.
    fn inbox_row(
        self: &Rc<Self>,
        state: &State,
        group: &Group,
        composers: &mut HashMap<String, (gtk::Overlay, gtk::TextView)>,
    ) -> gtk::Box {
        let inbox = &state.inbox;
        let item = group.newest();
        let row = gtk::Box::new(gtk::Orientation::Vertical, 4);
        row.add_css_class("inbox-row");
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let title = format!("{}{}", if item.unread { "● " } else { "" }, group.names());
        let open: gtk::Button = super::named("GtkButton", &title);
        let name = label(&title, &["author"]);
        name.set_xalign(0.0);
        name.set_wrap(true);
        if item.unread {
            name.add_css_class("unread");
        }
        open.set_child(Some(&name));
        open.add_css_class("flat");
        open.add_css_class("inbox-open");
        open.set_hexpand(true);
        top.append(&open);
        let when = label(
            &caper_client::feedback::relative_time(&item.created_at, chrono::Utc::now()),
            &["muted", "small"],
        );
        top.append(&when);
        if item.unread {
            let check: gtk::Button = super::named("GtkButton", &group.mark_label());
            check.set_child(Some(&self.images.icon_image(Icon::Check, "#b9bcbe", 16)));
            check.set_tooltip_text(Some("Mark read"));
            check.add_css_class("flat");
            let (app, target) = (Rc::downgrade(self), group.items.clone());
            check.connect_clicked(move |_| {
                if let Some(app) = app.upgrade() {
                    let app = app.clone();
                    let target = target.clone();
                    glib::idle_add_local_once(move || app.read_inbox_item(target, false));
                }
            });
            top.append(&check);
        }
        row.append(&top);
        if let Some(text) = group.summary() {
            let line = label(&text, &["muted", "small"]);
            line.set_xalign(0.0);
            line.set_wrap(true);
            row.append(&line);
        }
        let body: gtk::Button = super::named("GtkButton", &item.body);
        let text = label(&item.body, &[]);
        text.set_xalign(0.0);
        text.set_wrap(true);
        text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        body.set_child(Some(&text));
        body.add_css_class("flat");
        body.add_css_class("inbox-open");
        row.append(&body);
        for button in [&open, &body] {
            let (app, target) = (Rc::downgrade(self), group.items.clone());
            button.connect_clicked(move |_| {
                if let Some(app) = app.upgrade() {
                    let app = app.clone();
                    let target = target.clone();
                    glib::idle_add_local_once(move || app.read_inbox_item(target, true));
                }
            });
        }
        let place = item.place();
        if !place.is_empty() {
            let line = label(&place, &["muted", "small"]);
            line.set_xalign(0.0);
            row.append(&line);
        }
        let writable = state.inbox_writable(item);
        let expanded = inbox.expanded.contains_key(&item.id);
        if writable {
            let actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let reply = gtk::Button::with_label(if expanded { "Close reply" } else { "Reply" });
            reply.add_css_class("small-action");
            let (app, target) = (Rc::downgrade(self), item.clone());
            reply.connect_clicked(move |_| {
                let Some(app) = app.upgrade() else { return };
                {
                    let mut state = app.state.borrow_mut();
                    if state.inbox.expanded.remove(&target.id).is_none() {
                        state
                            .inbox
                            .expanded
                            .insert(target.id.clone(), target.clone());
                    }
                }
                let app = app.clone();
                let key = target.draft_key();
                glib::idle_add_local_once(move || {
                    app.render_inbox();
                    if let Some((_, view)) = app
                        .inbox_window
                        .borrow()
                        .as_ref()
                        .and_then(|open| open.composers.get(&key))
                    {
                        view.grab_focus();
                    }
                });
            });
            actions.append(&reply);
            let react = gtk::Button::with_label("React");
            react.add_css_class("small-action");
            let (app, target) = (Rc::downgrade(self), item.clone());
            react.connect_clicked(move |button| {
                let Some(app) = app.upgrade() else { return };
                let (weak, target) = (Rc::downgrade(&app), target.clone());
                crate::picker::show(
                    &app.images,
                    button.upcast_ref(),
                    "Add a reaction",
                    Default::default(),
                    Some(app.reaction_custom(target.space_id.clone())),
                    move |emoji, _| {
                        if let Some(app) = weak.upgrade() {
                            app.react_to_inbox(target.clone(), emoji);
                        }
                    },
                );
            });
            actions.append(&react);
            row.append(&actions);
        }
        if expanded {
            let key = item.draft_key();
            let reply = state.replies.get(&key);
            let sending = reply.is_some_and(|reply| reply.sending);
            let editable = writable && reply.is_none_or(Reply::editable);
            let hint = label(&item.reply_label(), &["muted", "small"]);
            hint.set_xalign(0.0);
            row.append(&hint);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            line.add_css_class("composer");
            line.add_css_class("profile-composer");
            let (overlay, view) = composers
                .entry(key.clone())
                .or_insert_with(|| {
                    self.inbox_composer(item, reply.map_or("", |reply| reply.text.as_str()))
                })
                .clone();
            // The field moves from the row it was drawn in before.
            if let Some(old) = overlay.parent().and_downcast::<gtk::Box>() {
                old.remove(&overlay);
            }
            line.append(&overlay);
            view.set_editable(editable);
            let send: gtk::Button = super::named("GtkButton", "Send message");
            send.set_tooltip_text(Some("Send message"));
            send.set_child(Some(&self.images.icon_image(Icon::Send, "#b9bcbe", 18)));
            send.set_valign(gtk::Align::End);
            send.add_css_class("flat");
            send.add_css_class("send");
            send.set_sensitive(writable && !sending);
            // Hidden while there is nothing to send; typing shows it
            // (`inbox_composer`), and a click leaves the caret in the field.
            send.set_visible(
                crate::ui::has_text(&view.buffer())
                    || reply
                        .is_some_and(|reply| !reply.files.is_empty() || reply.retry_id.is_some()),
            );
            send.set_focus_on_click(false);
            let (app, target) = (Rc::downgrade(self), item.clone());
            send.connect_clicked(move |_| {
                if let Some(app) = app.upgrade() {
                    app.send_inbox_reply(&target, None);
                }
            });
            line.append(&send);
            row.append(&line);
            let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            if state.uploads.is_some() {
                let attach = gtk::Button::with_label("Attach files");
                attach.add_css_class("small-action");
                attach.set_sensitive(editable);
                let (app, target) = (Rc::downgrade(self), item.clone());
                attach.connect_clicked(move |_| {
                    if let Some(app) = app.upgrade() {
                        app.pick_inbox_files(&target);
                    }
                });
                actions.append(&attach);
            }
            if state.klipy.is_some() {
                let gif = gtk::Button::with_label("GIF");
                gif.add_css_class("small-action");
                gif.set_halign(gtk::Align::Start);
                gif.set_sensitive(editable);
                let (app, target) = (Rc::downgrade(self), item.clone());
                gif.connect_clicked(move |button| {
                    if let Some(app) = app.upgrade() {
                        app.open_activity_gifs(target.clone(), button.upcast_ref());
                    }
                });
                actions.append(&gif);
            }
            row.append(&actions);
            if let Some(reply) = reply {
                row.append(&self.inbox_file_chips(item, &reply.files, editable));
                if reply.retry_id.is_some() {
                    let note = label(
                        "Your message may not have sent. Send again to make sure it arrives.",
                        &["muted", "small"],
                    );
                    note.set_wrap(true);
                    note.set_xalign(0.0);
                    row.append(&note);
                }
            }
            if let Some(text) =
                reply.and_then(|reply| reply.error.as_ref().or(reply.status.as_ref()))
            {
                let failed = reply.is_some_and(|reply| reply.error.is_some());
                let note = label(text, &[if failed { "error" } else { "muted" }, "small"]);
                note.set_xalign(0.0);
                note.set_wrap(true);
                row.append(&note);
            }
        }
        row.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        row
    }

    /// A reply's text field in its overlay, with "Message @actor" and
    /// Enter to send.
    fn inbox_composer(self: &Rc<Self>, item: &Item, text: &str) -> (gtk::Overlay, gtk::TextView) {
        let view: gtk::TextView =
            super::named("GtkTextView", &format!("Reply to {}", item.actor_name));
        view.set_wrap_mode(gtk::WrapMode::WordChar);
        view.set_accepts_tab(false);
        view.set_hexpand(true);
        let placeholder = label(&format!("Message {}", item.actor_name), &["placeholder"]);
        placeholder.set_can_target(false);
        placeholder.set_valign(gtk::Align::Start);
        placeholder.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height(120)
                .child(&view)
                .hexpand(true)
                .build(),
        ));
        overlay.add_overlay(&placeholder);
        overlay.set_hexpand(true);
        view.buffer().set_text(text);
        placeholder.set_visible(text.is_empty());
        let empty = placeholder.clone();
        let (weak, draft, field) = (Rc::downgrade(self), item.draft_key(), overlay.downgrade());
        view.buffer().connect_changed(move |buffer| {
            empty.set_visible(buffer.char_count() == 0);
            let mut staged = false;
            if let Some(app) = weak.upgrade()
                && let Ok(mut state) = app.state.try_borrow_mut()
            {
                let reply = state.replies.entry(draft.clone()).or_default();
                if reply.editable() {
                    reply.text = buffer
                        .text(&buffer.start_iter(), &buffer.end_iter(), false)
                        .to_string();
                }
                staged = !reply.files.is_empty() || reply.retry_id.is_some();
            }
            // The row's Send, beside the field: shown once there is
            // something to send, fading in.
            if let Some(send) = field
                .upgrade()
                .and_then(|field| field.next_sibling())
                .and_downcast::<gtk::Button>()
            {
                let show = crate::ui::has_text(buffer) || staged;
                if show && !send.is_visible() {
                    crate::ui::arrive(&send);
                }
                send.set_visible(show);
            }
        });
        let (weak, target) = (Rc::downgrade(self), item.clone());
        view.connect_paste_clipboard(move |view| {
            if let Some(app) = weak.upgrade()
                && app.paste_inbox_files(&target)
            {
                view.stop_signal_emission_by_name("paste-clipboard");
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (app, target) = (Rc::downgrade(self), item.clone());
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter)
                && !modifiers.contains(gdk::ModifierType::SHIFT_MASK)
            {
                if let Some(app) = app.upgrade() {
                    app.send_inbox_reply(&target, None);
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        view.add_controller(keys);
        (overlay, view)
    }

    /// Sends the row's reply text, or `gif` alone, to its conversation.
    pub(super) fn send_inbox_reply(
        self: &Rc<Self>,
        item: &Item,
        gif: Option<(caper_client::klipy::Gif, caper_client::klipy::Share)>,
    ) {
        let key = item.draft_key();
        {
            let mut state = self.state.borrow_mut();
            let reply = state.replies.get(&key);
            let text = reply.map(|reply| reply.text.clone()).unwrap_or_default();
            let empty = reply.is_none_or(|reply| reply.files.is_empty());
            let uncertain = reply.is_some_and(|reply| reply.retry_id.is_some());
            let Some(token) = state.token.clone() else {
                return;
            };
            if !state.inbox_writable(item)
                || state.replies.values().any(|reply| reply.sending)
                || gif.is_none() && text.trim().is_empty() && empty
                || gif.is_some() && uncertain
            {
                return;
            }
            if gif.is_none() && text.chars().count() > 4_000 {
                state.replies.entry(key).or_default().error =
                    Some("Messages can be at most 4,000 characters.".into());
                drop(state);
                self.render_inbox();
                return;
            }
            let (name, uploads, epoch) = (state.name(), state.uploads.clone(), state.epoch);
            let reply = state.replies.entry(key.clone()).or_default();
            reply.sending = true;
            reply.error = None;
            reply.status = Some("Sending…".into());
            let client_id = reply
                .retry_id
                .clone()
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            let retrying = reply.retry_id.is_some();
            let (gif, share) = gif.unzip();
            reply.share = share;
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            reply.cancel = Some(cancel.clone());
            let files = if gif.is_some() {
                Vec::new()
            } else {
                reply.files.iter().map(|file| file.file.clone()).collect()
            };
            self.worker.send(Command::SendActivity {
                epoch,
                item: item.clone(),
                token,
                send: Box::new(caper_client::profile_dm::Send {
                    person: key,
                    username: item.actor_name.clone(),
                    name,
                    client_id,
                    text: if gif.is_some() { String::new() } else { text },
                    files,
                    settings: uploads,
                    cancel,
                    retrying,
                    open_only: false,
                    voice_only: false,
                    gif: None,
                    direct: None,
                }),
                gif,
            });
        }
        self.render_inbox();
    }

    /// `ActivitySent`: a sent text clears its field; a failure keeps it,
    /// and an uncertain one retries with the same id.
    pub(super) fn inbox_reply_sent(
        &self,
        state: &mut State,
        send: &caper_client::profile_dm::Send,
        result: Result<(), caper_client::profile_dm::Failure>,
    ) {
        let reply = state.replies.entry(send.person.clone()).or_default();
        reply.sending = false;
        reply.cancel = None;
        reply.status = None;
        let share = reply.share.take();
        let gif = share.is_some();
        match result {
            Ok(()) => {
                reply.retry_id = None;
                reply.error = None;
                if let Some(share) = share {
                    share.send();
                }
                if !gif {
                    reply.text.clear();
                    reply.files.clear();
                }
                if !gif
                    && let Some((_, view)) = self
                        .inbox_window
                        .borrow()
                        .as_ref()
                        .and_then(|open| open.composers.get(&send.person))
                {
                    view.buffer().set_text("");
                }
            }
            Err(error) => {
                if !gif {
                    for (staged, sent) in reply.files.iter_mut().zip(&send.files) {
                        staged.file = sent.clone();
                    }
                }
                reply.error = Some(error.message);
                reply.retry_id = (!gif && error.uncertain).then(|| send.client_id.clone());
            }
        }
    }

    fn react_to_inbox(&self, item: Item, emoji: String) {
        let mut state = self.state.borrow_mut();
        let Some(token) = state.token.clone() else {
            return;
        };
        state.inbox.reaction_request += 1;
        state.inbox.error = None;
        self.worker.send(Command::ReactActivity {
            epoch: state.epoch,
            request: state.inbox.reaction_request,
            item,
            token,
            emoji,
            name: state.name(),
        });
    }

    /// Marks a row's group (`items`, newest first) read in one request;
    /// `open` also closes the inbox over its oldest at once, rather than
    /// after the read.
    fn read_inbox_item(self: &Rc<Self>, items: Vec<Item>, open: bool) {
        {
            let mut state = self.state.borrow_mut();
            let Some(token) = state.token.clone() else {
                return;
            };
            // A refresh already in flight could bring this row back unread;
            // a filter reload replacing stale rows keeps going.
            if !state.inbox.stale {
                state.inbox.request += 1;
                state.inbox.loading = false;
            }
            state.inbox.error = None;
            state.inbox.mark_read(&items);
            if items.iter().any(|item| item.unread) {
                self.worker.send(Command::ReadActivity {
                    epoch: state.epoch,
                    token,
                    items: items.clone(),
                });
            }
        }
        // A group opens at its oldest, where the run starts.
        match items.last() {
            Some(oldest) if open => self.open_inbox_item(oldest.clone()),
            _ => self.render_inbox(),
        }
    }

    /// `ActivityRead`: a failed read puts the rows back unread.
    pub(super) fn inbox_read(
        self: &Rc<Self>,
        items: Vec<Item>,
        result: Result<caper_client::activity::Read, String>,
    ) {
        {
            let mut state = self.state.borrow_mut();
            if state.inbox.read_finished(&items, result) {
                self.refresh_unread(&mut state);
            }
        }
        self.render_inbox();
    }

    fn open_inbox_item(self: &Rc<Self>, item: Item) {
        self.close_inbox();
        {
            let mut state = self.state.borrow_mut();
            if matches!(
                item.kind.as_str(),
                "space.invitation" | "channel.invitation"
            ) {
                match item.space_id {
                    Some(space) => self.open_invitation(&mut state, space, item.channel_id),
                    None => state.error = Some("This invitation is no longer available.".into()),
                }
                drop(state);
                self.render();
                return;
            }
            let Some(channel) = item.channel().map(str::to_owned) else {
                state.error = Some("This notification is no longer available.".into());
                drop(state);
                self.render();
                return;
            };
            let Some(message) = item.message_id.clone() else {
                if state.channel.as_deref() != Some(&channel) {
                    self.go_to(&mut state, &item, channel);
                }
                drop(state);
                self.render();
                return;
            };
            if state.channel.as_deref() != Some(&channel) {
                self.go_to(&mut state, &item, channel.clone());
                state.arrival = Some((state.navigation, channel, message, item.thread_root_id));
                drop(state);
                self.render();
                return;
            }
        }
        if let Some(message) = item.message_id {
            self.jump_to_message(message, item.thread_root_id);
        }
    }

    /// As a clicked invitation notification: reload the spaces, then show it.
    fn open_invitation(&self, state: &mut State, space: String, channel: Option<String>) {
        let Some(token) = state.token.clone() else {
            return;
        };
        state.navigation += 1;
        self.worker.send(Command::OpenInvitation {
            epoch: state.epoch,
            navigation: state.navigation,
            token,
            space,
            channel,
        });
    }

    fn go_to(&self, state: &mut State, item: &Item, channel: String) {
        if item.conversation_id.is_some() {
            self.enter_direct(state, channel);
        } else {
            self.navigate(state, item.space_id.clone(), Some(channel));
        }
    }

    /// Inbox events from the worker.
    pub(super) fn inbox_reacted(
        &self,
        state: &mut State,
        request: u64,
        result: Result<(), String>,
    ) {
        if let Err(error) = result
            && request == state.inbox.reaction_request
        {
            state.inbox.error = Some(error);
        }
    }
}
