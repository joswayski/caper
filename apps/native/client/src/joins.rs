//! "Joined the space" announcements: the server posts one for a newcomer
//! (`content.event == "joined"`, with "joined the space." as the text older
//! clients show). Clients draw each join as its own quiet line ("Ana joined
//! the space.") with normal message interactions (reactions, replies, threads,
//! pins and actions, except editing), never grouping with neighbouring
//! messages or counting as unread.

use crate::model::Message;

/// `content.event` of a join announcement.
pub const EVENT: &str = "joined";

/// Text following the newcomer's name on a join line.
pub const SUFFIX: &str = " joined the space.";

/// Whether `message` announces its author joining the space.
pub fn is_join(message: &Message) -> bool {
    message.content.event.as_deref() == Some(EVENT)
}

/// The whole line as text, for screen readers and copying.
pub fn sentence(name: &str) -> String {
    format!("{name}{SUFFIX}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: &str, created_at: &str, join: bool) -> Message {
        let mut content = serde_json::json!({"version": 1, "type": "text", "text": "hi"});
        if join {
            content["text"] = "joined the space.".into();
            content["event"] = EVENT.into();
        }
        serde_json::from_value(serde_json::json!({
            "id": id, "channelId": "channel", "seq": "1", "createdAt": created_at,
            "clientMessageId": format!("client-{id}"),
            "author": {"id": id, "name": id, "isGuest": false},
            "content": content
        }))
        .unwrap()
    }

    #[test]
    fn the_event_marks_a_join_and_survives_a_round_trip() {
        let join = message("ana", "2026-12-02T09:00:00Z", true);
        assert!(is_join(&join));
        assert!(!is_join(&message("ana", "2026-12-02T09:00:00Z", false)));
        let json = serde_json::to_value(&join.content).unwrap();
        assert_eq!(json["event"], EVENT);
        // Ordinary content never sends the field.
        let plain =
            serde_json::to_value(&message("ana", "2026-12-02T09:00:00Z", false).content).unwrap();
        assert!(plain.get("event").is_none());
    }

    #[test]
    fn words_the_line() {
        assert_eq!(sentence("Ana"), "Ana joined the space.");
    }
}
