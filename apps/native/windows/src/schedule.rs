//! Scheduled messages (docs/media.md, "Scheduled messages"), drawn like the
//! other cards over the conversation:
//!
//! - the composer's clock (and the forward picker's, beside Forward) opens
//!   **Schedule message**: up to three presets and Custom time…, with a
//!   one-to-one DM recipient's time and the Your time / Bob's time switch,
//!   or a channel's time-zone notice. From the forward picker the picker
//!   waits behind the card and comes back when it closes;
//! - Custom time… (and Reschedule) turns the card into a date and time
//!   picker (steppers) subtitled with the zone's long name; a past time is
//!   refused in place;
//! - the bar above the composer (`App::layout_note`) has the
//!   conversation's pending and failed messages under it (`Inline`), open
//!   when the conversation opens and collapsed or reopened by the bar,
//!   each with Send now (which asks first when a one-to-one DM's
//!   recipient has Do Not Disturb on), Reschedule, Edit (the row's text
//!   becomes a field with Cancel and Save) and Delete (which asks first).
//!
//! The list, presets and zone arithmetic are `caper_client::scheduled`'s;
//! `Live` keeps the list and sends the requests.
use crate::composer::{self, Composer};
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::overlay::{Dialog, Kind, Part, Rect, Tone, draw_button, height, layout, width};
use crate::{App, EV_FOCUS, EV_SCREEN};
use caper_client::scheduled::{
    self, Change, ConversationZones, Date, Picker, Preset, ScheduledMessage, Timestamp,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetCaretBlinkTime, KillTimer, SetTimer};
use windows::core::Result;

/// Hides `Scheduled for <when>.` above the composer.
pub const TIMER_SCHEDULE_NOTE: usize = 59;

// `Part::Schedule` slots.
const THEIR_NOW: u16 = 0;
const NOTICE: u16 = 1;
const YOURS: u16 = 2;
const THEIRS: u16 = 3;
const CUSTOM: u16 = 4;
const ALSO: u16 = 5;
const DATE_LABEL: u16 = 6;
const DATE: u16 = 7;
const DATE_PREV: u16 = 8;
const DATE_NEXT: u16 = 9;
const TIME_LABEL: u16 = 10;
const HOUR: u16 = 11;
const HOUR_DOWN: u16 = 12;
const HOUR_UP: u16 = 13;
const MINUTE: u16 = 14;
const MINUTE_DOWN: u16 = 15;
const MINUTE_UP: u16 = 16;
const HALF: u16 = 17;
/// Preset `k` (at most three).
const PRESET: u16 = 20;

const PAD: f32 = 20.0;
const BUTTON_H: f32 = 36.0;
const STEP: f32 = 32.0;
/// The minutes' step.
const MINUTES: i8 = 5;

/// What the card shows.
#[derive(Clone, PartialEq, Eq)]
pub enum Mode {
    /// Schedule message's presets and Custom time….
    Menu,
    /// The date and time picker.
    Custom,
    /// "Delete scheduled message?" for this one, and what it says.
    Confirm { id: String, notice: String },
    /// "Send now?" for this one, whose one-to-one DM recipient has Do
    /// Not Disturb on, and what it says.
    SendNow { id: String, notice: String },
}

/// What a picked time is for.
#[derive(Clone, PartialEq, Eq)]
pub enum Target {
    /// The composer's message (and its reply, if one is set).
    Compose,
    /// The forward picker's message, to each chosen destination.
    Forward,
    /// A scheduled message, by id, being moved.
    Reschedule(String),
}

pub struct View {
    pub mode: Mode,
    target: Target,
    /// The conversation whose readers' zones show (none for a forward to
    /// several destinations).
    channel: Option<String>,
    /// The forward picker this card was opened from, shown again when it
    /// closes.
    behind: Option<Box<Dialog>>,
    picker: Picker,
    hour12: bool,
    presets: Vec<Preset>,
    days: Vec<Date>,
    day: usize,
    hour: i8,
    minute: i8,
    pub focus: Part,
}

impl View {
    fn new(mode: Mode, channel: Option<String>, picker: Picker) -> Self {
        let mut v = Self {
            mode,
            target: Target::Compose,
            channel,
            behind: None,
            picker,
            hour12: scheduled::device_hour12(),
            presets: Vec::new(),
            days: Vec::new(),
            day: 0,
            hour: 9,
            minute: 0,
            focus: Part::Close,
        };
        v.rebuild(false);
        v
    }

    /// The presets and days for the picker's zone; `reset` puts the custom
    /// choice back at its start (the next whole hour at least an hour away).
    fn rebuild(&mut self, reset: bool) {
        let now = Timestamp::now();
        self.presets = self.picker.presets(now, self.hour12);
        let (first, last) = self.picker.days(now);
        let chosen = self.days.get(self.day).copied();
        self.days = vec![first];
        while let Some(next) = self
            .days
            .last()
            .and_then(|day| day.tomorrow().ok())
            .filter(|day| *day <= last)
        {
            self.days.push(next);
        }
        if reset || chosen.is_none() {
            let (date, hour, minute) = self.picker.initial(now);
            self.day = self.days.iter().position(|d| *d == date).unwrap_or(0);
            self.hour = hour;
            self.minute = minute;
        } else {
            self.day = chosen
                .and_then(|c| self.days.iter().position(|d| *d == c))
                .unwrap_or(0);
        }
    }

    fn chosen(&self) -> (Date, i8, i8) {
        (
            self.days[self.day.min(self.days.len() - 1)],
            self.hour,
            self.minute,
        )
    }
}

/// Whether a slot is text rather than a button (for drawing and UIA).
pub fn is_text(k: u16) -> bool {
    matches!(
        k,
        THEIR_NOW | NOTICE | ALSO | DATE_LABEL | DATE | TIME_LABEL | HOUR | MINUTE
    )
}

fn button(p: Part) -> bool {
    match p {
        Part::Close | Part::Cancel | Part::Primary => true,
        Part::Schedule(k) => !is_text(k),
        _ => false,
    }
}

fn stepper(k: u16) -> Option<Icon> {
    match k {
        DATE_PREV | HOUR_DOWN | MINUTE_DOWN => Some(Icon::ChevronLeft),
        DATE_NEXT | HOUR_UP | MINUTE_UP => Some(Icon::ChevronRight),
        _ => None,
    }
}

impl Dialog {
    fn view(&self) -> &View {
        self.schedule.as_ref().unwrap()
    }

    /// A part's text: what it draws and what screen readers hear.
    pub fn schedule_name(&self, p: Part) -> String {
        let v = self.view();
        let (now, hour12) = (Timestamp::now(), v.hour12);
        match p {
            Part::Title => match (&v.mode, &v.target) {
                (Mode::Confirm { .. }, _) => "Delete scheduled message?".into(),
                (Mode::SendNow { .. }, _) => "Send now?".into(),
                (Mode::Custom, Target::Reschedule(_)) => "Reschedule message".into(),
                _ => "Schedule message".into(),
            },
            Part::Note => match &v.mode {
                Mode::Confirm { notice, .. } | Mode::SendNow { notice, .. } => notice.clone(),
                _ => String::new(),
            },
            Part::Close => "Close".into(),
            Part::Cancel => "Cancel".into(),
            Part::Primary => match (&v.mode, &v.target) {
                (Mode::Confirm { .. }, _) => "Delete".into(),
                (Mode::SendNow { .. }, _) => "Send now".into(),
                (_, Target::Reschedule(_)) => "Reschedule".into(),
                _ => "Schedule message".into(),
            },
            Part::Error => self.error.clone().unwrap_or_default(),
            Part::Schedule(k) => {
                let (day, hour, minute) = v.chosen();
                match k {
                    THEIR_NOW => v.picker.their_now(now, hour12).unwrap_or_default(),
                    NOTICE => v.picker.notice.clone().unwrap_or_default(),
                    YOURS => v.picker.switch().map(|s| s.0).unwrap_or_default(),
                    THEIRS => v.picker.switch().map(|s| s.1).unwrap_or_default(),
                    CUSTOM => "Custom time\u{2026}".into(),
                    ALSO => scheduled::wall_to_utc(v.picker.zone(), day, hour, minute)
                        .map(|at| {
                            let rows = v.picker.local_times(at, hour12);
                            if rows.is_empty() {
                                return v.picker.notice.clone().unwrap_or_default();
                            }
                            let mut lines = Vec::with_capacity(rows.len() + 1);
                            let heading = if v.picker.other_zone_count >= 2 {
                                format!(
                                    "Local time for others ({} other time zones)",
                                    v.picker.other_zone_count
                                )
                            } else {
                                "Local time for others".into()
                            };
                            lines.push(heading);
                            for (who, when) in rows {
                                lines.push(format!("{who}: {when}"));
                            }
                            lines.join("\n")
                        })
                        .unwrap_or_default(),
                    DATE_LABEL => "Date".into(),
                    DATE => scheduled::date_label(day, v.days[0]),
                    DATE_PREV => "Previous day".into(),
                    DATE_NEXT => "Next day".into(),
                    TIME_LABEL => "Time".into(),
                    HOUR if hour12 => match hour % 12 {
                        0 => "12".into(),
                        h => h.to_string(),
                    },
                    HOUR => format!("{hour:02}"),
                    HOUR_DOWN => "Earlier hour".into(),
                    HOUR_UP => "Later hour".into(),
                    MINUTE => format!("{minute:02}"),
                    MINUTE_DOWN => "Earlier minute".into(),
                    MINUTE_UP => "Later minute".into(),
                    HALF => if hour < 12 { "AM" } else { "PM" }.into(),
                    k if (PRESET..PRESET + 3).contains(&k) => v
                        .presets
                        .get(usize::from(k - PRESET))
                        .map(|p| p.label.clone())
                        .unwrap_or_default(),
                    _ => String::new(),
                }
            }
            _ => String::new(),
        }
    }

    pub fn schedule_enabled(&self, p: Part) -> bool {
        button(p) && self.part_rect(p).is_some()
    }

    pub fn schedule_hit(&self, x: f32, y: f32) -> Option<Part> {
        let inside = |(rx, ry, rw, rh): Rect| x >= rx && x < rx + rw && y >= ry && y < ry + rh;
        self.parts
            .iter()
            .find(|(p, r)| button(*p) && inside(*r))
            .map(|(p, _)| *p)
    }

    /// Moves the keyboard focus to `p`.
    pub fn schedule_focus(&mut self, p: Part) {
        if !button(p) || self.part_rect(p).is_none() {
            return;
        }
        if let Some(v) = &mut self.schedule {
            v.focus = p;
        }
    }

    pub fn relayout_schedule(&mut self, g: &Gfx, w: f32, h: f32) -> Result<()> {
        let v = self.view();
        let mode = v.mode.clone();
        let cw = (w - 32.0).clamp(300.0, 400.0);
        let inner = cw - 2.0 * PAD;
        let mut parts: Vec<(Part, Rect)> = Vec::new();
        let mut y = 0.0;
        let text_h = |p: Part, format: &IDWriteTextFormat| -> Result<f32> {
            Ok(height(&layout(g, &self.schedule_name(p), format, inner)?))
        };
        let closable = mode == Mode::Menu;
        let title_w = if closable { inner - 40.0 } else { inner };
        parts.push((Part::Title, (0.0, y, title_w, 28.0)));
        y += 34.0;
        let text = |parts: &mut Vec<(Part, Rect)>, y: &mut f32, p: Part| -> Result<()> {
            if self.schedule_name(p).is_empty() {
                return Ok(());
            }
            let th = text_h(p, &g.formats.dialog_note)?;
            parts.push((p, (0.0, *y, inner, th)));
            *y += th + 6.0;
            Ok(())
        };
        let error = self.error.clone().filter(|e| !e.is_empty());
        let place_error = |parts: &mut Vec<(Part, Rect)>, y: &mut f32| -> Result<()> {
            if let Some(e) = &error {
                *y += 6.0;
                let eh = height(&layout(g, e, &g.formats.error, inner)?);
                parts.push((Part::Error, (0.0, *y, inner, eh)));
                *y += eh + 6.0;
            }
            Ok(())
        };
        match &mode {
            Mode::Menu => {
                text(&mut parts, &mut y, Part::Schedule(THEIR_NOW))?;
                if v.picker.switch().is_some() {
                    let half = (inner - 8.0) / 2.0;
                    parts.push((Part::Schedule(YOURS), (0.0, y, half, STEP)));
                    parts.push((Part::Schedule(THEIRS), (half + 8.0, y, half, STEP)));
                    y += STEP + 10.0;
                }
                for k in 0..v.presets.len().min(3) as u16 {
                    let p = Part::Schedule(PRESET + k);
                    let th = text_h(p, &g.formats.menu_item)?;
                    let rh = (th + 16.0).max(BUTTON_H);
                    parts.push((p, (0.0, y, inner, rh)));
                    y += rh + 2.0;
                }
                y += 6.0;
                parts.push((Part::Schedule(CUSTOM), (0.0, y, inner, BUTTON_H)));
                y += BUTTON_H;
                if !self.schedule_name(Part::Schedule(NOTICE)).is_empty() {
                    y += 8.0;
                    text(&mut parts, &mut y, Part::Schedule(NOTICE))?;
                }
            }
            Mode::Custom => {
                text(&mut parts, &mut y, Part::Schedule(THEIR_NOW))?;
                y += 4.0;
                parts.push((Part::Schedule(DATE_LABEL), (0.0, y, inner, 20.0)));
                y += 24.0;
                parts.push((Part::Schedule(DATE_PREV), (0.0, y, STEP, BUTTON_H)));
                parts.push((
                    Part::Schedule(DATE),
                    (STEP + 8.0, y, inner - 2.0 * (STEP + 8.0), BUTTON_H),
                ));
                parts.push((Part::Schedule(DATE_NEXT), (inner - STEP, y, STEP, BUTTON_H)));
                y += BUTTON_H + 12.0;
                parts.push((Part::Schedule(TIME_LABEL), (0.0, y, inner, 20.0)));
                y += 24.0;
                let mut x = 0.0;
                for (down, value, up) in
                    [(HOUR_DOWN, HOUR, HOUR_UP), (MINUTE_DOWN, MINUTE, MINUTE_UP)]
                {
                    parts.push((Part::Schedule(down), (x, y, STEP, BUTTON_H)));
                    parts.push((Part::Schedule(value), (x + STEP, y, 40.0, BUTTON_H)));
                    parts.push((Part::Schedule(up), (x + STEP + 40.0, y, STEP, BUTTON_H)));
                    x += 2.0 * STEP + 40.0 + 12.0;
                }
                if v.hour12 {
                    parts.push((Part::Schedule(HALF), (x, y, 56.0, BUTTON_H)));
                }
                y += BUTTON_H + 12.0;
                text(&mut parts, &mut y, Part::Schedule(ALSO))?;
            }
            Mode::Confirm { .. } | Mode::SendNow { .. } => text(&mut parts, &mut y, Part::Note)?,
        }
        place_error(&mut parts, &mut y)?;
        if mode != Mode::Menu {
            y += 20.0;
            let pw = (width(&layout(
                g,
                &self.schedule_name(Part::Primary),
                &g.formats.button,
                1e6,
            )?) + 24.0)
                .max(112.0);
            let cw = width(&layout(g, "Cancel", &g.formats.button, 1e6)?) + 24.0;
            parts.push((Part::Cancel, (inner - pw - 8.0 - cw, y, cw, BUTTON_H)));
            parts.push((Part::Primary, (inner - pw, y, pw, BUTTON_H)));
            y += BUTTON_H;
        }
        let card_h = y + 2.0 * PAD;
        let (cx, cy) = (
            ((w - cw) / 2.0).round(),
            ((h - card_h) / 2.0).max(24.0).round(),
        );
        self.card = (cx, cy, cw, card_h);
        self.body = self.card;
        self.scroll = 0.0;
        for (_, r) in &mut parts {
            r.0 += cx + PAD;
            r.1 += cy + PAD;
        }
        if closable {
            parts.push((Part::Close, (cx + cw - 48.0, cy + 14.0, 32.0, 32.0)));
        }
        self.parts = parts;
        let focus = self.view().focus;
        if self.part_rect(focus).is_none() || !button(focus) {
            let first = self
                .parts
                .iter()
                .map(|(p, _)| *p)
                .find(|p| button(*p) && *p != Part::Close)
                .unwrap_or(Part::Close);
            if let Some(v) = &mut self.schedule {
                v.focus = first;
            }
        }
        Ok(())
    }

    pub fn draw_schedule(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        let v = self.view();
        for &(p, (x, y, w, h)) in &self.parts {
            let state = if self.pressed == Some(p) {
                3
            } else if self.hover == Some(p) {
                2
            } else {
                1
            };
            let name = self.schedule_name(p);
            match p {
                Part::Title => {
                    let l = layout(g, &name, &g.formats.dialog_title, w)?;
                    crate::text::draw(dc, &l, x, y, &g.brushes.text);
                }
                Part::Close => {
                    if state > 1 {
                        fill_round(
                            dc,
                            rect(x, y, x + w, y + h),
                            crate::theme::RADIUS,
                            &g.brushes.hover,
                        );
                    }
                    icons::draw(
                        dc,
                        Icon::Close,
                        rect(x + 8.0, y + 8.0, x + w - 8.0, y + h - 8.0),
                        if state > 1 {
                            crate::theme::text()
                        } else {
                            crate::theme::text_muted()
                        },
                        1.0,
                    );
                }
                Part::Cancel => draw_button(g, dc, &name, (x, y, w, h), Tone::Secondary, state)?,
                Part::Primary => draw_button(
                    g,
                    dc,
                    &name,
                    (x, y, w, h),
                    if matches!(v.mode, Mode::Confirm { .. }) {
                        Tone::Danger
                    } else {
                        Tone::Primary
                    },
                    state,
                )?,
                Part::Error => {
                    let l = layout(g, &name, &g.formats.error, w)?;
                    crate::text::draw(dc, &l, x, y, &g.brushes.error);
                }
                Part::Note => {
                    let l = layout(g, &name, &g.formats.dialog_note, w)?;
                    crate::text::draw(dc, &l, x, y, &g.brushes.muted);
                }
                Part::Schedule(k) if is_text(k) => {
                    let (format, brush) = match k {
                        DATE | HOUR | MINUTE => (&g.formats.button, &g.brushes.text),
                        _ => (&g.formats.dialog_note, &g.brushes.muted),
                    };
                    let l = layout(g, &name, format, w)?;
                    let centred = matches!(k, DATE | HOUR | MINUTE);
                    let (tx, ty) = if centred {
                        (x + (w - width(&l)) / 2.0, y + (h - height(&l)) / 2.0)
                    } else {
                        (x, y)
                    };
                    if centred {
                        let field = rect(x, y, x + w, y + h);
                        stroke_round(dc, field, crate::theme::RADIUS, &g.brushes.border);
                    }
                    crate::text::draw(dc, &l, tx, ty, brush);
                }
                Part::Schedule(k) => {
                    let r = rect(x, y, x + w, y + h);
                    let selected =
                        (k == YOURS && !v.picker.theirs) || (k == THEIRS && v.picker.theirs);
                    let menu_row = k == CUSTOM || (PRESET..PRESET + 3).contains(&k);
                    if state > 1 {
                        fill_round(dc, r, crate::theme::RADIUS, &g.brushes.hover);
                    } else if !menu_row {
                        fill_round(dc, r, crate::theme::RADIUS, &g.brushes.surface);
                    }
                    if !menu_row {
                        stroke_round(
                            dc,
                            r,
                            crate::theme::RADIUS,
                            if selected {
                                &g.brushes.terracotta
                            } else {
                                &g.brushes.border
                            },
                        );
                    }
                    if v.focus == p {
                        stroke_round(
                            dc,
                            rect(x - 2.0, y - 2.0, x + w + 2.0, y + h + 2.0),
                            crate::theme::RADIUS + 2.0,
                            &g.brushes.terracotta,
                        );
                    }
                    if let Some(icon) = stepper(k) {
                        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
                        icons::draw(
                            dc,
                            icon,
                            rect(cx - 8.0, cy - 8.0, cx + 8.0, cy + 8.0),
                            crate::theme::text(),
                            1.0,
                        );
                    } else {
                        let format = if menu_row {
                            &g.formats.menu_item
                        } else {
                            &g.formats.button
                        };
                        let l = layout(g, &name, format, w - 24.0)?;
                        let tx = if menu_row {
                            x + 12.0
                        } else {
                            x + (w - width(&l)) / 2.0
                        };
                        crate::text::draw(dc, &l, tx, y + (h - height(&l)) / 2.0, &g.brushes.text);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl App {
    /// The clock stays visible while the open conversation can take a scheduled
    /// message, disabled until there is something to send (a reply schedules as
    /// a reply).
    pub fn schedule_shown(&self) -> bool {
        let Some(live) = &self.live else { return false };
        live.schedule_channel().is_some() && self.c.is_live()
    }

    /// Whether the clock is enabled (there is text or a staged file to schedule).
    pub fn schedule_enabled(&self) -> bool {
        let Some(live) = &self.live else { return false };
        self.schedule_shown()
            && (!String::from_utf16_lossy(&self.composer.text)
                .trim()
                .is_empty()
                || !live.open_drafts().is_empty())
    }

    /// The bar above the composer: `1 scheduled message · Tomorrow at
    /// 9:00 AM`, `N scheduled messages`, `· Not sent` when one failed.
    pub fn scheduled_bar_label(&self) -> Option<String> {
        let live = self.live.as_ref().filter(|_| self.c.is_live())?;
        let channel = live.schedule_channel()?;
        live.scheduled.bar(
            channel,
            &live.schedule_picker(Some(channel)).mine,
            Timestamp::now(),
            scheduled::device_hour12(),
        )
    }

    /// The composer's clock: Schedule message's menu.
    pub fn open_schedule_menu(&mut self) {
        if !self.schedule_enabled() {
            return;
        }
        let Some(live) = &mut self.live else { return };
        let Some(channel) = live.schedule_channel().map(str::to_owned) else {
            return;
        };
        live.report_zone();
        // Shown at once from what is known; the answer refreshes it.
        live.load_time_zones(&channel);
        let picker = live.schedule_picker(Some(&channel));
        let mut d = Dialog::new(Kind::Schedule, None, Default::default());
        d.schedule = Some(Box::new(View::new(Mode::Menu, Some(channel), picker)));
        self.open_dialog(d);
        self.dialog_changed();
        self.events |= EV_FOCUS;
    }

    /// The forward picker's clock: the same menu, with the one chosen
    /// destination's zones (none with several). The picker (`behind`)
    /// waits under the card and comes back when it closes.
    pub fn open_forward_schedule(&mut self, channel: Option<String>, behind: Dialog) {
        let Some(live) = &mut self.live else {
            self.dialog = Some(behind);
            return;
        };
        live.report_zone();
        if let Some(channel) = &channel {
            live.load_time_zones(channel);
        }
        let picker = live.schedule_picker(channel.as_deref());
        let mut v = View::new(Mode::Menu, channel, picker);
        v.target = Target::Forward;
        v.behind = Some(Box::new(behind));
        let mut d = Dialog::new(Kind::Schedule, None, Default::default());
        d.schedule = Some(Box::new(v));
        self.open_dialog(d);
        self.dialog_changed();
        self.events |= EV_FOCUS;
    }

    /// The schedule card closes back to the forward picker it was opened
    /// from, if it was. True when it did.
    pub fn restore_forward(&mut self) -> bool {
        let Some(behind) = self
            .dialog
            .as_mut()
            .and_then(|d| d.schedule.as_mut())
            .and_then(|v| v.behind.take())
        else {
            return false;
        };
        self.close_dialog();
        self.open_dialog(*behind);
        true
    }

    /// The list or a conversation's zones changed: an open card follows.
    pub fn refresh_schedule(&mut self) {
        let Some(live) = &self.live else { return };
        let Some(v) = self.dialog.as_mut().and_then(|d| d.schedule.as_mut()) else {
            return;
        };
        let theirs = v.picker.theirs;
        let mut picker = live.schedule_picker(v.channel.as_deref());
        picker.theirs = theirs && picker.other.is_some();
        if picker != v.picker {
            let zone_changed = picker.zone() != v.picker.zone();
            v.picker = picker;
            v.rebuild(zone_changed);
        }
        // A question about a message sent or deleted meanwhile goes.
        let asked = match &v.mode {
            Mode::Confirm { id, .. } | Mode::SendNow { id, .. } => Some(id),
            _ => None,
        };
        if asked.is_some_and(|id| live.scheduled.get(id).is_none()) {
            self.dismiss_dialog();
            return;
        }
        self.dialog_changed();
    }

    /// A time was picked (a preset or Custom time…) for `target`, in `zone`.
    fn schedule_picked(&mut self, target: Target, at: Timestamp, zone: String) {
        match target {
            Target::Compose => self.schedule_compose(at, zone),
            Target::Forward => self.schedule_forward(at, zone),
            Target::Reschedule(id) => {
                if let Some(live) = &self.live {
                    live.change_scheduled(
                        id,
                        Change::Move {
                            send_at: at,
                            time_zone: zone,
                        },
                    );
                }
            }
        }
    }

    /// Schedules the composer's message, as a reply when one is set; why
    /// not shows under the composer.
    fn schedule_compose(&mut self, at: Timestamp, zone: String) {
        let text = String::from_utf16_lossy(&self.composer.text)
            .trim()
            .to_owned();
        let reply = self.reply.as_ref().map(|r| r.target.id.clone());
        let Some(live) = &mut self.live else { return };
        if let Err(why) = live.schedule(text, reply, at, zone) {
            self.attach_error = Some(why.into());
        } else {
            self.attach_error = None;
        }
        self.dirty.layout = true;
        self.dirty.composer = true;
        self.events |= EV_SCREEN;
        self.need = true;
    }

    /// Clicks, Enter and UIA Invoke on the card's parts.
    pub fn schedule_activate(&mut self, p: Part) {
        let Some(d) = &mut self.dialog else { return };
        if !d.schedule_enabled(p) {
            return;
        }
        d.schedule_focus(p);
        d.error = None;
        let Some(v) = d.schedule.as_mut() else { return };
        match (p, v.mode.clone()) {
            (Part::Close | Part::Cancel, _) => return self.dismiss_dialog(),
            (Part::Primary, Mode::Confirm { id, .. }) => {
                self.dismiss_dialog();
                return self.change_scheduled_row(id, Change::Cancel);
            }
            (Part::Primary, Mode::SendNow { id, .. }) => {
                self.dismiss_dialog();
                return self.send_scheduled_now(&id);
            }
            (Part::Primary, Mode::Custom) => {
                let (day, hour, minute) = v.chosen();
                match v.picker.custom(day, hour, minute, Timestamp::now()) {
                    Ok(at) => {
                        let zone = v.picker.zone().to_owned();
                        let target = v.target.clone();
                        // Back to the forward picker, when it asked.
                        self.dismiss_dialog();
                        return self.schedule_picked(target, at, zone);
                    }
                    Err(why) => d.error = Some(why.into()),
                }
            }
            (Part::Schedule(k @ (YOURS | THEIRS)), _) => {
                v.picker.theirs = k == THEIRS;
                v.rebuild(true);
            }
            (Part::Schedule(CUSTOM), _) => {
                v.mode = Mode::Custom;
                v.rebuild(true);
            }
            (Part::Schedule(k), _) if (PRESET..PRESET + 3).contains(&k) => {
                let Some(preset) = v.presets.get(usize::from(k - PRESET)).cloned() else {
                    return;
                };
                let zone = v.picker.zone().to_owned();
                let target = v.target.clone();
                self.dismiss_dialog();
                return self.schedule_picked(target, preset.at, zone);
            }
            (Part::Schedule(DATE_PREV), _) => v.day = v.day.saturating_sub(1),
            (Part::Schedule(DATE_NEXT), _) => v.day = (v.day + 1).min(v.days.len() - 1),
            (Part::Schedule(HOUR_DOWN), _) => v.hour = (v.hour + 23) % 24,
            (Part::Schedule(HOUR_UP), _) => v.hour = (v.hour + 1) % 24,
            (Part::Schedule(MINUTE_DOWN), _) => {
                v.minute = (v.minute - v.minute % MINUTES + 60 - MINUTES) % 60;
            }
            (Part::Schedule(MINUTE_UP), _) => {
                v.minute = (v.minute - v.minute % MINUTES + MINUTES) % 60;
            }
            (Part::Schedule(HALF), _) => v.hour = (v.hour + 12) % 24,
            _ => return,
        }
        self.dialog_changed();
        self.events |= EV_FOCUS;
    }

    /// Keys on the card: Tab (and the arrows) move between its buttons,
    /// Enter and Space press the focused one, Escape closes.
    pub fn schedule_key(&mut self, vk: VIRTUAL_KEY, shift: bool) {
        let Some(d) = &mut self.dialog else { return };
        let Some(v) = &d.schedule else { return };
        let focus = v.focus;
        match vk {
            VK_ESCAPE => return self.dismiss_dialog(),
            VK_RETURN | VK_SPACE => return self.schedule_activate(focus),
            VK_TAB | VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT => {
                let back = shift && vk == VK_TAB || vk == VK_UP || vk == VK_LEFT;
                let choices: Vec<_> = d.parts().filter(|p| button(*p)).collect();
                if choices.is_empty() {
                    return;
                }
                let i = choices.iter().position(|p| *p == focus).unwrap_or(0);
                let n = choices.len();
                d.schedule_focus(choices[(i + if back { n - 1 } else { 1 }) % n]);
            }
            _ => return,
        }
        self.dialog_changed();
        self.events |= EV_FOCUS;
    }

    /// A schedule was accepted: the composer (or that conversation's
    /// draft) clears if it still holds what was scheduled, its reply goes
    /// as a send's does, the cleared draft syncs at once, and `Scheduled
    /// for <when>.` shows briefly.
    pub fn scheduled_done(
        &mut self,
        channel: &str,
        text: &str,
        reply: Option<&str>,
        at: Timestamp,
    ) {
        if self.ids.open.as_deref() == Some(channel) {
            if String::from_utf16_lossy(&self.composer.text).trim() == text {
                self.composer.set_text(Vec::new());
                self.composer_changed();
            }
            if reply.is_some() && self.reply.as_ref().map(|r| r.target.id.as_str()) == reply {
                self.cancel_reply();
            }
        } else if self.drafts.get(channel).trim() == text {
            self.drafts.set(channel, "");
        }
        self.flush_drafts();
        self.show_scheduled_for(at);
    }

    /// `Scheduled for <when>.` above the composer, briefly (after the
    /// composer's message or the forward picker's forwards).
    pub fn show_scheduled_for(&mut self, at: Timestamp) {
        let mine = scheduled::device_zone().unwrap_or_else(|| scheduled::FALLBACK_ZONE.into());
        self.schedule_note = Some(scheduled::confirmation(
            at,
            &mine,
            Timestamp::now(),
            scheduled::device_hour12(),
        ));
        let ms = scheduled::CONFIRMATION.as_millis() as u32;
        unsafe { SetTimer(Some(self.hwnd), TIMER_SCHEDULE_NOTE, ms, None) };
        self.scheduled_changed();
    }

    pub fn schedule_note_done(&mut self) {
        stop_note_timer(self.hwnd);
        self.schedule_note = None;
        self.scheduled_changed();
    }

    /// The bar and the clock follow the list.
    pub fn scheduled_changed(&mut self) {
        self.refresh_schedule();
        self.dirty.layout = true;
        self.dirty.composer = true;
        self.events |= EV_SCREEN;
        self.need = true;
    }
}

fn stop_note_timer(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_SCHEDULE_NOTE);
    }
}

// ---------------------------------------------------------------------------
// The list under the bar.

/// `Inline` slots: the bar itself (its keyboard focus), then row `k`'s
/// parts at `ROW + STRIDE * k + ROW_*`.
pub const BAR: u16 = 0;
const ROW: u16 = 10;
const STRIDE: u16 = 10;
const ROW_TEXT: u16 = 0;
const ROW_WHEN: u16 = 1;
const ROW_SEND: u16 = 2;
const ROW_MOVE: u16 = 3;
const ROW_EDIT: u16 = 4;
const ROW_DELETE: u16 = 5;
/// A reply's or forward's context, above its text.
const ROW_CONTEXT: u16 = 6;
/// The edited row's field, then its Cancel and Save.
const ROW_FIELD: u16 = 7;
const ROW_CANCEL: u16 = 8;
const ROW_SAVE: u16 = 9;

/// The list's gap under the bar, its inner padding, the height it stops
/// growing at (then its rows scroll, as web's), its buttons' height and
/// the edit field's padding.
const LIST_GAP: f32 = 6.0;
const LIST_PAD: f32 = 12.0;
const LIST_MAX: f32 = 280.0;
const ROW_BUTTON_H: f32 = 30.0;
const FIELD_PAD: f32 = 8.0;

fn slot(k: u16) -> Option<(usize, u16)> {
    (k >= ROW).then(|| (usize::from((k - ROW) / STRIDE), (k - ROW) % STRIDE))
}

fn row_part(row: usize, slot: u16) -> u16 {
    ROW + STRIDE * row as u16 + slot
}

/// Whether a list slot is text rather than a button or the field (for
/// drawing and UIA).
pub fn is_list_text(k: u16) -> bool {
    slot(k).is_some_and(|(_, s)| matches!(s, ROW_TEXT | ROW_WHEN | ROW_CONTEXT))
}

/// Whether a list slot is the edit field.
pub fn is_list_field(k: u16) -> bool {
    slot(k).is_some_and(|(_, s)| s == ROW_FIELD)
}

/// The scheduled messages bar's list, under it above the composer: the
/// conversation's pending and failed messages, open when the conversation
/// opens; the bar collapses and reopens it. Laid out in the note panel's
/// own coordinates (`App::layout_note`).
#[derive(Default)]
pub struct Inline {
    /// The conversation whose list it is: another one opens the list
    /// again and loads its zones.
    shown: Option<String>,
    collapsed: bool,
    /// The bar shows (not a waiting note or `Scheduled for …` in its place).
    visible: bool,
    items: Vec<ScheduledMessage>,
    /// The row being edited, by id; `field` holds its draft.
    editing: Option<String>,
    pub field: Composer,
    /// The row whose change is on its way.
    busy: Option<String>,
    mine: String,
    hour12: bool,
    /// The panel's width and the bar's height; the list's box under it
    /// (top and height), its rows' full height and how far they scroll.
    w: f32,
    bar_h: f32,
    body: (f32, f32),
    full: f32,
    scroll: f32,
    /// Row parts before scrolling, and the lines between rows.
    parts: Vec<(u16, Rect)>,
    seps: Vec<f32>,
    /// The field's text origin, before scrolling.
    field_origin: (f32, f32),
    pub hover: Option<u16>,
    /// The keyboard's part: the bar, a button or the field.
    pub focus: Option<u16>,
    /// The pointer is selecting in the field.
    pub dragging: bool,
}

impl Inline {
    /// The list shows under the bar.
    pub fn is_open(&self) -> bool {
        self.visible && self.shown.is_some() && !self.collapsed
    }

    fn item(&self, k: u16) -> Option<&ScheduledMessage> {
        self.items.get(slot(k)?.0)
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        self.items.iter().position(|item| item.id == id)
    }

    /// The laid-out row parts, in reading order (for UIA).
    pub fn parts(&self) -> impl Iterator<Item = u16> + '_ {
        self.parts.iter().map(|(k, _)| *k)
    }

    /// What the keyboard can reach, in Tab order: the bar, then each
    /// row's field and buttons.
    fn focusable(&self) -> Vec<u16> {
        let mut out = Vec::new();
        if self.visible && self.shown.is_some() {
            out.push(BAR);
        }
        out.extend(
            self.parts()
                .filter(|k| !is_list_text(*k) && self.enabled(*k)),
        );
        out
    }

    pub fn has(&self, k: u16) -> bool {
        self.parts.iter().any(|(p, _)| *p == k)
    }

    /// A part's text: what it draws and what screen readers hear.
    pub fn name(&self, k: u16) -> String {
        let (Some(item), Some((_, s))) = (self.item(k), slot(k)) else {
            return String::new();
        };
        match s {
            ROW_TEXT => item.preview().unwrap_or_default(),
            ROW_WHEN => item.when_line(&self.mine, Timestamp::now(), self.hour12),
            ROW_CONTEXT => item.context().unwrap_or_default(),
            ROW_SEND => "Send now".into(),
            ROW_MOVE => "Reschedule".into(),
            ROW_EDIT => "Edit".into(),
            ROW_DELETE => "Delete".into(),
            ROW_FIELD => "Scheduled message".into(),
            ROW_CANCEL => "Cancel".into(),
            ROW_SAVE if self.busy.as_ref() == Some(&item.id) => "Saving\u{2026}".into(),
            ROW_SAVE => "Save".into(),
            _ => String::new(),
        }
    }

    /// Buttons wait while their row's change is on its way; Save needs
    /// text it can send.
    pub fn enabled(&self, k: u16) -> bool {
        if k == BAR {
            return true;
        }
        let Some(item) = self.item(k) else {
            return false;
        };
        if self.busy.as_ref() == Some(&item.id) || is_list_text(k) {
            return false;
        }
        match slot(k) {
            Some((_, ROW_SAVE)) => item.can_save(&String::from_utf16_lossy(&self.field.text)),
            _ => true,
        }
    }

    /// A part's rectangle in the panel, scrolled (the bar unscrolled).
    pub fn rect(&self, k: u16) -> Option<Rect> {
        if k == BAR {
            return Some((0.0, 0.0, self.w, self.bar_h));
        }
        let &(_, (x, y, w, h)) = self.parts.iter().find(|(p, _)| *p == k)?;
        Some((x, y - self.scroll, w, h))
    }

    /// The bar, button or field at panel point (x, y).
    pub fn hit(&self, x: f32, y: f32) -> Option<u16> {
        let inside = |(rx, ry, rw, rh): Rect| x >= rx && x < rx + rw && y >= ry && y < ry + rh;
        if y < self.bar_h {
            return (self.visible && self.shown.is_some()).then_some(BAR);
        }
        let (top, h) = self.body;
        if y < top || y >= top + h {
            return None;
        }
        self.parts()
            .filter(|k| !is_list_text(*k))
            .find(|k| self.rect(*k).is_some_and(inside))
    }

    /// Scrolls the list so part `k` shows.
    fn reveal(&mut self, k: u16) {
        let Some(&(_, (_, y, _, h))) = self.parts.iter().find(|(p, _)| *p == k) else {
            return;
        };
        let (top, body_h) = self.body;
        if y - 8.0 < top + self.scroll {
            self.scroll = (y - 8.0 - top).max(0.0);
        } else if y + h + 8.0 > top + self.scroll + body_h {
            self.scroll = (y + h + 8.0 - top - body_h).min((self.full - body_h).max(0.0));
        }
    }

    /// Scrolls the rows by `dy`, within their height.
    pub fn scroll_by(&mut self, dy: f32) -> bool {
        let max = (self.full - self.body.1).max(0.0);
        let next = (self.scroll + dy).clamp(0.0, max);
        let moved = next != self.scroll;
        self.scroll = next;
        moved
    }

    /// The field's text origin in the panel, as drawn (scrolled, with the
    /// field's own scroll).
    pub fn field_origin(&self) -> (f32, f32) {
        let (x, y) = self.field_origin;
        (x, y - self.scroll - self.field.scroll())
    }

    /// The first two lines of a row's text, ending in `…` when there is
    /// more.
    fn preview_layout(g: &Gfx, text: &str, w: f32) -> Result<(IDWriteTextLayout, f32)> {
        let l = layout(g, text, &g.formats.dialog_note, w)?;
        let mut lines = [DWRITE_LINE_METRICS::default(); 3];
        let mut count = 0;
        unsafe {
            let _ = l.GetLineMetrics(Some(&mut lines), &mut count);
        }
        let mut h = height(&l);
        if count > 2 {
            h = lines[0].height + lines[1].height;
            unsafe {
                l.SetMaxHeight(h)?;
                let sign = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_WORD,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let ellipsis = g
                    .dwrite
                    .CreateEllipsisTrimmingSign(&g.formats.dialog_note)?;
                l.SetTrimming(&sign, &ellipsis)?;
            }
        }
        Ok((l, h))
    }

    /// Lays the rows out under the bar (`bar_h` high, None when the bar is
    /// not shown) in a panel `w` wide; returns the panel's height.
    fn layout(&mut self, g: &Gfx, w: f32, bar_h: Option<f32>) -> Result<f32> {
        self.visible = bar_h.is_some();
        self.w = w;
        self.bar_h = bar_h.unwrap_or(0.0);
        self.parts.clear();
        self.seps.clear();
        if !self.is_open() {
            self.body = (self.bar_h, 0.0);
            self.full = 0.0;
            self.scroll = 0.0;
            return Ok(self.bar_h);
        }
        let inner = w - 2.0 * LIST_PAD;
        let top = self.bar_h + LIST_GAP;
        let mut y = top;
        let text_h = |text: &str| -> Result<f32> {
            Ok(height(&layout(g, text, &g.formats.dialog_note, inner)?))
        };
        for k in 0..self.items.len() {
            if k > 0 {
                self.seps.push(y);
            }
            y += 10.0;
            let item = self.items[k].clone();
            let part = |s| row_part(k, s);
            if let Some(context) = item.context() {
                let h = text_h(&context)?;
                self.parts
                    .push((part(ROW_CONTEXT), (LIST_PAD, y, inner, h)));
                y += h + 2.0;
            }
            let editing = self.editing.as_ref() == Some(&item.id);
            if editing {
                let th = self.field.relayout_with(
                    g,
                    &g.formats.composer,
                    15.0,
                    inner - 2.0 * FIELD_PAD,
                )?;
                let fh = th.min(composer::LINE * composer::MAX_LINES) + 2.0 * FIELD_PAD;
                self.parts.push((part(ROW_FIELD), (LIST_PAD, y, inner, fh)));
                self.field_origin = (LIST_PAD + FIELD_PAD, y + FIELD_PAD);
                y += fh + 4.0;
            } else if let Some(preview) = item.preview() {
                let (_, h) = Self::preview_layout(g, &preview, inner)?;
                self.parts.push((part(ROW_TEXT), (LIST_PAD, y, inner, h)));
                y += h + 2.0;
            }
            let h = text_h(&self.name(part(ROW_WHEN)))?;
            self.parts.push((part(ROW_WHEN), (LIST_PAD, y, inner, h)));
            y += h + 6.0;
            let actions: &[u16] = if editing {
                &[ROW_CANCEL, ROW_SAVE]
            } else {
                &[ROW_SEND, ROW_MOVE, ROW_EDIT, ROW_DELETE]
            };
            let mut x = 0.0;
            for &a in actions {
                let p = part(a);
                let bw = width(&layout(g, &self.name(p), &g.formats.button, 1e6)?) + 20.0;
                if x > 0.0 && x + bw > inner {
                    x = 0.0;
                    y += ROW_BUTTON_H + 6.0;
                }
                self.parts.push((p, (LIST_PAD + x, y, bw, ROW_BUTTON_H)));
                x += bw + 6.0;
            }
            y += ROW_BUTTON_H + 10.0;
        }
        self.full = y - top;
        let body_h = self.full.min(LIST_MAX);
        self.body = (top, body_h);
        self.scroll = self.scroll.clamp(0.0, (self.full - body_h).max(0.0));
        Ok(top + body_h)
    }

    /// Draws the list under the bar (which `App::draw_note` draws), and
    /// the keyboard's ring on the bar.
    pub fn draw(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        if self.focus == Some(BAR) {
            stroke_round(
                dc,
                rect(1.0, 1.0, self.w - 1.0, self.bar_h - 1.0),
                10.0,
                &g.brushes.terracotta,
            );
        }
        if !self.is_open() {
            return Ok(());
        }
        let (top, h) = self.body;
        let w = self.w;
        let frame = rect(0.5, top + 0.5, w - 0.5, top + h - 0.5);
        fill_round(dc, frame, 10.0, &g.brushes.surface);
        stroke_round(dc, frame, 10.0, &g.brushes.border);
        unsafe {
            dc.PushAxisAlignedClip(&rect(0.0, top, w, top + h), D2D1_ANTIALIAS_MODE_ALIASED);
        }
        let drawn = self.draw_rows(g, dc);
        unsafe { dc.PopAxisAlignedClip() };
        drawn
    }

    fn draw_rows(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        for &y in &self.seps {
            let y = y - self.scroll;
            unsafe {
                dc.FillRectangle(&rect(1.0, y, self.w - 1.0, y + 1.0), &g.brushes.border);
            }
        }
        for &(k, _) in &self.parts {
            let Some((x, y, w, h)) = self.rect(k) else {
                continue;
            };
            let (Some(item), Some((_, s))) = (self.item(k), slot(k)) else {
                continue;
            };
            match s {
                ROW_TEXT => {
                    let (l, _) = Self::preview_layout(g, &self.name(k), w)?;
                    crate::text::draw(dc, &l, x, y, &g.brushes.text);
                }
                ROW_CONTEXT | ROW_WHEN => {
                    let l = layout(g, &self.name(k), &g.formats.dialog_note, w)?;
                    let brush = if s == ROW_WHEN && item.failed() {
                        &g.brushes.error
                    } else {
                        &g.brushes.muted
                    };
                    crate::text::draw(dc, &l, x, y, brush);
                }
                ROW_FIELD => {
                    let body = rect(x, y, x + w, y + h);
                    fill_round(dc, body, 10.0, &g.brushes.composer);
                    stroke_round(
                        dc,
                        body,
                        10.0,
                        if self.field.focused {
                            &g.brushes.terracotta
                        } else {
                            &g.brushes.border
                        },
                    );
                    unsafe {
                        dc.PushAxisAlignedClip(
                            &rect(x + 2.0, y + 2.0, x + w - 2.0, y + h - 2.0),
                            D2D1_ANTIALIAS_MODE_ALIASED,
                        );
                    }
                    let (ox, oy) = self.field_origin();
                    self.field.draw_text(g, dc, ox, oy, None);
                    unsafe { dc.PopAxisAlignedClip() };
                }
                _ => {
                    let state = if !self.enabled(k) {
                        0
                    } else if self.hover == Some(k) {
                        2
                    } else {
                        1
                    };
                    let tone = match s {
                        ROW_SAVE => Tone::Primary,
                        ROW_DELETE => Tone::DangerOutline,
                        _ => Tone::Secondary,
                    };
                    draw_button(g, dc, &self.name(k), (x, y, w, h), tone, state)?;
                    if self.focus == Some(k) {
                        stroke_round(
                            dc,
                            rect(x - 2.0, y - 2.0, x + w + 2.0, y + h + 2.0),
                            11.0,
                            &g.brushes.terracotta,
                        );
                    }
                }
            }
        }
        Ok(())
    }
}

impl App {
    /// Follows the open conversation's scheduled messages: another
    /// conversation's list opens, and its zones load (Send now asks first
    /// when a one-to-one DM's recipient has Do Not Disturb on); a row
    /// sent or deleted meanwhile is no longer edited.
    fn sync_scheduled_list(&mut self) {
        let live = self.live.as_ref().filter(|_| self.c.is_live());
        let channel = live.and_then(|l| l.schedule_channel()).map(str::to_owned);
        let items: Vec<ScheduledMessage> = match (live, &channel) {
            (Some(live), Some(channel)) => live.scheduled.in_channel(channel).cloned().collect(),
            _ => Vec::new(),
        };
        let shown = channel.filter(|_| !items.is_empty());
        let l = &mut self.scheduled_list;
        if l.shown != shown {
            l.shown = shown.clone();
            l.collapsed = false;
            l.editing = None;
            l.field = Composer::default();
            l.focus = None;
            l.hover = None;
            l.scroll = 0.0;
            if let (Some(live), Some(channel)) = (live, &shown) {
                live.load_time_zones(channel);
            }
        }
        if l.editing
            .as_ref()
            .is_some_and(|id| !items.iter().any(|item| item.id == *id))
        {
            l.editing = None;
            l.field = Composer::default();
        }
        l.items = items;
        l.mine = scheduled::device_zone().unwrap_or_else(|| scheduled::FALLBACK_ZONE.into());
        l.hour12 = scheduled::device_hour12();
        l.field.focused = l.focus.is_some_and(is_list_field);
    }

    /// Lays out the bar's list under the bar (`bar_h`, None when another
    /// note takes its place); returns the note panel's height.
    pub fn layout_scheduled_list(&mut self, w: f32, bar_h: Option<f32>) -> Result<f32> {
        self.sync_scheduled_list();
        let h = self.scheduled_list.layout(&self.g, w, bar_h)?;
        let l = &mut self.scheduled_list;
        if l.focus.is_some_and(|k| k != BAR && !l.has(k)) || (!l.visible && l.focus.is_some()) {
            l.focus = None;
            l.field.focused = false;
        }
        Ok(h)
    }

    /// The bar collapses or reopens its list.
    pub fn toggle_scheduled_list(&mut self) {
        let l = &mut self.scheduled_list;
        l.collapsed = !l.collapsed;
        if l.focus.is_some_and(|k| k != BAR) {
            l.focus = Some(BAR);
            l.field.focused = false;
        }
        self.scheduled_changed();
    }

    /// A list part's rectangle in client DIPs.
    pub fn scheduled_part_rect(&self, k: u16) -> Option<Rect> {
        let (nx, ny, _, _) = self.note_rect().filter(|_| self.note_bar)?;
        let (x, y, w, h) = self.scheduled_list.rect(k)?;
        Some((nx + x, ny + y, w, h))
    }

    /// The list part under client point (x, y).
    pub fn scheduled_list_at(&self, x: f32, y: f32) -> Option<u16> {
        let (nx, ny, nw, nh) = self.note_rect().filter(|_| self.note_bar)?;
        if x < nx || x >= nx + nw || y < ny || y >= ny + nh {
            return None;
        }
        self.scheduled_list.hit(x - nx, y - ny)
    }

    /// The list's buttons follow the pointer.
    pub fn track_scheduled_hover(&mut self) {
        let hover = self
            .pointer
            .and_then(|(x, y)| self.scheduled_list_at(x, y))
            .filter(|k| *k != BAR && !is_list_field(*k));
        if hover != self.scheduled_list.hover {
            self.scheduled_list.hover = hover;
            self.dirty.composer = true;
            self.need = true;
        }
    }

    /// The wheel over the list scrolls its rows. True when it took it.
    pub fn scheduled_wheel(&mut self, x: f32, y: f32, notches: f32) -> bool {
        let Some((nx, ny, nw, nh)) = self.note_rect().filter(|_| self.note_bar) else {
            return false;
        };
        let (top, h) = self.scheduled_list.body;
        if !self.scheduled_list.is_open()
            || x < nx
            || x >= nx + nw
            || y < ny + top
            || y >= ny + top + h
            || y >= ny + nh
        {
            return false;
        }
        if self.scheduled_list.scroll_by(-notches * 48.0) {
            self.scheduled_changed();
        }
        true
    }

    /// Clicks on the bar (which collapses or reopens the list) and the
    /// list's buttons and field. True when it took the click.
    pub fn scheduled_click(&mut self, x: f32, y: f32, shift: bool) -> bool {
        let Some((nx, ny, nw, nh)) = self.note_rect().filter(|_| self.note_bar) else {
            return false;
        };
        if x < nx || x >= nx + nw || y < ny || y >= ny + nh {
            return false;
        }
        match self.scheduled_list.hit(x - nx, y - ny) {
            Some(BAR) => self.toggle_scheduled_list(),
            Some(k) if is_list_field(k) => {
                self.focus_scheduled_part(k);
                let (ox, oy) = self.scheduled_list.field_origin();
                let f = &mut self.scheduled_list.field;
                let p = f.hit(x - nx - ox, y - ny - oy - f.scroll());
                f.move_to(p, shift);
                self.scheduled_list.dragging = true;
                self.scheduled_field_changed();
            }
            Some(k) => self.scheduled_list_activate(k),
            None => {}
        }
        true
    }

    /// Dragging from a click in the edit field selects (`scheduled_click`
    /// starts it; the button's release ends it). False when not dragging.
    pub fn scheduled_drag(&mut self, x: f32, y: f32) -> bool {
        if !self.scheduled_list.dragging {
            return false;
        }
        let Some((nx, ny, _, _)) = self.note_rect() else {
            return true;
        };
        let (ox, oy) = self.scheduled_list.field_origin();
        let f = &mut self.scheduled_list.field;
        let p = f.hit(x - nx - ox, y - ny - oy - f.scroll());
        if p != f.caret {
            f.move_to(p, true);
            self.scheduled_field_changed();
        }
        true
    }

    /// A click elsewhere takes the keyboard from the list.
    pub fn blur_scheduled_list(&mut self, x: f32, y: f32) {
        let on = self
            .note_rect()
            .filter(|_| self.note_bar)
            .is_some_and(|(nx, ny, nw, nh)| x >= nx && x < nx + nw && y >= ny && y < ny + nh);
        if !on && self.scheduled_list.focus.is_some() {
            self.drop_scheduled_focus();
        }
    }

    /// The list gives up the keyboard (the composer or another part takes
    /// it).
    pub fn drop_scheduled_focus(&mut self) {
        let l = &mut self.scheduled_list;
        if l.focus.take().is_some() {
            l.field.focused = false;
            l.field.end();
            self.dirty.composer = true;
            self.events |= EV_FOCUS;
            self.need = true;
        }
    }

    /// Gives the keyboard to list part `k` (the bar, a button or the
    /// field), keeping it in view.
    pub fn focus_scheduled_part(&mut self, k: u16) {
        if !self.scheduled_list.focusable().contains(&k) {
            return;
        }
        self.set_composer_focus(false);
        self.set_thread_focus(false);
        self.set_kb(None);
        self.set_jump_kb(false);
        self.clear_side_focus();
        let l = &mut self.scheduled_list;
        l.focus = Some(k);
        l.reveal(k);
        let field = is_list_field(k);
        if field && !l.field.focused {
            l.field.caret_on = true;
            unsafe {
                SetTimer(
                    Some(self.hwnd),
                    crate::TIMER_CARET,
                    GetCaretBlinkTime(),
                    None,
                );
            }
        }
        self.scheduled_list.field.focused = field;
        self.dirty.composer = true;
        self.events |= EV_FOCUS;
        self.need = true;
    }

    /// Shift+Tab from the composer reaches the list's last part first.
    /// True when there was one.
    pub fn focus_scheduled_last(&mut self) -> bool {
        match self.scheduled_list.focusable().last().copied() {
            Some(k) => {
                self.focus_scheduled_part(k);
                true
            }
            None => false,
        }
    }

    /// Tab from the history (or its toast) reaches the bar first. True
    /// when there was one.
    pub fn focus_scheduled_first(&mut self) -> bool {
        match self.scheduled_list.focusable().first().copied() {
            Some(k) => {
                self.focus_scheduled_part(k);
                true
            }
            None => false,
        }
    }

    /// Keys while the list has the keyboard: in the field, Return saves
    /// (Shift+Return starts a new line), Escape cancels and the editing
    /// keys edit; on a part, Tab and Shift+Tab move through the list (out
    /// to the composer, or back to the history), Return and Space press it
    /// and Escape returns to the composer. True when the key was taken.
    pub fn scheduled_list_key(&mut self, vk: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let Some(focus) = self.scheduled_list.focus else {
            return false;
        };
        if is_list_field(focus) && vk != VK_TAB {
            let row = slot(focus).map_or(0, |(r, _)| r);
            let f = &mut self.scheduled_list.field;
            match vk {
                VK_ESCAPE => {
                    self.cancel_scheduled_edit(row);
                    return true;
                }
                VK_RETURN if !shift => {
                    self.save_scheduled_edit();
                    return true;
                }
                VK_RETURN => f.insert(&['\n' as u16]),
                VK_UP | VK_DOWN if !ctrl => f.line_move(vk == VK_DOWN, shift),
                _ if ctrl && vk == VIRTUAL_KEY('C' as u16) => {
                    let text = f.copied();
                    if !text.is_empty() {
                        crate::set_clipboard(self.hwnd, &text);
                    }
                    return true;
                }
                _ if f.edit_key(self.hwnd, vk, ctrl, shift, true) => {}
                // Other plain keys stay in the field; shortcuts pass.
                _ => return !ctrl,
            }
            self.scheduled_field_changed();
            return true;
        }
        match vk {
            VK_TAB => {
                let parts = self.scheduled_list.focusable();
                let at = parts.iter().position(|k| *k == focus);
                let next = match (at, shift) {
                    (Some(i), false) => parts.get(i + 1).copied(),
                    (Some(i), true) => i.checked_sub(1).and_then(|i| parts.get(i).copied()),
                    (None, _) => None,
                };
                match next {
                    Some(k) => self.focus_scheduled_part(k),
                    None if !shift => {
                        self.drop_scheduled_focus();
                        self.set_composer_focus(true);
                    }
                    None => {
                        self.drop_scheduled_focus();
                        self.focus_before_scheduled_list();
                    }
                }
            }
            VK_RETURN | VK_SPACE => self.scheduled_list_activate(focus),
            VK_ESCAPE => {
                self.drop_scheduled_focus();
                self.set_composer_focus(true);
            }
            _ => return false,
        }
        true
    }

    /// The list's parts: the bar, Send now (asking first when the DM's
    /// recipient has Do Not Disturb on), Reschedule, Edit, Delete (asking
    /// first), and an edit's Cancel and Save.
    pub fn scheduled_list_activate(&mut self, k: u16) {
        if k == BAR {
            return self.toggle_scheduled_list();
        }
        if !self.scheduled_list.enabled(k) {
            return;
        }
        let (Some(item), Some((row, s))) = (self.scheduled_list.item(k).cloned(), slot(k)) else {
            return;
        };
        if s != ROW_FIELD {
            self.focus_scheduled_part(k);
        }
        self.attach_error = None;
        match s {
            ROW_SEND => {
                let paused = self.live.as_ref().and_then(|live| {
                    live.scheduled
                        .zones(&item.channel_id)
                        .and_then(ConversationZones::paused)
                });
                match paused {
                    Some(who) => {
                        let l = &self.scheduled_list;
                        let notice =
                            item.send_now_notice(&who, &l.mine, Timestamp::now(), l.hour12);
                        self.open_scheduled_card(
                            Mode::SendNow {
                                id: item.id.clone(),
                                notice,
                            },
                            &item,
                        );
                    }
                    None => self.send_scheduled_now(&item.id),
                }
            }
            ROW_MOVE => self.open_scheduled_card(Mode::Custom, &item),
            ROW_EDIT => {
                let l = &mut self.scheduled_list;
                l.editing = Some(item.id.clone());
                l.field = Composer::default();
                l.field.set_text(gfx::wide(&item.text));
                l.field.caret = l.field.text.len();
                l.field.anchor = l.field.caret;
                // Laid out with the field before it takes the keyboard.
                self.scheduled_changed();
                self.relayout_scheduled_now();
                self.focus_scheduled_part(row_part(row, ROW_FIELD));
            }
            ROW_DELETE => {
                let l = &self.scheduled_list;
                let notice = item.delete_notice(&l.mine, Timestamp::now(), l.hour12);
                let id = item.id.clone();
                self.open_scheduled_card(Mode::Confirm { id, notice }, &item);
            }
            ROW_CANCEL => self.cancel_scheduled_edit(row),
            ROW_SAVE => self.save_scheduled_edit(),
            _ => {}
        }
        self.scheduled_changed();
    }

    /// The note panel's layout at once, so a new part can take focus.
    fn relayout_scheduled_now(&mut self) {
        let (_, _, bw, _) = self.box_rect();
        let _ = self.layout_note(bw);
    }

    /// The card over the conversation for Reschedule (its date and time),
    /// Delete's question or Send now's.
    fn open_scheduled_card(&mut self, mode: Mode, item: &ScheduledMessage) {
        let Some(live) = &self.live else { return };
        let mut picker = live.schedule_picker(Some(&item.channel_id));
        let reschedule = mode == Mode::Custom;
        if reschedule {
            // Picked again in the zone it was picked in, when that is the
            // recipient's.
            picker.theirs = picker
                .other
                .as_ref()
                .is_some_and(|(_, zone)| *zone == item.time_zone);
        }
        let mut v = View::new(mode, Some(item.channel_id.clone()), picker);
        if reschedule {
            v.target = Target::Reschedule(item.id.clone());
            v.rebuild(true);
        }
        let mut d = Dialog::new(Kind::Schedule, None, Default::default());
        d.schedule = Some(Box::new(v));
        self.open_dialog(d);
        self.dialog_changed();
        self.events |= EV_FOCUS;
    }

    /// Sends one row's change; its buttons wait for the answer
    /// (`scheduled_settled`).
    pub fn change_scheduled_row(&mut self, id: String, change: Change) {
        let Some(live) = &self.live else { return };
        self.scheduled_list.busy = Some(id.clone());
        live.change_scheduled(id, change);
        self.scheduled_changed();
    }

    /// Send now: the current time, which the API sends at once.
    fn send_scheduled_now(&mut self, id: &str) {
        let zone = self
            .live
            .as_ref()
            .and_then(|live| live.scheduled.get(id))
            .map(|item| item.time_zone.clone());
        if let Some(zone) = zone {
            self.change_scheduled_row(id.to_owned(), Change::send_now(&zone));
        }
    }

    /// Edit's Save (or Return): the row's new text, keeping its time. An
    /// unchanged text just closes the field.
    fn save_scheduled_edit(&mut self) {
        let l = &self.scheduled_list;
        let Some(id) = l.editing.clone() else { return };
        let Some(item) = l.row_of(&id).and_then(|row| l.items.get(row)).cloned() else {
            return;
        };
        let text = String::from_utf16_lossy(&l.field.text);
        if l.busy.is_some() || !item.can_save(&text) {
            return;
        }
        if text == item.text {
            if let Some(row) = l.row_of(&id) {
                self.cancel_scheduled_edit(row);
            }
            return;
        }
        self.attach_error = None;
        self.change_scheduled_row(id, Change::Text(text));
    }

    /// Edit's Cancel (or Escape): the row shows its text again, and its
    /// Edit takes the keyboard.
    fn cancel_scheduled_edit(&mut self, row: usize) {
        let l = &mut self.scheduled_list;
        let had = l.focus.is_some();
        l.editing = None;
        l.field = Composer::default();
        l.focus = None;
        self.scheduled_changed();
        if had {
            self.relayout_scheduled_now();
            self.focus_scheduled_part(row_part(row, ROW_EDIT));
        }
    }

    /// A row's change was answered: its buttons are back, and a saved
    /// edit closes its field.
    pub fn scheduled_settled(&mut self, id: &str, saved: bool) {
        let l = &mut self.scheduled_list;
        if l.busy.as_deref() == Some(id) {
            l.busy = None;
        }
        if saved
            && l.editing.as_deref() == Some(id)
            && let Some(row) = l.row_of(id)
        {
            return self.cancel_scheduled_edit(row);
        }
        self.scheduled_changed();
    }

    /// After typing in the edit field: it lays out again and redraws.
    pub fn scheduled_field_changed(&mut self) {
        self.resume_caret();
        let l = &mut self.scheduled_list;
        l.field.caret_on = true;
        if let Some(k) = l.focus {
            l.reveal(k);
        }
        self.scheduled_changed();
    }
}
