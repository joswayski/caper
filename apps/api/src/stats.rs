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
    /// Separate calls: a channel's voice from the first join until everyone left.
    voice_calls: i64,
    /// Those calls' lengths added up, in whole minutes (not each person's time).
    voice_call_minutes: i64,
    /// The longest single call, in whole minutes.
    longest_voice_call_minutes: i64,
    /// The five most used emoji, most first.
    #[sqlx(skip)]
    top_reactions: Vec<TopReaction>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Clone, Serialize, sqlx::FromRow)]
struct TopReaction {
    emoji: String,
    count: i64,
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

/// Messages that count: not deleted and not in the retired demo space.
macro_rules! live_messages {
    () => {
        "WITH live AS (
             SELECT m.id FROM public.messages m
             JOIN public.channels c ON c.id=m.channel_id
             LEFT JOIN public.spaces s ON s.id=c.space_id
             WHERE m.deleted_at IS NULL AND NOT coalesce(s.demo,false)
         )"
    };
}

async fn query(pool: &PgPool) -> Result<Totals, sqlx::Error> {
    // All time. Deleted rows, the Caper team account and the retired public
    // demo space are excluded; reactions and attachments count only on
    // messages that are. Open voice stays count up to now.
    let mut totals: Totals = sqlx::query_as(concat!(
        live_messages!(),
        ", files AS (
             SELECT count(*) FILTER (WHERE a.voice) AS voice_messages,
                    count(*) FILTER (WHERE NOT a.voice) AS attachments
             FROM public.assets a JOIN live ON live.id=a.message_id
             WHERE a.deleted_at IS NULL AND a.retired_at IS NULL
         ), stays AS (
             -- A stay that starts after every earlier stay in its channel
             -- ended starts a new call.
             SELECT channel_id, joined_at, coalesce(left_at, now()) AS ended,
                    max(coalesce(left_at, now())) OVER (
                        PARTITION BY channel_id ORDER BY joined_at, id
                        ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING) AS previous_end,
                    id
             FROM public.voice_sessions
         ), numbered AS (
             SELECT channel_id, joined_at, ended,
                    count(*) FILTER (WHERE previous_end IS NULL OR joined_at > previous_end)
                        OVER (PARTITION BY channel_id ORDER BY joined_at, id) AS call
             FROM stays
         ), calls AS (
             SELECT count(*) AS voice_calls,
                    coalesce(floor(extract(epoch FROM sum(length))/60), 0)::int8 AS voice_call_minutes,
                    coalesce(floor(extract(epoch FROM max(length))/60), 0)::int8 AS longest_voice_call_minutes
             FROM (SELECT max(ended) - min(joined_at) AS length
                   FROM numbered GROUP BY channel_id, call) each_call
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
             calls.voice_calls, calls.voice_call_minutes, calls.longest_voice_call_minutes,
             now() AS updated_at
         FROM files, calls"
    ))
    .fetch_one(pool)
    .await?;
    totals.top_reactions = sqlx::query_as(concat!(
        live_messages!(),
        " SELECT r.emoji, count(*) AS count
          FROM public.message_reactions r JOIN live ON live.id=r.message_id
          WHERE r.deleted_at IS NULL
          GROUP BY r.emoji ORDER BY count DESC, r.emoji LIMIT 5"
    ))
    .fetch_all(pool)
    .await?;
    Ok(totals)
}

fn unavailable() -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "stats unavailable")
}
