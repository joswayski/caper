//! Typing status, like Discord's: up to three emoji that replace the typing
//! dots and a word that replaces "typing" ("Rose is yapping…"). The row's
//! wording follows web (`chat/typing.ts`): one person shows their own status;
//! two or more keep the plain wording, so nobody's status speaks for the group.
use crate::model::TypingStatus;
use serde_json::Value;

/// Emoji a status holds at most.
pub const EMOJI_MAX: usize = 3;
/// Characters the word holds at most.
pub const VERB_MAX: usize = 24;

/// What the row under a conversation shows while people type.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Indicator {
    /// Empty when nobody types.
    pub label: String,
    /// Shown, bouncing in turn, instead of the three dots; empty for dots.
    pub emojis: Vec<String>,
}

/// The row for who is typing, in arrival order, each with their status.
pub fn indicator(typists: &[(&str, Option<&TypingStatus>)]) -> Indicator {
    let plain = |label: String| Indicator {
        label,
        emojis: Vec::new(),
    };
    match typists {
        [] => Indicator::default(),
        [(one, status)] => {
            let emojis = status.map_or_else(Vec::new, |status| {
                status.emojis.iter().take(EMOJI_MAX).cloned().collect()
            });
            let verb = status
                .and_then(|status| status.verb.as_deref())
                .map(str::trim)
                .filter(|verb| !verb.is_empty())
                .unwrap_or("typing");
            Indicator {
                label: format!("{one} is {verb}\u{2026}"),
                emojis,
            }
        }
        [(one, _), (two, _)] => plain(format!("{one} and {two} are typing\u{2026}")),
        _ => plain("Several people are typing\u{2026}".into()),
    }
}

/// `author.typingStatus` on a `typing.updated` event, or `None` when it is
/// absent or malformed.
pub fn from_author(author: &Value) -> Option<TypingStatus> {
    serde::Deserialize::deserialize(author.get("typingStatus")?).ok()
}

/// What Settings would save: the chosen emoji and the typed word, trimmed,
/// with a blank word meaning the plain "typing".
pub fn draft(emojis: &[String], verb: &str) -> TypingStatus {
    let verb = verb.trim();
    TypingStatus {
        emojis: emojis.iter().take(EMOJI_MAX).cloned().collect(),
        verb: (!verb.is_empty()).then(|| verb.to_owned()),
    }
}

/// Settings' Save applies: the draft differs from the saved status.
pub fn changed(saved: Option<&TypingStatus>, draft: &TypingStatus) -> bool {
    saved.is_some_and(|saved| saved != draft)
}

/// Settings' Reset applies: the saved status is not the plain one.
pub fn resettable(saved: Option<&TypingStatus>) -> bool {
    saved.is_some_and(|saved| !saved.emojis.is_empty() || saved.verb.is_some())
}

/// The word field's text cut to [`VERB_MAX`] characters.
pub fn clamp_verb(verb: &str) -> String {
    verb.chars().take(VERB_MAX).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn status(emojis: &[&str], verb: Option<&str>) -> TypingStatus {
        TypingStatus {
            emojis: emojis.iter().map(|emoji| (*emoji).to_owned()).collect(),
            verb: verb.map(str::to_owned),
        }
    }

    #[test]
    fn one_typist_shows_their_status_and_groups_stay_plain() {
        let yapping = status(&["🦆", "💯", "🦆", "🔥"], Some(" yapping "));
        let emoji_only = status(&["🔥"], None);
        assert_eq!(
            indicator(&[("Rose", Some(&yapping))]),
            Indicator {
                label: "Rose is yapping\u{2026}".into(),
                emojis: vec!["🦆".into(), "💯".into(), "🦆".into()],
            }
        );
        assert_eq!(
            indicator(&[("Rose", Some(&emoji_only))]),
            Indicator {
                label: "Rose is typing\u{2026}".into(),
                emojis: vec!["🔥".into()],
            }
        );
        assert_eq!(
            indicator(&[("Ben", None)]),
            Indicator {
                label: "Ben is typing\u{2026}".into(),
                emojis: vec![],
            }
        );
        assert_eq!(
            indicator(&[("Rose", Some(&yapping)), ("Ben", Some(&emoji_only))]),
            Indicator {
                label: "Rose and Ben are typing\u{2026}".into(),
                emojis: vec![],
            }
        );
        assert_eq!(
            indicator(&[("A", Some(&yapping)), ("B", None), ("C", None)]).label,
            "Several people are typing\u{2026}"
        );
        assert_eq!(indicator(&[]), Indicator::default());
    }

    #[test]
    fn authors_drafts_and_settings_buttons() {
        assert_eq!(
            from_author(&json!({"id":"a","typingStatus":{"emojis":["🦆"],"verb":"yapping"}})),
            Some(status(&["🦆"], Some("yapping")))
        );
        assert_eq!(from_author(&json!({"id":"a"})), None);
        assert_eq!(from_author(&json!({"typingStatus":null})), None);
        assert_eq!(from_author(&json!({"typingStatus":{"emojis":[7]}})), None);

        let saved = status(&["🦆"], None);
        assert_eq!(draft(&["🦆".into()], "  "), saved);
        assert!(!changed(Some(&saved), &draft(&["🦆".into()], "")));
        assert!(changed(Some(&saved), &draft(&["🦆".into()], "yap")));
        assert!(!changed(None, &draft(&[], "yap")), "nothing loaded yet");
        assert!(resettable(Some(&saved)));
        assert!(!resettable(Some(&TypingStatus::default())));
        assert_eq!(clamp_verb(&"é".repeat(30)).chars().count(), VERB_MAX);
    }
}
