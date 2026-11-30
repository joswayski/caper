//! "Joined the space" announcements: the server posts one for a newcomer
//! (`content.event == "joined"`, with "joined the space." as the text older
//! clients show). Clients draw it as one quiet line, not a message, and
//! collapse consecutive joins, each within ten minutes of the one before and
//! on the same local day, into one line at the first: "Ana, Ben and 3 others
//! joined the space." Any other message ends a run. Presentation only, as
//! web's `joinRuns`; the channel timeline only, never threads.

use crate::model::Message;
use chrono::{DateTime, Local, TimeZone};
use std::ops::Range;

/// `content.event` of a join announcement.
pub const EVENT: &str = "joined";

/// At most this long after the previous join to share its line.
const WINDOW_MILLISECONDS: i64 = 10 * 60 * 1_000;

/// Whether `message` announces its author joining the space.
pub fn is_join(message: &Message) -> bool {
    message.content.event.as_deref() == Some(EVENT)
}

/// Whether a join at `next` (RFC 3339) joins the line of the run whose
/// latest join was at `last`, in local time.
pub fn continues(last: &str, next: &str) -> bool {
    continues_in(last, next, &Local)
}

pub fn continues_in<Tz: TimeZone>(last: &str, next: &str, timezone: &Tz) -> bool {
    let (Ok(before), Ok(after)) = (
        DateTime::parse_from_rfc3339(last),
        DateTime::parse_from_rfc3339(next),
    ) else {
        return false;
    };
    let gap = (after - before).num_milliseconds();
    (0..=WINDOW_MILLISECONDS).contains(&gap)
        && before.with_timezone(timezone).date_naive() == after.with_timezone(timezone).date_naive()
}

/// The join runs in `messages` (display order), in local time: each run's
/// indices, oldest first. Its first message shows the line; the rest show
/// nothing (or keep an empty placeholder where the list needs one row per
/// message).
pub fn runs(messages: &[&Message]) -> Vec<Range<usize>> {
    runs_in(messages, &Local)
}

pub fn runs_in<Tz: TimeZone>(messages: &[&Message], timezone: &Tz) -> Vec<Range<usize>> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        if !is_join(message) {
            continue;
        }
        match runs.last_mut() {
            Some(run)
                if run.end == index
                    && continues_in(
                        &messages[index - 1].created_at,
                        &message.created_at,
                        timezone,
                    ) =>
            {
                run.end = index + 1;
            }
            _ => runs.push(index..index + 1),
        }
    }
    runs
}

/// One piece of a run's line: the `k`th person's name (emphasized, opening
/// their profile card) or plain text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Name(usize),
    Text(String),
}

/// A run of `count` people as web words it: all of them up to three ("Ana,
/// Ben and Cara joined the space."), else the first two and "and N others".
pub fn pieces(count: usize) -> Vec<Piece> {
    let shown = if count > 3 { 2 } else { count };
    let others = count - shown;
    let mut out = Vec::new();
    for k in 0..shown {
        if k > 0 {
            let joiner = if k == shown - 1 && others == 0 {
                " and "
            } else {
                ", "
            };
            out.push(Piece::Text(joiner.into()));
        }
        out.push(Piece::Name(k));
    }
    let mut tail = String::new();
    if others > 0 {
        tail.push_str(&format!(" and {others} others"));
    }
    tail.push_str(" joined the space.");
    out.push(Piece::Text(tail));
    out
}

/// The whole line as text, for screen readers and copying.
pub fn sentence(names: &[&str]) -> String {
    pieces(names.len())
        .into_iter()
        .map(|piece| match piece {
            Piece::Name(k) => names[k].to_owned(),
            Piece::Text(text) => text,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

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
    fn joins_within_ten_minutes_on_one_day_share_a_line() {
        let utc = FixedOffset::east_opt(0).unwrap();
        let list = [
            message("ana", "2026-12-02T09:00:00Z", true),
            message("ben", "2026-12-02T09:10:00Z", true),
            // A millisecond over ten minutes after Ben starts a new line.
            message("cara", "2026-12-02T09:20:00.001Z", true),
            message("dan", "2026-12-02T09:21:00Z", true),
            // Any other message ends the run.
            message("talk", "2026-12-02T09:22:00Z", false),
            message("eve", "2026-12-02T09:23:00Z", true),
            // Midnight ends it too, however close.
            message("finn", "2026-12-02T23:59:00Z", true),
            message("gus", "2026-12-03T00:01:00Z", true),
            // So does an earlier timestamp, or one that doesn't parse.
            message("hana", "2026-12-02T23:00:00Z", true),
            message("ivy", "not a time", true),
        ];
        let refs: Vec<&Message> = list.iter().collect();
        assert_eq!(
            runs_in(&refs, &utc),
            vec![0..2, 2..4, 5..6, 6..7, 7..8, 8..9, 9..10]
        );
        // Three hours behind UTC both late joins fall on the 2nd.
        let west = FixedOffset::west_opt(3 * 3_600).unwrap();
        assert_eq!(runs_in(&refs[6..8], &west), vec![0..2]);
        assert!(runs_in(&refs[4..5], &utc).is_empty());
    }

    #[test]
    fn lines_name_up_to_three_people() {
        assert_eq!(sentence(&["Ana"]), "Ana joined the space.");
        assert_eq!(sentence(&["Ana", "Ben"]), "Ana and Ben joined the space.");
        assert_eq!(
            sentence(&["Ana", "Ben", "Cara"]),
            "Ana, Ben and Cara joined the space."
        );
        assert_eq!(
            sentence(&["Ana", "Ben", "Cara", "Dan", "Eve"]),
            "Ana, Ben and 3 others joined the space."
        );
        assert_eq!(
            pieces(4),
            vec![
                Piece::Name(0),
                Piece::Text(", ".into()),
                Piece::Name(1),
                Piece::Text(" and 2 others joined the space.".into()),
            ]
        );
    }
}
