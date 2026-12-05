//! Public aggregate totals for caper.chat/stats, plus loader caper squish
//! tracking (aggregate by client and per-account when signed in).
//! Counts only on `/api/stats`: never names, spaces or anything that identifies
//! a person. One query per hour per process, whatever the traffic.
use crate::{ApiError, AppState, auth};
use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr},
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

const CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const RETRY_AFTER: Duration = Duration::from_secs(60);

const MAX_SQUISHES_PER_BATCH: u32 = 200;
const MAX_FLINGS_PER_BATCH: u32 = 200;
const SQUISH_WINDOW: Duration = Duration::from_secs(60);
const SQUISH_REQUESTS_PER_MINUTE: u32 = 30;
const SQUISH_EVENTS_PER_MINUTE: u32 = 600;
const MAX_RATE_LIMIT_KEYS: usize = 4096;
/// Countries on the /stats squish leaderboard.
const TOP_COUNTRIES: i64 = 10;

#[derive(Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct Totals {
    accounts: i64,
    spaces: i64,
    channels: i64,
    messages: i64,
    reactions: i64,
    /// Reactions with a space's custom emoji, a subset of reactions.
    custom_reactions: i64,
    /// Custom emoji spaces have added (not removed).
    custom_emojis: i64,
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
    /// Screen shares started in calls.
    screen_shares: i64,
    /// Those shares' lengths added up, in whole minutes.
    screen_share_minutes: i64,
    /// Everyone's time watching shares, in whole minutes.
    screen_watch_minutes: i64,
    /// The longest single share, in whole minutes.
    longest_screen_share_minutes: i64,
    /// Caper squishes from known countries (the same squishes the country
    /// list adds up); squishes without a country aren't shown for now.
    caper_squishes: i64,
    /// Fast flings that made the Caper dizzy across all clients.
    caper_flings: i64,
    /// Triggered Caper emotions across all clients, most frequent first.
    #[sqlx(skip)]
    caper_moods: Vec<CaperMoodCount>,
    /// Countries with the most Caper squishes, most first.
    #[sqlx(skip)]
    caper_countries: Vec<CaperCountryCount>,
    /// The five most used standard emoji, most first. Custom emoji are only
    /// counted: their names and images belong to their spaces.
    #[sqlx(skip)]
    top_reactions: Vec<TopReaction>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Clone, Serialize, sqlx::FromRow)]
struct TopReaction {
    emoji: String,
    count: i64,
}

#[derive(Clone, Serialize, sqlx::FromRow)]
struct CaperCountryCount {
    /// ISO 3166-1 alpha-2, as Cloudflare reports it.
    country: String,
    squishes: i64,
}

#[derive(Clone, Serialize, sqlx::FromRow)]
struct CaperMoodCount {
    mood: String,
    count: i64,
}

const ALLOWED_MOODS: [&str; 13] = [
    "happy",
    "giggle",
    "surprised",
    "shy",
    "blep",
    "love",
    "smug",
    "starry",
    "sleepy",
    "yay",
    "wink",
    "cool",
    "dizzy",
];

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum SquishClient {
    Ios,
    Android,
    Macos,
    Windows,
    Linux,
    #[default]
    Web,
}

impl SquishClient {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ios => "ios",
            Self::Android => "android",
            Self::Macos => "macos",
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Web => "web",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SquishInput {
    #[serde(default)]
    squishes: u32,
    #[serde(default)]
    flings: u32,
    #[serde(default)]
    client: SquishClient,
    #[serde(default)]
    moods: HashMap<String, u32>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, sqlx::FromRow, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct AccountSquishes {
    squishes: i64,
    flings: i64,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum RateKey {
    User(i64),
    Network(IpAddr),
}

#[derive(Clone, Copy, Debug)]
struct RateBucket {
    window_start: Instant,
    requests: u32,
    events: u32,
}

#[derive(Default)]
struct SquishLimiter {
    buckets: HashMap<RateKey, RateBucket>,
}

impl SquishLimiter {
    fn check(&mut self, key: RateKey, events: u32, now: Instant) -> Result<(), ApiError> {
        if self.buckets.len() >= MAX_RATE_LIMIT_KEYS && !self.buckets.contains_key(&key) {
            self.buckets
                .retain(|_, bucket| now.duration_since(bucket.window_start) < SQUISH_WINDOW);
            if self.buckets.len() >= MAX_RATE_LIMIT_KEYS
                && let Some(oldest) = self
                    .buckets
                    .iter()
                    .min_by_key(|(_, bucket)| bucket.window_start)
                    .map(|(k, _)| *k)
            {
                self.buckets.remove(&oldest);
            }
        }
        let bucket = self.buckets.entry(key).or_insert(RateBucket {
            window_start: now,
            requests: 0,
            events: 0,
        });
        if now.duration_since(bucket.window_start) >= SQUISH_WINDOW {
            bucket.window_start = now;
            bucket.requests = 0;
            bucket.events = 0;
        }
        if bucket.requests.saturating_add(1) > SQUISH_REQUESTS_PER_MINUTE
            || bucket.events.saturating_add(events) > SQUISH_EVENTS_PER_MINUTE
        {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "too many squishes",
            ));
        }
        bucket.requests += 1;
        bucket.events += events;
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Stats {
    /// The last totals, and when to query again.
    cache: Mutex<(Option<Totals>, Option<Instant>)>,
    /// Per-account or per-network sliding-window rate limit for squish batches.
    squish_limiter: Mutex<SquishLimiter>,
}

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/stats", get(stats))
        .route("/api/squishes", get(squish_country).post(record_squishes))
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

#[derive(Serialize)]
struct SquishCountry {
    country: Option<String>,
}

/// The country this caller's squishes count toward, so the stats page can
/// bump that row live. Not cached: it differs per caller.
async fn squish_country(headers: HeaderMap) -> Json<SquishCountry> {
    Json(SquishCountry {
        country: crate::request_country(&headers),
    })
}

#[derive(Debug, PartialEq, Eq)]
struct ValidatedSquishInput {
    squishes: i64,
    flings: i64,
    moods: Vec<(&'static str, i64)>,
}

fn validate_squish_input(input: &SquishInput) -> Result<ValidatedSquishInput, ApiError> {
    if input.squishes == 0 && input.flings == 0 {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "at least one squish or fling is required",
        ));
    }
    if input.squishes > MAX_SQUISHES_PER_BATCH || input.flings > MAX_FLINGS_PER_BATCH {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "squish batch too large",
        ));
    }
    let mut moods = Vec::new();
    if input.moods.is_empty() {
        let dizzy = input.flings.min(MAX_SQUISHES_PER_BATCH);
        let non_dizzy = input.squishes.saturating_sub(dizzy);
        if dizzy > 0 {
            moods.push(("dizzy", i64::from(dizzy)));
        }
        if non_dizzy > 0 {
            moods.push(("happy", i64::from(non_dizzy)));
        }
    } else {
        let mut mood_total: u32 = 0;
        for (name, &count) in &input.moods {
            let Some(&canonical) = ALLOWED_MOODS.iter().find(|&&allowed| allowed == name) else {
                return Err(ApiError::new(StatusCode::BAD_REQUEST, "unknown caper mood"));
            };
            if count == 0 {
                continue;
            }
            mood_total = mood_total.saturating_add(count);
            if mood_total > MAX_SQUISHES_PER_BATCH {
                return Err(ApiError::new(
                    StatusCode::BAD_REQUEST,
                    "squish mood batch too large",
                ));
            }
            moods.push((canonical, i64::from(count)));
        }
    }
    moods.sort_unstable_by_key(|(mood, _)| *mood);
    Ok(ValidatedSquishInput {
        squishes: i64::from(input.squishes),
        flings: i64::from(input.flings),
        moods,
    })
}

async fn record_squishes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<SquishInput>,
) -> Result<StatusCode, ApiError> {
    let ValidatedSquishInput {
        squishes,
        flings,
        moods,
    } = validate_squish_input(&input)?;
    let pool = state.database.as_ref().ok_or_else(unavailable)?;
    // Optional session: signed-in callers credit both the global client total
    // and their own per-account counter; signed-out callers still count globally.
    let user_id = match crate::account_token(&headers) {
        Some(token) => match state
            .auth
            .authenticate(token, state.database.as_ref())
            .await
        {
            Ok(principal) => Some(principal.user.id),
            Err(error) if error.status == StatusCode::UNAUTHORIZED => None,
            Err(error) => return Err(error),
        },
        None => None,
    };
    let rate_key = match user_id {
        Some(id) => RateKey::User(id),
        None => {
            let ip = headers
                .get("cf-connecting-ip")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse().ok())
                .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
            RateKey::Network(auth::rate_limit_network(ip))
        }
    };
    {
        let mut limiter = state.stats.squish_limiter.lock().await;
        limiter.check(
            rate_key,
            input.squishes.saturating_add(input.flings),
            Instant::now(),
        )?;
    }

    let country = crate::request_country(&headers);
    // Using the app counts as using it from somewhere: an account without a
    // country gets one here too, with its earlier squishes, before this batch.
    if let (Some(user_id), Some(country)) = (user_id, &country) {
        let _ = crate::record_account_country(pool, user_id, country).await;
    }

    let mut tx = pool.begin().await.map_err(|_| unavailable())?;
    sqlx::query(
        "INSERT INTO public.caper_squish_totals (client, squishes, flings, updated_at)
         VALUES ($1, $2, $3, now())
         ON CONFLICT (client) DO UPDATE
         SET squishes = public.caper_squish_totals.squishes + EXCLUDED.squishes,
             flings = public.caper_squish_totals.flings + EXCLUDED.flings,
             updated_at = now()",
    )
    .bind(input.client.as_str())
    .bind(squishes)
    .bind(flings)
    .execute(&mut *tx)
    .await
    .map_err(|_| unavailable())?;

    if let Some(country) = country {
        sqlx::query(
            "INSERT INTO public.caper_squish_countries (country, squishes, flings, updated_at)
             VALUES ($1, $2, $3, now())
             ON CONFLICT (country) DO UPDATE
             SET squishes = public.caper_squish_countries.squishes + EXCLUDED.squishes,
                 flings = public.caper_squish_countries.flings + EXCLUDED.flings,
                 updated_at = now()",
        )
        .bind(country)
        .bind(squishes)
        .bind(flings)
        .execute(&mut *tx)
        .await
        .map_err(|_| unavailable())?;
    }

    if !moods.is_empty() {
        let mut mood_keys: Vec<&str> = Vec::with_capacity(moods.len());
        let mut mood_counts: Vec<i64> = Vec::with_capacity(moods.len());
        for (mood, count) in moods {
            mood_keys.push(mood);
            mood_counts.push(count);
        }
        sqlx::query(
            "INSERT INTO public.caper_squish_moods (mood, total, updated_at)
             SELECT m, c, now()
             FROM unnest($1::text[], $2::bigint[]) AS t(m, c)
             ON CONFLICT (mood) DO UPDATE
             SET total = public.caper_squish_moods.total + EXCLUDED.total,
                 updated_at = now()",
        )
        .bind(&mood_keys)
        .bind(&mood_counts)
        .execute(&mut *tx)
        .await
        .map_err(|_| unavailable())?;
    }

    if let Some(user_id) = user_id {
        sqlx::query(
            "INSERT INTO public.user_caper_squishes (user_id, squishes, flings, updated_at)
             VALUES ($1, $2, $3, now())
             ON CONFLICT (user_id) DO UPDATE
             SET squishes = public.user_caper_squishes.squishes + EXCLUDED.squishes,
                 flings = public.user_caper_squishes.flings + EXCLUDED.flings,
                 updated_at = now()",
        )
        .bind(user_id)
        .bind(squishes)
        .bind(flings)
        .execute(&mut *tx)
        .await
        .map_err(|_| unavailable())?;
    }

    tx.commit().await.map_err(|_| unavailable())?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lifetime loader caper squishes and dizzy flings for the signed-in account.
pub(super) async fn account_squishes(
    State(state): State<AppState>,
    Extension(principal): Extension<auth::Principal>,
) -> Result<Json<AccountSquishes>, ApiError> {
    let pool = state.database.as_ref().ok_or_else(unavailable)?;
    let row: Option<AccountSquishes> = sqlx::query_as(
        "SELECT squishes, flings FROM public.user_caper_squishes WHERE user_id = $1",
    )
    .bind(principal.user.id)
    .fetch_optional(pool)
    .await
    .map_err(|_| unavailable())?;
    Ok(Json(row.unwrap_or_default()))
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
    // messages that are. Open voice stays, shares and views count up to now.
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
             (SELECT count(*) FROM public.message_reactions r JOIN live ON live.id=r.message_id
              WHERE r.deleted_at IS NULL AND r.emoji LIKE 'custom:%') AS custom_reactions,
             (SELECT count(*) FROM public.space_emojis e JOIN public.spaces s ON s.id=e.space_id
              WHERE e.deleted_at IS NULL AND s.deleted_at IS NULL AND NOT s.demo) AS custom_emojis,
             files.voice_messages, files.attachments,
             (SELECT coalesce(floor(extract(epoch FROM sum(coalesce(left_at, now()) - joined_at))/60), 0)::int8
              FROM public.voice_sessions) AS voice_minutes,
             calls.voice_calls, calls.voice_call_minutes, calls.longest_voice_call_minutes,
             (SELECT count(*) FROM public.screen_shares) AS screen_shares,
             (SELECT coalesce(floor(extract(epoch FROM sum(coalesce(ended_at, now()) - started_at))/60), 0)::int8
              FROM public.screen_shares) AS screen_share_minutes,
             (SELECT coalesce(floor(extract(epoch FROM sum(coalesce(ended_at, now()) - started_at))/60), 0)::int8
              FROM public.screen_share_views) AS screen_watch_minutes,
             (SELECT coalesce(floor(extract(epoch FROM max(coalesce(ended_at, now()) - started_at))/60), 0)::int8
              FROM public.screen_shares) AS longest_screen_share_minutes,
             (SELECT coalesce(sum(squishes), 0)::int8 FROM public.caper_squish_countries) AS caper_squishes,
             (SELECT coalesce(sum(flings), 0)::int8 FROM public.caper_squish_totals) AS caper_flings,
             now() AS updated_at
         FROM files, calls"
    ))
    .fetch_one(pool)
    .await?;
    totals.top_reactions = sqlx::query_as(concat!(
        live_messages!(),
        " SELECT r.emoji, count(*) AS count
          FROM public.message_reactions r JOIN live ON live.id=r.message_id
          WHERE r.deleted_at IS NULL AND r.emoji NOT LIKE 'custom:%'
          GROUP BY r.emoji ORDER BY count DESC, r.emoji LIMIT 5"
    ))
    .fetch_all(pool)
    .await?;
    totals.caper_moods = sqlx::query_as(
        "SELECT mood, total AS count
         FROM public.caper_squish_moods
         WHERE total > 0
         ORDER BY total DESC, mood ASC",
    )
    .fetch_all(pool)
    .await?;
    totals.caper_countries = sqlx::query_as(
        "SELECT country, squishes
         FROM public.caper_squish_countries
         WHERE squishes > 0
         ORDER BY squishes DESC, country ASC
         LIMIT $1",
    )
    .bind(TOP_COUNTRIES)
    .fetch_all(pool)
    .await?;
    Ok(totals)
}

fn unavailable() -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "stats unavailable")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squish_input_validates_bounds_and_defaults_client() {
        let parsed: SquishInput = serde_json::from_str(r#"{"squishes": 5}"#).unwrap();
        assert_eq!(parsed.client, SquishClient::Web);
        assert_eq!(
            validate_squish_input(&parsed).unwrap(),
            ValidatedSquishInput {
                squishes: 5,
                flings: 0,
                moods: vec![("happy", 5)],
            }
        );

        let mixed_legacy: SquishInput =
            serde_json::from_str(r#"{"squishes": 5, "flings": 2, "client": "macos"}"#).unwrap();
        assert_eq!(
            validate_squish_input(&mixed_legacy).unwrap(),
            ValidatedSquishInput {
                squishes: 5,
                flings: 2,
                moods: vec![("dizzy", 2), ("happy", 3)],
            }
        );

        let with_moods: SquishInput =
            serde_json::from_str(r#"{"squishes": 3, "moods": {"love": 2, "starry": 1}}"#).unwrap();
        assert_eq!(
            validate_squish_input(&with_moods).unwrap(),
            ValidatedSquishInput {
                squishes: 3,
                flings: 0,
                moods: vec![("love", 2), ("starry", 1)],
            }
        );

        let fling_only: SquishInput =
            serde_json::from_str(r#"{"flings": 1, "client": "ios"}"#).unwrap();
        assert_eq!(fling_only.client, SquishClient::Ios);
        assert_eq!(
            validate_squish_input(&fling_only).unwrap(),
            ValidatedSquishInput {
                squishes: 0,
                flings: 1,
                moods: vec![("dizzy", 1)],
            }
        );

        let empty: SquishInput = serde_json::from_str(r#"{"squishes": 0, "flings": 0}"#).unwrap();
        assert_eq!(
            validate_squish_input(&empty).unwrap_err().status,
            StatusCode::BAD_REQUEST
        );

        let oversized: SquishInput = serde_json::from_str(r#"{"squishes": 201}"#).unwrap();
        assert_eq!(
            validate_squish_input(&oversized).unwrap_err().status,
            StatusCode::BAD_REQUEST
        );

        let bad_mood: SquishInput =
            serde_json::from_str(r#"{"squishes": 1, "moods": {"grumpy": 1}}"#).unwrap();
        assert_eq!(
            validate_squish_input(&bad_mood).unwrap_err().status,
            StatusCode::BAD_REQUEST
        );

        let oversized_moods: SquishInput =
            serde_json::from_str(r#"{"squishes": 1, "moods": {"love": 150, "starry": 60}}"#)
                .unwrap();
        assert_eq!(
            validate_squish_input(&oversized_moods).unwrap_err().status,
            StatusCode::BAD_REQUEST
        );

        assert!(
            serde_json::from_str::<SquishInput>(r#"{"squishes": 1, "client": "toaster"}"#).is_err()
        );
        assert!(serde_json::from_str::<SquishInput>(r#"{"squishes": 1, "extra": true}"#).is_err());
    }

    #[test]
    fn squish_limiter_enforces_request_and_event_budgets_and_resets() {
        let mut limiter = SquishLimiter::default();
        let key = RateKey::User(42);
        let start = Instant::now();

        for _ in 0..3 {
            limiter.check(key, 200, start).unwrap();
        }
        // 600 events reached within the 60s window.
        let err = limiter
            .check(key, 1, start + Duration::from_secs(10))
            .unwrap_err();
        assert_eq!(err.status, StatusCode::TOO_MANY_REQUESTS);

        // A new window resets the budget.
        limiter
            .check(key, 10, start + SQUISH_WINDOW + Duration::from_secs(1))
            .unwrap();
    }
}
