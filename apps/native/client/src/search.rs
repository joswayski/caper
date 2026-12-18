//! Search API request/response types, filters, history, and inline suggestion
//! helpers shared by the native Rust desktop clients (Linux GTK and Windows Win32).

use crate::model::{AttachmentKind, EmbedBlock, Message};
use chrono::{Datelike, Duration, Local, Utc};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchScope {
    Space,
    Direct,
    All,
}

impl SearchScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Space => "space",
            Self::Direct => "direct",
            Self::All => "all",
        }
    }

    pub fn from_wire(raw: &str) -> Self {
        match raw {
            "space" => Self::Space,
            "direct" => Self::Direct,
            _ => Self::All,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchSort {
    Relevant,
    Newest,
    Oldest,
}

impl SearchSort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Relevant => "relevant",
            Self::Newest => "newest",
            Self::Oldest => "oldest",
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "relevant" => Some(Self::Relevant),
            "newest" => Some(Self::Newest),
            "oldest" => Some(Self::Oldest),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchHasOption {
    pub value: &'static str,
    pub label: &'static str,
    pub detail: &'static str,
}

/// Complete `has:` filter options matching web's `SEARCH_HAS_OPTIONS`.
pub const SEARCH_HAS_OPTIONS: &[SearchHasOption] = &[
    SearchHasOption {
        value: "image",
        label: "Image",
        detail: "Photos and screenshots",
    },
    SearchHasOption {
        value: "video",
        label: "Video",
        detail: "Uploaded videos",
    },
    SearchHasOption {
        value: "voice",
        label: "Voice note",
        detail: "Recorded voice messages",
    },
    SearchHasOption {
        value: "audio",
        label: "Audio",
        detail: "Audio files",
    },
    SearchHasOption {
        value: "file",
        label: "File / PDF",
        detail: "Documents and attachments",
    },
    SearchHasOption {
        value: "gif",
        label: "GIF",
        detail: "GIFs and stickers",
    },
    SearchHasOption {
        value: "link",
        label: "Link",
        detail: "Messages with URLs",
    },
    SearchHasOption {
        value: "embed",
        label: "Embed",
        detail: "Link previews",
    },
    SearchHasOption {
        value: "reaction",
        label: "Reaction",
        detail: "Messages with reactions",
    },
    SearchHasOption {
        value: "emoji",
        label: "Custom emoji",
        detail: "Messages with custom emojis",
    },
    SearchHasOption {
        value: "pin",
        label: "Pinned",
        detail: "Pinned messages",
    },
];

/// Structured search filters matching web's `SearchFilters`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SearchFilters {
    pub from: Vec<String>,
    pub in_channels: Vec<String>,
    pub mentions: Vec<String>,
    pub has: Vec<String>,
    pub author_type: String,
    pub pinned: String,
    pub after: String,
    pub before: String,
}

impl SearchFilters {
    pub fn active_count(&self) -> usize {
        self.from.len()
            + self.in_channels.len()
            + self.mentions.len()
            + self.has.len()
            + usize::from(!self.author_type.is_empty())
            + usize::from(!self.pinned.is_empty())
            + usize::from(!self.after.is_empty())
            + usize::from(!self.before.is_empty())
    }

    pub fn is_empty(&self) -> bool {
        self.active_count() == 0
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn pinned_bool(&self) -> Option<bool> {
        match self.pinned.as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        }
    }

    pub fn toggle_has(&mut self, tag: &str) {
        if let Some(pos) = self.has.iter().position(|t| t == tag) {
            self.has.remove(pos);
        } else {
            self.has.push(tag.to_owned());
        }
    }

    pub fn add_from(&mut self, value: &str) {
        let cleaned = value.trim().trim_start_matches(['@', '#']);
        if !cleaned.is_empty() && !self.from.iter().any(|v| v == cleaned) {
            self.from.push(cleaned.to_owned());
        }
    }

    pub fn add_in(&mut self, value: &str) {
        let cleaned = value.trim().trim_start_matches('#');
        if !cleaned.is_empty() && !self.in_channels.iter().any(|v| v == cleaned) {
            self.in_channels.push(cleaned.to_owned());
        }
    }

    pub fn add_mention(&mut self, value: &str) {
        let cleaned = value.trim().trim_start_matches(['@', '#']);
        if !cleaned.is_empty() && !self.mentions.iter().any(|v| v == cleaned) {
            self.mentions.push(cleaned.to_owned());
        }
    }

    pub fn describe_tokens(&self) -> Vec<String> {
        let mut parts = Vec::new();
        for u in &self.from {
            parts.push(format!("from:@{u}"));
        }
        for ch in &self.in_channels {
            parts.push(format_in_filter_token(ch));
        }
        for h in &self.has {
            parts.push(format!("has:{h}"));
        }
        for m in &self.mentions {
            parts.push(format!("mentions:@{m}"));
        }
        if !self.after.is_empty() {
            parts.push(format!("after:{}", self.after));
        }
        if !self.before.is_empty() {
            parts.push(format!("before:{}", self.before));
        }
        if !self.author_type.is_empty() {
            parts.push(format!("author:{}", self.author_type));
        }
        if self.pinned == "true" {
            parts.push("is:pinned".into());
        } else if self.pinned == "false" {
            parts.push("pinned:false".into());
        }
        parts
    }

    pub fn apply_to(&self, query: &mut SearchQuery) {
        query.from = self.from.clone();
        query.in_channels = self.in_channels.clone();
        query.mentions = self.mentions.clone();
        query.has = self.has.clone();
        query.author_type = (!self.author_type.is_empty()).then(|| self.author_type.clone());
        query.pinned = self.pinned_bool();
        query.after = (!self.after.is_empty()).then(|| self.after.clone());
        query.before = (!self.before.is_empty()).then(|| self.before.clone());
    }
}

pub fn format_in_filter_token(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    if matches!(lower.as_str(), "dm" | "dms" | "direct" | "directs") {
        return "in:dms".into();
    }
    if trimmed.starts_with('@') {
        return format!("in:{trimmed}");
    }
    if trimmed.contains(' ') {
        return format!("in:\"{trimmed}\"");
    }
    format!("in:#{}", trimmed.trim_start_matches('#'))
}

pub fn iso_date_days_ago(days: i64) -> String {
    (Utc::now() - Duration::days(days))
        .format("%Y-%m-%d")
        .to_string()
}

pub fn format_hit_date(iso: &str) -> String {
    let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(iso) else {
        return String::new();
    };
    let local = parsed.with_timezone(&Local);
    let now = Local::now();
    if local.year() == now.year() {
        local.format("%b %-d").to_string()
    } else {
        local.format("%b %-d, %Y").to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchSuggestionMember {
    pub username: String,
    pub display_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchSuggestionChannel {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchSuggestionDirect {
    pub id: String,
    pub label: String,
    pub username: Option<String>,
    pub is_group: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchSuggestion {
    pub label: String,
    pub detail: Option<String>,
    pub insert_text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchSuggestionGroup {
    pub token_start: usize,
    pub token_end: usize,
    pub heading: &'static str,
    pub items: Vec<SearchSuggestion>,
}

/// Computes inline filter suggestions at `cursor` (byte offset into `query`),
/// mirroring web's `getSearchSuggestions`.
pub fn search_suggestions(
    query: &str,
    cursor: usize,
    members: &[SearchSuggestionMember],
    channels: &[SearchSuggestionChannel],
    directs: &[SearchSuggestionDirect],
    current_channel_name: Option<&str>,
    current_direct_id: Option<&str>,
) -> Option<SearchSuggestionGroup> {
    let mut c = cursor.min(query.len());
    while c > 0 && !query.is_char_boundary(c) {
        c -= 1;
    }
    let before = &query[..c];
    let token_start = before.rfind(char::is_whitespace).map_or(0, |idx| {
        idx + before[idx..].chars().next().map_or(1, char::len_utf8)
    });
    let token = &query[token_start..c];
    if token.is_empty() {
        return None;
    }
    let lower = token.to_ascii_lowercase();

    if token.starts_with('@') && !token.contains(':') {
        let partial = &lower[1..];
        let items = match_members(members, partial, "from:@");
        return (!items.is_empty()).then_some(SearchSuggestionGroup {
            token_start,
            token_end: c,
            heading: "From user",
            items,
        });
    }
    if token.starts_with('#') && !token.contains(':') {
        let partial = &lower[1..];
        let items = match_channels(channels, partial, current_channel_name);
        return (!items.is_empty()).then_some(SearchSuggestionGroup {
            token_start,
            token_end: c,
            heading: "In channel",
            items,
        });
    }

    let colon = token.find(':')?;
    if colon == 0 {
        return None;
    }
    let prefix = &lower[..colon];
    let raw_val = &token[colon + 1..];
    let val = raw_val.to_ascii_lowercase();

    match prefix {
        "from" => {
            let items = match_members(members, val.trim_start_matches('@'), "from:@");
            (!items.is_empty()).then_some(SearchSuggestionGroup {
                token_start,
                token_end: c,
                heading: "From user",
                items,
            })
        }
        "author" if raw_val.starts_with('@') => {
            let items = match_members(members, val.trim_start_matches('@'), "from:@");
            (!items.is_empty()).then_some(SearchSuggestionGroup {
                token_start,
                token_end: c,
                heading: "From user",
                items,
            })
        }
        "mentions" | "mention" => {
            let items = match_members(members, val.trim_start_matches('@'), "mentions:@");
            (!items.is_empty()).then_some(SearchSuggestionGroup {
                token_start,
                token_end: c,
                heading: "Mentions user",
                items,
            })
        }
        "in" | "channel" => {
            let dm_only = raw_val.starts_with('@');
            let partial = val.trim_start_matches(['#', '@']);
            let items = match_channels_and_directs(
                channels,
                directs,
                partial,
                dm_only,
                current_channel_name,
                current_direct_id,
            );
            (!items.is_empty()).then_some(SearchSuggestionGroup {
                token_start,
                token_end: c,
                heading: if directs.is_empty() {
                    "In channel"
                } else {
                    "In channel or DM"
                },
                items,
            })
        }
        "has" => {
            let items: Vec<_> = SEARCH_HAS_OPTIONS
                .iter()
                .filter(|o| {
                    val.is_empty()
                        || o.value.contains(&val)
                        || o.label.to_ascii_lowercase().contains(&val)
                })
                .take(8)
                .map(|o| SearchSuggestion {
                    label: format!("has:{}", o.value),
                    detail: Some(o.detail.to_owned()),
                    insert_text: format!("has:{} ", o.value),
                })
                .collect();
            (!items.is_empty()).then_some(SearchSuggestionGroup {
                token_start,
                token_end: c,
                heading: "Contains",
                items,
            })
        }
        "is" => {
            let items: Vec<_> = [
                ("pinned", "Pinned messages"),
                ("thread", "Messages in threads"),
            ]
            .into_iter()
            .filter(|(v, _)| val.is_empty() || v.contains(&val))
            .map(|(v, d)| SearchSuggestion {
                label: format!("is:{v}"),
                detail: Some(d.to_owned()),
                insert_text: format!("is:{v} "),
            })
            .collect();
            (!items.is_empty()).then_some(SearchSuggestionGroup {
                token_start,
                token_end: c,
                heading: "Message state",
                items,
            })
        }
        "author" => {
            let items: Vec<_> = [
                ("user", "Member", "Signed-in account"),
                ("guest", "Guest", "Guest sender"),
                ("bot", "Bot", "Automated sender"),
            ]
            .into_iter()
            .filter(|(v, l, _)| {
                val.is_empty() || v.contains(&val) || l.to_ascii_lowercase().contains(&val)
            })
            .map(|(v, _, d)| SearchSuggestion {
                label: format!("author:{v}"),
                detail: Some(d.to_owned()),
                insert_text: format!("author:{v} "),
            })
            .collect();
            (!items.is_empty()).then_some(SearchSuggestionGroup {
                token_start,
                token_end: c,
                heading: "Author type",
                items,
            })
        }
        "after" | "before" | "during" => {
            let presets = [
                (iso_date_days_ago(0), "Today"),
                (iso_date_days_ago(1), "Yesterday"),
                (iso_date_days_ago(7), "7 days ago"),
                (iso_date_days_ago(30), "30 days ago"),
            ];
            let items: Vec<_> = presets
                .into_iter()
                .filter(|(date, label)| {
                    val.is_empty()
                        || date.contains(&val)
                        || label.to_ascii_lowercase().contains(&val)
                })
                .map(|(date, label)| SearchSuggestion {
                    label: format!("{prefix}:{date}"),
                    detail: Some(label.to_owned()),
                    insert_text: format!("{prefix}:{date} "),
                })
                .collect();
            (!items.is_empty()).then_some(SearchSuggestionGroup {
                token_start,
                token_end: c,
                heading: "Date",
                items,
            })
        }
        _ => None,
    }
}

pub fn apply_suggestion(
    query: &str,
    group: &SearchSuggestionGroup,
    item: &SearchSuggestion,
) -> (String, usize) {
    let before = &query[..group.token_start.min(query.len())];
    let after = &query[group.token_end.min(query.len())..];
    let insert = if after.starts_with(' ') {
        item.insert_text.trim_end()
    } else {
        item.insert_text.as_str()
    };
    let next = format!("{before}{insert}{after}");
    let next_cursor = (before.len() + item.insert_text.len()).min(next.len());
    (next, next_cursor)
}

fn match_members(
    members: &[SearchSuggestionMember],
    partial: &str,
    prefix: &str,
) -> Vec<SearchSuggestion> {
    members
        .iter()
        .filter(|m| {
            partial.is_empty()
                || m.username.to_ascii_lowercase().contains(partial)
                || m.display_name.to_ascii_lowercase().contains(partial)
        })
        .take(7)
        .map(|m| SearchSuggestion {
            label: m.display_name.clone(),
            detail: Some(format!("@{}", m.username)),
            insert_text: format!("{prefix}{} ", m.username),
        })
        .collect()
}

fn match_channels(
    channels: &[SearchSuggestionChannel],
    partial: &str,
    current_channel_name: Option<&str>,
) -> Vec<SearchSuggestion> {
    let current_lower = current_channel_name.map(str::to_ascii_lowercase);
    let mut filtered: Vec<&SearchSuggestionChannel> = channels
        .iter()
        .filter(|c| partial.is_empty() || c.name.to_ascii_lowercase().contains(partial))
        .collect();
    filtered.sort_by_key(|c| {
        if current_lower
            .as_deref()
            .is_some_and(|cur| c.name.eq_ignore_ascii_case(cur))
        {
            0
        } else {
            1
        }
    });
    filtered
        .into_iter()
        .take(8)
        .map(|c| SearchSuggestion {
            label: format!("#{}", c.name),
            detail: current_lower
                .as_deref()
                .is_some_and(|cur| c.name.eq_ignore_ascii_case(cur))
                .then(|| "Current channel".to_owned()),
            insert_text: format!("in:#{} ", c.name),
        })
        .collect()
}

fn match_channels_and_directs(
    channels: &[SearchSuggestionChannel],
    directs: &[SearchSuggestionDirect],
    partial: &str,
    dm_only: bool,
    current_channel_name: Option<&str>,
    current_direct_id: Option<&str>,
) -> Vec<SearchSuggestion> {
    let mut out = Vec::new();
    if !dm_only {
        out.extend(match_channels(channels, partial, current_channel_name));
    }
    if !directs.is_empty()
        && !dm_only
        && (partial.is_empty() || "dms".contains(partial) || "direct messages".contains(partial))
    {
        out.push(SearchSuggestion {
            label: "All DMs".into(),
            detail: Some("in:dms".into()),
            insert_text: "in:dms ".into(),
        });
    }
    let mut matched: Vec<&SearchSuggestionDirect> = directs
        .iter()
        .filter(|d| {
            partial.is_empty()
                || d.label.to_ascii_lowercase().contains(partial)
                || d.username
                    .as_deref()
                    .is_some_and(|u| u.to_ascii_lowercase().contains(partial))
        })
        .collect();
    matched.sort_by_key(|d| {
        if current_direct_id.is_some_and(|cur| d.id == cur) {
            0
        } else {
            1
        }
    });
    for d in matched.into_iter().take(6) {
        let insert = if let Some(u) = d.username.as_deref() {
            format!("in:@{u} ")
        } else if d.label.contains(' ') {
            format!("in:\"{}\" ", d.label)
        } else {
            format!("in:{} ", d.label)
        };
        let detail = if current_direct_id.is_some_and(|cur| d.id == cur) {
            "Current DM".to_owned()
        } else if let Some(u) = d.username.as_deref() {
            format!("@{u}")
        } else if d.is_group {
            "Group DM".to_owned()
        } else {
            "Direct message".to_owned()
        };
        out.push(SearchSuggestion {
            label: d.label.clone(),
            detail: Some(detail),
            insert_text: insert,
        });
    }
    out.truncate(10);
    out
}

#[derive(Clone, Debug, Default)]
pub struct SearchQuery {
    pub q: String,
    pub scope: Option<SearchScope>,
    pub space_id: Option<String>,
    pub prefer_space_id: Option<String>,
    pub prefer_channel_id: Option<String>,
    pub from: Vec<String>,
    pub in_channels: Vec<String>,
    pub mentions: Vec<String>,
    pub has: Vec<String>,
    pub author_type: Option<String>,
    pub pinned: Option<bool>,
    pub after: Option<String>,
    pub before: Option<String>,
    pub sort: Option<SearchSort>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

impl SearchQuery {
    pub fn path(&self) -> String {
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        let q = self.q.trim();
        if !q.is_empty() {
            ser.append_pair("q", q);
        }
        let scope = self.scope.unwrap_or_else(|| {
            if self.space_id.is_some() {
                SearchScope::Space
            } else {
                SearchScope::All
            }
        });
        ser.append_pair("scope", scope.as_str());
        if scope == SearchScope::Space
            && let Some(space) = self.space_id.as_deref()
            && !space.is_empty()
        {
            ser.append_pair("spaceId", space);
        }
        if let Some(pref_space) = self.prefer_space_id.as_deref().filter(|s| !s.is_empty()) {
            ser.append_pair("preferSpaceId", pref_space);
        }
        if let Some(pref_channel) = self.prefer_channel_id.as_deref().filter(|s| !s.is_empty()) {
            ser.append_pair("preferChannelId", pref_channel);
        }
        if !self.from.is_empty() {
            ser.append_pair("from", &self.from.join(","));
        }
        if !self.in_channels.is_empty() {
            ser.append_pair("in", &self.in_channels.join(","));
        }
        if !self.mentions.is_empty() {
            ser.append_pair("mentions", &self.mentions.join(","));
        }
        if !self.has.is_empty() {
            ser.append_pair("has", &self.has.join(","));
        }
        if let Some(author_type) = self.author_type.as_deref().filter(|s| !s.is_empty()) {
            ser.append_pair("authorType", author_type);
        }
        if let Some(pinned) = self.pinned {
            ser.append_pair("pinned", if pinned { "true" } else { "false" });
        }
        if let Some(after) = self.after.as_deref().filter(|s| !s.is_empty()) {
            ser.append_pair("after", after);
        }
        if let Some(before) = self.before.as_deref().filter(|s| !s.is_empty()) {
            ser.append_pair("before", before);
        }
        if let Some(sort) = self.sort {
            ser.append_pair("sort", sort.as_str());
        }
        if let Some(limit) = self.limit {
            ser.append_pair("limit", &limit.to_string());
        }
        if let Some(offset) = self.offset
            && offset > 0
        {
            ser.append_pair("offset", &offset.to_string());
        }
        let query = ser.finish();
        format!("api/search?{query}")
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub message: Message,
    pub space_id: Option<String>,
    pub space_name: Option<String>,
    pub channel_id: String,
    pub channel_name: String,
    pub channel_kind: String,
    #[serde(default)]
    pub match_kind: String,
    #[serde(default)]
    pub match_source: String,
    pub matched_asset_id: Option<String>,
    pub matched_asset_url: Option<String>,
    pub matched_timestamp_seconds: Option<i64>,
    pub snippet: Option<String>,
    #[serde(default)]
    pub score: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchCorrection {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchDidYouMean {
    pub query: String,
    #[serde(default)]
    pub corrections: Vec<SearchCorrection>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchPage {
    #[serde(default)]
    pub results: Vec<SearchHit>,
    #[serde(default)]
    pub has_more: bool,
    pub next_offset: Option<usize>,
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub sort: String,
    #[serde(default)]
    pub did_you_mean: Option<SearchDidYouMean>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomEmojiSearchHit {
    pub id: String,
    #[serde(default)]
    pub space_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub score: f64,
    #[serde(default)]
    pub match_source: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomEmojiSearchPage {
    #[serde(default)]
    pub items: Vec<CustomEmojiSearchHit>,
}

impl SearchHit {
    pub fn match_badge(&self) -> Option<String> {
        match self.match_kind.as_str() {
            "image" => Some("Photo match".into()),
            "video" => match self.matched_timestamp_seconds.filter(|&s| s >= 0) {
                Some(sec) => Some(format!("Video match · {}", format_timestamp(sec))),
                None => Some("Video match".into()),
            },
            "transcript" => {
                if let Some(asset_id) = self.matched_asset_id.as_deref()
                    && let Some(att) = self
                        .message
                        .content
                        .attachments
                        .iter()
                        .find(|a| a.id == asset_id)
                {
                    if att.kind == AttachmentKind::Video {
                        return Some("Video transcript".into());
                    }
                    if att.voice {
                        return Some("Voice transcript".into());
                    }
                }
                Some("Transcript".into())
            }
            "document" => Some("Document match".into()),
            "embed_image" => Some("Link image".into()),
            "emoji" => Some("Emoji match".into()),
            _ => None,
        }
    }

    pub fn location_label(&self) -> String {
        self.location_label_for(None)
    }

    pub fn location_label_for(&self, current_space_id: Option<&str>) -> String {
        match self.space_name.as_deref() {
            Some(space) if !space.is_empty() => {
                if current_space_id.is_some() && self.space_id.as_deref() == current_space_id {
                    format!("#{}", self.channel_name)
                } else {
                    format!("{space} / #{}", self.channel_name)
                }
            }
            _ => format!("DM · {}", self.channel_name),
        }
    }

    /// Primary visual preview thumbnail for this hit, mirroring web's
    /// `SearchDialog` priority: custom emoji -> matched visual attachment ->
    /// first visual attachment -> GIF -> link embed image/poster -> `matched_asset_url`.
    pub fn thumbnail(&self) -> Option<SearchThumbnail> {
        if self.match_kind == "emoji"
            && let Some(url) = self.matched_asset_url.as_deref().filter(|u| !u.is_empty())
        {
            let key = self
                .matched_asset_id
                .as_deref()
                .map(|id| format!("search-emoji:{id}"))
                .unwrap_or_else(|| format!("search-emoji:{}", self.message.id));
            return Some(SearchThumbnail {
                key,
                url: url.to_owned(),
                emoji: true,
                matched: true,
            });
        }
        let visuals: Vec<_> = self
            .message
            .content
            .attachments
            .iter()
            .filter(|a| matches!(a.kind, AttachmentKind::Image | AttachmentKind::Video))
            .filter_map(|a| {
                let url = a
                    .preview_url
                    .as_deref()
                    .or(a.url.as_deref())
                    .filter(|u| !u.is_empty())?;
                Some((a, url))
            })
            .collect();
        if let Some(matched_id) = self.matched_asset_id.as_deref()
            && let Some((att, url)) = visuals.iter().find(|(a, _)| a.id == matched_id)
        {
            return Some(SearchThumbnail {
                key: format!("search-att:{}", att.id),
                url: (*url).to_owned(),
                emoji: false,
                matched: true,
            });
        }
        if let Some((att, url)) = visuals.first() {
            let matched = matches!(self.match_kind.as_str(), "image" | "video")
                || self.matched_asset_id.as_deref() == Some(att.id.as_str());
            return Some(SearchThumbnail {
                key: format!("search-att:{}", att.id),
                url: (*url).to_owned(),
                emoji: false,
                matched,
            });
        }
        if let Some(gif) = self.message.content.gif.as_ref()
            && let Some(url) = gif
                .still
                .as_deref()
                .or(gif.webp.as_deref())
                .or(gif.gif.as_deref())
                .filter(|u| !u.is_empty())
        {
            return Some(SearchThumbnail {
                key: format!("search-gif:{}", gif.slug),
                url: url.to_owned(),
                emoji: false,
                matched: matches!(self.match_kind.as_str(), "image" | "video" | "embed_image"),
            });
        }
        for embed in &self.message.content.embeds {
            if let Some(url) = embed_thumbnail_url(&embed.blocks) {
                return Some(SearchThumbnail {
                    key: format!("search-embed:{}", self.message.id),
                    url: url.to_owned(),
                    emoji: false,
                    matched: self.match_kind == "embed_image",
                });
            }
        }
        if let Some(url) = self.matched_asset_url.as_deref().filter(|u| !u.is_empty()) {
            return Some(SearchThumbnail {
                key: self
                    .matched_asset_id
                    .as_deref()
                    .map(|id| format!("search-asset:{id}"))
                    .unwrap_or_else(|| format!("search-asset:{}", self.message.id)),
                url: url.to_owned(),
                emoji: false,
                matched: true,
            });
        }
        None
    }

    /// Returns `(main_snippet, subtle_filename)`. When a message has no text
    /// body and the snippet is merely a visual attachment's filename (e.g.
    /// `IMG_6370.avif`), returns `("", Some(filename))` so clients de-emphasize
    /// the filename beneath the thumbnail instead of rendering it as a bold title.
    pub fn display_snippet(&self) -> (String, Option<String>) {
        let raw = self
            .snippet
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(self.message.content.text.as_str())
            .trim();
        let is_filename_only = self.message.content.text.trim().is_empty()
            && self
                .message
                .content
                .attachments
                .iter()
                .filter(|a| matches!(a.kind, AttachmentKind::Image | AttachmentKind::Video))
                .any(|a| a.name.trim().eq_ignore_ascii_case(raw));
        if is_filename_only && !raw.is_empty() {
            (String::new(), Some(raw.to_owned()))
        } else {
            (raw.to_owned(), None)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchThumbnail {
    pub key: String,
    pub url: String,
    pub emoji: bool,
    pub matched: bool,
}

fn embed_thumbnail_url(blocks: &[EmbedBlock]) -> Option<&str> {
    let mut first_image: Option<&str> = None;
    let mut poster: Option<&str> = None;
    for block in blocks {
        match block {
            EmbedBlock::Images { items, thumbnail } => {
                if let Some(first) = items.first().filter(|i| !i.url.is_empty()) {
                    if *thumbnail {
                        return Some(first.url.as_str());
                    }
                    if first_image.is_none() {
                        first_image = Some(first.url.as_str());
                    }
                }
            }
            EmbedBlock::Player {
                poster: Some(p), ..
            }
            | EmbedBlock::Video {
                poster: Some(p), ..
            } if !p.is_empty() && poster.is_none() => {
                poster = Some(p.as_str());
            }
            _ => {}
        }
    }
    first_image.or(poster)
}

fn format_timestamp(total_secs: i64) -> String {
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHistoryItem {
    pub id: String,
    pub scope: String,
    pub space_id: Option<String>,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub filters: SearchFilters,
    #[serde(default)]
    pub sort: String,
    #[serde(default)]
    pub last_used_at: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHistoryPage {
    #[serde(default)]
    pub items: Vec<SearchHistoryItem>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_space_search_path_with_filters() {
        let query = SearchQuery {
            q: "red car".into(),
            scope: Some(SearchScope::Space),
            space_id: Some("sp_1".into()),
            from: vec!["joswayski".into()],
            has: vec!["image".into(), "voice".into()],
            pinned: Some(true),
            sort: Some(SearchSort::Relevant),
            limit: Some(25),
            offset: Some(0),
            ..Default::default()
        };
        let path = query.path();
        assert!(path.starts_with("api/search?"));
        assert!(path.contains("q=red+car"));
        assert!(path.contains("scope=space"));
        assert!(path.contains("spaceId=sp_1"));
        assert!(path.contains("from=joswayski"));
        assert!(path.contains("has=image%2Cvoice"));
        assert!(path.contains("pinned=true"));
        assert!(path.contains("sort=relevant"));
    }

    #[test]
    fn describes_filters_and_suggests_inline_tokens() {
        let filters = SearchFilters {
            from: vec!["alice".into()],
            in_channels: vec!["general".into(), "dms".into()],
            has: vec!["image".into()],
            pinned: "true".into(),
            ..Default::default()
        };
        assert_eq!(filters.active_count(), 5);
        assert_eq!(
            filters.describe_tokens(),
            vec![
                "from:@alice",
                "in:#general",
                "in:dms",
                "has:image",
                "is:pinned"
            ]
        );

        let members = vec![SearchSuggestionMember {
            username: "joswayski".into(),
            display_name: "Jose Valerio".into(),
        }];
        let channels = vec![
            SearchSuggestionChannel {
                name: "announcements".into(),
            },
            SearchSuggestionChannel {
                name: "general".into(),
            },
        ];
        let g = search_suggestions(
            "from:jos",
            8,
            &members,
            &channels,
            &[],
            Some("general"),
            None,
        )
        .expect("should suggest member");
        assert_eq!(g.heading, "From user");
        assert_eq!(g.items[0].insert_text, "from:@joswayski ");
        let (next, _) = apply_suggestion("from:jos", &g, &g.items[0]);
        assert_eq!(next, "from:@joswayski ");

        let in_g = search_suggestions("in:", 3, &members, &channels, &[], Some("general"), None)
            .expect("should suggest channels");
        assert_eq!(in_g.items[0].label, "#general");
        assert_eq!(in_g.items[0].detail.as_deref(), Some("Current channel"));
    }
}
