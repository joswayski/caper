//! Hybrid + multimodal message, media, transcript, and document search.
//!
//! Powered by Turbopuffer (sharded per space `{prefix}-space-{id}` + shared
//! `{prefix}-dms`) with Postgres remaining the authoritative source of truth
//! for permissions (`can_view_channel`), soft deletes (`deleted_at IS NULL`),
//! and message hydration. When `TURBOPUFFER_API_KEY` is not set, searches fall
//! back cleanly to Postgres so local development and pre-key rollouts work
//! without configuration.

use crate::{
    ApiError, AppState, RuntimeEnvironment,
    ai::{Ai, Embedder},
    assets::{self, Assets, CdnSigner},
    auth::Principal,
    chat,
};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get},
};
use chrono::{DateTime, Utc};
use futures_util::stream::{self, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Notify;

pub(crate) mod chunker;
pub(crate) mod demo;
pub(crate) mod query;
pub(crate) mod turbopuffer;
pub(crate) mod video;
pub(crate) mod worker;

use query::{
    DidYouMean, FilterExpr, FilterPredicate, ParsedQuery, normalize_author_type, normalize_has,
    parse_date_bound, parse_inline, push_unique,
};
use turbopuffer::{MatchSource, NamespaceQuery, RawHit, SortMode, TurbopufferClient};

const DEFAULT_LIMIT: usize = 25;
const MAX_LIMIT: usize = 50;
const MAX_OFFSET: usize = 500;
const MAX_QUERY_CHARS: usize = 500;
const FANOUT_CONCURRENCY: usize = 16;
const SEARCHES_PER_MINUTE: u32 = 60;
const RATE_WINDOW: Duration = Duration::from_secs(60);
const MAX_RATE_KEYS: usize = 4096;

#[derive(Clone)]
pub(crate) struct Search {
    pool: PgPool,
    turbopuffer: Option<TurbopufferClient>,
    embedder: Option<Embedder>,
    cdn: Option<Arc<CdnSigner>>,
    wake: Arc<Notify>,
    rate: Arc<Mutex<HashMap<i64, (Instant, u32)>>>,
    demo: Arc<demo::DemoSandbox>,
}

impl Search {
    pub(crate) fn from_env(
        pool: Option<&PgPool>,
        environment: &RuntimeEnvironment,
    ) -> Result<Option<Self>, String> {
        let Some(pool) = pool.cloned() else {
            return Ok(None);
        };
        let turbopuffer = TurbopufferClient::from_env(environment)?;
        let embedder = Embedder::from_env(environment)?;
        let cdn = CdnSigner::from_env(environment)?;
        Ok(Some(Self {
            pool,
            turbopuffer,
            embedder,
            cdn,
            wake: Arc::new(Notify::new()),
            rate: Arc::new(Mutex::new(HashMap::new())),
            demo: Arc::new(demo::DemoSandbox::default()),
        }))
    }

    pub(crate) fn spawn_worker_if_enabled(&self, assets: Option<Assets>, ai: Option<Ai>) {
        // Always run the lightweight 1-hour demo expiry sweep when search is active.
        self.demo.spawn_cleanup_task(self.clone());
        let Some(turbopuffer) = self.turbopuffer.clone() else {
            return;
        };
        let http = crate::http_client_builder()
            .timeout(Duration::from_secs(15))
            .user_agent("caper-worker")
            .build()
            .expect("valid search worker HTTP client");
        worker::spawn_worker(worker::WorkerContext {
            pool: self.pool.clone(),
            assets,
            ai,
            embedder: self.embedder.clone(),
            turbopuffer,
            http,
            wake: self.wake.clone(),
        });
    }

    fn allow_search(&self, user_id: i64) -> bool {
        let now = Instant::now();
        let mut map = self.rate.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= MAX_RATE_KEYS && !map.contains_key(&user_id) {
            map.retain(|_, (started, _)| now.duration_since(*started) < RATE_WINDOW);
            if map.len() >= MAX_RATE_KEYS
                && let Some(oldest) = map
                    .iter()
                    .min_by_key(|(_, (started, _))| *started)
                    .map(|(k, _)| *k)
            {
                map.remove(&oldest);
            }
            if map.capacity() > 4 * map.len().max(64) {
                map.shrink_to_fit();
            }
        }
        let entry = map.entry(user_id).or_insert((now, 0));
        if now.duration_since(entry.0) >= RATE_WINDOW {
            *entry = (now, 1);
            return true;
        }
        if entry.1 >= SEARCHES_PER_MINUTE {
            return false;
        }
        entry.1 += 1;
        true
    }
}

pub(crate) fn demo_routes() -> Router<AppState> {
    demo::routes()
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/search", get(search_global))
        .route("/api/search/status", get(search_status))
        .route("/api/emojis/search", get(search_custom_emojis))
        .route(
            "/api/search/history",
            get(list_search_history)
                .post(record_search_history)
                .delete(clear_search_history),
        )
        .route(
            "/api/search/history/{id}",
            delete(delete_search_history_item),
        )
        .route("/api/spaces/{space}/search", get(search_space))
        .route("/api/direct/search", get(search_direct))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct SearchParams {
    #[serde(default)]
    q: String,
    scope: Option<String>,
    space_id: Option<String>,
    /// Optional soft-bias space external ID when searching globally (`scope=all`).
    prefer_space_id: Option<String>,
    /// Optional soft-bias channel/DM external ID when searching globally (`scope=all`).
    prefer_channel_id: Option<String>,
    /// Comma-separated user IDs, `@usernames`, or names (`from:`).
    from: Option<String>,
    /// Comma-separated channel external IDs, `#names`, `dms`, or `@username` (`in:`).
    #[serde(rename = "in")]
    in_channels: Option<String>,
    /// Comma-separated user IDs, `@usernames`, or names (`mentions:`).
    mentions: Option<String>,
    /// Comma-separated content filters (`image,video,audio,voice,file,gif,link,embed,reaction,emoji,pin`).
    has: Option<String>,
    author_type: Option<String>,
    pinned: Option<bool>,
    in_thread: Option<bool>,
    after: Option<String>,
    before: Option<String>,
    sort: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Space,
    Direct,
    All,
}

#[derive(Clone)]
struct AllowedChannel {
    id: i64,
    external_id: String,
    name: String,
    peer_username: Option<String>,
    space_id: Option<i64>,
    space_external_id: Option<String>,
    space_name: Option<String>,
    kind: &'static str,
}

async fn search_status(
    State(state): State<AppState>,
    Extension(_principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let search = state
        .search
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;

    let backfill: Option<(i64, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT last_message_id, completed_at FROM public.search_backfill_state WHERE id = 1",
    )
    .fetch_optional(&search.pool)
    .await
    .unwrap_or(None);

    let pending_jobs: i64 =
        sqlx::query_scalar("SELECT count(*) FROM public.search_jobs WHERE finished_at IS NULL")
            .fetch_one(&search.pool)
            .await
            .unwrap_or(0);

    Ok(Json(json!({
        "engine": if search.turbopuffer.is_some() { "turbopuffer" } else { "postgres_fallback" },
        "region": search.turbopuffer.as_ref().map(|t| t.region()),
        "namespacePrefix": search.turbopuffer.as_ref().map(|t| t.namespace_prefix()),
        "multimodal": search.embedder.is_some(),
        "embedProvider": search.embedder.as_ref().map(|e| e.provider().as_str()),
        "embedModel": search.embedder.as_ref().map(|e| e.primary_model()),
        "embedDimensions": search.embedder.as_ref().map(|e| e.dimensions()),
        "pendingJobs": pending_jobs,
        "backfillCompleted": backfill.and_then(|(_, done)| done).is_some(),
    })))
}

async fn search_space(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    Query(mut params): Query<SearchParams>,
) -> Result<axum::response::Response, ApiError> {
    params.scope = Some("space".into());
    params.space_id = Some(space);
    execute_search(&state, &principal, params).await
}

async fn search_direct(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Query(mut params): Query<SearchParams>,
) -> Result<axum::response::Response, ApiError> {
    params.scope = Some("direct".into());
    execute_search(&state, &principal, params).await
}

async fn search_global(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<SearchParams>,
) -> Result<axum::response::Response, ApiError> {
    execute_search(&state, &principal, params).await
}

async fn execute_search(
    state: &AppState,
    principal: &Principal,
    params: SearchParams,
) -> Result<axum::response::Response, ApiError> {
    let search = state
        .search
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;

    if !search.allow_search(principal.user.id) {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many searches; slow down a little",
        ));
    }

    if params.q.chars().count() > MAX_QUERY_CHARS {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "search query is too long",
        ));
    }

    let scope = match params
        .scope
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some("space") => Scope::Space,
        Some("direct" | "dm" | "dms") => Scope::Direct,
        Some("all" | "global") => Scope::All,
        None if params
            .space_id
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty()) =>
        {
            Scope::Space
        }
        None => Scope::All,
        Some(_) => {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "scope must be space, direct, or all",
            ));
        }
    };

    let limit = params.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let offset = params.offset.unwrap_or(0).min(MAX_OFFSET);

    let mut parsed = parse_inline(&params.q);
    merge_explicit_params(&mut parsed, &params)?;

    if parsed.is_empty() {
        return Ok(empty_response(
            search,
            SortMode::Newest,
            parsed.did_you_mean.as_ref(),
            search.cdn.as_deref(),
        ));
    }

    let sort = match params
        .sort
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("relevant" | "relevance") => SortMode::Relevant,
        Some("newest" | "recent") => SortMode::Newest,
        Some("oldest") => SortMode::Oldest,
        None | Some("") => {
            if parsed.text.trim().is_empty() {
                SortMode::Newest
            } else {
                SortMode::Relevant
            }
        }
        Some(_) => {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "sort must be relevant, newest, or oldest",
            ));
        }
    };

    // 1. Resolve every channel the caller is currently permitted to view.
    //    If the user explicitly typed a DM selector like `in:dms` or `in:@alice`
    //    while scoped to a space, widen to include DMs so the filter works seamlessly.
    let effective_scope = if scope == Scope::Space && parsed.has_dm_in_selector(is_dm_in_selector) {
        Scope::All
    } else {
        scope
    };

    let all_from_selectors = parsed.all_from_selectors();
    let all_mention_selectors = parsed.all_mention_selectors();

    let channels_fut = resolve_allowed_channels(
        &search.pool,
        principal.user.id,
        effective_scope,
        params.space_id.as_deref(),
    );
    let from_fut = async {
        if all_from_selectors.is_empty() {
            Ok(Vec::new())
        } else {
            resolve_users(&search.pool, &all_from_selectors, &principal.user).await
        }
    };
    let mentions_fut = async {
        if all_mention_selectors.is_empty() {
            Ok(Vec::new())
        } else {
            resolve_users(&search.pool, &all_mention_selectors, &principal.user).await
        }
    };
    // Overlap external query embedding with Postgres channel/user resolution
    // so Turbopuffer hybrid search doesn't wait serially on both.
    let embed_fut = async {
        if search.turbopuffer.is_some()
            && !parsed.text.trim().is_empty()
            && let Some(embedder) = &search.embedder
        {
            let (vec, calls) = embedder
                .embed_text(&parsed.text, true, json!({"kind": "search_query"}))
                .await;
            if !calls.is_empty() {
                let pool = search.pool.clone();
                tokio::spawn(async move {
                    assets::record_calls(&pool, None, "embed_query", &calls).await;
                });
            }
            vec
        } else {
            None
        }
    };
    let (resolved, precomputed_query_vector) = tokio::join!(
        async { tokio::try_join!(channels_fut, from_fut, mentions_fut) },
        embed_fut,
    );
    let (channels, resolved_from, resolved_mentions) = resolved?;

    if channels.is_empty() {
        return Ok(empty_response(
            search,
            sort,
            parsed.did_you_mean.as_ref(),
            search.cdn.as_deref(),
        ));
    }

    let channel_map: HashMap<i64, AllowedChannel> =
        channels.iter().map(|c| (c.id, c.clone())).collect();

    // Pre-filter candidate channels only when there is no top-level OR in `filter_expr`
    // that could combine different `in:` branches; otherwise `filter_expr` filters channels directly.
    let top_level_in_safe = !matches!(parsed.filter_expr, Some(FilterExpr::Or(_)));
    let scoped_channels: Vec<AllowedChannel> = if top_level_in_safe
        && (!parsed.in_channels.is_empty() || !parsed.exclude_in_channels.is_empty())
    {
        channels
            .iter()
            .filter(|ch| {
                let inc_ok = parsed.in_channels.is_empty()
                    || parsed
                        .in_channels
                        .iter()
                        .any(|needle| channel_matches_in_selector(ch, needle));
                let exc_ok = !parsed
                    .exclude_in_channels
                    .iter()
                    .any(|needle| channel_matches_in_selector(ch, needle));
                inc_ok && exc_ok
            })
            .cloned()
            .collect()
    } else {
        channels.clone()
    };

    if scoped_channels.is_empty() {
        return Ok(empty_response(
            search,
            sort,
            parsed.did_you_mean.as_ref(),
            search.cdn.as_deref(),
        ));
    }

    // 2. Map `from:` and `mentions:` user tokens to account IDs / external IDs.
    let positive_from_ids: Option<Vec<i64>> = if parsed.from.is_empty() {
        None
    } else {
        Some(
            match_users_for_selectors(&resolved_from, &parsed.from)
                .into_iter()
                .map(|u| u.id)
                .collect(),
        )
    };
    let exclude_from_ids: Option<Vec<i64>> = if parsed.exclude_from.is_empty() {
        None
    } else {
        let ids: Vec<i64> = match_users_for_selectors(&resolved_from, &parsed.exclude_from)
            .into_iter()
            .map(|u| u.id)
            .collect();
        (!ids.is_empty()).then_some(ids)
    };
    let positive_mention_ext_ids: Option<Vec<String>> = if parsed.mentions.is_empty() {
        None
    } else {
        Some(
            match_users_for_selectors(&resolved_mentions, &parsed.mentions)
                .into_iter()
                .map(|u| u.external_id)
                .collect(),
        )
    };

    // Short-circuit only when there is a top-level positive `from:`/`mentions:` with no OR branch
    // and zero matching users exist.
    if top_level_in_safe
        && (positive_from_ids.as_ref().is_some_and(Vec::is_empty)
            || positive_mention_ext_ids.as_ref().is_some_and(Vec::is_empty))
    {
        return Ok(empty_response(
            search,
            sort,
            parsed.did_you_mean.as_ref(),
            search.cdn.as_deref(),
        ));
    }

    // 3. Execute retrieval (Turbopuffer hybrid when configured, else Postgres fallback).
    let fetch_target = if !parsed.has_text_post_filters() {
        limit + offset + 1
    } else {
        ((limit + offset + 1) * 3).min(150)
    };
    let mut raw_hits = if let Some(tpuf) = &search.turbopuffer {
        query_turbopuffer(
            search,
            tpuf,
            &scoped_channels,
            &parsed,
            &resolved_from,
            &resolved_mentions,
            sort,
            fetch_target,
            precomputed_query_vector,
        )
        .await?
    } else {
        query_postgres_fallback(
            &search.pool,
            &scoped_channels,
            &parsed,
            positive_from_ids.as_deref(),
            exclude_from_ids.as_deref(),
            positive_mention_ext_ids.as_deref(),
            sort,
            fetch_target,
        )
        .await?
    };

    // Enforce exact quoted phrases (`"quarterly budget"`), explicit AND terms
    // (`waffles AND bacon`), prefix wildcards (`chees*`), negative text terms
    // (`-waffles`, `-"exact phrase"`), and text OR groups (`waffles OR bacon`).
    if parsed.has_text_post_filters() {
        let exact_phrases: Vec<String> = parsed
            .exact_phrases
            .iter()
            .map(|p| p.to_lowercase())
            .collect();
        let required_terms: Vec<String> = parsed
            .required_terms
            .iter()
            .map(|t| t.to_lowercase())
            .collect();
        let prefix_terms: Vec<String> = parsed
            .prefix_terms
            .iter()
            .map(|p| p.to_lowercase())
            .collect();
        let exclude_terms: Vec<String> = parsed
            .exclude_terms
            .iter()
            .map(|t| t.to_lowercase())
            .collect();
        let text_or_groups: Vec<Vec<(String, bool)>> = parsed
            .text_or_groups
            .iter()
            .map(|group| {
                group
                    .iter()
                    .map(|term| {
                        if let Some(prefix) = term.strip_suffix('*')
                            && prefix.len() >= 2
                        {
                            (prefix.to_lowercase(), true)
                        } else {
                            (term.to_lowercase(), false)
                        }
                    })
                    .collect()
            })
            .collect();
        raw_hits.retain(|hit| {
            let lower = hit.text.to_lowercase();
            let exact_ok = exact_phrases
                .iter()
                .all(|phrase| lower.contains(phrase.as_str()));
            let req_ok = required_terms
                .iter()
                .all(|term| lower.contains(term.as_str()));
            let prefix_ok = prefix_terms
                .iter()
                .all(|prefix| text_has_word_prefix(&lower, prefix));
            let exc_ok = !exclude_terms
                .iter()
                .any(|term| lower.contains(term.as_str()));
            let or_ok = text_or_groups.iter().all(|group| {
                group.iter().any(|(term, is_prefix)| {
                    if *is_prefix {
                        text_has_word_prefix(&lower, term)
                    } else {
                        lower.contains(term.as_str())
                    }
                })
            });
            exact_ok && req_ok && prefix_ok && exc_ok && or_ok
        });
    }

    // Apply soft relevance bias toward the user's current space / channel or DM
    // when searching globally, so local hits float above distant spaces without
    // hiding matches from anywhere else.
    if sort == SortMode::Relevant {
        let prefer_space = params
            .prefer_space_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let prefer_channel = params
            .prefer_channel_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if prefer_space.is_some() || prefer_channel.is_some() {
            apply_context_bias(&mut raw_hits, &channel_map, prefer_space, prefer_channel);
            sort_hits(&mut raw_hits, sort);
        }
    }

    // 4. Paginate & hydrate from Postgres, re-verifying channel access and
    //    `deleted_at IS NULL` so deleted or revoked content can never leak.
    let page_hits: Vec<RawHit> = raw_hits.into_iter().skip(offset).take(limit + 1).collect();
    let has_more = page_hits.len() > limit;
    let page_hits: Vec<RawHit> = page_hits.into_iter().take(limit).collect();

    let results = hydrate_hits(
        &search.pool,
        search.cdn.as_deref(),
        &channel_map,
        &page_hits,
        &parsed.text,
    )
    .await?;

    Ok(crate::pictures::signed_json(
        json!({
            "results": results,
            "hasMore": has_more,
            "nextOffset": if has_more { json!(offset + limit) } else { Value::Null },
            "engine": if search.turbopuffer.is_some() { "turbopuffer" } else { "postgres_fallback" },
            "sort": sort_name(sort),
            "didYouMean": parsed.did_you_mean,
        }),
        search.cdn.as_deref(),
    ))
}

fn empty_response(
    search: &Search,
    sort: SortMode,
    did_you_mean: Option<&DidYouMean>,
    cdn: Option<&crate::assets::CdnSigner>,
) -> axum::response::Response {
    crate::pictures::signed_json(
        json!({
            "results": [],
            "hasMore": false,
            "nextOffset": Value::Null,
            "engine": if search.turbopuffer.is_some() { "turbopuffer" } else { "postgres_fallback" },
            "sort": sort_name(sort),
            "didYouMean": did_you_mean,
        }),
        cdn,
    )
}

fn sort_name(sort: SortMode) -> &'static str {
    match sort {
        SortMode::Relevant => "relevant",
        SortMode::Newest => "newest",
        SortMode::Oldest => "oldest",
    }
}

fn merge_explicit_params(parsed: &mut ParsedQuery, params: &SearchParams) -> Result<(), ApiError> {
    if let Some(from) = &params.from {
        let mut group = Vec::new();
        for item in from.split(',') {
            let cleaned = item.trim().trim_start_matches('@');
            if !cleaned.is_empty() {
                push_unique(&mut parsed.from, cleaned);
                group.push(FilterExpr::Predicate(FilterPredicate::From(
                    cleaned.to_owned(),
                )));
            }
        }
        if group.len() == 1 {
            parsed.push_filter_expr(group.pop().unwrap());
        } else if group.len() > 1 {
            parsed.push_filter_expr(FilterExpr::Or(group));
        }
    }
    if let Some(in_ch) = &params.in_channels {
        let mut group = Vec::new();
        for item in in_ch.split(',') {
            let cleaned = item.trim().trim_start_matches('#');
            if !cleaned.is_empty() {
                push_unique(&mut parsed.in_channels, cleaned);
                group.push(FilterExpr::Predicate(FilterPredicate::InChannel(
                    cleaned.to_owned(),
                )));
            }
        }
        if group.len() == 1 {
            parsed.push_filter_expr(group.pop().unwrap());
        } else if group.len() > 1 {
            parsed.push_filter_expr(FilterExpr::Or(group));
        }
    }
    if let Some(mentions) = &params.mentions {
        let mut group = Vec::new();
        for item in mentions.split(',') {
            let cleaned = item.trim().trim_start_matches('@');
            if !cleaned.is_empty() {
                push_unique(&mut parsed.mentions, cleaned);
                group.push(FilterExpr::Predicate(FilterPredicate::Mentions(
                    cleaned.to_owned(),
                )));
            }
        }
        if group.len() == 1 {
            parsed.push_filter_expr(group.pop().unwrap());
        } else if group.len() > 1 {
            parsed.push_filter_expr(FilterExpr::Or(group));
        }
    }
    if let Some(has) = &params.has {
        for item in has.split(',') {
            if let Some(norm) = normalize_has(item) {
                push_unique(&mut parsed.has, norm);
                parsed
                    .push_filter_expr(FilterExpr::Predicate(FilterPredicate::Has(norm.to_owned())));
            }
        }
    }
    if let Some(at) = &params.author_type {
        let mut group = Vec::new();
        for item in at.split(',') {
            if let Some(norm) = normalize_author_type(item) {
                push_unique(&mut parsed.author_types, norm);
                group.push(FilterExpr::Predicate(FilterPredicate::AuthorType(
                    norm.to_owned(),
                )));
            }
        }
        if group.len() == 1 {
            parsed.push_filter_expr(group.pop().unwrap());
        } else if group.len() > 1 {
            parsed.push_filter_expr(FilterExpr::Or(group));
        }
    }
    if let Some(pinned) = params.pinned {
        parsed.pinned = Some(pinned);
        parsed.push_filter_expr(FilterExpr::Predicate(FilterPredicate::Pinned(pinned)));
    }
    if let Some(in_thread) = params.in_thread {
        parsed.in_thread = Some(in_thread);
        parsed.push_filter_expr(FilterExpr::Predicate(FilterPredicate::InThread(in_thread)));
    }
    if let Some(after) = params
        .after
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let dt = parse_date_bound(after, true).ok_or_else(|| {
            ApiError::new(
                StatusCode::BAD_REQUEST,
                "invalid after date (use YYYY-MM-DD or ISO-8601)",
            )
        })?;
        parsed.after = Some(dt);
        parsed.push_filter_expr(FilterExpr::Predicate(FilterPredicate::After(dt)));
    }
    if let Some(before) = params
        .before
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let dt = parse_date_bound(before, false).ok_or_else(|| {
            ApiError::new(
                StatusCode::BAD_REQUEST,
                "invalid before date (use YYYY-MM-DD or ISO-8601)",
            )
        })?;
        parsed.before = Some(dt);
        parsed.push_filter_expr(FilterExpr::Predicate(FilterPredicate::Before(dt)));
    }
    Ok(())
}

async fn resolve_allowed_channels(
    pool: &PgPool,
    user_id: i64,
    scope: Scope,
    space_external_id: Option<&str>,
) -> Result<Vec<AllowedChannel>, ApiError> {
    let space_fut = async {
        if !matches!(scope, Scope::Space | Scope::All) {
            return Ok(Vec::new());
        }
        let rows: Vec<(i64, String, String, i64, String, String)> = if scope == Scope::Space {
            let space_ext = space_external_id
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "spaceId is required"))?;
            sqlx::query_as(
                "WITH target_spaces AS MATERIALIZED (
                     SELECT s.id, s.external_id, s.name, public.space_permissions(s.id, $2) AS space_bits
                     FROM public.spaces s
                     WHERE s.external_id = $1 AND s.deleted_at IS NULL
                       AND (s.owner_id = $2 OR EXISTS (
                           SELECT 1 FROM public.space_members sm
                           WHERE sm.space_id = s.id AND sm.user_id = $2 AND sm.deleted_at IS NULL
                       ))
                 ), space_channels AS MATERIALIZED (
                     SELECT c.id, c.external_id, c.name, c.private,
                            s.id AS space_id, s.external_id AS space_ext, s.name AS space_name, s.space_bits
                     FROM target_spaces s
                     JOIN public.channels c ON c.space_id = s.id AND c.deleted_at IS NULL
                 ), my_roles AS (
                     SELECT mr.role_id
                     FROM public.space_member_roles mr
                     JOIN target_spaces s ON s.id = mr.space_id
                     JOIN public.space_roles r ON r.id = mr.role_id AND NOT r.everyone AND r.deleted_at IS NULL
                     WHERE mr.user_id = $2 AND mr.deleted_at IS NULL
                 ), everyone_ow AS (
                     SELECT o.channel_id, COALESCE(max(o.allow), 0::bigint) AS allow, COALESCE(max(o.deny), 0::bigint) AS deny
                     FROM public.channel_overwrites o
                     JOIN space_channels c ON c.id = o.channel_id
                     JOIN public.space_roles r ON r.id = o.role_id AND r.everyone AND r.deleted_at IS NULL
                     WHERE o.deleted_at IS NULL
                     GROUP BY o.channel_id
                 ), role_ow AS (
                     SELECT o.channel_id, COALESCE(bit_or(o.allow), 0::bigint) AS allow, COALESCE(bit_or(o.deny), 0::bigint) AS deny
                     FROM public.channel_overwrites o
                     JOIN space_channels c ON c.id = o.channel_id
                     JOIN my_roles mr ON mr.role_id = o.role_id
                     WHERE o.deleted_at IS NULL
                     GROUP BY o.channel_id
                 ), member_ow AS (
                     SELECT o.channel_id, COALESCE(max(o.allow), 0::bigint) AS allow, COALESCE(max(o.deny), 0::bigint) AS deny
                     FROM public.channel_overwrites o
                     JOIN space_channels c ON c.id = o.channel_id
                     WHERE o.user_id = $2 AND o.deleted_at IS NULL
                     GROUP BY o.channel_id
                 ), private_grants AS (
                     SELECT DISTINCT cm.channel_id
                     FROM public.channel_members cm
                     JOIN space_channels c ON c.id = cm.channel_id AND c.private
                     WHERE cm.user_id = $2 AND cm.deleted_at IS NULL
                 )
                 SELECT c.id, c.external_id, c.name, c.space_id, c.space_ext, c.space_name
                 FROM space_channels c
                 LEFT JOIN everyone_ow e ON e.channel_id = c.id
                 LEFT JOIN role_ow ro ON ro.channel_id = c.id
                 LEFT JOIN member_ow mo ON mo.channel_id = c.id
                 LEFT JOIN private_grants pg ON pg.channel_id = c.id
                 WHERE (c.space_bits & 65536::bigint) <> 0
                    OR (((((((((c.space_bits & ~(COALESCE(e.deny, 0::bigint) | CASE WHEN c.private THEN 1::bigint ELSE 0::bigint END))
                                | COALESCE(e.allow, 0::bigint))
                               & ~COALESCE(ro.deny, 0::bigint))
                              | COALESCE(ro.allow, 0::bigint))
                             & ~COALESCE(mo.deny, 0::bigint))
                            | COALESCE(mo.allow, 0::bigint))
                           | CASE WHEN pg.channel_id IS NOT NULL THEN 1::bigint ELSE 0::bigint END) & 1::bigint) <> 0)",
            )
            .bind(space_ext)
            .bind(user_id)
            .fetch_all(pool)
            .await
            .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?
        } else {
            sqlx::query_as(
                "WITH target_spaces AS MATERIALIZED (
                     SELECT s.id, s.external_id, s.name, public.space_permissions(s.id, $1) AS space_bits
                     FROM public.spaces s
                     JOIN public.space_members sm ON sm.space_id = s.id AND sm.user_id = $1 AND sm.deleted_at IS NULL
                     WHERE s.deleted_at IS NULL
                 ), space_channels AS MATERIALIZED (
                     SELECT c.id, c.external_id, c.name, c.private,
                            s.id AS space_id, s.external_id AS space_ext, s.name AS space_name, s.space_bits
                     FROM target_spaces s
                     JOIN public.channels c ON c.space_id = s.id AND c.deleted_at IS NULL
                 ), my_roles AS (
                     SELECT mr.role_id
                     FROM public.space_member_roles mr
                     JOIN target_spaces s ON s.id = mr.space_id
                     JOIN public.space_roles r ON r.id = mr.role_id AND NOT r.everyone AND r.deleted_at IS NULL
                     WHERE mr.user_id = $1 AND mr.deleted_at IS NULL
                 ), everyone_ow AS (
                     SELECT o.channel_id, COALESCE(max(o.allow), 0::bigint) AS allow, COALESCE(max(o.deny), 0::bigint) AS deny
                     FROM public.channel_overwrites o
                     JOIN space_channels c ON c.id = o.channel_id
                     JOIN public.space_roles r ON r.id = o.role_id AND r.everyone AND r.deleted_at IS NULL
                     WHERE o.deleted_at IS NULL
                     GROUP BY o.channel_id
                 ), role_ow AS (
                     SELECT o.channel_id, COALESCE(bit_or(o.allow), 0::bigint) AS allow, COALESCE(bit_or(o.deny), 0::bigint) AS deny
                     FROM public.channel_overwrites o
                     JOIN space_channels c ON c.id = o.channel_id
                     JOIN my_roles mr ON mr.role_id = o.role_id
                     WHERE o.deleted_at IS NULL
                     GROUP BY o.channel_id
                 ), member_ow AS (
                     SELECT o.channel_id, COALESCE(max(o.allow), 0::bigint) AS allow, COALESCE(max(o.deny), 0::bigint) AS deny
                     FROM public.channel_overwrites o
                     JOIN space_channels c ON c.id = o.channel_id
                     WHERE o.user_id = $1 AND o.deleted_at IS NULL
                     GROUP BY o.channel_id
                 ), private_grants AS (
                     SELECT DISTINCT cm.channel_id
                     FROM public.channel_members cm
                     JOIN space_channels c ON c.id = cm.channel_id AND c.private
                     WHERE cm.user_id = $1 AND cm.deleted_at IS NULL
                 )
                 SELECT c.id, c.external_id, c.name, c.space_id, c.space_ext, c.space_name
                 FROM space_channels c
                 LEFT JOIN everyone_ow e ON e.channel_id = c.id
                 LEFT JOIN role_ow ro ON ro.channel_id = c.id
                 LEFT JOIN member_ow mo ON mo.channel_id = c.id
                 LEFT JOIN private_grants pg ON pg.channel_id = c.id
                 WHERE (c.space_bits & 65536::bigint) <> 0
                    OR (((((((((c.space_bits & ~(COALESCE(e.deny, 0::bigint) | CASE WHEN c.private THEN 1::bigint ELSE 0::bigint END))
                                | COALESCE(e.allow, 0::bigint))
                               & ~COALESCE(ro.deny, 0::bigint))
                              | COALESCE(ro.allow, 0::bigint))
                             & ~COALESCE(mo.deny, 0::bigint))
                            | COALESCE(mo.allow, 0::bigint))
                           | CASE WHEN pg.channel_id IS NOT NULL THEN 1::bigint ELSE 0::bigint END) & 1::bigint) <> 0)",
            )
            .bind(user_id)
            .fetch_all(pool)
            .await
            .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?
        };
        Ok::<Vec<AllowedChannel>, ApiError>(
            rows.into_iter()
                .map(
                    |(id, external_id, name, space_id, space_ext, space_name)| AllowedChannel {
                        id,
                        external_id,
                        name,
                        peer_username: None,
                        space_id: Some(space_id),
                        space_external_id: Some(space_ext),
                        space_name: Some(space_name),
                        kind: "space",
                    },
                )
                .collect(),
        )
    };

    let dm_fut = async {
        if !matches!(scope, Scope::Direct | Scope::All) {
            return Ok(Vec::new());
        }
        let dm_rows: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
            "SELECT c.id, c.external_id, COALESCE(other.display_name, other.username, 'Direct message'), other.username
             FROM public.direct_conversations dc
             JOIN public.channels c ON c.id = dc.channel_id AND c.deleted_at IS NULL
             LEFT JOIN public.users other ON other.id = CASE
                 WHEN dc.low_user_id = $1 THEN dc.high_user_id
                 ELSE dc.low_user_id
             END AND other.deleted_at IS NULL
             WHERE dc.low_user_id = $1 OR dc.high_user_id = $1",
        )
        .bind(user_id)
        .fetch_all(pool)
        .await
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;
        Ok::<Vec<AllowedChannel>, ApiError>(
            dm_rows
                .into_iter()
                .map(|(id, external_id, title, peer_username)| AllowedChannel {
                    id,
                    external_id,
                    name: title,
                    peer_username,
                    space_id: None,
                    space_external_id: None,
                    space_name: None,
                    kind: "dm",
                })
                .collect(),
        )
    };

    let group_fut = async {
        if !matches!(scope, Scope::Direct | Scope::All) {
            return Ok(Vec::new());
        }
        let group_rows: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT c.id, c.external_id, COALESCE(public.direct_group_title(c.id, $1), 'Group DM')
             FROM public.direct_group_members m
             JOIN public.channels c ON c.id = m.channel_id AND c.deleted_at IS NULL
             WHERE m.user_id = $1 AND m.deleted_at IS NULL",
        )
        .bind(user_id)
        .fetch_all(pool)
        .await
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;
        Ok::<Vec<AllowedChannel>, ApiError>(
            group_rows
                .into_iter()
                .map(|(id, external_id, title)| AllowedChannel {
                    id,
                    external_id,
                    name: title,
                    peer_username: None,
                    space_id: None,
                    space_external_id: None,
                    space_name: None,
                    kind: "group_dm",
                })
                .collect(),
        )
    };

    let (mut out, dms, groups) = tokio::try_join!(space_fut, dm_fut, group_fut)?;
    out.extend(dms);
    out.extend(groups);
    Ok(out)
}

#[derive(Clone, Debug)]
struct ResolvedUser {
    id: i64,
    external_id: String,
    username: String,
    display_name: Option<String>,
    is_self: bool,
}

async fn resolve_users(
    pool: &PgPool,
    selectors: &[String],
    viewer: &crate::accounts::User,
) -> Result<Vec<ResolvedUser>, ApiError> {
    let mut out = Vec::new();
    let mut lookup: Vec<String> = Vec::new();
    let mut need_self = false;
    for sel in selectors {
        let trimmed = sel.trim().trim_start_matches('@');
        if trimmed.eq_ignore_ascii_case("me") {
            need_self = true;
        } else if !trimmed.is_empty() {
            lookup.push(trimmed.to_owned());
        }
    }
    if need_self {
        out.push(ResolvedUser {
            id: viewer.id,
            external_id: viewer.external_id.clone(),
            username: viewer.username.clone().unwrap_or_default(),
            display_name: viewer.display_name.clone(),
            is_self: true,
        });
    }
    if lookup.is_empty() {
        return Ok(out);
    }

    let lowered: Vec<String> = lookup.iter().map(|s| s.to_lowercase()).collect();
    let rows: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, external_id, username, display_name FROM (
             SELECT id, external_id, username, display_name FROM public.users
             WHERE deleted_at IS NULL AND username = ANY($1)
             UNION
             SELECT id, external_id, username, display_name FROM public.users
             WHERE deleted_at IS NULL AND external_id = ANY($2)
             UNION
             SELECT id, external_id, username, display_name FROM public.users
             WHERE deleted_at IS NULL AND display_name IS NOT NULL AND lower(display_name) = ANY($1)
         ) matched
         LIMIT 100",
    )
    .bind(&lowered)
    .bind(&lookup)
    .fetch_all(pool)
    .await
    .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;
    for (id, external_id, username, display_name) in rows {
        if out.iter().any(|u| u.id == id) {
            continue;
        }
        out.push(ResolvedUser {
            id,
            external_id,
            username,
            display_name,
            is_self: id == viewer.id,
        });
    }
    Ok(out)
}

fn user_matches_selector(user: &ResolvedUser, selector: &str) -> bool {
    let needle = selector.trim().trim_start_matches('@');
    if needle.eq_ignore_ascii_case("me") {
        return user.is_self;
    }
    user.username.eq_ignore_ascii_case(needle)
        || user.external_id == needle
        || user
            .display_name
            .as_deref()
            .is_some_and(|d| d.eq_ignore_ascii_case(needle))
}

fn text_has_word_prefix(haystack_lower: &str, prefix_lower: &str) -> bool {
    haystack_lower
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .any(|word| word.starts_with(prefix_lower))
}

fn match_users_for_selectors(users: &[ResolvedUser], selectors: &[String]) -> Vec<ResolvedUser> {
    users
        .iter()
        .filter(|u| selectors.iter().any(|sel| user_matches_selector(u, sel)))
        .cloned()
        .collect()
}

#[allow(clippy::too_many_arguments)]
async fn query_turbopuffer(
    search: &Search,
    tpuf: &TurbopufferClient,
    channels: &[AllowedChannel],
    parsed: &ParsedQuery,
    resolved_from: &[ResolvedUser],
    resolved_mentions: &[ResolvedUser],
    sort: SortMode,
    target_count: usize,
    query_vector: Option<Vec<f32>>,
) -> Result<Vec<RawHit>, ApiError> {
    // Group channels by Turbopuffer namespace (`space_id` -> space namespace, `None` -> DMs).
    let mut by_namespace: HashMap<String, (Option<i64>, Vec<AllowedChannel>)> = HashMap::new();
    for ch in channels {
        let ns = tpuf.namespace_for_space(ch.space_id);
        by_namespace
            .entry(ns)
            .or_insert_with(|| (ch.space_id, Vec::new()))
            .1
            .push(ch.clone());
    }

    let space_ids: Vec<i64> = if by_namespace.len() > 1 {
        by_namespace.values().filter_map(|(sid, _)| *sid).collect()
    } else {
        Vec::new()
    };
    let active: Vec<i64> = if space_ids.is_empty() {
        Vec::new()
    } else {
        sqlx::query_scalar::<_, i64>(
            "SELECT space_id FROM public.search_space_state
             WHERE space_id = ANY($1) AND doc_count > 0",
        )
        .bind(&space_ids)
        .fetch_all(&search.pool)
        .await
        .unwrap_or_default()
    };

    if !active.is_empty() {
        let active_set: HashSet<i64> = active.into_iter().collect();
        by_namespace.retain(|_, (sid, _)| match sid {
            Some(id) => active_set.contains(id),
            None => true,
        });
    }

    if by_namespace.is_empty() {
        return Ok(Vec::new());
    }

    let text_opt = (!parsed.text.trim().is_empty()).then_some(parsed.text.as_str());
    let vec_slice = query_vector.as_deref();
    let per_ns_limit = target_count.min(100);

    let tasks: Vec<(String, Value)> = by_namespace
        .into_iter()
        .map(|(ns, (_, ns_channels))| {
            let filters = build_tpuf_filters(
                &ns_channels,
                parsed.filter_expr.as_ref(),
                resolved_from,
                resolved_mentions,
            );
            (ns, filters)
        })
        .collect();

    let mut merged: Vec<RawHit> = stream::iter(tasks)
        .map(|(ns, filters)| async move {
            let req = NamespaceQuery {
                text_query: text_opt,
                query_vector: vec_slice,
                filters,
                sort,
                limit: per_ns_limit,
            };
            match tpuf.query_namespace(&ns, &req).await {
                Ok(hits) => hits,
                Err(err) => {
                    tracing::warn!(
                        event_name = "search_namespace_query_failed",
                        namespace = %ns,
                        error = %err,
                        "turbopuffer namespace query failed"
                    );
                    Vec::new()
                }
            }
        })
        .buffer_unordered(FANOUT_CONCURRENCY)
        .flat_map(stream::iter)
        .collect()
        .await;

    turbopuffer::prune_weak_semantic_hits(&mut merged);
    sort_hits(&mut merged, sort);
    Ok(merged)
}

fn build_tpuf_filters(
    channels: &[AllowedChannel],
    filter_expr: Option<&FilterExpr>,
    resolved_from: &[ResolvedUser],
    resolved_mentions: &[ResolvedUser],
) -> Value {
    let channel_ids: Vec<i64> = channels.iter().map(|c| c.id).collect();
    let scope_clause = json!(["channel_id", "In", channel_ids]);
    match filter_expr {
        None => scope_clause,
        Some(expr) => {
            let compiled = compile_tpuf_expr(expr, channels, resolved_from, resolved_mentions);
            json!(["And", [scope_clause, compiled]])
        }
    }
}

fn compile_tpuf_expr(
    expr: &FilterExpr,
    channels: &[AllowedChannel],
    resolved_from: &[ResolvedUser],
    resolved_mentions: &[ResolvedUser],
) -> Value {
    match expr {
        FilterExpr::And(items) => {
            let clauses: Vec<Value> = items
                .iter()
                .map(|i| compile_tpuf_expr(i, channels, resolved_from, resolved_mentions))
                .collect();
            if clauses.len() == 1 {
                clauses.into_iter().next().unwrap()
            } else {
                json!(["And", clauses])
            }
        }
        FilterExpr::Or(items) => {
            let clauses: Vec<Value> = items
                .iter()
                .map(|i| compile_tpuf_expr(i, channels, resolved_from, resolved_mentions))
                .collect();
            if clauses.len() == 1 {
                clauses.into_iter().next().unwrap()
            } else {
                json!(["Or", clauses])
            }
        }
        FilterExpr::Not(inner) => {
            let compiled = compile_tpuf_expr(inner, channels, resolved_from, resolved_mentions);
            json!(["Not", compiled])
        }
        FilterExpr::Predicate(pred) => match pred {
            FilterPredicate::From(selector) => {
                let ids: Vec<i64> = resolved_from
                    .iter()
                    .filter(|u| user_matches_selector(u, selector))
                    .map(|u| u.id)
                    .collect();
                if ids.is_empty() {
                    json!(["author_id", "Eq", -1])
                } else {
                    json!(["author_id", "In", ids])
                }
            }
            FilterPredicate::InChannel(selector) => {
                let ids: Vec<i64> = channels
                    .iter()
                    .filter(|ch| channel_matches_in_selector(ch, selector))
                    .map(|ch| ch.id)
                    .collect();
                if ids.is_empty() {
                    json!(["channel_id", "Eq", -1])
                } else {
                    json!(["channel_id", "In", ids])
                }
            }
            FilterPredicate::Mentions(selector) => {
                let ext_ids: Vec<String> = resolved_mentions
                    .iter()
                    .filter(|u| user_matches_selector(u, selector))
                    .map(|u| u.external_id.clone())
                    .collect();
                if ext_ids.is_empty() {
                    json!(["channel_id", "Eq", -1])
                } else {
                    json!(["mention_user_ids", "ContainsAny", ext_ids])
                }
            }
            FilterPredicate::Has(tag) => json!(["has", "Contains", tag]),
            FilterPredicate::AuthorType(kind) => json!(["author_type", "Eq", kind]),
            FilterPredicate::Pinned(b) => json!(["is_pinned", "Eq", b]),
            FilterPredicate::InThread(b) => json!(["is_thread", "Eq", b]),
            FilterPredicate::After(dt) => json!(["created_at", "Gte", dt.timestamp_millis()]),
            FilterPredicate::Before(dt) => json!(["created_at", "Lte", dt.timestamp_millis()]),
        },
    }
}

fn sort_hits(hits: &mut [RawHit], sort: SortMode) {
    match sort {
        SortMode::Relevant => hits.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| b.created_at.cmp(&a.created_at))
                .then_with(|| b.message_id.cmp(&a.message_id))
        }),
        SortMode::Newest => hits.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| b.message_id.cmp(&a.message_id))
        }),
        SortMode::Oldest => hits.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.message_id.cmp(&b.message_id))
        }),
    }
}

/// Clean Postgres fallback when `TURBOPUFFER_API_KEY` is not configured.
/// Supports every Discord/Slack filter, voice transcripts, attachment filenames,
/// link embeds, permissions, and sorting.
#[allow(clippy::too_many_arguments)]
async fn query_postgres_fallback(
    pool: &PgPool,
    channels: &[AllowedChannel],
    parsed: &ParsedQuery,
    from_user_ids: Option<&[i64]>,
    exclude_from_user_ids: Option<&[i64]>,
    mention_user_ext_ids: Option<&[String]>,
    sort: SortMode,
    limit: usize,
) -> Result<Vec<RawHit>, ApiError> {
    let channel_ids: Vec<i64> = channels.iter().map(|c| c.id).collect();
    let needle = parsed.text.trim();
    let like_pattern = if needle.is_empty()
        || !parsed.text_or_groups.is_empty()
        || !parsed.required_terms.is_empty()
        || !parsed.prefix_terms.is_empty()
        || parsed.exact_phrases.len() > 1
    {
        None
    } else {
        let target = parsed
            .exact_phrases
            .first()
            .map(String::as_str)
            .unwrap_or(needle);
        Some(format!(
            "%{}%",
            target
                .trim_matches('"')
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        ))
    };

    let order_clause = match sort {
        SortMode::Oldest => "m.created_at ASC, m.id ASC",
        SortMode::Relevant | SortMode::Newest => "m.created_at DESC, m.id DESC",
    };

    let sql = format!(
        "SELECT m.id, m.channel_id, COALESCE(c.space_id, 0),
                COALESCE(m.payload->'content'->>'text', ''),
                m.created_at
         FROM public.messages m
         JOIN public.channels c ON c.id = m.channel_id
         WHERE m.channel_id = ANY($1)
           AND m.deleted_at IS NULL
           AND ($2::bigint[] IS NULL OR m.user_id = ANY($2))
           AND ($3::boolean IS NULL OR (jsonb_typeof(m.payload->'pin') = 'object') = $3)
           AND ($4::boolean IS NULL OR (m.thread_root_id IS NOT NULL) = $4)
           AND ($5::timestamptz IS NULL OR m.created_at >= $5)
           AND ($6::timestamptz IS NULL OR m.created_at <= $6)
           AND ($7::text IS NULL OR (
               COALESCE(m.payload->'content'->>'text', '') ILIKE $7 ESCAPE '\\'
               OR COALESCE((m.payload->'content'->'embeds')::text, '') ILIKE $7 ESCAPE '\\'
               OR EXISTS (
                   SELECT 1 FROM public.assets a
                   WHERE a.message_id = m.id AND a.deleted_at IS NULL
                     AND (a.filename ILIKE $7 ESCAPE '\\' OR COALESCE(a.transcript, '') ILIKE $7 ESCAPE '\\')
               )
           ))
           AND ($8::text[] IS NULL OR (
               m.payload->'content'->'mentions' IS NOT NULL AND EXISTS (
                   SELECT 1 FROM unnest($8::text[]) AS uid
                   WHERE m.payload->'content'->'mentions' @> jsonb_build_array(jsonb_build_object('type','user','id',uid))
               )
           ))
           AND ($9::text[] IS NULL OR (
               (NOT ('image' = ANY($9)) OR jsonb_typeof(m.payload->'content'->'gif') = 'object' OR EXISTS (SELECT 1 FROM public.assets a WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.kind = 'image'))
               AND (NOT ('video' = ANY($9)) OR EXISTS (SELECT 1 FROM public.assets a WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.kind = 'video'))
               AND (NOT ('audio' = ANY($9)) OR EXISTS (SELECT 1 FROM public.assets a WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.kind = 'audio'))
               AND (NOT ('voice' = ANY($9)) OR EXISTS (SELECT 1 FROM public.assets a WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.voice))
               AND (NOT ('file' = ANY($9)) OR EXISTS (SELECT 1 FROM public.assets a WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.kind = 'file'))
               AND (NOT ('gif' = ANY($9)) OR jsonb_typeof(m.payload->'content'->'gif') = 'object' OR EXISTS (SELECT 1 FROM public.assets a WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.content_type = 'image/gif'))
               AND (NOT ('embed' = ANY($9)) OR jsonb_array_length(COALESCE(m.payload->'content'->'embeds', '[]'::jsonb)) > 0)
               AND (NOT ('link' = ANY($9)) OR COALESCE(m.payload->'content'->>'text', '') ~ 'https?://')
               AND (NOT ('reaction' = ANY($9)) OR jsonb_array_length(COALESCE(m.payload->'reactions', '[]'::jsonb)) > 0 OR EXISTS (SELECT 1 FROM public.message_reactions r WHERE r.message_id = m.id AND r.deleted_at IS NULL))
               AND (NOT ('emoji' = ANY($9)) OR EXISTS (SELECT 1 FROM public.message_reactions r WHERE r.message_id = m.id AND r.deleted_at IS NULL AND r.emoji LIKE 'custom:%'))
               AND (NOT ('pin' = ANY($9)) OR jsonb_typeof(m.payload->'pin') = 'object')
           ))
           AND ($10::text[] IS NULL OR (
               (CASE WHEN m.user_id IS NOT NULL THEN 'user' ELSE 'guest' END) = ANY($10)
           ))
           AND ($11::bigint[] IS NULL OR m.user_id IS NULL OR NOT (m.user_id = ANY($11)))
           AND ($12::text[] IS NULL OR (
               (NOT ('image' = ANY($12)) OR NOT (jsonb_typeof(m.payload->'content'->'gif') = 'object' OR EXISTS (SELECT 1 FROM public.assets a WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.kind = 'image')))
               AND (NOT ('video' = ANY($12)) OR NOT EXISTS (SELECT 1 FROM public.assets a WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.kind = 'video'))
               AND (NOT ('voice' = ANY($12)) OR NOT EXISTS (SELECT 1 FROM public.assets a WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.voice))
               AND (NOT ('file' = ANY($12)) OR NOT EXISTS (SELECT 1 FROM public.assets a WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.kind = 'file'))
               AND (NOT ('gif' = ANY($12)) OR NOT (jsonb_typeof(m.payload->'content'->'gif') = 'object' OR EXISTS (SELECT 1 FROM public.assets a WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.content_type = 'image/gif')))
               AND (NOT ('emoji' = ANY($12)) OR NOT EXISTS (SELECT 1 FROM public.message_reactions r WHERE r.message_id = m.id AND r.deleted_at IS NULL AND r.emoji LIKE 'custom:%'))
           ))
         ORDER BY {order_clause}
         LIMIT $13"
    );

    let has_opt = (!parsed.has.is_empty()).then_some(parsed.has.as_slice());
    let exclude_has_opt = (!parsed.exclude_has.is_empty()).then_some(parsed.exclude_has.as_slice());
    let author_types_opt =
        (!parsed.author_types.is_empty()).then_some(parsed.author_types.as_slice());

    let rows: Vec<(i64, i64, i64, String, DateTime<Utc>)> =
        sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(&channel_ids)
            .bind(from_user_ids)
            .bind(parsed.pinned)
            .bind(parsed.in_thread)
            .bind(parsed.after)
            .bind(parsed.before)
            .bind(like_pattern.as_deref())
            .bind(mention_user_ext_ids)
            .bind(has_opt)
            .bind(author_types_opt)
            .bind(exclude_from_user_ids)
            .bind(exclude_has_opt)
            .bind(limit as i64)
            .fetch_all(pool)
            .await
            .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;

    Ok(rows
        .into_iter()
        .enumerate()
        .map(
            |(i, (message_id, channel_id, _space_id, text, created_at))| RawHit {
                message_id,
                channel_id,
                doc_kind: "message".into(),
                asset_id: None,
                chunk_index: None,
                text,
                created_at: created_at.timestamp_millis(),
                score: 1.0 / (i as f64 + 1.0),
                semantic_distance: None,
                matched_by: if like_pattern.is_some() {
                    MatchSource::Keyword
                } else {
                    MatchSource::Filter
                },
            },
        )
        .collect())
}

type HydratedRow = (i64, i64, Value, Option<i16>, Option<String>, Option<String>);

async fn hydrate_hits(
    pool: &PgPool,
    cdn: Option<&CdnSigner>,
    channels: &HashMap<i64, AllowedChannel>,
    hits: &[RawHit],
    query_text: &str,
) -> Result<Vec<Value>, ApiError> {
    if hits.is_empty() {
        return Ok(Vec::new());
    }
    let message_ids: Vec<i64> = hits.iter().map(|h| h.message_id).collect();
    let allowed_channel_ids: Vec<i64> = channels.keys().copied().collect();

    let rows: Vec<HydratedRow> = sqlx::query_as(
        "SELECT m.id, m.channel_id, m.payload, u.avatar_id, u.display_name, u.avatar_asset
         FROM public.messages m
         LEFT JOIN public.users u ON u.id = m.user_id AND u.deleted_at IS NULL
         WHERE m.id = ANY($1)
           AND m.channel_id = ANY($2)
           AND m.deleted_at IS NULL",
    )
    .bind(&message_ids)
    .bind(&allowed_channel_ids)
    .fetch_all(pool)
    .await
    .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;

    let mut hydrated: HashMap<i64, (i64, Value)> = HashMap::with_capacity(rows.len());
    for (id, channel_id, payload, avatar_id, display_name, avatar_asset) in rows {
        let mut message = chat::enrich_author(payload, avatar_id, display_name.as_deref());
        if let Some(asset) = avatar_asset
            && let Some(author) = message.get_mut("author").and_then(Value::as_object_mut)
        {
            author.insert("avatarAsset".into(), json!(asset));
        }
        let message = assets::sign_attachments(message, cdn);
        hydrated.insert(id, (channel_id, message));
    }

    let mut out = Vec::with_capacity(hits.len());
    for hit in hits {
        let Some((channel_id, message)) = hydrated.get(&hit.message_id) else {
            // Deleted or revoked since indexing — drop silently.
            continue;
        };
        let Some(ch) = channels.get(channel_id) else {
            continue;
        };
        let snippet_source = if !hit.text.trim().is_empty() {
            hit.text.as_str()
        } else {
            message
                .pointer("/content/text")
                .and_then(Value::as_str)
                .unwrap_or("")
        };
        let snippet = chunker::build_snippet(snippet_source, query_text, 220);
        let match_source = match hit.matched_by {
            MatchSource::Keyword => "keyword",
            MatchSource::Semantic => "semantic",
            MatchSource::Hybrid => "hybrid",
            MatchSource::Filter => "filter",
        };
        let matched_timestamp_seconds = if hit.doc_kind == "video" {
            hit.chunk_index.filter(|&s| s >= 0)
        } else {
            None
        };
        let matched_asset_url = if hit.doc_kind == "emoji" {
            hit.asset_id.as_deref().and_then(|aid| {
                cdn.map(|signer| {
                    signer.attachment_url(&assets::original_key(aid), Utc::now().timestamp())
                })
            })
        } else {
            None
        };
        out.push(json!({
            "message": message,
            "spaceId": ch.space_external_id,
            "spaceName": ch.space_name,
            "channelId": ch.external_id,
            "channelName": ch.name,
            "channelKind": ch.kind,
            "matchKind": hit.doc_kind,
            "matchSource": match_source,
            "matchedAssetId": hit.asset_id,
            "matchedAssetUrl": matched_asset_url,
            "matchedTimestampSeconds": matched_timestamp_seconds,
            "snippet": snippet,
            "score": hit.score,
        }));
    }
    Ok(out)
}

const MAX_HISTORY_ITEMS: i64 = 12;
const MAX_STORED_HISTORY_PER_USER: i64 = 30;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct HistoryListParams {
    space_id: Option<String>,
    scope: Option<String>,
    limit: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordHistoryBody {
    scope: Option<String>,
    space_id: Option<String>,
    #[serde(default)]
    query: String,
    #[serde(default)]
    filters: Value,
    sort: Option<String>,
}

type HistoryRow = (
    i64,
    String,
    Option<String>,
    String,
    Value,
    String,
    DateTime<Utc>,
);

fn normalize_history_scope(raw: Option<&str>) -> &'static str {
    match raw.map(str::trim).unwrap_or("space") {
        "all" | "global" => "all",
        "direct" | "dm" | "dms" => "direct",
        _ => "space",
    }
}

fn normalize_history_sort(raw: Option<&str>) -> &'static str {
    match raw.map(str::trim).unwrap_or("relevant") {
        "newest" => "newest",
        "oldest" => "oldest",
        _ => "relevant",
    }
}

fn normalize_history_filters(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                let keep = match &v {
                    Value::Null => false,
                    Value::String(s) => !s.trim().is_empty(),
                    Value::Array(a) => !a.is_empty(),
                    _ => true,
                };
                if keep {
                    out.insert(k, v);
                }
            }
            Value::Object(out)
        }
        _ => json!({}),
    }
}

async fn resolve_member_space_id(
    pool: &PgPool,
    user_id: i64,
    space_ext_id: Option<&str>,
) -> Result<Option<i64>, ApiError> {
    let Some(ext) = space_ext_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let id: Option<i64> = sqlx::query_scalar(
        "SELECT s.id
         FROM public.spaces s
         JOIN public.space_members sm ON sm.space_id = s.id AND sm.user_id = $2
          AND sm.deleted_at IS NULL
         WHERE s.external_id = $1 AND s.deleted_at IS NULL",
    )
    .bind(ext)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;
    Ok(id)
}

async fn list_search_history(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<HistoryListParams>,
) -> Result<Json<Value>, ApiError> {
    let search = state
        .search
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;
    let limit = params.limit.unwrap_or(MAX_HISTORY_ITEMS).clamp(1, 25);
    let space_id =
        resolve_member_space_id(&search.pool, principal.user.id, params.space_id.as_deref())
            .await?;
    let scope_filter = params
        .scope
        .as_deref()
        .map(|s| normalize_history_scope(Some(s)));

    let rows: Vec<HistoryRow> = if let Some(sid) = space_id {
        sqlx::query_as(
            "SELECT h.id, h.scope, s.external_id, h.query_text, h.filters, h.sort, h.last_used_at
             FROM public.search_history h
             LEFT JOIN public.spaces s ON s.id = h.space_id AND s.deleted_at IS NULL
             WHERE h.user_id = $1
               AND h.deleted_at IS NULL
               AND (h.space_id = $2 OR h.space_id IS NULL)
             ORDER BY (h.space_id = $2) DESC, h.last_used_at DESC, h.id DESC
             LIMIT $3",
        )
        .bind(principal.user.id)
        .bind(sid)
        .bind(limit)
        .fetch_all(&search.pool)
        .await
    } else if let Some(scope) = scope_filter {
        sqlx::query_as(
            "SELECT h.id, h.scope, s.external_id, h.query_text, h.filters, h.sort, h.last_used_at
             FROM public.search_history h
             LEFT JOIN public.spaces s ON s.id = h.space_id AND s.deleted_at IS NULL
             WHERE h.user_id = $1
               AND h.deleted_at IS NULL
               AND h.scope = $2
             ORDER BY h.last_used_at DESC, h.id DESC
             LIMIT $3",
        )
        .bind(principal.user.id)
        .bind(scope)
        .bind(limit)
        .fetch_all(&search.pool)
        .await
    } else {
        sqlx::query_as(
            "SELECT h.id, h.scope, s.external_id, h.query_text, h.filters, h.sort, h.last_used_at
             FROM public.search_history h
             LEFT JOIN public.spaces s ON s.id = h.space_id AND s.deleted_at IS NULL
             WHERE h.user_id = $1
               AND h.deleted_at IS NULL
             ORDER BY h.last_used_at DESC, h.id DESC
             LIMIT $2",
        )
        .bind(principal.user.id)
        .bind(limit)
        .fetch_all(&search.pool)
        .await
    }
    .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;

    let items: Vec<Value> = rows
        .into_iter()
        .map(
            |(id, scope, space_ext, query, filters, sort, last_used_at)| {
                json!({
                    "id": id.to_string(),
                    "scope": scope,
                    "spaceId": space_ext,
                    "query": query,
                    "filters": filters,
                    "sort": sort,
                    "lastUsedAt": last_used_at.to_rfc3339(),
                })
            },
        )
        .collect();

    Ok(Json(json!({ "items": items })))
}

async fn record_search_history(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<RecordHistoryBody>,
) -> Result<Json<Value>, ApiError> {
    let search = state
        .search
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;
    let query = body.query.trim().to_owned();
    if query.chars().count() > MAX_QUERY_CHARS {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "search query is too long",
        ));
    }
    let filters = normalize_history_filters(body.filters);
    let has_filters = filters.as_object().is_some_and(|m| !m.is_empty());
    if query.is_empty() && !has_filters {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "enter a search query or filter",
        ));
    }
    let scope = normalize_history_scope(body.scope.as_deref());
    let sort = normalize_history_sort(body.sort.as_deref());
    let space_id = if scope == "space" {
        resolve_member_space_id(&search.pool, principal.user.id, body.space_id.as_deref()).await?
    } else {
        None
    };

    let existing: Option<i64> = sqlx::query_scalar(
        "SELECT id
         FROM public.search_history
         WHERE user_id = $1
           AND deleted_at IS NULL
           AND scope = $2
           AND space_id IS NOT DISTINCT FROM $3
           AND lower(query_text) = lower($4)
           AND filters = $5
         ORDER BY last_used_at DESC
         LIMIT 1",
    )
    .bind(principal.user.id)
    .bind(scope)
    .bind(space_id)
    .bind(&query)
    .bind(&filters)
    .fetch_optional(&search.pool)
    .await
    .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;

    let (id, last_used_at): (i64, DateTime<Utc>) = if let Some(existing_id) = existing {
        sqlx::query_as(
            "UPDATE public.search_history
             SET query_text = $2, sort = $3, last_used_at = now()
             WHERE id = $1
             RETURNING id, last_used_at",
        )
        .bind(existing_id)
        .bind(&query)
        .bind(sort)
        .fetch_one(&search.pool)
        .await
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?
    } else {
        let inserted: (i64, DateTime<Utc>) = sqlx::query_as(
            "INSERT INTO public.search_history (user_id, space_id, scope, query_text, filters, sort)
             VALUES ($1, $2, $3, $4, $5, $6)
             RETURNING id, last_used_at",
        )
        .bind(principal.user.id)
        .bind(space_id)
        .bind(scope)
        .bind(&query)
        .bind(&filters)
        .bind(sort)
        .fetch_one(&search.pool)
        .await
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;

        // Soft-archive entries beyond the newest 30 per account.
        let _ = sqlx::query(
            "UPDATE public.search_history
             SET deleted_at = now()
             WHERE user_id = $1
               AND deleted_at IS NULL
               AND id NOT IN (
                   SELECT id FROM public.search_history
                   WHERE user_id = $1 AND deleted_at IS NULL
                   ORDER BY last_used_at DESC, id DESC
                   LIMIT $2
               )",
        )
        .bind(principal.user.id)
        .bind(MAX_STORED_HISTORY_PER_USER)
        .execute(&search.pool)
        .await;

        inserted
    };

    Ok(Json(json!({
        "id": id.to_string(),
        "scope": scope,
        "spaceId": if space_id.is_some() { body.space_id } else { None },
        "query": query,
        "filters": filters,
        "sort": sort,
        "lastUsedAt": last_used_at.to_rfc3339(),
    })))
}

async fn delete_search_history_item(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id_raw): Path<String>,
) -> Result<StatusCode, ApiError> {
    let search = state
        .search
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;
    let id: i64 = id_raw
        .parse()
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "invalid history id"))?;
    sqlx::query(
        "UPDATE public.search_history
         SET deleted_at = now()
         WHERE id = $1 AND user_id = $2 AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(principal.user.id)
    .execute(&search.pool)
    .await
    .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn clear_search_history(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<HistoryListParams>,
) -> Result<StatusCode, ApiError> {
    let search = state
        .search
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;
    let space_id =
        resolve_member_space_id(&search.pool, principal.user.id, params.space_id.as_deref())
            .await?;
    if let Some(sid) = space_id {
        sqlx::query(
            "UPDATE public.search_history
             SET deleted_at = now()
             WHERE user_id = $1 AND space_id = $2 AND deleted_at IS NULL",
        )
        .bind(principal.user.id)
        .bind(sid)
        .execute(&search.pool)
        .await
    } else {
        sqlx::query(
            "UPDATE public.search_history
             SET deleted_at = now()
             WHERE user_id = $1 AND deleted_at IS NULL",
        )
        .bind(principal.user.id)
        .execute(&search.pool)
        .await
    }
    .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;
    Ok(StatusCode::NO_CONTENT)
}

fn is_dm_in_selector(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.starts_with('@')
        || trimmed.eq_ignore_ascii_case("dm")
        || trimmed.eq_ignore_ascii_case("dms")
        || trimmed.eq_ignore_ascii_case("direct")
        || trimmed.eq_ignore_ascii_case("directs")
}

fn channel_matches_in_selector(ch: &AllowedChannel, raw_needle: &str) -> bool {
    let trimmed = raw_needle.trim();
    if trimmed.is_empty() {
        return false;
    }
    let is_dm = ch.kind == "dm" || ch.kind == "group_dm";
    if trimmed.eq_ignore_ascii_case("dm")
        || trimmed.eq_ignore_ascii_case("dms")
        || trimmed.eq_ignore_ascii_case("direct")
        || trimmed.eq_ignore_ascii_case("directs")
    {
        return is_dm;
    }
    if let Some(handle) = trimmed.strip_prefix('@') {
        if !is_dm || handle.is_empty() {
            return false;
        }
        return ch
            .peer_username
            .as_deref()
            .is_some_and(|u| u.eq_ignore_ascii_case(handle))
            || ch.name.eq_ignore_ascii_case(handle);
    }
    let clean = trimmed.trim_start_matches('#');
    ch.external_id.eq_ignore_ascii_case(clean)
        || ch.name.eq_ignore_ascii_case(clean)
        || ch
            .peer_username
            .as_deref()
            .is_some_and(|u| u.eq_ignore_ascii_case(clean))
}

fn apply_context_bias(
    hits: &mut [RawHit],
    channels: &HashMap<i64, AllowedChannel>,
    prefer_space_id: Option<&str>,
    prefer_channel_id: Option<&str>,
) {
    for hit in hits.iter_mut() {
        let Some(ch) = channels.get(&hit.channel_id) else {
            continue;
        };
        if let Some(pref_space) = prefer_space_id
            && ch
                .space_external_id
                .as_deref()
                .is_some_and(|sid| sid == pref_space)
        {
            hit.score *= 1.12;
        }
        if let Some(pref_channel) = prefer_channel_id
            && ch.external_id == pref_channel
        {
            hit.score *= 1.06;
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct EmojiSearchParams {
    #[serde(default)]
    q: String,
    space_id: Option<String>,
    limit: Option<usize>,
}

type EmojiCandidateRow = (String, String, String, Option<Vec<f32>>);

/// Semantic + shortcode search across all custom emojis usable by the caller.
/// Powers natural-language emoji picker lookup (e.g. "screaming", "sad frog").
async fn search_custom_emojis(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Query(params): Query<EmojiSearchParams>,
) -> Result<Json<Value>, ApiError> {
    let search = state
        .search
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;

    if !search.allow_search(principal.user.id) {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many searches; slow down a little",
        ));
    }

    let q = params.q.trim();
    if q.is_empty() {
        return Ok(Json(json!({ "items": [] })));
    }
    if q.chars().count() > 120 {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "search query is too long",
        ));
    }

    let limit = params.limit.unwrap_or(24).clamp(1, 60);
    let preferred_space = params
        .space_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    // Overlap candidate fetch with query embedding (when query length >= 2),
    // skip transferring ~3 MB of unused embedding arrays otherwise, and record
    // telemetry asynchronously so the HTTP response never waits on it.
    let need_embeddings = q.chars().count() >= 2 && search.embedder.is_some();
    let candidates_fut = sqlx::query_as::<_, EmojiCandidateRow>(
        "SELECT e.external_id, s.external_id, e.name,
                CASE WHEN $3 THEN e.search_embedding END
         FROM public.space_emojis e
         JOIN public.spaces s ON s.id = e.space_id AND s.deleted_at IS NULL AND NOT s.demo
         JOIN public.space_members sm ON sm.space_id = s.id AND sm.user_id = $1 AND sm.deleted_at IS NULL
         WHERE e.deleted_at IS NULL
           AND (s.emoji_sharing OR ($2::text IS NOT NULL AND s.external_id = $2))
         ORDER BY e.id ASC
         LIMIT 1000",
    )
    .bind(principal.user.id)
    .bind(preferred_space)
    .bind(need_embeddings)
    .fetch_all(&search.pool);
    let embed_fut = async {
        if need_embeddings && let Some(embedder) = &search.embedder {
            let (vec, calls) = embedder
                .embed_text(q, true, json!({"kind": "emoji_search"}))
                .await;
            if !calls.is_empty() {
                let pool = search.pool.clone();
                tokio::spawn(async move {
                    assets::record_calls(&pool, None, "embed_emoji_query", &calls).await;
                });
            }
            vec
        } else {
            None
        }
    };
    let (candidates_res, query_vec) = tokio::join!(candidates_fut, embed_fut);
    let candidates = candidates_res
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "search unavailable"))?;

    if candidates.is_empty() {
        return Ok(Json(json!({ "items": [] })));
    }

    let has_any_embeddings = candidates.iter().any(|(_, _, _, emb)| emb.is_some());
    let query_vec = if has_any_embeddings { query_vec } else { None };

    let scored = rank_custom_emojis(q, candidates, query_vec.as_deref(), preferred_space, limit);

    let items: Vec<Value> = scored
        .into_iter()
        .map(|(score, id, space_id, name, match_source)| {
            json!({
                "id": id,
                "spaceId": space_id,
                "name": name,
                "score": score,
                "matchSource": match_source,
            })
        })
        .collect();

    Ok(Json(json!({ "items": items })))
}

/// Cross-modal text-to-image cosine similarities on 128px emojis commonly land
/// in `0.28..0.48` for genuine visual matches while unrelated emojis sit lower.
/// Pairing a `0.28` floor with a relative margin below the best visual hit
/// preserves recall on descriptive queries (e.g. `"gray cat"`) without flooding
/// results when a strong visual match exists.
const MIN_EMOJI_SIMILARITY: f64 = 0.28;
const EMOJI_SEMANTIC_TOP_MARGIN: f64 = 0.15;

fn rank_custom_emojis(
    q: &str,
    candidates: Vec<EmojiCandidateRow>,
    query_vec: Option<&[f32]>,
    preferred_space: Option<&str>,
    limit: usize,
) -> Vec<(f64, String, String, String, &'static str)> {
    let needle = q.to_ascii_lowercase().replace(['_', '-'], " ");
    let query_tokens: Vec<&str> = needle.split_whitespace().filter(|t| t.len() >= 2).collect();

    let with_sim: Vec<(String, String, String, Option<f64>)> = candidates
        .into_iter()
        .map(|(id, space_ext, name, emb)| {
            let sim = query_vec
                .zip(emb.as_deref())
                .map(|(a, b)| cosine_similarity(a, b));
            (id, space_ext, name, sim)
        })
        .collect();

    let best_sim = with_sim
        .iter()
        .filter_map(|(_, _, _, sim)| *sim)
        .fold(0.0_f64, f64::max);
    let min_sim = MIN_EMOJI_SIMILARITY.max(best_sim - EMOJI_SEMANTIC_TOP_MARGIN);

    let mut scored: Vec<(f64, String, String, String, &'static str)> = Vec::new();
    for (id, space_ext, name, raw_sim) in with_sim {
        let norm_name = name.to_ascii_lowercase().replace(['_', '-'], " ");
        let lex = if norm_name == needle || name.eq_ignore_ascii_case(q) {
            Some(1.0)
        } else if norm_name.starts_with(&needle) {
            Some(0.9)
        } else if norm_name.contains(&needle) {
            Some(0.8)
        } else if query_tokens.len() >= 2 && query_tokens.iter().all(|t| norm_name.contains(t)) {
            Some(0.75)
        } else {
            None
        };

        let sem = raw_sim.filter(|&sim| sim >= min_sim);

        let (mut score, source) = match (lex, sem) {
            (Some(l), Some(s)) => (l + s * 0.5, "hybrid"),
            (Some(l), None) => (l, "keyword"),
            (None, Some(s)) => (s, "semantic"),
            (None, None) => continue,
        };

        if preferred_space.is_some_and(|pref| pref == space_ext) {
            score *= 1.08;
        }
        scored.push((score, id, space_ext, name, source));
    }

    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.3.cmp(&b.3)));
    scored.truncate(limit);
    scored
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> f64 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0_f64;
    let mut na = 0.0_f64;
    let mut nb = 0.0_f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xf = f64::from(x);
        let yf = f64::from(y);
        dot += xf * yf;
        na += xf * xf;
        nb += yf * yf;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom == 0.0 { 0.0 } else { dot / denom }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_channels() -> Vec<AllowedChannel> {
        vec![
            AllowedChannel {
                id: 1,
                external_id: "ch_gen".into(),
                name: "general".into(),
                peer_username: None,
                space_id: Some(10),
                space_external_id: Some("sp_a".into()),
                space_name: Some("Alpha".into()),
                kind: "space",
            },
            AllowedChannel {
                id: 2,
                external_id: "dm_alice".into(),
                name: "Alice Smith".into(),
                peer_username: Some("alice".into()),
                space_id: None,
                space_external_id: None,
                space_name: None,
                kind: "dm",
            },
            AllowedChannel {
                id: 3,
                external_id: "dm_group".into(),
                name: "Weekend crew".into(),
                peer_username: None,
                space_id: None,
                space_external_id: None,
                space_name: None,
                kind: "group_dm",
            },
        ]
    }

    #[test]
    fn in_selector_matches_space_channels_and_dms() {
        let chs = sample_channels();
        assert!(channel_matches_in_selector(&chs[0], "#general"));
        assert!(!channel_matches_in_selector(&chs[0], "dms"));
        assert!(channel_matches_in_selector(&chs[1], "dms"));
        assert!(channel_matches_in_selector(&chs[2], "dms"));
        assert!(channel_matches_in_selector(&chs[1], "@alice"));
        assert!(!channel_matches_in_selector(&chs[0], "@alice"));
        assert!(channel_matches_in_selector(&chs[1], "Alice Smith"));
        assert!(channel_matches_in_selector(&chs[2], "Weekend crew"));
    }

    #[test]
    fn context_bias_boosts_current_space_and_channel() {
        let chs = sample_channels();
        let map: HashMap<i64, AllowedChannel> = chs.into_iter().map(|c| (c.id, c)).collect();
        let mut hits = vec![
            RawHit {
                message_id: 1,
                channel_id: 2,
                doc_kind: "message".into(),
                asset_id: None,
                chunk_index: None,
                text: "other".into(),
                created_at: 100,
                score: 1.0,
                semantic_distance: None,
                matched_by: MatchSource::Keyword,
            },
            RawHit {
                message_id: 2,
                channel_id: 1,
                doc_kind: "message".into(),
                asset_id: None,
                chunk_index: None,
                text: "local".into(),
                created_at: 90,
                score: 0.9,
                semantic_distance: None,
                matched_by: MatchSource::Keyword,
            },
        ];
        apply_context_bias(&mut hits, &map, Some("sp_a"), Some("ch_gen"));
        sort_hits(&mut hits, SortMode::Relevant);
        assert_eq!(hits[0].message_id, 2);
        assert!(hits[0].score > hits[1].score);
    }

    #[test]
    fn cosine_similarity_handles_orthogonal_and_identical_vectors() {
        assert!((cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!(cosine_similarity(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
    }

    #[test]
    fn custom_emoji_ranking_matches_visual_hits_and_suppresses_weak_noise() {
        let unit = |x: f32| vec![x, (1.0 - x * x).sqrt()];
        let q_vec = vec![1.0_f32, 0.0];

        // Moderate visual match (0.32) passes the 0.28 floor while unrelated 0.18 is dropped.
        let hits = rank_custom_emojis(
            "gray cat",
            vec![
                (
                    "e1".into(),
                    "sp1".into(),
                    "smokey_caviar".into(),
                    Some(unit(0.32)),
                ),
                (
                    "e2".into(),
                    "sp1".into(),
                    "party_parrot".into(),
                    Some(unit(0.18)),
                ),
            ],
            Some(&q_vec),
            None,
            10,
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].1, "e1");
        assert_eq!(hits[0].4, "semantic");

        // When a strong visual hit (0.55) exists, the 0.15 top margin filters out 0.31 noise.
        let tight = rank_custom_emojis(
            "cat",
            vec![
                (
                    "e1".into(),
                    "sp1".into(),
                    "gray_kitty".into(),
                    Some(unit(0.55)),
                ),
                (
                    "e2".into(),
                    "sp1".into(),
                    "smokey_caviar".into(),
                    Some(unit(0.45)),
                ),
                (
                    "e3".into(),
                    "sp1".into(),
                    "vague_blob".into(),
                    Some(unit(0.31)),
                ),
            ],
            Some(&q_vec),
            None,
            10,
        );
        assert_eq!(tight.len(), 2);
        assert_eq!(tight[0].1, "e1");
        assert_eq!(tight[1].1, "e2");

        // Multi-word out-of-order lexical query still matches shortcode tokens.
        let lex = rank_custom_emojis(
            "caviar smokey",
            vec![("e1".into(), "sp1".into(), "smokey_caviar".into(), None)],
            None,
            None,
            10,
        );
        assert_eq!(lex.len(), 1);
        assert_eq!(lex[0].4, "keyword");
    }
}
