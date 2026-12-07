//! `@feedback` in place: the Caper team's inbox (`GET /api/feedback`) and
//! visits, which open a conversation where someone asked for feedback without
//! joining it. The team reads it for context and replies there as themselves.

use crate::model::History;
use chrono::{DateTime, Datelike, Local, TimeZone, Utc};
use serde::Deserialize;

/// Who wrote a report.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Reporter {
    pub id: String,
    pub username: String,
    pub display_name: String,
    #[serde(default)]
    pub avatar_id: Option<i32>,
    /// Their custom picture (`avatarAsset`/`avatarUrl`); old servers omit it.
    #[serde(default)]
    pub avatar_asset: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

impl Reporter {
    pub fn picture(&self) -> Option<crate::pictures::Source<'_>> {
        crate::pictures::Source::new(&self.avatar_asset, &self.avatar_url)
    }

    /// The reporter's saved name and picture, when the update is theirs.
    pub fn apply_person(&mut self, update: &crate::model::PersonUpdate) {
        if self.id != update.id {
            return;
        }
        if let Some(username) = &update.username {
            self.username.clone_from(username);
        }
        if let Some(name) = &update.display_name {
            self.display_name.clone_from(name);
        }
        if update.avatar_id.is_some() {
            self.avatar_id = update.avatar_id;
        }
        self.avatar_asset.clone_from(&update.avatar_asset);
        self.avatar_url.clone_from(&update.avatar_url);
    }
}

/// Where a report was written. A DM is named after both people in it ("Alice
/// & Bob"), or one for personal notes.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct ReportChannel {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub direct: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct ReportSpace {
    pub id: String,
    pub name: String,
}

/// One `@feedback` message, newest first in the inbox.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub id: String,
    /// The message that said `@feedback`.
    pub message_id: String,
    /// Where replies go: the message itself when it was top-level.
    pub thread_root_id: String,
    pub created_at: String,
    /// At most 280 characters; may be empty for a files-only message.
    #[serde(default)]
    pub text: String,
    /// The message's file count.
    #[serde(default)]
    pub attachments: u32,
    pub reporter: Reporter,
    pub channel: ReportChannel,
    /// `null` for DMs.
    #[serde(default)]
    pub space: Option<ReportSpace>,
    #[serde(default)]
    pub reply_count: u64,
    /// The newest message in its thread is from the team; a later reply
    /// from anyone else makes it Waiting again.
    #[serde(default)]
    pub answered: bool,
    /// Its thread is archived for the whole team.
    #[serde(default)]
    pub archived: bool,
}

/// `GET /api/feedback[?before=<cursor>]`: 50 reports and the next cursor.
#[derive(Clone, Debug, Deserialize)]
pub struct Page {
    pub reports: Vec<Report>,
    #[serde(default)]
    pub cursor: Option<String>,
}

impl Page {
    /// Every report opens a conversation by id; a cursor is a number.
    pub fn valid(&self) -> bool {
        self.reports.iter().all(|report| {
            !report.id.is_empty()
                && !report.message_id.is_empty()
                && !report.thread_root_id.is_empty()
                && !report.channel.id.is_empty()
        }) && self.cursor.as_deref().is_none_or(|cursor| {
            !cursor.is_empty() && cursor.bytes().all(|byte| byte.is_ascii_digit())
        })
    }
}

impl Report {
    /// "#general · Studio", or "DM · Alice & Bob".
    pub fn place(&self) -> String {
        match &self.space {
            Some(space) if !self.channel.direct => {
                format!("#{} · {}", self.channel.name, space.name)
            }
            _ => format!("DM · {}", self.channel.name),
        }
    }

    /// The text, or "Sent N files" for a files-only message.
    pub fn preview(&self) -> String {
        let text = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            return text;
        }
        match self.attachments {
            0 => String::new(),
            1 => "Sent 1 file".into(),
            count => format!("Sent {count} files"),
        }
    }

    /// "Answered", or "Waiting" (drawn in terracotta).
    pub fn status(&self) -> &'static str {
        if self.answered { "Answered" } else { "Waiting" }
    }

    /// Archive or restore: "Archive feedback from Alice".
    pub fn action_label(&self, archived_view: bool) -> String {
        if archived_view {
            format!(
                "Restore feedback from {} to the inbox",
                self.reporter.display_name
            )
        } else {
            format!("Archive feedback from {}", self.reporter.display_name)
        }
    }

    /// Opens at the report, revealing its thread only when the report is a reply.
    pub fn target(&self) -> VisitTarget {
        VisitTarget {
            channel: self.channel.id.clone(),
            message: self.message_id.clone(),
            thread: Some(self.thread_root_id.clone()),
            reporter: Some(self.reporter.clone()),
        }
    }
}

/// The Feedback row's count for screen readers, as web words it: "1
/// feedback conversation waiting for a reply", "3 … conversations …".
pub fn waiting_label(waiting: u64) -> String {
    let noun = if waiting == 1 {
        "conversation"
    } else {
        "conversations"
    };
    format!("{waiting} feedback {noun} waiting for a reply")
}

/// A compact age: "now", "5m", "3h", "2d", then the date ("Oct 3", with the
/// year once it differs).
pub fn relative_time(created_at: &str, now: DateTime<Utc>) -> String {
    relative_time_in(created_at, now, &Local, crate::dates::current())
}

/// `relative_time` with dates in `timezone` and `order` ("3 Oct" day first).
pub fn relative_time_in<Tz: TimeZone>(
    created_at: &str,
    now: DateTime<Utc>,
    timezone: &Tz,
    order: crate::dates::DateOrder,
) -> String {
    let Ok(date) = DateTime::parse_from_rfc3339(created_at) else {
        return String::new();
    };
    let date = date.with_timezone(&Utc);
    let seconds = (now - date).num_seconds().max(0);
    match seconds {
        0..60 => "now".into(),
        60..3_600 => format!("{}m", seconds / 60),
        3_600..86_400 => format!("{}h", seconds / 3_600),
        86_400..604_800 => format!("{}d", seconds / 86_400),
        _ => {
            let local = date.with_timezone(timezone).date_naive();
            if local.year() == now.with_timezone(timezone).year() {
                crate::dates::short(local, order)
            } else {
                crate::dates::medium(local, order)
            }
        }
    }
}

/// The inbox's reports, paging and load state.
#[derive(Default)]
pub struct Inbox {
    pub reports: Vec<Report>,
    /// The next page's `before`, while there is one.
    pub cursor: Option<String>,
    /// A first page has arrived since sign-in.
    pub loaded: bool,
    /// A refresh (first page) is in flight.
    pub loading: bool,
    /// An older page is in flight.
    pub loading_more: bool,
    pub error: Option<String>,
    /// The archived threads instead of the inbox.
    pub archived: bool,
    /// The other list (Show archived / Back to feedback) is loading: this
    /// one stays on show, title and all, until it arrives.
    pub switching: bool,
    /// A failed archive or restore, kept across the reload that follows.
    pub action_error: Option<String>,
    request: u64,
}

impl Inbox {
    /// Starts a refresh (`more` false), which replaces the list and overtakes
    /// an older page in flight, or the next page. Returns the request and
    /// its `before`, or `None` when there is nothing to start.
    pub fn start(&mut self, more: bool) -> Option<(u64, Option<String>)> {
        let before = if more {
            if self.loading || self.loading_more || self.switching {
                return None;
            }
            Some(self.cursor.clone()?)
        } else {
            None
        };
        self.request += 1;
        self.loading = !more;
        self.loading_more = more;
        self.error = None;
        Some((self.request, before))
    }

    /// The list being shown or loaded: archived threads or the inbox.
    pub fn wanted(&self) -> bool {
        self.archived != self.switching
    }

    /// Switches between the inbox and archived threads; the caller loads
    /// (`wanted`). The current list stays until the other one arrives, so
    /// the page never flashes "Loading…" between them.
    pub fn show_archived(&mut self, archived: bool) {
        self.switching = archived != self.archived;
        self.action_error = None;
    }

    /// Takes a thread out of the list at once, ahead of the server's answer.
    /// Returns whether anything was listed for it.
    pub fn remove_thread(&mut self, channel: &str, thread_root: &str) -> bool {
        // A page already in flight may still contain the thread being removed.
        self.request += 1;
        self.loading = false;
        self.loading_more = false;
        let before = self.reports.len();
        self.reports
            .retain(|report| report.channel.id != channel || report.thread_root_id != thread_root);
        self.action_error = None;
        self.reports.len() != before
    }

    /// Takes a page for the latest request; older answers are dropped. A
    /// failure keeps the reports already shown.
    pub fn finish(&mut self, request: u64, result: Result<Page, String>) {
        if request != self.request {
            return;
        }
        let more = self.loading_more;
        self.loading = false;
        self.loading_more = false;
        // The other list replaces this one whole, at once; a failure keeps
        // what is on show and gives up switching.
        let switched = std::mem::take(&mut self.switching);
        match result {
            Ok(page) if page.valid() => {
                if switched {
                    self.archived = !self.archived;
                    self.reports.clear();
                }
                if more {
                    for report in page.reports {
                        if !self.reports.iter().any(|known| known.id == report.id) {
                            self.reports.push(report);
                        }
                    }
                } else {
                    self.reports = page.reports;
                }
                self.cursor = page.cursor;
                self.loaded = true;
            }
            Ok(_) => self.error = Some("Couldn\u{2019}t load feedback. Try again.".into()),
            Err(error) => self.error = Some(error),
        }
    }
}

/// What to open: a conversation by channel id, at `message`, and the thread
/// replies should go to (if any).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisitTarget {
    pub channel: String,
    pub message: String,
    pub thread: Option<String>,
    /// From the inbox: someone to suggest for `@` without a member list.
    pub reporter: Option<Reporter>,
}

/// After the conversation's history around `anchor` lands: the thread to
/// open, at `anchor` when the report was a reply in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadFocus {
    pub root: String,
    pub anchor: Option<String>,
}

impl VisitTarget {
    /// A top-level report stays in the conversation. A reported reply needs
    /// its root's context and the existing thread around the reply.
    pub fn plan(&self) -> (String, Option<ThreadFocus>) {
        match &self.thread {
            Some(root) if *root != self.message => (
                root.clone(),
                Some(ThreadFocus {
                    root: root.clone(),
                    anchor: Some(self.message.clone()),
                }),
            ),
            _ => (self.message.clone(), None),
        }
    }
}

/// Where Back returns from a visit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    Inbox,
    /// The conversation open before a notification opened the visit.
    Conversation {
        space: Option<String>,
        channel: String,
    },
    Nowhere,
}

/// A visit that is opening: consumed by the navigation for its channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisitRequest {
    pub target: VisitTarget,
    pub origin: Origin,
}

/// The open conversation, read as the Caper team (`visitor: true`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visit {
    pub channel: String,
    /// "plans", or "Alice & Bob" for a DM.
    pub name: String,
    pub direct: bool,
    /// The visited channel's space (empty for a DM), for its voice call.
    pub space_id: String,
    pub space_name: String,
    /// "#plans · Studio", or "Alice & Bob".
    pub title: String,
    pub reporter: Option<Reporter>,
    pub origin: Origin,
}

impl Visit {
    pub fn new(request: VisitRequest, history: &History) -> Self {
        let direct = history.space.id.is_empty();
        let name = history.channel.name.clone();
        Self {
            channel: history.channel.id.clone(),
            title: if direct {
                name.clone()
            } else {
                format!("#{name} · {}", history.space.name)
            },
            name,
            direct,
            space_id: history.space.id.clone(),
            space_name: history.space.name.clone(),
            reporter: request.target.reporter,
            origin: request.origin,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::HistoryPlace;

    #[test]
    fn waiting_label_is_singular_for_one() {
        assert_eq!(
            waiting_label(1),
            "1 feedback conversation waiting for a reply"
        );
        assert_eq!(
            waiting_label(12),
            "12 feedback conversations waiting for a reply"
        );
    }

    fn page() -> Page {
        serde_json::from_value(serde_json::json!({
            "reports": [{
                "id": "msg000000002", "messageId": "msg000000002",
                "threadRootId": "msg000000001",
                "createdAt": "2026-10-11T19:00:00.123456+00:00",
                "text": "@feedback uploads\n  fail", "attachments": 2,
                "reporter": {"id": "user00000001", "username": "alice",
                             "displayName": "Alice", "avatarId": 12},
                "channel": {"id": "chan00000001", "name": "general", "direct": false},
                "space": {"id": "space0000001", "name": "Studio"},
                "replyCount": 3, "answered": true
            }, {
                "id": "msg000000003", "messageId": "msg000000003",
                "threadRootId": "msg000000003", "createdAt": "2026-10-11T18:00:00Z",
                "text": "", "attachments": 1,
                "reporter": {"id": "user00000002", "username": "bob", "displayName": "Bob"},
                "channel": {"id": "dm0000000001", "name": "Alice & Bob", "direct": true},
                "space": null, "replyCount": 0, "answered": false, "archived": true
            }],
            "cursor": "123"
        }))
        .unwrap()
    }

    #[test]
    fn reports_decode_and_describe_where_and_what() {
        let page = page();
        assert!(page.valid());
        assert_eq!(page.cursor.as_deref(), Some("123"));
        let [channel, direct] = &page.reports[..] else {
            panic!("two reports");
        };
        assert_eq!(channel.place(), "#general · Studio");
        assert_eq!(channel.preview(), "@feedback uploads fail");
        assert_eq!(channel.status(), "Answered");
        assert_eq!(channel.reporter.avatar_id, Some(12));
        assert_eq!((channel.reply_count, channel.attachments), (3, 2));
        assert_eq!(direct.place(), "DM · Alice & Bob");
        assert_eq!(direct.preview(), "Sent 1 file");
        assert_eq!(direct.status(), "Waiting");
        assert!(!channel.archived, "absent means not archived");
        assert!(direct.archived);
        assert_eq!(channel.action_label(false), "Archive feedback from Alice");
        assert_eq!(
            channel.action_label(true),
            "Restore feedback from Alice to the inbox"
        );
        assert_eq!(direct.space, None);
        assert_eq!(direct.reporter.avatar_id, None);
        let mut files = direct.clone();
        files.attachments = 3;
        assert_eq!(files.preview(), "Sent 3 files");
        assert_eq!(
            channel.target(),
            VisitTarget {
                channel: "chan00000001".into(),
                message: "msg000000002".into(),
                thread: Some("msg000000001".into()),
                reporter: Some(channel.reporter.clone()),
            }
        );
        let empty: Page =
            serde_json::from_value(serde_json::json!({"reports": [], "cursor": null})).unwrap();
        assert!(empty.valid() && empty.cursor.is_none());
        let mut bad = page.clone();
        bad.cursor = Some("12a".into());
        assert!(!bad.valid());
        let mut bad = page;
        bad.reports[0].channel.id.clear();
        assert!(!bad.valid());
    }

    #[test]
    fn plans_open_threads_only_for_reported_replies() {
        let target = |message: &str, thread: Option<&str>| VisitTarget {
            channel: "c".into(),
            message: message.into(),
            thread: thread.map(Into::into),
            reporter: None,
        };
        assert_eq!(
            target("m1", Some("m1")).plan(),
            ("m1".into(), None),
            "a top-level report stays in its conversation"
        );
        assert_eq!(
            target("m2", Some("m1")).plan(),
            (
                "m1".into(),
                Some(ThreadFocus {
                    root: "m1".into(),
                    anchor: Some("m2".into())
                })
            ),
            "a reply opens around its root, then the thread around the reply"
        );
        assert_eq!(target("m3", None).plan(), ("m3".into(), None));
    }

    #[test]
    fn inbox_pages_refreshes_and_drops_stale_answers() {
        let mut inbox = Inbox::default();
        assert_eq!(inbox.start(true), None, "no cursor yet");
        let (first, before) = inbox.start(false).unwrap();
        assert_eq!(before, None);
        assert!(inbox.loading);
        inbox.finish(first, Ok(page()));
        assert!(inbox.loaded && !inbox.loading);
        assert_eq!(inbox.reports.len(), 2);
        let (more, before) = inbox.start(true).unwrap();
        assert_eq!(before.as_deref(), Some("123"));
        assert_eq!(inbox.start(true), None, "one page at a time");
        // A refresh overtakes the older page in flight.
        let (refresh, _) = inbox.start(false).unwrap();
        inbox.finish(more, Ok(page()));
        assert!(inbox.loading, "the stale page is dropped");
        // Archiving takes the whole thread out at once.
        let mut archived = Inbox::default();
        let (request, _) = archived.start(false).unwrap();
        let mut two = page();
        two.reports.push(two.reports[0].clone());
        two.reports[2].id = "msg000000004".into();
        archived.finish(request, Ok(two));
        let (stale, _) = archived.start(false).unwrap();
        assert!(archived.remove_thread("chan00000001", "msg000000001"));
        archived.finish(stale, Ok(page()));
        assert_eq!(archived.reports.len(), 1, "both reports in that thread");
        assert!(!archived.loading && !archived.loading_more);
        assert_eq!(archived.cursor.as_deref(), Some("123"));
        assert!(!archived.remove_thread("chan00000001", "msg000000001"));
        archived.action_error = Some("offline".into());
        archived.show_archived(true);
        // The inbox stays on show until the archive arrives, then swaps whole.
        assert!(!archived.archived && archived.wanted() && archived.reports.len() == 1);
        assert_eq!(archived.action_error, None);
        let (switch, _) = archived.start(false).unwrap();
        assert_eq!(archived.start(true), None, "no older inbox page mid-switch");
        let mut empty = page();
        empty.reports.clear();
        empty.cursor = None;
        archived.finish(switch, Ok(empty));
        assert!(
            archived.archived
                && !archived.switching
                && archived.reports.is_empty()
                && archived.loaded
        );
        // A failed switch keeps the list it had.
        archived.show_archived(false);
        let (failed, _) = archived.start(false).unwrap();
        archived.finish(failed, Err("offline".into()));
        assert!(archived.archived && !archived.switching);
        let mut fresh = page();
        fresh.reports.truncate(1);
        fresh.cursor = None;
        inbox.finish(refresh, Ok(fresh));
        assert_eq!(inbox.reports.len(), 1);
        assert_eq!(inbox.cursor, None);
        assert_eq!(inbox.start(true), None, "no more pages");
        let (failed, _) = inbox.start(false).unwrap();
        inbox.finish(failed, Err("offline".into()));
        assert_eq!(inbox.reports.len(), 1, "a failure keeps the list");
        assert_eq!(inbox.error.as_deref(), Some("offline"));
        // Appending skips reports already listed.
        inbox.cursor = Some("9".into());
        let (more, _) = inbox.start(true).unwrap();
        inbox.finish(more, Ok(page()));
        assert_eq!(
            inbox
                .reports
                .iter()
                .map(|report| report.id.as_str())
                .collect::<Vec<_>>(),
            ["msg000000002", "msg000000003"]
        );
    }

    #[test]
    fn relative_times_are_compact() {
        let now = DateTime::parse_from_rfc3339("2026-10-11T19:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        for (at, label) in [
            ("2026-10-11T18:59:30Z", "now"),
            ("2026-10-11T19:00:30Z", "now"),
            ("2026-10-11T18:55:00Z", "5m"),
            ("2026-10-11T16:00:00+00:00", "3h"),
            ("2026-10-09T19:00:00Z", "2d"),
        ] {
            assert_eq!(relative_time(at, now), label, "{at}");
        }
        assert!(!relative_time("2026-09-01T12:00:00Z", now).is_empty());
        assert!(relative_time("2024-09-01T12:00:00Z", now).ends_with("2024"));
        assert_eq!(relative_time("yesterday", now), "");
    }

    #[test]
    fn older_relative_times_are_dated_in_the_chosen_order() {
        use crate::dates::DateOrder;
        let now = DateTime::parse_from_rfc3339("2026-11-30T19:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let utc = chrono::FixedOffset::east_opt(0).unwrap();
        let date = |at: &str, order| relative_time_in(at, now, &utc, order);
        let (this_year, last_year) = ("2026-11-03T12:00:00Z", "2025-11-28T12:00:00Z");
        assert_eq!(date(this_year, DateOrder::Mdy), "Nov 3");
        assert_eq!(date(this_year, DateOrder::Dmy), "3 Nov");
        assert_eq!(date(this_year, DateOrder::Ymd), "Nov 3");
        assert_eq!(date(last_year, DateOrder::Mdy), "Nov 28, 2025");
        assert_eq!(date(last_year, DateOrder::Dmy), "28 Nov 2025");
        assert_eq!(date(last_year, DateOrder::Ymd), "Nov 28, 2025");
        assert_eq!(date("2026-11-30T18:55:00Z", DateOrder::Dmy), "5m");
    }

    #[test]
    fn visits_are_titled_like_their_conversation() {
        let history = |space: &str, space_name: &str, name: &str| History {
            messages: vec![],
            pinned_messages: vec![],
            cursor: "1".into(),
            has_more: false,
            space: HistoryPlace {
                id: space.into(),
                name: space_name.into(),
            },
            channel: HistoryPlace {
                id: "chan00000001".into(),
                name: name.into(),
            },
            visitor: true,
        };
        let request = VisitRequest {
            target: page().reports[0].target(),
            origin: Origin::Inbox,
        };
        let channel = Visit::new(request.clone(), &history("space0000001", "Studio", "plans"));
        assert_eq!(
            (
                channel.title.as_str(),
                channel.name.as_str(),
                channel.direct
            ),
            ("#plans · Studio", "plans", false)
        );
        assert_eq!(channel.origin, Origin::Inbox);
        assert_eq!(
            (channel.space_id.as_str(), channel.space_name.as_str()),
            ("space0000001", "Studio")
        );
        assert_eq!(channel.reporter.unwrap().username, "alice");
        let direct = Visit::new(request, &history("", "Direct messages", "Alice & Bob"));
        assert_eq!(
            (direct.title.as_str(), direct.name.as_str(), direct.direct),
            ("Alice & Bob", "Alice & Bob", true)
        );
        let decoded: History = serde_json::from_value(serde_json::json!({
            "messages": [], "pinnedMessages": [], "cursor": "4", "hasMore": false,
            "space": {"id": "", "name": "Direct messages"},
            "channel": {"id": "dm0000000001", "name": "Alice & Bob", "direct": true},
            "visitor": true
        }))
        .unwrap();
        assert!(decoded.visitor);
        let member: History = serde_json::from_value(serde_json::json!({
            "messages": [], "cursor": "4", "hasMore": false,
            "space": {"id": "s", "name": "Studio"}, "channel": {"id": "c", "name": "plans"}
        }))
        .unwrap();
        assert!(!member.visitor, "members never get the flag");
    }
}
