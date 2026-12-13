//! Scheduled messages (docs/media.md, "Scheduled messages"): the composer's
//! clock (and the forward picker's, beside Forward) opens the Schedule
//! message dialog (a calendar and time starting at the next whole hour, a
//! DM recipient's time and the Your time / Bob's time switch, or who else
//! it reaches); the bar above the composer has the conversation's pending
//! and failed messages under it, open when the conversation opens, with
//! Send now (which asks first when a DM's recipient has Do Not Disturb on),
//! Reschedule, Edit (in place) and Delete. The list itself and zone
//! arithmetic are `caper_client::scheduled`'s. A child of `app`, so it
//! reads and changes the app's state.

use super::{App, Compose, State, close_on_escape, named, rename};
use crate::images::Icon;
use crate::ui::label;
use caper_client::gateway::ProfileEvent;
use caper_client::scheduled::{
    self, Change, ConversationZones, Date, Picker, ScheduleRequest, ScheduledMessage, Timestamp,
};
use caper_client::worker::{Command, Event};
use gtk::{gio, glib, prelude::*};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

/// The open Schedule message dialog and what takes its conversation's
/// readers' zones once they load.
type OpenDialog = (gtk::Window, Rc<dyn Fn(&State)>);

/// The open dialog and list, and what they wait for.
#[derive(Default)]
pub(super) struct View {
    /// The open Schedule message dialog, refreshed as its conversation's
    /// zones arrive.
    dialog: Option<OpenDialog>,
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

/// What the Schedule message dialog picks a time for.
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

impl App {
    /// The clock and the bar's clicks.
    pub(super) fn connect_scheduling(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.ui.composer.schedule.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.open_schedule(Target::Compose, None);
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
                                state.scheduled.apply(item);
                                confirmed = Some((channel, request));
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
        if let Some((channel, request)) = confirmed {
            self.scheduled_done(&channel, &request);
        }
        self.refresh_schedule_dialog();
        self.render();
    }

    /// The open dialog takes its conversation's readers' zones as they
    /// load.
    fn refresh_schedule_dialog(&self) {
        let Some((_, refresh)) = self.scheduling.borrow().dialog.clone() else {
            return;
        };
        refresh(&self.state.borrow());
    }

    /// A schedule was accepted: the composer and its synced draft clear
    /// (its files stay staged for the scheduled message), its reply goes
    /// as a send's does, and the list above the composer opens to show it.
    fn scheduled_done(self: &Rc<Self>, channel: &str, request: &ScheduleRequest) {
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
        if here {
            self.scheduling.borrow_mut().collapsed = false;
        }
    }

    /// `Scheduled for <when>.` above the composer, briefly (after the
    /// forward picker's forwards).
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

    /// The picker for `channel`: your zone and its readers' zones if known.
    fn picker(&self, state: &State, channel: Option<&str>) -> Picker {
        Picker::new(
            scheduled::device_zone(),
            channel.and_then(|channel| state.scheduled.zones(channel)),
            Timestamp::now(),
        )
    }

    /// Schedule message's clock: the dialog, at once. For
    /// `Target::Forward`, `channel` is the one chosen destination (with
    /// several, no zones show); the composer's is the open conversation.
    pub(super) fn open_schedule(self: &Rc<Self>, target: Target, channel: Option<String>) {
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
        self.open_schedule_dialog(target, channel, None, false);
    }

    /// A time was picked in the dialog for `target`, in `zone`.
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

    /// The Schedule message dialog (and Reschedule's): a DM recipient's time
    /// and the Your time / <Name>'s time switch, an inline 7×6 month
    /// calendar (today through a year ahead), centered editable Hour :
    /// Minute inputs (plus an AM | PM segmented pill in 12-hour mode), and
    /// a recessed Local time for others card (or who else it reaches). It
    /// starts at `existing` while that is ahead, else at the next whole
    /// hour, and never shows a time that has passed: a committed change
    /// (or Schedule) that lands there moves to the next whole hour.
    /// `channel`'s readers' zones refresh it as they load; `theirs` starts
    /// the switch on the recipient's time.
    fn open_schedule_dialog(
        self: &Rc<Self>,
        target: Target,
        channel: Option<String>,
        existing: Option<Timestamp>,
        theirs: bool,
    ) {
        struct DialogState {
            picker: Picker,
            today: Date,
            min_day: Date,
            max_day: Date,
            view_year: i16,
            view_month: i8,
            selected: Date,
            hour: i8,
            minute: i8,
        }

        impl DialogState {
            /// The days on offer as of now, and the chosen time moved to
            /// the next whole hour if it is no longer ahead.
            fn settle(&mut self) {
                let now = Timestamp::now();
                let (today, max_day) = self.picker.days(now);
                self.today = today;
                self.min_day = today;
                self.max_day = max_day;
                let chosen = (self.selected, self.hour, self.minute);
                let snapped = self.picker.snap(chosen.0, chosen.1, chosen.2, now);
                if snapped != chosen {
                    self.show(snapped);
                }
            }

            /// Chooses `(date, hour, minute)` and shows its month.
            fn show(&mut self, (date, hour, minute): (Date, i8, i8)) {
                self.selected = date;
                self.view_year = date.year();
                self.view_month = date.month();
                self.hour = hour;
                self.minute = minute;
            }

            /// Today's morning has passed in the picked zone: AM is off.
            fn morning_passed(&self, now: Timestamp) -> bool {
                self.selected == self.today
                    && scheduled::wall_to_utc(self.picker.zone(), self.today, 12, 0)
                        .is_some_and(|noon| noon <= now)
            }
        }

        let (now, hour12) = (Timestamp::now(), hour12());
        let reschedule = matches!(target, Target::Reschedule(..));
        let mut picker = self.picker(&self.state.borrow(), channel.as_deref());
        picker.theirs = theirs && picker.other.is_some();
        let (today, max_day) = picker.days(now);
        let (start_day, start_hour, start_minute) = picker.initial_for(existing, now);
        let state = Rc::new(RefCell::new(DialogState {
            picker,
            today,
            min_day: today,
            max_day,
            view_year: start_day.year(),
            view_month: start_day.month(),
            selected: start_day,
            hour: start_hour,
            minute: start_minute,
        }));
        let syncing = Rc::new(Cell::new(false));

        // Over the forward picker when it asked.
        let parent = match target {
            Target::Forward => self.forward_picker_window(),
            _ => None,
        }
        .unwrap_or_else(|| self.ui.window.clone().upcast());
        let title_text = if reschedule {
            "Reschedule message"
        } else {
            "Schedule message"
        };
        let window = gtk::Window::builder()
            .transient_for(&parent)
            .modal(true)
            .title(title_text)
            .default_width(396)
            .resizable(false)
            .build();
        close_on_escape(&window);
        window.add_css_class("caper");
        window.add_css_class("dialog");
        window.add_css_class("schedule-dialog");

        let root = gtk::Box::new(gtk::Orientation::Vertical, 14);
        root.add_css_class("dialog-body");

        // Header: title + close button.
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let heading = label(title_text, &["dialog-title"]);
        heading.set_hexpand(true);
        header.append(&heading);
        let close: gtk::Button = named("GtkButton", "Close");
        close.set_tooltip_text(Some("Close"));
        close.set_child(Some(&self.images.icon_image(Icon::Close, "#b9bcbe", 16)));
        close.add_css_class("flat");
        close.add_css_class("tool");
        {
            let weak = window.downgrade();
            close.connect_clicked(move |_| {
                if let Some(window) = weak.upgrade() {
                    window.close();
                }
            });
        }
        header.append(&close);
        root.append(&header);

        // A 1:1 DM recipient's clock and the Your time / <Name>'s time
        // switch, rebuilt as the conversation's zones load.
        let switch_slot = gtk::Box::new(gtk::Orientation::Vertical, 8);
        switch_slot.set_visible(false);
        root.append(&switch_slot);

        // Inline 7×6 month calendar.
        let calendar = gtk::Box::new(gtk::Orientation::Vertical, 8);
        calendar.add_css_class("schedule-calendar");
        let cal_bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let month_label = label("", &["schedule-cal-month"]);
        month_label.set_xalign(0.0);
        month_label.set_hexpand(true);
        let today_btn = gtk::Button::with_label("Today");
        today_btn.add_css_class("schedule-cal-today");
        let prev_btn: gtk::Button = named("GtkButton", "Previous month");
        prev_btn.set_tooltip_text(Some("Previous month"));
        prev_btn.add_css_class("schedule-cal-step");
        prev_btn.set_child(Some(&self.images.icon_image(
            Icon::ChevronLeft,
            "#b9bcbe",
            15,
        )));
        let next_btn: gtk::Button = named("GtkButton", "Next month");
        next_btn.set_tooltip_text(Some("Next month"));
        next_btn.add_css_class("schedule-cal-step");
        next_btn.set_child(Some(&self.images.icon_image(
            Icon::ChevronRight,
            "#b9bcbe",
            15,
        )));
        cal_bar.append(&month_label);
        cal_bar.append(&today_btn);
        cal_bar.append(&prev_btn);
        cal_bar.append(&next_btn);
        calendar.append(&cal_bar);

        let weekdays = gtk::Grid::new();
        weekdays.add_css_class("schedule-cal-weekdays");
        weekdays.set_column_homogeneous(true);
        weekdays.set_column_spacing(2);
        for (col, day) in scheduled::WEEKDAY_SHORT.iter().enumerate() {
            let lbl = label(day, &["schedule-cal-weekday"]);
            lbl.set_halign(gtk::Align::Center);
            weekdays.attach(&lbl, col as i32, 0, 1, 1);
        }
        calendar.append(&weekdays);

        let grid = gtk::Grid::new();
        grid.add_css_class("schedule-cal-grid");
        grid.set_column_homogeneous(true);
        grid.set_row_homogeneous(true);
        grid.set_column_spacing(2);
        grid.set_row_spacing(2);
        let mut cell_widgets: Vec<(gtk::Button, gtk::Label, gtk::Box)> = Vec::with_capacity(42);
        for i in 0..42usize {
            let btn = gtk::Button::new();
            btn.add_css_class("schedule-cal-day");
            let inner = gtk::Box::new(gtk::Orientation::Vertical, 1);
            inner.set_halign(gtk::Align::Center);
            inner.set_valign(gtk::Align::Center);
            let num = label("", &["schedule-cal-num"]);
            num.set_halign(gtk::Align::Center);
            let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            dot.add_css_class("schedule-cal-dot");
            dot.set_halign(gtk::Align::Center);
            dot.set_visible(false);
            inner.append(&num);
            inner.append(&dot);
            btn.set_child(Some(&inner));
            grid.attach(&btn, (i % 7) as i32, (i / 7) as i32, 1, 1);
            cell_widgets.push((btn, num, dot));
        }
        let cell_widgets = Rc::new(cell_widgets);
        calendar.append(&grid);
        root.append(&calendar);

        // Hairline divider between calendar and Time row.
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        // Single horizontal Time row: "Time" over how far the picked day is
        // on the left, [HH] : [MM] [AM | PM] on the right.
        let time_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        time_row.add_css_class("schedule-time-row");
        let time_label = gtk::Box::new(gtk::Orientation::Vertical, 0);
        time_label.set_hexpand(true);
        time_label.set_valign(gtk::Align::Center);
        time_label.append(&label("Time", &["schedule-time-label"]));
        let day_hint = label("", &["schedule-day-hint"]);
        time_label.append(&day_hint);
        let hour_entry: gtk::Entry = named("GtkEntry", "Hour");
        hour_entry.add_css_class("schedule-time-input");
        gtk::prelude::EntryExt::set_alignment(&hour_entry, 0.5);
        hour_entry.set_max_length(2);
        hour_entry.set_width_chars(2);
        hour_entry.set_max_width_chars(2);
        hour_entry.set_input_purpose(gtk::InputPurpose::Digits);
        let colon = label(":", &["schedule-time-colon"]);
        let minute_entry: gtk::Entry = named("GtkEntry", "Minute");
        minute_entry.add_css_class("schedule-time-input");
        gtk::prelude::EntryExt::set_alignment(&minute_entry, 0.5);
        minute_entry.set_max_length(2);
        minute_entry.set_width_chars(2);
        minute_entry.set_max_width_chars(2);
        minute_entry.set_input_purpose(gtk::InputPurpose::Digits);
        time_row.append(&time_label);
        time_row.append(&hour_entry);
        time_row.append(&colon);
        time_row.append(&minute_entry);
        let ampm_buttons = if hour12 {
            let track = gtk::Box::new(gtk::Orientation::Horizontal, 2);
            track.add_css_class("schedule-ampm");
            track.set_homogeneous(true);
            let am = gtk::ToggleButton::with_label("AM");
            let pm = gtk::ToggleButton::with_label("PM");
            pm.set_group(Some(&am));
            track.append(&am);
            track.append(&pm);
            time_row.append(&track);
            Some((am, pm))
        } else {
            None
        };
        root.append(&time_row);

        // Recessed Local time for others card + optional quiet fallback notice.
        let locals_card = gtk::Box::new(gtk::Orientation::Vertical, 6);
        locals_card.add_css_class("schedule-locals");
        locals_card.set_visible(false);
        root.append(&locals_card);
        let fallback_notice = label("", &["muted", "small"]);
        fallback_notice.set_xalign(0.0);
        fallback_notice.set_wrap(true);
        fallback_notice.set_visible(false);
        root.append(&fallback_notice);

        let error = label("", &["error"]);
        error.set_wrap(true);
        error.set_xalign(0.0);
        error.set_visible(false);
        root.append(&error);

        let render_locals: Rc<dyn Fn()> = {
            let (state, locals_card, fallback_notice, error) = (
                state.clone(),
                locals_card.clone(),
                fallback_notice.clone(),
                error.clone(),
            );
            Rc::new(move || {
                error.set_label("");
                error.set_visible(false);
                while let Some(child) = locals_card.first_child() {
                    locals_card.remove(&child);
                }
                let st = state.borrow();
                let card =
                    scheduled::wall_to_utc(st.picker.zone(), st.selected, st.hour, st.minute)
                        .and_then(|at| st.picker.local_times_card(at, hour12));
                let Some(card) = card else {
                    locals_card.set_visible(false);
                    if let Some(notice) = &st.picker.notice {
                        fallback_notice.set_label(notice);
                        fallback_notice.set_visible(true);
                    } else {
                        fallback_notice.set_visible(false);
                    }
                    return;
                };
                fallback_notice.set_visible(false);
                let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                head.add_css_class("schedule-locals-head");
                let title = label(&card.title, &["schedule-locals-title"]);
                title.set_xalign(0.0);
                title.set_hexpand(true);
                head.append(&title);
                if let Some(badge) = &card.count_badge {
                    let count = label(badge, &["schedule-locals-count"]);
                    head.append(&count);
                }
                locals_card.append(&head);
                for (who, when) in &card.rows {
                    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                    let name = label(who, &["schedule-local-name"]);
                    name.set_xalign(0.0);
                    name.set_hexpand(true);
                    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    let time = label(when, &["schedule-local-time"]);
                    row.append(&name);
                    row.append(&time);
                    locals_card.append(&row);
                }
                if let Some(extra) = card.overflow_label() {
                    let more = label(&extra, &["schedule-locals-more"]);
                    more.set_xalign(0.0);
                    locals_card.append(&more);
                }
                locals_card.set_visible(true);
            })
        };

        let sync_time_widgets: Rc<dyn Fn()> = {
            let (state, syncing, hour_entry, minute_entry, ampm_buttons) = (
                state.clone(),
                syncing.clone(),
                hour_entry.clone(),
                minute_entry.clone(),
                ampm_buttons.clone(),
            );
            Rc::new(move || {
                syncing.set(true);
                let st = state.borrow();
                hour_entry.set_text(&scheduled::format_hour_input(st.hour, hour12));
                minute_entry.set_text(&scheduled::format_minute_input(st.minute));
                if let Some((am, pm)) = &ampm_buttons {
                    am.set_active(st.hour < 12);
                    pm.set_active(st.hour >= 12);
                    am.set_sensitive(!st.morning_passed(Timestamp::now()));
                }
                syncing.set(false);
            })
        };

        let render_calendar: Rc<dyn Fn()> = {
            let (state, month_label, today_btn, prev_btn, next_btn, cell_widgets, day_hint) = (
                state.clone(),
                month_label.clone(),
                today_btn.clone(),
                prev_btn.clone(),
                next_btn.clone(),
                cell_widgets.clone(),
                day_hint.clone(),
            );
            Rc::new(move || {
                let st = state.borrow();
                let hint = scheduled::day_hint(st.selected, st.today);
                day_hint.set_label(&hint);
                rename(day_hint.upcast_ref(), &hint);
                month_label.set_label(&scheduled::month_year_label(st.view_year, st.view_month));
                today_btn.set_visible(
                    st.view_year != st.today.year() || st.view_month != st.today.month(),
                );
                prev_btn.set_sensitive(scheduled::can_step_month(
                    st.view_year,
                    st.view_month,
                    -1,
                    st.min_day,
                    st.max_day,
                ));
                next_btn.set_sensitive(scheduled::can_step_month(
                    st.view_year,
                    st.view_month,
                    1,
                    st.min_day,
                    st.max_day,
                ));
                let cells = scheduled::calendar_cells(
                    st.view_year,
                    st.view_month,
                    st.today,
                    st.min_day,
                    st.max_day,
                );
                for (i, cell) in cells.iter().enumerate() {
                    let (btn, num, dot) = &cell_widgets[i];
                    let selected = cell.date == st.selected;
                    num.set_label(&cell.date.day().to_string());
                    btn.set_sensitive(cell.selectable);
                    rename(
                        btn.upcast_ref(),
                        &scheduled::date_label(cell.date, st.today),
                    );
                    if cell.outside {
                        btn.add_css_class("outside");
                    } else {
                        btn.remove_css_class("outside");
                    }
                    if cell.is_today {
                        btn.add_css_class("today");
                    } else {
                        btn.remove_css_class("today");
                    }
                    if selected {
                        btn.add_css_class("selected");
                    } else {
                        btn.remove_css_class("selected");
                    }
                    dot.set_visible(cell.is_today && !selected);
                }
            })
        };

        let render_all: Rc<dyn Fn()> = {
            let (render_calendar, sync_time_widgets, render_locals) = (
                render_calendar.clone(),
                sync_time_widgets.clone(),
                render_locals.clone(),
            );
            Rc::new(move || {
                render_calendar();
                sync_time_widgets();
                render_locals();
            })
        };

        // The typed hour and minute, then the next whole hour if that time
        // has passed.
        let commit_entries: Rc<dyn Fn()> = {
            let (state, hour_entry, minute_entry, render_all) = (
                state.clone(),
                hour_entry.clone(),
                minute_entry.clone(),
                render_all.clone(),
            );
            Rc::new(move || {
                {
                    let mut st = state.borrow_mut();
                    let h = hour_entry.text();
                    st.hour = scheduled::commit_hour_input(&h, hour12, st.hour >= 12, st.hour);
                    let m = minute_entry.text();
                    st.minute = scheduled::commit_minute_input(&m, st.minute);
                    st.settle();
                }
                render_all();
            })
        };

        // The switch moves the shown time to the other side's clock,
        // keeping its instant.
        let on_switch: Rc<dyn Fn(bool)> = {
            let (state, commit_entries, render_all) =
                (state.clone(), commit_entries.clone(), render_all.clone());
            Rc::new(move |side| {
                if state.borrow().picker.theirs == side {
                    return;
                }
                commit_entries();
                {
                    let mut st = state.borrow_mut();
                    let (sel, hr, min) = (st.selected, st.hour, st.minute);
                    let moved =
                        st.picker
                            .switch_zone_keeping_instant(side, sel, hr, min, Timestamp::now());
                    st.show(moved);
                    st.settle();
                }
                render_all();
            })
        };

        let render_switch: Rc<dyn Fn()> = {
            let (state, switch_slot, on_switch) =
                (state.clone(), switch_slot.clone(), on_switch.clone());
            Rc::new(move || {
                while let Some(child) = switch_slot.first_child() {
                    switch_slot.remove(&child);
                }
                let st = state.borrow();
                let Some((yours, theirs)) = st.picker.switch() else {
                    switch_slot.set_visible(false);
                    return;
                };
                if let Some(line) = st.picker.their_now(Timestamp::now(), hour12) {
                    let status = label(&line, &["muted", "small"]);
                    status.set_xalign(0.0);
                    switch_slot.append(&status);
                }
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
                row.add_css_class("schedule-switch");
                row.set_homogeneous(true);
                let first = gtk::ToggleButton::with_label(&yours);
                let second = gtk::ToggleButton::with_label(&theirs);
                second.set_group(Some(&first));
                first.set_active(!st.picker.theirs);
                second.set_active(st.picker.theirs);
                for (button, side) in [(&first, false), (&second, true)] {
                    let on_switch = on_switch.clone();
                    button.connect_toggled(move |button| {
                        if button.is_active() {
                            on_switch(side);
                        }
                    });
                    row.append(button);
                }
                switch_slot.append(&row);
                switch_slot.set_visible(true);
            })
        };

        // The conversation's readers' zones, as they load: the switch, the
        // local times and who else it reaches follow.
        let refresh: Rc<dyn Fn(&State)> = {
            let (state, render_switch, render_all) =
                (state.clone(), render_switch.clone(), render_all.clone());
            Rc::new(move |app_state: &State| {
                {
                    let mut st = state.borrow_mut();
                    let mut next = Picker::new(
                        scheduled::device_zone(),
                        channel
                            .as_deref()
                            .and_then(|channel| app_state.scheduled.zones(channel)),
                        Timestamp::now(),
                    );
                    next.theirs = st.picker.theirs && next.other.is_some();
                    if next == st.picker {
                        return;
                    }
                    // The same instant on the new side's clock.
                    if next.zone() != st.picker.zone()
                        && let Some(at) = scheduled::wall_to_utc(
                            st.picker.zone(),
                            st.selected,
                            st.hour,
                            st.minute,
                        )
                    {
                        st.show(scheduled::wall(at, next.zone()));
                    }
                    st.picker = next;
                    st.settle();
                }
                render_switch();
                render_all();
            })
        };

        // Wire calendar navigation buttons.
        {
            let (state, render_all) = (state.clone(), render_all.clone());
            today_btn.connect_clicked(move |_| {
                {
                    let mut st = state.borrow_mut();
                    st.selected = st.today;
                    st.view_year = st.today.year();
                    st.view_month = st.today.month();
                    st.settle();
                }
                render_all();
            });
        }
        for (btn, delta) in [(&prev_btn, -1), (&next_btn, 1)] {
            let (state, render_calendar) = (state.clone(), render_calendar.clone());
            btn.connect_clicked(move |_| {
                {
                    let mut st = state.borrow_mut();
                    if scheduled::can_step_month(
                        st.view_year,
                        st.view_month,
                        delta,
                        st.min_day,
                        st.max_day,
                    ) {
                        (st.view_year, st.view_month) =
                            scheduled::shift_month(st.view_year, st.view_month, delta);
                    }
                }
                render_calendar();
            });
        }

        // Wire day cell clicks.
        for i in 0..42usize {
            let (state, render_all) = (state.clone(), render_all.clone());
            cell_widgets[i].0.connect_clicked(move |_| {
                {
                    let mut st = state.borrow_mut();
                    let cells = scheduled::calendar_cells(
                        st.view_year,
                        st.view_month,
                        st.today,
                        st.min_day,
                        st.max_day,
                    );
                    let cell = cells[i];
                    if !cell.selectable {
                        return;
                    }
                    st.selected = cell.date;
                    st.view_year = cell.date.year();
                    st.view_month = cell.date.month();
                    st.settle();
                }
                render_all();
            });
        }

        // Wire keyboard arrow navigation across the calendar grid.
        {
            let keys = gtk::EventControllerKey::new();
            let (state, cell_widgets, render_all) =
                (state.clone(), cell_widgets.clone(), render_all.clone());
            keys.connect_key_pressed(move |_, key, _, _| {
                let delta = match key {
                    gtk::gdk::Key::Left | gtk::gdk::Key::KP_Left => -1,
                    gtk::gdk::Key::Right | gtk::gdk::Key::KP_Right => 1,
                    gtk::gdk::Key::Up | gtk::gdk::Key::KP_Up => -7,
                    gtk::gdk::Key::Down | gtk::gdk::Key::KP_Down => 7,
                    _ => return glib::Propagation::Proceed,
                };
                let focus_idx = {
                    let mut st = state.borrow_mut();
                    let Some(next) =
                        scheduled::shift_day_clamped(st.selected, delta, st.min_day, st.max_day)
                    else {
                        return glib::Propagation::Stop;
                    };
                    st.selected = next;
                    st.view_year = next.year();
                    st.view_month = next.month();
                    st.settle();
                    let cells = scheduled::calendar_cells(
                        st.view_year,
                        st.view_month,
                        st.today,
                        st.min_day,
                        st.max_day,
                    );
                    cells.iter().position(|c| c.date == st.selected)
                };
                render_all();
                if let Some(idx) = focus_idx {
                    cell_widgets[idx].0.grab_focus();
                }
                glib::Propagation::Stop
            });
            grid.add_controller(keys);
        }

        // Wire Hour & Minute numeric entries (digit filter, select-all, blur clamp, arrows, wheel).
        {
            let (state, syncing, render_locals) =
                (state.clone(), syncing.clone(), render_locals.clone());
            hour_entry.connect_changed(move |entry| {
                if syncing.get() {
                    return;
                }
                let raw = entry.text();
                let digits: String = raw.chars().filter(char::is_ascii_digit).take(2).collect();
                if digits != raw.as_str() {
                    syncing.set(true);
                    entry.set_text(&digits);
                    entry.set_position(digits.len() as i32);
                    syncing.set(false);
                }
                let updated = {
                    let mut st = state.borrow_mut();
                    if let Some(h24) = scheduled::parse_hour_live(&digits, hour12, st.hour >= 12) {
                        st.hour = h24;
                        true
                    } else {
                        false
                    }
                };
                if updated {
                    render_locals();
                }
            });
        }
        {
            let (state, syncing, render_locals) =
                (state.clone(), syncing.clone(), render_locals.clone());
            minute_entry.connect_changed(move |entry| {
                if syncing.get() {
                    return;
                }
                let raw = entry.text();
                let digits: String = raw.chars().filter(char::is_ascii_digit).take(2).collect();
                if digits != raw.as_str() {
                    syncing.set(true);
                    entry.set_text(&digits);
                    entry.set_position(digits.len() as i32);
                    syncing.set(false);
                }
                let updated = {
                    let mut st = state.borrow_mut();
                    if let Some(m) = scheduled::parse_minute_live(&digits) {
                        st.minute = m;
                        true
                    } else {
                        false
                    }
                };
                if updated {
                    render_locals();
                }
            });
        }
        for (entry, is_hour) in [(&hour_entry, true), (&minute_entry, false)] {
            let focus = gtk::EventControllerFocus::new();
            let weak = entry.downgrade();
            focus.connect_enter(move |_| {
                let weak = weak.clone();
                glib::idle_add_local_once(move || {
                    if let Some(entry) = weak.upgrade() {
                        entry.select_region(0, -1);
                    }
                });
            });
            let on_leave = commit_entries.clone();
            focus.connect_leave(move |_| on_leave());
            entry.add_controller(focus);

            {
                let keys = gtk::EventControllerKey::new();
                let (state, render_all, minute_weak) =
                    (state.clone(), render_all.clone(), minute_entry.downgrade());
                keys.connect_key_pressed(move |_, key, _, _| match key {
                    gtk::gdk::Key::Up
                    | gtk::gdk::Key::KP_Up
                    | gtk::gdk::Key::Down
                    | gtk::gdk::Key::KP_Down => {
                        let delta = if matches!(key, gtk::gdk::Key::Up | gtk::gdk::Key::KP_Up) {
                            1
                        } else {
                            -1
                        };
                        {
                            let mut st = state.borrow_mut();
                            if is_hour {
                                st.hour = scheduled::step_hour(st.hour, delta);
                            } else {
                                st.minute = scheduled::step_minute(st.minute, delta);
                            }
                            st.settle();
                        }
                        render_all();
                        glib::Propagation::Stop
                    }
                    gtk::gdk::Key::colon if is_hour => {
                        if let Some(min) = minute_weak.upgrade() {
                            min.grab_focus();
                        }
                        glib::Propagation::Stop
                    }
                    gtk::gdk::Key::a | gtk::gdk::Key::A | gtk::gdk::Key::p | gtk::gdk::Key::P
                        if hour12 =>
                    {
                        let pm = matches!(key, gtk::gdk::Key::p | gtk::gdk::Key::P);
                        {
                            let mut st = state.borrow_mut();
                            st.hour = scheduled::set_hour_pm(st.hour, pm);
                            st.settle();
                        }
                        render_all();
                        glib::Propagation::Stop
                    }
                    _ => glib::Propagation::Proceed,
                });
                entry.add_controller(keys);
            }

            {
                let scroll =
                    gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
                let (state, render_all) = (state.clone(), render_all.clone());
                scroll.connect_scroll(move |_, _, dy| {
                    if dy.abs() < 0.01 {
                        return glib::Propagation::Proceed;
                    }
                    let delta = if dy < 0.0 { 1 } else { -1 };
                    {
                        let mut st = state.borrow_mut();
                        if is_hour {
                            st.hour = scheduled::step_hour(st.hour, delta);
                        } else {
                            st.minute = scheduled::step_minute(st.minute, delta);
                        }
                        st.settle();
                    }
                    render_all();
                    glib::Propagation::Stop
                });
                entry.add_controller(scroll);
            }
        }

        // Wire AM | PM segmented toggle.
        if let Some((am, pm)) = &ampm_buttons {
            for (button, want_pm) in [(am, false), (pm, true)] {
                let (state, syncing, render_all) =
                    (state.clone(), syncing.clone(), render_all.clone());
                button.connect_toggled(move |button| {
                    if syncing.get() || !button.is_active() {
                        return;
                    }
                    {
                        let mut st = state.borrow_mut();
                        st.hour = scheduled::set_hour_pm(st.hour, want_pm);
                        st.settle();
                    }
                    // Not from inside the toggle's own signal.
                    let render_all = render_all.clone();
                    glib::idle_add_local_once(move || render_all());
                });
            }
        }

        let submit: Rc<dyn Fn()> = {
            let (app, weak, state, target, error, commit_entries) = (
                Rc::downgrade(self),
                window.downgrade(),
                state.clone(),
                target.clone(),
                error.clone(),
                commit_entries.clone(),
            );
            Rc::new(move || {
                // A time that passed while the dialog was open moves to the
                // next whole hour.
                commit_entries();
                let st = state.borrow();
                match st
                    .picker
                    .custom(st.selected, st.hour, st.minute, Timestamp::now())
                {
                    Ok(at) => {
                        let zone = st.picker.zone().to_owned();
                        drop(st);
                        if let Some(window) = weak.upgrade() {
                            window.close();
                        }
                        if let Some(app) = app.upgrade() {
                            app.picked(&target, at, zone);
                        }
                    }
                    Err(why) => {
                        error.set_label(why);
                        error.set_visible(true);
                    }
                }
            })
        };
        for entry in [&hour_entry, &minute_entry] {
            let run = submit.clone();
            entry.connect_activate(move |_| run());
        }

        // Initial render, then the zones as they load.
        render_switch();
        render_all();
        self.scheduling.borrow_mut().dialog = Some((window.clone(), refresh));
        {
            let app = Rc::downgrade(self);
            window.connect_destroy(move |window| {
                if let Some(app) = app.upgrade()
                    && let Ok(mut view) = app.scheduling.try_borrow_mut()
                    && view.dialog.as_ref().is_some_and(|(open, _)| open == window)
                {
                    view.dialog = None;
                }
            });
        }

        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_margin_top(4);
        buttons.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label("Cancel");
        {
            let weak = window.downgrade();
            cancel.connect_clicked(move |_| {
                if let Some(window) = weak.upgrade() {
                    window.close();
                }
            });
        }
        let primary = gtk::Button::with_label(if reschedule {
            "Reschedule"
        } else {
            "Schedule message"
        });
        primary.add_css_class("primary");
        {
            let run = submit.clone();
            primary.connect_clicked(move |_| run());
        }
        buttons.append(&cancel);
        buttons.append(&primary);
        root.append(&buttons);
        window.set_child(Some(&root));
        window.set_default_widget(Some(&primary));
        window.present();
        hour_entry.grab_focus();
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
        let wire = |button: &gtk::Button, run: Run| {
            button.add_css_class("flat");
            button.add_css_class("schedule-action");
            button.set_sensitive(!busy);
            let app = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(app) = app.upgrade() {
                    run(&app);
                }
            });
            actions.append(button);
        };
        let action = |text: &str, run: Run| {
            let button = gtk::Button::with_label(text);
            wire(&button, run);
            button
        };
        // Edit and Delete: an icon, named and with a tooltip.
        let icon_action = |icon: Icon, name: &str, run: Run| {
            let button: gtk::Button = named("GtkButton", name);
            button.set_tooltip_text(Some(name));
            button.set_child(Some(&self.images.icon_image(icon, "#b9bcbe", 16)));
            button.add_css_class("schedule-icon-action");
            wire(&button, run);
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
                // Formatted as the sent message will be, its spoilers
                // hidden until clicked.
                let body = crate::markup::Body::message(&preview, &[]);
                let revealed = Rc::new(RefCell::new(BTreeSet::new()));
                let text = label("", &["schedule-preview"]);
                let show = {
                    let (body, revealed) = (body.clone(), revealed.clone());
                    move |text: &gtk::Label| {
                        let blocks = body.blocks(&revealed.borrow());
                        let markup: Vec<String> =
                            blocks.into_iter().map(|(_, markup)| markup).collect();
                        text.set_markup(&markup.join(" "));
                    }
                };
                show(&text);
                rename(text.upcast_ref(), &body.plain());
                text.connect_activate_link(move |text, uri| {
                    let Some(index) = uri
                        .strip_prefix(crate::markup::SPOILER_LINK)
                        .and_then(|index| index.parse().ok())
                    else {
                        return glib::Propagation::Proceed;
                    };
                    revealed.borrow_mut().insert(index);
                    show(text);
                    glib::Propagation::Stop
                });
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
                    let theirs = app
                        .picker(&app.state.borrow(), Some(&moved.channel_id))
                        .other
                        .is_some_and(|(_, zone)| zone == moved.time_zone);
                    app.open_schedule_dialog(
                        Target::Reschedule(moved.id.clone()),
                        Some(moved.channel_id.clone()),
                        moved.at(),
                        theirs,
                    );
                }),
            );
            let (id, text) = (item.id.clone(), item.text.clone());
            icon_action(
                Icon::Pencil,
                "Edit",
                Box::new(move |app| {
                    app.scheduling.borrow_mut().editing = Some((id.clone(), text.clone()));
                    app.state.borrow_mut().send_error = None;
                    app.render();
                }),
            );
            let id = item.id.clone();
            icon_action(
                Icon::Trash,
                "Delete",
                Box::new(move |app| app.confirm_scheduled_delete(id.clone())),
            )
            .add_css_class("schedule-delete");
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
