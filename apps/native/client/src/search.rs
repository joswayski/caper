//! Search API request/response types shared by the native Rust desktop clients
//! (Linux GTK and Windows Win32).

use crate::model::Message;
use serde::Deserialize;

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
}

impl SearchHit {
    pub fn match_badge(&self) -> Option<String> {
        match self.match_kind.as_str() {
            "image" => Some("Photo match".into()),
            "video" => match self.matched_timestamp_seconds.filter(|&s| s >= 0) {
                Some(sec) => Some(format!("Video match · {}", format_timestamp(sec))),
                None => Some("Video match".into()),
            },
            "transcript" => Some("Transcript".into()),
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
            _ => self.channel_name.clone(),
        }
    }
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

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHistoryItem {
    pub id: String,
    pub scope: String,
    pub space_id: Option<String>,
    pub query: String,
    #[serde(default)]
    pub sort: String,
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
}
