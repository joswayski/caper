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
    #[sqlx(flatten)]
    last_30_days: Recent,
    updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct Recent {
    #[sqlx(rename = "recent_messages")]
    messages: i64,
    reactions: i64,
    voice_messages: i64,
    voice_minutes: i64,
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
    // Deleted rows, the Caper team account and the retired public demo space
    // are excluded. Voice time in the window counts each stay's overlap with
    // it, open stays up to now.
    sqlx::query_as(
        "WITH sent AS (
             SELECT count(*) AS messages,
                    count(*) FILTER (WHERE m.created_at > now()-interval '30 days') AS recent_messages
             FROM public.messages m
             JOIN public.channels c ON c.id=m.channel_id
             LEFT JOIN public.spaces s ON s.id=c.space_id
             WHERE m.deleted_at IS NULL AND NOT coalesce(s.demo,false)
         )
         SELECT
             (SELECT count(*) FROM public.users WHERE deleted_at IS NULL AND NOT team_account) AS accounts,
             (SELECT count(*) FROM public.spaces WHERE deleted_at IS NULL AND NOT demo) AS spaces,
             (SELECT count(*) FROM public.channels c JOIN public.spaces s ON s.id=c.space_id
              WHERE c.deleted_at IS NULL AND s.deleted_at IS NULL AND NOT s.demo) AS channels,
             sent.messages, sent.recent_messages,
             (SELECT count(*) FROM public.message_reactions
              WHERE deleted_at IS NULL AND created_at > now()-interval '30 days') AS reactions,
             (SELECT count(*) FROM public.assets a JOIN public.messages m ON m.id=a.message_id
              WHERE a.voice AND a.deleted_at IS NULL AND m.deleted_at IS NULL
                AND m.created_at > now()-interval '30 days') AS voice_messages,
             (SELECT coalesce(floor(extract(epoch FROM sum(
                  coalesce(left_at, now()) - greatest(joined_at, now()-interval '30 days')))/60), 0)::int8
              FROM public.voice_sessions
              WHERE left_at IS NULL OR left_at > now()-interval '30 days') AS voice_minutes,
             now() AS updated_at
         FROM sent",
    )
    .fetch_one(pool)
    .await
}

fn unavailable() -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "stats unavailable")
}
