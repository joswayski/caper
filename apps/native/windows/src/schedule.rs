//! Scheduled messages (docs/media.md, "Scheduled messages"), drawn like the
//! other cards over the conversation:
//!
//! - the composer's clock (and the forward picker's, beside Forward) opens
//!   **Schedule message** straight to its date and time picker (as does a
//!   row's Reschedule): a one-to-one DM recipient's time and a Your time /
//!   Bob's time segmented pill switch, an inline 7×6 month calendar from
//!   today, centered editable Hour : Minute numeric inputs (plus an AM | PM
//!   segmented pill in 12-hour mode), and a recessed Local time for others
//!   card (or the quiet other-time-zones note). It starts at the next whole
//!   hour (Reschedule at the message's time while that is still ahead), and
//!   a time that has passed snaps to the next whole hour after each change
//!   and on submit. From the forward picker the picker waits behind the
//!   card and comes back when it closes;
//! - the bar above the composer (`App::layout_note`) has the
//!   conversation's pending and failed messages under it (`Inline`), open
//!   when the conversation opens and collapsed or reopened by the bar,
//!   each with its formatted text, Send now (which asks first when a
//!   one-to-one DM's recipient has Do Not Disturb on), Reschedule, and
//!   icon buttons Edit (the row's text becomes a field with Cancel and
//!   Save) and Delete (which asks first).
//!
//! The list, calendar grid and zone arithmetic are
//! `caper_client::scheduled`'s; `Live` keeps the list and sends the requests.
use crate::composer::{self, Composer};
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::overlay::{Dialog, Kind, Part, Rect, Tone, draw_button, height, layout, width};
use crate::{App, EV_FOCUS, EV_SCREEN};
use caper_client::scheduled::{
    self, CalendarCell, Change, ConversationZones, Date, LocalTimesCard, Picker, ScheduledMessage,
    Timestamp,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetCaretBlinkTime, KillTimer, SetTimer};
use windows::core::Result;
use windows_numerics::Vector2;

/// Hides `Scheduled for <when>.` above the composer (after a scheduled
/// forward).
pub const TIMER_SCHEDULE_NOTE: usize = 59;

// `Part::Schedule` slots.
const THEIR_NOW: u16 = 0;
const NOTICE: u16 = 1;
const YOURS: u16 = 2;
const THEIRS: u16 = 3;
const CAL_MONTH: u16 = 5;
const CAL_TODAY: u16 = 6;
const CAL_PREV: u16 = 7;
const CAL_NEXT: u16 = 8;
const TIME_LABEL: u16 = 9;
const HOUR: u16 = 10;
const COLON: u16 = 11;
const MINUTE: u16 = 12;
const AM: u16 = 13;
const PM: u16 = 14;
const LOCALS_CARD: u16 = 15;
/// How far the picked day is, under "Time": `Today`, `Tomorrow`, `In 4 days`.
const DAY_HINT: u16 = 16;
/// Calendar day cell `0..42` (7 columns × 6 rows).
const CAL_DAY: u16 = 30;
const CAL_DAY_END: u16 = CAL_DAY + 42;

const PAD: f32 = 20.0;
const BUTTON_H: f32 = 36.0;
const SWITCH_H: f32 = 32.0;
const CAL_NAV_H: f32 = 28.0;
const CAL_WEEKDAY_H: f32 = 22.0;
const CAL_CELL_H: f32 = 32.0;
const CAL_GAP: f32 = 2.0;
const TIME_INPUT_W: f32 = 48.0;
const TIME_INPUT_H: f32 = 36.0;
const AMPM_W: f32 = 84.0;

/// What the card shows.
#[derive(Clone, PartialEq, Eq)]
pub enum Mode {
    /// Inline month calendar, centered time inputs, and Local time for others.
    Pick,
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
    today: Date,
    min_day: Date,
    max_day: Date,
    view_year: i16,
    view_month: i8,
    selected_day: Date,
    cells: [CalendarCell; 42],
    hour: i8,
    minute: i8,
    /// Uncommitted typed digits for Hour or Minute while editing.
    hour_draft: Option<String>,
    minute_draft: Option<String>,
    /// Select-all state when freshly focusing Hour or Minute: next digit replaces.
    input_selected: bool,
    /// Laid-out decorative geometry (window coordinates).
    switch_track: Option<Rect>,
    weekdays_rect: Option<Rect>,
    time_divider_y: Option<f32>,
    ampm_track: Option<Rect>,
    locals_card: Option<LocalTimesCard>,
    pub focus: Part,
    /// Only draw the keyboard focus outline after keyboard navigation, so
    /// pointer clicks never leave a stuck focus ring.
    focus_visible: bool,
}

impl View {
    fn new(
        mode: Mode,
        channel: Option<String>,
        picker: Picker,
        existing: Option<Timestamp>,
    ) -> Self {
        let now = Timestamp::now();
        let hour12 = scheduled::device_hour12();
        let (today, max_day) = picker.days(now);
        let (date, hour, minute) = picker.initial_for(existing, now);
        let cells = scheduled::calendar_cells(date.year(), date.month(), today, today, max_day);
        let is_pick = mode == Mode::Pick;
        Self {
            mode,
            target: Target::Compose,
            channel,
            behind: None,
            picker,
            hour12,
            today,
            min_day: today,
            max_day,
            view_year: date.year(),
            view_month: date.month(),
            selected_day: date,
            cells,
            hour,
            minute,
            hour_draft: None,
            minute_draft: None,
            input_selected: is_pick,
            switch_track: None,
            weekdays_rect: None,
            time_divider_y: None,
            ampm_track: None,
            locals_card: None,
            focus: if is_pick {
                Part::Schedule(HOUR)
            } else {
                Part::Close
            },
            focus_visible: false,
        }
    }

    fn sync_cells(&mut self) {
        self.cells = scheduled::calendar_cells(
            self.view_year,
            self.view_month,
            self.today,
            self.min_day,
            self.max_day,
        );
    }

    /// Rebuilds the calendar bounds for the active zone. When `reset` is
    /// true (the zone changed), picks the initial date/time; either way a
    /// time that has passed moves to the next whole hour.
    fn rebuild(&mut self, reset: bool, existing: Option<Timestamp>) {
        let now = Timestamp::now();
        let (today, max_day) = self.picker.days(now);
        self.today = today;
        self.min_day = today;
        self.max_day = max_day;
        if reset {
            let (date, hour, minute) = self.picker.initial_for(existing, now);
            self.selected_day = date;
            self.view_year = date.year();
            self.view_month = date.month();
            self.hour = hour;
            self.minute = minute;
            self.hour_draft = None;
            self.minute_draft = None;
        }
        self.sync_cells();
        if self.mode == Mode::Pick {
            self.snap();
        }
    }

    /// After a committed change (and on submit): a chosen time that is not
    /// ahead of now moves to the next whole hour, and the calendar starts
    /// today. Any future minute stays as picked.
    fn snap(&mut self) {
        let now = Timestamp::now();
        let (today, max_day) = self.picker.days(now);
        let bounds = (today, max_day) != (self.min_day, self.max_day);
        self.today = today;
        self.min_day = today;
        self.max_day = max_day;
        let (date, hour, minute) = self
            .picker
            .snap(self.selected_day, self.hour, self.minute, now);
        self.hour = hour;
        self.minute = minute;
        if date != self.selected_day || bounds {
            self.selected_day = date;
            self.view_year = date.year();
            self.view_month = date.month();
            self.sync_cells();
        }
    }

    /// On today in the afternoon, AM has passed.
    fn am_passed(&self) -> bool {
        let (date, hour, _) = scheduled::wall(Timestamp::now(), self.picker.zone());
        self.selected_day <= date && hour >= 12
    }

    fn commit_drafts(&mut self) {
        if let Some(draft) = self.hour_draft.take() {
            self.hour =
                scheduled::commit_hour_input(&draft, self.hour12, self.hour >= 12, self.hour);
        }
        if let Some(draft) = self.minute_draft.take() {
            self.minute = scheduled::commit_minute_input(&draft, self.minute);
        }
        self.input_selected = false;
    }

    fn switch_zone(&mut self, theirs: bool) {
        self.commit_drafts();
        let now = Timestamp::now();
        if self.mode == Mode::Pick {
            let (date, hour, minute) = self.picker.switch_zone_keeping_instant(
                theirs,
                self.selected_day,
                self.hour,
                self.minute,
                now,
            );
            let (today, max_day) = self.picker.days(now);
            self.today = today;
            self.min_day = today;
            self.max_day = max_day;
            self.selected_day = date;
            self.view_year = date.year();
            self.view_month = date.month();
            self.hour = hour;
            self.minute = minute;
            self.sync_cells();
            self.snap();
        } else {
            self.picker.theirs = theirs && self.picker.other.is_some();
            self.rebuild(true, None);
        }
    }

    fn select_day(&mut self, day: Date) {
        self.selected_day = day;
        if day.year() != self.view_year || day.month() != self.view_month {
            self.view_year = day.year();
            self.view_month = day.month();
            self.sync_cells();
        }
        self.snap();
    }

    fn step_month(&mut self, delta: i32) {
        if scheduled::can_step_month(
            self.view_year,
            self.view_month,
            delta,
            self.min_day,
            self.max_day,
        ) {
            (self.view_year, self.view_month) =
                scheduled::shift_month(self.view_year, self.view_month, delta);
            self.sync_cells();
        }
    }

    fn go_today(&mut self) {
        self.selected_day = self.today;
        self.view_year = self.today.year();
        self.view_month = self.today.month();
        self.sync_cells();
        self.snap();
    }

    fn can_prev(&self) -> bool {
        scheduled::can_step_month(
            self.view_year,
            self.view_month,
            -1,
            self.min_day,
            self.max_day,
        )
    }

    fn can_next(&self) -> bool {
        scheduled::can_step_month(
            self.view_year,
            self.view_month,
            1,
            self.min_day,
            self.max_day,
        )
    }

    fn viewing_today_month(&self) -> bool {
        self.view_year == self.today.year() && self.view_month == self.today.month()
    }

    fn selected_cell_slot(&self) -> Option<Part> {
        self.cells
            .iter()
            .position(|c| c.date == self.selected_day && c.selectable)
            .or_else(|| self.cells.iter().position(|c| c.selectable))
            .map(|i| Part::Schedule(CAL_DAY + i as u16))
    }

    fn chosen(&self) -> (Date, i8, i8) {
        (self.selected_day, self.hour, self.minute)
    }
}

/// Whether a slot is static text rather than an interactive control (for drawing and UIA).
pub fn is_text(k: u16) -> bool {
    matches!(
        k,
        THEIR_NOW | NOTICE | CAL_MONTH | TIME_LABEL | DAY_HINT | COLON | LOCALS_CARD
    )
}

/// Whether a slot is a direct-typing numeric input (Hour or Minute).
pub fn is_input(k: u16) -> bool {
    matches!(k, HOUR | MINUTE)
}

fn is_cal_day(k: u16) -> bool {
    (CAL_DAY..CAL_DAY_END).contains(&k)
}

fn button(p: Part) -> bool {
    match p {
        Part::Close | Part::Cancel | Part::Primary => true,
        Part::Schedule(k) => !is_text(k),
        _ => false,
    }
}

fn single_line_layout(
    g: &Gfx,
    text: &str,
    format: &IDWriteTextFormat,
    max_w: f32,
) -> Result<IDWriteTextLayout> {
    let l = layout(g, text, format, max_w.max(1.0))?;
    unsafe {
        l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let sign = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        let ellipsis = g.dwrite.CreateEllipsisTrimmingSign(format)?;
        l.SetTrimming(&sign, &ellipsis)?;
    }
    Ok(l)
}

fn stroke_round_w(
    dc: &ID2D1DeviceContext,
    r: D2D_RECT_F,
    radius: f32,
    brush: &ID2D1SolidColorBrush,
    stroke: f32,
) {
    let half = stroke * 0.5;
    let r = rect(r.left + half, r.top + half, r.right - half, r.bottom - half);
    let max_r = ((r.right - r.left).min(r.bottom - r.top) * 0.5).max(0.0);
    let radius = radius.min(max_r);
    unsafe {
        dc.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: radius,
                radiusY: radius,
            },
            brush,
            stroke,
            None,
        );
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
                (Mode::Pick, Target::Reschedule(_)) => "Reschedule message".into(),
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
            Part::Schedule(k) => match k {
                THEIR_NOW => v.picker.their_now(now, hour12).unwrap_or_default(),
                NOTICE => v.picker.notice.clone().unwrap_or_default(),
                YOURS => v.picker.switch().map(|s| s.0).unwrap_or_default(),
                THEIRS => v.picker.switch().map(|s| s.1).unwrap_or_default(),
                CAL_MONTH => scheduled::month_year_label(v.view_year, v.view_month),
                CAL_TODAY => "Today".into(),
                CAL_PREV => "Previous month".into(),
                CAL_NEXT => "Next month".into(),
                TIME_LABEL => "Time".into(),
                DAY_HINT => scheduled::day_hint(v.selected_day, v.today),
                HOUR => v
                    .hour_draft
                    .clone()
                    .unwrap_or_else(|| scheduled::format_hour_input(v.hour, hour12)),
                COLON => ":".into(),
                MINUTE => v
                    .minute_draft
                    .clone()
                    .unwrap_or_else(|| scheduled::format_minute_input(v.minute)),
                AM => "AM".into(),
                PM => "PM".into(),
                LOCALS_CARD => v
                    .locals_card
                    .as_ref()
                    .map(|card| {
                        let mut lines = Vec::with_capacity(card.rows.len() + 2);
                        match &card.count_badge {
                            Some(badge) => lines.push(format!("{} ({badge})", card.title)),
                            None => lines.push(card.title.clone()),
                        }
                        for (who, when) in &card.rows {
                            lines.push(format!("{who}: {when}"));
                        }
                        if let Some(extra) = card.overflow_label() {
                            lines.push(extra);
                        }
                        lines.join("\n")
                    })
                    .unwrap_or_default(),
                CAL_DAY..CAL_DAY_END => {
                    let i = usize::from(k - CAL_DAY);
                    scheduled::date_label(v.cells[i].date, v.today)
                }
                _ => String::new(),
            },
            _ => String::new(),
        }
    }

    pub fn schedule_enabled(&self, p: Part) -> bool {
        if !button(p) || self.part_rect(p).is_none() {
            return false;
        }
        let v = self.view();
        match p {
            Part::Schedule(CAL_PREV) => v.can_prev(),
            Part::Schedule(CAL_NEXT) => v.can_next(),
            Part::Schedule(AM) => !v.am_passed(),
            Part::Schedule(k @ CAL_DAY..CAL_DAY_END) => {
                v.cells[usize::from(k - CAL_DAY)].selectable
            }
            _ => true,
        }
    }

    pub fn schedule_hit(&self, x: f32, y: f32) -> Option<Part> {
        let inside = |(rx, ry, rw, rh): Rect| x >= rx && x < rx + rw && y >= ry && y < ry + rh;
        self.parts
            .iter()
            .find(|(p, r)| self.schedule_enabled(*p) && inside(*r))
            .map(|(p, _)| *p)
    }

    /// Moves the keyboard focus to `p`.
    pub fn schedule_focus(&mut self, p: Part) {
        if !self.schedule_enabled(p) {
            return;
        }
        if let Some(v) = &mut self.schedule {
            if v.focus != p && matches!(v.focus, Part::Schedule(k) if is_input(k)) {
                v.commit_drafts();
                v.snap();
            }
            v.focus = p;
            v.input_selected = matches!(p, Part::Schedule(k) if is_input(k));
        }
    }

    pub fn relayout_schedule(&mut self, g: &Gfx, w: f32, h: f32) -> Result<()> {
        let mode = self.view().mode.clone();
        let cw = match mode {
            Mode::Pick => (w - 32.0).clamp(320.0, 396.0),
            Mode::Confirm { .. } | Mode::SendNow { .. } => (w - 32.0).clamp(300.0, 384.0),
        };
        let inner = cw - 2.0 * PAD;
        let mut parts: Vec<(Part, Rect)> = Vec::new();
        let mut y = 0.0;
        let mut switch_track: Option<Rect> = None;
        let mut weekdays_rect: Option<Rect> = None;
        let mut time_divider_y: Option<f32> = None;
        let mut ampm_track: Option<Rect> = None;
        let mut locals_card: Option<LocalTimesCard> = None;

        let text_h = |p: Part, format: &IDWriteTextFormat, max_w: f32| -> Result<f32> {
            Ok(height(&layout(g, &self.schedule_name(p), format, max_w)?))
        };
        let closable = mode == Mode::Pick;
        let title_w = if closable { inner - 36.0 } else { inner };
        parts.push((Part::Title, (0.0, y, title_w, 28.0)));
        y += if closable { 38.0 } else { 34.0 };

        let place_text = |parts: &mut Vec<(Part, Rect)>, y: &mut f32, p: Part| -> Result<()> {
            if self.schedule_name(p).is_empty() {
                return Ok(());
            }
            let th = text_h(p, &g.formats.dialog_note, inner)?;
            parts.push((p, (0.0, *y, inner, th)));
            *y += th + 6.0;
            Ok(())
        };

        let place_switch =
            |parts: &mut Vec<(Part, Rect)>, y: &mut f32, track: &mut Option<Rect>| {
                *track = Some((0.0, *y, inner, SWITCH_H));
                let seg_w = (inner - 6.0 - 2.0) / 2.0;
                let seg_h = SWITCH_H - 6.0;
                parts.push((Part::Schedule(YOURS), (3.0, *y + 3.0, seg_w, seg_h)));
                parts.push((
                    Part::Schedule(THEIRS),
                    (3.0 + seg_w + 2.0, *y + 3.0, seg_w, seg_h),
                ));
                *y += SWITCH_H;
            };

        let error = self.error.clone().filter(|e| !e.is_empty());
        let place_error = |parts: &mut Vec<(Part, Rect)>, y: &mut f32| -> Result<()> {
            if let Some(e) = &error {
                *y += 10.0;
                let eh = height(&layout(g, e, &g.formats.error, inner)?);
                parts.push((Part::Error, (0.0, *y, inner, eh)));
                *y += eh;
            }
            Ok(())
        };

        match &mode {
            Mode::Pick => {
                let has_switch = self.view().picker.switch().is_some();
                if !self.schedule_name(Part::Schedule(THEIR_NOW)).is_empty() {
                    place_text(&mut parts, &mut y, Part::Schedule(THEIR_NOW))?;
                }
                if has_switch {
                    y += 2.0;
                    place_switch(&mut parts, &mut y, &mut switch_track);
                    y += 14.0;
                }
                // Calendar navigation bar: Month Year on left, [Today] [<] [>] on right.
                let next_x = inner - CAL_NAV_H;
                let prev_x = next_x - 4.0 - CAL_NAV_H;
                let mut nav_left = prev_x;
                let show_today = !self.view().viewing_today_month();
                let mut today_rect: Option<Rect> = None;
                if show_today {
                    let tw =
                        (width(&layout(g, "Today", &g.formats.tile_pill, 120.0)?) + 18.0).ceil();
                    let tx = nav_left - 4.0 - tw;
                    today_rect = Some((tx, y, tw, CAL_NAV_H));
                    nav_left = tx;
                }
                parts.push((
                    Part::Schedule(CAL_MONTH),
                    (2.0, y, (nav_left - 8.0).max(40.0), CAL_NAV_H),
                ));
                if let Some(tr) = today_rect {
                    parts.push((Part::Schedule(CAL_TODAY), tr));
                }
                parts.push((Part::Schedule(CAL_PREV), (prev_x, y, CAL_NAV_H, CAL_NAV_H)));
                parts.push((Part::Schedule(CAL_NEXT), (next_x, y, CAL_NAV_H, CAL_NAV_H)));
                y += CAL_NAV_H + 8.0;

                // Weekday headings row (Su..Sa).
                weekdays_rect = Some((0.0, y, inner, CAL_WEEKDAY_H));
                y += CAL_WEEKDAY_H + CAL_GAP;

                // 7×6 calendar day grid.
                let cell_w = (inner - 6.0 * CAL_GAP) / 7.0;
                for row in 0..6usize {
                    for col in 0..7usize {
                        let idx = (row * 7 + col) as u16;
                        let cx = col as f32 * (cell_w + CAL_GAP);
                        let cy = y + row as f32 * (CAL_CELL_H + CAL_GAP);
                        parts.push((Part::Schedule(CAL_DAY + idx), (cx, cy, cell_w, CAL_CELL_H)));
                    }
                }
                y += 6.0 * CAL_CELL_H + 5.0 * CAL_GAP;

                // Hairline divider above Time row.
                y += 12.0;
                time_divider_y = Some(y);
                y += 13.0;

                // Single horizontal Time row: "Time" over how far the picked
                // day is on the left, [HH] : [MM] [AM | PM] on the right.
                let hour12 = self.view().hour12;
                let label_h = text_h(Part::Schedule(TIME_LABEL), &g.formats.toast, inner)?.ceil();
                let hint_h = text_h(Part::Schedule(DAY_HINT), &g.formats.head, inner)?.ceil();
                let row_h = TIME_INPUT_H.max(label_h + hint_h);
                let row_y = y;
                let label_y = row_y + ((row_h - label_h - hint_h) / 2.0).floor();
                y += ((row_h - TIME_INPUT_H) / 2.0).floor();
                let mut right = inner;
                let (am_rect, pm_rect) = if hour12 {
                    let ax = right - AMPM_W;
                    ampm_track = Some((ax, y, AMPM_W, TIME_INPUT_H));
                    let seg_w = (AMPM_W - 6.0 - 2.0) / 2.0;
                    let seg_h = TIME_INPUT_H - 6.0;
                    right = ax - 10.0;
                    (
                        Some((ax + 3.0, y + 3.0, seg_w, seg_h)),
                        Some((ax + 3.0 + seg_w + 2.0, y + 3.0, seg_w, seg_h)),
                    )
                } else {
                    (None, None)
                };
                let min_x = right - TIME_INPUT_W;
                let colon_w = 14.0;
                let colon_x = min_x - colon_w;
                let hour_x = colon_x - TIME_INPUT_W;
                let label_w = (hour_x - 12.0).max(40.0);
                parts.push((Part::Schedule(TIME_LABEL), (0.0, label_y, label_w, label_h)));
                parts.push((
                    Part::Schedule(DAY_HINT),
                    (0.0, label_y + label_h, label_w, hint_h),
                ));
                parts.push((
                    Part::Schedule(HOUR),
                    (hour_x, y, TIME_INPUT_W, TIME_INPUT_H),
                ));
                parts.push((Part::Schedule(COLON), (colon_x, y, colon_w, TIME_INPUT_H)));
                parts.push((
                    Part::Schedule(MINUTE),
                    (min_x, y, TIME_INPUT_W, TIME_INPUT_H),
                ));
                if let (Some(am_r), Some(pm_r)) = (am_rect, pm_rect) {
                    parts.push((Part::Schedule(AM), am_r));
                    parts.push((Part::Schedule(PM), pm_r));
                }
                y = row_y + row_h;

                // Recessed Local time for others card (or fallback quiet notice).
                let v = self.view();
                let (day, hour, minute) = v.chosen();
                locals_card = scheduled::wall_to_utc(v.picker.zone(), day, hour, minute)
                    .and_then(|at| v.picker.local_times_card(at, v.hour12));
                if let Some(card) = &locals_card {
                    y += 14.0;
                    let row_h = 19.0;
                    let row_gap = 5.0;
                    let rows_h = card.rows.len() as f32 * row_h
                        + card.rows.len().saturating_sub(1) as f32 * row_gap;
                    let overflow_h = if card.overflow_label().is_some() {
                        6.0 + 15.0
                    } else {
                        0.0
                    };
                    let card_h = 10.0 + 16.0 + 8.0 + rows_h + overflow_h + 10.0;
                    parts.push((Part::Schedule(LOCALS_CARD), (0.0, y, inner, card_h)));
                    y += card_h;
                } else if !self.schedule_name(Part::Schedule(NOTICE)).is_empty() {
                    y += 12.0;
                    place_text(&mut parts, &mut y, Part::Schedule(NOTICE))?;
                    y -= 6.0;
                }
            }
            Mode::Confirm { .. } | Mode::SendNow { .. } => {
                place_text(&mut parts, &mut y, Part::Note)?;
            }
        }
        place_error(&mut parts, &mut y)?;
        y += 18.0;
        let pw = (width(&layout(
            g,
            &self.schedule_name(Part::Primary),
            &g.formats.button,
            1e6,
        )?) + 28.0)
            .max(112.0);
        let cw_btn = width(&layout(g, "Cancel", &g.formats.button, 1e6)?) + 24.0;
        parts.push((
            Part::Cancel,
            (inner - pw - 8.0 - cw_btn, y, cw_btn, BUTTON_H),
        ));
        parts.push((Part::Primary, (inner - pw, y, pw, BUTTON_H)));
        y += BUTTON_H;
        let card_h = y + 2.0 * PAD;
        let (cx, cy) = (
            ((w - cw) / 2.0).round(),
            crate::overlay::stable_top(&mut self.top, w, h, card_h, 16.0),
        );
        self.card = (cx, cy, cw, card_h);
        self.body = self.card;
        self.scroll = 0.0;
        let (ox, oy) = (cx + PAD, cy + PAD);
        for (_, r) in &mut parts {
            r.0 += ox;
            r.1 += oy;
        }
        let shift_rect = |r: Rect| (r.0 + ox, r.1 + oy, r.2, r.3);
        if closable {
            parts.push((
                Part::Close,
                (cx + cw - PAD - 28.0, cy + PAD - 2.0, 32.0, 32.0),
            ));
        }
        if let Some(v) = &mut self.schedule {
            v.switch_track = switch_track.map(shift_rect);
            v.weekdays_rect = weekdays_rect.map(shift_rect);
            v.time_divider_y = time_divider_y.map(|dy| dy + oy);
            v.ampm_track = ampm_track.map(shift_rect);
            v.locals_card = locals_card;
        }
        self.parts = parts;
        let focus = self.view().focus;
        if !self.schedule_enabled(focus) {
            let fallback = if mode == Mode::Pick {
                Part::Schedule(HOUR)
            } else {
                self.parts
                    .iter()
                    .map(|(p, _)| *p)
                    .find(|p| self.schedule_enabled(*p) && *p != Part::Close)
                    .unwrap_or(Part::Close)
            };
            if let Some(v) = &mut self.schedule {
                v.focus = fallback;
            }
        }
        Ok(())
    }

    pub fn draw_schedule(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        let v = self.view();
        let (cx, _, cw, _) = self.card;
        let p = crate::theme::palette();

        // Draw segmented tracks, dividers and weekday header row underneath parts.
        if let Some((tx, ty, tw, th)) = v.switch_track {
            let tr = rect(tx, ty, tx + tw, ty + th);
            fill_round(dc, tr, crate::theme::RADIUS_PILL, &g.brushes.blackout);
            stroke_round(dc, tr, crate::theme::RADIUS_PILL, &g.brushes.border);
        }
        if let Some((wx, wy, ww, wh)) = v.weekdays_rect {
            let cell_w = (ww - 6.0 * CAL_GAP) / 7.0;
            for (col, label) in scheduled::WEEKDAY_SHORT.iter().enumerate() {
                let l = layout(g, label, &g.formats.direct_note, cell_w)?;
                let cell_x = wx + col as f32 * (cell_w + CAL_GAP);
                let tx = cell_x + (cell_w - width(&l)) / 2.0;
                let ty = wy + (wh - height(&l)) / 2.0;
                crate::text::draw(dc, &l, tx, ty, &g.brushes.muted);
            }
        }
        if let Some(dy) = v.time_divider_y {
            unsafe {
                dc.DrawLine(
                    Vector2 { X: cx + PAD, Y: dy },
                    Vector2 {
                        X: cx + cw - PAD,
                        Y: dy,
                    },
                    &g.brushes.border,
                    1.0,
                    None,
                );
            }
        }
        if let Some((tx, ty, tw, th)) = v.ampm_track {
            let tr = rect(tx, ty, tx + tw, ty + th);
            fill_round(dc, tr, crate::theme::RADIUS, &g.brushes.blackout);
            stroke_round(dc, tr, crate::theme::RADIUS, &g.brushes.border);
        }

        let muted_outside =
            unsafe { dc.CreateSolidColorBrush(&gfx::color(p.text_muted, 0.55), None)? };
        let muted_disabled =
            unsafe { dc.CreateSolidColorBrush(&gfx::color(p.text_muted, 0.24), None)? };

        for &(part, (x, y, w, h)) in &self.parts {
            let state = if self.pressed == Some(part) {
                3
            } else if self.hover == Some(part) {
                2
            } else {
                1
            };
            let focused_ring = v.focus_visible && v.focus == part;
            let name = self.schedule_name(part);
            match part {
                Part::Title => {
                    let l = layout(g, &name, &g.formats.dialog_title, w)?;
                    crate::text::draw(dc, &l, x, y, &g.brushes.text);
                }
                Part::Close => {
                    if state > 1 {
                        fill_round(
                            dc,
                            rect(x, y, x + w, y + h),
                            crate::theme::RADIUS_ITEM,
                            &g.brushes.hover,
                        );
                    }
                    if focused_ring {
                        stroke_round_w(
                            dc,
                            rect(x, y, x + w, y + h),
                            crate::theme::RADIUS_ITEM,
                            &g.brushes.terracotta,
                            1.5,
                        );
                    }
                    icons::draw(
                        dc,
                        Icon::Close,
                        rect(x + 8.0, y + 8.0, x + w - 8.0, y + h - 8.0),
                        if state > 1 { p.text } else { p.text_muted },
                        1.0,
                    );
                }
                Part::Cancel => {
                    draw_button(g, dc, &name, (x, y, w, h), Tone::Secondary, state)?;
                    if focused_ring {
                        stroke_round_w(
                            dc,
                            rect(x - 2.0, y - 2.0, x + w + 2.0, y + h + 2.0),
                            crate::theme::RADIUS + 2.0,
                            &g.brushes.terracotta,
                            1.5,
                        );
                    }
                }
                Part::Primary => {
                    draw_button(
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
                    )?;
                    if focused_ring {
                        stroke_round_w(
                            dc,
                            rect(x - 2.0, y - 2.0, x + w + 2.0, y + h + 2.0),
                            (h / 2.0).min(16.0) + 2.0,
                            &g.brushes.terracotta,
                            1.5,
                        );
                    }
                }
                Part::Error => {
                    let l = layout(g, &name, &g.formats.error, w)?;
                    crate::text::draw(dc, &l, x, y, &g.brushes.error);
                }
                Part::Note => {
                    let l = layout(g, &name, &g.formats.dialog_note, w)?;
                    crate::text::draw(dc, &l, x, y, &g.brushes.muted);
                }
                Part::Schedule(THEIR_NOW | NOTICE) => {
                    let l = layout(g, &name, &g.formats.dialog_note, w)?;
                    crate::text::draw(dc, &l, x, y, &g.brushes.muted);
                }
                Part::Schedule(CAL_MONTH) => {
                    let l = single_line_layout(g, &name, &g.formats.tip, w)?;
                    crate::text::draw(dc, &l, x, y + (h - height(&l)) / 2.0, &g.brushes.text);
                }
                Part::Schedule(CAL_TODAY) => {
                    let r = rect(x, y, x + w, y + h);
                    if state > 1 {
                        fill_round(dc, r, crate::theme::RADIUS_ITEM, &g.brushes.hover);
                    }
                    stroke_round(
                        dc,
                        r,
                        crate::theme::RADIUS_ITEM,
                        if focused_ring {
                            &g.brushes.terracotta
                        } else {
                            &g.brushes.border
                        },
                    );
                    let l = layout(g, &name, &g.formats.tile_pill, w)?;
                    crate::text::draw(
                        dc,
                        &l,
                        x + (w - width(&l)) / 2.0,
                        y + (h - height(&l)) / 2.0,
                        if state > 1 {
                            &g.brushes.text
                        } else {
                            &g.brushes.muted
                        },
                    );
                }
                Part::Schedule(k @ (CAL_PREV | CAL_NEXT)) => {
                    let enabled = self.schedule_enabled(part);
                    let r = rect(x, y, x + w, y + h);
                    if enabled && state > 1 {
                        fill_round(dc, r, crate::theme::RADIUS_ITEM, &g.brushes.hover);
                    }
                    let border = if focused_ring {
                        &g.brushes.terracotta
                    } else if enabled {
                        &g.brushes.border
                    } else {
                        &g.brushes.border_soft
                    };
                    stroke_round(dc, r, crate::theme::RADIUS_ITEM, border);
                    let icon = if k == CAL_PREV {
                        Icon::ChevronLeft
                    } else {
                        Icon::ChevronRight
                    };
                    let (icx, icy) = (x + w / 2.0, y + h / 2.0);
                    icons::draw(
                        dc,
                        icon,
                        rect(icx - 7.0, icy - 7.0, icx + 7.0, icy + 7.0),
                        p.text,
                        if enabled { 1.0 } else { 0.3 },
                    );
                }
                Part::Schedule(k @ CAL_DAY..CAL_DAY_END) => {
                    let cell = v.cells[usize::from(k - CAL_DAY)];
                    let selected = cell.date == v.selected_day;
                    let pill = rect(x + 3.0, y + 1.0, x + w - 3.0, y + h - 1.0);
                    if selected {
                        fill_round(dc, pill, crate::theme::RADIUS_ITEM, &g.brushes.eggshell);
                    } else if cell.selectable && state > 1 {
                        fill_round(dc, pill, crate::theme::RADIUS_ITEM, &g.brushes.hover);
                    }
                    if focused_ring {
                        stroke_round_w(
                            dc,
                            rect(
                                pill.left - 1.5,
                                pill.top - 1.5,
                                pill.right + 1.5,
                                pill.bottom + 1.5,
                            ),
                            crate::theme::RADIUS_ITEM + 1.5,
                            &g.brushes.terracotta,
                            1.5,
                        );
                    }
                    let day_text = cell.date.day().to_string();
                    let fmt = if selected || cell.is_today {
                        &g.formats.direct_unread
                    } else {
                        &g.formats.direct_name
                    };
                    let brush = if selected {
                        &g.brushes.on_action
                    } else if !cell.selectable {
                        &muted_disabled
                    } else if cell.is_today {
                        &g.brushes.terracotta_bright
                    } else if cell.outside {
                        &muted_outside
                    } else {
                        &g.brushes.text
                    };
                    let l = layout(g, &day_text, fmt, w)?;
                    let ty = y + (h - height(&l)) / 2.0 - if cell.is_today { 1.5 } else { 0.0 };
                    crate::text::draw(dc, &l, x + (w - width(&l)) / 2.0, ty, brush);
                    // The dot stays on a selected today, in the selection's ink.
                    if cell.is_today {
                        let dot = D2D1_ELLIPSE {
                            point: Vector2 {
                                X: x + w / 2.0,
                                Y: pill.bottom - 4.5,
                            },
                            radiusX: 2.0,
                            radiusY: 2.0,
                        };
                        let ink = if selected {
                            &g.brushes.on_action
                        } else {
                            &g.brushes.terracotta_bright
                        };
                        unsafe { dc.FillEllipse(&dot, ink) };
                    }
                }
                Part::Schedule(TIME_LABEL) => {
                    let l = layout(g, &name, &g.formats.toast, w)?;
                    crate::text::draw(dc, &l, x, y + (h - height(&l)) / 2.0, &g.brushes.text);
                }
                Part::Schedule(DAY_HINT) => {
                    let l = single_line_layout(g, &name, &g.formats.head, w)?;
                    crate::text::draw(dc, &l, x, y, &g.brushes.muted);
                }
                Part::Schedule(COLON) => {
                    let l = layout(g, ":", &g.formats.tip, w)?;
                    crate::text::draw(
                        dc,
                        &l,
                        x + (w - width(&l)) / 2.0,
                        y + (h - height(&l)) / 2.0 - 1.0,
                        &g.brushes.muted,
                    );
                }
                Part::Schedule(HOUR | MINUTE) => {
                    // Only a keyboard-reached field draws the ring; a
                    // clicked one shows its selection while it takes digits.
                    let r = rect(x, y, x + w, y + h);
                    fill_round(dc, r, crate::theme::RADIUS, &g.brushes.blackout);
                    if focused_ring {
                        stroke_round_w(dc, r, crate::theme::RADIUS, &g.brushes.terracotta, 1.5);
                    } else {
                        stroke_round(dc, r, crate::theme::RADIUS, &g.brushes.border);
                    }
                    let l = layout(g, &name, &g.formats.tip, w)?;
                    let tw = width(&l);
                    let th = height(&l);
                    let tx = x + (w - tw) / 2.0;
                    let ty = y + (h - th) / 2.0;
                    if v.focus == part && v.input_selected && !name.is_empty() {
                        fill_round(
                            dc,
                            rect(tx - 4.0, ty - 1.0, tx + tw + 4.0, ty + th + 1.0),
                            crate::theme::RADIUS_SMALL,
                            &g.brushes.selection,
                        );
                    }
                    crate::text::draw(dc, &l, tx, ty, &g.brushes.text);
                }
                Part::Schedule(k @ (AM | PM)) => {
                    let selected = (k == PM) == (v.hour >= 12);
                    let enabled = self.schedule_enabled(part);
                    let r = rect(x, y, x + w, y + h);
                    let inner_r = (crate::theme::RADIUS - 3.0).max(4.0);
                    if selected {
                        fill_round(dc, r, inner_r, &g.brushes.raised);
                    } else if enabled && state > 1 {
                        fill_round(dc, r, inner_r, &g.brushes.hover);
                    }
                    if focused_ring {
                        stroke_round_w(dc, r, inner_r, &g.brushes.terracotta, 1.5);
                    }
                    let fmt = if selected {
                        &g.formats.tile_pill
                    } else {
                        &g.formats.direct_note
                    };
                    let l = layout(g, &name, fmt, w)?;
                    crate::text::draw(
                        dc,
                        &l,
                        x + (w - width(&l)) / 2.0,
                        y + (h - height(&l)) / 2.0,
                        if selected {
                            &g.brushes.text
                        } else if !enabled {
                            &muted_disabled
                        } else {
                            &g.brushes.muted
                        },
                    );
                }
                Part::Schedule(k @ (YOURS | THEIRS)) => {
                    let selected = (k == THEIRS) == v.picker.theirs;
                    let r = rect(x, y, x + w, y + h);
                    if selected {
                        fill_round(dc, r, crate::theme::RADIUS_PILL, &g.brushes.raised);
                    } else if state > 1 {
                        fill_round(dc, r, crate::theme::RADIUS_PILL, &g.brushes.hover);
                    }
                    if focused_ring {
                        stroke_round_w(
                            dc,
                            r,
                            crate::theme::RADIUS_PILL,
                            &g.brushes.terracotta,
                            1.5,
                        );
                    }
                    let fmt = if selected {
                        &g.formats.tile_pill
                    } else {
                        &g.formats.direct_note
                    };
                    let l = single_line_layout(g, &name, fmt, (w - 16.0).max(20.0))?;
                    let tw = width(&l).min((w - 16.0).max(20.0));
                    crate::text::draw(
                        dc,
                        &l,
                        x + (w - tw) / 2.0,
                        y + (h - height(&l)) / 2.0,
                        if selected {
                            &g.brushes.text
                        } else {
                            &g.brushes.muted
                        },
                    );
                }
                Part::Schedule(LOCALS_CARD) => {
                    let Some(card) = &v.locals_card else { continue };
                    let r = rect(x, y, x + w, y + h);
                    fill_round(dc, r, crate::theme::RADIUS, &g.brushes.blackout);
                    stroke_round(dc, r, crate::theme::RADIUS, &g.brushes.border);
                    let card_x = x + 12.0;
                    let card_w = (w - 24.0).max(40.0);
                    let mut ry = y + 10.0;

                    // Header row: left title, optional right count badge.
                    let head_l = layout(g, &card.title, &g.formats.head_button, card_w)?;
                    crate::text::draw(dc, &head_l, card_x, ry, &g.brushes.muted);
                    if let Some(badge) = &card.count_badge {
                        let badge_l = layout(g, badge, &g.formats.head, card_w)?;
                        let bw = width(&badge_l);
                        crate::text::draw(dc, &badge_l, card_x + card_w - bw, ry, &g.brushes.muted);
                    }
                    ry += 16.0 + 8.0;

                    // Member rows: ellipsized name on left, bold tabular time on right.
                    for (who, when) in &card.rows {
                        let time_l = layout(g, when, &g.formats.tile_pill, card_w)?;
                        let time_w = width(&time_l);
                        let name_max = (card_w - time_w - 12.0).max(24.0);
                        let name_l = single_line_layout(g, who, &g.formats.picker, name_max)?;
                        let row_h = 19.0;
                        crate::text::draw(
                            dc,
                            &name_l,
                            card_x,
                            ry + (row_h - height(&name_l)) / 2.0,
                            &g.brushes.muted,
                        );
                        crate::text::draw(
                            dc,
                            &time_l,
                            card_x + card_w - time_w,
                            ry + (row_h - height(&time_l)) / 2.0,
                            &g.brushes.text,
                        );
                        ry += row_h + 5.0;
                    }
                    if let Some(extra) = card.overflow_label() {
                        ry += 1.0;
                        let extra_l = layout(g, &extra, &g.formats.head, card_w)?;
                        crate::text::draw(dc, &extra_l, card_x, ry, &g.brushes.muted);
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
        if self.edit.is_some() {
            return false;
        }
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

    /// The composer's clock: Schedule message's date and time picker.
    pub fn open_schedule(&mut self) {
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
        d.schedule = Some(Box::new(View::new(Mode::Pick, Some(channel), picker, None)));
        self.open_dialog(d);
        self.dialog_changed();
        self.events |= EV_FOCUS;
    }

    /// The forward picker's clock: the same picker, with the one chosen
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
        let mut v = View::new(Mode::Pick, channel, picker, None);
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
            v.rebuild(zone_changed, None);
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

    /// A time was picked for `target`, in `zone`.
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

    /// Commits any partial numeric edit when clicking empty card space.
    pub fn schedule_commit_inputs(&mut self) {
        let Some(v) = self.dialog.as_mut().and_then(|d| d.schedule.as_mut()) else {
            return;
        };
        let editing = v.hour_draft.is_some() || v.minute_draft.is_some() || v.input_selected;
        if editing || v.focus_visible {
            v.commit_drafts();
            v.snap();
            v.focus_visible = false;
            self.dialog_changed();
        }
    }

    /// Clicks, Enter and UIA Invoke on the card's parts.
    pub fn schedule_activate(&mut self, p: Part) {
        self.schedule_activate_inner(p, false);
    }

    fn schedule_activate_inner(&mut self, p: Part, from_keyboard: bool) {
        let Some(d) = &mut self.dialog else { return };
        if !d.schedule_enabled(p) {
            return;
        }
        d.schedule_focus(p);
        d.error = None;
        let Some(v) = d.schedule.as_mut() else { return };
        if !from_keyboard {
            v.focus_visible = false;
        }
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
            (Part::Primary, Mode::Pick) => {
                v.commit_drafts();
                // A time that passed while the card was open moves on
                // rather than being refused.
                v.snap();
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
                v.switch_zone(k == THEIRS);
            }
            (Part::Schedule(CAL_TODAY), Mode::Pick) => {
                v.go_today();
                if from_keyboard && let Some(slot) = v.selected_cell_slot() {
                    v.focus = slot;
                }
            }
            (Part::Schedule(CAL_PREV), Mode::Pick) => v.step_month(-1),
            (Part::Schedule(CAL_NEXT), Mode::Pick) => v.step_month(1),
            (Part::Schedule(k @ CAL_DAY..CAL_DAY_END), Mode::Pick) => {
                let day = v.cells[usize::from(k - CAL_DAY)].date;
                v.select_day(day);
                if let Some(slot) = v.selected_cell_slot() {
                    v.focus = slot;
                }
            }
            (Part::Schedule(HOUR | MINUTE), Mode::Pick) => {
                v.input_selected = true;
            }
            (Part::Schedule(k @ (AM | PM)), Mode::Pick) => {
                v.commit_drafts();
                v.hour = scheduled::set_hour_pm(v.hour, k == PM);
                v.snap();
            }
            _ => return,
        }
        self.dialog_changed();
        self.events |= EV_FOCUS;
    }

    /// Direct numeric entry and shortcuts on the Hour and Minute inputs.
    pub fn schedule_char(&mut self, c: u16) {
        let Some(ch) = char::from_u32(u32::from(c)) else {
            return;
        };
        let Some(d) = &mut self.dialog else { return };
        let Some(v) = d.schedule.as_mut() else { return };
        if v.mode != Mode::Pick {
            return;
        }
        match ch {
            ':' if v.focus == Part::Schedule(HOUR) => {
                v.commit_drafts();
                v.snap();
                v.focus = Part::Schedule(MINUTE);
                v.input_selected = true;
                self.dialog_changed();
                self.events |= EV_FOCUS;
            }
            'a' | 'A' | 'p' | 'P'
                if v.hour12 && matches!(v.focus, Part::Schedule(HOUR | MINUTE | AM | PM)) =>
            {
                let pm = matches!(ch, 'p' | 'P');
                if !pm && v.am_passed() {
                    return;
                }
                v.commit_drafts();
                v.hour = scheduled::set_hour_pm(v.hour, pm);
                v.snap();
                d.error = None;
                self.dialog_changed();
            }
            '0'..='9' if v.focus == Part::Schedule(HOUR) => {
                let draft = if v.input_selected {
                    v.input_selected = false;
                    v.hour_draft.insert(String::new())
                } else {
                    v.hour_draft.get_or_insert_with(String::new)
                };
                if draft.len() < 2 {
                    draft.push(ch);
                }
                if let Some(h24) = scheduled::parse_hour_live(draft, v.hour12, v.hour >= 12) {
                    v.hour = h24;
                    d.error = None;
                }
                self.dialog_changed();
            }
            '0'..='9' if v.focus == Part::Schedule(MINUTE) => {
                let draft = if v.input_selected {
                    v.input_selected = false;
                    v.minute_draft.insert(String::new())
                } else {
                    v.minute_draft.get_or_insert_with(String::new)
                };
                if draft.len() < 2 {
                    draft.push(ch);
                }
                if let Some(m) = scheduled::parse_minute_live(draft) {
                    v.minute = m;
                    d.error = None;
                }
                self.dialog_changed();
            }
            _ => {}
        }
    }

    /// Scroll wheel stepping when hovering the Hour or Minute input (the
    /// keyboard stays where it was).
    pub fn schedule_wheel(&mut self, hit: Option<Part>, delta: i8) {
        let Some(d) = &mut self.dialog else { return };
        let Some(v) = d.schedule.as_mut() else { return };
        if v.mode != Mode::Pick {
            return;
        }
        match hit {
            Some(Part::Schedule(HOUR)) => {
                v.commit_drafts();
                v.hour = scheduled::step_hour(v.hour, delta);
            }
            Some(Part::Schedule(MINUTE)) => {
                v.commit_drafts();
                v.minute = scheduled::step_minute(v.minute, delta);
            }
            _ => return,
        }
        v.snap();
        v.focus_visible = false;
        d.error = None;
        self.dialog_changed();
    }

    /// Keys on the card: Tab moves between controls (calendar grid counts as
    /// one roving stop), arrows navigate calendar days or step time fields,
    /// Enter submits from time/calendar controls, Escape closes.
    pub fn schedule_key(&mut self, vk: VIRTUAL_KEY, shift: bool) {
        let Some(d) = &mut self.dialog else { return };
        let Some(v) = &d.schedule else { return };
        let focus = v.focus;
        let mode = v.mode.clone();
        match vk {
            VK_ESCAPE => return self.dismiss_dialog(),
            VK_RETURN => {
                if mode == Mode::Pick
                    && matches!(focus, Part::Schedule(k) if is_input(k) || is_cal_day(k))
                {
                    return self.schedule_activate_inner(Part::Primary, true);
                }
                return self.schedule_activate_inner(focus, true);
            }
            VK_BACK if mode == Mode::Pick && matches!(focus, Part::Schedule(HOUR | MINUTE)) => {
                if let Some(v) = d.schedule.as_mut() {
                    let is_hour = focus == Part::Schedule(HOUR);
                    if v.input_selected {
                        v.input_selected = false;
                        if is_hour {
                            v.hour_draft = Some(String::new());
                        } else {
                            v.minute_draft = Some(String::new());
                        }
                    } else if is_hour {
                        let draft = v
                            .hour_draft
                            .get_or_insert_with(|| scheduled::format_hour_input(v.hour, v.hour12));
                        draft.pop();
                        if let Some(h24) = scheduled::parse_hour_live(draft, v.hour12, v.hour >= 12)
                        {
                            v.hour = h24;
                            d.error = None;
                        }
                    } else {
                        let draft = v
                            .minute_draft
                            .get_or_insert_with(|| scheduled::format_minute_input(v.minute));
                        draft.pop();
                        if let Some(m) = scheduled::parse_minute_live(draft) {
                            v.minute = m;
                            d.error = None;
                        }
                    }
                }
            }
            VK_UP | VK_DOWN
                if mode == Mode::Pick && matches!(focus, Part::Schedule(HOUR | MINUTE)) =>
            {
                let delta = if vk == VK_UP { 1 } else { -1 };
                if let Some(v) = d.schedule.as_mut() {
                    v.commit_drafts();
                    if focus == Part::Schedule(HOUR) {
                        v.hour = scheduled::step_hour(v.hour, delta);
                    } else {
                        v.minute = scheduled::step_minute(v.minute, delta);
                    }
                    v.snap();
                    v.input_selected = true;
                    v.focus_visible = true;
                }
                d.error = None;
            }
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN
                if mode == Mode::Pick && matches!(focus, Part::Schedule(k) if is_cal_day(k)) =>
            {
                let delta = match vk {
                    VK_LEFT => -1,
                    VK_RIGHT => 1,
                    VK_UP => -7,
                    _ => 7,
                };
                if let Some(v) = d.schedule.as_mut() {
                    if let Some(next) =
                        scheduled::shift_day_clamped(v.selected_day, delta, v.min_day, v.max_day)
                    {
                        v.select_day(next);
                        if let Some(slot) = v.selected_cell_slot() {
                            v.focus = slot;
                        }
                        d.error = None;
                    }
                    v.focus_visible = true;
                }
            }
            VK_LEFT | VK_RIGHT | VK_SPACE
                if matches!(focus, Part::Schedule(YOURS | THEIRS | AM | PM)) =>
            {
                let next = match focus {
                    Part::Schedule(YOURS) => Part::Schedule(THEIRS),
                    Part::Schedule(THEIRS) => Part::Schedule(YOURS),
                    Part::Schedule(AM) => Part::Schedule(PM),
                    _ => Part::Schedule(AM),
                };
                if let Some(v) = d.schedule.as_mut() {
                    v.focus_visible = true;
                }
                return self.schedule_activate_inner(next, true);
            }
            VK_SPACE => {
                if matches!(focus, Part::Schedule(k) if is_input(k)) {
                    return;
                }
                return self.schedule_activate_inner(focus, true);
            }
            VK_TAB | VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT => {
                let back = shift && vk == VK_TAB || vk == VK_UP || vk == VK_LEFT;
                let selected_day_slot = d.view().selected_cell_slot();
                let mut seen_cal = false;
                let choices: Vec<_> = d
                    .parts()
                    .filter(|p| {
                        if !d.schedule_enabled(*p) {
                            return false;
                        }
                        if matches!(p, Part::Schedule(k) if is_cal_day(*k)) {
                            if seen_cal {
                                return false;
                            }
                            if Some(*p) == selected_day_slot {
                                seen_cal = true;
                                return true;
                            }
                            return false;
                        }
                        true
                    })
                    .collect();
                if choices.is_empty() {
                    return;
                }
                let i = choices.iter().position(|p| *p == focus).unwrap_or(0);
                let n = choices.len();
                let target = choices[(i + if back { n - 1 } else { 1 }) % n];
                d.schedule_focus(target);
                if let Some(v) = d.schedule.as_mut() {
                    v.focus_visible = true;
                }
            }
            _ => return,
        }
        self.dialog_changed();
        self.events |= EV_FOCUS;
    }

    /// A schedule was accepted: the composer (or that conversation's
    /// draft) clears if it still holds what was scheduled, its reply goes
    /// as a send's does, the cleared draft syncs at once, and the message
    /// shows in the conversation's scheduled list, opened if it was
    /// collapsed (no `Scheduled for <when>.`: the row says when).
    pub fn scheduled_done(&mut self, channel: &str, text: &str, reply: Option<&str>) {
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
        let l = &mut self.scheduled_list;
        if l.shown.as_deref().is_none_or(|shown| shown == channel) {
            l.collapsed = false;
        }
        self.scheduled_changed();
    }

    /// `Scheduled for <when>.` above the composer, briefly, after the
    /// forward picker's forwards (they go to other conversations).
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

/// Whether a list slot is an icon-only button (Edit, Delete), named by its
/// tooltip.
pub fn is_list_icon(k: u16) -> bool {
    slot(k).is_some_and(|(_, s)| matches!(s, ROW_EDIT | ROW_DELETE))
}

/// A row's text as sent messages show it: the formatting markers gone and
/// their styles kept as UTF-16 runs (start, length, `formatting` style
/// bits, whether it is a link), its first [`scheduled::PREVIEW`] visible
/// characters, then how many files it carries.
struct Preview {
    text: String,
    runs: Vec<(u32, u32, i32, bool)>,
}

impl Preview {
    fn of(item: &ScheduledMessage) -> Option<Self> {
        use crate::model::Span;
        let text = item.text.trim();
        if text.is_empty() {
            return item.preview().map(|text| Self {
                text,
                runs: Vec::new(),
            });
        }
        let mut out = String::new();
        let mut runs: Vec<(usize, usize, i32, bool)> = Vec::new();
        for span in crate::live::spans(text, &[]) {
            let (piece, style, link) = match span {
                Span::Rich {
                    text, style, href, ..
                } => (text, style, href.is_some()),
                // A fenced block's lines, without its language header.
                Span::CodeBlock { token: 255, .. } => continue,
                Span::CodeBlock { text, .. } => (text, crate::formatting::CODE_BLOCK, false),
                _ => continue,
            };
            let start = out.len();
            out.push_str(&piece);
            if style != 0 || link {
                runs.push((start, out.len(), style, link));
            }
        }
        // Styles stop where the kept text does (before `…` and the files).
        let mut kept = out.len();
        if let Some((end, _)) = out.char_indices().nth(scheduled::PREVIEW) {
            out.truncate(end);
            out.truncate(out.trim_end().len());
            kept = out.len();
            out.push('\u{2026}');
        }
        let files = match item.attachments.len() {
            0 => None,
            1 => Some("1 file".to_owned()),
            n => Some(format!("{n} files")),
        };
        if let Some(files) = files {
            out.push_str(" · ");
            out.push_str(&files);
        }
        let u16_at = |b: usize| out[..b].encode_utf16().count() as u32;
        let runs = runs
            .into_iter()
            .filter_map(|(a, b, style, link)| {
                let b = b.min(kept);
                (a < b).then(|| (u16_at(a), u16_at(b) - u16_at(a), style, link))
            })
            .collect();
        Some(Self { text: out, runs })
    }

    /// Ranges with any of `style`'s bits, joined where they follow on.
    fn ranges(&self, style: i32) -> Vec<(u32, u32)> {
        let mut out = Vec::new();
        for &(s, l, st, _) in &self.runs {
            if st & style != 0 {
                gfx::join_range(&mut out, s as usize, l as usize);
            }
        }
        out
    }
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
    /// Closed by the bar; a new conversation's list and a message just
    /// scheduled open it.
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
    /// Row parts before scrolling, the lines between rows, and each row's
    /// top and bottom.
    parts: Vec<(u16, Rect)>,
    seps: Vec<f32>,
    rows: Vec<(f32, f32)>,
    /// The field's text origin, before scrolling.
    field_origin: (f32, f32),
    /// The button under the pointer, whether the bar is, and the row.
    pub hover: Option<u16>,
    pub bar_hover: bool,
    row_hover: Option<usize>,
    /// The keyboard's part: the bar, a button or the field.
    pub focus: Option<u16>,
    /// The keyboard moved there (Tab, a key), so its part draws the focus
    /// ring; a click clears it.
    pub focus_visible: bool,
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
            ROW_TEXT => Preview::of(item).map(|p| p.text).unwrap_or_default(),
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

    /// The row under panel point (x, y), inside the list.
    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        let (top, h) = self.body;
        if !self.is_open() || x < 0.0 || x >= self.w || y < top || y >= top + h {
            return None;
        }
        let y = y + self.scroll;
        self.rows.iter().position(|&(t, b)| y >= t && y < b)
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

    /// The first two lines of a row's text, styled as sent messages are
    /// (bold, italic, underline, strikethrough, code, links, spoilers and
    /// quotes), ending in `…` when there is more.
    fn preview_layout(g: &Gfx, p: &Preview, w: f32) -> Result<(IDWriteTextLayout, f32)> {
        use crate::formatting::{
            BOLD, CODE, CODE_BLOCK, ITALIC, QUOTE, SPOILER, STRIKETHROUGH, UNDERLINE,
        };
        let l = layout(g, &p.text, &g.formats.dialog_note, w)?;
        unsafe {
            for &(start, length, style, link) in &p.runs {
                let r = DWRITE_TEXT_RANGE {
                    startPosition: start,
                    length,
                };
                if style & BOLD != 0 {
                    l.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, r)?;
                }
                if style & ITALIC != 0 {
                    l.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, r)?;
                }
                if style & UNDERLINE != 0 {
                    l.SetUnderline(true, r)?;
                }
                if style & STRIKETHROUGH != 0 {
                    l.SetStrikethrough(true, r)?;
                }
                if style & (CODE | CODE_BLOCK) != 0 {
                    l.SetFontCollection(&g.fonts, r)?;
                    l.SetFontFamilyName(windows::core::w!("Paper Mono"), r)?;
                    l.SetFontSize(11.5, r)?;
                }
                if style & SPOILER != 0 {
                    l.SetDrawingEffect(&g.brushes.hidden, r)?;
                } else if link {
                    l.SetDrawingEffect(&g.brushes.link, r)?;
                }
            }
        }
        gfx::indent_quotes(&l, &gfx::wide(&p.text), &p.ranges(QUOTE))?;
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
        self.rows.clear();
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
            let row_top = y;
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
            } else if let Some(preview) = Preview::of(&item) {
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
                let bw = if is_list_icon(p) {
                    ROW_BUTTON_H
                } else {
                    width(&layout(g, &self.name(p), &g.formats.button, 1e6)?) + 20.0
                };
                if x > 0.0 && x + bw > inner {
                    x = 0.0;
                    y += ROW_BUTTON_H + 6.0;
                }
                self.parts.push((p, (LIST_PAD + x, y, bw, ROW_BUTTON_H)));
                x += bw + 6.0;
            }
            y += ROW_BUTTON_H + 10.0;
            self.rows.push((row_top, y));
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
        if self.focus_visible && self.focus == Some(BAR) {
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
        if let Some(&(t, b)) = self.row_hover.and_then(|k| self.rows.get(k)) {
            let (t, b) = (t - self.scroll, b - self.scroll);
            // Inset 4 DIPs in the list's 10-DIP corners (so concentric at
            // 6), clear of the lines between rows.
            fill_round(
                dc,
                rect(4.0, t + 3.0, self.w - 4.0, b - 3.0),
                6.0,
                &g.brushes.hover,
            );
        }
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
                    let Some(p) = Preview::of(item) else { continue };
                    let (l, lh) = Self::preview_layout(g, &p, w)?;
                    // Inline code pills, hidden spoilers' blocks, link
                    // washes and quote bars, as on a sent message.
                    let fill = |ranges: Vec<(u32, u32)>, brush: &ID2D1SolidColorBrush, pad: f32| {
                        for (s, n) in ranges {
                            for m in gfx::range_rects(&l, s, n) {
                                if m.top + m.height > lh + 0.5 {
                                    continue;
                                }
                                fill_round(
                                    dc,
                                    rect(
                                        x + m.left - pad,
                                        y + m.top,
                                        x + m.left + m.width + pad,
                                        y + m.top + m.height,
                                    ),
                                    crate::theme::RADIUS_SMALL,
                                    brush,
                                );
                            }
                        }
                    };
                    fill(p.ranges(crate::formatting::CODE), &g.brushes.raised, 2.0);
                    fill(p.ranges(crate::formatting::SPOILER), &g.brushes.border, 1.0);
                    let links = p
                        .runs
                        .iter()
                        .filter(|r| r.3)
                        .map(|&(s, n, ..)| (s, n))
                        .collect();
                    fill(links, &g.brushes.link_bg, 2.0);
                    for (s, n) in p.ranges(crate::formatting::QUOTE) {
                        if let Some((t, b)) = gfx::range_extent(&l, s, n) {
                            unsafe {
                                dc.FillRectangle(
                                    &rect(x, y + t, x + gfx::QUOTE_BAR, y + b.min(lh)),
                                    &g.brushes.border,
                                );
                            }
                        }
                    }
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
                        if self.field.focused && self.focus_visible {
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
                    if let Some(icon) = match s {
                        ROW_EDIT => Some(Icon::Pencil),
                        ROW_DELETE => Some(Icon::Trash),
                        _ => None,
                    } {
                        // Icon-only, named by its tooltip and for screen
                        // readers.
                        draw_button(g, dc, "", (x, y, w, h), tone, state)?;
                        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
                        icons::draw(
                            dc,
                            icon,
                            rect(cx - 8.0, cy - 8.0, cx + 8.0, cy + 8.0),
                            tone.colors(state).2,
                            1.0,
                        );
                    } else {
                        draw_button(g, dc, &self.name(k), (x, y, w, h), tone, state)?;
                    }
                    if self.focus_visible && self.focus == Some(k) {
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
            l.row_hover = None;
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

    /// The bar, the rows and the list's buttons follow the pointer.
    pub fn track_scheduled_hover(&mut self) {
        let at = self.pointer.and_then(|(x, y)| self.scheduled_list_at(x, y));
        let hover = at.filter(|k| *k != BAR && !is_list_field(*k));
        let bar = at == Some(BAR);
        let row = self.pointer.and_then(|(x, y)| {
            let (nx, ny, _, _) = self.note_rect().filter(|_| self.note_bar)?;
            self.scheduled_list.row_at(x - nx, y - ny)
        });
        let l = &mut self.scheduled_list;
        if (hover, bar, row) != (l.hover, l.bar_hover, l.row_hover) {
            l.hover = hover;
            l.bar_hover = bar;
            l.row_hover = row;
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
        // A click never leaves a focus ring.
        self.scheduled_list.focus_visible = false;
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
                self.scheduled_list.focus_visible = true;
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
                self.scheduled_list.focus_visible = true;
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
        self.scheduled_list.focus_visible = true;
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
            ROW_MOVE => self.open_scheduled_card(Mode::Pick, &item),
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
        let reschedule = mode == Mode::Pick;
        if reschedule {
            // Picked again in the zone it was picked in, when that is the
            // recipient's.
            picker.theirs = picker
                .other
                .as_ref()
                .is_some_and(|(_, zone)| *zone == item.time_zone);
        }
        let mut v = View::new(
            mode,
            Some(item.channel_id.clone()),
            picker,
            if reschedule { item.at() } else { None },
        );
        if reschedule {
            v.target = Target::Reschedule(item.id.clone());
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
