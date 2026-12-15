//! Message edits: what an edited text must be, and the retained
//! versions the history pages through and compares as web does.

use crate::model::{Message, MessageVersion};

/// Automatic retry backoff (3s, 10s, 30s) for unconfirmed sends while live,
/// matching web, Apple, and Android.
pub const SEND_RETRY_DELAYS_MS: [u64; 3] = [3_000, 10_000, 30_000];

/// The viewer's newest editable message in `messages` (oldest first) that is
/// own, non-deleted, non-forward, non-join, and non-call: in `thread`, its
/// root or a reply; otherwise a channel message (top-level or broadcast reply).
pub fn last_editable<'a>(
    messages: impl IntoIterator<Item = &'a Message>,
    viewer: &str,
    thread: Option<&str>,
) -> Option<&'a Message> {
    messages
        .into_iter()
        .filter(|message| match thread {
            Some(root) => message.id == root || message.thread_root_id.as_deref() == Some(root),
            None => message.is_channel_message(),
        })
        .filter(|message| {
            message.author.id == viewer
                && !message.is_deleted()
                && message.forward.is_none()
                && message.call.is_none()
                && !crate::joins::is_join(message)
        })
        .last()
}

#[path = "../../../../shared/messages/history_diff.rs"]
mod history_diff;

pub fn valid_text(text: &str) -> bool {
    valid_edit(text, 0)
}

pub fn valid_edit(text: &str, kept_attachments: usize) -> bool {
    (!text.trim().is_empty() || kept_attachments > 0)
        && text.chars().count() <= 4000
        && !text
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
}

pub type DiffTokens = Vec<(String, bool)>;

/// The before and after texts as runs, each marked when web's history view
/// highlights it (`shared/messages/history_diff.rs`).
pub fn diff(before: &str, after: &str) -> (DiffTokens, DiffTokens) {
    let (old, new) = history_diff::highlights(before, after);
    let tokens = |text: &str, runs: history_diff::Highlights| {
        runs.into_iter()
            .map(|(range, changed)| (text[range].to_owned(), changed))
            .collect()
    };
    (tokens(before, old), tokens(after, new))
}

/// Adds a page of versions, newest first: an older page appends the
/// revisions not yet listed, a fresh page replaces the list.
pub fn merge_versions(versions: &mut Vec<MessageVersion>, page: Vec<MessageVersion>, older: bool) {
    if !older {
        *versions = page;
        return;
    }
    for version in page {
        if !versions.iter().any(|old| old.revision == version.revision) {
            versions.push(version);
        }
    }
}

/// A version's name and local time, as the history lists it.
pub fn version_label(version: &MessageVersion) -> String {
    version_label_in(version, &chrono::Local, crate::dates::current())
}

/// `version_label` in `timezone`, dated in `order` ("28 Nov · 3:04 PM").
pub fn version_label_in<Tz: chrono::TimeZone>(
    version: &MessageVersion,
    timezone: &Tz,
    order: crate::dates::DateOrder,
) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let date = chrono::DateTime::parse_from_rfc3339(&version.created_at)
        .map(|date| {
            let local = date.with_timezone(timezone);
            format!(
                "{} · {}",
                crate::dates::short(local.date_naive(), order),
                crate::dates::clock(&local)
            )
        })
        .unwrap_or_else(|_| version.created_at.clone());
    format!(
        "{} · {date}",
        if version.revision == 1 {
            "Original version".into()
        } else {
            format!("Version {}", version.revision)
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn highlights_follow_the_shared_cases() {
        let cases: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../shared/messages/history-diff-cases.json"
        ))
        .unwrap();
        for case in cases["cases"].as_array().unwrap() {
            let text = |key: &str| case[key].as_str().unwrap();
            let expected =
                |key: &str| -> DiffTokens { serde_json::from_value(case[key].clone()).unwrap() };
            let (old, new) = diff(text("before"), text("after"));
            assert_eq!(
                (old, new),
                (expected("old"), expected("new")),
                "{}",
                text("note")
            );
        }
    }

    #[test]
    fn version_labels_are_dated_in_the_chosen_order() {
        use crate::dates::DateOrder;
        let version = |revision: u32| -> MessageVersion {
            serde_json::from_value(serde_json::json!({
                "revision": revision,
                "content": { "version": 1, "type": "text", "text": "hi" },
                "createdAt": "2026-11-28T15:04:00Z",
            }))
            .unwrap()
        };
        let utc = chrono::FixedOffset::east_opt(0).unwrap();
        assert_eq!(
            version_label_in(&version(1), &utc, DateOrder::Mdy),
            "Original version · Nov 28 · 3:04 PM"
        );
        assert_eq!(
            version_label_in(&version(2), &utc, DateOrder::Dmy),
            "Version 2 · 28 Nov · 3:04 PM"
        );
        assert_eq!(
            version_label_in(&version(2), &utc, DateOrder::Ymd),
            "Version 2 · Nov 28 · 3:04 PM"
        );
    }

    #[test]
    fn edited_text_rules() {
        assert!(valid_text(&"🙂".repeat(4000)));
        assert!(!valid_text(&"🙂".repeat(4001)));
        assert!(!valid_text(" \n\t"));
    }
}
