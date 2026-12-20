//! Ephemeral multimodal search sandbox for the public homepage demo.
//!
//! Uses Caper's real multimodal embedder (Gemini Embedding 2) and dedicated
//! Turbopuffer namespace (`{prefix}-demo-sandbox`), isolated per browser
//! `sessionId` and automatically deleted after 1 hour. Strict hardcoded IP and
//! global rate limits keep unauthenticated traffic bounded and abuse-resistant.

use super::{
    Search,
    turbopuffer::{DemoRawHit, DemoSearchRow, MatchSource, demo_semantic_distance_limit},
    worker::normalize_embed_image_for_model,
};
use crate::{ApiError, AppState, auth};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    routing::{delete, post},
};
use base64::Engine;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    net::{IpAddr, Ipv4Addr},
    sync::Mutex,
    time::{Duration, Instant},
};
use tower_http::limit::RequestBodyLimitLayer;

/// Hardcoded 1-hour retention for all homepage demo uploads.
pub(crate) const DEMO_TTL: Duration = Duration::from_secs(60 * 60);
pub(crate) const DEMO_TTL_MS: i64 = 60 * 60 * 1000;
const DEMO_SWEEP_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// Hardcoded rate limits (per network /24 or /56 per hour, plus global caps).
const DEMO_INDEX_PER_IP_HOUR: u32 = 12;
const DEMO_QUERY_PER_IP_HOUR: u32 = 60;
const DEMO_INDEX_GLOBAL_HOUR: u32 = 500;
const DEMO_QUERY_GLOBAL_HOUR: u32 = 3_000;
const DEMO_RATE_WINDOW: Duration = Duration::from_secs(60 * 60);
const DEMO_MAX_RATE_KEYS: usize = 4_096;

/// Hardcoded payload & session caps.
const DEMO_MAX_ITEMS_PER_SESSION: usize = 12;
const DEMO_MAX_SESSIONS_IN_MEMORY: usize = 512;
const DEMO_MAX_MEDIA_BYTES: usize = 1_500_000;
const DEMO_MAX_BODY_BYTES: usize = 2_400_000;
const DEMO_MAX_TEXT_CHARS: usize = 1_000;
const DEMO_MAX_QUERY_CHARS: usize = 200;
const DEMO_QUERY_CACHE_TTL: Duration = Duration::from_secs(120);
const DEMO_QUERY_CACHE_MAX: usize = 256;

#[derive(Default)]
struct RateBucket {
    started: Option<Instant>,
    count: u32,
}

impl RateBucket {
    fn allow(&mut self, now: Instant, window: Duration, limit: u32) -> bool {
        match self.started {
            Some(started) if now.duration_since(started) < window => {
                if self.count >= limit {
                    return false;
                }
                self.count += 1;
                true
            }
            _ => {
                self.started = Some(now);
                self.count = 1;
                true
            }
        }
    }
}

#[derive(Default)]
struct DemoRateLimiter {
    index_by_net: HashMap<String, RateBucket>,
    query_by_net: HashMap<String, RateBucket>,
    index_global: RateBucket,
    query_global: RateBucket,
}

impl DemoRateLimiter {
    fn check_index(&mut self, net_key: &str, now: Instant) -> Result<(), ApiError> {
        prune_rate_map(&mut self.index_by_net, now);
        if !self
            .index_global
            .allow(now, DEMO_RATE_WINDOW, DEMO_INDEX_GLOBAL_HOUR)
        {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "Homepage demo is busy right now. Try again in a few minutes or sign in for unlimited search.",
            ));
        }
        let allowed = self
            .index_by_net
            .entry(net_key.to_owned())
            .or_default()
            .allow(now, DEMO_RATE_WINDOW, DEMO_INDEX_PER_IP_HOUR);
        if !allowed {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "Demo upload limit reached (12/hour). Sign in to search unlimited photos and files.",
            ));
        }
        Ok(())
    }

    fn check_query(&mut self, net_key: &str, now: Instant) -> Result<(), ApiError> {
        prune_rate_map(&mut self.query_by_net, now);
        if !self
            .query_global
            .allow(now, DEMO_RATE_WINDOW, DEMO_QUERY_GLOBAL_HOUR)
        {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "Homepage demo search is busy right now. Try again shortly.",
            ));
        }
        let allowed = self
            .query_by_net
            .entry(net_key.to_owned())
            .or_default()
            .allow(now, DEMO_RATE_WINDOW, DEMO_QUERY_PER_IP_HOUR);
        if !allowed {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "Demo visual search limit reached (60/hour). Sign in for unlimited search.",
            ));
        }
        Ok(())
    }
}

fn prune_rate_map(map: &mut HashMap<String, RateBucket>, now: Instant) {
    if map.len() < DEMO_MAX_RATE_KEYS {
        return;
    }
    map.retain(|_, b| {
        b.started
            .is_some_and(|s| now.duration_since(s) < DEMO_RATE_WINDOW)
    });
    if map.len() >= DEMO_MAX_RATE_KEYS
        && let Some(oldest) = map
            .iter()
            .min_by_key(|(_, b)| b.started)
            .map(|(k, _)| k.clone())
    {
        map.remove(&oldest);
    }
}

#[derive(Clone)]
struct LocalDemoDoc {
    item_id: String,
    doc_kind: String,
    text: String,
    expires_at: i64,
    vector: Option<Vec<f32>>,
}

#[derive(Default)]
struct DemoStoreInner {
    sessions: HashMap<String, Vec<LocalDemoDoc>>,
    query_cache: HashMap<String, (Instant, Vec<f32>)>,
}

impl DemoStoreInner {
    fn prune_expired(&mut self, now_ms: i64, now_inst: Instant) {
        self.sessions.retain(|_, docs| {
            docs.retain(|d| d.expires_at > now_ms);
            !docs.is_empty()
        });
        self.query_cache
            .retain(|_, (at, _)| now_inst.duration_since(*at) < DEMO_QUERY_CACHE_TTL);
    }

    fn insert_batch(
        &mut self,
        session_id: &str,
        item_id: &str,
        new_docs: Vec<LocalDemoDoc>,
        now_ms: i64,
    ) -> Result<(), ApiError> {
        self.prune_expired(now_ms, Instant::now());
        if self.sessions.len() >= DEMO_MAX_SESSIONS_IN_MEMORY
            && !self.sessions.contains_key(session_id)
            && let Some(oldest) = self
                .sessions
                .iter()
                .min_by_key(|(_, docs)| docs.iter().map(|d| d.expires_at).max().unwrap_or(0))
                .map(|(k, _)| k.clone())
        {
            self.sessions.remove(&oldest);
        }
        let docs = self.sessions.entry(session_id.to_owned()).or_default();
        docs.retain(|d| d.item_id != item_id);
        let unique_items: HashSet<&str> = docs.iter().map(|d| d.item_id.as_str()).collect();
        if unique_items.len() >= DEMO_MAX_ITEMS_PER_SESSION {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "Demo session holds up to 12 uploads (auto-deleted after 1 hour). Clear uploads to add more.",
            ));
        }
        docs.extend(new_docs);
        Ok(())
    }

    fn query_local(
        &self,
        session_id: &str,
        now_ms: i64,
        query_text: &str,
        query_vector: Option<&[f32]>,
    ) -> Vec<DemoRawHit> {
        let Some(docs) = self.sessions.get(session_id) else {
            return Vec::new();
        };
        let q_lower = query_text.trim().to_lowercase();
        let mut best: HashMap<String, DemoRawHit> = HashMap::new();
        for doc in docs {
            if doc.expires_at <= now_ms {
                continue;
            }
            let keyword_hit = !q_lower.is_empty() && doc.text.to_lowercase().contains(&q_lower);
            let mut semantic_sim: Option<f64> = None;
            if let (Some(qv), Some(dv)) = (query_vector, doc.vector.as_deref()) {
                let sim = cosine_similarity(qv, dv);
                let dist = (1.0 - sim).clamp(0.0, 2.0);
                let limit = demo_semantic_distance_limit(Some(&doc.doc_kind), Some(&doc.text));
                if dist <= limit {
                    semantic_sim = Some(sim.max(0.0));
                }
            }
            let candidate = match (keyword_hit, semantic_sim) {
                (true, Some(sim)) => Some(DemoRawHit {
                    item_id: doc.item_id.clone(),
                    score: 1.0 + sim,
                    matched_by: MatchSource::Hybrid,
                }),
                (true, None) => Some(DemoRawHit {
                    item_id: doc.item_id.clone(),
                    score: 1.0,
                    matched_by: MatchSource::Keyword,
                }),
                (false, Some(sim)) => Some(DemoRawHit {
                    item_id: doc.item_id.clone(),
                    score: sim,
                    matched_by: MatchSource::Semantic,
                }),
                (false, None) => None,
            };
            if let Some(hit) = candidate {
                best.entry(hit.item_id.clone())
                    .and_modify(|existing| {
                        let merged_source = match (existing.matched_by, hit.matched_by) {
                            (MatchSource::Keyword, MatchSource::Semantic)
                            | (MatchSource::Semantic, MatchSource::Keyword)
                            | (MatchSource::Hybrid, _)
                            | (_, MatchSource::Hybrid) => MatchSource::Hybrid,
                            _ => {
                                if hit.score > existing.score {
                                    hit.matched_by
                                } else {
                                    existing.matched_by
                                }
                            }
                        };
                        if hit.score > existing.score {
                            existing.score = hit.score;
                        }
                        existing.matched_by = merged_source;
                    })
                    .or_insert(hit);
            }
        }
        let mut hits: Vec<DemoRawHit> = best.into_values().collect();
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        hits
    }

    fn get_cached_query_vec(&self, key: &str, now: Instant) -> Option<Vec<f32>> {
        self.query_cache.get(key).and_then(|(at, vec)| {
            (now.duration_since(*at) < DEMO_QUERY_CACHE_TTL).then(|| vec.clone())
        })
    }

    fn put_cached_query_vec(&mut self, key: String, vec: Vec<f32>, now: Instant) {
        if self.query_cache.len() >= DEMO_QUERY_CACHE_MAX {
            self.query_cache
                .retain(|_, (at, _)| now.duration_since(*at) < DEMO_QUERY_CACHE_TTL);
            if self.query_cache.len() >= DEMO_QUERY_CACHE_MAX
                && let Some(oldest) = self
                    .query_cache
                    .iter()
                    .min_by_key(|(_, (at, _))| *at)
                    .map(|(k, _)| k.clone())
            {
                self.query_cache.remove(&oldest);
            }
        }
        self.query_cache.insert(key, (now, vec));
    }
}

#[derive(Default)]
pub(crate) struct DemoSandbox {
    limiter: Mutex<DemoRateLimiter>,
    store: Mutex<DemoStoreInner>,
}

impl DemoSandbox {
    pub(crate) fn spawn_cleanup_task(&self, search: Search) {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(DEMO_SWEEP_INTERVAL);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticker.tick().await;
                let now_ms = Utc::now().timestamp_millis();
                {
                    let mut store = search.demo.store.lock().unwrap_or_else(|e| e.into_inner());
                    store.prune_expired(now_ms, Instant::now());
                }
                if let Some(tpuf) = &search.turbopuffer
                    && let Err(err) = tpuf.delete_demo_expired(now_ms).await
                {
                    tracing::warn!(
                        event_name = "demo_sandbox_sweep_failed",
                        error = %err,
                        "failed to sweep expired homepage demo docs from turbopuffer"
                    );
                }
            }
        });
    }
}

/// Mounted after the app-wide 256 KiB `RequestBodyLimitLayer` so base64-encoded
/// demo photos, voice notes, and PDFs (up to `DEMO_MAX_BODY_BYTES`) aren't rejected
/// with 413. Route layers only, so unmatched paths keep falling through to 404.
pub(crate) fn routes() -> Router<AppState> {
    let index_route = Router::new()
        .route("/api/demo/search/index", post(index_demo_item))
        .route_layer(DefaultBodyLimit::disable())
        .route_layer(RequestBodyLimitLayer::new(DEMO_MAX_BODY_BYTES));
    let small_routes = Router::new()
        .route("/api/demo/search/query", post(query_demo_items))
        .route("/api/demo/search/session", delete(clear_demo_session))
        .route_layer(DefaultBodyLimit::disable())
        .route_layer(RequestBodyLimitLayer::new(64 * 1024));
    index_route.merge(small_routes)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DemoIndexRequest {
    session_id: String,
    id: String,
    kind: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    file_name: Option<String>,
    #[serde(default)]
    content_type: Option<String>,
    #[serde(default)]
    media_base64: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DemoQueryRequest {
    session_id: String,
    query: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DemoClearRequest {
    session_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DemoHitOut {
    id: String,
    score: f64,
    match_source: &'static str,
}

fn caller_network_key(headers: &HeaderMap) -> String {
    let ip = headers
        .get("cf-connecting-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<IpAddr>().ok())
        .or_else(|| {
            headers
                .get("x-forwarded-for")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.split(',').next())
                .and_then(|v| v.trim().parse::<IpAddr>().ok())
        })
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    auth::rate_limit_network(ip).to_string()
}

/// Binds every demo upload, query, and session clear to BOTH the caller's IP network
/// and their browser sessionId so uploads are strictly private to that visitor.
/// Produces a fixed 24-hex-char (96-bit) token so filter keys stay compact.
fn scoped_session_key(net_key: &str, session_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(net_key.as_bytes());
    hasher.update(b"\0");
    hasher.update(session_id.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(24);
    for byte in &digest[..12] {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// Turbopuffer enforces a 64-byte maximum on string document IDs. Browser sessions
/// use 36-char UUIDs plus ~20-char item IDs, which previously exceeded 64 bytes and
/// caused every real browser upsert to fail with HTTP 400. Hash into a fixed 34-byte
/// `d:<32 hex>` ID so every upload is guaranteed to fit cleanly.
fn demo_row_id(scoped_session: &str, item_id: &str, suffix: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(scoped_session.as_bytes());
    hasher.update(b"\0");
    hasher.update(item_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(suffix.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(34);
    out.push_str("d:");
    for byte in &digest[..16] {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn validate_token(
    raw: &str,
    min: usize,
    max: usize,
    err_msg: &'static str,
) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    if trimmed.len() < min
        || trimmed.len() > max
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, err_msg));
    }
    Ok(trimmed.to_owned())
}

fn normalize_demo_doc_kind(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "image" => "image",
        "video" => "video",
        "voice" | "audio" => "transcript",
        "document" | "file" => "document",
        _ => "message",
    }
}

fn allowed_demo_content_type(ct: &str) -> bool {
    let base = ct
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    matches!(
        base.as_str(),
        "image/jpeg"
            | "image/png"
            | "image/webp"
            | "image/gif"
            | "application/pdf"
            | "audio/mpeg"
            | "audio/mp3"
            | "audio/wav"
            | "audio/ogg"
            | "audio/webm"
            | "audio/mp4"
    )
}

async fn index_demo_item(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<DemoIndexRequest>,
) -> Result<Json<Value>, ApiError> {
    let search = state
        .search
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;
    let embedder = search.embedder.as_ref().ok_or_else(|| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "multimodal search unavailable",
        )
    })?;

    let session_id = validate_token(&body.session_id, 8, 64, "invalid sessionId")?;
    let item_id = validate_token(&body.id, 1, 64, "invalid id")?;
    let doc_kind = normalize_demo_doc_kind(&body.kind);
    let clean_text: String = body.text.trim().chars().take(DEMO_MAX_TEXT_CHARS).collect();
    let file_hint: Option<String> = body
        .file_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(160).collect());

    let decoded_media: Option<(Vec<u8>, String)> = match (&body.media_base64, &body.content_type) {
        (Some(b64), Some(ct)) if !b64.trim().is_empty() => {
            if !allowed_demo_content_type(ct) {
                return Err(ApiError::new(
                    StatusCode::BAD_REQUEST,
                    "unsupported file type for demo search",
                ));
            }
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "invalid media encoding"))?;
            if bytes.is_empty() || bytes.len() > DEMO_MAX_MEDIA_BYTES {
                return Err(ApiError::new(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "demo file must be 1.5 MB or smaller",
                ));
            }
            let mime = ct
                .split(';')
                .next()
                .unwrap_or("application/octet-stream")
                .trim()
                .to_ascii_lowercase();
            Some((bytes, mime))
        }
        _ => None,
    };

    if decoded_media.is_none() && clean_text.is_empty() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "message text or media is required",
        ));
    }

    // Hardcoded per-network and global rate limits
    let net_key = caller_network_key(&headers);
    let scoped_session = scoped_session_key(&net_key, &session_id);
    {
        let mut limiter = search
            .demo
            .limiter
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        limiter.check_index(&net_key, Instant::now())?;
    }

    // For voice notes / audio uploads, transcribe spoken words with Caper's AI transcriber
    // so both exact transcript phrases and semantic audio embeddings are searchable.
    let transcript: Option<String> = if doc_kind == "transcript"
        && let (Some(ai), Some((bytes, _mime))) = (state.ai.as_ref(), decoded_media.as_ref())
        && let Ok(speech) = crate::assets::speech_audio(bytes).await
    {
        let (text, _calls) = ai
            .transcribe(
                &speech,
                "flac",
                json!({ "surface": "homepage_demo", "itemId": item_id }),
            )
            .await;
        text.map(|t| {
            t.trim()
                .chars()
                .take(DEMO_MAX_TEXT_CHARS)
                .collect::<String>()
        })
        .filter(|t| !t.is_empty())
    } else {
        None
    };

    let mut text_parts: Vec<&str> = Vec::new();
    if !clean_text.is_empty() {
        text_parts.push(&clean_text);
    }
    if let Some(ref spoken) = transcript {
        text_parts.push(spoken);
    }
    if let Some(ref name) = file_hint {
        text_parts.push(name);
    }
    let combined_text = text_parts.join(" ");

    // Call Caper's real multimodal embedder (Gemini Embedding 2).
    // For images, normalize to JPEG/PNG and embed PURE visual pixels (`hint = None`) —
    // matching `worker.rs` so captions never dilute visual queries like "cowboy hat"
    // or "neck brace". When an image also has a text caption (e.g. "me on smackdown"),
    // also embed the caption into a companion text row so semantic caption queries
    // like "WWE" match too, just like the real app's dual-vector message+image indexing.
    let source = json!({ "surface": "homepage_demo", "doc_kind": doc_kind });
    let mut is_image_upload = false;
    let (vector, calls) = if let Some((bytes, mime)) = decoded_media {
        if mime.starts_with("image/") {
            is_image_upload = true;
            let (embed_bytes, embed_mime) =
                normalize_embed_image_for_model(&item_id, bytes, mime).await;
            embedder
                .embed_media(&embed_bytes, &embed_mime, None, source)
                .await
        } else {
            embedder
                .embed_media(
                    &bytes,
                    &mime,
                    (!combined_text.is_empty()).then_some(combined_text.as_str()),
                    source,
                )
                .await
        }
    } else {
        embedder.embed_text(&combined_text, false, source).await
    };

    let caption_vector = if is_image_upload && !clean_text.is_empty() {
        let (vec, _caption_calls) = embedder
            .embed_text(
                &clean_text,
                false,
                json!({ "surface": "homepage_demo", "doc_kind": "message" }),
            )
            .await;
        vec
    } else {
        None
    };

    let has_vector = vector.is_some() || caption_vector.is_some();
    if !has_vector {
        tracing::warn!(
            event_name = "demo_sandbox_embed_empty",
            doc_kind,
            attempts = calls.len(),
            "homepage demo embedder returned no vector"
        );
    }

    let now_ms = Utc::now().timestamp_millis();
    let expires_at = now_ms + DEMO_TTL_MS;

    let mut local_docs = vec![LocalDemoDoc {
        item_id: item_id.clone(),
        doc_kind: doc_kind.to_owned(),
        text: combined_text.clone(),
        expires_at,
        vector: vector.clone(),
    }];
    if let Some(ref cvec) = caption_vector {
        local_docs.push(LocalDemoDoc {
            item_id: item_id.clone(),
            doc_kind: "message".to_owned(),
            text: clean_text.clone(),
            expires_at,
            vector: Some(cvec.clone()),
        });
    }

    // Store in local 1-hour TTL store (and enforce per-session cap)
    {
        let mut store = search.demo.store.lock().unwrap_or_else(|e| e.into_inner());
        store.insert_batch(&scoped_session, &item_id, local_docs, now_ms)?;
    }

    // Also persist into Turbopuffer's dedicated `{prefix}-demo-sandbox` namespace with 1-hour TTL
    // (skip vectorless rows so the cosine_distance namespace schema stays valid).
    let mut engine = "memory";
    if has_vector && let Some(tpuf) = &search.turbopuffer {
        let mut rows = Vec::new();
        if vector.is_some() {
            rows.push(DemoSearchRow {
                id: demo_row_id(&scoped_session, &item_id, "primary"),
                item_id: item_id.clone(),
                session_id: scoped_session.clone(),
                doc_kind: doc_kind.to_owned(),
                text: combined_text,
                expires_at,
                vector,
            });
        }
        if caption_vector.is_some() {
            rows.push(DemoSearchRow {
                id: demo_row_id(&scoped_session, &item_id, "caption"),
                item_id: item_id.clone(),
                session_id: scoped_session.clone(),
                doc_kind: "message".to_owned(),
                text: clean_text,
                expires_at,
                vector: caption_vector,
            });
        }
        match tpuf.upsert_demo_docs(&rows).await {
            Ok(()) => engine = "turbopuffer",
            Err(err) => {
                tracing::warn!(
                    event_name = "demo_sandbox_turbopuffer_upsert_failed",
                    error = %err,
                    "falling back to in-memory 1h demo store"
                );
            }
        }
    }

    Ok(Json(json!({
        "id": item_id,
        "indexed": has_vector,
        "hasVector": has_vector,
        "engine": engine,
        "transcript": transcript,
        "expiresAt": expires_at,
        "ttlSeconds": DEMO_TTL.as_secs(),
    })))
}

async fn query_demo_items(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<DemoQueryRequest>,
) -> Result<Json<Value>, ApiError> {
    let search = state
        .search
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;
    let embedder = search.embedder.as_ref().ok_or_else(|| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "multimodal search unavailable",
        )
    })?;

    let session_id = validate_token(&body.session_id, 8, 64, "invalid sessionId")?;
    let query_text: String = body
        .query
        .trim()
        .chars()
        .take(DEMO_MAX_QUERY_CHARS)
        .collect();
    if query_text.is_empty() {
        return Ok(Json(json!({ "hits": [], "engine": "none" })));
    }

    let net_key = caller_network_key(&headers);
    let scoped_session = scoped_session_key(&net_key, &session_id);
    {
        let mut limiter = search
            .demo
            .limiter
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        limiter.check_query(&net_key, Instant::now())?;
    }

    let cache_key = query_text.to_lowercase();
    let cached_vec = {
        let store = search.demo.store.lock().unwrap_or_else(|e| e.into_inner());
        store.get_cached_query_vec(&cache_key, Instant::now())
    };
    let query_vec = if let Some(vec) = cached_vec {
        Some(vec)
    } else {
        let (vec, _calls) = embedder
            .embed_text(&query_text, true, json!({ "surface": "homepage_demo" }))
            .await;
        if let Some(ref v) = vec {
            let mut store = search.demo.store.lock().unwrap_or_else(|e| e.into_inner());
            store.put_cached_query_vec(cache_key, v.clone(), Instant::now());
        }
        vec
    };

    let now_ms = Utc::now().timestamp_millis();
    let (raw_hits, engine) = if let Some(tpuf) = &search.turbopuffer {
        match tpuf
            .query_demo_session(
                &scoped_session,
                now_ms,
                Some(&query_text),
                query_vec.as_deref(),
                DEMO_MAX_ITEMS_PER_SESSION,
            )
            .await
        {
            Ok(hits) if !hits.is_empty() => (hits, "turbopuffer"),
            Ok(_) => {
                // If an earlier upsert fell back to memory, still serve matching hits from memory.
                let store = search.demo.store.lock().unwrap_or_else(|e| e.into_inner());
                let local_hits =
                    store.query_local(&scoped_session, now_ms, &query_text, query_vec.as_deref());
                if local_hits.is_empty() {
                    (Vec::new(), "turbopuffer")
                } else {
                    (local_hits, "memory")
                }
            }
            Err(err) => {
                tracing::warn!(
                    event_name = "demo_sandbox_turbopuffer_query_failed",
                    error = %err,
                    "falling back to in-memory 1h demo store"
                );
                let store = search.demo.store.lock().unwrap_or_else(|e| e.into_inner());
                (
                    store.query_local(&scoped_session, now_ms, &query_text, query_vec.as_deref()),
                    "memory",
                )
            }
        }
    } else {
        let store = search.demo.store.lock().unwrap_or_else(|e| e.into_inner());
        (
            store.query_local(&scoped_session, now_ms, &query_text, query_vec.as_deref()),
            "memory",
        )
    };

    let hits: Vec<DemoHitOut> = raw_hits
        .into_iter()
        .map(|h| DemoHitOut {
            id: h.item_id,
            score: h.score,
            match_source: match h.matched_by {
                MatchSource::Keyword => "keyword",
                MatchSource::Semantic => "semantic",
                MatchSource::Hybrid => "hybrid",
                MatchSource::Filter => "filter",
            },
        })
        .collect();

    Ok(Json(json!({
        "hits": hits,
        "engine": engine,
    })))
}

async fn clear_demo_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<DemoClearRequest>,
) -> Result<StatusCode, ApiError> {
    let Some(search) = state.search.as_ref() else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let session_id = validate_token(&body.session_id, 8, 64, "invalid sessionId")?;
    let scoped_session = scoped_session_key(&caller_network_key(&headers), &session_id);
    {
        let mut store = search.demo.store.lock().unwrap_or_else(|e| e.into_inner());
        store.sessions.remove(&scoped_session);
    }
    if let Some(tpuf) = &search.turbopuffer {
        let _ = tpuf.delete_demo_session(&scoped_session).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> f64 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut na = 0.0f64;
    let mut nb = 0.0f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xf = f64::from(x);
        let yf = f64::from(y);
        dot += xf * yf;
        na += xf * xf;
        nb += yf * yf;
    }
    if na <= 0.0 || nb <= 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_hardcoded_ip_index_and_query_rate_limits() {
        let mut limiter = DemoRateLimiter::default();
        let start = Instant::now();
        for _ in 0..DEMO_INDEX_PER_IP_HOUR {
            assert!(limiter.check_index("203.0.113.0/24", start).is_ok());
        }
        assert!(limiter.check_index("203.0.113.0/24", start).is_err());
        // Different network still allowed
        assert!(limiter.check_index("198.51.100.0/24", start).is_ok());
        // Window resets cleanly after 1 hour
        let after_hour = start + DEMO_RATE_WINDOW + Duration::from_secs(1);
        assert!(limiter.check_index("203.0.113.0/24", after_hour).is_ok());
    }

    #[test]
    fn expires_demo_docs_after_one_hour_and_isolates_sessions() {
        let mut store = DemoStoreInner::default();
        let t0 = 1_700_000_000_000i64;
        store
            .insert_batch(
                "sess-alpha-1234",
                "img-1",
                vec![
                    LocalDemoDoc {
                        item_id: "img-1".into(),
                        doc_kind: "image".into(),
                        text: "me on smackdown Valparaiso.webp".into(),
                        expires_at: t0 + DEMO_TTL_MS,
                        vector: Some(vec![1.0, 0.0, 0.0]),
                    },
                    LocalDemoDoc {
                        item_id: "img-1".into(),
                        doc_kind: "message".into(),
                        text: "me on smackdown".into(),
                        expires_at: t0 + DEMO_TTL_MS,
                        vector: Some(vec![0.0, 1.0, 0.0]),
                    },
                ],
                t0,
            )
            .unwrap();

        // Semantic hit on pure visual vector for own session before 1 hour
        let hits = store.query_local(
            "sess-alpha-1234",
            t0 + 1000,
            "cowboy hat",
            Some(&[0.9, 0.43, 0.0]),
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].item_id, "img-1");

        // Semantic hit on companion caption vector (e.g. "WWE" matching "me on smackdown")
        let caption_hits = store.query_local(
            "sess-alpha-1234",
            t0 + 1000,
            "WWE",
            Some(&[0.0, 0.95, 0.31]),
        );
        assert_eq!(caption_hits.len(), 1);
        assert_eq!(caption_hits[0].item_id, "img-1");

        // Another session NEVER sees alpha's upload
        let other_hits =
            store.query_local("sess-beta-9999", t0 + 1000, "ocean", Some(&[1.0, 0.0, 0.0]));
        assert!(other_hits.is_empty());

        // Automatically expired at exactly +1 hour
        let expired_hits = store.query_local(
            "sess-alpha-1234",
            t0 + DEMO_TTL_MS,
            "ocean",
            Some(&[1.0, 0.0, 0.0]),
        );
        assert!(expired_hits.is_empty());

        store.prune_expired(t0 + DEMO_TTL_MS, Instant::now());
        assert!(store.sessions.is_empty());
    }

    #[tokio::test]
    async fn demo_index_route_accepts_bodies_above_default_256k_limit() {
        use axum::body::Body;
        use axum::http::Request;
        use std::sync::Arc;
        use tower::ServiceExt;

        let state = AppState::new(
            crate::Config::test(true),
            Arc::new(crate::Cloudflare::new()),
        );
        let payload = serde_json::to_vec(&json!({
            "sessionId": "test-session-body-limit",
            "id": "large-upload-1",
            "kind": "image",
            "text": "large photo",
            "contentType": "image/jpeg",
            "mediaBase64": "A".repeat(350_000),
        }))
        .unwrap();
        assert!(payload.len() > 256 * 1024);

        let resp = crate::app(state.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/demo/search/index")
                    .header("content-type", "application/json")
                    .header("content-length", payload.len())
                    .body(Body::from(payload))
                    .unwrap(),
            )
            .await
            .unwrap();
        // Without a configured search backend in unit tests we expect 503 — never 413.
        assert_ne!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

        // Over DEMO_MAX_BODY_BYTES is still rejected with 413.
        let oversized = vec![b' '; DEMO_MAX_BODY_BYTES + 1];
        let resp = crate::app(state)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/demo/search/index")
                    .header("content-type", "application/json")
                    .header("content-length", oversized.len())
                    .body(Body::from(oversized))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[test]
    fn binds_demo_sessions_to_caller_ip_network() {
        let a = scoped_session_key("203.0.113.0/24", "550e8400-e29b-41d4-a716-446655440000");
        let b = scoped_session_key("198.51.100.0/24", "550e8400-e29b-41d4-a716-446655440000");
        assert_ne!(a, b);
        assert_eq!(
            a,
            scoped_session_key("203.0.113.0/24", "550e8400-e29b-41d4-a716-446655440000")
        );
        // Turbopuffer rejects string IDs over 64 bytes — verify max-length UUID + item ID fits well under 64 bytes.
        let max_session = "a".repeat(64);
        let max_item = "user-1797726676139-0".repeat(3);
        let scoped = scoped_session_key("2001:db8::/56", &max_session);
        let primary_id = demo_row_id(&scoped, &max_item, "primary");
        let caption_id = demo_row_id(&scoped, &max_item, "caption");
        assert!(primary_id.len() <= 64);
        assert!(caption_id.len() <= 64);
        assert_ne!(primary_id, caption_id);
    }
}
