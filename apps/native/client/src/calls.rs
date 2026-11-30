//! Calls in DMs, shared by the desktop clients: which DMs can hold a call,
//! what the call is called, and an incoming call's ring. A DM's call is its
//! voice room on the per-channel media API, with the DM's ID as the channel.

use crate::model::{DirectConversation, DirectStatus};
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
