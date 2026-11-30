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
//! - the bar above the composer (`App::layout_note`) opens the
//!   conversation's pending and failed messages, each with Send now,
//!   Reschedule, Edit and Delete (which asks first).
//!
//! The list, presets and zone arithmetic are `caper_client::scheduled`'s;
//! `Live` keeps the list and sends the requests.
use crate::gfx::{Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::overlay::{Dialog, Kind, Part, Rect, Tone, draw_button, height, layout, width};
use crate::{App, EV_FOCUS, EV_SCREEN};
use caper_client::scheduled::{self, Change, Date, Picker, Preset, ScheduledMessage, Timestamp};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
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
/// List row `k`'s parts: `ROW + 8k + ROW_*`.
const ROW: u16 = 100;
const ROW_TEXT: u16 = 0;
const ROW_WHEN: u16 = 1;
const ROW_SEND: u16 = 2;
const ROW_MOVE: u16 = 3;
const ROW_EDIT: u16 = 4;
const ROW_DELETE: u16 = 5;
/// A reply's or forward's context, above its text.
const ROW_CONTEXT: u16 = 6;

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
    /// The conversation's scheduled messages.
    List,
    /// "Delete scheduled message?" for this one, over the list.
    Confirm(String),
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
    items: Vec<ScheduledMessage>,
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
            items: Vec::new(),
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

    fn mine(&self) -> &str {
        &self.picker.mine
    }
}

/// Whether a slot is text rather than a button (for drawing and UIA).
pub fn is_text(k: u16) -> bool {
    match k {
        THEIR_NOW | NOTICE | ALSO | DATE_LABEL | DATE | TIME_LABEL | HOUR | MINUTE => true,
        k if k >= ROW => matches!((k - ROW) % 8, ROW_TEXT | ROW_WHEN | ROW_CONTEXT),
        _ => false,
    }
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
                (Mode::List, _) => "Scheduled messages".into(),
                (Mode::Confirm(_), _) => "Delete scheduled message?".into(),
                (Mode::Custom, Target::Reschedule(_)) => "Reschedule message".into(),
                _ => "Schedule message".into(),
            },
            Part::Note => match &v.mode {
                Mode::Confirm(_) => "It won\u{2019}t be sent.".into(),
                _ => v.picker.subtitle(now),
            },
            Part::Close => "Close".into(),
            Part::Cancel => "Cancel".into(),
            Part::Primary => match (&v.mode, &v.target) {
                (Mode::Confirm(_), _) => "Delete".into(),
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
                        .and_then(|at| v.picker.also(at, hour12))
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
                    k if k >= ROW => {
                        let Some(item) = v.items.get(usize::from((k - ROW) / 8)) else {
                            return String::new();
                        };
                        match (k - ROW) % 8 {
                            ROW_TEXT => {
                                let summary = item.summary();
                                if summary.chars().count() > 200 {
                                    format!(
                                        "{}\u{2026}",
                                        summary.chars().take(200).collect::<String>()
                                    )
                                } else {
                                    summary
                                }
                            }
                            ROW_WHEN => item.when_line(v.mine(), now, hour12),
                            ROW_CONTEXT => item.context().unwrap_or_default(),
                            ROW_SEND => "Send now".into(),
                            ROW_MOVE => "Reschedule".into(),
                            ROW_EDIT => "Edit".into(),
                            ROW_DELETE => "Delete".into(),
                            _ => String::new(),
                        }
                    }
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
            .find(|(p, r)| {
                button(*p) && inside(*r) && (!self.in_list_body(*p) || inside(self.body))
            })
            .map(|(p, _)| *p)
    }

    /// The list's rows scroll; everything else stays put.
    fn in_list_body(&self, p: Part) -> bool {
        self.view().mode == Mode::List && matches!(p, Part::Schedule(k) if k >= ROW)
    }

    /// Moves the keyboard focus to `p`, scrolling a list row into view.
    pub fn schedule_focus(&mut self, p: Part) {
        if !button(p) || self.part_rect(p).is_none() {
            return;
        }
        let in_body = self.in_list_body(p);
        if let Some(v) = &mut self.schedule {
            v.focus = p;
        }
        if in_body && let Some((_, y, _, h)) = self.part_rect(p) {
            if y < self.body.1 {
                self.scroll -= self.body.1 - y;
            } else if y + h > self.body.1 + self.body.3 {
                self.scroll += y + h - self.body.1 - self.body.3;
            }
        }
    }

    pub fn relayout_schedule(&mut self, g: &Gfx, w: f32, h: f32) -> Result<()> {
        let v = self.view();
        let mode = v.mode.clone();
        let cw = (w - 32.0).clamp(300.0, if mode == Mode::List { 480.0 } else { 400.0 });
        let inner = cw - 2.0 * PAD;
        let mut parts: Vec<(Part, Rect)> = Vec::new();
        let mut y = 0.0;
        let text_h = |p: Part, format: &IDWriteTextFormat| -> Result<f32> {
            Ok(height(&layout(g, &self.schedule_name(p), format, inner)?))
        };
        let closable = matches!(mode, Mode::Menu | Mode::List);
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
        let (mut body_top, mut body_h) = (0.0, 0.0);
        match &mode {
            Mode::Menu => {
                text(&mut parts, &mut y, Part::Schedule(THEIR_NOW))?;
                if v.picker.switch().is_some() {
                    let half = (inner - 8.0) / 2.0;
                    parts.push((Part::Schedule(YOURS), (0.0, y, half, STEP)));
                    parts.push((Part::Schedule(THEIRS), (half + 8.0, y, half, STEP)));
                    y += STEP + 10.0;
                }
                text(&mut parts, &mut y, Part::Schedule(NOTICE))?;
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
            }
            Mode::Custom => {
                text(&mut parts, &mut y, Part::Note)?;
                text(&mut parts, &mut y, Part::Schedule(THEIR_NOW))?;
                y += 6.0;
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
                y += BUTTON_H + 8.0;
                text(&mut parts, &mut y, Part::Schedule(ALSO))?;
            }
            Mode::List => {
                // Above the rows, which scroll.
                place_error(&mut parts, &mut y)?;
                body_top = y;
                for (k, _) in v.items.iter().enumerate() {
                    let base = ROW + 8 * k as u16;
                    y += 8.0;
                    if v.items[k].context().is_some() {
                        let p = Part::Schedule(base + ROW_CONTEXT);
                        let ch = text_h(p, &g.formats.dialog_note)?;
                        parts.push((p, (0.0, y, inner, ch)));
                        y += ch + 2.0;
                    }
                    let th = text_h(Part::Schedule(base + ROW_TEXT), &g.formats.dialog_note)?;
                    parts.push((Part::Schedule(base + ROW_TEXT), (0.0, y, inner, th)));
                    y += th + 2.0;
                    let wh = text_h(Part::Schedule(base + ROW_WHEN), &g.formats.dialog_note)?;
                    parts.push((Part::Schedule(base + ROW_WHEN), (0.0, y, inner, wh)));
                    y += wh + 6.0;
                    let mut x = 0.0;
                    let mut actions = vec![ROW_SEND, ROW_MOVE];
                    if v.items[k].editable() {
                        actions.push(ROW_EDIT);
                    }
                    actions.push(ROW_DELETE);
                    for a in actions {
                        let p = Part::Schedule(base + a);
                        let bw = width(&layout(g, &self.schedule_name(p), &g.formats.button, 1e6)?)
                            + 20.0;
                        if x > 0.0 && x + bw > inner {
                            x = 0.0;
                            y += 36.0;
                        }
                        parts.push((p, (x, y, bw, 30.0)));
                        x += bw + 6.0;
                    }
                    y += 30.0 + 8.0;
                }
                body_h = (y - body_top).min(420.0).min((h - 140.0).max(60.0));
            }
            Mode::Confirm(_) => text(&mut parts, &mut y, Part::Note)?,
        }
        if mode != Mode::List {
            place_error(&mut parts, &mut y)?;
        }
        if matches!(mode, Mode::Custom | Mode::Confirm(_)) {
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
        // A long list scrolls in its body; the card is the rest.
        let full = y;
        let shown = if mode == Mode::List {
            body_top + body_h
        } else {
            full
        };
        let card_h = shown + 2.0 * PAD;
        let (cx, cy) = (
            ((w - cw) / 2.0).round(),
            ((h - card_h) / 2.0).max(24.0).round(),
        );
        self.card = (cx, cy, cw, card_h);
        if mode == Mode::List {
            self.body = (cx + PAD, cy + PAD + body_top, inner, body_h);
            self.scroll = self.scroll.clamp(0.0, (full - body_top - body_h).max(0.0));
        } else {
            self.body = self.card;
            self.scroll = 0.0;
        }
        let list = mode == Mode::List;
        let scroll = self.scroll;
        for (p, r) in &mut parts {
            r.0 += cx + PAD;
            r.1 += cy + PAD;
            if list && matches!(p, Part::Schedule(k) if *k >= ROW) {
                r.1 -= scroll;
            }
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
            let clip = self.in_list_body(p);
            unsafe {
                if clip {
                    dc.PushAxisAlignedClip(
                        &rect(
                            self.body.0,
                            self.body.1,
                            self.body.0 + self.body.2,
                            self.body.1 + self.body.3,
                        ),
                        D2D1_ANTIALIAS_MODE_ALIASED,
                    );
                }
            }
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
                    if matches!(v.mode, Mode::Confirm(_)) {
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
                        k if k >= ROW && (k - ROW) % 8 == ROW_TEXT => {
                            (&g.formats.dialog_note, &g.brushes.text)
                        }
                        k if k >= ROW && (k - ROW) % 8 == ROW_CONTEXT => {
                            (&g.formats.dialog_note, &g.brushes.muted)
                        }
                        k if k >= ROW
                            && v.items
                                .get(usize::from((k - ROW) / 8))
                                .is_some_and(ScheduledMessage::failed) =>
                        {
                            (&g.formats.dialog_note, &g.brushes.error)
                        }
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
                    let danger = k >= ROW && (k - ROW) % 8 == ROW_DELETE;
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
                        crate::text::draw(
                            dc,
                            &l,
                            tx,
                            y + (h - height(&l)) / 2.0,
                            if danger {
                                &g.brushes.error
                            } else {
                                &g.brushes.text
                            },
                        );
                    }
                }
                _ => {}
            }
            unsafe {
                if clip {
                    dc.PopAxisAlignedClip();
                }
            }
        }
        Ok(())
    }
}

impl App {
    /// The clock shows while the open conversation can take a scheduled
    /// message and there is something to send (a reply schedules as a
    /// reply).
    pub fn schedule_shown(&self) -> bool {
        let Some(live) = &self.live else { return false };
        live.schedule_channel().is_some()
            && self.c.is_live()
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

    /// A click on the bar opens the list. True when it took the click.
    pub fn scheduled_bar_click(&mut self, x: f32, y: f32) -> bool {
        let on = self.note_bar
            && self
                .note_rect()
                .is_some_and(|(nx, ny, nw, nh)| x >= nx && x < nx + nw && y >= ny && y < ny + nh);
        if on {
            self.open_scheduled_list();
        }
        on
    }

    /// The composer's clock: Schedule message's menu.
    pub fn open_schedule_menu(&mut self) {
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

    /// The bar's list of the conversation's scheduled messages.
    pub fn open_scheduled_list(&mut self) {
        let Some(live) = &self.live else { return };
        let Some(channel) = live.schedule_channel().map(str::to_owned) else {
            return;
        };
        live.load_time_zones(&channel);
        let picker = live.schedule_picker(Some(&channel));
        let mut d = Dialog::new(Kind::Scheduled, None, Default::default());
        d.schedule = Some(Box::new(View::new(Mode::List, Some(channel), picker)));
        self.open_dialog(d);
        self.refresh_schedule();
        self.events |= EV_FOCUS;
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
        v.items = v
            .channel
            .as_deref()
            .map(|channel| live.scheduled.in_channel(channel).cloned().collect())
            .unwrap_or_default();
        if v.mode == Mode::List && v.items.is_empty() {
            self.dismiss_dialog();
            return;
        }
        if let Mode::Confirm(id) = &v.mode
            && !v.items.iter().any(|item| &item.id == id)
        {
            v.mode = Mode::List;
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
            (Part::Close, _) => return self.dismiss_dialog(),
            (Part::Cancel, Mode::Confirm(_)) => v.mode = Mode::List,
            (Part::Cancel, _) => return self.dismiss_dialog(),
            (Part::Primary, Mode::Confirm(id)) => {
                if let Some(live) = &self.live {
                    live.change_scheduled(id, Change::Cancel);
                }
                v.mode = Mode::List;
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
            (Part::Schedule(k), _) if k >= ROW => {
                let Some(item) = v.items.get(usize::from((k - ROW) / 8)).cloned() else {
                    return;
                };
                match (k - ROW) % 8 {
                    ROW_SEND => {
                        if let Some(live) = &self.live {
                            live.change_scheduled(item.id, Change::send_now(&item.time_zone));
                        }
                    }
                    ROW_MOVE => {
                        // Picked again in the zone it was picked in, when
                        // that is the recipient's.
                        v.picker.theirs = v
                            .picker
                            .other
                            .as_ref()
                            .is_some_and(|(_, zone)| *zone == item.time_zone);
                        v.target = Target::Reschedule(item.id);
                        v.mode = Mode::Custom;
                        v.rebuild(true);
                    }
                    ROW_EDIT => {
                        if !String::from_utf16_lossy(&self.composer.text)
                            .trim()
                            .is_empty()
                        {
                            d.error =
                                Some("Send or clear your message to edit a scheduled one.".into());
                        } else {
                            if let Some(live) = &self.live {
                                live.change_scheduled(item.id, Change::Edit);
                            }
                            return self.dismiss_dialog();
                        }
                    }
                    ROW_DELETE => v.mode = Mode::Confirm(item.id),
                    _ => return,
                }
            }
            _ => return,
        }
        self.dialog_changed();
        self.events |= EV_FOCUS;
    }

    /// Keys on the card: Tab (and the arrows) move between its buttons,
    /// Enter and Space press the focused one, Escape closes (or leaves a
    /// delete confirmation).
    pub fn schedule_key(&mut self, vk: VIRTUAL_KEY, shift: bool) {
        let Some(d) = &mut self.dialog else { return };
        let Some(v) = &d.schedule else { return };
        let focus = v.focus;
        match vk {
            VK_ESCAPE => {
                if matches!(v.mode, Mode::Confirm(_)) {
                    return self.schedule_activate(Part::Cancel);
                }
                return self.dismiss_dialog();
            }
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

    /// Edit's text goes back in that conversation's empty composer.
    pub fn scheduled_edit(&mut self, channel: &str, text: &str) {
        if self.ids.open.as_deref() == Some(channel) {
            if self.composer.text.is_empty() {
                self.composer.set_text(text.encode_utf16().collect());
                self.composer.end();
                self.composer_changed();
                self.set_composer_focus(true);
            }
        } else if self.drafts.get(channel).trim().is_empty() {
            self.drafts.set(channel, text);
        }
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
