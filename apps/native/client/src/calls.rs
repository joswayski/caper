//! Calls in DMs, shared by the desktop clients: which DMs can hold a call,
//! what the call is called, and an incoming call's ring. A DM's call is its
//! voice room on the per-channel media API, with the DM's ID as the channel.

use crate::model::{DirectConversation, DirectStatus, Message};
use crate::os_notifications::Alert;
use crate::state::CallContext;
use std::time::{Duration, Instant};

/// How long an incoming call rings before it goes away on its own.
pub const RING_FOR: Duration = Duration::from_secs(45);

/// Whether `direct` can hold a call: a group you are in, or an accepted
/// two-person DM. Never a message request (either way), your own notes or a
/// DM with someone you blocked; the server also refuses when they blocked you.
pub fn callable(
    direct: &DirectConversation,
    me: Option<&str>,
    blocked: impl Fn(&str) -> bool,
) -> bool {
    if direct.is_group() {
        return true;
    }
    let Some(peer) = direct.peer_id() else {
        return false;
    };
    direct.status == DirectStatus::Accepted && Some(peer) != me && !direct.blocked && !blocked(peer)
}

/// The call card's names for `direct`'s call: the person or group, then
/// what kind of call it is.
pub fn context(direct: &DirectConversation) -> CallContext {
    CallContext {
        channel_id: direct.id.clone(),
        channel_name: direct.title().to_owned(),
        space_name: if direct.is_group() {
            "Group call"
        } else {
            "Direct call"
        }
        .into(),
    }
}

/// The header's note while others are in a DM's call and you are not.
pub fn in_call(count: usize) -> String {
    format!("{count} in call")
}

/// Cadence between subtle incoming ring pulses.
pub const INCOMING_RING_INTERVAL: Duration = Duration::from_secs(3);

/// An incoming DM call, from its `voice.started` notification.
#[derive(Clone, Debug, PartialEq)]
pub struct Ring {
    pub conversation: String,
    /// The caller, or "Caller · Group" in a group.
    pub title: String,
    pub body: String,
    pub caller: String,
    pub caller_id: Option<String>,
    pub avatar_id: Option<i32>,
    pub at: Instant,
    next_sound: Option<Instant>,
}

impl Ring {
    /// The ring for `alert`, when it is a DM call.
    pub fn from_alert(alert: &Alert, now: Instant) -> Option<Self> {
        let conversation = alert.direct_call()?.to_owned();
        let caller = alert
            .sender
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| {
                alert
                    .title
                    .split(" · ")
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            });
        Some(Self {
            conversation,
            title: alert.title.clone(),
            body: alert.body.clone(),
            caller,
            caller_id: alert.sender_id.clone(),
            avatar_id: alert.sender_avatar_id,
            at: now,
            next_sound: Some(now),
        })
    }

    /// How much longer it rings; `None` once it has stopped.
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        RING_FOR
            .checked_sub(now.saturating_duration_since(self.at))
            .filter(|left| !left.is_zero())
    }

    /// Whether an incoming ring pulse is due at `now`, advancing the schedule.
    pub fn take_ring_sound(&mut self, now: Instant) -> bool {
        if self.remaining(now).is_none() {
            self.next_sound = None;
            return false;
        }
        if self.next_sound.is_some_and(|next| now >= next) {
            self.next_sound = Some(now + INCOMING_RING_INTERVAL);
            true
        } else {
            false
        }
    }

    /// How long until the next incoming ring pulse, if still ringing.
    pub fn until_next_sound(&self, now: Instant) -> Option<Duration> {
        let left = self.remaining(now)?;
        let next = self.next_sound?;
        Some(next.saturating_duration_since(now).min(left))
    }

    /// Whether to show it: not while you are already in that call.
    pub fn wanted(&self, active_call: Option<&str>) -> bool {
        active_call != Some(self.conversation.as_str())
    }
}

/// What a call record's row says and how its phone glyph is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallTone {
    /// Still going: the live voice/presence green.
    Live,
    /// Ended, answered or unanswered by your own call: muted.
    Ended,
    /// Someone else's call nobody answered: the danger red.
    Missed,
}

/// A call record's one line: `before`, then the author's `name` in the
/// emphasized name style, then `after` (both muted).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallLine {
    pub before: String,
    pub name: String,
    pub after: String,
    pub tone: CallTone,
}

impl CallLine {
    pub fn text(&self) -> String {
        format!("{}{}{}", self.before, self.name, self.after)
    }
}

/// The row for `message` when it is a call record (and not deleted).
/// `name` is the author's display name as shown on messages; `me` the
/// viewer's account.
pub fn call_line(message: &Message, name: &str, me: Option<&str>) -> Option<CallLine> {
    let call = message.call.as_ref().filter(|_| !message.is_deleted())?;
    let line = |before: &str, after: String, tone| CallLine {
        before: before.into(),
        name: name.into(),
        after,
        tone,
    };
    Some(match &call.ended_at {
        None => line("", " started a call.".into(), CallTone::Live),
        Some(ended) if call.answered => line(
            "",
            format!(
                " started a call that lasted {}.",
                call_duration(&message.created_at, ended)
            ),
            CallTone::Ended,
        ),
        Some(_) if me == Some(message.author.id.as_str()) => {
            line("", " started a call. No answer.".into(), CallTone::Ended)
        }
        Some(_) => line("You missed a call from ", ".".into(), CallTone::Missed),
    })
}

/// How long a call lasted, from two RFC 3339 times: "a few seconds",
/// "1 minute", "2 hours 5 minutes". Unreadable times read as no time.
pub fn call_duration(started: &str, ended: &str) -> String {
    let seconds = match (
        chrono::DateTime::parse_from_rfc3339(started),
        chrono::DateTime::parse_from_rfc3339(ended),
    ) {
        (Ok(start), Ok(end)) => (end - start).num_milliseconds().max(0) / 1000,
        _ => 0,
    };
    duration_words(seconds)
}

fn duration_words(seconds: i64) -> String {
    let plural = |count: i64, unit: &str| {
        if count == 1 {
            format!("1 {unit}")
        } else {
            format!("{count} {unit}s")
        }
    };
    if seconds < 60 {
        return "a few seconds".into();
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return plural(minutes, "minute");
    }
    let (hours, rest) = (minutes / 60, minutes % 60);
    if rest == 0 {
        plural(hours, "hour")
    } else {
        format!("{} {}", plural(hours, "hour"), plural(rest, "minute"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(author: &str, call: serde_json::Value) -> Message {
        serde_json::from_value(json!({
            "id": "m1", "channelId": "dm0000000001", "seq": "4",
            "createdAt": "2026-11-30T21:22:00+00:00", "clientMessageId": "c1",
            "author": {"id": author, "name": "Maya", "isGuest": false},
            "content": {"version": 1, "type": "text", "text": "started a call."},
            "call": call
        }))
        .unwrap()
    }

    #[test]
    fn call_records_read_by_state_and_viewer() {
        let live = record("maya", json!({"endedAt": null, "answered": false}));
        let line = call_line(&live, "Maya", Some("me")).unwrap();
        assert_eq!(line.text(), "Maya started a call.");
        assert_eq!((line.before.as_str(), line.tone), ("", CallTone::Live));
        let answered = record(
            "maya",
            json!({"endedAt": "2026-11-30T21:42:00+00:00", "answered": true}),
        );
        let line = call_line(&answered, "Maya", Some("maya")).unwrap();
        assert_eq!(line.text(), "Maya started a call that lasted 20 minutes.");
        assert_eq!(line.tone, CallTone::Ended);
        let unanswered = record(
            "maya",
            json!({"endedAt": "2026-11-30T21:23:00+00:00", "answered": false}),
        );
        let mine = call_line(&unanswered, "Maya", Some("maya")).unwrap();
        assert_eq!(mine.text(), "Maya started a call. No answer.");
        assert_eq!(mine.tone, CallTone::Ended);
        let missed = call_line(&unanswered, "Maya", Some("me")).unwrap();
        assert_eq!(missed.text(), "You missed a call from Maya.");
        assert_eq!(
            (
                missed.before.as_str(),
                missed.name.as_str(),
                missed.after.as_str()
            ),
            ("You missed a call from ", "Maya", ".")
        );
        assert_eq!(missed.tone, CallTone::Missed);
        let mut plain = live.clone();
        plain.call = None;
        assert_eq!(call_line(&plain, "Maya", None), None);
        let mut deleted = live;
        deleted.deleted_at = Some("2026-11-30T21:30:00Z".into());
        assert_eq!(call_line(&deleted, "Maya", None), None);
    }

    #[test]
    fn call_durations_round_down_to_whole_units() {
        for (seconds, words) in [
            (-5, "a few seconds"),
            (0, "a few seconds"),
            (59, "a few seconds"),
            (60, "1 minute"),
            (119, "1 minute"),
            (120, "2 minutes"),
            (3599, "59 minutes"),
            (3600, "1 hour"),
            (3660, "1 hour 1 minute"),
            (3900, "1 hour 5 minutes"),
            (7200, "2 hours"),
            (7320, "2 hours 2 minutes"),
        ] {
            assert_eq!(duration_words(seconds), words, "{seconds}");
        }
        let start = "2026-11-30T21:22:00+00:00";
        assert_eq!(
            call_duration(start, "2026-11-30T21:22:59.900Z"),
            "a few seconds"
        );
        assert_eq!(
            call_duration(start, "2026-11-30T22:27:00Z"),
            "1 hour 5 minutes"
        );
        assert_eq!(
            call_duration(start, "2026-11-30T21:00:00Z"),
            "a few seconds"
        );
        assert_eq!(call_duration(start, "soon"), "a few seconds");
    }

    fn direct(value: serde_json::Value) -> DirectConversation {
        let mut row = json!({"id": "dm0000000001", "lastSeq": "0", "readSeq": "0"});
        for (key, value) in value.as_object().unwrap() {
            row[key] = value.clone();
        }
        serde_json::from_value(row).unwrap()
    }

    fn peer(id: &str) -> serde_json::Value {
        json!({"id": id, "username": "maya", "displayName": "Maya"})
    }

    #[test]
    fn only_accepted_dms_and_groups_hold_calls() {
        let me = Some("owner0000001");
        let none = |_: &str| false;
        let accepted = direct(json!({"peer": peer("member000001")}));
        assert!(callable(&accepted, me, none));
        assert_eq!(context(&accepted).channel_name, "Maya");
        assert_eq!(context(&accepted).channel_id, "dm0000000001");
        for status in ["incoming", "outgoing"] {
            let request = direct(json!({"peer": peer("member000001"), "status": status}));
            assert!(!callable(&request, me, none), "{status}");
        }
        let notes = direct(json!({"peer": peer("owner0000001")}));
        assert!(!callable(&notes, me, none));
        let flagged = direct(json!({"peer": peer("member000001"), "blocked": true}));
        assert!(!callable(&flagged, me, none));
        assert!(!callable(&accepted, me, |id| id == "member000001"));
        let group = direct(
            json!({"group": {"title": "Dinner", "ownerId": "member000001",
            "members": [peer("member000001"), peer("owner0000001")]}}),
        );
        assert!(callable(&group, me, none));
        assert_eq!(context(&group).space_name, "Group call");
        assert_eq!(in_call(2), "2 in call");
    }

    #[test]
    fn a_dm_call_alert_rings_for_45_seconds_unless_you_are_in_it() {
        let alert: Alert = serde_json::from_value(json!({
            "kind": "voice.started", "notificationId": "12", "title": "Maya · Dinner",
            "body": "Maya started a call.", "createdAt": "2026-11-30T12:00:00Z",
            "conversationId": "dm0000000005", "sender": "Maya", "senderId": "member000001",
            "senderAvatarId": 31
        }))
        .unwrap();
        let now = Instant::now();
        let mut ring = Ring::from_alert(&alert, now).unwrap();
        assert_eq!(ring.conversation, "dm0000000005");
        assert_eq!(ring.caller, "Maya");
        assert_eq!(ring.avatar_id, Some(31));
        assert_eq!(ring.remaining(now), Some(RING_FOR));
        assert!(ring.take_ring_sound(now));
        assert!(!ring.take_ring_sound(now + Duration::from_secs(1)));
        assert_eq!(
            ring.until_next_sound(now + Duration::from_secs(1)),
            Some(Duration::from_secs(2))
        );
        assert!(ring.take_ring_sound(now + INCOMING_RING_INTERVAL));
        assert!(ring.remaining(now + Duration::from_secs(44)).is_some());
        assert_eq!(ring.remaining(now + RING_FOR), None);
        assert!(!ring.take_ring_sound(now + RING_FOR));
        assert!(ring.wanted(None));
        assert!(ring.wanted(Some("chan00000001")));
        assert!(!ring.wanted(Some("dm0000000005")));
        let mut space = alert.clone();
        space.space_id = Some("space0000001".into());
        space.channel_id = Some("chan00000001".into());
        assert_eq!(Ring::from_alert(&space, now), None);
        // Without a sender name, the title's caller.
        let mut unnamed = alert;
        unnamed.sender = None;
        assert_eq!(Ring::from_alert(&unnamed, now).unwrap().caller, "Maya");
    }
}
