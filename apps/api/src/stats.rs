//! Public aggregate totals for caper.chat/stats. Counts only: never names,
//! spaces or anything that identifies a person. One query per hour per
//! process, whatever the traffic.
use crate::{ApiError, AppState};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Serialize;
use sqlx::PgPool;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const CACHE_TTL: Duration = Duration::from_secs(60 * 60);
const RETRY_AFTER: Duration = Duration::from_secs(60);

#[derive(Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct Totals {
    accounts: i64,
    spaces: i64,
    channels: i64,
    messages: i64,
    reactions: i64,
    /// Recorded voice messages, a subset of messages.
    voice_messages: i64,
    /// Other files on messages: photos, videos, audio and documents.
    attachments: i64,
    voice_minutes: i64,
    updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Default)]
pub(super) struct Stats {
    /// The last totals, and when to query again.
    cache: Mutex<(Option<Totals>, Option<Instant>)>,
}

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/stats", get(stats))
}

async fn stats(State(state): State<AppState>) -> Result<Response, ApiError> {
    let pool = state.database.as_ref().ok_or_else(unavailable)?;
    // Concurrent misses share one query. A failed refresh keeps serving the
    // last totals and retries a minute later.
    let mut cache = state.stats.cache.lock().await;
    let (totals, refresh_after) = &mut *cache;
    if refresh_after.is_none_or(|at| Instant::now() >= at) {
        match query(pool).await {
            Ok(fresh) => {
                *totals = Some(fresh);
                *refresh_after = Some(Instant::now() + CACHE_TTL);
            }
            Err(_) => {
                tracing::warn!("stats query failed");
                *refresh_after = Some(Instant::now() + RETRY_AFTER);
            }
        }
    }
    let totals = totals.as_ref().ok_or_else(unavailable)?;
    let mut response = Json(totals.clone()).into_response();
    response.headers_mut().insert(
        "cache-control",
        HeaderValue::from_static("public, max-age=300"),
    );
    Ok(response)
}

async fn query(pool: &PgPool) -> Result<Totals, sqlx::Error> {
    // All time. Deleted rows, the Caper team account and the retired public
    // demo space are excluded; reactions and attachments count only on
    // messages that are. Open voice stays count up to now.
    sqlx::query_as(
        "WITH live AS (
             SELECT m.id FROM public.messages m
             JOIN public.channels c ON c.id=m.channel_id
             LEFT JOIN public.spaces s ON s.id=c.space_id
             WHERE m.deleted_at IS NULL AND NOT coalesce(s.demo,false)
         ), files AS (
             SELECT count(*) FILTER (WHERE a.voice) AS voice_messages,
                    count(*) FILTER (WHERE NOT a.voice) AS attachments
             FROM public.assets a JOIN live ON live.id=a.message_id
             WHERE a.deleted_at IS NULL
         )
         SELECT
             (SELECT count(*) FROM public.users WHERE deleted_at IS NULL AND NOT team_account) AS accounts,
             (SELECT count(*) FROM public.spaces WHERE deleted_at IS NULL AND NOT demo) AS spaces,
             (SELECT count(*) FROM public.channels c JOIN public.spaces s ON s.id=c.space_id
              WHERE c.deleted_at IS NULL AND s.deleted_at IS NULL AND NOT s.demo) AS channels,
             (SELECT count(*) FROM live) AS messages,
             (SELECT count(*) FROM public.message_reactions r JOIN live ON live.id=r.message_id
              WHERE r.deleted_at IS NULL) AS reactions,
             files.voice_messages, files.attachments,
             (SELECT coalesce(floor(extract(epoch FROM sum(coalesce(left_at, now()) - joined_at))/60), 0)::int8
              FROM public.voice_sessions) AS voice_minutes,
             now() AS updated_at
         FROM files",
    )
    .fetch_one(pool)
    .await
}

fn unavailable() -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "stats unavailable")
}
