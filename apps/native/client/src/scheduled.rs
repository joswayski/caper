//! Scheduled messages (docs/media.md, "Scheduled messages"): a message
//! written now that the API sends later. This holds what every Rust desktop
//! client shares: the account's pending and failed list (kept from
//! `GET /api/scheduled-messages` and `scheduled.updated` events), who a
//! conversation reaches by time zone, the Schedule message menu's presets,
//! wall-clock times in any IANA zone turned into instants (DST-correct, with
//! jiff's tz database), and the labels the menu, dialog and bar show.

use jiff::SignedDuration;
pub use jiff::Timestamp;
pub use jiff::civil::Date;
use jiff::civil::Weekday;
use jiff::tz::TimeZone;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

/// How far ahead a message can be scheduled, as the API allows.
pub const MAX_DAYS: i64 = 365;
/// The zone used when the device reports none (the API needs one to store
/// beside a picked time).
pub const FALLBACK_ZONE: &str = "UTC";
/// How long `Scheduled for <when>.` shows after scheduling.
pub const CONFIRMATION: std::time::Duration = std::time::Duration::from_secs(4);

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MONTHS_LONG: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
/// Short Sunday-first weekday column headings for the inline month calendar.
pub const WEEKDAY_SHORT: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];

/// One cell of the inline 7×6 month calendar (Sunday-first).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarCell {
    pub date: Date,
    /// Leading previous-month or trailing next-month day.
    pub outside: bool,
    /// Falls within `[min_day, max_day]` (today through a year ahead).
    pub selectable: bool,
    /// Matches `today` in the active time zone.
    pub is_today: bool,
}

/// `December 2026` for the inline calendar's header bar.
pub fn month_year_label(year: i16, month: i8) -> String {
    let idx = usize::from((month - 1).clamp(0, 11) as u8);
    format!("{} {year}", MONTHS_LONG[idx])
}

/// Linear month index for bounds comparisons.
pub fn month_key(year: i16, month: i8) -> i32 {
    i32::from(year) * 12 + i32::from(month - 1)
}

/// Shifts `(year, month)` by `delta` months, rolling across year boundaries.
pub fn shift_month(year: i16, month: i8, delta: i32) -> (i16, i8) {
    let total = month_key(year, month) + delta;
    (
        total.div_euclid(12) as i16,
        (total.rem_euclid(12) + 1) as i8,
    )
}

/// Whether stepping the calendar month by `delta` stays within `[min_day, max_day]`.
pub fn can_step_month(year: i16, month: i8, delta: i32, min_day: Date, max_day: Date) -> bool {
    let cur = month_key(year, month);
    if delta < 0 {
        cur > month_key(min_day.year(), min_day.month())
    } else if delta > 0 {
        cur < month_key(max_day.year(), max_day.month())
    } else {
        true
    }
}

/// Builds the fixed 7×6 (42-cell) Sunday-first calendar grid for `(year, month)`.
pub fn calendar_cells(
    year: i16,
    month: i8,
    today: Date,
    min_day: Date,
    max_day: Date,
) -> [CalendarCell; 42] {
    let first = Date::new(year, month, 1).unwrap_or(today);
    let offset = i64::from(first.weekday().to_sunday_zero_offset());
    let start = first
        .checked_sub(jiff::Span::new().days(offset))
        .unwrap_or(first);
    std::array::from_fn(|i| {
        let date = start
            .checked_add(jiff::Span::new().days(i as i64))
            .unwrap_or(start);
        CalendarCell {
            date,
            outside: date.year() != year || date.month() != month,
            selectable: date >= min_day && date <= max_day,
            is_today: date == today,
        }
    })
}

/// Moves `day` by `delta` days when the target remains within `[min_day, max_day]`.
pub fn shift_day_clamped(day: Date, delta: i64, min_day: Date, max_day: Date) -> Option<Date> {
    let next = day.checked_add(jiff::Span::new().days(delta)).ok()?;
    (next >= min_day && next <= max_day).then_some(next)
}

/// Formats a 24-hour value for the centered Hour input (`"9"` in 12h, `"09"` in 24h).
pub fn format_hour_input(hour24: i8, hour12: bool) -> String {
    let hour24 = hour24.rem_euclid(24);
    if hour12 {
        match hour24 % 12 {
            0 => "12".into(),
            h => h.to_string(),
        }
    } else {
        format!("{hour24:02}")
    }
}

/// Formats a minute value for the centered Minute input (`"00"`–`"59"`).
pub fn format_minute_input(minute: i8) -> String {
    format!("{:02}", minute.clamp(0, 59))
}

/// Parses typed digits into a 24-hour value while editing, returning `None` if
/// the partial text is not yet in range.
pub fn parse_hour_live(raw: &str, hour12: bool, is_pm: bool) -> Option<i8> {
    let digits: String = raw.chars().filter(char::is_ascii_digit).take(2).collect();
    if digits.is_empty() {
        return None;
    }
    let parsed: i32 = digits.parse().ok()?;
    if hour12 {
        (1..=12)
            .contains(&parsed)
            .then_some((parsed % 12) as i8 + if is_pm { 12 } else { 0 })
    } else {
        (0..=23).contains(&parsed).then_some(parsed as i8)
    }
}

/// Commits and clamps typed digits for the Hour input on blur or submit.
pub fn commit_hour_input(raw: &str, hour12: bool, is_pm: bool, fallback: i8) -> i8 {
    let digits: String = raw.chars().filter(char::is_ascii_digit).take(2).collect();
    let Ok(parsed) = digits.parse::<i32>() else {
        return fallback;
    };
    if hour12 {
        let clamped = parsed.clamp(1, 12) as i8;
        (clamped % 12) + if is_pm { 12 } else { 0 }
    } else {
        parsed.clamp(0, 23) as i8
    }
}

/// Parses typed digits into a minute value while editing.
pub fn parse_minute_live(raw: &str) -> Option<i8> {
    let digits: String = raw.chars().filter(char::is_ascii_digit).take(2).collect();
    if digits.is_empty() {
        return None;
    }
    let parsed: i32 = digits.parse().ok()?;
    (0..=59).contains(&parsed).then_some(parsed as i8)
}

/// Commits and clamps typed digits for the Minute input on blur or submit.
pub fn commit_minute_input(raw: &str, fallback: i8) -> i8 {
    let digits: String = raw.chars().filter(char::is_ascii_digit).take(2).collect();
    match digits.parse::<i32>() {
        Ok(parsed) => parsed.clamp(0, 59) as i8,
        Err(_) => fallback,
    }
}

/// Steps a 24-hour value by `delta`, wrapping around midnight.
pub fn step_hour(hour24: i8, delta: i8) -> i8 {
    (hour24 + delta).rem_euclid(24)
}

/// Steps a minute value by `delta`, wrapping modulo 60.
pub fn step_minute(minute: i8, delta: i8) -> i8 {
    (minute + delta).rem_euclid(60)
}

/// Moves `hour24` to AM (`pm = false`) or PM (`pm = true`), preserving the 12-hour numeral.
pub fn set_hour_pm(hour24: i8, pm: bool) -> i8 {
    let h12 = hour24.rem_euclid(12);
    if pm { h12 + 12 } else { h12 }
}

/// A scheduled message as the API returns it.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledMessage {
    pub id: String,
    pub channel_id: String,
    #[serde(default)]
    pub space_id: Option<String>,
    #[serde(default)]
    pub conversation_name: String,
    #[serde(default)]
    pub text: String,
    /// The still-staged files, signed like a draft's.
    #[serde(default)]
    pub attachments: Vec<Value>,
    #[serde(default)]
    pub suppress_embeds: bool,
    pub send_at: String,
    /// The zone the time was picked in.
    pub time_zone: String,
    /// `pending`, `sent`, `failed` or `canceled`.
    pub status: String,
    #[serde(default)]
    pub failure: Option<String>,
    #[serde(default)]
    pub message_id: Option<String>,
    /// A reply to this message in the same conversation.
    #[serde(default)]
    pub reply_to: Option<ScheduledReply>,
    /// A forward of this message; `text` is its note.
    #[serde(default)]
    pub forward: Option<ScheduledForward>,
}

/// What a scheduled reply answers; `author_name` is None once the message
/// is deleted.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledReply {
    pub id: String,
    #[serde(default)]
    pub author_name: Option<String>,
}

/// What a scheduled forward shares; `author_name` is None once the message
/// is deleted.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledForward {
    pub channel_id: String,
    pub message_id: String,
    #[serde(default)]
    pub author_name: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct ScheduledList {
    pub scheduled: Vec<ScheduledMessage>,
}

impl ScheduledMessage {
    pub fn at(&self) -> Option<Timestamp> {
        self.send_at.parse().ok()
    }

    pub fn failed(&self) -> bool {
        self.status == "failed"
    }

    /// Pending or failed: still in the list.
    pub fn open(&self) -> bool {
        matches!(self.status.as_str(), "pending" | "failed")
    }

    /// The row's text, shown on up to two lines: its first
    /// [`PREVIEW`] characters (`clip`), how many files it carries (both:
    /// `hello · 2 files`), or None for a reply or forward with neither
    /// (its context line says what it is).
    pub fn preview(&self) -> Option<String> {
        let text = self.text.trim();
        let files = match self.attachments.len() {
            0 => None,
            1 => Some("1 file".to_owned()),
            n => Some(format!("{n} files")),
        };
        match (text.is_empty(), files) {
            (false, Some(files)) => Some(format!("{} · {files}", clip(text))),
            (false, None) => Some(clip(text)),
            (true, Some(files)) => Some(files),
            (true, None) if self.context().is_some() => None,
            (true, None) => Some("Message".into()),
        }
    }

    /// Whether Edit's Save can send `text`: a blank text needs files, or
    /// is a forward's empty note.
    pub fn can_save(&self, text: &str) -> bool {
        !text.trim().is_empty() || !self.attachments.is_empty() || self.forward.is_some()
    }

    /// Delete's question: when a pending one was going to send, and that it
    /// can't be undone.
    pub fn delete_notice(&self, mine: &str, now: Timestamp, hour12: bool) -> String {
        let when = self
            .at()
            .filter(|_| self.status == "pending")
            .map(|at| {
                format!(
                    "It was going to send {}. ",
                    when_in_sentence(at, mine, now, hour12)
                )
            })
            .unwrap_or_default();
        format!("{when}This can\u{2019}t be undone.")
    }

    /// Send now's question in a one-to-one DM whose recipient (`who`, by
    /// first name) has Do Not Disturb on.
    pub fn send_now_notice(&self, who: &str, mine: &str, now: Timestamp, hour12: bool) -> String {
        let when = self
            .at()
            .map(|at| {
                format!(
                    " It was going to send {}.",
                    when_in_sentence(at, mine, now, hour12)
                )
            })
            .unwrap_or_default();
        format!(
            "{who} has Do Not Disturb on, so they won\u{2019}t be notified until it ends.{when}"
        )
    }

    /// The line above a reply's or forward's text: `Reply to Bob`,
    /// `Forward of Bob's message`, or `Reply` / `Forward` once the message
    /// is deleted; None for a plain message.
    pub fn context(&self) -> Option<String> {
        fn named(name: &Option<String>) -> Option<&str> {
            name.as_deref().filter(|name| !name.is_empty())
        }
        if let Some(forward) = &self.forward {
            return Some(match named(&forward.author_name) {
                Some(name) => format!("Forward of {name}\u{2019}s message"),
                None => "Forward".into(),
            });
        }
        let reply = self.reply_to.as_ref()?;
        Some(match named(&reply.author_name) {
            Some(name) => format!("Reply to {name}"),
            None => "Reply".into(),
        })
    }

    /// The row's second line: `Not sent: <failure>`, or when it sends in
    /// `mine` (the device's zone), with the picked zone's time when its
    /// offset differs (`Tomorrow at 9:00 AM · 3:00 PM Berlin time`).
    pub fn when_line(&self, mine: &str, now: Timestamp, hour12: bool) -> String {
        if self.failed() {
            return format!(
                "Not sent: {}",
                self.failure.as_deref().unwrap_or("something went wrong")
            );
        }
        let Some(at) = self.at() else {
            return String::new();
        };
        let when = when(at, mine, now, hour12);
        if same_offset(mine, &self.time_zone, at) {
            when
        } else {
            format!(
                "{when} · {} {} time",
                format_time(at, &self.time_zone, hour12),
                city(&self.time_zone)
            )
        }
    }
}

/// `GET /api/conversations/{channelId}/time-zones`: who a message there
/// reaches, not counting you.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConversationZones {
    #[serde(default)]
    pub recipient: Option<Recipient>,
    #[serde(default)]
    pub zones: Vec<ZoneCount>,
    #[serde(default)]
    pub unknown: u64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Recipient {
    pub name: String,
    #[serde(default)]
    pub time_zone: Option<String>,
    /// Their Do Not Disturb is on.
    #[serde(default)]
    pub paused: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ZoneCount {
    pub time_zone: String,
    #[serde(default)]
    pub members: u64,
    /// One of them, whoever posted there most recently.
    #[serde(default)]
    pub example: Option<String>,
}

/// A group of other readers sharing one UTC offset, represented by one full display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoneExample {
    pub name: String,
    pub members: u64,
    pub time_zone: String,
}

impl ZoneExample {
    /// `"Dr. Backwood"`, `"Dr. Backwood & 1 other"`, or `"Dr. Backwood & 3 others"`.
    pub fn label(&self) -> String {
        let extra = self.members.saturating_sub(1);
        if extra == 0 {
            self.name.clone()
        } else if extra == 1 {
            format!("{} & 1 other", self.name)
        } else {
            format!("{} & {extra} others", self.name)
        }
    }
}

impl ConversationZones {
    /// A one-to-one DM's recipient's display name, when their Do Not Disturb
    /// is on (Send now asks first).
    pub fn paused(&self) -> Option<String> {
        let recipient = self.recipient.as_ref().filter(|r| r.paused)?;
        let trimmed = recipient.name.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }

    /// A one-to-one DM's recipient, when they reported a zone whose offset
    /// differs from `mine` right now: their name and zone.
    pub fn other(&self, mine: &str, now: Timestamp) -> Option<(String, String)> {
        let recipient = self.recipient.as_ref()?;
        let zone = recipient.time_zone.as_deref()?;
        let name = recipient.name.trim();
        (!name.is_empty() && zone_of(zone).is_some() && !same_offset(mine, zone, now))
            .then(|| (name.to_owned(), zone.to_owned()))
    }

    /// How many distinct UTC offsets the readers' known zones (yours
    /// included) have right now: New York and Toronto count once.
    pub fn offsets(&self, mine: Option<&str>, now: Timestamp) -> usize {
        let mut offsets: Vec<i32> = self
            .zones
            .iter()
            .map(|zone| zone.time_zone.as_str())
            .chain(mine)
            .filter_map(|zone| offset_seconds(zone, now))
            .collect();
        offsets.sort_unstable();
        offsets.dedup();
        offsets.len()
    }

    /// How many distinct UTC offsets among other readers differ from `mine`
    /// right now (never counting your own offset).
    pub fn other_offsets(&self, mine: Option<&str>, now: Timestamp) -> usize {
        let own = mine.and_then(|zone| offset_seconds(zone, now));
        let mut offsets: Vec<i32> = self
            .zones
            .iter()
            .filter_map(|zone| offset_seconds(&zone.time_zone, now))
            .filter(|offset| Some(*offset) != own)
            .collect();
        offsets.sort_unstable();
        offsets.dedup();
        offsets.len()
    }

    /// Up to `limit` groups of readers a channel message reaches on other
    /// clocks than `mine`, one per UTC offset, the offsets with the most people
    /// first, keeping full display names and member counts.
    pub fn examples(&self, mine: &str, now: Timestamp, limit: usize) -> Vec<ZoneExample> {
        if self.recipient.is_some() {
            return Vec::new();
        }
        struct Group {
            offset: i32,
            members: u64,
            example: Option<(String, String)>,
        }
        let own = offset_seconds(mine, now);
        // In the API's largest-first order.
        let mut groups: Vec<Group> = Vec::new();
        for zone in &self.zones {
            let Some(offset) = offset_seconds(&zone.time_zone, now) else {
                continue;
            };
            if Some(offset) == own {
                continue;
            }
            let index = match groups.iter().position(|group| group.offset == offset) {
                Some(index) => index,
                None => {
                    groups.push(Group {
                        offset,
                        members: 0,
                        example: None,
                    });
                    groups.len() - 1
                }
            };
            let group = &mut groups[index];
            group.members += zone.members;
            let full_name = zone
                .example
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty());
            if group.example.is_none()
                && let Some(full_name) = full_name
            {
                group.example = Some((full_name.to_owned(), zone.time_zone.clone()));
            }
        }
        groups.retain(|group| group.example.is_some());
        groups.sort_by(|a, b| b.members.cmp(&a.members).then(a.offset.cmp(&b.offset)));
        groups
            .into_iter()
            .take(limit)
            .filter_map(|group| {
                let (name, time_zone) = group.example?;
                Some(ZoneExample {
                    name,
                    members: group.members,
                    time_zone,
                })
            })
            .collect()
    }

    /// Channels' and group DMs' `Reaches N other time zones` notice when 2+
    /// other offsets differ from yours (or 1 other offset with no named example).
    pub fn notice(&self, mine: Option<&str>, now: Timestamp) -> Option<String> {
        if self.recipient.is_some() {
            return None;
        }
        let n = self.other_offsets(mine, now);
        if n >= 2 {
            Some(format!("Reaches {n} other time zones"))
        } else if n == 1
            && self
                .examples(mine.unwrap_or(FALLBACK_ZONE), now, 1)
                .is_empty()
        {
            Some("Reaches 1 other time zone".into())
        } else {
            None
        }
    }
}

/// The account's pending and failed scheduled messages, soonest first, and
/// what each conversation's readers' zones were when last asked.
#[derive(Debug, Default)]
pub struct Scheduled {
    items: Vec<ScheduledMessage>,
    zones: HashMap<String, ConversationZones>,
    /// The zone last reported with `PUT /api/account/time-zone`.
    reported: Option<String>,
}

impl Scheduled {
    /// Signed out, or another account: nothing carries over.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// `GET /api/scheduled-messages` answered (the profiles subscription
    /// became ready): the list is replaced.
    pub fn loaded(&mut self, items: Vec<ScheduledMessage>) {
        self.items = items.into_iter().filter(ScheduledMessage::open).collect();
        self.sort();
    }

    /// A `scheduled.updated` event or a request's answer: upserted by id;
    /// `sent` and `canceled` leave the list. Whether it changed.
    pub fn apply(&mut self, item: ScheduledMessage) -> bool {
        let at = self.items.iter().position(|old| old.id == item.id);
        match (at, item.open()) {
            (Some(k), true) if self.items[k] == item => return false,
            (Some(k), true) => self.items[k] = item,
            (Some(k), false) => {
                self.items.remove(k);
            }
            (None, true) => self.items.push(item),
            (None, false) => return false,
        }
        self.sort();
        true
    }

    fn sort(&mut self) {
        self.items
            .sort_by(|a, b| a.at().cmp(&b.at()).then_with(|| a.id.cmp(&b.id)));
    }

    pub fn get(&self, id: &str) -> Option<&ScheduledMessage> {
        self.items.iter().find(|item| item.id == id)
    }

    /// `channel`'s pending and failed messages, soonest first.
    pub fn in_channel<'a>(
        &'a self,
        channel: &'a str,
    ) -> impl Iterator<Item = &'a ScheduledMessage> + 'a {
        self.items
            .iter()
            .filter(move |item| item.channel_id == channel)
    }

    /// The bar above `channel`'s composer: `1 scheduled message · Tomorrow
    /// at 9:00 AM` or `N scheduled messages`, `· Not sent` when one failed.
    pub fn bar(&self, channel: &str, mine: &str, now: Timestamp, hour12: bool) -> Option<String> {
        let items: Vec<&ScheduledMessage> = self.in_channel(channel).collect();
        let first = items.first()?;
        let failed = items.iter().any(|item| item.failed());
        let mut label = if items.len() == 1 {
            "1 scheduled message".to_owned()
        } else {
            format!("{} scheduled messages", items.len())
        };
        if failed {
            label.push_str(" · Not sent");
        } else if items.len() == 1
            && let Some(at) = first.at()
        {
            label.push_str(" · ");
            label.push_str(&when(at, mine, now, hour12));
        }
        Some(label)
    }

    pub fn zones(&self, channel: &str) -> Option<&ConversationZones> {
        self.zones.get(channel)
    }

    pub fn set_zones(&mut self, channel: String, zones: ConversationZones) {
        self.zones.insert(channel, zones);
    }

    /// The device's zone when it was never reported, or changed since:
    /// what `PUT /api/account/time-zone` sends now. A device without an
    /// IANA zone sends nothing.
    pub fn zone_to_report(&mut self, current: Option<String>) -> Option<String> {
        let current = current?;
        if self.reported.as_ref() == Some(&current) {
            return None;
        }
        self.reported = Some(current.clone());
        Some(current)
    }

    /// The report failed, so the next check sends it again.
    pub fn report_failed(&mut self, zone: &str) {
        if self.reported.as_deref() == Some(zone) {
            self.reported = None;
        }
    }
}

/// `POST /api/chat/channels/{channelId}/scheduled`'s body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduleRequest {
    pub client_id: String,
    pub text: String,
    pub attachment_ids: Vec<String>,
    pub spoiler_attachment_ids: Vec<String>,
    pub suppress_embeds: bool,
    /// A reply to this message in the same conversation.
    pub reply_to: Option<String>,
    /// A forward of this message (`text` is its note; no files, reply or
    /// `suppress_embeds`).
    pub forward: Option<ForwardSource>,
    pub send_at: Timestamp,
    pub time_zone: String,
}

/// The message a scheduled forward shares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwardSource {
    pub channel_id: String,
    pub message_id: String,
}

impl ScheduleRequest {
    pub fn body(&self) -> Value {
        let mut body = json!({
            "clientMessageId": self.client_id,
            "text": self.text,
            "sendAt": rfc3339(self.send_at),
            "timeZone": self.time_zone,
        });
        if !self.attachment_ids.is_empty() {
            body["attachmentIds"] = json!(self.attachment_ids);
        }
        if !self.spoiler_attachment_ids.is_empty() {
            body["spoilerAttachmentIds"] = json!(self.spoiler_attachment_ids);
        }
        if self.suppress_embeds {
            body["suppressEmbeds"] = json!(true);
        }
        if let Some(reply_to) = &self.reply_to {
            body["replyToId"] = json!(reply_to);
        }
        if let Some(forward) = &self.forward {
            body["forward"] = json!({
                "sourceChannelId": forward.channel_id,
                "sourceMessageId": forward.message_id,
            });
        }
        body
    }
}

/// What a list row's buttons do to one scheduled message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// `PATCH` to a new time (Reschedule), or to now (Send now).
    Move {
        send_at: Timestamp,
        time_zone: String,
    },
    /// `DELETE` (Delete, after confirming).
    Cancel,
    /// `PATCH` to new text (Edit's Save), keeping the time.
    Text(String),
}

impl Change {
    /// The `PATCH /api/scheduled-messages/{id}` body; None for `DELETE`.
    pub fn body(&self) -> Option<Value> {
        match self {
            Self::Move { send_at, time_zone } => Some(json!({
                "sendAt": rfc3339(*send_at),
                "timeZone": time_zone,
            })),
            Self::Text(text) => Some(json!({ "text": text })),
            Self::Cancel => None,
        }
    }

    /// Send now: the current time, which the API sends at once.
    pub fn send_now(time_zone: &str) -> Self {
        Self::Move {
            send_at: Timestamp::now(),
            time_zone: time_zone.to_owned(),
        }
    }
}

/// An instant as the API reads it (RFC 3339, UTC).
pub fn rfc3339(at: Timestamp) -> String {
    at.to_string()
}

/// The device's IANA zone (`America/New_York`; Windows zones are mapped),
/// when it has one the tz database knows.
pub fn device_zone() -> Option<String> {
    let zone = iana_time_zone::get_timezone().ok()?;
    zone_of(&zone).is_some().then_some(zone)
}

fn zone_of(name: &str) -> Option<TimeZone> {
    TimeZone::get(name).ok()
}

/// `zone`'s UTC offset at `at`, in seconds.
pub fn offset_seconds(zone: &str, at: Timestamp) -> Option<i32> {
    Some(zone_of(zone)?.to_offset(at).seconds())
}

/// Whether two zones are on the same UTC offset at `at` (an unknown zone
/// counts as the same, so nothing extra shows for it).
pub fn same_offset(a: &str, b: &str, at: Timestamp) -> bool {
    match (offset_seconds(a, at), offset_seconds(b, at)) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    }
}

/// The instant a wall-clock time on `date` in `zone` names. A time skipped
/// by a DST change moves forward by the gap (2:30 AM becomes 3:30 AM); a
/// repeated one takes its first occurrence.
pub fn wall_to_utc(zone: &str, date: Date, hour: i8, minute: i8) -> Option<Timestamp> {
    let tz = zone_of(zone)?;
    let at = date.at(hour, minute, 0, 0);
    Some(tz.to_zoned(at).ok()?.timestamp())
}

/// `at` as a wall clock in `zone`: its day, hour and minute.
pub fn wall(at: Timestamp, zone: &str) -> (Date, i8, i8) {
    let zoned = zone_of(zone).map_or_else(|| at.to_zoned(TimeZone::UTC), |tz| at.to_zoned(tz));
    (zoned.date(), zoned.hour(), zoned.minute())
}

/// Whether times show on a 12-hour clock: the reader's time format, else
/// under Automatic the device's. Windows reads the user's short time format
/// (`H` is 24-hour); other systems answer for themselves (GTK reads its own
/// setting), defaulting to 12-hour.
pub fn device_hour12() -> bool {
    if let Some(clock) = crate::dates::chosen_clock() {
        return clock == crate::dates::Clock::H12;
    }
    #[cfg(target_os = "windows")]
    {
        let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
        if let Ok(format) = key
            .open_subkey("Control Panel\\International")
            .and_then(|international| international.get_value::<String, _>("sShortTime"))
        {
            return !format.contains('H');
        }
    }
    true
}

/// `date`'s day in `zone` at `at`.
pub fn date_in(zone: &str, at: Timestamp) -> Date {
    zone_of(zone)
        .map_or_else(|| at.to_zoned(TimeZone::UTC), |tz| at.to_zoned(tz))
        .date()
}

fn clock(hour: i8, minute: i8, hour12: bool) -> String {
    if hour12 {
        let h = match hour % 12 {
            0 => 12,
            h => h,
        };
        format!("{h}:{minute:02} {}", if hour < 12 { "AM" } else { "PM" })
    } else {
        format!("{hour:02}:{minute:02}")
    }
}

/// `9:00 AM` (or `09:00` with the 24-hour setting) in `zone` at `at`.
pub fn format_time(at: Timestamp, zone: &str, hour12: bool) -> String {
    let zoned = zone_of(zone).map_or_else(|| at.to_zoned(TimeZone::UTC), |tz| at.to_zoned(tz));
    clock(zoned.hour(), zoned.minute(), hour12)
}

/// Local clock time in `target_zone` for `at`, prepending the short weekday
/// and date (`Thu, Dec 3, 3:00 AM`) when its calendar date differs from
/// `reference_zone`.
pub fn local_time_for_other(
    at: Timestamp,
    target_zone: &str,
    reference_zone: &str,
    hour12: bool,
) -> String {
    let time = format_time(at, target_zone, hour12);
    let target_day = date_in(target_zone, at);
    let ref_day = date_in(reference_zone, at);
    if target_day == ref_day {
        time
    } else {
        format!(
            "{}, {} {}, {time}",
            &weekday_name(target_day.weekday())[..3],
            MONTHS[target_day.month() as usize - 1],
            target_day.day()
        )
    }
}

fn weekday_name(day: Weekday) -> &'static str {
    WEEKDAYS[day.to_monday_zero_offset() as usize]
}

/// `Today at 6:00 PM`, `Tomorrow at 9:00 AM`, `Monday at 9:00 AM` (within
/// the week), `Dec 14 at 9:00 AM`, or `Mar 1, 2027 at 9:00 AM`, in `zone`.
pub fn when(at: Timestamp, zone: &str, now: Timestamp, hour12: bool) -> String {
    let day = date_in(zone, at);
    let today = date_in(zone, now);
    let time = format_time(at, zone, hour12);
    let days = (day - today).get_days();
    let date = match days {
        0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        2..=6 => weekday_name(day.weekday()).to_owned(),
        _ if day.year() == today.year() => {
            format!("{} {}", MONTHS[day.month() as usize - 1], day.day())
        }
        _ => format!(
            "{} {}, {}",
            MONTHS[day.month() as usize - 1],
            day.day(),
            day.year()
        ),
    };
    format!("{date} at {time}")
}

/// A date as the custom dialog shows it: `Tue, Dec 1` (`Tue, Dec 1, 2027`
/// in another year than `today`'s).
pub fn date_label(day: Date, today: Date) -> String {
    let weekday = &weekday_name(day.weekday())[..3];
    let month = MONTHS[day.month() as usize - 1];
    if day.year() == today.year() {
        format!("{weekday}, {month} {}", day.day())
    } else {
        format!("{weekday}, {month} {}, {}", day.day(), day.year())
    }
}

/// The zone's city, as people say it: `America/New_York` is `New York`.
pub fn city(zone: &str) -> String {
    zone.rsplit('/').next().unwrap_or(zone).replace('_', " ")
}

/// The zone's long name for the dialog's `Time zone: …`: its city and
/// current offset (`New York (UTC−05:00)`), or `UTC`.
pub fn zone_name(zone: &str, at: Timestamp) -> String {
    let Some(seconds) = offset_seconds(zone, at) else {
        return zone.to_owned();
    };
    if matches!(zone, "UTC" | "Etc/UTC" | "Etc/GMT" | "GMT") {
        return "UTC".into();
    }
    let sign = if seconds < 0 { '\u{2212}' } else { '+' };
    let seconds = seconds.unsigned_abs();
    format!(
        "{} (UTC{sign}{:02}:{:02})",
        city(zone),
        seconds / 3600,
        seconds / 60 % 60
    )
}

/// `Bob's time`.
pub fn possessive(name: &str) -> String {
    format!("{name}\u{2019}s time")
}

/// One of the menu's presets: its label in the zone it was picked in, and
/// the instant it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preset {
    pub label: String,
    pub at: Timestamp,
}

/// The Schedule message menu's presets in `zone` at `now`: Later today at
/// the first of 9:00 AM, 1:00 PM and 6:00 PM at least an hour away (if
/// any), Tomorrow at 9:00 AM, and Monday at 9:00 AM unless Monday is
/// tomorrow.
pub fn presets(now: Timestamp, zone: &str, hour12: bool) -> Vec<Preset> {
    let today = date_in(zone, now);
    let mut presets = Vec::new();
    let later = [9, 13, 18].into_iter().find_map(|hour| {
        let at = wall_to_utc(zone, today, hour, 0)?;
        (at.duration_since(now) >= SignedDuration::from_hours(1)).then_some((hour, at))
    });
    if let Some((hour, at)) = later {
        presets.push(Preset {
            label: format!("Later today at {}", clock(hour, 0, hour12)),
            at,
        });
    }
    let Ok(tomorrow) = today.tomorrow() else {
        return presets;
    };
    if let Some(at) = wall_to_utc(zone, tomorrow, 9, 0) {
        presets.push(Preset {
            label: format!("Tomorrow at {}", clock(9, 0, hour12)),
            at,
        });
    }
    // The next Monday after today; on a Monday it is next week's, a week
    // away, and says so.
    let ahead = 7 - today.weekday().to_monday_zero_offset();
    if ahead > 1
        && let Ok(monday) = today.checked_add(jiff::Span::new().days(ahead))
        && let Some(at) = wall_to_utc(zone, monday, 9, 0)
    {
        let next = if ahead == 7 { "Next Monday" } else { "Monday" };
        presets.push(Preset {
            label: format!("{next} at {}", clock(9, 0, hour12)),
            at,
        });
    }
    presets
}

/// One preset in the Schedule message menu, split into its primary label and
/// optional secondary local-time line for two-line menu rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetItem {
    pub title: String,
    pub detail: Option<String>,
    pub at: Timestamp,
}

/// Content of the custom-time dialog's recessed local-times preview card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalTimesCard {
    pub title: String,
    pub count_badge: Option<String>,
    pub rows: Vec<(String, String)>,
    pub extra_zones: usize,
}

impl LocalTimesCard {
    /// `"+2 more time zones"` (or `"+1 more time zone"`) when more distinct
    /// offsets exist than the up to five rows shown.
    pub fn overflow_label(&self) -> Option<String> {
        (self.extra_zones > 0).then(|| {
            format!(
                "+{} more {}",
                self.extra_zones,
                if self.extra_zones == 1 {
                    "time zone"
                } else {
                    "time zones"
                }
            )
        })
    }
}

/// The schedule menu's and dialog's state for one conversation: your zone,
/// a one-to-one DM recipient on another offset with the Your time /
/// Bob's time switch, or a channel's other time zones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picker {
    /// The device's zone (`FALLBACK_ZONE` without one).
    pub mine: String,
    /// The recipient's name and zone, when their offset differs from yours.
    pub other: Option<(String, String)>,
    /// The switch is on the recipient's time.
    pub theirs: bool,
    pub notice: Option<String>,
    /// Distinct UTC offsets among other readers differing from yours.
    pub other_zone_count: usize,
    /// In a channel or group DM: groups of readers on other clocks, busiest first.
    pub examples: Vec<ZoneExample>,
}

impl Picker {
    pub fn new(mine: Option<String>, zones: Option<&ConversationZones>, now: Timestamp) -> Self {
        let known = mine.clone();
        let mine = mine.unwrap_or_else(|| FALLBACK_ZONE.to_owned());
        let other = zones.and_then(|zones| zones.other(&mine, now));
        let other_zone_count = if other.is_some() {
            1
        } else {
            zones
                .map(|zones| zones.other_offsets(known.as_deref(), now))
                .unwrap_or(0)
        };
        Self {
            other,
            notice: zones.and_then(|zones| zones.notice(known.as_deref(), now)),
            other_zone_count,
            examples: zones
                .map(|zones| zones.examples(&mine, now, 5))
                .unwrap_or_default(),
            mine,
            theirs: false,
        }
    }

    /// The zone the presets and dialog use, and that is stored.
    pub fn zone(&self) -> &str {
        match (&self.other, self.theirs) {
            (Some((_, zone)), true) => zone,
            _ => &self.mine,
        }
    }

    /// `It's 3:12 PM for Bob`.
    pub fn their_now(&self, now: Timestamp, hour12: bool) -> Option<String> {
        let (name, zone) = self.other.as_ref()?;
        Some(format!(
            "It\u{2019}s {} for {name}",
            format_time(now, zone, hour12)
        ))
    }

    /// The switch's two sides: `Your time` and `Bob's time`.
    pub fn switch(&self) -> Option<(String, String)> {
        let (name, _) = self.other.as_ref()?;
        Some(("Your time".into(), possessive(name)))
    }

    /// Structured `(label, local_time)` rows for the custom-time dialog.
    pub fn local_times(&self, at: Timestamp, hour12: bool) -> Vec<(String, String)> {
        let reference = self.zone();
        if let Some((name, zone)) = self.other.as_ref() {
            return if self.theirs {
                vec![(
                    "Your time".into(),
                    local_time_for_other(at, &self.mine, reference, hour12),
                )]
            } else {
                vec![(
                    name.clone(),
                    local_time_for_other(at, zone, reference, hour12),
                )]
            };
        }
        self.examples
            .iter()
            .map(|example| {
                (
                    example.label(),
                    local_time_for_other(at, &example.time_zone, reference, hour12),
                )
            })
            .collect()
    }

    /// Recessed local-times preview card for the custom-time dialog, matching
    /// Web and macOS (`Their local time`, `Your local time`, or `Local time for
    /// others` with optional zone count and overflow note). Returns `None` when
    /// no named other-zone rows exist.
    pub fn local_times_card(&self, at: Timestamp, hour12: bool) -> Option<LocalTimesCard> {
        let rows = self.local_times(at, hour12);
        if rows.is_empty() {
            return None;
        }
        if self.other.is_some() {
            return Some(LocalTimesCard {
                title: if self.theirs {
                    "Your local time"
                } else {
                    "Their local time"
                }
                .into(),
                count_badge: None,
                rows,
                extra_zones: 0,
            });
        }
        let count_badge = (self.other_zone_count >= 2)
            .then(|| format!("{} other time zones", self.other_zone_count));
        let extra_zones = self.other_zone_count.saturating_sub(rows.len());
        Some(LocalTimesCard {
            title: "Local time for others".into(),
            count_badge,
            rows,
            extra_zones,
        })
    }

    /// The other side's time for `at`: `7:00 AM for Dr. Backwood` beside your
    /// time, or `9:00 AM your time` beside theirs; in a channel, up to three
    /// groups elsewhere.
    pub fn also(&self, at: Timestamp, hour12: bool) -> Option<String> {
        self.other_side(at, hour12, 3)
    }

    fn other_side(&self, at: Timestamp, hour12: bool, limit: usize) -> Option<String> {
        let reference = self.zone();
        let Some((name, zone)) = self.other.as_ref() else {
            let clocks: Vec<String> = self
                .examples
                .iter()
                .take(limit)
                .map(|example| {
                    format!(
                        "{} for {}",
                        local_time_for_other(at, &example.time_zone, reference, hour12),
                        example.label()
                    )
                })
                .collect();
            return (!clocks.is_empty()).then(|| clocks.join(" · "));
        };
        Some(if self.theirs {
            format!(
                "{} your time",
                local_time_for_other(at, &self.mine, reference, hour12)
            )
        } else {
            format!(
                "{} for {name}",
                local_time_for_other(at, zone, reference, hour12)
            )
        })
    }

    /// The menu's presets, each with the other side's time when there is
    /// a recipient on another offset (`Tomorrow at 9:00 AM · 3:00 PM for Bob`),
    /// or with two people elsewhere in a channel.
    pub fn presets(&self, now: Timestamp, hour12: bool) -> Vec<Preset> {
        self.preset_items(now, hour12)
            .into_iter()
            .map(|item| Preset {
                label: match item.detail {
                    Some(also) => format!("{} · {also}", item.title),
                    None => item.title,
                },
                at: item.at,
            })
            .collect()
    }

    /// The menu's presets split into primary title and optional secondary
    /// local-time line for two-line desktop menu rows.
    pub fn preset_items(&self, now: Timestamp, hour12: bool) -> Vec<PresetItem> {
        presets(now, self.zone(), hour12)
            .into_iter()
            .map(|preset| PresetItem {
                detail: self.other_side(preset.at, hour12, 2),
                title: preset.label,
                at: preset.at,
            })
            .collect()
    }

    /// The dialog's subtitle: `Time zone: New York (UTC−05:00)`.
    pub fn subtitle(&self, now: Timestamp) -> String {
        format!("Time zone: {}", zone_name(self.zone(), now))
    }

    /// The dialog's first and last days, in the picked zone.
    pub fn days(&self, now: Timestamp) -> (Date, Date) {
        let today = date_in(self.zone(), now);
        let last = today
            .checked_add(jiff::Span::new().days(MAX_DAYS))
            .unwrap_or(today);
        (today, last)
    }

    /// Where the dialog starts: the next whole hour at least an hour away.
    pub fn initial(&self, now: Timestamp) -> (Date, i8, i8) {
        let (date, hour, _) = wall(now + SignedDuration::from_hours(2), self.zone());
        (date, hour, 0)
    }

    /// Initial wall-clock `(date, hour, minute)` for the custom-time dialog:
    /// preserves a still-future `existing` scheduled instant (Reschedule),
    /// otherwise starts at the first preset (matching Web and macOS) or falls
    /// back to `initial`.
    pub fn initial_for(&self, existing: Option<Timestamp>, now: Timestamp) -> (Date, i8, i8) {
        if let Some(at) = existing.filter(|&at| at > now) {
            return wall(at, self.zone());
        }
        if let Some(first) = presets(now, self.zone(), true).first() {
            return wall(first.at, self.zone());
        }
        self.initial(now)
    }

    /// Toggles `Your time` / `<Name>'s time` in the custom-time dialog while
    /// preserving the chosen UTC instant and converting `(date, hour, minute)`
    /// into the newly selected zone.
    pub fn switch_zone_keeping_instant(
        &mut self,
        theirs: bool,
        date: Date,
        hour: i8,
        minute: i8,
        now: Timestamp,
    ) -> (Date, i8, i8) {
        let want_theirs = theirs && self.other.is_some();
        if self.theirs == want_theirs {
            return (date, hour, minute);
        }
        let moment = wall_to_utc(self.zone(), date, hour, minute);
        self.theirs = want_theirs;
        match moment {
            Some(at) => wall(at, self.zone()),
            None => self.initial_for(None, now),
        }
    }

    /// The dialog's choice as an instant, or why it is refused in place.
    pub fn custom(
        &self,
        date: Date,
        hour: i8,
        minute: i8,
        now: Timestamp,
    ) -> Result<Timestamp, &'static str> {
        let at = wall_to_utc(self.zone(), date, hour, minute).ok_or("Pick a valid time.")?;
        if at <= now {
            return Err("Pick a time in the future.");
        }
        if at.duration_since(now) > SignedDuration::from_hours(24 * MAX_DAYS) {
            return Err("Schedule up to a year ahead.");
        }
        Ok(at)
    }

    /// `Scheduled for <when>.`, in your time.
    pub fn confirmation(&self, at: Timestamp, now: Timestamp, hour12: bool) -> String {
        confirmation(at, &self.mine, now, hour12)
    }
}

/// `Scheduled for <when>.` for an instant, in `mine`, with `today` and
/// `tomorrow` lower-cased mid-sentence (weekdays and dates keep capitals).
pub fn confirmation(at: Timestamp, mine: &str, now: Timestamp, hour12: bool) -> String {
    format!("Scheduled for {}.", when_in_sentence(at, mine, now, hour12))
}

/// `when` mid-sentence: `today`/`tomorrow` lower-cased (weekdays and dates
/// keep capitals).
pub fn when_in_sentence(at: Timestamp, zone: &str, now: Timestamp, hour12: bool) -> String {
    let when = when(at, zone, now, hour12);
    match when.split_once(' ') {
        Some((day @ ("Today" | "Tomorrow"), rest)) => format!("{} {rest}", day.to_lowercase()),
        _ => when,
    }
}

/// How many characters of a scheduled message its row shows.
pub const PREVIEW: usize = 100;

/// The first [`PREVIEW`] characters of `text`, with trailing whitespace
/// trimmed and `…` appended when it was cut.
pub fn clip(text: &str) -> String {
    match text.char_indices().nth(PREVIEW) {
        Some((end, _)) => format!("{}\u{2026}", text[..end].trim_end()),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    const NY: &str = "America/New_York";

    fn ts(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn item(id: &str, channel: &str, at: &str, status: &str) -> ScheduledMessage {
        serde_json::from_value(json!({
            "id": id, "channelId": channel, "spaceId": null, "conversationName": "general",
            "text": "hello", "attachments": [], "suppressEmbeds": false,
            "sendAt": at, "timeZone": NY, "status": status,
        }))
        .unwrap()
    }

    #[test]
    fn wall_times_follow_daylight_saving() {
        // New York's DST starts Sun Mar 8 2026 at 2:00 (EST −5 → EDT −4)
        // and ends Sun Nov 1 2026 at 2:00 (back to 1:00).
        let at = |d, h, m| wall_to_utc(NY, d, h, m).unwrap();
        assert_eq!(at(date(2026, 3, 7), 9, 0), ts("2026-03-07T14:00:00Z"));
        assert_eq!(at(date(2026, 3, 8), 9, 0), ts("2026-03-08T13:00:00Z"));
        // 2:30 does not exist that morning: it moves forward to 3:30 EDT.
        assert_eq!(at(date(2026, 3, 8), 2, 30), ts("2026-03-08T07:30:00Z"));
        // 1:30 happens twice in November: the first, still EDT.
        assert_eq!(at(date(2026, 11, 1), 1, 30), ts("2026-11-01T05:30:00Z"));
        assert_eq!(
            wall_to_utc("Asia/Kolkata", date(2026, 12, 1), 9, 0),
            Some(ts("2026-12-01T03:30:00Z"))
        );
        assert_eq!(wall_to_utc("Mars/Olympus", date(2026, 12, 1), 9, 0), None);
    }

    #[test]
    fn presets_pick_later_today_and_skip_monday_when_it_is_tomorrow() {
        let labels = |now: &str| -> Vec<(String, Timestamp)> {
            presets(ts(now), NY, true)
                .into_iter()
                .map(|p| (p.label, p.at))
                .collect()
        };
        // Tue Dec 1 2026, 10:30 EST: 1:00 PM is 2½ hours away.
        assert_eq!(
            labels("2026-12-01T15:30:00Z"),
            [
                ("Later today at 1:00 PM".into(), ts("2026-12-01T18:00:00Z")),
                ("Tomorrow at 9:00 AM".into(), ts("2026-12-02T14:00:00Z")),
                ("Monday at 9:00 AM".into(), ts("2026-12-07T14:00:00Z")),
            ]
        );
        // 12:00 EST: 1:00 PM is exactly an hour away, so it still counts.
        assert_eq!(
            labels("2026-12-01T17:00:00Z")[0].1,
            ts("2026-12-01T18:00:00Z")
        );
        // 12:15 EST: 1:00 PM is 45 minutes away; 6:00 PM is next.
        assert_eq!(
            labels("2026-12-01T17:15:00Z")[0],
            ("Later today at 6:00 PM".into(), ts("2026-12-01T23:00:00Z"))
        );
        // 5:30 PM EST: nothing left today.
        assert_eq!(
            labels("2026-12-01T22:30:00Z")
                .into_iter()
                .map(|(label, _)| label)
                .collect::<Vec<_>>(),
            ["Tomorrow at 9:00 AM", "Monday at 9:00 AM"]
        );
        // Sun Dec 6, 10:00 EST: Monday is tomorrow, so it is skipped.
        assert_eq!(
            labels("2026-12-06T15:00:00Z"),
            [
                ("Later today at 1:00 PM".into(), ts("2026-12-06T18:00:00Z")),
                ("Tomorrow at 9:00 AM".into(), ts("2026-12-07T14:00:00Z")),
            ]
        );
        // Mon Nov 30, 8:00 EST: today's 9:00 AM is an hour away; Monday is
        // next week's, labelled so.
        assert_eq!(
            labels("2026-11-30T13:00:00Z"),
            [
                ("Later today at 9:00 AM".into(), ts("2026-11-30T14:00:00Z")),
                ("Tomorrow at 9:00 AM".into(), ts("2026-12-01T14:00:00Z")),
                ("Next Monday at 9:00 AM".into(), ts("2026-12-07T14:00:00Z")),
            ]
        );
        // Sat Mar 7 2026, 8:00 PM EST: tomorrow and Monday are on EDT.
        assert_eq!(
            labels("2026-03-08T01:00:00Z"),
            [
                ("Tomorrow at 9:00 AM".into(), ts("2026-03-08T13:00:00Z")),
                ("Monday at 9:00 AM".into(), ts("2026-03-09T13:00:00Z")),
            ]
        );
        // The 24-hour setting.
        assert_eq!(
            presets(ts("2026-12-01T15:30:00Z"), NY, false)[0].label,
            "Later today at 13:00"
        );
    }

    #[test]
    fn labels_use_the_zone_and_clock_setting() {
        let now = ts("2026-12-01T15:30:00Z");
        assert_eq!(format_time(ts("2026-12-01T18:00:00Z"), NY, true), "1:00 PM");
        assert_eq!(format_time(ts("2026-12-01T18:00:00Z"), NY, false), "13:00");
        assert_eq!(
            format_time(ts("2026-12-01T05:05:00Z"), NY, true),
            "12:05 AM"
        );
        assert_eq!(format_time(ts("2026-12-01T05:05:00Z"), NY, false), "00:05");
        assert_eq!(
            when(ts("2026-12-01T23:00:00Z"), NY, now, true),
            "Today at 6:00 PM"
        );
        assert_eq!(
            when(ts("2026-12-02T14:00:00Z"), NY, now, true),
            "Tomorrow at 9:00 AM"
        );
        assert_eq!(
            when(ts("2026-12-07T14:00:00Z"), NY, now, true),
            "Monday at 9:00 AM"
        );
        assert_eq!(
            when(ts("2026-12-08T14:00:00Z"), NY, now, true),
            "Dec 8 at 9:00 AM"
        );
        assert_eq!(
            when(ts("2027-03-01T14:00:00Z"), NY, now, true),
            "Mar 1, 2027 at 9:00 AM"
        );
        assert_eq!(zone_name(NY, now), "New York (UTC\u{2212}05:00)");
        assert_eq!(zone_name("Asia/Kolkata", now), "Kolkata (UTC+05:30)");
        assert_eq!(zone_name("UTC", now), "UTC");
        assert_eq!(city("America/Argentina/Buenos_Aires"), "Buenos Aires");
        assert_eq!(
            date_label(date(2026, 12, 1), date(2026, 11, 30)),
            "Tue, Dec 1"
        );
        assert_eq!(
            date_label(date(2027, 1, 4), date(2026, 11, 30)),
            "Mon, Jan 4, 2027"
        );
    }

    #[test]
    fn a_dm_recipient_on_another_offset_gets_the_switch() {
        let now = ts("2026-12-01T15:30:00Z");
        let zones = |zone: Option<&str>| ConversationZones {
            recipient: Some(Recipient {
                name: "Bob".into(),
                time_zone: zone.map(str::to_owned),
                paused: false,
            }),
            zones: zone
                .map(|zone| ZoneCount {
                    time_zone: zone.into(),
                    members: 1,
                    example: None,
                })
                .into_iter()
                .collect(),
            unknown: 0,
        };
        let berlin = zones(Some("Europe/Berlin"));
        let mut picker = Picker::new(Some(NY.into()), Some(&berlin), now);
        assert_eq!(picker.notice, None);
        // 10:30 in New York is 16:30 in Berlin (CET, +1).
        assert_eq!(
            picker.their_now(now, true).as_deref(),
            Some("It\u{2019}s 4:30 PM for Bob")
        );
        assert_eq!(
            picker.switch(),
            Some(("Your time".into(), "Bob\u{2019}s time".into()))
        );
        assert_eq!(
            picker.presets(now, true)[1].label,
            "Tomorrow at 9:00 AM · 3:00 PM for Bob"
        );
        picker.theirs = true;
        assert_eq!(picker.zone(), "Europe/Berlin");
        // Bob's 9:00 AM tomorrow is 08:00Z, 3:00 AM in New York; Berlin's
        // 6:00 PM today is still more than an hour away.
        let presets = picker.presets(now, true);
        assert_eq!(
            presets[0].label,
            "Later today at 6:00 PM · 12:00 PM your time"
        );
        assert_eq!(presets[1].at, ts("2026-12-02T08:00:00Z"));
        assert_eq!(presets[1].label, "Tomorrow at 9:00 AM · 3:00 AM your time");
        assert_eq!(picker.subtitle(now), "Time zone: Berlin (UTC+01:00)");
        // Same offset (Toronto), no zone, or an unknown one: no switch.
        for other in [Some("America/Toronto"), None, Some("Nowhere/Land")] {
            let picker = Picker::new(Some(NY.into()), Some(&zones(other)), now);
            assert_eq!((picker.other, picker.theirs), (None, false));
        }
    }

    #[test]
    fn channels_name_one_person_per_other_offset_busiest_first() {
        let now = ts("2026-12-02T12:00:00Z");
        let zone = |time_zone: &str, members, example: Option<&str>| ZoneCount {
            time_zone: time_zone.into(),
            members,
            example: example.map(str::to_owned),
        };
        let zones = ConversationZones {
            zones: vec![
                zone("Europe/Madrid", 3, Some("Bob Smith")),
                zone("Asia/Kolkata", 2, Some("Raj")),
                // Toronto shares New York's clock, so it is never an example.
                zone("America/Toronto", 5, Some("Tom")),
                zone("Europe/Paris", 2, Some("Eve")),
                zone("Asia/Tokyo", 1, Some("Carol")),
                zone("Pacific/Auckland", 4, None),
            ],
            ..ConversationZones::default()
        };
        let names = |mine: &str, limit| -> Vec<String> {
            zones
                .examples(mine, now, limit)
                .into_iter()
                .map(|e| e.name)
                .collect()
        };
        assert_eq!(names(NY, 2), ["Bob Smith", "Raj"]);
        assert_eq!(names(NY, 3), ["Bob Smith", "Raj", "Carol"]);
        assert_eq!(names("Europe/Madrid", 3), ["Tom", "Raj", "Carol"]);
        // Member counts per offset are summed across zones sharing an offset.
        let labels: Vec<String> = zones
            .examples(NY, now, 3)
            .into_iter()
            .map(|e| e.label())
            .collect();
        assert_eq!(labels, ["Bob Smith & 4 others", "Raj & 1 other", "Carol"]);
        // 7:00 AM in New York: presets name two groups, the dialog lists them all.
        let picker = Picker::new(Some(NY.into()), Some(&zones), now);
        assert_eq!(
            picker.presets(now, true)[0].label,
            "Later today at 9:00 AM · 3:00 PM for Bob Smith & 4 others · 7:30 PM for Raj & 1 other"
        );
        assert_eq!(
            picker.also(ts("2026-12-02T14:00:00Z"), true).as_deref(),
            Some(
                "3:00 PM for Bob Smith & 4 others · 7:30 PM for Raj & 1 other · 11:00 PM for Carol"
            )
        );
        assert_eq!(
            picker.local_times(ts("2026-12-02T14:00:00Z"), true),
            vec![
                ("Bob Smith & 4 others".into(), "3:00 PM".into()),
                ("Raj & 1 other".into(), "7:30 PM".into()),
                ("Carol".into(), "11:00 PM".into()),
            ]
        );
        // Cross-day local times include the short weekday and date, in both
        // directions and across a month boundary.
        assert_eq!(
            local_time_for_other(ts("2026-12-02T22:00:00Z"), "Asia/Tokyo", NY, true),
            "Thu, Dec 3, 7:00 AM"
        );
        assert_eq!(
            local_time_for_other(ts("2027-01-21T06:00:00Z"), "America/Los_Angeles", NY, true),
            "Wed, Jan 20, 10:00 PM"
        );
        assert_eq!(
            local_time_for_other(ts("2027-01-31T23:30:00Z"), "Asia/Tokyo", NY, true),
            "Mon, Feb 1, 8:30 AM"
        );
    }

    #[test]
    fn channels_count_only_other_distinct_offsets() {
        let now = ts("2026-12-01T15:30:00Z");
        let zones = ConversationZones {
            recipient: None,
            zones: ["America/New_York", "America/Toronto", "Europe/London"]
                .into_iter()
                .map(|zone| ZoneCount {
                    time_zone: zone.into(),
                    members: 2,
                    example: None,
                })
                .collect(),
            unknown: 3,
        };
        // New York and Toronto share −5 (yours); only London is another offset.
        assert_eq!(zones.offsets(Some(NY), now), 2);
        assert_eq!(zones.other_offsets(Some(NY), now), 1);
        assert_eq!(
            zones.notice(Some(NY), now).as_deref(),
            Some("Reaches 1 other time zone")
        );
        // Once that single other zone names someone (e.g. Dr. Backwood), the
        // banner is suppressed because the presets already show their local time.
        let named = ConversationZones {
            zones: vec![ZoneCount {
                time_zone: "Europe/London".into(),
                members: 1,
                example: Some("Dr. Backwood".into()),
            }],
            ..ConversationZones::default()
        };
        assert_eq!(named.examples(NY, now, 2)[0].name, "Dr. Backwood");
        assert_eq!(named.notice(Some(NY), now), None);
        // From Kolkata (+5:30), two other offsets exist (NY/Toronto and London).
        assert_eq!(zones.offsets(Some("Asia/Kolkata"), now), 3);
        assert_eq!(zones.other_offsets(Some("Asia/Kolkata"), now), 2);
        assert_eq!(
            zones.notice(Some("Asia/Kolkata"), now).as_deref(),
            Some("Reaches 2 other time zones")
        );
        // London is +1 in summer but 0 in winter, like Lisbon: in December they
        // count once (same as you, so 0 other zones).
        let same = ConversationZones {
            zones: vec![ZoneCount {
                time_zone: "Europe/Lisbon".into(),
                members: 1,
                example: None,
            }],
            ..ConversationZones::default()
        };
        assert_eq!(same.other_offsets(Some("Europe/London"), now), 0);
        assert_eq!(same.notice(Some("Europe/London"), now), None);
        // A DM never shows the notice.
        let dm = ConversationZones {
            recipient: Some(Recipient::default()),
            ..zones
        };
        assert_eq!(dm.notice(Some("Asia/Kolkata"), now), None);
    }

    #[test]
    fn custom_times_are_refused_in_the_past_or_too_far_ahead() {
        let now = ts("2026-12-01T15:30:00Z");
        let picker = Picker::new(Some(NY.into()), None, now);
        assert_eq!(
            picker.custom(date(2026, 12, 1), 10, 0, now),
            Err("Pick a time in the future.")
        );
        assert_eq!(
            picker.custom(date(2026, 12, 1), 11, 0, now),
            Ok(ts("2026-12-01T16:00:00Z"))
        );
        // 365 days after Dec 1, 2026 is Dec 1, 2027 (EST again by then).
        assert_eq!(picker.days(now), (date(2026, 12, 1), date(2027, 12, 1)));
        assert_eq!(
            picker.custom(date(2027, 12, 1), 10, 0, now),
            Ok(ts("2027-12-01T15:00:00Z"))
        );
        assert_eq!(
            picker.custom(date(2027, 12, 1), 12, 0, now),
            Err("Schedule up to a year ahead.")
        );
        // 10:30 + 2 hours, on the hour.
        assert_eq!(picker.initial(now), (date(2026, 12, 1), 12, 0));
        assert_eq!(
            picker.confirmation(ts("2026-12-02T14:00:00Z"), now, true),
            "Scheduled for tomorrow at 9:00 AM."
        );
        assert_eq!(
            picker.confirmation(ts("2026-12-01T23:00:00Z"), now, true),
            "Scheduled for today at 6:00 PM."
        );
        assert_eq!(
            picker.confirmation(ts("2026-12-07T14:00:00Z"), now, true),
            "Scheduled for Monday at 9:00 AM."
        );
        assert_eq!(
            picker.confirmation(ts("2026-12-08T14:00:00Z"), now, true),
            "Scheduled for Dec 8 at 9:00 AM."
        );
    }

    #[test]
    fn the_list_upserts_by_id_and_drops_sent_and_canceled() {
        let now = ts("2026-12-01T15:30:00Z");
        let mut list = Scheduled::default();
        list.loaded(vec![
            item("b", "c1", "2026-12-07T14:00:00Z", "pending"),
            item("a", "c1", "2026-12-02T14:00:00Z", "pending"),
            item("x", "c1", "2026-12-02T14:00:00Z", "sent"),
            item("d", "c2", "2026-12-03T14:00:00Z", "pending"),
        ]);
        let ids = |list: &Scheduled| -> Vec<String> {
            list.in_channel("c1").map(|item| item.id.clone()).collect()
        };
        assert_eq!(ids(&list), ["a", "b"]);
        assert_eq!(
            list.bar("c1", NY, now, true).as_deref(),
            Some("2 scheduled messages")
        );
        assert_eq!(
            list.bar("c2", NY, now, true).as_deref(),
            Some("1 scheduled message · Thursday at 9:00 AM")
        );
        assert_eq!(list.bar("c3", NY, now, true), None);
        // Moved earlier than "a".
        assert!(list.apply(item("b", "c1", "2026-12-01T18:00:00Z", "pending")));
        assert_eq!(ids(&list), ["b", "a"]);
        assert!(!list.apply(item("b", "c1", "2026-12-01T18:00:00Z", "pending")));
        let mut failed = item("a", "c1", "2026-12-02T14:00:00Z", "failed");
        failed.failure = Some("You left this channel.".into());
        assert!(list.apply(failed));
        assert_eq!(
            list.bar("c1", NY, now, true).as_deref(),
            Some("2 scheduled messages · Not sent")
        );
        assert_eq!(
            list.get("a").unwrap().when_line(NY, now, true),
            "Not sent: You left this channel."
        );
        assert!(list.apply(item("b", "c1", "2026-12-01T18:00:00Z", "sent")));
        assert!(list.apply(item("a", "c1", "2026-12-01T18:00:00Z", "canceled")));
        assert!(!list.apply(item("z", "c1", "2026-12-01T18:00:00Z", "canceled")));
        assert_eq!(ids(&list), Vec::<String>::new());
    }

    #[test]
    fn rows_show_the_picked_zone_when_it_differs() {
        let now = ts("2026-12-01T15:30:00Z");
        let mut berlin = item("a", "c1", "2026-12-02T14:00:00Z", "pending");
        berlin.time_zone = "Europe/Berlin".into();
        assert_eq!(
            berlin.when_line(NY, now, true),
            "Tomorrow at 9:00 AM · 3:00 PM Berlin time"
        );
        assert_eq!(
            item("a", "c1", "2026-12-02T14:00:00Z", "pending").when_line(NY, now, false),
            "Tomorrow at 09:00"
        );
        let mut files = item("a", "c1", "2026-12-02T14:00:00Z", "pending");
        files.text.clear();
        files.attachments = vec![json!({"id":"f1"}), json!({"id":"f2"})];
        assert_eq!(files.preview().as_deref(), Some("2 files"));
        assert_eq!(files.context(), None);
        // Files let a blank text be saved; a plain message needs text.
        assert!(files.can_save(" "));
        let plain = item("a", "c1", "2026-12-02T14:00:00Z", "pending");
        assert!(plain.can_save("hi") && !plain.can_save(" \n"));
        files.text = "look".into();
        assert_eq!(files.preview().as_deref(), Some("look · 2 files"));
    }

    #[test]
    fn replies_and_forwards_name_what_they_answer_or_share() {
        let parsed = |extra: Value| -> ScheduledMessage {
            let mut value = json!({
                "id": "a", "channelId": "c1", "text": "", "attachments": [],
                "sendAt": "2026-12-02T14:00:00Z", "timeZone": NY, "status": "pending",
            });
            for (key, field) in extra.as_object().unwrap() {
                value[key] = field.clone();
            }
            serde_json::from_value(value).unwrap()
        };
        let mut reply =
            parsed(json!({"text": "sure", "replyTo": {"id": "m1", "authorName": "Bob"}}));
        assert_eq!(
            reply.reply_to,
            Some(ScheduledReply {
                id: "m1".into(),
                author_name: Some("Bob".into())
            })
        );
        assert_eq!(reply.context().as_deref(), Some("Reply to Bob"));
        assert_eq!(reply.preview().as_deref(), Some("sure"));
        assert!(!reply.can_save(""));
        reply.text.clear();
        // The context line says what it is.
        assert_eq!(reply.preview(), None);
        reply.reply_to.as_mut().unwrap().author_name = None;
        assert_eq!(reply.context().as_deref(), Some("Reply"));
        let forward =
            parsed(json!({"forward": {"channelId": "c2", "messageId": "m2", "authorName": "Bob"}}));
        assert_eq!(
            forward.forward,
            Some(ScheduledForward {
                channel_id: "c2".into(),
                message_id: "m2".into(),
                author_name: Some("Bob".into())
            })
        );
        assert_eq!(
            forward.context().as_deref(),
            Some("Forward of Bob\u{2019}s message")
        );
        // A forward without a note shows no text, and its note may be
        // saved blank.
        assert_eq!(forward.preview(), None);
        assert!(forward.can_save(""));
        let deleted = parsed(
            json!({"text": "look", "forward": {"channelId": "c2", "messageId": "m2", "authorName": null}}),
        );
        assert_eq!(deleted.context().as_deref(), Some("Forward"));
        assert_eq!(deleted.preview().as_deref(), Some("look"));
        let plain = parsed(json!({"text": "hi"}));
        assert_eq!(plain.context(), None);
    }

    #[test]
    fn requests_and_zone_reports() {
        let request = ScheduleRequest {
            client_id: "id".into(),
            text: "hi".into(),
            attachment_ids: vec!["f1".into()],
            spoiler_attachment_ids: Vec::new(),
            suppress_embeds: true,
            reply_to: None,
            forward: None,
            send_at: ts("2026-12-02T14:00:00Z"),
            time_zone: NY.into(),
        };
        assert_eq!(
            request.body(),
            json!({"clientMessageId":"id","text":"hi","attachmentIds":["f1"],
                "suppressEmbeds":true,"sendAt":"2026-12-02T14:00:00Z","timeZone":NY})
        );
        let reply = ScheduleRequest {
            attachment_ids: Vec::new(),
            suppress_embeds: false,
            reply_to: Some("m1".into()),
            ..request.clone()
        };
        assert_eq!(
            reply.body(),
            json!({"clientMessageId":"id","text":"hi","replyToId":"m1",
                "sendAt":"2026-12-02T14:00:00Z","timeZone":NY})
        );
        let forward = ScheduleRequest {
            text: String::new(),
            reply_to: None,
            forward: Some(ForwardSource {
                channel_id: "c2".into(),
                message_id: "m2".into(),
            }),
            ..reply
        };
        assert_eq!(
            forward.body(),
            json!({"clientMessageId":"id","text":"",
                "forward":{"sourceChannelId":"c2","sourceMessageId":"m2"},
                "sendAt":"2026-12-02T14:00:00Z","timeZone":NY})
        );
        let mut list = Scheduled::default();
        assert_eq!(list.zone_to_report(None), None);
        assert_eq!(list.zone_to_report(Some(NY.into())).as_deref(), Some(NY));
        assert_eq!(list.zone_to_report(Some(NY.into())), None);
        list.report_failed(NY);
        assert_eq!(list.zone_to_report(Some(NY.into())).as_deref(), Some(NY));
        assert_eq!(
            list.zone_to_report(Some("Europe/Berlin".into())).as_deref(),
            Some("Europe/Berlin")
        );
    }

    #[test]
    fn rows_preview_the_first_hundred_characters() {
        let short = "a".repeat(PREVIEW);
        assert_eq!(clip(&short), short);
        assert_eq!(clip(""), "");
        let long = format!("{}b", "a".repeat(PREVIEW));
        assert_eq!(clip(&long), format!("{}\u{2026}", "a".repeat(PREVIEW)));
        // Whitespace before the cut goes, and characters are counted, not
        // bytes.
        let spaced = format!("{}   {}", "é".repeat(97), "z".repeat(10));
        assert_eq!(clip(&spaced), format!("{}\u{2026}", "é".repeat(97)));
        let mut row = item("a", "c1", "2026-12-02T14:00:00Z", "pending");
        row.text = format!("  {long}  ");
        assert_eq!(
            row.preview(),
            Some(format!("{}\u{2026}", "a".repeat(PREVIEW)))
        );
    }

    #[test]
    fn changes_patch_the_time_or_the_text() {
        assert_eq!(
            Change::Text("new words".into()).body(),
            Some(json!({"text": "new words"}))
        );
        assert_eq!(
            Change::Text(String::new()).body(),
            Some(json!({"text": ""}))
        );
        assert_eq!(
            Change::Move {
                send_at: ts("2026-12-02T14:00:00Z"),
                time_zone: NY.into(),
            }
            .body(),
            Some(json!({"sendAt": "2026-12-02T14:00:00Z", "timeZone": NY}))
        );
        assert_eq!(Change::Cancel.body(), None);
    }

    #[test]
    fn a_paused_dm_recipient_makes_send_now_ask() {
        let parse = |value: Value| -> ConversationZones { serde_json::from_value(value).unwrap() };
        let paused = parse(json!({
            "recipient": {"name": "Bob Smith", "timeZone": null, "paused": true},
            "zones": [], "unknown": 0,
        }));
        assert!(paused.recipient.as_ref().unwrap().paused);
        assert_eq!(paused.paused().as_deref(), Some("Bob Smith"));
        // Missing or false: not paused; a channel has no recipient.
        let missing = parse(json!({
            "recipient": {"name": "Bob", "timeZone": NY}, "zones": [], "unknown": 0,
        }));
        assert!(!missing.recipient.as_ref().unwrap().paused);
        assert_eq!(missing.paused(), None);
        assert_eq!(
            parse(json!({"recipient": null, "zones": [], "unknown": 2})).paused(),
            None
        );
        let now = ts("2026-12-01T15:30:00Z");
        assert_eq!(
            item("a", "c1", "2026-12-02T14:00:00Z", "pending")
                .send_now_notice("Bob", NY, now, true),
            "Bob has Do Not Disturb on, so they won\u{2019}t be notified until it ends. \
             It was going to send tomorrow at 9:00 AM."
        );
        assert_eq!(
            item("a", "c1", "2026-12-08T14:00:00Z", "pending")
                .send_now_notice("Bob", NY, now, false),
            "Bob has Do Not Disturb on, so they won\u{2019}t be notified until it ends. \
             It was going to send Dec 8 at 09:00."
        );
        // Delete says when a pending one was going to send; a failed one
        // was not going to.
        assert_eq!(
            item("a", "c1", "2026-12-02T14:00:00Z", "pending").delete_notice(NY, now, true),
            "It was going to send tomorrow at 9:00 AM. This can\u{2019}t be undone."
        );
        assert_eq!(
            item("a", "c1", "2026-12-02T14:00:00Z", "failed").delete_notice(NY, now, true),
            "This can\u{2019}t be undone."
        );
    }

    #[test]
    fn calendar_grid_bounds_year_rollover_and_day_stepping() {
        // Dec 2026 starts on Tuesday: two leading Nov days (29, 30), 31 Dec days,
        // and nine trailing Jan 2027 days.
        let today = date(2026, 12, 12);
        let max_day = date(2027, 4, 11);
        let cells = calendar_cells(2026, 12, today, today, max_day);
        assert_eq!(cells[0].date, date(2026, 11, 29));
        assert!(cells[0].outside);
        assert!(!cells[0].selectable);
        assert_eq!(cells[2].date, date(2026, 12, 1));
        assert!(!cells[2].outside);
        assert!(!cells[2].selectable);
        // Dec 12 is at index 2 + 11 = 13.
        assert_eq!(cells[13].date, today);
        assert!(cells[13].is_today);
        assert!(cells[13].selectable);
        assert!(!cells[13].outside);
        // Jan 1, 2027 is outside December but selectable (within a year).
        assert_eq!(cells[33].date, date(2027, 1, 1));
        assert!(cells[33].outside);
        assert!(cells[33].selectable);
        assert_eq!(cells[41].date, date(2027, 1, 9));

        assert_eq!(month_year_label(2026, 12), "December 2026");
        assert_eq!(shift_month(2026, 12, 1), (2027, 1));
        assert_eq!(shift_month(2027, 1, -1), (2026, 12));
        assert!(!can_step_month(2026, 12, -1, today, max_day));
        assert!(can_step_month(2026, 12, 1, today, max_day));
        assert!(can_step_month(2027, 4, -1, today, max_day));
        assert!(!can_step_month(2027, 4, 1, today, max_day));

        // Clamped arrow stepping stays within [today, max_day].
        assert_eq!(shift_day_clamped(today, -1, today, max_day), None);
        assert_eq!(
            shift_day_clamped(today, 1, today, max_day),
            Some(date(2026, 12, 13))
        );
        assert_eq!(
            shift_day_clamped(today, 7, today, max_day),
            Some(date(2026, 12, 19))
        );
        assert_eq!(shift_day_clamped(max_day, 1, today, max_day), None);
    }

    #[test]
    fn time_inputs_format_parse_clamp_and_step() {
        assert_eq!(format_hour_input(0, true), "12");
        assert_eq!(format_hour_input(0, false), "00");
        assert_eq!(format_hour_input(9, true), "9");
        assert_eq!(format_hour_input(9, false), "09");
        assert_eq!(format_hour_input(12, true), "12");
        assert_eq!(format_hour_input(13, true), "1");
        assert_eq!(format_hour_input(23, false), "23");
        assert_eq!(format_minute_input(5), "05");

        // Live parsing accepts valid numbers and rejects incomplete out-of-range ones.
        assert_eq!(parse_hour_live("0", true, false), None);
        assert_eq!(parse_hour_live("12", true, false), Some(0));
        assert_eq!(parse_hour_live("12", true, true), Some(12));
        assert_eq!(parse_hour_live("9", true, true), Some(21));
        assert_eq!(parse_hour_live("13", true, false), None);
        assert_eq!(parse_hour_live("0", false, false), Some(0));
        assert_eq!(parse_hour_live("23", false, false), Some(23));
        assert_eq!(parse_hour_live("24", false, false), None);

        // Commit clamps out-of-range inputs and keeps fallback on empty input.
        assert_eq!(commit_hour_input("0", true, false, 9), 1);
        assert_eq!(commit_hour_input("19", true, true, 9), 12);
        assert_eq!(commit_hour_input("", true, false, 9), 9);
        assert_eq!(commit_hour_input("29", false, false, 9), 23);
        assert_eq!(parse_minute_live("59"), Some(59));
        assert_eq!(parse_minute_live("60"), None);
        assert_eq!(commit_minute_input("85", 15), 59);
        assert_eq!(commit_minute_input("", 15), 15);

        // Stepping wraps cleanly across midnight and flips AM/PM.
        assert_eq!(step_hour(0, -1), 23);
        assert_eq!(step_hour(23, 1), 0);
        assert_eq!(step_minute(0, -1), 59);
        assert_eq!(step_minute(59, 1), 0);
        assert_eq!(set_hour_pm(9, true), 21);
        assert_eq!(set_hour_pm(12, false), 0);
        assert_eq!(set_hour_pm(0, true), 12);
    }

    #[test]
    fn zone_switch_preserves_instant_and_local_times_card_matches_spec() {
        let now = ts("2026-12-01T15:30:00Z");
        let dm = ConversationZones {
            recipient: Some(Recipient {
                name: "Dr. Backwood".into(),
                time_zone: Some("Europe/Berlin".into()),
                paused: false,
            }),
            zones: vec![ZoneCount {
                time_zone: "Europe/Berlin".into(),
                members: 1,
                example: None,
            }],
            unknown: 0,
        };
        let mut picker = Picker::new(Some(NY.into()), Some(&dm), now);
        // 20:00 in New York on Dec 1 = 01:00 UTC on Dec 2 = 02:00 in Berlin on Dec 2.
        let switched = picker.switch_zone_keeping_instant(true, date(2026, 12, 1), 20, 0, now);
        assert!(picker.theirs);
        assert_eq!(switched, (date(2026, 12, 2), 2, 0));
        let at = wall_to_utc(picker.zone(), switched.0, switched.1, switched.2).unwrap();
        assert_eq!(at, ts("2026-12-02T01:00:00Z"));
        let card = picker.local_times_card(at, true).unwrap();
        assert_eq!(card.title, "Your local time");
        assert_eq!(card.count_badge, None);
        assert_eq!(
            card.rows,
            vec![("Your time".into(), "Tue, Dec 1, 8:00 PM".into())]
        );
        assert_eq!(card.overflow_label(), None);

        // Switching back returns to Dec 1 at 20:00.
        let back =
            picker.switch_zone_keeping_instant(false, switched.0, switched.1, switched.2, now);
        assert!(!picker.theirs);
        assert_eq!(back, (date(2026, 12, 1), 20, 0));
        let card = picker.local_times_card(at, true).unwrap();
        assert_eq!(card.title, "Their local time");
        assert_eq!(
            card.rows,
            vec![("Dr. Backwood".into(), "Wed, Dec 2, 2:00 AM".into())]
        );

        // Channel with 6 distinct other offsets shows 5 rows + "+1 more time zone".
        let make = |tz: &str, members, who: &str| ZoneCount {
            time_zone: tz.into(),
            members,
            example: Some(who.into()),
        };
        let channel = ConversationZones {
            recipient: None,
            zones: vec![
                make("Europe/London", 5, "Dr. Backwood"),
                make("Europe/Berlin", 4, "Elena Rossi"),
                make("Asia/Kolkata", 3, "Raj Patel"),
                make("Asia/Tokyo", 2, "Kenji Sato"),
                make("Australia/Sydney", 2, "Sam Lee"),
                make("America/Los_Angeles", 1, "Maya Lin"),
            ],
            unknown: 0,
        };
        let ch_picker = Picker::new(Some(NY.into()), Some(&channel), now);
        let ch_card = ch_picker
            .local_times_card(ts("2026-12-02T14:00:00Z"), true)
            .unwrap();
        assert_eq!(ch_card.title, "Local time for others");
        assert_eq!(ch_card.count_badge.as_deref(), Some("6 other time zones"));
        assert_eq!(ch_card.rows.len(), 5);
        assert_eq!(ch_card.extra_zones, 1);
        assert_eq!(
            ch_card.overflow_label().as_deref(),
            Some("+1 more time zone")
        );

        // Split presets separate title and detail cleanly.
        let split = ch_picker.preset_items(now, true);
        assert_eq!(split[0].title, "Later today at 1:00 PM");
        assert!(split[0].detail.as_deref().unwrap().contains("Dr. Backwood"));
    }
}
