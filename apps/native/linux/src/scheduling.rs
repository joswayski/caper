//! Scheduled messages (docs/media.md, "Scheduled messages"): the composer's
//! clock (and the forward picker's, beside Forward) opens Schedule message
//! (presets, Custom time…, a DM recipient's time and the Your time / Bob's
//! time switch, or a channel's time-zone notice); the bar above the composer
//! has the conversation's pending and failed messages under it, open when
//! the conversation opens, with Send now (which asks first when a DM's
//! recipient has Do Not Disturb on), Reschedule, Edit (in place) and
//! Delete. The list itself, presets and zone arithmetic are
//! `caper_client::scheduled`'s. A child of `app`, so it reads and changes
//! the app's state.

use super::{App, Compose, State, close_on_escape, named, popup};
use crate::ui::label;
use caper_client::gateway::ProfileEvent;
use caper_client::scheduled::{
    self, Change, ConversationZones, Date, Picker, ScheduleRequest, ScheduledMessage, Timestamp,
};
use caper_client::worker::{Command, Event};
use gtk::{gio, glib, prelude::*};
use std::cell::OnceCell;
use std::rc::Rc;

/// The open menu and list, and what they wait for.
#[derive(Default)]
pub(super) struct View {
    /// The open Schedule message menu, what it schedules, and the
    /// conversation whose readers' zones it shows (none for a forward to
    /// several destinations).
    menu: Option<(gtk::Popover, Target, Option<String>)>,
    /// The conversation whose list shows under the bar: another one opens
    /// it again and loads that conversation's zones.
    shown: Option<String>,
    /// The bar collapsed the list.
    collapsed: bool,
    /// The row being edited, by id, and its draft.
    editing: Option<(String, String)>,
    /// The row whose change is on its way.
    busy: Option<String>,
    /// What the list's rows were last built from.
    built: Option<Built>,
    /// The switch is on the recipient's time.
    theirs: bool,
    /// The schedule on its way, by client message id (one at a time).
    pending: Option<String>,
    /// Advanced per confirmation, so only the latest one hides itself.
    note: u64,
}

/// What the list's rows show, so they are rebuilt only when it changes
/// (an edit's field keeps its caret meanwhile).
#[derive(PartialEq)]
struct Built {
    items: Vec<ScheduledMessage>,
    editing: Option<String>,
    busy: Option<String>,
    hour12: bool,
    today: Date,
}

/// What the menu and the custom time dialog pick a time for.
#[derive(Clone)]
pub(super) enum Target {
    /// The composer's message (and its reply, if one is set).
    Compose,
    /// The forward picker's message, to each chosen destination.
    Forward,
    /// A scheduled message, by id, being moved.
    Reschedule(String),
}

/// Whether times show on a 12-hour clock: the reader's time format, else
/// GNOME's clock format when its schema is installed, otherwise 12-hour.
fn hour12() -> bool {
    if let Some(clock) = caper_client::dates::chosen_clock() {
        return clock == caper_client::dates::Clock::H12;
    }
    thread_local! {
        static HOUR12: OnceCell<bool> = const { OnceCell::new() };
    }
    HOUR12.with(|cell| {
        *cell.get_or_init(|| {
            let schema = "org.gnome.desktop.interface";
            gio::SettingsSchemaSource::default()
                .and_then(|source| source.lookup(schema, true))
                .filter(|found| found.has_key("clock-format"))
                .is_none_or(|_| gio::Settings::new(schema).string("clock-format") != "24h")
        })
    })
}

/// The device's zone, or the fallback the API stores without one.
fn mine() -> String {
    scheduled::device_zone().unwrap_or_else(|| scheduled::FALLBACK_ZONE.to_owned())
}

fn menu_item(text: &str) -> gtk::Button {
    let button = gtk::Button::with_label(text);
    button.add_css_class("flat");
    button.add_css_class("menu-item");
    if let Some(label) = button.child().and_downcast::<gtk::Label>() {
        label.set_xalign(0.0);
        label.set_wrap(true);
    }
    button
}

impl App {
    /// The clock and the bar's clicks.
    pub(super) fn connect_scheduling(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.ui.composer.schedule.connect_clicked(move |button| {
            if let Some(app) = weak.upgrade() {
                app.open_schedule_menu(button.upcast_ref(), Target::Compose, None);
            }
        });
        let weak = Rc::downgrade(self);
        self.ui.scheduled_bar.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                {
                    let mut view = app.scheduling.borrow_mut();
                    view.collapsed = !view.collapsed;
                }
                app.render();
            }
        });
        // The device's zone may have changed while Caper was in the
        // background: it is reported again when the window comes back.
        let weak = Rc::downgrade(self);
        self.ui.window.connect_is_active_notify(move |window| {
            if window.is_active()
                && let Some(app) = weak.upgrade()
                && let Ok(mut state) = app.state.try_borrow_mut()
            {
                app.report_zone(&mut state);
            }
        });
    }

    /// The profiles subscription is ready (startup and every reconnect):
    /// the list reloads and the device's zone is reported if it changed.
    pub(super) fn scheduled_ready(&self, state: &mut State) {
        if let Some(token) = state.token.clone() {
            self.worker.send(Command::LoadScheduled {
                epoch: state.epoch,
                token,
            });
        }
        self.report_zone(state);
    }

    /// `PUT /api/account/time-zone` when the device's zone was never
    /// reported or changed since.
    fn report_zone(&self, state: &mut State) {
        let Some(token) = state.token.clone() else {
            return;
        };
        if let Some(zone) = state.scheduled.zone_to_report(scheduled::device_zone()) {
            self.worker.send(Command::ReportTimeZone {
                epoch: state.epoch,
                token,
                zone,
            });
        }
    }

    /// The clock shows for a joined conversation's own composer with
    /// something to send and no edit (a reply schedules as a reply); the
    /// bar while the conversation has pending or failed scheduled messages,
    /// with their list under it unless the bar collapsed it. A newly shown
    /// conversation's list opens, and its zones load (Send now asks first
    /// when a DM's recipient has Do Not Disturb on).
    pub(super) fn render_scheduled(self: &Rc<Self>, state: &State, writable: bool) {
        let ui = &self.ui;
        ui.composer.set_schedule_allowed(
            writable
                && state.token.is_some()
                && !matches!(state.compose, Some(Compose::Edit { .. })),
        );
        let (mine, now, hour12) = (mine(), Timestamp::now(), hour12());
        let channel = state.channel.as_deref().filter(|_| writable);
        let bar = channel.and_then(|channel| state.scheduled.bar(channel, &mine, now, hour12));
        ui.scheduled_bar.set_visible(bar.is_some());
        if let Some(bar) = &bar {
            ui.scheduled_label.set_label(bar);
        }
        let shown = channel.filter(|_| bar.is_some());
        let mut view = self.scheduling.borrow_mut();
        if view.shown.as_deref() != shown {
            view.shown = shown.map(str::to_owned);
            view.collapsed = false;
            view.editing = None;
            if let (Some(channel), Some(token)) = (shown, state.token.clone()) {
                self.worker.send(Command::LoadTimeZones {
                    epoch: state.epoch,
                    token,
                    channel: channel.to_owned(),
                });
            }
        }
        let open = shown.is_some() && !view.collapsed;
        if open {
            ui.scheduled_bar.add_css_class("open");
        } else {
            ui.scheduled_bar.remove_css_class("open");
        }
        ui.scheduled_scroller.set_visible(open);
        let (Some(channel), true) = (shown, open) else {
            view.built = None;
            return;
        };
        let items: Vec<ScheduledMessage> = state.scheduled.in_channel(channel).cloned().collect();
        // A row sent or deleted meanwhile is no longer edited.
        if view
            .editing
            .as_ref()
            .is_some_and(|(id, _)| !items.iter().any(|item| item.id == *id))
        {
            view.editing = None;
        }
        let built = Built {
            items,
            editing: view.editing.as_ref().map(|(id, _)| id.clone()),
            busy: view.busy.clone(),
            hour12,
            today: scheduled::date_in(&mine, now),
        };
        if view.built.as_ref() == Some(&built) {
            return;
        }
        let draft = view.editing.as_ref().map(|(_, text)| text.clone());
        drop(view);
        while let Some(child) = ui.scheduled_list.first_child() {
            ui.scheduled_list.remove(&child);
        }
        for item in &built.items {
            let editing = (built.editing.as_ref() == Some(&item.id))
                .then(|| draft.clone())
                .flatten();
            let busy = built.busy.as_ref() == Some(&item.id);
            let row = self.scheduled_row(item, editing, busy, &mine, now, hour12);
            ui.scheduled_list.append(&row);
        }
        self.scheduling.borrow_mut().built = Some(built);
    }

    /// Scheduling answers, `scheduled.updated` and the conversation's zones.
    pub(super) fn scheduled_event(self: &Rc<Self>, event: Event) {
        let mut confirmed = None;
        {
            let mut state = self.state.borrow_mut();
            let current = state.epoch;
            match event {
                Event::Profiles {
                    epoch,
                    event: ProfileEvent::Scheduled(item),
                } if epoch == current => {
                    state.scheduled.apply(item);
                }
                Event::ScheduledLoaded {
                    epoch,
                    result: Ok(items),
                } if epoch == current => state.scheduled.loaded(items),
                Event::SignedInScheduled {
                    token,
                    result: Ok(items),
                } if state.token.as_ref() == Some(&token) => state.scheduled.loaded(items),
                Event::TimeZonesLoaded {
                    epoch,
                    channel,
                    result: Ok(zones),
                } if epoch == current => state.scheduled.set_zones(channel, zones),
                Event::TimeZoneReported {
                    epoch,
                    zone,
                    ok: false,
                } if epoch == current => state.scheduled.report_failed(&zone),
                Event::Scheduled {
                    epoch,
                    channel,
                    request,
                    result,
                } if epoch == current => {
                    let mut view = self.scheduling.borrow_mut();
                    if view.pending.as_deref() == Some(request.client_id.as_str()) {
                        view.pending = None;
                        match result {
                            Ok(item) => {
                                state.scheduled.apply(item.clone());
                                confirmed = Some((channel, request, item));
                            }
                            Err(error) => state.send_error = Some(error),
                        }
                    }
                }
                Event::ScheduledChanged {
                    epoch,
                    id,
                    change,
                    result,
                } if epoch == current => {
                    let mut view = self.scheduling.borrow_mut();
                    if view.busy.as_deref() == Some(id.as_str()) {
                        view.busy = None;
                    }
                    match result {
                        Ok(item) => {
                            // Saved: the row shows the returned message.
                            if matches!(change, Change::Text(_))
                                && view.editing.as_ref().is_some_and(|(e, _)| *e == id)
                            {
                                view.editing = None;
                            }
                            state.scheduled.apply(item);
                        }
                        Err(error) => state.send_error = Some(error),
                    }
                }
                _ => {}
            }
        }
        if let Some((channel, request, item)) = confirmed {
            self.scheduled_done(&channel, &request, &item);
        }
        self.refresh_schedule_menu();
        self.render();
    }

    /// A schedule was accepted: the composer and its synced draft clear
    /// (its files stay staged for the scheduled message), its reply goes
    /// as a send's does, and `Scheduled for <when>.` shows briefly.
    fn scheduled_done(
        self: &Rc<Self>,
        channel: &str,
        request: &ScheduleRequest,
        item: &ScheduledMessage,
    ) {
        let here = {
            let mut state = self.state.borrow_mut();
            let before = state.files.len();
            state.files.retain(|file| {
                file.attachment
                    .as_ref()
                    .is_none_or(|attachment| !request.attachment_ids.contains(&attachment.id))
            });
            if state.files.len() != before {
                state.files_revision += 1;
            }
            self.set_typing(&mut state, false);
            let here = state.channel.as_deref() == Some(channel);
            if here
                && matches!(&state.compose, Some(Compose::Reply { id, .. })
                    if request.reply_to.as_ref() == Some(id))
            {
                state.compose = None;
            }
            here
        };
        let buffer = self.ui.composer.view.buffer();
        if here && self.ui.composer.text().trim() == request.text {
            buffer.set_text("");
        } else if !here {
            let mut state = self.state.borrow_mut();
            if state.drafts.get(channel).trim() == request.text {
                state.drafts.set(channel, "");
            }
        }
        // The cleared draft reaches the account's other devices at once.
        self.flush_drafts(&mut self.state.borrow_mut());
        self.show_scheduled_for(item.at().unwrap_or(request.send_at));
    }

    /// `Scheduled for <when>.` above the composer, briefly (after the
    /// composer's message or the forward picker's forwards).
    pub(super) fn show_scheduled_for(self: &Rc<Self>, at: Timestamp) {
        self.show_schedule_note(scheduled::confirmation(
            at,
            &mine(),
            Timestamp::now(),
            hour12(),
        ));
    }

    fn show_schedule_note(self: &Rc<Self>, text: String) {
        self.ui.schedule_note.set_label(&text);
        self.ui.schedule_note.set_visible(true);
        let note = {
            let mut view = self.scheduling.borrow_mut();
            view.note += 1;
            view.note
        };
        let app = Rc::downgrade(self);
        glib::timeout_add_local_once(scheduled::CONFIRMATION, move || {
            if let Some(app) = app.upgrade()
                && app.scheduling.borrow().note == note
            {
                app.ui.schedule_note.set_visible(false);
            }
        });
    }

    /// The picker for `channel`: your zone, its readers' zones if known,
    /// and the switch's side.
    fn picker(&self, state: &State, channel: Option<&str>) -> Picker {
        let mut picker = Picker::new(
            scheduled::device_zone(),
            channel.and_then(|channel| state.scheduled.zones(channel)),
            Timestamp::now(),
        );
        picker.theirs = self.scheduling.borrow().theirs && picker.other.is_some();
        picker
    }

    /// Schedule message: up to three presets and Custom time…, with a DM
    /// recipient's time and switch, or a channel's time-zone notice. For
    /// `Target::Forward`, `channel` is the one chosen destination (with
    /// several, no zones show); the composer's is the open conversation.
    pub(super) fn open_schedule_menu(
        self: &Rc<Self>,
        anchor: &gtk::Widget,
        target: Target,
        channel: Option<String>,
    ) {
        let channel = {
            let mut state = self.state.borrow_mut();
            self.report_zone(&mut state);
            let channel = match target {
                Target::Compose => match state.channel.clone() {
                    Some(channel) => Some(channel),
                    None => return,
                },
                _ => channel,
            };
            // Shown at once from what is known, then refreshed.
            if let (Some(token), Some(channel)) = (state.token.clone(), channel.clone()) {
                self.worker.send(Command::LoadTimeZones {
                    epoch: state.epoch,
                    token,
                    channel,
                });
            }
            channel
        };
        let old = self.scheduling.borrow_mut().menu.take();
        if let Some((old, ..)) = old {
            old.popdown();
        }
        let popover = gtk::Popover::new();
        popover.add_css_class("menu");
        let app = Rc::downgrade(self);
        let weak = popover.downgrade();
        popover.connect_closed(move |_| {
            if let (Some(app), Some(closed)) = (app.upgrade(), weak.upgrade())
                && let Ok(mut view) = app.scheduling.try_borrow_mut()
                && view.menu.as_ref().is_some_and(|(menu, ..)| *menu == closed)
            {
                view.menu = None;
            }
        });
        {
            let mut view = self.scheduling.borrow_mut();
            view.menu = Some((popover.clone(), target, channel));
            view.theirs = false;
        }
        self.refresh_schedule_menu();
        popup(&popover, anchor);
    }

    fn refresh_schedule_menu(self: &Rc<Self>) {
        let Some((popover, target, channel)) = self.scheduling.borrow().menu.clone() else {
            return;
        };
        let picker = self.picker(&self.state.borrow(), channel.as_deref());
        let (now, hour12) = (Timestamp::now(), hour12());
        let items = gtk::Box::new(gtk::Orientation::Vertical, 2);
        items.add_css_class("schedule-menu");
        let title = label("Schedule message", &["title"]);
        title.set_xalign(0.0);
        title.set_margin_start(12);
        title.set_margin_end(12);
        title.set_margin_top(6);
        title.set_margin_bottom(4);
        items.append(&title);
        let note = |text: &str| {
            let line = label(text, &["muted", "small"]);
            line.set_wrap(true);
            line.set_max_width_chars(36);
            line.set_xalign(0.0);
            line.set_margin_start(12);
            line.set_margin_end(12);
            line.set_margin_bottom(4);
            items.append(&line);
        };
        if let Some(line) = picker.their_now(now, hour12) {
            note(&line);
        }
        if let Some((yours, theirs)) = picker.switch() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            row.add_css_class("linked");
            row.set_margin_start(12);
            row.set_margin_end(12);
            row.set_margin_bottom(6);
            let first = gtk::ToggleButton::with_label(&yours);
            let second = gtk::ToggleButton::with_label(&theirs);
            second.set_group(Some(&first));
            first.set_active(!picker.theirs);
            second.set_active(picker.theirs);
            for (button, side) in [(&first, false), (&second, true)] {
                button.set_hexpand(true);
                let app = Rc::downgrade(self);
                button.connect_toggled(move |button| {
                    if !button.is_active() {
                        return;
                    }
                    let Some(app) = app.upgrade() else { return };
                    if app.scheduling.borrow().theirs == side {
                        return;
                    }
                    app.scheduling.borrow_mut().theirs = side;
                    // Not from inside the button's own signal.
                    glib::idle_add_local_once(move || app.refresh_schedule_menu());
                });
                row.append(button);
            }
            items.append(&row);
        }
        for preset in picker.presets(now, hour12) {
            let button = menu_item(&preset.label);
            let (app, menu, zone, target) = (
                Rc::downgrade(self),
                popover.downgrade(),
                picker.zone().to_owned(),
                target.clone(),
            );
            button.connect_clicked(move |_| {
                if let Some(menu) = menu.upgrade() {
                    menu.popdown();
                }
                if let Some(app) = app.upgrade() {
                    app.picked(&target, preset.at, zone.clone());
                }
            });
            items.append(&button);
        }
        items.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let custom = menu_item("Custom time…");
        let (app, menu, custom_picker) = (Rc::downgrade(self), popover.downgrade(), picker.clone());
        custom.connect_clicked(move |_| {
            if let Some(menu) = menu.upgrade() {
                menu.popdown();
            }
            if let Some(app) = app.upgrade() {
                app.open_schedule_dialog(target.clone(), custom_picker.clone());
            }
        });
        items.append(&custom);
        if let Some(notice) = &picker.notice {
            note(notice);
        }
        popover.set_child(Some(&items));
    }

    /// A time was picked (a preset or Custom time…) for `target`, in `zone`.
    fn picked(self: &Rc<Self>, target: &Target, at: Timestamp, zone: String) {
        match target {
            Target::Compose => self.schedule_at(at, zone),
            Target::Forward => self.schedule_forward(at, zone),
            Target::Reschedule(id) => self.change_scheduled(
                id.clone(),
                Change::Move {
                    send_at: at,
                    time_zone: zone,
                },
            ),
        }
    }

    /// Schedules the composer's text and staged files (as a reply, when
    /// one is set) for `at`, picked in `zone`. Waits, as a send does, for
    /// uploads to finish.
    fn schedule_at(self: &Rc<Self>, at: Timestamp, zone: String) {
        let text = self.ui.composer.text().trim().to_owned();
        let mut state = self.state.borrow_mut();
        if self.scheduling.borrow().pending.is_some()
            || matches!(state.compose, Some(Compose::Edit { .. }))
        {
            return;
        }
        let reply_to = match &state.compose {
            Some(Compose::Reply { id, .. }) => Some(id.clone()),
            _ => None,
        };
        let (Some(session), Some(channel)) = (state.session.clone(), state.channel.clone()) else {
            return;
        };
        let files: Vec<_> = state
            .files
            .iter()
            .filter(|file| file.channel == channel && file.thread_root_id.is_none())
            .collect();
        if text.is_empty() && files.is_empty() {
            return;
        }
        let waiting = files.iter().any(|file| file.uploading);
        if waiting || files.iter().any(|file| file.error.is_some()) {
            state.send_error = Some(
                if waiting {
                    "Wait for your files to finish uploading."
                } else {
                    "Retry or remove the files that failed to upload."
                }
                .into(),
            );
            drop(state);
            self.render();
            return;
        }
        let ids = |spoiler: bool| -> Vec<String> {
            files
                .iter()
                .filter(|file| !spoiler || file.spoiler)
                .filter_map(|file| file.attachment.as_ref().map(|file| file.id.clone()))
                .collect()
        };
        let request = ScheduleRequest {
            client_id: uuid::Uuid::new_v4().to_string(),
            attachment_ids: ids(false),
            spoiler_attachment_ids: ids(true),
            suppress_embeds: self.link_preview_of(false).0.borrow().removed(&text),
            reply_to,
            forward: None,
            text,
            send_at: at,
            time_zone: zone,
        };
        self.scheduling.borrow_mut().pending = Some(request.client_id.clone());
        self.worker.send(Command::Schedule {
            epoch: state.epoch,
            token: state.token.clone(),
            chat_token: session.token,
            channel,
            request,
        });
        state.send_error = None;
        drop(state);
        self.render();
    }

    /// Custom time…'s dialog (and Reschedule's): a date from today to 120
    /// days ahead and a time, in the picked zone. A past time is refused
    /// in place.
    fn open_schedule_dialog(self: &Rc<Self>, target: Target, picker: Picker) {
        let (now, hour12) = (Timestamp::now(), hour12());
        let reschedule = matches!(target, Target::Reschedule(..));
        // Over the forward picker when it asked.
        let parent = match target {
            Target::Forward => self.forward_picker_window(),
            _ => None,
        }
        .unwrap_or_else(|| self.ui.window.clone().upcast());
        let window = gtk::Window::builder()
            .transient_for(&parent)
            .modal(true)
            .title("Schedule message")
            .default_width(380)
            .resizable(false)
            .build();
        close_on_escape(&window);
        window.add_css_class("caper");
        window.add_css_class("dialog");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.add_css_class("dialog-body");
        root.append(&label(
            if reschedule {
                "Reschedule message"
            } else {
                "Schedule message"
            },
            &["dialog-title"],
        ));
        if let Some(line) = picker.their_now(now, hour12) {
            let line = label(&line, &["muted", "small"]);
            line.set_xalign(0.0);
            root.append(&line);
        }
        let (today, last) = picker.days(now);
        let mut days: Vec<Date> = vec![today];
        while let Some(next) = days
            .last()
            .and_then(|day| day.tomorrow().ok())
            .filter(|day| *day <= last)
        {
            days.push(next);
        }
        let names: Vec<String> = days
            .iter()
            .map(|day| scheduled::date_label(*day, today))
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        root.append(&label("Date", &["field"]));
        let date: gtk::DropDown = named("GtkDropDown", "Date");
        date.set_model(Some(&gtk::StringList::new(&names)));
        let (start, hour, minute) = picker.initial(now);
        date.set_selected(days.iter().position(|day| *day == start).unwrap_or(0) as u32);
        root.append(&date);
        root.append(&label("Time", &["field"]));
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let hours: gtk::SpinButton = named("GtkSpinButton", "Hour");
        if hour12 {
            hours.set_range(1.0, 12.0);
            hours.set_value(f64::from(match hour % 12 {
                0 => 12,
                h => h,
            }));
        } else {
            hours.set_range(0.0, 23.0);
            hours.set_value(f64::from(hour));
        }
        hours.set_increments(1.0, 1.0);
        hours.set_wrap(true);
        hours.set_numeric(true);
        let minutes: gtk::SpinButton = named("GtkSpinButton", "Minute");
        minutes.set_range(0.0, 59.0);
        minutes.set_increments(5.0, 15.0);
        minutes.set_wrap(true);
        minutes.set_numeric(true);
        minutes.set_value(f64::from(minute));
        // Two digits, as a clock shows minutes.
        minutes.connect_output(|spin| {
            spin.set_text(&format!("{:02}", spin.value() as i32));
            glib::Propagation::Stop
        });
        row.append(&hours);
        row.append(&label(":", &[]));
        row.append(&minutes);
        let half: gtk::DropDown = named("GtkDropDown", "AM or PM");
        half.set_model(Some(&gtk::StringList::new(&["AM", "PM"])));
        half.set_selected(u32::from(hour >= 12));
        half.set_visible(hour12);
        row.append(&half);
        root.append(&row);
        let local_times_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        local_times_box.set_margin_top(6);
        local_times_box.set_visible(false);
        root.append(&local_times_box);
        let error = label("", &["error"]);
        error.set_wrap(true);
        error.set_xalign(0.0);
        root.append(&error);
        let read: Rc<dyn Fn() -> (Date, i8, i8)> = {
            let (date, hours, minutes, half, days) = (
                date.clone(),
                hours.clone(),
                minutes.clone(),
                half.clone(),
                days.clone(),
            );
            Rc::new(move || {
                let day = days[(date.selected() as usize).min(days.len() - 1)];
                let mut hour = hours.value_as_int() as i8;
                if hour12 {
                    hour = hour % 12 + if half.selected() == 1 { 12 } else { 0 };
                }
                (day, hour, minutes.value_as_int() as i8)
            })
        };
        // Local delivery times for everyone else in another time zone.
        let changed: Rc<dyn Fn()> = {
            let (read, picker, local_times_box, error) = (
                read.clone(),
                picker.clone(),
                local_times_box.clone(),
                error.clone(),
            );
            Rc::new(move || {
                error.set_label("");
                while let Some(child) = local_times_box.first_child() {
                    local_times_box.remove(&child);
                }
                let (day, hour, minute) = read();
                let rows = scheduled::wall_to_utc(picker.zone(), day, hour, minute)
                    .map(|at| picker.local_times(at, hour12))
                    .unwrap_or_default();
                if rows.is_empty() {
                    if let Some(notice) = &picker.notice {
                        let line = label(notice, &["muted", "small"]);
                        line.set_xalign(0.0);
                        local_times_box.append(&line);
                        local_times_box.set_visible(true);
                    } else {
                        local_times_box.set_visible(false);
                    }
                    return;
                }
                let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                let title = label("Local time for others", &["muted", "small"]);
                title.set_xalign(0.0);
                title.set_hexpand(true);
                header.append(&title);
                if picker.other_zone_count >= 2 {
                    let count = label(
                        &format!("{} other time zones", picker.other_zone_count),
                        &["muted", "small"],
                    );
                    header.append(&count);
                }
                local_times_box.append(&header);
                for (who, when) in rows {
                    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                    let name = label(&who, &["small"]);
                    name.set_xalign(0.0);
                    name.set_hexpand(true);
                    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    let time = label(&when, &["muted", "small"]);
                    row.append(&name);
                    row.append(&time);
                    local_times_box.append(&row);
                }
                local_times_box.set_visible(true);
            })
        };
        changed();
        let on = changed.clone();
        date.connect_selected_notify(move |_| on());
        let on = changed.clone();
        half.connect_selected_notify(move |_| on());
        for spin in [&hours, &minutes] {
            let on = changed.clone();
            spin.connect_value_changed(move |_| on());
        }
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_margin_top(12);
        buttons.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label("Cancel");
        let weak = window.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
        });
        let primary = gtk::Button::with_label(if reschedule {
            "Reschedule"
        } else {
            "Schedule message"
        });
        primary.add_css_class("primary");
        let (app, weak) = (Rc::downgrade(self), window.downgrade());
        primary.connect_clicked(move |_| {
            let (day, hour, minute) = read();
            match picker.custom(day, hour, minute, Timestamp::now()) {
                Ok(at) => {
                    if let Some(window) = weak.upgrade() {
                        window.close();
                    }
                    let Some(app) = app.upgrade() else { return };
                    app.picked(&target, at, picker.zone().to_owned());
                }
                Err(why) => error.set_label(why),
            }
        });
        buttons.append(&cancel);
        buttons.append(&primary);
        root.append(&buttons);
        window.set_child(Some(&root));
        window.set_default_widget(Some(&primary));
        window.present();
        date.grab_focus();
    }

    /// One row of the list: a reply's or forward's context, the text's
    /// first 100 characters on up to two lines (or a field while edited),
    /// when it sends or why it was not sent, and its actions.
    fn scheduled_row(
        self: &Rc<Self>,
        item: &ScheduledMessage,
        editing: Option<String>,
        busy: bool,
        mine: &str,
        now: Timestamp,
        hour12: bool,
    ) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Vertical, 4);
        row.add_css_class("schedule-row");
        if let Some(context) = item.context() {
            let line = label(&context, &["muted", "small"]);
            line.set_xalign(0.0);
            line.set_wrap(true);
            row.append(&line);
        }
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        type Run = Box<dyn Fn(&Rc<App>)>;
        let action = |text: &str, run: Run| {
            let button = gtk::Button::with_label(text);
            button.add_css_class("flat");
            button.set_sensitive(!busy);
            let app = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(app) = app.upgrade() {
                    run(&app);
                }
            });
            actions.append(&button);
            button
        };
        if let Some(draft) = editing {
            let field: gtk::TextView = named("GtkTextView", "Scheduled message");
            field.add_css_class("schedule-editor");
            field.set_wrap_mode(gtk::WrapMode::WordChar);
            field.set_accepts_tab(false);
            field.set_sensitive(!busy);
            let buffer = field.buffer();
            buffer.set_text(&draft);
            buffer.place_cursor(&buffer.end_iter());
            row.append(&field);
            action(
                "Cancel",
                Box::new(|app| {
                    app.scheduling.borrow_mut().editing = None;
                    app.render();
                    app.focus_composer();
                }),
            );
            let save = action(
                if busy { "Saving\u{2026}" } else { "Save" },
                Box::new(|app| app.save_scheduled_edit()),
            );
            save.add_css_class("suggested-action");
            save.set_sensitive(!busy && item.can_save(&draft));
            // The draft is kept as it is typed; Save follows what it allows.
            let (app, weak, held) = (Rc::downgrade(self), save.downgrade(), item.clone());
            buffer.connect_changed(move |buffer| {
                let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
                if let Some(app) = app.upgrade()
                    && let Some((_, draft)) = app.scheduling.borrow_mut().editing.as_mut()
                {
                    *draft = text.to_string();
                }
                if let Some(save) = weak.upgrade() {
                    save.set_sensitive(held.can_save(&text));
                }
            });
            // Return saves (Shift+Return starts a new line); Escape cancels.
            let keys = gtk::EventControllerKey::new();
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            let app = Rc::downgrade(self);
            keys.connect_key_pressed(move |_, key, _, modifiers| {
                let Some(app) = app.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                // The row is rebuilt after, not from inside, its own key.
                match key {
                    gtk::gdk::Key::Escape => {
                        glib::idle_add_local_once(move || {
                            app.scheduling.borrow_mut().editing = None;
                            app.render();
                            app.focus_composer();
                        });
                        glib::Propagation::Stop
                    }
                    gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter
                        if !modifiers.contains(gtk::gdk::ModifierType::SHIFT_MASK) =>
                    {
                        glib::idle_add_local_once(move || app.save_scheduled_edit());
                        glib::Propagation::Stop
                    }
                    _ => glib::Propagation::Proceed,
                }
            });
            field.add_controller(keys);
            // Focused once it is in the window.
            let weak = field.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(field) = weak.upgrade() {
                    field.grab_focus();
                }
            });
        } else {
            if let Some(preview) = item.preview() {
                let text = label(&preview, &[]);
                text.set_xalign(0.0);
                text.set_wrap(true);
                text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
                text.set_lines(2);
                text.set_ellipsize(gtk::pango::EllipsizeMode::End);
                // The whole text when the row shows only its start.
                let full = item.text.trim();
                if full.chars().count() > scheduled::PREVIEW {
                    text.set_tooltip_text(Some(full));
                }
                row.append(&text);
            }
            let (id, zone, channel) = (
                item.id.clone(),
                item.time_zone.clone(),
                item.channel_id.clone(),
            );
            action(
                "Send now",
                Box::new(move |app| {
                    let paused = app
                        .state
                        .borrow()
                        .scheduled
                        .zones(&channel)
                        .and_then(ConversationZones::paused);
                    match paused {
                        Some(who) => app.confirm_send_now(id.clone(), who),
                        None => app.change_scheduled(id.clone(), Change::send_now(&zone)),
                    }
                }),
            );
            let moved = item.clone();
            action(
                "Reschedule",
                Box::new(move |app| {
                    let mut picker = app.picker(&app.state.borrow(), Some(&moved.channel_id));
                    picker.theirs = picker
                        .other
                        .as_ref()
                        .is_some_and(|(_, zone)| *zone == moved.time_zone);
                    app.open_schedule_dialog(Target::Reschedule(moved.id.clone()), picker);
                }),
            );
            let (id, text) = (item.id.clone(), item.text.clone());
            action(
                "Edit",
                Box::new(move |app| {
                    app.scheduling.borrow_mut().editing = Some((id.clone(), text.clone()));
                    app.state.borrow_mut().send_error = None;
                    app.render();
                }),
            );
            let id = item.id.clone();
            action(
                "Delete",
                Box::new(move |app| app.confirm_scheduled_delete(id.clone())),
            )
            .add_css_class("destructive-action");
        }
        let when = label(
            &item.when_line(mine, now, hour12),
            if item.failed() {
                &["error", "small"]
            } else {
                &["muted", "small"]
            },
        );
        when.set_xalign(0.0);
        when.set_wrap(true);
        row.append(&when);
        actions.set_halign(gtk::Align::Start);
        row.append(&actions);
        row
    }

    /// Edit's Save (or Return): the row's new text, keeping its time. An
    /// unchanged text just closes the field.
    fn save_scheduled_edit(self: &Rc<Self>) {
        let Some((id, text)) = self.scheduling.borrow().editing.clone() else {
            return;
        };
        let item = self.state.borrow().scheduled.get(&id).cloned();
        let Some(item) = item else {
            self.scheduling.borrow_mut().editing = None;
            self.render();
            return;
        };
        if self.scheduling.borrow().busy.is_some() || !item.can_save(&text) {
            return;
        }
        if text == item.text {
            self.scheduling.borrow_mut().editing = None;
        } else {
            self.state.borrow_mut().send_error = None;
            self.change_scheduled(id, Change::Text(text));
        }
        self.render();
    }

    /// Send now to a one-to-one DM's recipient with Do Not Disturb on
    /// asks first, saying when it was going to send.
    fn confirm_send_now(self: &Rc<Self>, id: String, who: String) {
        let Some(item) = self.state.borrow().scheduled.get(&id).cloned() else {
            return;
        };
        let notice = item.send_now_notice(&who, &mine(), Timestamp::now(), hour12());
        let zone = item.time_zone.clone();
        self.confirm_scheduled("Send now?", &notice, "Send now", false, move |app| {
            app.change_scheduled(id.clone(), Change::send_now(&zone));
        });
    }

    /// Delete asks first.
    fn confirm_scheduled_delete(self: &Rc<Self>, id: String) {
        let Some(item) = self.state.borrow().scheduled.get(&id).cloned() else {
            return;
        };
        let notice = item.delete_notice(&mine(), Timestamp::now(), hour12());
        self.confirm_scheduled(
            "Delete scheduled message?",
            &notice,
            "Delete",
            true,
            move |app| app.change_scheduled(id.clone(), Change::Cancel),
        );
    }

    /// A question before an action on a scheduled message; Cancel starts
    /// focused, so Enter never confirms.
    fn confirm_scheduled(
        self: &Rc<Self>,
        title: &str,
        body: &str,
        confirm: &str,
        danger: bool,
        accept: impl Fn(&Rc<App>) + 'static,
    ) {
        #[allow(deprecated)]
        let dialog = gtk::MessageDialog::builder()
            .transient_for(&self.ui.window)
            .modal(true)
            .message_type(gtk::MessageType::Question)
            .text(title)
            .secondary_text(body)
            .build();
        dialog.add_css_class("caper");
        #[allow(deprecated)]
        {
            dialog.add_button("Cancel", gtk::ResponseType::Cancel);
            dialog.add_button(confirm, gtk::ResponseType::Accept);
            if let Some(button) = dialog.widget_for_response(gtk::ResponseType::Accept) {
                button.add_css_class(if danger {
                    "destructive-action"
                } else {
                    "suggested-action"
                });
            }
        }
        let app = self.clone();
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept {
                accept(&app);
            }
            dialog.close();
            app.focus_composer();
        });
        dialog.present();
        dialog.set_focus_visible(true);
        #[allow(deprecated)]
        if let Some(cancel) = dialog.widget_for_response(gtk::ResponseType::Cancel) {
            cancel.grab_focus();
        }
    }

    /// Sends a row's change; the row waits (its buttons off) for the
    /// answer.
    fn change_scheduled(&self, id: String, change: Change) {
        let state = self.state.borrow();
        if let Some(token) = state.token.clone() {
            self.scheduling.borrow_mut().busy = Some(id.clone());
            self.worker.send(Command::ChangeScheduled {
                epoch: state.epoch,
                token,
                id,
                change,
            });
        }
    }
}
