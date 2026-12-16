//! Discord & Slack-style search query parser.
//!
//! Supports both inline filter tokens inside `q` (e.g. `from:@joswayski`,
//! `from:joswayski`, `in:#general`, `mentions:@alice`, `has:image`,
//! `has:voice`, `before:2026-12-01`, `after:2026-11-01`, `during:2026-12`,
//! `is:pinned`, `pinned:true`, `author:bot`) AND structured query parameters
//! from the visual Filters popover.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ParsedQuery {
    /// Free-text search terms left after extracting filter tokens.
    pub text: String,
    /// Usernames, `@usernames`, external IDs, or display names for `from:`.
    pub from: Vec<String>,
    /// Channel names, `#channel-names`, or channel external IDs for `in:`.
    pub in_channels: Vec<String>,
    /// Usernames, `@usernames`, external IDs, or display names for `mentions:`.
    pub mentions: Vec<String>,
    /// Normalized `has:` tags: image, video, audio, voice, file, gif, link,
    /// embed, reaction, emoji, pin.
    pub has: Vec<String>,
    /// Author types: `user`, `guest`, `bot`.
    pub author_types: Vec<String>,
    pub pinned: Option<bool>,
    pub in_thread: Option<bool>,
    pub after: Option<DateTime<Utc>>,
    pub before: Option<DateTime<Utc>>,
}

impl ParsedQuery {
    pub(crate) fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
            && self.from.is_empty()
            && self.in_channels.is_empty()
            && self.mentions.is_empty()
            && self.has.is_empty()
            && self.author_types.is_empty()
            && self.pinned.is_none()
            && self.in_thread.is_none()
            && self.after.is_none()
            && self.before.is_none()
    }
}

pub(crate) fn parse_inline(raw: &str) -> ParsedQuery {
    let mut out = ParsedQuery::default();
    let mut free_tokens = Vec::new();

    for token in split_tokens(raw) {
        if let Some((key, value)) = split_filter_token(&token) {
            let key_lower = key.to_ascii_lowercase();
            let cleaned = unquote(value).trim();
            if cleaned.is_empty() {
                continue;
            }
            match key_lower.as_str() {
                "from" | "author"
                    if !matches!(
                        cleaned.to_ascii_lowercase().as_str(),
                        "user" | "guest" | "bot" | "webhook"
                    ) || key_lower == "from" =>
                {
                    push_unique(&mut out.from, cleaned.trim_start_matches('@'));
                }
                "author" | "author_type" | "authortype" => {
                    if let Some(norm) = normalize_author_type(cleaned) {
                        push_unique(&mut out.author_types, norm);
                    }
                }
                "in" | "channel" => {
                    if cleaned.eq_ignore_ascii_case("thread")
                        || cleaned.eq_ignore_ascii_case("threads")
                    {
                        out.in_thread = Some(true);
                    } else {
                        push_unique(&mut out.in_channels, cleaned.trim_start_matches('#'));
                    }
                }
                "mentions" | "mention" => {
                    push_unique(&mut out.mentions, cleaned.trim_start_matches('@'));
                }
                "has" => {
                    if let Some(norm) = normalize_has(cleaned) {
                        push_unique(&mut out.has, norm);
                    }
                }
                "pinned" => match cleaned.to_ascii_lowercase().as_str() {
                    "true" | "yes" | "1" => out.pinned = Some(true),
                    "false" | "no" | "0" => out.pinned = Some(false),
                    _ => free_tokens.push(token),
                },
                "is" => match cleaned.to_ascii_lowercase().as_str() {
                    "pinned" | "pin" => out.pinned = Some(true),
                    "unpinned" => out.pinned = Some(false),
                    "thread" | "threads" => out.in_thread = Some(true),
                    _ => free_tokens.push(token),
                },
                "before" => {
                    if let Some(dt) = parse_date_bound(cleaned, false) {
                        out.before = Some(dt);
                    } else {
                        free_tokens.push(token);
                    }
                }
                "after" => {
                    if let Some(dt) = parse_date_bound(cleaned, true) {
                        out.after = Some(dt);
                    } else {
                        free_tokens.push(token);
                    }
                }
                "during" | "on" => {
                    if let Some((start, end)) = parse_during(cleaned) {
                        out.after = Some(start);
                        out.before = Some(end);
                    } else {
                        free_tokens.push(token);
                    }
                }
                _ => free_tokens.push(token),
            }
        } else {
            free_tokens.push(token);
        }
    }

    out.text = free_tokens.join(" ").trim().to_owned();
    out
}

pub(crate) fn normalize_has(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "image" | "images" | "photo" | "photos" | "pic" | "picture" => Some("image"),
        "video" | "videos" => Some("video"),
        "audio" | "sound" => Some("audio"),
        "voice" | "voicenote" | "voice_note" | "voice-note" | "transcript" => Some("voice"),
        "file" | "files" | "attachment" | "attachments" | "document" | "doc" | "pdf" => {
            Some("file")
        }
        "gif" | "gifs" => Some("gif"),
        "link" | "links" | "url" | "urls" => Some("link"),
        "embed" | "embeds" => Some("embed"),
        "reaction" | "reactions" => Some("reaction"),
        "emoji" | "emojis" | "custom-emoji" | "custom_emoji" | "customemoji" => Some("emoji"),
        "pin" | "pinned" => Some("pin"),
        _ => None,
    }
}

pub(crate) fn normalize_author_type(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "user" | "users" | "member" | "human" => Some("user"),
        "guest" | "guests" => Some("guest"),
        "bot" | "bots" | "webhook" | "app" => Some("bot"),
        _ => None,
    }
}

pub(crate) fn parse_date_bound(raw: &str, start_of_period: bool) -> Option<DateTime<Utc>> {
    let s = raw.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(date) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        let naive = if start_of_period {
            date.and_hms_opt(0, 0, 0)?
        } else {
            date.and_hms_milli_opt(23, 59, 59, 999)?
        };
        return Some(Utc.from_utc_datetime(&naive));
    }
    // Support YYYY-MM
    if let Some((y, m)) = s.split_once('-')
        && let (Ok(year), Ok(month)) = (y.parse::<i32>(), m.parse::<u32>())
        && (1..=12).contains(&month)
    {
        let first = NaiveDate::from_ymd_opt(year, month, 1)?;
        if start_of_period {
            return Some(Utc.from_utc_datetime(&first.and_hms_opt(0, 0, 0)?));
        }
        let next_month = if month == 12 {
            NaiveDate::from_ymd_opt(year + 1, 1, 1)?
        } else {
            NaiveDate::from_ymd_opt(year, month + 1, 1)?
        };
        let end = next_month.pred_opt()?.and_hms_milli_opt(23, 59, 59, 999)?;
        return Some(Utc.from_utc_datetime(&end));
    }
    None
}

fn parse_during(raw: &str) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let start = parse_date_bound(raw, true)?;
    let end = parse_date_bound(raw, false)?;
    Some((start, end))
}

pub(crate) fn push_unique(list: &mut Vec<String>, value: &str) {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return;
    }
    if !list
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(trimmed))
    {
        list.push(trimmed.to_owned());
    }
}

fn split_tokens(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let chars = input.chars();

    for ch in chars {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                current.push(ch);
            }
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn split_filter_token(token: &str) -> Option<(&str, &str)> {
    if token.starts_with('"') {
        return None;
    }
    let idx = token.find(':')?;
    let (key, rest) = token.split_at(idx);
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    // Don't treat URLs like https://... as filter tokens!
    if matches!(
        key.to_ascii_lowercase().as_str(),
        "http" | "https" | "mailto"
    ) {
        return None;
    }
    Some((key, &rest[1..]))
}

fn unquote(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_discord_and_slack_inline_filters_and_preserves_urls_and_phrases() {
        let parsed = parse_inline(
            r#"from:@joswayski from:"Jose Valerio" in:#general mentions:@alice has:image has:voice is:pinned before:2026-12-15 after:2026-11-01 "red car" https://caper.chat"#,
        );
        assert_eq!(parsed.from, vec!["joswayski", "Jose Valerio"]);
        assert_eq!(parsed.in_channels, vec!["general"]);
        assert_eq!(parsed.mentions, vec!["alice"]);
        assert_eq!(parsed.has, vec!["image", "voice"]);
        assert_eq!(parsed.pinned, Some(true));
        assert!(parsed.after.is_some());
        assert!(parsed.before.is_some());
        assert_eq!(parsed.text, r#""red car" https://caper.chat"#);
    }

    #[test]
    fn parses_during_month_range() {
        let parsed = parse_inline("during:2026-12 invoice");
        assert_eq!(parsed.text, "invoice");
        assert_eq!(
            parsed.after.unwrap().to_rfc3339(),
            "2026-12-01T00:00:00+00:00"
        );
        assert_eq!(
            parsed.before.unwrap().format("%Y-%m-%d").to_string(),
            "2026-12-31"
        );
    }

    #[test]
    fn parses_emoji_filter_and_dm_in_selectors() {
        let parsed = parse_inline(r#"in:dms in:@alice has:emoji has:reaction "screaming""#);
        assert_eq!(parsed.in_channels, vec!["dms", "@alice"]);
        assert_eq!(parsed.has, vec!["emoji", "reaction"]);
        assert_eq!(parsed.text, r#""screaming""#);
    }
}
