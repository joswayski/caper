//! Turbopuffer v2 HTTP client for hybrid BM25 + multimodal vector search.
//!
//! Namespaces are sharded per space (`{prefix}-space-{space_id}`) plus a
//! shared DM namespace (`{prefix}-dms`), keeping per-query scan costs tiny
//! while allowing bounded concurrent fanout for global cross-space search.

use crate::environment::RuntimeEnvironment;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashMap, time::Duration};

const DEFAULT_REGION: &str = "aws-us-east-1";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

/// Maximum cosine distance accepted for a vector-only match when no keyword
/// matched (cosine distance = 1 - cosine_similarity).
///
/// Cross-modal text-to-image embeddings naturally have larger cosine distances
/// than text-to-text embeddings, so visual attachments get a wider window
/// (`0.55`, similarity >= 0.45) and emoji reactions require a comparable visual
/// fit (`0.54`, similarity >= 0.46; shortcode names still always match via BM25),
/// while text messages require a tighter match (`0.34`, similarity >= 0.66) to
/// avoid pulling in unrelated short chat messages like "Based" or "lol".
pub(crate) const MAX_TEXT_SEMANTIC_DISTANCE: f64 = 0.34;
pub(crate) const MAX_SHORT_TEXT_SEMANTIC_DISTANCE: f64 = 0.26;
pub(crate) const MAX_VISUAL_SEMANTIC_DISTANCE: f64 = 0.55;
pub(crate) const MAX_DEMO_VISUAL_SEMANTIC_DISTANCE: f64 = 0.60;
pub(crate) const MAX_EMOJI_SEMANTIC_DISTANCE: f64 = 0.54;
/// Maximum cosine distance gap allowed below the best semantic visual/emoji or
/// text hit across all searched namespaces before a semantic-only hit is
/// pruned as noise.
pub(crate) const VISUAL_SEMANTIC_TOP_MARGIN: f64 = 0.09;
pub(crate) const TEXT_SEMANTIC_TOP_MARGIN: f64 = 0.08;

/// Returns true when a `doc_kind = "message"` row's text is just a bare media
/// filename (e.g. `IMG_6517.webp`, `Screenshot 2026-10-12.png`, `video.mp4`).
/// Embedding opaque camera/media filenames produces noisy text vectors that
/// false-match everyday nouns like "breakfast" or "coffee"; those attachments
/// already have dedicated visual/transcript rows, while filenames stay BM25-searchable.
pub(crate) fn is_media_filename_only(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.contains('\n') || trimmed.len() > 180 {
        return false;
    }
    let Some((_, ext)) = trimmed.rsplit_once('.') else {
        return false;
    };
    let ext_lower = ext.to_ascii_lowercase();
    let is_media_ext = matches!(
        ext_lower.as_str(),
        "webp"
            | "jpg"
            | "jpeg"
            | "png"
            | "gif"
            | "heic"
            | "heif"
            | "avif"
            | "bmp"
            | "tiff"
            | "tif"
            | "mp4"
            | "mov"
            | "m4v"
            | "webm"
            | "mkv"
            | "avi"
            | "m4a"
            | "mp3"
            | "wav"
            | "ogg"
            | "opus"
            | "flac"
            | "aac"
    );
    if !is_media_ext {
        return false;
    }
    // Filenames have at most a few tokens (e.g. "IMG_6517.webp" or "Screenshot 2026-10-12 at 1.25.00 PM.png")
    // and never contain sentence punctuation like '?' or '!'.
    !trimmed.contains('?') && !trimmed.contains('!') && trimmed.split_whitespace().count() <= 8
}

pub(crate) fn semantic_distance_limit(doc_kind: Option<&str>, text: Option<&str>) -> f64 {
    match doc_kind.unwrap_or("message") {
        "emoji" => MAX_EMOJI_SEMANTIC_DISTANCE,
        "image" | "video" | "embed_image" => MAX_VISUAL_SEMANTIC_DISTANCE,
        "message" => {
            if text.is_some_and(is_media_filename_only) {
                return -1.0;
            }
            if text.map(|t| t.trim().chars().count()).unwrap_or(0) < 8 {
                MAX_SHORT_TEXT_SEMANTIC_DISTANCE
            } else {
                MAX_TEXT_SEMANTIC_DISTANCE
            }
        }
        _ => MAX_TEXT_SEMANTIC_DISTANCE,
    }
}

pub(crate) fn demo_semantic_distance_limit(doc_kind: Option<&str>, text: Option<&str>) -> f64 {
    match doc_kind.unwrap_or("message") {
        "image" | "video" | "embed_image" => MAX_DEMO_VISUAL_SEMANTIC_DISTANCE,
        _ => semantic_distance_limit(doc_kind, text),
    }
}

#[derive(Clone)]
pub(crate) struct TurbopufferClient {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    region: String,
    namespace_prefix: String,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct SearchRow {
    pub id: String,
    pub message_id: i64,
    pub channel_id: i64,
    pub space_id: i64,
    pub author_id: i64,
    pub author_type: String,
    pub doc_kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chunk_index: Option<i64>,
    pub created_at: i64,
    pub is_pinned: bool,
    pub is_thread: bool,
    pub has: Vec<String>,
    pub mention_user_ids: Vec<String>,
    pub mention_role_ids: Vec<String>,
    pub mention_channel_ids: Vec<String>,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vector: Option<Vec<f32>>,
}

#[derive(Clone, Debug)]
pub(crate) struct RawHit {
    pub message_id: i64,
    pub channel_id: i64,
    pub doc_kind: String,
    pub asset_id: Option<String>,
    pub chunk_index: Option<i64>,
    pub text: String,
    pub created_at: i64,
    pub score: f64,
    pub semantic_distance: Option<f64>,
    pub matched_by: MatchSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MatchSource {
    Keyword,
    Semantic,
    Hybrid,
    Filter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SortMode {
    Relevant,
    Newest,
    Oldest,
}

#[derive(Clone, Debug)]
pub(crate) struct NamespaceQuery<'a> {
    pub text_query: Option<&'a str>,
    pub query_vector: Option<&'a [f32]>,
    pub filters: Value,
    pub sort: SortMode,
    pub limit: usize,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct DemoSearchRow {
    pub id: String,
    pub item_id: String,
    pub session_id: String,
    pub doc_kind: String,
    pub text: String,
    pub expires_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vector: Option<Vec<f32>>,
}

#[derive(Clone, Debug)]
pub(crate) struct DemoRawHit {
    pub item_id: String,
    pub score: f64,
    pub matched_by: MatchSource,
}

#[derive(Deserialize)]
struct DemoQueryRow {
    #[serde(rename = "$dist")]
    dist: Option<f64>,
    item_id: Option<String>,
    doc_kind: Option<String>,
    text: Option<String>,
}

#[derive(Deserialize)]
struct DemoSingleQueryResponse {
    #[serde(default)]
    rows: Vec<DemoQueryRow>,
}

#[derive(Deserialize)]
struct DemoMultiQueryResponse {
    #[serde(default)]
    results: Vec<DemoSingleQueryResponse>,
}

#[derive(Deserialize)]
struct QueryRow {
    #[serde(rename = "$dist")]
    dist: Option<f64>,
    message_id: Option<i64>,
    channel_id: Option<i64>,
    doc_kind: Option<String>,
    asset_id: Option<String>,
    chunk_index: Option<i64>,
    text: Option<String>,
    created_at: Option<i64>,
}

#[derive(Deserialize)]
struct SingleQueryResponse {
    #[serde(default)]
    rows: Vec<QueryRow>,
}

#[derive(Deserialize)]
struct MultiQueryResponse {
    #[serde(default)]
    results: Vec<SingleQueryResponse>,
}

impl TurbopufferClient {
    pub(crate) fn from_env(environment: &RuntimeEnvironment) -> Result<Option<Self>, String> {
        let Some(api_key) = environment
            .get("TURBOPUFFER_API_KEY")
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
        else {
            return Ok(None);
        };
        let region = environment
            .get("TURBOPUFFER_REGION")
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| DEFAULT_REGION.into());
        let base_url = environment
            .get("TURBOPUFFER_BASE_URL")
            .map(|v| v.trim().trim_end_matches('/').to_owned())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| format!("https://{region}.turbopuffer.com"));
        if !base_url.starts_with("https://")
            && !base_url.starts_with("http://127.0.0.1")
            && !base_url.starts_with("http://localhost")
        {
            return Err("TURBOPUFFER_BASE_URL must use https".into());
        }
        let namespace_prefix = environment
            .get("TURBOPUFFER_NAMESPACE_PREFIX")
            .map(|v| v.trim().trim_end_matches('-').to_owned())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| default_prefix(environment));

        Ok(Some(Self::new(base_url, api_key, region, namespace_prefix)))
    }

    pub(crate) fn new(
        base_url: String,
        api_key: String,
        region: String,
        namespace_prefix: String,
    ) -> Self {
        Self {
            http: crate::http_client_builder()
                .timeout(REQUEST_TIMEOUT)
                .user_agent("caper-api")
                .build()
                .expect("valid turbopuffer HTTP client"),
            base_url,
            api_key,
            region,
            namespace_prefix,
        }
    }

    pub(crate) fn region(&self) -> &str {
        &self.region
    }

    pub(crate) fn namespace_prefix(&self) -> &str {
        &self.namespace_prefix
    }

    pub(crate) fn space_namespace(&self, space_id: i64) -> String {
        format!("{}-space-{space_id}", self.namespace_prefix)
    }

    pub(crate) fn dm_namespace(&self) -> String {
        format!("{}-dms", self.namespace_prefix)
    }

    pub(crate) fn namespace_for_space(&self, space_id: Option<i64>) -> String {
        match space_id {
            Some(id) => self.space_namespace(id),
            None => self.dm_namespace(),
        }
    }

    /// Dedicated ephemeral namespace for homepage demo uploads (auto-deleted after 1 hour).
    pub(crate) fn demo_sandbox_namespace(&self) -> String {
        format!("{}-demo-sandbox", self.namespace_prefix)
    }

    pub(crate) async fn upsert_demo_docs(&self, rows: &[DemoSearchRow]) -> Result<(), String> {
        if rows.is_empty() {
            return Ok(());
        }
        let namespace = self.demo_sandbox_namespace();
        let has_vectors = rows.iter().any(|r| r.vector.is_some());
        let mut payload = json!({
            "upsert_rows": rows,
            "schema": demo_namespace_schema(),
        });
        if has_vectors {
            payload["distance_metric"] = json!("cosine_distance");
        }
        let status = self.post_write(&namespace, &payload).await?;
        if !status.is_success() {
            return Err(format!("turbopuffer demo upsert failed ({status})"));
        }
        Ok(())
    }

    pub(crate) async fn query_demo_session(
        &self,
        session_id: &str,
        now_ms: i64,
        text_query: Option<&str>,
        query_vector: Option<&[f32]>,
        limit: usize,
    ) -> Result<Vec<DemoRawHit>, String> {
        let namespace = self.demo_sandbox_namespace();
        let filters = json!([
            "And",
            [
                ["session_id", "Eq", session_id],
                ["expires_at", "Gt", now_ms]
            ]
        ]);
        let include = json!(["item_id", "doc_kind", "text"]);
        let top_k = limit.clamp(1, 24);
        let text = text_query.map(str::trim).filter(|s| !s.is_empty());
        let vector = query_vector.filter(|v| !v.is_empty());

        match (text, vector) {
            (Some(q), Some(vec)) => {
                let body = json!({
                    "queries": [
                        {
                            "rank_by": ["text", "BM25", q],
                            "filters": filters,
                            "top_k": top_k,
                            "include_attributes": include,
                        },
                        {
                            "rank_by": ["vector", "ANN", vec],
                            "filters": filters,
                            "top_k": top_k,
                            "include_attributes": include,
                        }
                    ]
                });
                let Some(bytes) = self.post_query_raw(&namespace, &body).await? else {
                    return Ok(Vec::new());
                };
                let parsed: DemoMultiQueryResponse = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("invalid turbopuffer demo multi_query response: {e}"))?;
                let bm25_rows = parsed
                    .results
                    .first()
                    .map(|r| r.rows.as_slice())
                    .unwrap_or(&[]);
                let ann_rows = parsed
                    .results
                    .get(1)
                    .map(|r| r.rows.as_slice())
                    .unwrap_or(&[]);
                Ok(fuse_demo_hits(bm25_rows, ann_rows))
            }
            (None, Some(vec)) => {
                let body = json!({
                    "rank_by": ["vector", "ANN", vec],
                    "filters": filters,
                    "top_k": top_k,
                    "include_attributes": include,
                });
                let Some(bytes) = self.post_query_raw(&namespace, &body).await? else {
                    return Ok(Vec::new());
                };
                let parsed: DemoSingleQueryResponse = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("invalid turbopuffer demo query response: {e}"))?;
                Ok(fuse_demo_hits(&[], &parsed.rows))
            }
            (Some(q), None) => {
                let body = json!({
                    "rank_by": ["text", "BM25", q],
                    "filters": filters,
                    "top_k": top_k,
                    "include_attributes": include,
                });
                let Some(bytes) = self.post_query_raw(&namespace, &body).await? else {
                    return Ok(Vec::new());
                };
                let parsed: DemoSingleQueryResponse = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("invalid turbopuffer demo query response: {e}"))?;
                Ok(fuse_demo_hits(&parsed.rows, &[]))
            }
            (None, None) => Ok(Vec::new()),
        }
    }

    /// Permanently deletes all homepage demo rows whose 1-hour TTL has elapsed.
    pub(crate) async fn delete_demo_expired(&self, now_ms: i64) -> Result<(), String> {
        let namespace = self.demo_sandbox_namespace();
        let payload = json!({
            "delete_by_filter": ["expires_at", "Lte", now_ms],
        });
        let status = self.post_write(&namespace, &payload).await?;
        if status == reqwest::StatusCode::NOT_FOUND || status.is_success() {
            return Ok(());
        }
        Err(format!("turbopuffer demo expire sweep failed ({status})"))
    }

    pub(crate) async fn delete_demo_session(&self, session_id: &str) -> Result<(), String> {
        let namespace = self.demo_sandbox_namespace();
        let payload = json!({
            "delete_by_filter": ["session_id", "Eq", session_id],
        });
        let status = self.post_write(&namespace, &payload).await?;
        if status == reqwest::StatusCode::NOT_FOUND || status.is_success() {
            return Ok(());
        }
        Err(format!("turbopuffer demo session delete failed ({status})"))
    }

    /// Replaces all Turbopuffer documents for `message_id` (primary message row,
    /// attached images/videos, embed thumbnails, and document chunks) atomically.
    pub(crate) async fn replace_message_docs(
        &self,
        namespace: &str,
        message_id: i64,
        rows: &[SearchRow],
    ) -> Result<(), String> {
        if rows.is_empty() {
            return self.delete_message_docs(namespace, message_id).await;
        }
        let has_vectors = rows.iter().any(|r| r.vector.is_some());
        let mut payload = json!({
            "delete_by_filter": ["message_id", "Eq", message_id],
            "upsert_rows": rows,
            "schema": namespace_schema(),
        });
        if has_vectors {
            payload["distance_metric"] = json!("cosine_distance");
        }

        let status = self.post_write(namespace, &payload).await?;
        if status == reqwest::StatusCode::NOT_FOUND {
            // Brand-new namespace where delete_by_filter returned 404: retry pure upsert.
            let mut create_payload = json!({
                "upsert_rows": rows,
                "schema": namespace_schema(),
            });
            if has_vectors {
                create_payload["distance_metric"] = json!("cosine_distance");
            }
            let retry_status = self.post_write(namespace, &create_payload).await?;
            if !retry_status.is_success() {
                return Err(format!("turbopuffer upsert failed ({retry_status})"));
            }
            return Ok(());
        }
        if !status.is_success() {
            return Err(format!("turbopuffer replace failed ({status})"));
        }
        Ok(())
    }

    /// Deletes every indexed row belonging to `message_id`.
    pub(crate) async fn delete_message_docs(
        &self,
        namespace: &str,
        message_id: i64,
    ) -> Result<(), String> {
        let payload = json!({
            "delete_by_filter": ["message_id", "Eq", message_id],
        });
        let status = self.post_write(namespace, &payload).await?;
        if status == reqwest::StatusCode::NOT_FOUND || status.is_success() {
            return Ok(());
        }
        Err(format!("turbopuffer delete failed ({status})"))
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) async fn delete_namespace(&self, namespace: &str) -> Result<(), String> {
        let url = format!("{}/v2/namespaces/{namespace}", self.base_url);
        let resp = self
            .http
            .delete(&url)
            .bearer_auth(&self.api_key)
            .send()
            .await
            .map_err(|e| format!("turbopuffer delete namespace failed: {e}"))?;
        if resp.status().is_success() || resp.status() == reqwest::StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(format!("turbopuffer delete namespace ({})", resp.status()))
        }
    }

    /// Queries one namespace using hybrid BM25 + ANN (via `multi_query`),
    /// BM25-only, ANN-only, or pure attribute-sorted filter queries.
    pub(crate) async fn query_namespace(
        &self,
        namespace: &str,
        req: &NamespaceQuery<'_>,
    ) -> Result<Vec<RawHit>, String> {
        let text = req.text_query.map(str::trim).filter(|s| !s.is_empty());
        let vector = req.query_vector.filter(|v| !v.is_empty());
        let include = json!([
            "message_id",
            "channel_id",
            "space_id",
            "doc_kind",
            "asset_id",
            "chunk_index",
            "text",
            "created_at"
        ]);
        let candidate_limit = (req.limit * 4).clamp(40, 250);

        match (text, vector) {
            (None, None) => {
                // Filter-only browse (e.g. `from:@jose has:image`): sort directly by timestamp.
                let dir = match req.sort {
                    SortMode::Oldest => "asc",
                    SortMode::Relevant | SortMode::Newest => "desc",
                };
                let body = json!({
                    "rank_by": ["created_at", dir],
                    "filters": req.filters,
                    "top_k": candidate_limit,
                    "include_attributes": include,
                });
                let rows = self.post_single_query(namespace, &body).await?;
                Ok(dedupe_single(rows, MatchSource::Filter))
            }
            (Some(q), Some(vec)) => {
                // Full hybrid search: BM25 keyword leg + multimodal ANN vector leg
                // executed atomically in one `multi_query` request.
                let body = json!({
                    "queries": [
                        {
                            "rank_by": ["text", "BM25", q],
                            "filters": req.filters,
                            "top_k": candidate_limit,
                            "include_attributes": include,
                        },
                        {
                            "rank_by": ["vector", "ANN", vec],
                            "filters": req.filters,
                            "top_k": candidate_limit,
                            "include_attributes": include,
                        }
                    ]
                });
                let legs = self.post_multi_query(namespace, &body).await?;
                let bm25_rows = legs.first().map(|r| r.rows.as_slice()).unwrap_or(&[]);
                let ann_rows = legs.get(1).map(|r| r.rows.as_slice()).unwrap_or(&[]);
                Ok(fuse_hybrid(q, bm25_rows, ann_rows))
            }
            (Some(q), None) => {
                let body = json!({
                    "rank_by": ["text", "BM25", q],
                    "filters": req.filters,
                    "top_k": candidate_limit,
                    "include_attributes": include,
                });
                let rows = self.post_single_query(namespace, &body).await?;
                Ok(dedupe_single(rows, MatchSource::Keyword))
            }
            (None, Some(vec)) => {
                let body = json!({
                    "rank_by": ["vector", "ANN", vec],
                    "filters": req.filters,
                    "top_k": candidate_limit,
                    "include_attributes": include,
                });
                let rows = self.post_single_query(namespace, &body).await?;
                let filtered: Vec<QueryRow> = rows
                    .into_iter()
                    .filter(|r| {
                        let limit =
                            semantic_distance_limit(r.doc_kind.as_deref(), r.text.as_deref());
                        r.dist.is_some_and(|d| d <= limit)
                    })
                    .collect();
                Ok(dedupe_single(filtered, MatchSource::Semantic))
            }
        }
    }

    async fn post_write(
        &self,
        namespace: &str,
        body: &Value,
    ) -> Result<reqwest::StatusCode, String> {
        let url = format!("{}/v2/namespaces/{namespace}", self.base_url);
        let resp = self
            .http
            .post(&url)
            .bearer_auth(&self.api_key)
            .json(body)
            .send()
            .await
            .map_err(|e| format!("turbopuffer write request failed: {e}"))?;
        let status = resp.status();
        if !status.is_success() && status != reqwest::StatusCode::NOT_FOUND {
            let text = resp.text().await.unwrap_or_default();
            tracing::warn!(
                event_name = "turbopuffer_write_error",
                namespace,
                status = status.as_u16(),
                body = %text.chars().take(500).collect::<String>(),
                "turbopuffer write rejected"
            );
        }
        Ok(status)
    }

    async fn post_single_query(
        &self,
        namespace: &str,
        body: &Value,
    ) -> Result<Vec<QueryRow>, String> {
        let bytes = self.post_query_raw(namespace, body).await?;
        let Some(bytes) = bytes else {
            return Ok(Vec::new());
        };
        let parsed: SingleQueryResponse = serde_json::from_slice(&bytes)
            .map_err(|e| format!("invalid turbopuffer query response: {e}"))?;
        Ok(parsed.rows)
    }

    async fn post_multi_query(
        &self,
        namespace: &str,
        body: &Value,
    ) -> Result<Vec<SingleQueryResponse>, String> {
        let bytes = self.post_query_raw(namespace, body).await?;
        let Some(bytes) = bytes else {
            return Ok(Vec::new());
        };
        let parsed: MultiQueryResponse = serde_json::from_slice(&bytes)
            .map_err(|e| format!("invalid turbopuffer multi_query response: {e}"))?;
        Ok(parsed.results)
    }

    async fn post_query_raw(
        &self,
        namespace: &str,
        body: &Value,
    ) -> Result<Option<Vec<u8>>, String> {
        let url = format!("{}/v2/namespaces/{namespace}/query", self.base_url);
        let mut resp = self
            .http
            .post(&url)
            .bearer_auth(&self.api_key)
            .json(body)
            .send()
            .await
            .map_err(|e| format!("turbopuffer query request failed: {e}"))?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            // Unindexed namespace returns 404 — simply means zero hits.
            return Ok(None);
        }
        if !resp.status().is_success() {
            let status = resp.status();
            let err_body = resp.text().await.unwrap_or_default();
            return Err(format!(
                "turbopuffer query failed ({status}): {}",
                err_body.chars().take(300).collect::<String>()
            ));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("turbopuffer response read failed: {e}"))?
        {
            if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
                return Err("turbopuffer response too large".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(Some(bytes))
    }
}

fn default_prefix(environment: &RuntimeEnvironment) -> String {
    match environment
        .get("ENVIRONMENT")
        .map(|v| v.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("production" | "prod") => "caper-prod".into(),
        Some("staging" | "stage") => "caper-staging".into(),
        _ => "caper-dev".into(),
    }
}

fn demo_namespace_schema() -> Value {
    json!({
        "item_id": { "type": "string", "filterable": true },
        "session_id": { "type": "string", "filterable": true },
        "doc_kind": { "type": "string", "filterable": true },
        "expires_at": { "type": "int", "filterable": true },
        "text": {
            "type": "string",
            "full_text_search": {
                "tokenizer": "word_v4",
                "stemming": true,
                "remove_stopwords": true
            }
        }
    })
}

fn fuse_demo_hits(bm25_rows: &[DemoQueryRow], ann_rows: &[DemoQueryRow]) -> Vec<DemoRawHit> {
    let mut best: HashMap<String, DemoRawHit> = HashMap::new();
    for (idx, row) in bm25_rows.iter().enumerate() {
        let Some(item_id) = row.item_id.as_deref() else {
            continue;
        };
        let score = 1.0 / (idx as f64 + 1.0);
        best.entry(item_id.to_owned())
            .and_modify(|h| {
                h.score += score;
            })
            .or_insert_with(|| DemoRawHit {
                item_id: item_id.to_owned(),
                score,
                matched_by: MatchSource::Keyword,
            });
    }
    for row in ann_rows {
        let Some(item_id) = row.item_id.as_deref() else {
            continue;
        };
        let limit = demo_semantic_distance_limit(row.doc_kind.as_deref(), row.text.as_deref());
        let Some(dist) = row.dist.filter(|d| *d <= limit) else {
            continue;
        };
        let sim = (1.0 - dist).max(0.0);
        best.entry(item_id.to_owned())
            .and_modify(|h| {
                h.score += sim;
                h.matched_by = MatchSource::Hybrid;
            })
            .or_insert_with(|| DemoRawHit {
                item_id: item_id.to_owned(),
                score: sim,
                matched_by: MatchSource::Semantic,
            });
    }
    let mut out: Vec<DemoRawHit> = best.into_values().collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out
}

fn namespace_schema() -> Value {
    json!({
        "message_id": { "type": "int", "filterable": true },
        "channel_id": { "type": "int", "filterable": true },
        "space_id": { "type": "int", "filterable": true },
        "author_id": { "type": "int", "filterable": true },
        "author_type": { "type": "string", "filterable": true },
        "doc_kind": { "type": "string", "filterable": true },
        "asset_id": { "type": "string", "filterable": true },
        "chunk_index": { "type": "int", "filterable": false },
        "created_at": { "type": "int", "filterable": true },
        "is_pinned": { "type": "bool", "filterable": true },
        "is_thread": { "type": "bool", "filterable": true },
        "has": { "type": "[]string", "filterable": true },
        "mention_user_ids": { "type": "[]string", "filterable": true },
        "mention_role_ids": { "type": "[]string", "filterable": true },
        "mention_channel_ids": { "type": "[]string", "filterable": true },
        "text": {
            "type": "string",
            "full_text_search": {
                "tokenizer": "word_v4",
                "stemming": true,
                "remove_stopwords": true
            }
        }
    })
}

fn dedupe_single(rows: Vec<QueryRow>, source: MatchSource) -> Vec<RawHit> {
    let mut best: HashMap<i64, RawHit> = HashMap::new();
    for (idx, row) in rows.into_iter().enumerate() {
        let Some(message_id) = row.message_id else {
            continue;
        };
        let score = match source {
            MatchSource::Semantic => (1.0 - row.dist.unwrap_or(1.0)).max(0.0),
            MatchSource::Keyword => row.dist.unwrap_or_else(|| 1.0 / (idx as f64 + 1.0)),
            MatchSource::Filter | MatchSource::Hybrid => 1.0 / (idx as f64 + 1.0),
        };
        let semantic_distance = (source == MatchSource::Semantic)
            .then_some(row.dist)
            .flatten();
        let hit = RawHit {
            message_id,
            channel_id: row.channel_id.unwrap_or_default(),
            doc_kind: row.doc_kind.unwrap_or_else(|| "message".into()),
            asset_id: row.asset_id,
            chunk_index: row.chunk_index,
            text: row.text.unwrap_or_default(),
            created_at: row.created_at.unwrap_or_default(),
            score,
            semantic_distance,
            matched_by: source,
        };
        best.entry(message_id)
            .and_modify(|existing| {
                if hit.score > existing.score {
                    *existing = hit.clone();
                }
            })
            .or_insert(hit);
    }
    let mut out: Vec<RawHit> = best.into_values().collect();
    out.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| b.message_id.cmp(&a.message_id))
    });
    out
}

const STOP_WORDS: &[&str] = &[
    "a", "about", "all", "an", "and", "are", "as", "at", "be", "but", "by", "did", "do", "does",
    "for", "from", "had", "has", "have", "her", "his", "in", "into", "is", "it", "its", "me", "my",
    "not", "of", "on", "or", "our", "out", "so", "some", "that", "the", "their", "them", "they",
    "this", "to", "up", "was", "were", "with", "you", "your",
];

/// Computes how well a BM25 candidate's text actually covers the query's
/// meaningful words. Prevents a 1-word coincidence on a common word (like
/// matching only `"out"` in `"Pass out"` for `"apples sticking their tongue out"`)
/// from beating a genuine photo or multi-word match.
fn bm25_coverage_multiplier(query: &str, text: &str) -> f64 {
    let q_lower = query.trim().trim_matches('"').to_ascii_lowercase();
    if q_lower.is_empty() {
        return 1.0;
    }
    let text_lower = text.to_ascii_lowercase();

    // Exact phrase match gets a clean top-of-list edge.
    if q_lower.len() >= 3 && text_lower.contains(&q_lower) {
        return 1.35;
    }

    let raw_terms: Vec<&str> = q_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 2)
        .collect();
    if raw_terms.is_empty() {
        return 1.0;
    }

    let content_terms: Vec<&str> = raw_terms
        .iter()
        .copied()
        .filter(|t| !STOP_WORDS.contains(t))
        .collect();
    let terms = if content_terms.is_empty() {
        &raw_terms
    } else {
        &content_terms
    };

    let matched = terms
        .iter()
        .filter(|&&term| {
            // Simple stem-friendly prefix check (e.g. "apples" matches "apple").
            let stem = term
                .strip_suffix('s')
                .filter(|s| s.len() >= 3)
                .unwrap_or(term);
            text_lower.contains(term) || text_lower.contains(stem)
        })
        .count();

    if matched == 0 {
        // Matched only a filler/stop word (e.g. "out" in "Pass out").
        return 0.08;
    }
    let coverage = matched as f64 / terms.len() as f64;
    coverage.powf(1.5).clamp(0.12, 1.0)
}

/// Quality-aware Reciprocal Rank Fusion (RRF) across BM25 keyword results and
/// multimodal ANN vector results, deduplicated per `message_id`.
///
/// Exact phrase / full-coverage keyword hits rank first, strong visual/semantic
/// matches rank right beside them proportionally to cosine similarity margin,
/// and weak 1-word BM25 coincidences (like `"out"` in `"Pass out"`) are
/// heavily discounted so they never bury genuine photo/video/text hits.
fn fuse_hybrid(query: &str, bm25_rows: &[QueryRow], ann_rows: &[QueryRow]) -> Vec<RawHit> {
    const K: f64 = 60.0;
    const BM25_WEIGHT: f64 = 1.25;
    const ANN_WEIGHT: f64 = 1.0;

    let mut by_message: HashMap<i64, RawHit> = HashMap::new();
    let mut seen_bm25: HashMap<i64, usize> = HashMap::new();
    for row in bm25_rows {
        let Some(message_id) = row.message_id else {
            continue;
        };
        let rank = seen_bm25.len();
        if seen_bm25.contains_key(&message_id) {
            continue;
        }
        seen_bm25.insert(message_id, rank);
        let row_text = row.text.as_deref().unwrap_or("");
        let cov = bm25_coverage_multiplier(query, row_text);
        let rrf = (BM25_WEIGHT * cov) / (K + rank as f64 + 1.0);
        by_message.insert(
            message_id,
            RawHit {
                message_id,
                channel_id: row.channel_id.unwrap_or_default(),
                doc_kind: row.doc_kind.clone().unwrap_or_else(|| "message".into()),
                asset_id: row.asset_id.clone(),
                chunk_index: row.chunk_index,
                text: row_text.to_owned(),
                created_at: row.created_at.unwrap_or_default(),
                score: rrf,
                semantic_distance: None,
                matched_by: MatchSource::Keyword,
            },
        );
    }

    let mut seen_ann: HashMap<i64, usize> = HashMap::new();
    for row in ann_rows {
        let Some(message_id) = row.message_id else {
            continue;
        };
        let dist = row.dist.unwrap_or(1.0);
        // Require a genuine semantic match unless BM25 already matched the row.
        let already_bm25 = by_message.contains_key(&message_id);
        let max_dist = semantic_distance_limit(row.doc_kind.as_deref(), row.text.as_deref());
        if !already_bm25 && dist > max_dist {
            continue;
        }
        let rank = seen_ann.len();
        if seen_ann.contains_key(&message_id) {
            continue;
        }
        seen_ann.insert(message_id, rank);
        // Scale ANN weight steeply with global cosine margin (0.20..1.50) and
        // keep per-namespace rank decay gentle so cross-space merging compares
        // actual semantic fit rather than letting a weak rank-0 hit in an
        // unrelated space compete with genuine hits.
        let margin = if max_dist > 0.0 {
            ((max_dist - dist) / max_dist).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let rrf = (ANN_WEIGHT * (0.20 + 1.30 * margin)) / (K + 1.0 + (rank as f64) * 0.25);
        let row_kind = row.doc_kind.clone().unwrap_or_else(|| "message".into());
        by_message
            .entry(message_id)
            .and_modify(|existing| {
                existing.score += rrf;
                existing.matched_by = MatchSource::Hybrid;
                existing.semantic_distance = Some(
                    existing
                        .semantic_distance
                        .map_or(dist, |prev| prev.min(dist)),
                );
                // Prefer surfacing a specific image/video/document match if the
                // semantic leg matched a visual attachment.
                if existing.asset_id.is_none() && row.asset_id.is_some() {
                    existing.asset_id = row.asset_id.clone();
                    existing.doc_kind = row_kind.clone();
                    existing.chunk_index = row.chunk_index;
                }
            })
            .or_insert_with(|| RawHit {
                message_id,
                channel_id: row.channel_id.unwrap_or_default(),
                doc_kind: row_kind,
                asset_id: row.asset_id.clone(),
                chunk_index: row.chunk_index,
                text: row.text.clone().unwrap_or_default(),
                created_at: row.created_at.unwrap_or_default(),
                score: rrf,
                semantic_distance: Some(dist),
                matched_by: MatchSource::Semantic,
            });
    }

    let mut out: Vec<RawHit> = by_message.into_values().collect();
    prune_weak_semantic_hits(&mut out);
    out.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| b.message_id.cmp(&a.message_id))
    });
    out
}

fn is_visual_doc_kind(doc_kind: &str) -> bool {
    matches!(doc_kind, "image" | "video" | "embed_image" | "emoji")
}

/// Drops semantic-only hits whose cosine distance trails far behind the best
/// semantic hit in the same modality across all searched namespaces.
/// Keyword, hybrid, and filter hits are never pruned.
pub(crate) fn prune_weak_semantic_hits(hits: &mut Vec<RawHit>) {
    let mut best_visual: Option<f64> = None;
    let mut best_text: Option<f64> = None;
    for hit in hits.iter() {
        let Some(dist) = hit.semantic_distance else {
            continue;
        };
        if !matches!(hit.matched_by, MatchSource::Semantic | MatchSource::Hybrid) {
            continue;
        }
        if is_visual_doc_kind(&hit.doc_kind) {
            best_visual = Some(best_visual.map_or(dist, |b| b.min(dist)));
        } else {
            best_text = Some(best_text.map_or(dist, |b| b.min(dist)));
        }
    }

    hits.retain(|hit| {
        if hit.matched_by != MatchSource::Semantic {
            return true;
        }
        let Some(dist) = hit.semantic_distance else {
            return true;
        };
        if is_visual_doc_kind(&hit.doc_kind) {
            best_visual.is_none_or(|best| dist <= best + VISUAL_SEMANTIC_TOP_MARGIN)
        } else {
            best_text.is_none_or(|best| dist <= best + TEXT_SEMANTIC_TOP_MARGIN)
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, extract::Path, routing::post};
    use std::sync::{Arc, Mutex};

    async fn serve(router: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn hybrid_multi_query_fuses_bm25_and_semantic_image_hits() {
        let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
        let seen_clone = seen.clone();
        let base = serve(Router::new().route(
            "/v2/namespaces/{ns}/query",
            post(move |Path(ns): Path<String>, Json(body): Json<Value>| {
                let seen = seen_clone.clone();
                async move {
                    assert_eq!(ns, "caper-staging-space-7");
                    seen.lock().unwrap().push(body);
                    Json(json!({
                        "results": [
                            {
                                "rows": [
                                    {
                                        "$dist": 12.4,
                                        "message_id": 101,
                                        "channel_id": 10,
                                        "space_id": 7,
                                        "doc_kind": "message",
                                        "text": "spotted a red car outside",
                                        "created_at": 1700000000000_i64
                                    }
                                ]
                            },
                            {
                                "rows": [
                                    {
                                        "$dist": 0.21,
                                        "message_id": 202,
                                        "channel_id": 10,
                                        "space_id": 7,
                                        "doc_kind": "image",
                                        "asset_id": "ast_car",
                                        "text": "IMG_1024.jpg",
                                        "created_at": 1700000005000_i64
                                    },
                                    {
                                        "$dist": 0.41,
                                        "message_id": 250,
                                        "channel_id": 10,
                                        "space_id": 7,
                                        "doc_kind": "message",
                                        "text": "Based",
                                        "created_at": 1700000007000_i64
                                    },
                                    {
                                        "$dist": 0.89,
                                        "message_id": 303,
                                        "channel_id": 10,
                                        "space_id": 7,
                                        "doc_kind": "image",
                                        "asset_id": "ast_cat",
                                        "text": "cat.jpg",
                                        "created_at": 1700000009000_i64
                                    }
                                ]
                            }
                        ]
                    }))
                }
            }),
        ))
        .await;

        let client = TurbopufferClient::new(
            base,
            "tpuf_test".into(),
            "aws-us-east-1".into(),
            "caper-staging".into(),
        );
        let hits = client
            .query_namespace(
                &client.space_namespace(7),
                &NamespaceQuery {
                    text_query: Some("red car"),
                    query_vector: Some(&[0.1, 0.2, 0.3]),
                    filters: json!(["channel_id", "In", [10]]),
                    sort: SortMode::Relevant,
                    limit: 20,
                },
            )
            .await
            .unwrap();

        // Both text hit (101) and strong image hit (202) return; noisy cat photo (0.89) dropped.
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].message_id, 101);
        assert_eq!(hits[1].message_id, 202);
        assert_eq!(hits[1].doc_kind, "image");
        assert_eq!(hits[1].asset_id.as_deref(), Some("ast_car"));
        assert_eq!(hits[1].matched_by, MatchSource::Semantic);
    }

    #[tokio::test]
    async fn replace_retries_clean_upsert_on_new_namespace_404() {
        let calls = Arc::new(Mutex::new(0usize));
        let calls_clone = calls.clone();
        let base = serve(Router::new().route(
            "/v2/namespaces/{ns}",
            post(move |Json(body): Json<Value>| {
                let calls = calls_clone.clone();
                async move {
                    let mut n = calls.lock().unwrap();
                    *n += 1;
                    if *n == 1 {
                        assert!(body.get("delete_by_filter").is_some());
                        (
                            axum::http::StatusCode::NOT_FOUND,
                            Json(json!({"error": "not found"})),
                        )
                    } else {
                        assert!(body.get("delete_by_filter").is_none());
                        assert!(body.get("upsert_rows").is_some());
                        (axum::http::StatusCode::OK, Json(json!({"status": "OK"})))
                    }
                }
            }),
        ))
        .await;

        let client = TurbopufferClient::new(
            base,
            "tpuf_test".into(),
            "aws-us-east-1".into(),
            "caper-staging".into(),
        );
        let row = SearchRow {
            id: "msg:1".into(),
            message_id: 1,
            channel_id: 2,
            space_id: 3,
            author_id: 4,
            author_type: "user".into(),
            doc_kind: "message".into(),
            asset_id: None,
            chunk_index: None,
            created_at: 1000,
            is_pinned: false,
            is_thread: false,
            has: Vec::new(),
            mention_user_ids: Vec::new(),
            mention_role_ids: Vec::new(),
            mention_channel_ids: Vec::new(),
            text: "hello world".into(),
            vector: Some(vec![0.5, 0.5]),
        };
        client
            .replace_message_docs("caper-staging-space-3", 1, &[row])
            .await
            .unwrap();
        assert_eq!(*calls.lock().unwrap(), 2);
    }

    #[test]
    fn strong_photo_hit_outranks_weak_stopword_bm25_hit() {
        let bm25 = vec![
            QueryRow {
                dist: Some(3.2),
                message_id: Some(10),
                channel_id: Some(1),
                doc_kind: Some("message".into()),
                asset_id: None,
                chunk_index: None,
                text: Some("Pass out".into()),
                created_at: Some(100),
            },
            QueryRow {
                dist: Some(2.8),
                message_id: Some(11),
                channel_id: Some(1),
                doc_kind: Some("transcript".into()),
                asset_id: None,
                chunk_index: None,
                text: Some("It takes a few hours from Apple or whatever".into()),
                created_at: Some(200),
            },
        ];
        let ann = vec![QueryRow {
            dist: Some(0.42),
            message_id: Some(20),
            channel_id: Some(2),
            doc_kind: Some("image".into()),
            asset_id: Some("asset_apples".into()),
            chunk_index: None,
            text: Some("pasted-image.avif".into()),
            created_at: Some(300),
        }];
        let hits = fuse_hybrid("apples sticking their tounge out", &bm25, &ann);
        assert_eq!(hits[0].message_id, 20);
        assert_eq!(hits[0].doc_kind, "image");
        // And "Pass out" (matched only stopword "out") ranks strictly below "Apple".
        let pos_apple = hits.iter().position(|h| h.message_id == 11).unwrap();
        let pos_pass_out = hits.iter().position(|h| h.message_id == 10).unwrap();
        assert!(pos_apple < pos_pass_out);
    }

    #[test]
    fn filename_only_message_rows_never_false_match_semantic_queries() {
        assert!(is_media_filename_only("IMG_6517.webp"));
        assert!(is_media_filename_only(
            "Screenshot 2026-10-12 at 1.25.00 PM.png"
        ));
        assert!(!is_media_filename_only("breakfast with friends"));
        assert!(!is_media_filename_only("check out IMG_6517.webp!"));

        // Legacy `doc_kind = "message"` row whose text is just `IMG_6517.webp` must not
        // match semantic query "breakfast", even at dist = 0.29.
        let ann = vec![
            QueryRow {
                dist: Some(0.29),
                message_id: Some(77),
                channel_id: Some(1),
                doc_kind: Some("message".into()),
                asset_id: None,
                chunk_index: None,
                text: Some("IMG_6517.webp".into()),
                created_at: Some(100),
            },
            QueryRow {
                dist: Some(0.45),
                message_id: Some(88),
                channel_id: Some(1),
                doc_kind: Some("image".into()),
                asset_id: Some("ast_waffles".into()),
                chunk_index: None,
                text: Some("IMG_9999.webp".into()),
                created_at: Some(200),
            },
        ];
        let hits = fuse_hybrid("breakfast", &[], &ann);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].message_id, 88);
        assert_eq!(hits[0].doc_kind, "image");
    }

    #[test]
    fn cross_namespace_pruning_drops_weak_visual_and_emoji_noise() {
        // Space 1 has a strong visual match ("screaming" meme at dist = 0.43)
        // plus a second close visual hit (dist = 0.49).
        let space1 = fuse_hybrid(
            "screaming",
            &[],
            &[
                QueryRow {
                    dist: Some(0.43),
                    message_id: Some(1),
                    channel_id: Some(10),
                    doc_kind: Some("image".into()),
                    asset_id: Some("ast_dario".into()),
                    chunk_index: None,
                    text: Some("IMG_9066.avif".into()),
                    created_at: Some(100),
                },
                QueryRow {
                    dist: Some(0.49),
                    message_id: Some(2),
                    channel_id: Some(10),
                    doc_kind: Some("image".into()),
                    asset_id: Some("ast_scream2".into()),
                    chunk_index: None,
                    text: Some("scream.jpg".into()),
                    created_at: Some(101),
                },
            ],
        );
        // Space 2 has an unrelated custom emoji (dist = 0.62, rejected outright)
        // and a borderline unrelated screenshot (dist = 0.54, passes 0.55 alone
        // but trails > 0.09 behind Space 1's 0.43 match).
        let space2 = fuse_hybrid(
            "screaming",
            &[],
            &[
                QueryRow {
                    dist: Some(0.62),
                    message_id: Some(3),
                    channel_id: Some(20),
                    doc_kind: Some("emoji".into()),
                    asset_id: Some("ast_google".into()),
                    chunk_index: None,
                    text: Some(":google:".into()),
                    created_at: Some(200),
                },
                QueryRow {
                    dist: Some(0.54),
                    message_id: Some(4),
                    channel_id: Some(20),
                    doc_kind: Some("image".into()),
                    asset_id: Some("ast_terminal".into()),
                    chunk_index: None,
                    text: Some("image.webp".into()),
                    created_at: Some(201),
                },
            ],
        );
        // Space 2's unrelated emoji at 0.62 was already dropped by MAX_EMOJI_SEMANTIC_DISTANCE.
        assert_eq!(space2.len(), 1);
        assert_eq!(space2[0].message_id, 4);

        // Space 3 has a genuine keyword match that must never be pruned.
        let space3 = fuse_hybrid(
            "screaming",
            &[QueryRow {
                dist: Some(5.0),
                message_id: Some(5),
                channel_id: Some(30),
                doc_kind: Some("message".into()),
                asset_id: None,
                chunk_index: None,
                text: Some("stop screaming please".into()),
                created_at: Some(300),
            }],
            &[],
        );

        let mut merged = Vec::new();
        merged.extend(space1);
        merged.extend(space2);
        merged.extend(space3);
        prune_weak_semantic_hits(&mut merged);

        let ids: Vec<i64> = merged.iter().map(|h| h.message_id).collect();
        assert!(ids.contains(&1));
        assert!(ids.contains(&2));
        assert!(ids.contains(&5));
        assert!(!ids.contains(&3));
        assert!(!ids.contains(&4));
    }
}
