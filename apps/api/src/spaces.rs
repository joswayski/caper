use crate::{ApiError, AppState, RuntimeEnvironment, auth::Principal, auth::random_id};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, patch, post, put},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};

pub(crate) mod invite_links;
mod joining;
mod official;
pub(crate) mod permissions;
pub(crate) mod roles;
mod unread;
mod voice_activity;
pub(crate) use invite_links::{accept as accept_invite_link, preview as preview_invite_link};
pub(crate) use joining::channel_participation;
use joining::{add_channel_member, remove_channel_member};
#[cfg(test)]
mod invite_links_tests;
#[cfg(test)]
mod joining_tests;
#[cfg(test)]
mod official_tests;
#[cfg(test)]
mod roles_tests;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Limits {
    pub(crate) owned_spaces: i64,
    pub(crate) total_spaces: i64,
    pub(crate) channels_per_space: i64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            owned_spaces: 20,
            total_spaces: 100,
            channels_per_space: 100,
        }
    }
}

impl Limits {
    pub(crate) fn from_env(environment: &RuntimeEnvironment) -> Result<Self, String> {
        let defaults = Self::default();
        Ok(Self {
            owned_spaces: limit(
                environment.get("SPACE_OWNED_LIMIT"),
                defaults.owned_spaces,
                "SPACE_OWNED_LIMIT",
            )?,
            total_spaces: limit(
                environment.get("SPACE_MEMBERSHIP_LIMIT"),
                defaults.total_spaces,
                "SPACE_MEMBERSHIP_LIMIT",
            )?,
            channels_per_space: limit(
                environment.get("SPACE_CHANNEL_LIMIT"),
                defaults.channels_per_space,
                "SPACE_CHANNEL_LIMIT",
            )?,
        })
    }
}

fn limit(value: Option<String>, default: i64, name: &str) -> Result<i64, String> {
    match value {
        None => Ok(default),
        Some(value) => value
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| format!("{name} must be a positive integer")),
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ChannelAccess {
    pub(crate) id: i64,
    pub(crate) last_seq: i64,
    pub(crate) space_id: Option<i64>,
}

fn database_error(_: sqlx::Error) -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "spaces unavailable")
}

pub(crate) fn not_found() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "resource not found")
}

fn conflict(message: &'static str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, message)
}

fn pool(state: &AppState) -> Result<&PgPool, ApiError> {
    state
        .database
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "spaces unavailable"))
}

pub(crate) async fn session_user(pool: &PgPool, token_hash: &[u8]) -> Result<i64, ApiError> {
    sqlx::query_scalar(
        "SELECT u.id FROM public.account_sessions a
         JOIN public.users u ON u.id = a.user_id
         WHERE a.token_hash = $1 AND a.revoked_at IS NULL AND a.expires_at > now()
           AND u.deleted_at IS NULL AND u.username IS NOT NULL AND u.display_name IS NOT NULL",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await
    .map_err(database_error)?
    .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"))
}

/// Batched equivalent of [`session_user`] for periodic gateway heartbeat sweeps:
/// resolves every still-valid session token in `token_hashes` in chunked queries.
pub(crate) async fn session_users(
    pool: &PgPool,
    token_hashes: &[Vec<u8>],
) -> Result<std::collections::HashMap<Vec<u8>, i64>, ApiError> {
    let mut valid = std::collections::HashMap::with_capacity(token_hashes.len());
    for chunk in token_hashes.chunks(256) {
        let rows: Vec<(Vec<u8>, i64)> = sqlx::query_as(
            "SELECT a.token_hash, u.id FROM public.account_sessions a
             JOIN public.users u ON u.id = a.user_id
             WHERE a.token_hash = ANY($1) AND a.revoked_at IS NULL AND a.expires_at > now()
               AND u.deleted_at IS NULL AND u.username IS NOT NULL AND u.display_name IS NOT NULL",
        )
        .bind(chunk)
        .fetch_all(pool)
        .await
        .map_err(database_error)?;
        valid.extend(rows);
    }
    Ok(valid)
}

pub(crate) async fn session_user_identity(
    pool: &PgPool,
    token_hash: &[u8],
) -> Result<(i64, String), ApiError> {
    sqlx::query_as(
        "SELECT u.id, u.external_id FROM public.account_sessions a
         JOIN public.users u ON u.id = a.user_id
         WHERE a.token_hash = $1 AND a.revoked_at IS NULL AND a.expires_at > now()
           AND u.deleted_at IS NULL AND u.username IS NOT NULL AND u.display_name IS NOT NULL",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await
    .map_err(database_error)?
    .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"))
}

pub(crate) async fn channel_access<'e>(
    pool: impl sqlx::Executor<'e, Database = Postgres>,
    channel: &str,
    user: Option<i64>,
) -> Result<ChannelAccess, ApiError> {
    check_channel_access(pool, channel, user, false).await
}

// $1 channel, $2 user, $3 require join. A macro so the gateway can embed the
// same predicate in its combined session and channel check.
macro_rules! channel_access_sql {
    () => {
        "SELECT c.id, c.last_seq, s.id
         FROM public.channels c JOIN public.spaces s ON s.id = c.space_id
         WHERE c.external_id = $1 AND c.deleted_at IS NULL AND s.deleted_at IS NULL
           AND NOT s.demo AND $2::bigint IS NOT NULL
                 AND EXISTS (SELECT 1 FROM public.space_members sm WHERE sm.space_id = s.id AND sm.user_id = $2 AND sm.deleted_at IS NULL)
                 AND public.can_view_channel(c.id,$2)
                 AND (NOT $3 OR EXISTS(SELECT 1 FROM public.channel_joins cj WHERE cj.channel_id=c.id AND cj.user_id=$2 AND cj.deleted_at IS NULL))
         UNION ALL
         SELECT c.id,c.last_seq,NULL::bigint FROM public.channels c
         JOIN public.direct_conversations d ON d.channel_id=c.id
         JOIN public.users lo ON lo.id=d.low_user_id JOIN public.users hi ON hi.id=d.high_user_id
         WHERE c.external_id=$1 AND c.space_id IS NULL AND c.deleted_at IS NULL
           AND $2 IN (d.low_user_id,d.high_user_id) AND lo.deleted_at IS NULL AND hi.deleted_at IS NULL
         UNION ALL
         SELECT c.id,c.last_seq,NULL::bigint FROM public.channels c
         WHERE c.external_id=$1 AND c.space_id IS NULL AND c.deleted_at IS NULL
           AND public.direct_group_member(c.id,$2)
         UNION ALL
         -- The feedback team takes part where it was asked to, like a joined
         -- member (voice, typing, pins), without being listed as one.
         SELECT c.id,c.last_seq,c.space_id FROM public.channels c LEFT JOIN public.spaces s ON s.id=c.space_id
         WHERE c.external_id=$1 AND c.deleted_at IS NULL
           AND (s.id IS NULL OR (s.deleted_at IS NULL AND NOT s.demo)) AND public.feedback_access(c.id,$2)
         LIMIT 1"
    };
}

async fn check_channel_access<'e>(
    pool: impl sqlx::Executor<'e, Database = Postgres>,
    channel: &str,
    user: Option<i64>,
    require_join: bool,
) -> Result<ChannelAccess, ApiError> {
    sqlx::query_as::<_, (i64, i64, Option<i64>)>(channel_access_sql!())
        .bind(channel)
        .bind(user)
        .bind(require_join)
        .fetch_optional(pool)
        .await
        .map_err(database_error)?
        .map(|(id, last_seq, space_id)| ChannelAccess {
            id,
            last_seq,
            space_id,
        })
        .ok_or_else(not_found)
}

/// For live subscribers: whether the account session (if any) still belongs to
/// `user`, and the `ChannelAccess` if `user` can read `channel`, in one round trip.
pub(crate) async fn session_channel_access_info(
    pool: &PgPool,
    session: Option<&[u8]>,
    user: Option<i64>,
    channel: &str,
) -> Result<(bool, Option<ChannelAccess>), ApiError> {
    let row: (bool, Option<i64>, Option<i64>, Option<i64>) = sqlx::query_as(concat!(
        "SELECT $4::bytea IS NULL OR EXISTS (
             SELECT 1 FROM public.account_sessions a JOIN public.users u ON u.id = a.user_id
             WHERE a.token_hash = $4 AND a.user_id = $2 AND a.revoked_at IS NULL AND a.expires_at > now()
               AND u.deleted_at IS NULL AND u.username IS NOT NULL AND u.display_name IS NOT NULL),
         access.id, access.last_seq, access.space_id
         FROM (SELECT 1) AS _
         LEFT JOIN LATERAL (",
        channel_access_sql!(),
        ") AS access(id, last_seq, space_id) ON true"
    ))
    .bind(channel)
    .bind(user)
    .bind(false)
    .bind(session)
    .fetch_one(pool)
    .await
    .map_err(database_error)?;
    let access = row.1.zip(row.2).map(|(id, last_seq)| ChannelAccess {
        id,
        last_seq,
        space_id: row.3,
    });
    Ok((row.0, access))
}

/// Resolves an account session token and checks read access to `channel` in one
/// round trip, returning `(user_id, channel_access)`. Returns `401 unauthorized`
/// when the session is invalid and `404` when the channel is not accessible.
pub(crate) async fn session_token_channel_access(
    pool: &PgPool,
    token_hash: &[u8],
    channel: &str,
) -> Result<(i64, ChannelAccess), ApiError> {
    static SQL: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "SELECT u.id, access.id, access.last_seq, access.space_id
             FROM public.account_sessions a
             JOIN public.users u ON u.id = a.user_id
             LEFT JOIN LATERAL ({}) AS access(id, last_seq, space_id) ON true
             WHERE a.token_hash = $2 AND a.revoked_at IS NULL AND a.expires_at > now()
               AND u.deleted_at IS NULL AND u.username IS NOT NULL AND u.display_name IS NOT NULL",
            channel_access_sql!().replace("$2", "u.id")
        )
    });
    type SessionChannelRow = (i64, Option<i64>, Option<i64>, Option<i64>);
    let row: Option<SessionChannelRow> = sqlx::query_as(SQL.as_str())
        .bind(channel)
        .bind(token_hash)
        .bind(false)
        .fetch_optional(pool)
        .await
        .map_err(database_error)?;
    let Some((user_id, id, last_seq, space_id)) = row else {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"));
    };
    let access = id
        .zip(last_seq)
        .map(|(id, last_seq)| ChannelAccess {
            id,
            last_seq,
            space_id,
        })
        .ok_or_else(not_found)?;
    Ok((user_id, access))
}

/// `session_channel_access_info` for many (session, user) pairs at once, in
/// one round trip: a durable chat event rechecks every subscriber on a pod.
/// The results follow the order of `subscribers`.
pub(crate) async fn subscribers_channel_access_info(
    pool: &PgPool,
    channel: &str,
    subscribers: &[(Option<Vec<u8>>, Option<i64>)],
) -> Result<Vec<(bool, Option<ChannelAccess>)>, ApiError> {
    // Look up the single target channel and its space-wide/@everyone permission
    // inputs once, then resolve every subscriber's view bit set-wise instead of
    // invoking PL/pgSQL `can_view_channel` per subscriber.
    const SQL: &str = "WITH ch AS MATERIALIZED (
             SELECT c.id, c.last_seq, c.space_id, c.private, s.owner_id,
                    (s.id IS NOT NULL AND s.deleted_at IS NULL AND NOT s.demo) AS live_space,
                    COALESCE((SELECT r.permissions FROM public.space_roles r
                              WHERE r.space_id = c.space_id AND r.everyone AND r.deleted_at IS NULL), 33555391::bigint) AS everyone_perms,
                    COALESCE((SELECT max(o.allow) FROM public.channel_overwrites o
                              JOIN public.space_roles r ON r.id = o.role_id AND r.everyone AND r.deleted_at IS NULL
                              WHERE o.channel_id = c.id AND o.deleted_at IS NULL), 0::bigint) AS e_allow,
                    COALESCE((SELECT max(o.deny) FROM public.channel_overwrites o
                              JOIN public.space_roles r ON r.id = o.role_id AND r.everyone AND r.deleted_at IS NULL
                              WHERE o.channel_id = c.id AND o.deleted_at IS NULL), 0::bigint) AS e_deny
             FROM public.channels c
             LEFT JOIN public.spaces s ON s.id = c.space_id
             WHERE c.external_id = $1 AND c.deleted_at IS NULL
             LIMIT 1
         ), subs AS MATERIALIZED (
             SELECT t.token, t.user_id, t.i
             FROM unnest($2::bytea[], $4::bigint[]) WITH ORDINALITY AS t(token, user_id, i)
         ), sub_users AS MATERIALIZED (
             SELECT DISTINCT user_id FROM subs WHERE user_id IS NOT NULL
         ), member_roles AS (
             SELECT mr.user_id,
                    COALESCE(bit_or(r.permissions), 0::bigint) AS role_perms,
                    COALESCE(bit_or(CASE WHEN NOT r.everyone THEN o.allow END), 0::bigint) AS ro_allow,
                    COALESCE(bit_or(CASE WHEN NOT r.everyone THEN o.deny END), 0::bigint) AS ro_deny
             FROM ch
             JOIN public.space_member_roles mr ON mr.space_id = ch.space_id AND mr.deleted_at IS NULL
             JOIN sub_users su ON su.user_id = mr.user_id
             JOIN public.space_roles r ON r.id = mr.role_id AND r.deleted_at IS NULL
             LEFT JOIN public.channel_overwrites o ON o.channel_id = ch.id AND o.role_id = mr.role_id AND o.deleted_at IS NULL
             WHERE ch.space_id IS NOT NULL AND ch.live_space
             GROUP BY mr.user_id
         ), member_ow AS (
             SELECT o.user_id,
                    COALESCE(max(o.allow), 0::bigint) AS allow,
                    COALESCE(max(o.deny), 0::bigint) AS deny
             FROM ch
             JOIN public.channel_overwrites o ON o.channel_id = ch.id AND o.deleted_at IS NULL
             JOIN sub_users su ON su.user_id = o.user_id
             WHERE ch.space_id IS NOT NULL AND ch.live_space
             GROUP BY o.user_id
         ), private_grants AS (
             SELECT DISTINCT cm.user_id
             FROM ch
             JOIN public.channel_members cm ON cm.channel_id = ch.id AND cm.deleted_at IS NULL
             JOIN sub_users su ON su.user_id = cm.user_id
             WHERE ch.space_id IS NOT NULL AND ch.live_space AND ch.private
         )
         SELECT t.token IS NULL OR EXISTS (
              SELECT 1 FROM public.account_sessions a JOIN public.users u ON u.id = a.user_id
              WHERE a.token_hash = t.token AND a.user_id = t.user_id AND a.revoked_at IS NULL AND a.expires_at > now()
                AND u.deleted_at IS NULL AND u.username IS NOT NULL AND u.display_name IS NOT NULL),
          access.id, access.last_seq, access.space_id
          FROM subs t
          LEFT JOIN member_roles mr ON mr.user_id = t.user_id
          LEFT JOIN member_ow mo ON mo.user_id = t.user_id
          LEFT JOIN private_grants pg ON pg.user_id = t.user_id
          LEFT JOIN LATERAL (
              SELECT ch.id, ch.last_seq, ch.space_id
              FROM ch
              WHERE (
                  (ch.space_id IS NOT NULL AND ch.live_space AND t.user_id IS NOT NULL
                      AND EXISTS (SELECT 1 FROM public.space_members sm WHERE sm.space_id = ch.space_id AND sm.user_id = t.user_id AND sm.deleted_at IS NULL)
                      AND (ch.owner_id = t.user_id
                           OR ((ch.everyone_perms | COALESCE(mr.role_perms, 0::bigint)) & 65536::bigint) <> 0
                           OR (((((((ch.everyone_perms | COALESCE(mr.role_perms, 0::bigint))
                                     & ~(ch.e_deny | CASE WHEN ch.private THEN 1::bigint ELSE 0::bigint END))
                                    | ch.e_allow)
                                   & ~COALESCE(mr.ro_deny, 0::bigint))
                                  | COALESCE(mr.ro_allow, 0::bigint))
                                 & ~COALESCE(mo.deny, 0::bigint))
                                | COALESCE(mo.allow, 0::bigint)
                                | CASE WHEN pg.user_id IS NOT NULL THEN 1::bigint ELSE 0::bigint END) & 1::bigint <> 0)
                      AND (NOT $3 OR EXISTS (SELECT 1 FROM public.channel_joins cj WHERE cj.channel_id = ch.id AND cj.user_id = t.user_id AND cj.deleted_at IS NULL)))
                  OR (ch.space_id IS NULL AND EXISTS (
                      SELECT 1 FROM public.direct_conversations d
                      JOIN public.users lo ON lo.id = d.low_user_id
                      JOIN public.users hi ON hi.id = d.high_user_id
                      WHERE d.channel_id = ch.id AND t.user_id IN (d.low_user_id, d.high_user_id)
                        AND lo.deleted_at IS NULL AND hi.deleted_at IS NULL))
                  OR (ch.space_id IS NULL AND public.direct_group_member(ch.id, t.user_id))
                  OR ((ch.space_id IS NULL OR ch.live_space) AND public.feedback_access(ch.id, t.user_id))
              )
              LIMIT 1
          ) AS access(id, last_seq, space_id) ON true
          ORDER BY t.i";
    let (sessions, users): (Vec<Option<&[u8]>>, Vec<Option<i64>>) = subscribers
        .iter()
        .map(|(session, user)| (session.as_deref(), *user))
        .unzip();
    Ok(
        sqlx::query_as::<_, (bool, Option<i64>, Option<i64>, Option<i64>)>(SQL)
            .bind(channel)
            .bind(sessions)
            .bind(false)
            .bind(users)
            .fetch_all(pool)
            .await
            .map_err(database_error)?
            .into_iter()
            .map(|(session, id, last_seq, space_id)| {
                let access = id.zip(last_seq).map(|(id, last_seq)| ChannelAccess {
                    id,
                    last_seq,
                    space_id,
                });
                (session, access)
            })
            .collect(),
    )
}

#[cfg(test)]
pub(crate) async fn session_channel_access(
    pool: &PgPool,
    session: Option<&[u8]>,
    user: Option<i64>,
    channel: &str,
) -> Result<(bool, bool), ApiError> {
    let (session_ok, access) = session_channel_access_info(pool, session, user, channel).await?;
    Ok((session_ok, access.is_some()))
}

/// For a voice room: which account sessions still belong to someone taking
/// part in the space channel, or in the DM holding the call. The same checks
/// as `check_media_access`, in one round trip for all of them.
pub(crate) async fn media_participants(
    pool: &PgPool,
    channel: &str,
    sessions: &[Vec<u8>],
) -> Result<std::collections::HashSet<Vec<u8>>, ApiError> {
    // Look up the single target channel once, then verify each session's account.
    const SQL: &str = "WITH ch AS MATERIALIZED (
             SELECT c.id, c.space_id,
                    (s.id IS NOT NULL AND s.deleted_at IS NULL AND NOT s.demo) AS live_space
             FROM public.channels c
             LEFT JOIN public.spaces s ON s.id = c.space_id
             WHERE c.external_id = $1 AND c.deleted_at IS NULL
             LIMIT 1
         )
         SELECT t.token FROM unnest($2::bytea[]) AS t(token)
         JOIN public.account_sessions a ON a.token_hash = t.token
         JOIN public.users u ON u.id = a.user_id
         JOIN ch ON true
         WHERE a.revoked_at IS NULL AND a.expires_at > now()
           AND u.deleted_at IS NULL AND u.username IS NOT NULL AND u.display_name IS NOT NULL
           AND (
               (ch.space_id IS NOT NULL AND ch.live_space
                   AND EXISTS (SELECT 1 FROM public.space_members sm WHERE sm.space_id = ch.space_id AND sm.user_id = u.id AND sm.deleted_at IS NULL)
                   AND public.can_view_channel(ch.id, u.id)
                   AND (NOT $3 OR EXISTS (SELECT 1 FROM public.channel_joins cj WHERE cj.channel_id = ch.id AND cj.user_id = u.id AND cj.deleted_at IS NULL)))
               OR (ch.space_id IS NULL AND public.direct_call_member(ch.id, u.id) AND (
                   EXISTS (
                       SELECT 1 FROM public.direct_conversations d
                       JOIN public.users lo ON lo.id = d.low_user_id
                       JOIN public.users hi ON hi.id = d.high_user_id
                       WHERE d.channel_id = ch.id AND u.id IN (d.low_user_id, d.high_user_id)
                         AND lo.deleted_at IS NULL AND hi.deleted_at IS NULL)
                   OR public.direct_group_member(ch.id, u.id)
                   OR public.feedback_access(ch.id, u.id)))
               OR (ch.space_id IS NOT NULL AND ch.live_space AND public.feedback_access(ch.id, u.id))
           )";
    Ok(sqlx::query_scalar::<_, Vec<u8>>(SQL)
        .bind(channel)
        .bind(sessions)
        .bind(true)
        .fetch_all(pool)
        .await
        .map_err(database_error)?
        .into_iter()
        .collect())
}

/// For many channels at once: the space of each one `user` takes part in,
/// with the same checks as `channel_participation`, in one round trip.
async fn participating_channel_spaces(
    pool: &PgPool,
    channels: &[String],
    user: i64,
) -> Result<std::collections::HashMap<String, String>, ApiError> {
    // The shared predicate, evaluated per listed channel ($1 becomes it),
    // joined with explicit non-demo space membership in one round trip
    // (excluding feedback-team visitors and DMs from the rail).
    static SQL: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "SELECT t.channel, s.external_id FROM unnest($1::text[]) AS t(channel)
             CROSS JOIN LATERAL ({}) AS access(id, last_seq, space_id)
             JOIN public.spaces s ON s.id=access.space_id AND s.deleted_at IS NULL AND NOT s.demo
             JOIN public.space_members sm ON sm.space_id=s.id AND sm.user_id=$2 AND sm.deleted_at IS NULL",
            channel_access_sql!().replace("$1", "t.channel")
        )
    });
    Ok(sqlx::query_as::<_, (String, String)>(SQL.as_str())
        .bind(channels)
        .bind(user)
        .bind(true)
        .fetch_all(pool)
        .await
        .map_err(database_error)?
        .into_iter()
        .collect())
}

/// Which of `channels` `user` can read, using the same predicate as
/// `channel_access(..., Some(user))`, in one round trip.
pub(crate) async fn accessible_channels(
    pool: &PgPool,
    channels: &[String],
    user: i64,
) -> Result<std::collections::HashSet<String>, ApiError> {
    if channels.is_empty() {
        return Ok(std::collections::HashSet::new());
    }
    static SQL: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "SELECT t.channel FROM unnest($1::text[]) AS t(channel)
             CROSS JOIN LATERAL ({}) AS access(id, last_seq, space_id)",
            channel_access_sql!().replace("$1", "t.channel")
        )
    });
    Ok(sqlx::query_scalar::<_, String>(SQL.as_str())
        .bind(channels)
        .bind(user)
        .bind(false)
        .fetch_all(pool)
        .await
        .map_err(database_error)?
        .into_iter()
        .collect())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Space {
    id: String,
    name: String,
    owner_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon_asset: Option<String>,
    /// The official Caper space, shown with an Official badge.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    official: bool,
    /// The viewer's resolved permission bits as a decimal string; absent from
    /// updates sent to every member.
    #[serde(skip_serializing_if = "Option::is_none")]
    permissions: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Channel {
    id: String,
    space_id: String,
    name: String,
    private: bool,
    joined: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    category_id: Option<String>,
    /// The viewer's channel bits as a decimal string, where the response
    /// computed them; clients keep the bits they had otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    permissions: Option<String>,
}

/// An owner-named group of channels, shown with an optional emoji.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Category {
    id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    emoji: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Member {
    id: String,
    avatar_id: i16,
    #[serde(skip_serializing_if = "Option::is_none")]
    avatar_asset: Option<String>,
    username: String,
    display_name: String,
    owner: bool,
    admin: bool,
    /// The member's roles, highest first, never @everyone.
    role_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameInput {
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OrderInput {
    spaces: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChannelInput {
    name: String,
    private: bool,
    /// Create only: the category to list the new channel under.
    #[serde(default)]
    category: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CategoryInput {
    name: String,
    #[serde(default)]
    emoji: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChannelCategoryInput {
    category: Option<String>,
}

pub(crate) const CATEGORIES_PER_SPACE: i64 = 50;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MemberInput {
    username: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct JoinChannelInput {
    channel_id: Option<String>,
}

/// Where "joined the space" messages go: a public channel, or `null` for none.
async fn set_join_channel(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    Json(input): Json<JoinChannelInput>,
) -> Result<Json<Value>, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_SPACE,
    )
    .await?;
    let old_join: Option<String> = sqlx::query_scalar(
        "SELECT c.external_id FROM public.spaces s LEFT JOIN public.channels c ON c.id=s.join_channel_id AND c.deleted_at IS NULL WHERE s.id=$1",
    )
    .bind(space_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    let channel: Option<(i64, String)> = match &input.channel_id {
        Some(channel) => Some(
            sqlx::query_as("SELECT id, name FROM public.channels WHERE external_id=$1 AND space_id=$2 AND deleted_at IS NULL AND NOT private AND public.can_view_channel(id,$3)")
                .bind(channel).bind(space_id).bind(principal.user.id).fetch_optional(&mut *tx).await.map_err(database_error)?
                .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "join messages need a public channel"))?,
        ),
        None => None,
    };
    sqlx::query("UPDATE public.spaces SET join_channel_id=$2 WHERE id=$1")
        .bind(space_id)
        .bind(channel.as_ref().map(|(id, _)| *id))
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    if old_join != input.channel_id {
        let target_id = input.channel_id.as_deref().unwrap_or(&space);
        let target_name = channel
            .as_ref()
            .map(|(_, name)| format!("#{name}"))
            .unwrap_or_else(|| "None".to_owned());
        roles::audit(
            &mut tx,
            space_id,
            principal.user.id,
            "space.join_channel",
            (target_id, &target_name),
            json!([{"key":"channelId","old":old_join,"new":input.channel_id}]),
        )
        .await?;
    }
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok(Json(json!({ "channelId": input.channel_id })))
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/spaces", get(list_spaces_signed).post(create_space))
        .route("/api/spaces/order", put(order_spaces))
        .route("/api/spaces/unread", get(unread::list))
        .route("/api/spaces/voice-activity", get(voice_activity::list))
        .route("/api/spaces/{space}/read", post(unread::read_space))
        .route(
            "/api/spaces/{space}/channels/{channel}/read",
            post(unread::read),
        )
        .route(
            "/api/spaces/{space}",
            get(get_space_signed)
                .patch(rename_space)
                .delete(delete_space),
        )
        .route("/api/spaces/{space}/join-channel", put(set_join_channel))
        .route("/api/official-space", get(official::offer))
        .route("/api/official-space/join", post(official::join))
        .route("/api/official-space/dismiss", post(official::dismiss))
        .route("/api/spaces/{space}/channels", post(create_channel))
        .route("/api/spaces/{space}/categories", post(create_category))
        .route(
            "/api/spaces/{space}/categories/{category}",
            patch(update_category).delete(delete_category),
        )
        .route(
            "/api/spaces/{space}/channels/{channel}/category",
            put(set_channel_category),
        )
        .route(
            "/api/spaces/{space}/channels/{channel}",
            patch(update_channel).delete(delete_channel),
        )
        .route(
            "/api/spaces/{space}/channels/{channel}/membership",
            post(joining::join_channel).delete(joining::leave_channel),
        )
        .route(
            "/api/spaces/{space}/channels/{channel}/invitation",
            post(joining::accept_channel_invitation).delete(joining::decline_channel_invitation),
        )
        .route(
            "/api/spaces/{space}/members",
            get(list_members_signed).post(add_space_member),
        )
        .route(
            "/api/spaces/{space}/members/{user}",
            delete(remove_space_member),
        )
        .route(
            "/api/spaces/{space}/members/{user}/roles",
            put(roles::set_member_roles),
        )
        .route("/api/spaces/{space}/roles", post(roles::create_role))
        .route("/api/spaces/{space}/roles/order", put(roles::order_roles))
        .route(
            "/api/spaces/{space}/roles/{role}",
            patch(roles::update_role).delete(roles::delete_role),
        )
        .route(
            "/api/spaces/{space}/channels/{channel}/overwrites",
            get(roles::list_overwrites),
        )
        .route(
            "/api/spaces/{space}/channels/{channel}/overwrites/{kind}/{id}",
            put(roles::put_overwrite).delete(roles::delete_overwrite),
        )
        .route("/api/spaces/{space}/audit-log", get(roles::audit_log))
        .route(
            "/api/spaces/{space}/invite-links",
            get(invite_links::list_links).post(invite_links::create_link),
        )
        .route(
            "/api/spaces/{space}/invite-links/default",
            post(invite_links::default_link),
        )
        .route(
            "/api/spaces/{space}/invite-links/{code}",
            delete(invite_links::revoke_link),
        )
        .route(
            "/api/spaces/{space}/invite-links/{code}/regenerate",
            post(invite_links::regenerate_link),
        )
        .route(
            "/api/spaces/{space}/vanity-link",
            get(invite_links::vanity_link)
                .put(invite_links::set_vanity_link)
                .delete(invite_links::remove_vanity_link),
        )
        .route("/api/invites/{code}/join", post(accept_invite_link))
        .route("/api/spaces/{space}/invitations", get(list_invitations))
        .route(
            "/api/spaces/{space}/invitations/{user}",
            delete(cancel_invitation),
        )
        .route(
            "/api/spaces/{space}/invitation",
            post(accept_invitation).delete(decline_invitation),
        )
        .route(
            "/api/spaces/{space}/channels/{channel}/members",
            get(list_channel_members).post(add_channel_member),
        )
        .route(
            "/api/spaces/{space}/channels/{channel}/members/{user}",
            delete(remove_channel_member),
        )
}

pub(crate) const MAX_SPACE_NAME: usize = 80;
pub(crate) const MAX_CATEGORY_NAME: usize = 50;
pub(crate) const MAX_CHANNEL_NAME: usize = 80;

fn space_name(value: &str) -> Result<String, ApiError> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > MAX_SPACE_NAME || !crate::names::visible(value) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "invalid space name"));
    }
    Ok(value.to_owned())
}

fn category_name(value: &str) -> Result<String, ApiError> {
    let value = value.trim();
    if value.is_empty()
        || value.chars().count() > MAX_CATEGORY_NAME
        || !crate::names::visible(value)
    {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid category name",
        ));
    }
    Ok(value.to_owned())
}

fn category_emoji(value: Option<&str>) -> Result<Option<&'static str>, ApiError> {
    match value.map(str::trim) {
        None | Some("") => Ok(None),
        Some(value) => crate::chat::normalized_emoji(value).map(Some),
    }
}

/// A live category of this space, by its external id.
async fn space_category(
    tx: &mut Transaction<'_, Postgres>,
    space: i64,
    category: &str,
) -> Result<i64, ApiError> {
    sqlx::query_scalar("SELECT id FROM public.channel_categories WHERE external_id=$1 AND space_id=$2 AND deleted_at IS NULL")
        .bind(category).bind(space).fetch_optional(&mut **tx).await.map_err(database_error)?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "category not found"))
}

/// The live category a channel is listed under, if any.
pub(crate) const CHANNEL_CATEGORY: &str = "(SELECT k.external_id FROM public.channel_categories k WHERE k.id=c.category_id AND k.deleted_at IS NULL)";

fn channel_name(value: &str) -> Result<&str, ApiError> {
    if value.is_empty()
        || value.len() > MAX_CHANNEL_NAME
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'-')
        || value.split('-').any(|segment| segment.is_empty())
    {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid channel name",
        ));
    }
    Ok(value)
}

async fn list_spaces_signed(
    State(state): State<AppState>,
    principal: Extension<Principal>,
) -> Result<axum::response::Response, ApiError> {
    let signer = state.chat.as_ref().and_then(|chat| chat.cdn.clone());
    let Json(value) = list_spaces(State(state), principal).await?;
    Ok(crate::pictures::signed_json(value, signer.as_deref()))
}

async fn list_spaces(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let user_id = principal.user.id;
    let spaces_fut = async {
        let rows = sqlx::query_as::<_, (String, String, String, Option<String>, bool, i64)>(
            "SELECT s.external_id, s.name, owner.external_id, s.icon_asset, s.official, public.space_permissions(s.id, $1)
             FROM public.space_members sm JOIN public.spaces s ON s.id = sm.space_id
             JOIN public.users owner ON owner.id = s.owner_id
             WHERE sm.user_id = $1 AND sm.deleted_at IS NULL AND s.deleted_at IS NULL AND NOT s.demo
             ORDER BY sm.rail_position NULLS LAST, lower(s.name), s.id",
        )
        .bind(user_id)
        .fetch_all(pool)
        .await
        .map_err(database_error)?;
        Ok::<Vec<Space>, ApiError>(
            rows.into_iter()
                .map(|(id, name, owner_id, icon_asset, official, held)| Space {
                    id,
                    name,
                    owner_id,
                    icon_asset,
                    official,
                    permissions: Some(held.to_string()),
                })
                .collect(),
        )
    };
    // Owners are the only inviters; share their public identity, never the member list.
    let invitations_fut = async {
        let rows = sqlx::query_as::<_, (String, String, String, String, String, Option<String>)>(
            "SELECT s.external_id,s.name,o.external_id,o.username,o.display_name,s.icon_asset FROM public.space_invitations i
             JOIN public.spaces s ON s.id=i.space_id JOIN public.users o ON o.id=s.owner_id
             WHERE i.user_id=$1 AND i.status='pending' AND i.updated_at > now()-interval '7 days'
               AND s.deleted_at IS NULL AND NOT s.demo
               -- A block in either direction hides the invitation: blocking an owner
               -- declines it, and an owner's block withdraws it until they unblock.
               AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.deleted_at IS NULL
                 AND ((b.blocker_id=$1 AND b.blocked_id=s.owner_id) OR (b.blocker_id=s.owner_id AND b.blocked_id=$1)))
             ORDER BY i.updated_at DESC,s.id",
        )
        .bind(user_id)
        .fetch_all(pool)
        .await
        .map_err(database_error)?;
        Ok::<Vec<Value>, ApiError>(
            rows.into_iter()
                .map(|(id, name, owner_id, username, display_name, icon_asset)| {
                    let mut invitation = json!({"id":id,"name":name,"ownerId":owner_id,
                        "inviter":{"username":username,"displayName":display_name}});
                    if let Some(icon) = icon_asset {
                        invitation["iconAsset"] = json!(icon);
                    }
                    invitation
                })
                .collect(),
        )
    };
    let (spaces, invitations) = tokio::try_join!(spaces_fut, invitations_fut)?;
    Ok(Json(
        json!({"spaces":spaces,"invitations":invitations,"limits":state.config.space_limits}),
    ))
}

/// Saves the signed-in member's spaces rail order. Spaces left out, such as one
/// joined on another device meanwhile, sort after the listed ones.
async fn order_spaces(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(input): Json<OrderInput>,
) -> Result<StatusCode, ApiError> {
    if input.spaces.len() > 1000 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "too many spaces"));
    }
    sqlx::query(
        "UPDATE public.space_members sm SET rail_position=o.position
         FROM public.space_members m
         JOIN public.spaces s ON s.id=m.space_id
         LEFT JOIN (SELECT DISTINCT ON (id) id, position::int AS position
                    FROM unnest($2::text[]) WITH ORDINALITY AS u(id, position)
                    ORDER BY id, position) o ON o.id=s.external_id
         WHERE sm.id=m.id AND m.user_id=$1 AND m.deleted_at IS NULL",
    )
    .bind(principal.user.id)
    .bind(&input.spaces)
    .execute(pool(&state)?)
    .await
    .map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn create_space(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(input): Json<NameInput>,
) -> Result<(StatusCode, Json<Space>), ApiError> {
    let name = space_name(&input.name)?;
    let pool = pool(&state)?;
    let mut tx = pool.begin().await.map_err(database_error)?;
    lock_onboarded_user(&mut tx, principal.user.id).await?;
    let (owned, memberships): (i64, i64) = sqlx::query_as(
        "SELECT
           (SELECT count(*) FROM public.spaces WHERE owner_id = $1 AND deleted_at IS NULL),
           (SELECT count(*) FROM public.space_members sm JOIN public.spaces s ON s.id = sm.space_id WHERE sm.user_id = $1 AND sm.deleted_at IS NULL AND s.deleted_at IS NULL)",
    )
    .bind(principal.user.id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if owned >= state.config.space_limits.owned_spaces
        || memberships >= state.config.space_limits.total_spaces
    {
        return Err(conflict("space limit reached"));
    }
    let id = random_id(12);
    let internal: i64 = sqlx::query_scalar(
        "INSERT INTO public.spaces (external_id, name, owner_id) VALUES ($1,$2,$3) RETURNING id",
    )
    .bind(&id)
    .bind(&name)
    .bind(principal.user.id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    sqlx::query("INSERT INTO public.space_members (space_id,user_id) VALUES ($1,$2)")
        .bind(internal)
        .bind(principal.user.id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    sqlx::query("INSERT INTO public.space_roles(external_id,space_id,name,position,permissions,everyone) VALUES($1,$2,'@everyone',0,$3,true)")
        .bind(&id)
        .bind(internal)
        .bind(permissions::EVERYONE_DEFAULT)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    let general: i64 = sqlx::query_scalar("INSERT INTO public.channels (external_id,space_id,name) VALUES ($1,$2,'general') RETURNING id")
        .bind(random_id(12))
        .bind(internal)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
    sqlx::query("UPDATE public.spaces SET join_channel_id=$2 WHERE id=$1")
        .bind(internal)
        .bind(general)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2)")
        .bind(general)
        .bind(principal.user.id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    Ok((
        StatusCode::CREATED,
        Json(Space {
            id,
            name,
            owner_id: principal.user.external_id,
            icon_asset: None,
            official: false,
            permissions: Some(permissions::ALL.to_string()),
        }),
    ))
}

async fn get_space(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let row: (i64, String, String, String, Option<String>, bool, Option<String>, i64) = sqlx::query_as(
        "SELECT s.id,s.name,s.external_id,o.external_id,s.icon_asset,s.official,
                (SELECT c.external_id FROM public.channels c WHERE c.id=s.join_channel_id AND c.deleted_at IS NULL AND NOT c.private),
                public.space_permissions(s.id,$2)
         FROM public.spaces s
         JOIN public.users o ON o.id=s.owner_id
         WHERE s.external_id=$1 AND s.deleted_at IS NULL AND NOT s.demo
           AND EXISTS (SELECT 1 FROM public.space_members WHERE space_id=s.id AND user_id=$2 AND deleted_at IS NULL)",
    )
    .bind(&space)
    .bind(principal.user.id)
    .fetch_optional(pool)
    .await
    .map_err(database_error)?
    .ok_or_else(not_found)?;
    let space_id = row.0;
    let space_bits = row.7;
    let user_id = principal.user.id;
    let channels_fut = async {
        // Reuse the space permissions already computed above instead of calling
        // `public.channel_permissions()` (and `space_permissions()`) per channel.
        // Administrators hold every channel permission directly; non-admins
        // resolve @everyone/role/member overwrites and private grants set-wise
        // with the exact same bitmask formula as `public.channel_permissions`.
        let rows = if (space_bits & permissions::ADMINISTRATOR) != 0 && (space_bits & 1) != 0 {
            sqlx::query_as::<_, (String, String, String, bool, bool, Option<String>, i64)>(sqlx::AssertSqlSafe(format!(
                "SELECT c.external_id,s.external_id,c.name,c.private,
                 EXISTS(SELECT 1 FROM public.channel_joins WHERE channel_id=c.id AND user_id=$2 AND deleted_at IS NULL),
                 {CHANNEL_CATEGORY},$3::bigint
                 FROM public.channels c
                 JOIN public.spaces s ON s.id=c.space_id
                 WHERE c.space_id=$1 AND c.deleted_at IS NULL
                 ORDER BY c.id",
            )))
            .bind(space_id)
            .bind(user_id)
            .bind(space_bits)
            .fetch_all(pool)
            .await
            .map_err(database_error)?
        } else {
            sqlx::query_as::<_, (String, String, String, bool, bool, Option<String>, i64)>(sqlx::AssertSqlSafe(format!(
                "WITH space_channels AS (
                     SELECT c.id,c.external_id,c.space_id,c.name,c.private,c.category_id
                     FROM public.channels c
                     WHERE c.space_id=$1 AND c.deleted_at IS NULL
                 ), my_roles AS (
                     SELECT mr.role_id
                     FROM public.space_member_roles mr
                     JOIN public.space_roles r ON r.id=mr.role_id AND NOT r.everyone AND r.deleted_at IS NULL
                     WHERE mr.space_id=$1 AND mr.user_id=$2 AND mr.deleted_at IS NULL
                 ), everyone_ow AS (
                     SELECT o.channel_id, COALESCE(max(o.allow), 0) AS allow, COALESCE(max(o.deny), 0) AS deny
                     FROM public.channel_overwrites o
                     JOIN space_channels c ON c.id=o.channel_id
                     JOIN public.space_roles r ON r.id=o.role_id AND r.everyone AND r.deleted_at IS NULL
                     WHERE o.deleted_at IS NULL
                     GROUP BY o.channel_id
                 ), role_ow AS (
                     SELECT o.channel_id, COALESCE(bit_or(o.allow), 0) AS allow, COALESCE(bit_or(o.deny), 0) AS deny
                     FROM public.channel_overwrites o
                     JOIN space_channels c ON c.id=o.channel_id
                     JOIN my_roles mr ON mr.role_id=o.role_id
                     WHERE o.deleted_at IS NULL
                     GROUP BY o.channel_id
                 ), member_ow AS (
                     SELECT o.channel_id, COALESCE(max(o.allow), 0) AS allow, COALESCE(max(o.deny), 0) AS deny
                     FROM public.channel_overwrites o
                     JOIN space_channels c ON c.id=o.channel_id
                     WHERE o.user_id=$2 AND o.deleted_at IS NULL
                     GROUP BY o.channel_id
                 ), private_grants AS (
                     SELECT DISTINCT cm.channel_id
                     FROM public.channel_members cm
                     JOIN space_channels c ON c.id=cm.channel_id AND c.private
                     WHERE cm.user_id=$2 AND cm.deleted_at IS NULL
                 ), resolved AS (
                     SELECT c.id,c.external_id,c.space_id,c.name,c.private,c.category_id,
                            CASE
                                WHEN f.bits & 1 = 0 THEN 0::bigint
                                WHEN f.bits & 2 = 0 THEN f.bits & ~20::bigint
                                ELSE f.bits
                            END
                            -- The app-review account only reads spaces it doesn't own.
                            & CASE WHEN EXISTS(SELECT 1 FROM public.users WHERE id=$2 AND review_account)
                                   THEN 1::bigint ELSE -1::bigint END AS bits
                     FROM space_channels c
                     LEFT JOIN everyone_ow e ON e.channel_id=c.id
                     LEFT JOIN role_ow ro ON ro.channel_id=c.id
                     LEFT JOIN member_ow mo ON mo.channel_id=c.id
                     LEFT JOIN private_grants pg ON pg.channel_id=c.id
                     CROSS JOIN LATERAL (
                         SELECT ((((( $3::bigint & ~(COALESCE(e.deny, 0) | CASE WHEN c.private THEN 1::bigint ELSE 0::bigint END))
                                    | COALESCE(e.allow, 0))
                                   & ~COALESCE(ro.deny, 0))
                                  | COALESCE(ro.allow, 0))
                                 & ~COALESCE(mo.deny, 0))
                                | COALESCE(mo.allow, 0)
                                | CASE WHEN pg.channel_id IS NOT NULL THEN 1::bigint ELSE 0::bigint END AS bits
                     ) f
                 )
                 SELECT c.external_id,s.external_id,c.name,c.private,
                 EXISTS(SELECT 1 FROM public.channel_joins WHERE channel_id=c.id AND user_id=$2 AND deleted_at IS NULL),
                 {CHANNEL_CATEGORY},c.bits
                 FROM resolved c
                 JOIN public.spaces s ON s.id=c.space_id
                 WHERE c.bits & 1 <> 0
                 ORDER BY c.id",
            )))
            .bind(space_id)
            .bind(user_id)
            .bind(space_bits)
            .fetch_all(pool)
            .await
            .map_err(database_error)?
        };
        Ok::<Vec<Channel>, ApiError>(
            rows.into_iter()
                .map(
                    |(id, space_id, name, private, joined, category_id, bits)| Channel {
                        id,
                        space_id,
                        name,
                        private,
                        joined,
                        category_id,
                        permissions: Some(bits.to_string()),
                    },
                )
                .collect(),
        )
    };
    let categories_fut = async {
        let rows = sqlx::query_as::<_, (String, String, Option<String>)>(
            "SELECT external_id,name,emoji FROM public.channel_categories WHERE space_id=$1 AND deleted_at IS NULL ORDER BY id",
        )
        .bind(space_id)
        .fetch_all(pool)
        .await
        .map_err(database_error)?;
        Ok::<Vec<Category>, ApiError>(
            rows.into_iter()
                .map(|(id, name, emoji)| Category { id, name, emoji })
                .collect(),
        )
    };
    let invitations_fut = async {
        let rows = sqlx::query_as::<_, (String, String, String, String)>(
            "SELECT c.external_id,c.name,u.username,u.display_name FROM public.channel_invitations i
             JOIN public.channels c ON c.id=i.channel_id JOIN public.spaces s ON s.id=c.space_id
             JOIN public.users u ON u.id=s.owner_id
             WHERE c.space_id=$1 AND i.user_id=$2 AND c.private AND c.deleted_at IS NULL
               AND i.status='pending' AND i.updated_at > now()-interval '7 days'
               AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.deleted_at IS NULL
                 AND ((b.blocker_id=$2 AND b.blocked_id=s.owner_id) OR (b.blocker_id=s.owner_id AND b.blocked_id=$2)))
             ORDER BY i.updated_at,c.id",
        )
        .bind(space_id)
        .bind(user_id)
        .fetch_all(pool)
        .await
        .map_err(database_error)?;
        Ok::<Vec<Value>, ApiError>(
            rows.into_iter()
                .map(|(id, name, username, display_name)| {
                    json!({
                        "channel": Channel {
                            id,
                            space_id: space.clone(),
                            name,
                            private: true,
                            joined: false,
                            category_id: None,
                            permissions: None,
                        },
                        "inviter": { "username": username, "displayName": display_name }
                    })
                })
                .collect(),
        )
    };
    // Run independent read queries in two small concurrent batches to cut
    // round-trip latency without exhausting the 5-connection pool.
    let (channels, categories, invitations) =
        tokio::try_join!(channels_fut, categories_fut, invitations_fut)?;
    let private_channels: Vec<&str> = channels
        .iter()
        .filter(|channel| channel.private)
        .map(|channel| channel.id.as_str())
        .collect();
    // Who can read each private channel you can see (Administrators and grants),
    // so member lists can lead with the channel's own people. Skip the query
    // entirely when no visible channels are private; otherwise reuse the
    // already-authorized private channel IDs and pre-filter candidate viewers.
    let channel_members_fut = async {
        if private_channels.is_empty() {
            return Ok::<serde_json::Map<String, Value>, ApiError>(serde_json::Map::new());
        }
        let rows = sqlx::query_as::<_, (String, Vec<String>)>(
            "WITH target_channels AS MATERIALIZED (
                 SELECT c.id, c.external_id, c.space_id, s.owner_id
                 FROM public.channels c
                 JOIN public.spaces s ON s.id = c.space_id
                 WHERE c.space_id = $1 AND c.external_id = ANY($2) AND c.private AND c.deleted_at IS NULL
             ), everyone_role AS MATERIALIZED (
                 SELECT COALESCE(
                     (SELECT r.permissions FROM public.space_roles r
                      WHERE r.space_id = $1 AND r.everyone AND r.deleted_at IS NULL),
                     33555391::bigint
                 ) AS perms
             ), everyone_ow AS MATERIALIZED (
                 SELECT o.channel_id,
                        COALESCE(max(o.allow), 0::bigint) AS allow,
                        COALESCE(max(o.deny), 0::bigint) AS deny
                 FROM public.channel_overwrites o
                 JOIN target_channels c ON c.id = o.channel_id
                 JOIN public.space_roles r ON r.id = o.role_id AND r.everyone AND r.deleted_at IS NULL
                 WHERE o.deleted_at IS NULL
                 GROUP BY o.channel_id
             ), space_users AS MATERIALIZED (
                 SELECT u.id, u.external_id
                 FROM public.space_members sm
                 JOIN public.users u ON u.id = sm.user_id AND u.deleted_at IS NULL
                 WHERE sm.space_id = $1 AND sm.deleted_at IS NULL
             ), user_space_bits AS MATERIALIZED (
                 SELECT su.id AS user_id,
                        er.perms | COALESCE(bit_or(r.permissions), 0::bigint) AS base_bits
                 FROM space_users su
                 CROSS JOIN everyone_role er
                 LEFT JOIN public.space_member_roles mr
                   ON mr.space_id = $1 AND mr.user_id = su.id AND mr.deleted_at IS NULL
                 LEFT JOIN public.space_roles r ON r.id = mr.role_id AND r.deleted_at IS NULL
                 GROUP BY su.id, er.perms
             ), role_ow AS MATERIALIZED (
                 SELECT o.channel_id, mr.user_id,
                        COALESCE(bit_or(o.allow), 0::bigint) AS allow,
                        COALESCE(bit_or(o.deny), 0::bigint) AS deny
                 FROM public.channel_overwrites o
                 JOIN target_channels c ON c.id = o.channel_id
                 JOIN public.space_roles r ON r.id = o.role_id AND NOT r.everyone AND r.deleted_at IS NULL
                 JOIN public.space_member_roles mr
                   ON mr.space_id = $1 AND mr.role_id = o.role_id AND mr.deleted_at IS NULL
                 WHERE o.deleted_at IS NULL
                 GROUP BY o.channel_id, mr.user_id
             ), member_ow AS MATERIALIZED (
                 SELECT o.channel_id, o.user_id,
                        COALESCE(max(o.allow), 0::bigint) AS allow,
                        COALESCE(max(o.deny), 0::bigint) AS deny
                 FROM public.channel_overwrites o
                 JOIN target_channels c ON c.id = o.channel_id
                 WHERE o.user_id IS NOT NULL AND o.deleted_at IS NULL
                 GROUP BY o.channel_id, o.user_id
             ), private_grants AS MATERIALIZED (
                 SELECT cm.channel_id, cm.user_id
                 FROM public.channel_members cm
                 JOIN target_channels c ON c.id = cm.channel_id
                 WHERE cm.deleted_at IS NULL
             )
             SELECT c.external_id, ARRAY(
                 SELECT su.external_id
                 FROM space_users su
                 JOIN user_space_bits usb ON usb.user_id = su.id
                 LEFT JOIN everyone_ow eow ON eow.channel_id = c.id
                 LEFT JOIN role_ow ro ON ro.channel_id = c.id AND ro.user_id = su.id
                 LEFT JOIN member_ow mow ON mow.channel_id = c.id AND mow.user_id = su.id
                 LEFT JOIN private_grants pg ON pg.channel_id = c.id AND pg.user_id = su.id
                 WHERE su.id = c.owner_id
                    OR (usb.base_bits & 65536::bigint) <> 0
                    OR (((((((((usb.base_bits & ~(COALESCE(eow.deny, 0::bigint) | 1::bigint))
                               | COALESCE(eow.allow, 0::bigint))
                              & ~COALESCE(ro.deny, 0::bigint))
                             | COALESCE(ro.allow, 0::bigint))
                            & ~COALESCE(mow.deny, 0::bigint))
                           | COALESCE(mow.allow, 0::bigint))
                          | CASE WHEN pg.user_id IS NOT NULL THEN 1::bigint ELSE 0::bigint END) & 1::bigint) <> 0)
                 ORDER BY su.id)
             FROM target_channels c",
        )
        .bind(space_id)
        .bind(&private_channels)
        .fetch_all(pool)
        .await
        .map_err(database_error)?;
        Ok::<serde_json::Map<String, Value>, ApiError>(
            rows.into_iter()
                .map(|(channel, ids)| (channel, json!(ids)))
                .collect(),
        )
    };
    let (members, roles, channel_members) = tokio::try_join!(
        members(pool, space_id, None, None, MEMBER_PAGE),
        roles::space_roles(pool, space_id),
        channel_members_fut,
    )?;
    let member_count = if (members.len() as i64) < MEMBER_PAGE {
        members.len() as i64
    } else {
        member_count(pool, space_id).await?
    };
    Ok(Json(
        json!({"space":Space{id:row.2,name:row.1,owner_id:row.3,icon_asset:row.4,official:row.5,permissions:Some(row.7.to_string())},"channels":channels,"categories":categories,"roles":roles,"members":members,"channelMembers":channel_members,"channelInvitations":invitations,"joinChannelId":row.6,"memberCount":member_count}),
    ))
}

/// `GET /api/spaces/{space}`: a large, frequent page, so its pictures are
/// signed here rather than by reparsing it in `sign_picture_urls`.
async fn get_space_signed(
    State(state): State<AppState>,
    principal: Extension<Principal>,
    space: Path<String>,
) -> Result<axum::response::Response, ApiError> {
    let signer = state.chat.as_ref().and_then(|chat| chat.cdn.clone());
    let Json(detail) = get_space(State(state), principal, space).await?;
    Ok(crate::pictures::signed_json(detail, signer.as_deref()))
}

async fn rename_space(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    Json(input): Json<NameInput>,
) -> Result<Json<Space>, ApiError> {
    let name = space_name(&input.name)?;
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let internal = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_SPACE,
    )
    .await?;
    let old_name: String = sqlx::query_scalar("SELECT name FROM public.spaces WHERE id=$1")
        .bind(internal)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
    let (id, owner_id, icon_asset, official, held): (String, String, Option<String>, bool, i64) = sqlx::query_as(
        "UPDATE public.spaces s SET name=$2 FROM public.users o WHERE s.id=$1 AND o.id=s.owner_id
         RETURNING s.external_id,o.external_id,s.icon_asset,s.official,public.space_permissions(s.id,$3)",
    )
    .bind(internal)
    .bind(&name)
    .bind(principal.user.id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if old_name != name {
        roles::audit(
            &mut tx,
            internal,
            principal.user.id,
            "space.update",
            (&id, &name),
            json!([{"key":"name","old":old_name,"new":name}]),
        )
        .await?;
    }
    tx.commit().await.map_err(database_error)?;
    crate::profiles::space_changed(&state, internal);
    Ok(Json(Space {
        id,
        name,
        owner_id,
        icon_asset,
        official,
        permissions: Some(held.to_string()),
    }))
}

/// A space as the spaces list shows it, for picture changes.
pub(crate) async fn summary(pool: &PgPool, space: i64) -> Result<Value, ApiError> {
    let (id, name, owner_id, icon_asset, official): (String, String, String, Option<String>, bool) =
        sqlx::query_as(
            "SELECT s.external_id,s.name,o.external_id,s.icon_asset,s.official FROM public.spaces s
             JOIN public.users o ON o.id=s.owner_id WHERE s.id=$1 AND s.deleted_at IS NULL",
        )
        .bind(space)
        .fetch_optional(pool)
        .await
        .map_err(database_error)?
        .ok_or_else(not_found)?;
    Ok(json!(Space {
        id,
        name,
        owner_id,
        icon_asset,
        official,
        permissions: None,
    }))
}

async fn scrub_channel_forwards(state: &AppState, channels: &[i64]) {
    if channels.is_empty() {
        return;
    }
    let Ok(pool) = pool(state) else {
        return;
    };
    let Ok(mut tx) = pool.begin().await else {
        return;
    };
    let sources: Vec<String> = match sqlx::query_scalar(
        "SELECT DISTINCT s.external_id
         FROM public.messages f
         JOIN public.messages s ON s.id=f.forward_source_id
         WHERE s.channel_id=ANY($1) AND f.deleted_at IS NULL",
    )
    .bind(channels)
    .fetch_all(&mut *tx)
    .await
    {
        Ok(sources) => sources,
        Err(_) => return,
    };
    if sources.is_empty() {
        return;
    }
    let _ = sqlx::query(
        "UPDATE public.channel_events e
         SET payload=jsonb_set(e.payload,'{message,forward}',jsonb_build_object('message',NULL,'seq','0'))
         FROM public.messages f
         JOIN public.messages s ON s.id=f.forward_source_id
         WHERE s.channel_id=ANY($1) AND e.channel_id=f.channel_id AND e.seq>=f.channel_seq
           AND e.payload->'message'->>'id'=f.external_id
           AND jsonb_typeof(e.payload->'message'->'forward')='object'",
    )
    .bind(channels)
    .execute(&mut *tx)
    .await;
    if crate::chat::forwarding::project_sources(&mut tx, &sources)
        .await
        .is_ok_and(|projected| projected)
        && tx.commit().await.is_ok()
    {
        crate::chat::wake(state, true);
    }
}

async fn delete_space(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let id = owner_space(&mut tx, &space, principal.user.id).await?;
    let deleted_channels: Vec<i64> = sqlx::query_scalar(
        "UPDATE public.channels SET deleted_at=now() WHERE space_id=$1 AND deleted_at IS NULL RETURNING id",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_error)?;
    sqlx::query("UPDATE public.spaces SET deleted_at=now() WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    scrub_channel_forwards(&state, &deleted_channels).await;
    crate::profiles::detail_changed(&state, id);
    Ok(StatusCode::NO_CONTENT)
}

async fn create_channel(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    Json(input): Json<ChannelInput>,
) -> Result<(StatusCode, Json<Channel>), ApiError> {
    let name = channel_name(&input.name)?;
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_CHANNELS,
    )
    .await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM public.channels WHERE space_id=$1 AND deleted_at IS NULL",
    )
    .bind(space_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if count >= state.config.space_limits.channels_per_space {
        return Err(conflict("channel limit reached"));
    }
    let category = match input.category.as_deref() {
        Some(category) => Some(space_category(&mut tx, space_id, category).await?),
        None => None,
    };
    let id = random_id(12);
    let internal: i64 = sqlx::query_scalar(
        "INSERT INTO public.channels (external_id,space_id,name,private,category_id) VALUES ($1,$2,$3,$4,$5) RETURNING id",
    )
    .bind(&id)
    .bind(space_id)
    .bind(name)
    .bind(input.private)
    .bind(category)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| constraint_or_database(error, "channel name already exists"))?;
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2)")
        .bind(internal)
        .bind(principal.user.id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    roles::audit_channel(
        &mut tx,
        space_id,
        internal,
        principal.user.id,
        "channel.create",
        (&id, name),
        json!([{"key":"private","old":null,"new":input.private}]),
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok((
        StatusCode::CREATED,
        Json(Channel {
            id,
            space_id: space,
            name: name.to_owned(),
            private: input.private,
            joined: true,
            category_id: category.and(input.category),
            permissions: None,
        }),
    ))
}

async fn update_channel(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, channel)): Path<(String, String)>,
    Json(input): Json<ChannelInput>,
) -> Result<Json<Channel>, ApiError> {
    let name = channel_name(&input.name)?;
    if input.category.is_some() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "move channels with their category route",
        ));
    }
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_CHANNELS,
    )
    .await?;
    let (channel_id, old_name, was_private): (i64, String, bool) = sqlx::query_as("SELECT id,name,private FROM public.channels WHERE external_id=$1 AND space_id=$2 AND deleted_at IS NULL AND public.can_view_channel(id,$3) FOR UPDATE")
        .bind(&channel).bind(space_id).bind(principal.user.id).fetch_optional(&mut *tx).await.map_err(database_error)?.ok_or_else(not_found)?;
    sqlx::query("UPDATE public.channels SET name=$3,private=$4 WHERE external_id=$1 AND space_id=$2 AND deleted_at IS NULL")
        .bind(&channel).bind(space_id).bind(name).bind(input.private).execute(&mut *tx).await.map_err(|error| constraint_or_database(error,"channel name already exists"))?;
    let mut changes = Vec::new();
    if old_name != name {
        changes.push(json!({"key":"name","old":old_name,"new":name}));
    }
    if was_private != input.private {
        changes.push(json!({"key":"private","old":was_private,"new":input.private}));
    }
    if !changes.is_empty() {
        roles::audit_channel(
            &mut tx,
            space_id,
            channel_id,
            principal.user.id,
            "channel.update",
            (&channel, name),
            Value::Array(changes),
        )
        .await?;
    }
    let (joined, category_id): (bool, Option<String>) = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT EXISTS(SELECT 1 FROM public.channel_joins cj WHERE cj.channel_id=c.id AND cj.user_id=$2 AND cj.deleted_at IS NULL),{CHANNEL_CATEGORY} FROM public.channels c WHERE c.external_id=$1")))
        .bind(&channel).bind(principal.user.id).fetch_one(&mut *tx).await.map_err(database_error)?;
    if !input.private {
        sqlx::query("UPDATE public.channel_invitations SET status='revoked',updated_at=now() WHERE channel_id=(SELECT id FROM public.channels WHERE external_id=$1) AND status='pending'")
            .bind(&channel).execute(&mut *tx).await.map_err(database_error)?;
    }
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok(Json(Channel {
        id: channel,
        space_id: space,
        name: name.to_owned(),
        private: input.private,
        joined,
        category_id,
        permissions: None,
    }))
}

async fn create_category(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    Json(input): Json<CategoryInput>,
) -> Result<(StatusCode, Json<Category>), ApiError> {
    let name = category_name(&input.name)?;
    let emoji = category_emoji(input.emoji.as_deref())?;
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_CHANNELS,
    )
    .await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM public.channel_categories WHERE space_id=$1 AND deleted_at IS NULL",
    )
    .bind(space_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if count >= CATEGORIES_PER_SPACE {
        return Err(conflict("category limit reached"));
    }
    let id = random_id(12);
    sqlx::query(
        "INSERT INTO public.channel_categories (external_id,space_id,name,emoji) VALUES ($1,$2,$3,$4)",
    )
    .bind(&id)
    .bind(space_id)
    .bind(&name)
    .bind(emoji)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    let changes = match emoji {
        Some(emoji) => json!([{"key":"emoji","old":null,"new":emoji}]),
        None => json!([]),
    };
    roles::audit(
        &mut tx,
        space_id,
        principal.user.id,
        "category.create",
        (&id, &name),
        changes,
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok((
        StatusCode::CREATED,
        Json(Category {
            id,
            name,
            emoji: emoji.map(str::to_owned),
        }),
    ))
}

async fn update_category(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, category)): Path<(String, String)>,
    Json(input): Json<CategoryInput>,
) -> Result<Json<Category>, ApiError> {
    let name = category_name(&input.name)?;
    let emoji = category_emoji(input.emoji.as_deref())?;
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_CHANNELS,
    )
    .await?;
    let id = space_category(&mut tx, space_id, &category).await?;
    let (old_name, old_emoji): (String, Option<String>) =
        sqlx::query_as("SELECT name, emoji FROM public.channel_categories WHERE id=$1 FOR UPDATE")
            .bind(id)
            .fetch_one(&mut *tx)
            .await
            .map_err(database_error)?;
    sqlx::query("UPDATE public.channel_categories SET name=$2,emoji=$3 WHERE id=$1")
        .bind(id)
        .bind(&name)
        .bind(emoji)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    let mut changes = Vec::new();
    if old_name != name {
        changes.push(json!({"key":"name","old":old_name,"new":name}));
    }
    if old_emoji.as_deref() != emoji {
        changes.push(json!({"key":"emoji","old":old_emoji,"new":emoji}));
    }
    if !changes.is_empty() {
        roles::audit(
            &mut tx,
            space_id,
            principal.user.id,
            "category.update",
            (&category, &name),
            Value::Array(changes),
        )
        .await?;
    }
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok(Json(Category {
        id: category,
        name,
        emoji: emoji.map(str::to_owned),
    }))
}

/// Removes a category. Its channels stay and list as uncategorized.
async fn delete_category(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, category)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_CHANNELS,
    )
    .await?;
    let id = space_category(&mut tx, space_id, &category).await?;
    let old_name: String = sqlx::query_scalar(
        "UPDATE public.channel_categories SET deleted_at=now() WHERE id=$1 RETURNING name",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    roles::audit(
        &mut tx,
        space_id,
        principal.user.id,
        "category.delete",
        (&category, &old_name),
        json!([]),
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok(StatusCode::NO_CONTENT)
}

/// Lists a channel under a category, or under none with `null`.
async fn set_channel_category(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, channel)): Path<(String, String)>,
    Json(input): Json<ChannelCategoryInput>,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_CHANNELS,
    )
    .await?;
    let category: Option<(i64, String)> = match input.category.as_deref() {
        Some(category) => {
            let cid = space_category(&mut tx, space_id, category).await?;
            let cname: String =
                sqlx::query_scalar("SELECT name FROM public.channel_categories WHERE id=$1")
                    .bind(cid)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(database_error)?;
            Some((cid, cname))
        }
        None => None,
    };
    let existing: Option<(i64, String, Option<i64>, Option<String>)> = sqlx::query_as(
        "SELECT c.id, c.name, c.category_id, cat.name
         FROM public.channels c
         LEFT JOIN public.channel_categories cat ON cat.id=c.category_id AND cat.deleted_at IS NULL
         WHERE c.external_id=$1 AND c.space_id=$2 AND c.deleted_at IS NULL AND public.can_view_channel(c.id,$3)
         FOR UPDATE OF c",
    )
    .bind(&channel)
    .bind(space_id)
    .bind(principal.user.id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    let (channel_id, channel_name, old_cat_id, old_cat_name) = existing.ok_or_else(not_found)?;
    let new_cat_id = category.as_ref().map(|(id, _)| *id);
    let new_cat_name = category.as_ref().map(|(_, name)| name.as_str());
    sqlx::query("UPDATE public.channels SET category_id=$2 WHERE id=$1")
        .bind(channel_id)
        .bind(new_cat_id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    if old_cat_id != new_cat_id {
        roles::audit_channel(
            &mut tx,
            space_id,
            channel_id,
            principal.user.id,
            "channel.category",
            (&channel, &channel_name),
            json!([{"key":"category","old":old_cat_name,"new":new_cat_name}]),
        )
        .await?;
    }
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_channel(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, channel)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_CHANNELS,
    )
    .await?;
    let (deleted_id, deleted): (i64, String) = sqlx::query_as("UPDATE public.channels SET deleted_at=now() WHERE external_id=$1 AND space_id=$2 AND deleted_at IS NULL AND public.can_view_channel(id,$3) RETURNING id, name")
        .bind(&channel).bind(space_id).bind(principal.user.id).fetch_optional(&mut *tx).await.map_err(database_error)?.ok_or_else(not_found)?;
    roles::audit_channel(
        &mut tx,
        space_id,
        deleted_id,
        principal.user.id,
        "channel.delete",
        (&channel, &deleted),
        json!([]),
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    scrub_channel_forwards(&state, &[deleted_id]).await;
    crate::profiles::detail_changed(&state, space_id);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MembersQuery {
    after: Option<String>,
    q: Option<String>,
    limit: Option<i64>,
}

fn next_member_cursor(page: &[Member], has_more: bool) -> Option<String> {
    if !has_more {
        return None;
    }
    if page.len() == 1 && page[0].owner {
        return Some(String::new());
    }
    page.last().map(|member| member.username.clone())
}

/// A page of members: `next` is the cursor for the following page, null at the end.
async fn list_members_signed(
    State(state): State<AppState>,
    principal: Extension<Principal>,
    space: Path<String>,
    query: axum::extract::Query<MembersQuery>,
) -> Result<axum::response::Response, ApiError> {
    let signer = state.chat.as_ref().and_then(|chat| chat.cdn.clone());
    let Json(value) = list_members(State(state), principal, space, query).await?;
    Ok(crate::pictures::signed_json(value, signer.as_deref()))
}

async fn list_members(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    axum::extract::Query(query): axum::extract::Query<MembersQuery>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let id = accessible_space(pool, &space, principal.user.id).await?;
    let limit = query.limit.unwrap_or(MEMBER_PAGE).clamp(1, MEMBER_PAGE);
    let search = query.q.as_deref().filter(|q| !q.trim().is_empty());
    if search.is_some_and(|q| q.chars().count() > 64) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "search too long"));
    }
    let (mut page, total) = if query.after.is_none() && search.is_none() {
        let page = members(pool, id, None, None, limit + 1).await?;
        let total = if page.len() as i64 <= limit {
            page.len() as i64
        } else {
            member_count(pool, id).await?
        };
        (page, total)
    } else {
        tokio::try_join!(
            members(pool, id, query.after.as_deref(), search, limit + 1),
            member_count(pool, id),
        )?
    };
    let has_more = page.len() as i64 > limit;
    page.truncate(limit as usize);
    let next = next_member_cursor(&page, has_more);
    Ok(Json(
        json!({"members":page,"next":next,"memberCount":total}),
    ))
}

async fn add_space_member(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    Json(input): Json<MemberInput>,
) -> Result<(StatusCode, Json<Member>), ApiError> {
    let pool = pool(&state)?;
    // Authorize before revealing account lookup errors. Charge attempts outside
    // the invite transaction so errors/rollbacks cannot bypass the shared limit.
    permitted_space(pool, &space, principal.user.id, permissions::CREATE_INVITES).await?;
    invite_rate_limit(pool, principal.user.id).await?;
    let mut tx = pool.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::CREATE_INVITES,
    )
    .await?;
    let member = find_user_for_update(&mut tx, &input.username).await?;
    ensure_invitee_allows(&mut tx, member.0, principal.user.id).await?;
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM public.space_members WHERE space_id=$1 AND user_id=$2 AND deleted_at IS NULL)",
    )
    .bind(space_id)
    .bind(member.0)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if exists {
        return Err(conflict("user already in space"));
    }
    let previous: Option<(String, bool, bool)> = sqlx::query_as(
        "SELECT status,updated_at > now()-interval '7 days',updated_at > now()-interval '24 hours'
         FROM public.space_invitations WHERE space_id=$1 AND user_id=$2",
    )
    .bind(space_id)
    .bind(member.0)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    if let Some((status, live, recent)) = previous {
        if status == "pending" && live {
            return Err(conflict("user already invited"));
        }
        if status != "pending" && recent {
            return Err(conflict("invitation cooldown; try again after 24 hours"));
        }
    }
    let (received,sent): (i64,i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE i.user_id=$1 AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.blocker_id=$1 AND b.blocked_id=s.owner_id AND b.deleted_at IS NULL)),
                count(*) FILTER (WHERE i.space_id=$2)
         FROM public.space_invitations i JOIN public.spaces s ON s.id=i.space_id
         WHERE i.status='pending' AND i.updated_at > now()-interval '7 days' AND s.deleted_at IS NULL
           AND (i.user_id=$1 OR i.space_id=$2)",
    ).bind(member.0).bind(space_id).fetch_one(&mut *tx).await.map_err(database_error)?;
    if received >= 50 || sent >= 100 {
        return Err(conflict("pending invitation limit reached"));
    }
    sqlx::query(
        "INSERT INTO public.space_invitations(space_id,user_id,status) VALUES($1,$2,'pending')
        ON CONFLICT(space_id,user_id) DO UPDATE SET status='pending',updated_at=now()",
    )
    .bind(space_id)
    .bind(member.0)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    let notified = crate::push::consent(
        &mut tx,
        member.0,
        principal.user.id,
        "space.invitation",
        Some(space_id),
        None,
    )
    .await
    .map_err(database_error)?;
    let admin = crate::feedback::team_member(&mut tx, Some(member.0)).await?;
    roles::audit(
        &mut tx,
        space_id,
        principal.user.id,
        "member.invite",
        (&member.1, &member.4),
        json!([]),
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    crate::push::announce(state.chat.as_ref(), notified);
    Ok((
        StatusCode::CREATED,
        Json(Member {
            id: member.1,
            avatar_id: member.2,
            avatar_asset: member.5,
            username: member.3,
            display_name: member.4,
            owner: member.0 == principal.user.id,
            admin,
            role_ids: Vec::new(),
        }),
    ))
}

async fn invite_rate_limit<'a>(
    executor: impl sqlx::Executor<'a, Database = Postgres>,
    user: i64,
) -> Result<(), ApiError> {
    let attempts: i32 = sqlx::query_scalar(
        "INSERT INTO public.space_invite_limits(user_id) VALUES($1)
         ON CONFLICT(user_id) DO UPDATE SET
           attempts=CASE WHEN space_invite_limits.window_start <= now()-interval '10 minutes' THEN 1
                         ELSE LEAST(space_invite_limits.attempts+1,21) END,
           window_start=CASE WHEN space_invite_limits.window_start <= now()-interval '10 minutes' THEN now()
                             ELSE space_invite_limits.window_start END
         RETURNING attempts",
    ).bind(user).fetch_one(executor).await.map_err(database_error)?;
    if attempts > 20 {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many invitation attempts; try again in 10 minutes",
        ));
    }
    Ok(())
}

async fn list_invitations(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
) -> Result<Json<Value>, ApiError> {
    // A read: check ownership without the exclusive space lock that writers
    // take, which would stall every send in the space behind this request.
    let pool = pool(&state)?;
    let id = permitted_space(
        pool,
        &space,
        principal.user.id,
        permissions::VIEW_SETTINGS | permissions::CREATE_INVITES | permissions::MANAGE_INVITES,
    )
    .await?;
    let rows: Vec<Member> = sqlx::query_as::<_, (String, i16, Option<String>, String, String, bool)>(
        "SELECT u.external_id,u.avatar_id,u.avatar_asset,u.username,u.display_name,EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=u.id AND f.deleted_at IS NULL) FROM public.space_invitations i
         JOIN public.users u ON u.id=i.user_id WHERE i.space_id=$1 AND i.status='pending'
           AND i.updated_at > now()-interval '7 days' AND u.deleted_at IS NULL
         ORDER BY i.updated_at,u.id",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(database_error)?
    .into_iter()
    .map(|(id, avatar_id, avatar_asset, username, display_name, admin)| Member {
        id,
        avatar_id,
        avatar_asset,
        username,
        display_name,
        owner: false,
        admin,
        role_ids: Vec::new(),
    })
    .collect();
    Ok(Json(json!({"members":rows})))
}

async fn accept_invitation(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
) -> Result<Json<Space>, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    // The same space -> recipient lock order as invitation/removal operations.
    let (id,name,owner,owner_id,icon_asset,official): (i64,String,i64,String,Option<String>,bool) = sqlx::query_as(
        "SELECT s.id,s.name,s.owner_id,o.external_id,s.icon_asset,s.official FROM public.spaces s JOIN public.users o ON o.id=s.owner_id
         WHERE s.external_id=$1 AND s.deleted_at IS NULL AND NOT s.demo FOR UPDATE OF s",
    ).bind(&space).fetch_optional(&mut *tx).await.map_err(database_error)?.ok_or_else(not_found)?;
    // Invitation changes are serialized on the space row held above. Check for
    // one before the profile so uninvited callers can't probe space existence.
    let pending: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM public.space_invitations WHERE space_id=$1 AND user_id=$2 AND status='pending' AND updated_at > now()-interval '7 days')")
        .bind(id).bind(principal.user.id).fetch_one(&mut *tx).await.map_err(database_error)?;
    // An owner who blocked this account has withdrawn the invitation, as
    // invite links do; answer as for no invitation so the block isn't confirmed.
    let blocked: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM public.user_blocks WHERE blocker_id=$1 AND blocked_id=$2 AND deleted_at IS NULL)")
        .bind(owner).bind(principal.user.id).fetch_one(&mut *tx).await.map_err(database_error)?;
    if !pending || blocked {
        return Err(not_found());
    }
    refuse_review_account(&mut tx, principal.user.id).await?;
    lock_onboarded_user(&mut tx, principal.user.id).await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM public.space_members sm JOIN public.spaces s ON s.id=sm.space_id WHERE sm.user_id=$1 AND sm.deleted_at IS NULL AND s.deleted_at IS NULL")
        .bind(principal.user.id).fetch_one(&mut *tx).await.map_err(database_error)?;
    if count >= state.config.space_limits.total_spaces {
        return Err(conflict("membership limit reached"));
    }
    sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
        .bind(id)
        .bind(principal.user.id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) SELECT id,$2 FROM public.channels WHERE space_id=$1 AND NOT private AND deleted_at IS NULL AND public.can_view_channel(id,$2) ORDER BY (name='general') DESC,id LIMIT 1")
        .bind(id).bind(principal.user.id).execute(&mut *tx).await.map_err(database_error)?;
    sqlx::query("UPDATE public.space_invitations SET status='accepted',updated_at=now(),removed_at=NULL WHERE space_id=$1 AND user_id=$2")
        .bind(id).bind(principal.user.id).execute(&mut *tx).await.map_err(database_error)?;
    official::quiet(&mut tx, id, principal.user.id).await?;
    let joiner_name = principal
        .user
        .display_name
        .as_deref()
        .or(principal.user.username.as_deref())
        .unwrap_or(&principal.user.external_id);
    roles::audit(
        &mut tx,
        id,
        principal.user.id,
        "member.join",
        (&principal.user.external_id, joiner_name),
        json!([{"key":"via","old":null,"new":"invitation"}]),
    )
    .await?;
    let announced = crate::chat::announce_join(&mut tx, id, principal.user.id).await?;
    let held = held_permissions(&mut tx, id, principal.user.id).await?;
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, id);
    crate::chat::wake(&state, announced);
    Ok(Json(Space {
        id: space,
        name,
        owner_id,
        icon_asset,
        official,
        permissions: Some(held.to_string()),
    }))
}

async fn decline_invitation(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let id: i64 = sqlx::query_scalar("SELECT id FROM public.spaces WHERE external_id=$1 AND deleted_at IS NULL AND NOT demo FOR UPDATE")
        .bind(space).fetch_optional(&mut *tx).await.map_err(database_error)?.ok_or_else(not_found)?;
    let changed = sqlx::query("UPDATE public.space_invitations SET status='declined',updated_at=now()
        WHERE space_id=$1 AND user_id=$2 AND status='pending' AND updated_at > now()-interval '7 days'")
        .bind(id).bind(principal.user.id).execute(&mut *tx).await.map_err(database_error)?;
    if changed.rows_affected() != 1 {
        return Err(not_found());
    }
    tx.commit().await.map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn cancel_invitation(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, user)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_INVITES,
    )
    .await?;
    let cancelled: Option<(String, String)> = sqlx::query_as(
        "UPDATE public.space_invitations i SET status='revoked',updated_at=now()
        FROM public.users u WHERE i.space_id=$1 AND i.user_id=u.id AND u.external_id=$2
        AND i.status='pending' AND i.updated_at > now()-interval '7 days'
        RETURNING u.external_id, COALESCE(NULLIF(u.display_name,''), u.username, u.external_id)",
    )
    .bind(id)
    .bind(&user)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    let (target_ext, target_name) = cancelled.ok_or_else(not_found)?;
    roles::audit(
        &mut tx,
        id,
        principal.user.id,
        "member.invite.cancel",
        (&target_ext, &target_name),
        json!([]),
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_space_member(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, user)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let (space_id, owner_id): (i64, i64) = sqlx::query_as(
        "SELECT id,owner_id FROM public.spaces WHERE external_id=$1 AND deleted_at IS NULL AND NOT demo FOR UPDATE",
    )
    .bind(&space)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(not_found)?;
    let target: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM public.users WHERE external_id=$1 AND deleted_at IS NULL",
    )
    .bind(&user)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    let target = target.ok_or_else(not_found)?;
    // Authorize first so outsiders can't learn whether a space exists or who owns it.
    if principal.user.id != target {
        require_held(
            &mut tx,
            space_id,
            principal.user.id,
            permissions::REMOVE_MEMBERS,
        )
        .await?;
    }
    if target == owner_id {
        return Err(conflict("owner cannot be removed"));
    }
    let (rank, target_rank, target_name): (i32, i32, String) = sqlx::query_as(
        "SELECT public.space_rank($1,$2),public.space_rank($1,$3),display_name FROM public.users WHERE id=$3",
    )
    .bind(space_id)
    .bind(principal.user.id)
    .bind(target)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if principal.user.id != target && target_rank >= rank {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "role hierarchy"));
    }
    sqlx::query("UPDATE public.space_member_roles SET deleted_at=now() WHERE space_id=$1 AND user_id=$2 AND deleted_at IS NULL")
        .bind(space_id).bind(target).execute(&mut *tx).await.map_err(database_error)?;
    sqlx::query("UPDATE public.channel_overwrites o SET deleted_at=now(),updated_at=now() FROM public.channels c WHERE o.channel_id=c.id AND c.space_id=$1 AND o.user_id=$2 AND o.deleted_at IS NULL")
        .bind(space_id).bind(target).execute(&mut *tx).await.map_err(database_error)?;
    sqlx::query("UPDATE public.channel_members cm SET deleted_at=now() FROM public.channels c WHERE cm.channel_id=c.id AND c.space_id=$1 AND cm.user_id=$2 AND cm.deleted_at IS NULL")
        .bind(space_id).bind(target).execute(&mut *tx).await.map_err(database_error)?;
    sqlx::query("UPDATE public.channel_joins cj SET deleted_at=now() FROM public.channels c WHERE cj.channel_id=c.id AND c.space_id=$1 AND cj.user_id=$2 AND cj.deleted_at IS NULL")
        .bind(space_id).bind(target).execute(&mut *tx).await.map_err(database_error)?;
    sqlx::query("UPDATE public.channel_invitations i SET status='revoked',updated_at=now() FROM public.channels c WHERE i.channel_id=c.id AND c.space_id=$1 AND i.user_id=$2 AND i.status IN ('pending','accepted')")
        .bind(space_id).bind(target).execute(&mut *tx).await.map_err(database_error)?;
    let changed = sqlx::query("UPDATE public.space_members SET deleted_at=now() WHERE space_id=$1 AND user_id=$2 AND deleted_at IS NULL")
        .bind(space_id)
        .bind(target)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    if changed.rows_affected() != 1 {
        return Err(not_found());
    }
    // Owner removals also bar rejoining through invite links; leaving does not.
    let status = if target == principal.user.id {
        roles::audit(
            &mut tx,
            space_id,
            principal.user.id,
            "member.leave",
            (&user, &target_name),
            json!([]),
        )
        .await?;
        "revoked"
    } else {
        roles::audit(
            &mut tx,
            space_id,
            principal.user.id,
            "member.remove",
            (&user, &target_name),
            json!([]),
        )
        .await?;
        "removed"
    };
    // `removed_at` outlives later invitation states until one is accepted.
    sqlx::query(
        "INSERT INTO public.space_invitations(space_id,user_id,status,removed_at)
        VALUES($1,$2,$3,CASE WHEN $3='removed' THEN now() END)
        ON CONFLICT(space_id,user_id) DO UPDATE SET status=$3,updated_at=now(),
            removed_at=COALESCE(EXCLUDED.removed_at,space_invitations.removed_at)",
    )
    .bind(space_id)
    .bind(target)
    .bind(status)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok(StatusCode::NO_CONTENT)
}

async fn list_channel_members(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, channel)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let (space_id, channel_id) = permitted_channel(
        pool,
        &space,
        &channel,
        principal.user.id,
        permissions::VIEW_SETTINGS | permissions::MANAGE_ROLES,
    )
    .await?;
    let rows_fut = async {
        let rows = sqlx::query_as::<_, (String, i16, Option<String>, String, String, bool, bool)>(
            "SELECT u.external_id,u.avatar_id,u.avatar_asset,u.username,u.display_name,s.owner_id=u.id,EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=u.id AND f.deleted_at IS NULL)
             FROM public.channels c
             JOIN public.spaces s ON s.id=c.space_id
             JOIN public.space_members sm ON sm.space_id=s.id
             JOIN public.users u ON u.id=sm.user_id
             WHERE c.id=$1 AND c.space_id=$2 AND sm.deleted_at IS NULL AND u.deleted_at IS NULL
               AND (
                   NOT c.private
                   OR u.id = s.owner_id
                   OR EXISTS (
                       SELECT 1 FROM public.channel_members cm
                       WHERE cm.channel_id=c.id AND cm.user_id=u.id AND cm.deleted_at IS NULL
                   )
                   OR EXISTS (
                       SELECT 1 FROM public.channel_overwrites o
                       WHERE o.channel_id=c.id AND o.user_id=u.id AND o.deleted_at IS NULL AND o.allow & 1 <> 0
                   )
                   OR EXISTS (
                       SELECT 1 FROM public.space_member_roles mr
                       JOIN public.space_roles r ON r.id=mr.role_id AND r.deleted_at IS NULL
                       WHERE mr.space_id=c.space_id AND mr.user_id=u.id AND mr.deleted_at IS NULL
                         AND (
                             r.permissions & 65536 <> 0
                             OR EXISTS (
                                 SELECT 1 FROM public.channel_overwrites o
                                 WHERE o.channel_id=c.id AND o.role_id=r.id AND o.deleted_at IS NULL AND o.allow & 1 <> 0
                             )
                         )
                   )
                   OR EXISTS (
                       SELECT 1 FROM public.space_roles er
                       WHERE er.space_id=c.space_id AND er.everyone AND er.deleted_at IS NULL
                         AND (
                             er.permissions & 65536 <> 0
                             OR EXISTS (
                                 SELECT 1 FROM public.channel_overwrites o
                                 WHERE o.channel_id=c.id AND o.role_id=er.id AND o.deleted_at IS NULL AND o.allow & 1 <> 0
                             )
                         )
                   )
               )
               AND public.can_view_channel(c.id,u.id)
             ORDER BY (s.owner_id=u.id) DESC,lower(u.username),u.id",
        )
        .bind(channel_id)
        .bind(space_id)
        .fetch_all(pool)
        .await
        .map_err(database_error)?;
        Ok::<Vec<Member>, ApiError>(
            rows.into_iter()
                .map(
                    |(id, avatar_id, avatar_asset, username, display_name, owner, admin)| Member {
                        id,
                        avatar_id,
                        avatar_asset,
                        username,
                        display_name,
                        owner,
                        admin,
                        role_ids: Vec::new(),
                    },
                )
                .collect(),
        )
    };
    let invitations_fut = async {
        let rows = sqlx::query_as::<_, (String, i16, Option<String>, String, String, bool)>(
            "SELECT u.external_id,u.avatar_id,u.avatar_asset,u.username,u.display_name,EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=u.id AND f.deleted_at IS NULL) FROM public.channel_invitations i
             JOIN public.users u ON u.id=i.user_id JOIN public.space_members sm ON sm.user_id=u.id AND sm.space_id=$2 AND sm.deleted_at IS NULL
             WHERE i.channel_id=$1 AND i.status='pending' AND i.updated_at > now()-interval '7 days' AND u.deleted_at IS NULL ORDER BY i.updated_at,u.id",
        )
        .bind(channel_id)
        .bind(space_id)
        .fetch_all(pool)
        .await
        .map_err(database_error)?;
        Ok::<Vec<Value>, ApiError>(
            rows.into_iter()
                .map(
                    |(id, avatar_id, avatar_asset, username, display_name, admin)| {
                        json!(Member {
                            id,
                            avatar_id,
                            avatar_asset,
                            username,
                            display_name,
                            owner: false,
                            admin,
                            role_ids: Vec::new(),
                        })
                    },
                )
                .collect(),
        )
    };
    let (rows, invitations) = tokio::try_join!(rows_fut, invitations_fut)?;
    Ok(Json(json!({"members":rows,"invitations":invitations})))
}

async fn lock_onboarded_user(
    tx: &mut Transaction<'_, Postgres>,
    user: i64,
) -> Result<(), ApiError> {
    let onboarded: bool = sqlx::query_scalar(
        "SELECT username IS NOT NULL AND display_name IS NOT NULL FROM public.users WHERE id=$1 AND deleted_at IS NULL FOR UPDATE",
    )
        .bind(user)
        .fetch_optional(&mut **tx)
        .await
        .map_err(database_error)?
        .ok_or_else(not_found)?;
    if !onboarded {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "complete profile required",
        ));
    }
    Ok(())
}

/// 403 for the app-review account, which joins no space it doesn't own.
/// Callers check this only for someone who isn't a member yet.
async fn refuse_review_account(
    tx: &mut Transaction<'_, Postgres>,
    user: i64,
) -> Result<(), ApiError> {
    let reviewer: bool = sqlx::query_scalar("SELECT review_account FROM public.users WHERE id=$1")
        .bind(user)
        .fetch_one(&mut **tx)
        .await
        .map_err(database_error)?;
    if reviewer {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "We got complaints from a few people, so this review account can't join spaces it doesn't own. Create your own space to test spaces.",
        )
        .with_code("space_review_account"));
    }
    Ok(())
}

/// Only the owner deletes a space; no permission grants it.
async fn owner_space(
    tx: &mut Transaction<'_, Postgres>,
    space: &str,
    user: i64,
) -> Result<i64, ApiError> {
    sqlx::query_scalar("SELECT id FROM public.spaces WHERE external_id=$1 AND owner_id=$2 AND deleted_at IS NULL AND NOT demo FOR UPDATE")
        .bind(space).bind(user).fetch_optional(&mut **tx).await.map_err(database_error)?.ok_or_else(not_found)
}

/// Locks the space and returns its id when `user` holds any of `permissions`
/// there. Permissions are read after the lock is granted, never from a
/// snapshot taken before a concurrent revocation.
pub(crate) async fn require_space(
    tx: &mut Transaction<'_, Postgres>,
    space: &str,
    user: i64,
    permissions: i64,
) -> Result<i64, ApiError> {
    let id: i64 = sqlx::query_scalar("SELECT id FROM public.spaces WHERE external_id=$1 AND deleted_at IS NULL AND NOT demo FOR UPDATE")
        .bind(space).fetch_optional(&mut **tx).await.map_err(database_error)?.ok_or_else(not_found)?;
    require_held(tx, id, user, permissions).await?;
    Ok(id)
}

/// Every permission bit `user` holds in the space; 0 for non-members.
async fn held_permissions(
    tx: &mut Transaction<'_, Postgres>,
    space: i64,
    user: i64,
) -> Result<i64, ApiError> {
    sqlx::query_scalar("SELECT public.space_permissions($1,$2)")
        .bind(space)
        .bind(user)
        .fetch_one(&mut **tx)
        .await
        .map_err(database_error)
}

/// Fails as not found, like an unknown space, unless `user` holds any of
/// `permissions` in the space.
async fn require_held(
    tx: &mut Transaction<'_, Postgres>,
    space: i64,
    user: i64,
    permissions: i64,
) -> Result<(), ApiError> {
    if held_permissions(tx, space, user).await? & permissions == 0 {
        return Err(not_found());
    }
    Ok(())
}

/// The space's id when `user` holds any of `permissions` there, without the
/// exclusive lock writers take: for reads and pre-checks.
async fn permitted_space(
    pool: &PgPool,
    space: &str,
    user: i64,
    permissions: i64,
) -> Result<i64, ApiError> {
    sqlx::query_scalar("SELECT id FROM public.spaces WHERE external_id=$1 AND deleted_at IS NULL AND NOT demo AND public.space_permissions(id,$2)&$3<>0")
        .bind(space).bind(user).bind(permissions).fetch_optional(pool).await.map_err(database_error)?.ok_or_else(not_found)
}

async fn accessible_space(pool: &PgPool, space: &str, user: i64) -> Result<i64, ApiError> {
    sqlx::query_scalar("SELECT s.id FROM public.spaces s WHERE s.external_id=$1 AND s.deleted_at IS NULL AND NOT s.demo AND EXISTS(SELECT 1 FROM public.space_members WHERE space_id=s.id AND user_id=$2 AND deleted_at IS NULL)")
        .bind(space).bind(user).fetch_optional(pool).await.map_err(database_error)?.ok_or_else(not_found)
}

async fn channel_for_update(
    tx: &mut Transaction<'_, Postgres>,
    space: i64,
    channel: &str,
    user: i64,
) -> Result<i64, ApiError> {
    sqlx::query_scalar("SELECT id FROM public.channels WHERE external_id=$1 AND space_id=$2 AND deleted_at IS NULL AND public.can_view_channel(id,$3) FOR UPDATE")
        .bind(channel).bind(space).bind(user).fetch_optional(&mut **tx).await.map_err(database_error)?.ok_or_else(not_found)
}

/// The space and channel ids when `user` holds any of `permissions` in the space
/// and can view the channel.
async fn permitted_channel(
    pool: &PgPool,
    space: &str,
    channel: &str,
    user: i64,
    permissions: i64,
) -> Result<(i64, i64), ApiError> {
    sqlx::query_as("SELECT s.id,c.id FROM public.spaces s JOIN public.channels c ON c.space_id=s.id WHERE s.external_id=$1 AND c.external_id=$2 AND s.deleted_at IS NULL AND c.deleted_at IS NULL AND NOT s.demo AND public.space_permissions(s.id,$3)&$4<>0 AND public.can_view_channel(c.id,$3)")
        .bind(space).bind(channel).bind(user).bind(permissions).fetch_optional(pool).await.map_err(database_error)?.ok_or_else(not_found)
}

async fn find_user_for_update(
    tx: &mut Transaction<'_, Postgres>,
    username: &str,
) -> Result<(i64, String, i16, String, String, Option<String>), ApiError> {
    let username = username.trim().to_ascii_lowercase();
    if !crate::accounts::valid_username(&username) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "invalid username"));
    }
    sqlx::query_as("SELECT id,external_id,avatar_id,username,display_name,avatar_asset FROM public.users WHERE username=$1 AND deleted_at IS NULL AND display_name IS NOT NULL FOR UPDATE")
        .bind(username).fetch_optional(&mut **tx).await.map_err(database_error)?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "user not found"))
}

/// Someone who blocked the owner never receives their space or channel
/// invitations. Refuse as an unknown account rather than confirming the block.
async fn ensure_invitee_allows(
    tx: &mut Transaction<'_, Postgres>,
    invitee: i64,
    owner: i64,
) -> Result<(), ApiError> {
    let blocked: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM public.user_blocks WHERE blocker_id=$1 AND blocked_id=$2 AND deleted_at IS NULL)",
    )
    .bind(invitee)
    .bind(owner)
    .fetch_one(&mut **tx)
    .await
    .map_err(database_error)?;
    if blocked {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "user not found"));
    }
    Ok(())
}

/// How many members a space sends at once, like Discord's lazy member list:
/// the space payload carries the first page with `memberCount`, and clients
/// load later pages or search with `GET /api/spaces/{space}/members`. Live
/// presence for "all members" covers the same first page.
pub(crate) const MEMBER_PAGE: i64 = 200;

/// One page of a space's members: the owner first, then by username. `after`
/// is the previous page's last username; `query` matches a username prefix or
/// any part of a display name.
async fn members(
    pool: &PgPool,
    space: i64,
    after: Option<&str>,
    query: Option<&str>,
    limit: i64,
) -> Result<Vec<Member>, ApiError> {
    // Usernames are stored lowercase, so they order and page without lower().
    let pattern = query.map(|query| {
        query
            .trim()
            .to_lowercase()
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    });
    Ok(sqlx::query_as::<_,(String,i16,Option<String>,String,String,bool,bool,Vec<String>)>(sqlx::AssertSqlSafe(format!(
        "SELECT u.external_id,u.avatar_id,u.avatar_asset,u.username,u.display_name,s.owner_id=u.id,EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=u.id AND f.deleted_at IS NULL),{}
         FROM public.space_members sm JOIN public.users u ON u.id=sm.user_id JOIN public.spaces s ON s.id=sm.space_id
         WHERE sm.space_id=$1 AND sm.deleted_at IS NULL AND u.deleted_at IS NULL
           AND ($2::text IS NULL OR (u.id<>s.owner_id AND u.username>$2))
           AND ($3::text IS NULL OR u.username LIKE $3||'%' OR lower(u.display_name) LIKE '%'||$3||'%')
         ORDER BY (s.owner_id=u.id) DESC,u.username,u.id LIMIT $4", roles::member_role_ids("sm.space_id", "u.id"))))
        .bind(space).bind(after).bind(pattern).bind(limit)
        .fetch_all(pool).await.map_err(database_error)?.into_iter()
        .map(|(id,avatar_id,avatar_asset,username,display_name,owner,admin,role_ids)|Member{id,avatar_id,avatar_asset,username,display_name,owner,admin,role_ids}).collect())
}

async fn member_count(pool: &PgPool, space: i64) -> Result<i64, ApiError> {
    sqlx::query_scalar(
        "SELECT count(*) FROM public.space_members sm JOIN public.users u ON u.id=sm.user_id
         WHERE sm.space_id=$1 AND sm.deleted_at IS NULL AND u.deleted_at IS NULL",
    )
    .bind(space)
    .fetch_one(pool)
    .await
    .map_err(database_error)
}

fn constraint_or_database(error: sqlx::Error, message: &'static str) -> ApiError {
    if error
        .as_database_error()
        .is_some_and(|error| error.is_unique_violation())
    {
        conflict(message)
    } else {
        database_error(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cloudflare, Config, accounts::User};
    use sqlx::{
        Connection, Executor,
        postgres::{PgConnectOptions, PgPoolOptions},
    };
    use std::{str::FromStr, sync::Arc};
    use uuid::Uuid;

    #[test]
    fn limits_require_positive_integers_and_default_only_when_absent() {
        assert_eq!(limit(None, 20, "LIMIT").unwrap(), 20);
        assert_eq!(limit(Some(" 7 ".into()), 20, "LIMIT").unwrap(), 7);
        for value in ["0", "-1", "", " ", "1.5", "many", "9223372036854775808"] {
            assert_eq!(
                limit(Some(value.into()), 20, "LIMIT").unwrap_err(),
                "LIMIT must be a positive integer",
                "{value}"
            );
        }
        assert_eq!(
            serde_json::to_value(Limits::default()).unwrap(),
            json!({"ownedSpaces":20,"totalSpaces":100,"channelsPerSpace":100})
        );
    }

    #[test]
    fn member_cursor_handles_exact_end_and_limit_one_owner_page() {
        let member = |username: &str, owner: bool| Member {
            id: username.into(),
            avatar_id: 0,
            avatar_asset: None,
            username: username.into(),
            display_name: username.into(),
            owner,
            admin: false,
            role_ids: Vec::new(),
        };
        // No trailing empty page when exact limit fits all members.
        assert_eq!(next_member_cursor(&[member("zara", true)], false), None);
        assert_eq!(
            next_member_cursor(&[member("zara", true), member("alice", false)], false),
            None
        );
        // limit=1 page containing only the owner emits empty cursor so non-owners sorting before the owner are not skipped.
        assert_eq!(
            next_member_cursor(&[member("zara", true)], true).as_deref(),
            Some("")
        );
        // Multi-member page or non-owner limit=1 page uses the last member's username.
        assert_eq!(
            next_member_cursor(&[member("zara", true), member("alice", false)], true).as_deref(),
            Some("alice")
        );
        assert_eq!(
            next_member_cursor(&[member("alice", false)], true).as_deref(),
            Some("alice")
        );
    }

    #[test]
    fn validates_names_at_exact_boundaries() {
        assert_eq!(space_name("  Café  ").unwrap(), "Café");
        assert!(space_name("\0bad").is_err());
        assert!(space_name("Team\u{202E}maeT").is_err());
        assert!(space_name("\u{3164}").is_err());
        assert!(space_name("Family 👨‍👩‍👧‍👦").is_ok());
        assert!(space_name(&"🙂".repeat(80)).is_ok());
        assert!(space_name(&"🙂".repeat(81)).is_err());
        for valid in ["a", "general", "one-two", "a-b-c"] {
            assert!(channel_name(valid).is_ok());
        }
        for invalid in ["", "General", "one--two", "-one", "one-", "123", "one_2"] {
            assert!(channel_name(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn validates_category_names_and_emoji() {
        assert_eq!(category_name("  Projects ").unwrap(), "Projects");
        assert!(category_name(" ").is_err());
        assert!(category_name(&"a".repeat(51)).is_err());
        assert!(category_name(&"a".repeat(50)).is_ok());
        assert_eq!(category_emoji(None).unwrap(), None);
        assert_eq!(category_emoji(Some(" ")).unwrap(), None);
        assert_eq!(category_emoji(Some("🚀")).unwrap(), Some("🚀"));
        assert!(category_emoji(Some("no")).is_err());
        assert!(category_emoji(Some("🚀🚀")).is_err());
    }

    #[tokio::test]
    #[ignore = "requires disposable loopback CHAT_TEST_DATABASE_URL"]
    async fn owners_group_channels_into_categories() {
        let url = std::env::var("CHAT_TEST_DATABASE_URL")
            .expect("CHAT_TEST_DATABASE_URL must point at disposable Postgres");
        let options = PgConnectOptions::from_str(&url).unwrap();
        assert!(matches!(options.get_host(), "127.0.0.1" | "localhost"));
        let mut admin = sqlx::PgConnection::connect_with(&options).await.unwrap();
        let database = format!("spaces_category_test_{}", Uuid::new_v4().simple());
        admin
            .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
            .await
            .unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(options.database(&database))
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let mut users = Vec::new();
        for username in ["owner", "member"] {
            let external = random_id(12);
            let id: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,$2,$2) RETURNING id")
                .bind(&external).bind(username).fetch_one(&pool).await.unwrap();
            users.push(principal(id, &external, username));
        }
        let (owner, member) = (&users[0], &users[1]);
        let state = AppState::with_database(
            Config::test(true),
            Arc::new(Cloudflare::new()),
            Some(pool.clone()),
        );
        let space = random_id(12);
        let space_id: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Team',$2) RETURNING id")
            .bind(&space).bind(owner.user.id).fetch_one(&pool).await.unwrap();
        let other_space = random_id(12);
        sqlx::query("INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Other',$2)")
            .bind(&other_space)
            .bind(owner.user.id)
            .execute(&pool)
            .await
            .unwrap();
        for user in [owner.user.id, member.user.id] {
            sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
                .bind(space_id)
                .bind(user)
                .execute(&pool)
                .await
                .unwrap();
        }
        let category = |user: &Principal, space: &str, name: &str, emoji: Option<&str>| {
            create_category(
                State(state.clone()),
                Extension(user.clone()),
                Path(space.to_owned()),
                Json(CategoryInput {
                    name: name.into(),
                    emoji: emoji.map(Into::into),
                }),
            )
        };
        // Members can't manage categories; owners can, with an optional emoji.
        assert_eq!(
            category(member, &space, "Work", None)
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        let (_, Json(work)) = category(owner, &space, " Work ", Some("💼")).await.unwrap();
        assert_eq!(
            (work.name.as_str(), work.emoji.as_deref()),
            ("Work", Some("💼"))
        );
        let (_, Json(fun)) = category(owner, &space, "Fun", None).await.unwrap();
        let (_, Json(elsewhere)) = category(owner, &other_space, "Elsewhere", None)
            .await
            .unwrap();

        let (_, Json(standup)) = create_channel(
            State(state.clone()),
            Extension(owner.clone()),
            Path(space.clone()),
            Json(ChannelInput {
                name: "standup".into(),
                private: false,
                category: Some(work.id.clone()),
            }),
        )
        .await
        .unwrap();
        assert_eq!(standup.category_id.as_deref(), Some(work.id.as_str()));
        // Another space's category is not this space's.
        let foreign = create_channel(
            State(state.clone()),
            Extension(owner.clone()),
            Path(space.clone()),
            Json(ChannelInput {
                name: "foreign".into(),
                private: false,
                category: Some(elsewhere.id.clone()),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(foreign.status, StatusCode::NOT_FOUND);
        let (_, Json(games)) = create_channel(
            State(state.clone()),
            Extension(owner.clone()),
            Path(space.clone()),
            Json(ChannelInput {
                name: "games".into(),
                private: false,
                category: None,
            }),
        )
        .await
        .unwrap();
        let move_to = |user: &Principal, channel: &str, category: Option<&str>| {
            set_channel_category(
                State(state.clone()),
                Extension(user.clone()),
                Path((space.clone(), channel.to_owned())),
                Json(ChannelCategoryInput {
                    category: category.map(Into::into),
                }),
            )
        };
        assert_eq!(
            move_to(member, &games.id, Some(&fun.id))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        move_to(owner, &games.id, Some(&fun.id)).await.unwrap();
        // Renaming a channel keeps its category.
        let Json(renamed) = update_channel(
            State(state.clone()),
            Extension(owner.clone()),
            Path((space.clone(), games.id.clone())),
            Json(ChannelInput {
                name: "board-games".into(),
                private: false,
                category: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(renamed.category_id.as_deref(), Some(fun.id.as_str()));
        let Json(edited) = update_category(
            State(state.clone()),
            Extension(owner.clone()),
            Path((space.clone(), fun.id.clone())),
            Json(CategoryInput {
                name: "Hangout".into(),
                emoji: Some("🎲".into()),
            }),
        )
        .await
        .unwrap();
        assert_eq!(edited.emoji.as_deref(), Some("🎲"));

        let detail = |user: &Principal| {
            get_space(
                State(state.clone()),
                Extension(user.clone()),
                Path(space.clone()),
            )
        };
        let Json(seen) = detail(member).await.unwrap();
        assert_eq!(
            seen["categories"],
            json!([{"id":work.id,"name":"Work","emoji":"💼"},{"id":fun.id,"name":"Hangout","emoji":"🎲"}])
        );
        let category_of = |seen: &Value, channel: &str| {
            seen["channels"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["id"] == channel)
                .unwrap()
                .get("categoryId")
                .cloned()
        };
        assert_eq!(category_of(&seen, &games.id), Some(json!(fun.id)));

        // Removing a category leaves its channels, now uncategorized.
        delete_category(
            State(state.clone()),
            Extension(owner.clone()),
            Path((space.clone(), work.id.clone())),
        )
        .await
        .unwrap();
        let Json(seen) = detail(owner).await.unwrap();
        assert_eq!(
            seen["categories"],
            json!([{"id":fun.id,"name":"Hangout","emoji":"🎲"}])
        );
        assert_eq!(category_of(&seen, &standup.id), None);
        assert_eq!(
            move_to(owner, &standup.id, Some(&work.id))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        move_to(owner, &games.id, None).await.unwrap();
        let Json(seen) = detail(owner).await.unwrap();
        assert_eq!(category_of(&seen, &games.id), None);

        // Clients gate controls on these bits: the owner holds all 53, other
        // members the @everyone defaults (bits 0-5, 7-9 and 25: view, send,
        // attach, react, @everyone, pin, connect, speak, stream, add emoji).
        assert_eq!(seen["space"]["permissions"], "9007199254740991");
        let Json(seen) = detail(member).await.unwrap();
        assert_eq!(seen["space"]["permissions"], "33555391");

        pool.close().await;
        admin
            .execute(sqlx::AssertSqlSafe(format!(
                "DROP DATABASE {database} WITH (FORCE)"
            )))
            .await
            .unwrap();
    }

    fn principal(id: i64, external_id: &str, username: &str) -> Principal {
        Principal {
            user: User {
                id,
                external_id: external_id.to_owned(),
                avatar_id: 42,
                avatar_asset: None,
                email: None,
                username: Some(username.to_owned()),
                display_name: Some(username.to_owned()),
                country: None,
            },
            token_hash: Vec::new(),
        }
    }

    #[tokio::test]
    #[ignore = "requires disposable loopback CHAT_TEST_DATABASE_URL"]
    async fn authorization_self_leave_soft_deletion_and_quota_races() {
        let url = std::env::var("CHAT_TEST_DATABASE_URL")
            .expect("CHAT_TEST_DATABASE_URL must point at disposable Postgres");
        let options = PgConnectOptions::from_str(&url).unwrap();
        assert!(matches!(options.get_host(), "127.0.0.1" | "localhost"));
        let mut admin = sqlx::PgConnection::connect_with(&options).await.unwrap();
        let database = format!("spaces_test_{}", Uuid::new_v4().simple());
        admin
            .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
            .await
            .unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(12)
            .connect_with(options.database(&database))
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        crate::chat::seed(&pool).await.unwrap();

        let mut users = Vec::new();
        for username in ["owner", "member", "outsider", "quota_owner", "target"] {
            let external = random_id(12);
            let id: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,$2,$2) RETURNING id")
                .bind(&external).bind(username).fetch_one(&pool).await.unwrap();
            users.push((id, external, username));
        }
        let owner = principal(users[0].0, &users[0].1, users[0].2);
        let member = principal(users[1].0, &users[1].1, users[1].2);
        let outsider = principal(users[2].0, &users[2].1, users[2].2);
        let quota_owner = principal(users[3].0, &users[3].1, users[3].2);
        let target = principal(users[4].0, &users[4].1, users[4].2);

        let space = random_id(12);
        let space_id: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Friends',$2) RETURNING id")
            .bind(&space).bind(owner.user.id).fetch_one(&pool).await.unwrap();
        for user in [owner.user.id, member.user.id, outsider.user.id] {
            sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
                .bind(space_id)
                .bind(user)
                .execute(&pool)
                .await
                .unwrap();
        }
        let public = random_id(12);
        let private = random_id(12);
        let private_id: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name,private) VALUES($1,$2,'private',true) RETURNING id")
            .bind(&private).bind(space_id).fetch_one(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'public')",
        )
        .bind(&public)
        .bind(space_id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO public.channel_members(channel_id,user_id) VALUES($1,$2)")
            .bind(private_id)
            .bind(member.user.id)
            .execute(&pool)
            .await
            .unwrap();

        assert!(
            channel_access(&pool, &public, Some(member.user.id))
                .await
                .is_ok()
        );
        assert!(
            channel_access(&pool, &private, Some(owner.user.id))
                .await
                .is_ok()
        );
        assert!(
            channel_access(&pool, &private, Some(member.user.id))
                .await
                .is_ok()
        );
        assert_eq!(
            channel_access(&pool, &private, Some(outsider.user.id))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            channel_access(&pool, &public, None)
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        let demo: String = sqlx::query_scalar("SELECT c.external_id FROM public.channels c JOIN public.spaces s ON s.id=c.space_id WHERE s.demo")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(
            channel_access(&pool, &demo, Some(member.user.id))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );

        let mut config = Config::test(false);
        config.space_limits = Limits {
            owned_spaces: 3,
            total_spaces: 7,
            channels_per_space: 5,
        };
        let state =
            AppState::with_database(config, Arc::new(Cloudflare::new()), Some(pool.clone()));
        let listed = list_spaces(State(state.clone()), Extension(owner.clone()))
            .await
            .unwrap();
        assert_eq!(
            listed.0["limits"],
            json!({"ownedSpaces":3,"totalSpaces":7,"channelsPerSpace":5})
        );
        let incomplete_external = random_id(12);
        let incomplete_id: i64 =
            sqlx::query_scalar("INSERT INTO public.users(external_id) VALUES($1) RETURNING id")
                .bind(&incomplete_external)
                .fetch_one(&pool)
                .await
                .unwrap();
        let incomplete = create_space(
            State(state.clone()),
            Extension(Principal {
                user: User {
                    id: incomplete_id,
                    external_id: incomplete_external,
                    avatar_id: 42,
                    avatar_asset: None,
                    email: None,
                    username: None,
                    display_name: None,
                    country: None,
                },
                token_hash: Vec::new(),
            }),
            Json(NameInput {
                name: "Not allowed".into(),
            }),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(incomplete.status, StatusCode::FORBIDDEN);
        let denied = remove_space_member(
            State(state.clone()),
            Extension(outsider.clone()),
            Path((space.clone(), member.user.external_id.clone())),
        )
        .await
        .unwrap_err();
        assert_eq!(denied.status, StatusCode::NOT_FOUND);
        assert_eq!(
            remove_space_member(
                State(state.clone()),
                Extension(member.clone()),
                Path((space.clone(), member.user.external_id.clone())),
            )
            .await
            .unwrap(),
            StatusCode::NO_CONTENT
        );
        // Leaving ends access but keeps both membership records.
        let periods = |table: &'static str, column: &'static str, scope: i64| {
            let pool = pool.clone();
            let user = member.user.id;
            async move {
                sqlx::query_as::<_, (i64, i64)>(sqlx::AssertSqlSafe(format!(
                    "SELECT count(*), count(*) FILTER (WHERE deleted_at IS NULL) FROM public.{table}
                     WHERE {column}=$1 AND user_id=$2"
                )))
                .bind(scope)
                .bind(user)
                .fetch_one(&pool)
                .await
                .unwrap()
            }
        };
        assert_eq!(periods("space_members", "space_id", space_id).await, (1, 0));
        assert_eq!(
            periods("channel_members", "channel_id", private_id).await,
            (1, 0)
        );
        assert_eq!(
            channel_access(&pool, &public, Some(member.user.id))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        // Rejoining through a new invitation starts a new period without
        // reviving the old private grant, and removing again keeps every period.
        // Backdate the leave tombstones past the 24-hour re-invite cooldown.
        for table in ["space_invitations", "channel_invitations"] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE public.{table} SET updated_at=now()-interval '25 hours' WHERE user_id=$1"
            )))
            .bind(member.user.id)
            .execute(&pool)
            .await
            .unwrap();
        }
        let (status, _) = add_space_member(
            State(state.clone()),
            Extension(owner.clone()),
            Path(space.clone()),
            Json(MemberInput {
                username: "member".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(status, StatusCode::CREATED);
        let accepted = accept_invitation(
            State(state.clone()),
            Extension(member.clone()),
            Path(space.clone()),
        )
        .await
        .unwrap();
        assert_eq!(accepted.0.id, space);
        assert_eq!(periods("space_members", "space_id", space_id).await, (2, 1));
        assert_eq!(
            channel_access(&pool, &private, Some(member.user.id))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        let (status, _) = add_channel_member(
            State(state.clone()),
            Extension(owner.clone()),
            Path((space.clone(), private.clone())),
            Json(MemberInput {
                username: "member".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(status, StatusCode::CREATED);
        let joined = joining::accept_channel_invitation(
            State(state.clone()),
            Extension(member.clone()),
            Path((space.clone(), private.clone())),
        )
        .await
        .unwrap();
        assert!(joined.0.joined);
        assert_eq!(
            periods("channel_members", "channel_id", private_id).await,
            (2, 1)
        );
        assert_eq!(
            periods("channel_joins", "channel_id", private_id).await.1,
            1
        );
        assert!(
            channel_access(&pool, &private, Some(member.user.id))
                .await
                .is_ok()
        );
        assert_eq!(
            remove_space_member(
                State(state.clone()),
                Extension(owner.clone()),
                Path((space.clone(), member.user.external_id.clone())),
            )
            .await
            .unwrap(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(periods("space_members", "space_id", space_id).await, (2, 0));
        assert_eq!(
            periods("channel_members", "channel_id", private_id).await,
            (2, 0)
        );
        let joins = periods("channel_joins", "channel_id", private_id).await;
        assert_eq!((joins.0 >= 1, joins.1), (true, 0));
        assert_eq!(
            remove_space_member(
                State(state.clone()),
                Extension(owner.clone()),
                Path((space.clone(), member.user.external_id.clone())),
            )
            .await
            .unwrap_err()
            .status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            remove_space_member(
                State(state.clone()),
                Extension(owner.clone()),
                Path((space.clone(), owner.user.external_id.clone())),
            )
            .await
            .unwrap_err()
            .status,
            StatusCode::CONFLICT
        );

        sqlx::query("UPDATE public.channels SET deleted_at=now() WHERE id=$1")
            .bind(private_id)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            channel_access(&pool, &private, Some(owner.user.id))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        let replacement = create_channel(
            State(state.clone()),
            Extension(owner.clone()),
            Path(space.clone()),
            Json(ChannelInput {
                name: "private".into(),
                private: false,
                category: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(replacement.1.0.name, "private");

        let account_hash = b"valid-account";
        sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 hour')")
            .bind(account_hash.as_slice()).bind(owner.user.id).execute(&pool).await.unwrap();
        assert_eq!(
            session_user(&pool, account_hash).await.unwrap(),
            owner.user.id
        );
        sqlx::query("UPDATE public.account_sessions SET revoked_at=now() WHERE token_hash=$1")
            .bind(account_hash.as_slice())
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            session_user(&pool, account_hash).await.unwrap_err().status,
            StatusCode::UNAUTHORIZED
        );

        // Exactly one of two concurrent creates can consume the configured third slot.
        for index in 0..2 {
            let id: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,$2,$3) RETURNING id")
                .bind(random_id(12)).bind(format!("owned {index}")).bind(quota_owner.user.id).fetch_one(&pool).await.unwrap();
            sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
                .bind(id)
                .bind(quota_owner.user.id)
                .execute(&pool)
                .await
                .unwrap();
        }
        let one = create_space(
            State(state.clone()),
            Extension(quota_owner.clone()),
            Json(NameInput {
                name: "third a".into(),
            }),
        );
        let two = create_space(
            State(state.clone()),
            Extension(quota_owner.clone()),
            Json(NameInput {
                name: "third b".into(),
            }),
        );
        let (one, two) = tokio::join!(one, two);
        assert_eq!(
            [one.is_ok(), two.is_ok()]
                .into_iter()
                .filter(|ok| *ok)
                .count(),
            1
        );

        // Channel creation locks the space, so the active count cannot pass five.
        let channel_space = random_id(12);
        let channel_space_id:i64=sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Channel quota',$2) RETURNING id")
            .bind(&channel_space).bind(owner.user.id).fetch_one(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
            .bind(channel_space_id)
            .bind(owner.user.id)
            .execute(&pool)
            .await
            .unwrap();
        for index in 0..4 {
            sqlx::query("INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,$3)")
                .bind(random_id(12))
                .bind(channel_space_id)
                .bind(format!("channel-{index}"))
                .execute(&pool)
                .await
                .unwrap();
        }
        let one = create_channel(
            State(state.clone()),
            Extension(owner.clone()),
            Path(channel_space.clone()),
            Json(ChannelInput {
                name: "last-a".into(),
                private: false,
                category: None,
            }),
        );
        let two = create_channel(
            State(state.clone()),
            Extension(owner.clone()),
            Path(channel_space.clone()),
            Json(ChannelInput {
                name: "last-b".into(),
                private: false,
                category: None,
            }),
        );
        let (one, two) = tokio::join!(one, two);
        assert_eq!(
            [one.is_ok(), two.is_ok()]
                .into_iter()
                .filter(|ok| *ok)
                .count(),
            1
        );

        // Invitations don't consume membership quota. Concurrent acceptances
        // lock the recipient, so only one can consume the seventh active slot.
        for index in 0..6 {
            let id:i64=sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,$2,$3) RETURNING id")
                .bind(random_id(12)).bind(format!("membership {index}")).bind(owner.user.id).fetch_one(&pool).await.unwrap();
            sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
                .bind(id)
                .bind(target.user.id)
                .execute(&pool)
                .await
                .unwrap();
        }
        let destinations = [random_id(12), random_id(12)];
        for destination in &destinations {
            let id:i64=sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Destination',$2) RETURNING id")
                .bind(destination).bind(owner.user.id).fetch_one(&pool).await.unwrap();
            sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
                .bind(id)
                .bind(owner.user.id)
                .execute(&pool)
                .await
                .unwrap();
        }
        for destination in &destinations {
            assert_eq!(
                add_space_member(
                    State(state.clone()),
                    Extension(owner.clone()),
                    Path(destination.clone()),
                    Json(MemberInput {
                        username: "target".into()
                    })
                )
                .await
                .unwrap()
                .0,
                StatusCode::CREATED
            );
        }
        let one = accept_invitation(
            State(state.clone()),
            Extension(target.clone()),
            Path(destinations[0].clone()),
        );
        let two = accept_invitation(
            State(state.clone()),
            Extension(target.clone()),
            Path(destinations[1].clone()),
        );
        let (one, two) = tokio::join!(one, two);
        assert_eq!(
            [one.is_ok(), two.is_ok()]
                .into_iter()
                .filter(|ok| *ok)
                .count(),
            1
        );

        // Consent lifecycle, privacy and duplicate races on a separate destination.
        let consent = random_id(12);
        let consent_id: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Consent',$2) RETURNING id")
            .bind(&consent).bind(owner.user.id).fetch_one(&pool).await.unwrap();
        sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
            .bind(consent_id)
            .bind(owner.user.id)
            .execute(&pool)
            .await
            .unwrap();
        let consent_channel = random_id(12);
        sqlx::query(
            "INSERT INTO public.channels(external_id,space_id,name) VALUES($1,$2,'general')",
        )
        .bind(&consent_channel)
        .bind(consent_id)
        .execute(&pool)
        .await
        .unwrap();
        let invite = |username: &str| {
            add_space_member(
                State(state.clone()),
                Extension(owner.clone()),
                Path(consent.clone()),
                Json(MemberInput {
                    username: username.into(),
                }),
            )
        };
        for (username, status, message) in [
            ("bad name!", StatusCode::BAD_REQUEST, "invalid username"),
            ("missing_user", StatusCode::NOT_FOUND, "user not found"),
            ("owner", StatusCode::CONFLICT, "user already in space"),
        ] {
            let error = invite(username).await.err().unwrap();
            assert_eq!((error.status, error.message), (status, message));
        }
        // A non-owner cannot use the invite endpoint as an account directory.
        assert_eq!(
            add_space_member(
                State(state.clone()),
                Extension(outsider.clone()),
                Path(consent.clone()),
                Json(MemberInput {
                    username: "missing_user".into()
                })
            )
            .await
            .err()
            .unwrap()
            .message,
            "resource not found"
        );
        let (first, duplicate) = tokio::join!(invite(" MEMBER "), invite("member"));
        assert_eq!(
            usize::from(first.is_ok()) + usize::from(duplicate.is_ok()),
            1
        );
        assert_eq!(
            first.err().or_else(|| duplicate.err()).unwrap().message,
            "user already invited"
        );
        sqlx::query("UPDATE public.users SET display_name='Space Host' WHERE id=$1")
            .bind(owner.user.id)
            .execute(&pool)
            .await
            .unwrap();
        let listed = list_spaces(State(state.clone()), Extension(member.clone()))
            .await
            .unwrap()
            .0;
        assert!(
            !listed["spaces"]
                .as_array()
                .unwrap()
                .iter()
                .any(|space| space["id"] == consent)
        );
        assert_eq!(
            listed["invitations"][0],
            json!({"id":consent,"name":"Consent","ownerId":owner.user.external_id,
                "inviter":{"username":"owner","displayName":"Space Host"}})
        );
        assert_eq!(
            members(&pool, consent_id, None, None, MEMBER_PAGE)
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            get_space(
                State(state.clone()),
                Extension(member.clone()),
                Path(consent.clone())
            )
            .await
            .err()
            .unwrap()
            .status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            channel_access(&pool, &consent_channel, Some(member.user.id))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            list_invitations(
                State(state.clone()),
                Extension(member.clone()),
                Path(consent.clone())
            )
            .await
            .err()
            .unwrap()
            .status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            accept_invitation(
                State(state.clone()),
                Extension(outsider.clone()),
                Path(consent.clone())
            )
            .await
            .err()
            .unwrap()
            .status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            decline_invitation(
                State(state.clone()),
                Extension(member.clone()),
                Path(consent.clone())
            )
            .await
            .unwrap(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            invite("member").await.err().unwrap().status,
            StatusCode::CONFLICT
        );
        assert_eq!(
            accept_invitation(
                State(state.clone()),
                Extension(member.clone()),
                Path(consent.clone())
            )
            .await
            .err()
            .unwrap()
            .status,
            StatusCode::NOT_FOUND
        );
        sqlx::query("UPDATE public.space_invitations SET updated_at=now()-interval '24 hours' WHERE space_id=$1")
            .bind(consent_id).execute(&pool).await.unwrap();
        assert_eq!(invite("member").await.unwrap().0, StatusCode::CREATED);
        cancel_invitation(
            State(state.clone()),
            Extension(owner.clone()),
            Path((consent.clone(), member.user.external_id.clone())),
        )
        .await
        .unwrap();
        assert_eq!(
            accept_invitation(
                State(state.clone()),
                Extension(member.clone()),
                Path(consent.clone())
            )
            .await
            .err()
            .unwrap()
            .status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            invite("member").await.err().unwrap().status,
            StatusCode::CONFLICT
        );
        sqlx::query("UPDATE public.space_invitations SET updated_at=now()-interval '24 hours' WHERE space_id=$1")
            .bind(consent_id).execute(&pool).await.unwrap();
        assert_eq!(invite("member").await.unwrap().0, StatusCode::CREATED);
        // Expiry excludes the invite and blocks acceptance, but permits a fresh invite.
        sqlx::query("UPDATE public.space_invitations SET updated_at=now()-interval '7 days' WHERE space_id=$1")
            .bind(consent_id).execute(&pool).await.unwrap();
        assert_eq!(
            list_spaces(State(state.clone()), Extension(member.clone()))
                .await
                .unwrap()
                .0["invitations"],
            json!([])
        );
        assert_eq!(
            accept_invitation(
                State(state.clone()),
                Extension(member.clone()),
                Path(consent.clone())
            )
            .await
            .err()
            .unwrap()
            .status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(invite("member").await.unwrap().0, StatusCode::CREATED);
        let (accepted, repeated) = tokio::join!(
            accept_invitation(
                State(state.clone()),
                Extension(member.clone()),
                Path(consent.clone())
            ),
            accept_invitation(
                State(state.clone()),
                Extension(member.clone()),
                Path(consent.clone())
            )
        );
        assert_eq!(
            usize::from(accepted.is_ok()) + usize::from(repeated.is_ok()),
            1
        );
        assert!(
            channel_access(&pool, &consent_channel, Some(member.user.id))
                .await
                .is_ok()
        );
        assert_eq!(
            invite("member").await.err().unwrap().message,
            "user already in space"
        );
        remove_space_member(
            State(state.clone()),
            Extension(owner.clone()),
            Path((consent.clone(), member.user.external_id.clone())),
        )
        .await
        .unwrap();
        assert_eq!(
            invite("member").await.err().unwrap().status,
            StatusCode::CONFLICT
        );
        assert_eq!(
            channel_access(&pool, &consent_channel, Some(member.user.id))
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            list_spaces(State(state.clone()), Extension(member.clone()))
                .await
                .unwrap()
                .0["spaces"],
            json!([])
        );

        // A concurrent decline must not report success after acceptance commits.
        sqlx::query("UPDATE public.space_invitations SET updated_at=now()-interval '24 hours' WHERE space_id=$1")
            .bind(consent_id).execute(&pool).await.unwrap();
        sqlx::query("UPDATE public.space_invite_limits SET window_start=now()-interval '10 minutes' WHERE user_id=$1")
            .bind(owner.user.id).execute(&pool).await.unwrap();
        assert_eq!(invite("member").await.unwrap().0, StatusCode::CREATED);
        let (accepted, declined) = tokio::join!(
            accept_invitation(
                State(state.clone()),
                Extension(member.clone()),
                Path(consent.clone())
            ),
            decline_invitation(
                State(state.clone()),
                Extension(member.clone()),
                Path(consent.clone())
            )
        );
        assert_eq!(
            usize::from(accepted.is_ok()) + usize::from(declined.is_ok()),
            1
        );
        let (status, belongs): (String, bool) = sqlx::query_as(
            "SELECT i.status,EXISTS(SELECT 1 FROM public.space_members sm WHERE sm.space_id=i.space_id AND sm.user_id=i.user_id AND sm.deleted_at IS NULL)
             FROM public.space_invitations i WHERE i.space_id=$1 AND i.user_id=$2",
        ).bind(consent_id).bind(member.user.id).fetch_one(&pool).await.unwrap();
        assert_eq!(belongs, accepted.is_ok());
        assert_eq!(
            status,
            if accepted.is_ok() {
                "accepted"
            } else {
                "declined"
            }
        );
        if accepted.is_ok() {
            remove_space_member(
                State(state.clone()),
                Extension(owner.clone()),
                Path((consent.clone(), member.user.external_id.clone())),
            )
            .await
            .unwrap();
        }

        assert_eq!(
            accepted.err().or_else(|| declined.err()).unwrap().status,
            StatusCode::NOT_FOUND
        );

        // Every failed attempt is durable, and the 20th/21st boundary is atomic.
        sqlx::query("UPDATE public.space_invite_limits SET attempts=19 WHERE user_id=$1")
            .bind(owner.user.id)
            .execute(&pool)
            .await
            .unwrap();
        let (one, two) = tokio::join!(invite("missing_one"), invite("missing_two"));
        let statuses = [one.err().unwrap().status, two.err().unwrap().status];
        assert!(statuses.contains(&StatusCode::NOT_FOUND));
        assert!(statuses.contains(&StatusCode::TOO_MANY_REQUESTS));
        assert_eq!(
            invite("missing_user").await.err().unwrap().status,
            StatusCode::TOO_MANY_REQUESTS
        );
        sqlx::query("UPDATE public.space_invite_limits SET window_start=now()-interval '10 minutes' WHERE user_id=$1")
            .bind(owner.user.id).execute(&pool).await.unwrap();
        assert_eq!(
            invite("missing_user").await.err().unwrap().status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            sqlx::query_scalar::<_, i32>(
                "SELECT attempts FROM public.space_invite_limits WHERE user_id=$1"
            )
            .bind(owner.user.id)
            .fetch_one(&pool)
            .await
            .unwrap(),
            1
        );

        // Recipient cap serializes concurrent senders even across different spaces.
        sqlx::query("WITH destinations AS (INSERT INTO public.spaces(external_id,name,owner_id)
            SELECT 'cap'||lpad(n::text,9,'0'),'Cap fixture',$1 FROM generate_series(1,49) n RETURNING id)
            INSERT INTO public.space_invitations(space_id,user_id,status) SELECT id,$2,'pending' FROM destinations")
            .bind(owner.user.id).bind(member.user.id).execute(&pool).await.unwrap();
        sqlx::query("UPDATE public.space_invitations SET updated_at=now()-interval '24 hours' WHERE space_id=$1 AND user_id=$2")
            .bind(consent_id).bind(member.user.id).execute(&pool).await.unwrap();
        let another = add_space_member(
            State(state.clone()),
            Extension(owner.clone()),
            Path(destinations[0].clone()),
            Json(MemberInput {
                username: "member".into(),
            }),
        );
        let (one, two) = tokio::join!(invite("member"), another);
        assert_eq!(usize::from(one.is_ok()) + usize::from(two.is_ok()), 1);
        assert_eq!(
            one.err().or_else(|| two.err()).unwrap().message,
            "pending invitation limit reached"
        );

        // Each member orders their own rail; unlisted spaces follow by name.
        let rail = |principal: Principal| {
            let state = state.clone();
            async move {
                list_spaces(State(state), Extension(principal))
                    .await
                    .unwrap()
                    .0["spaces"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|space| space["id"].as_str().unwrap().to_owned())
                    .collect::<Vec<_>>()
            }
        };
        let by_name = rail(owner.clone()).await;
        assert!(by_name.len() >= 3);
        let member_rail = rail(member.clone()).await;
        let reversed: Vec<String> = by_name.iter().rev().cloned().collect();
        let order = |principal: Principal, spaces: Vec<String>| {
            order_spaces(
                State(state.clone()),
                Extension(principal),
                Json(OrderInput { spaces }),
            )
        };
        order(owner.clone(), reversed.clone()).await.unwrap();
        assert_eq!(rail(owner.clone()).await, reversed);
        assert_eq!(rail(member.clone()).await, member_rail);
        let last = by_name.last().unwrap().clone();
        order(
            owner.clone(),
            vec![
                last.clone(),
                "missing12345".into(),
                consent.clone(),
                last.clone(),
            ],
        )
        .await
        .unwrap();
        let mut expected = vec![last.clone()];
        if by_name.contains(&consent) {
            expected.push(consent.clone());
        }
        let rest: Vec<String> = by_name
            .iter()
            .filter(|id| !expected.contains(id))
            .cloned()
            .collect();
        expected.extend(rest);
        assert_eq!(rail(owner.clone()).await, expected);

        pool.close().await;
        admin
            .execute(sqlx::AssertSqlSafe(format!(
                "DROP DATABASE {database} WITH (FORCE)"
            )))
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires disposable loopback CHAT_TEST_DATABASE_URL"]
    async fn blocks_stop_invitations_and_outsiders_cannot_probe_spaces() {
        let url = std::env::var("CHAT_TEST_DATABASE_URL")
            .expect("CHAT_TEST_DATABASE_URL must point at disposable Postgres");
        let options = PgConnectOptions::from_str(&url).unwrap();
        assert!(matches!(options.get_host(), "127.0.0.1" | "localhost"));
        let mut admin = sqlx::PgConnection::connect_with(&options).await.unwrap();
        let database = format!("spaces_block_test_{}", Uuid::new_v4().simple());
        admin
            .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
            .await
            .unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(options.database(&database))
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let mut users = Vec::new();
        for username in ["owner", "invitee", "outsider"] {
            let external = random_id(12);
            let id: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,$2,$2) RETURNING id")
                .bind(&external).bind(username).fetch_one(&pool).await.unwrap();
            users.push(principal(id, &external, username));
        }
        let (owner, invitee, outsider) = (&users[0], &users[1], &users[2]);
        let state = AppState::with_database(
            Config::test(true),
            Arc::new(Cloudflare::new()),
            Some(pool.clone()),
        );
        let space = |name: &'static str| {
            let pool = pool.clone();
            let owner = owner.user.id;
            async move {
                let external = random_id(12);
                let id: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,$2,$3) RETURNING id")
                    .bind(&external).bind(name).bind(owner).fetch_one(&pool).await.unwrap();
                sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
                    .bind(id)
                    .bind(owner)
                    .execute(&pool)
                    .await
                    .unwrap();
                (id, external)
            }
        };
        let invite = |space: String| {
            add_space_member(
                State(state.clone()),
                Extension(owner.clone()),
                Path(space),
                Json(MemberInput {
                    username: "invitee".into(),
                }),
            )
        };
        let block = |active: bool| {
            let pool = pool.clone();
            let (blocker, blocked) = (invitee.user.id, owner.user.id);
            async move {
                if active {
                    sqlx::query(
                        "INSERT INTO public.user_blocks(blocker_id,blocked_id) VALUES($1,$2)",
                    )
                    .bind(blocker)
                    .bind(blocked)
                    .execute(&pool)
                    .await
                    .unwrap();
                } else {
                    sqlx::query("UPDATE public.user_blocks SET deleted_at=now() WHERE blocker_id=$1 AND blocked_id=$2 AND deleted_at IS NULL")
                        .bind(blocker).bind(blocked).execute(&pool).await.unwrap();
                }
            }
        };
        let pending_spaces = || async {
            list_spaces(State(state.clone()), Extension(invitee.clone()))
                .await
                .unwrap()
                .0["invitations"]
                .as_array()
                .unwrap()
                .len()
        };

        // A pending invitation is hidden while its sender is blocked, and the
        // blocked owner can't send another one through a fresh space.
        let (_, first) = space("First").await;
        assert_eq!(invite(first.clone()).await.unwrap().0, StatusCode::CREATED);
        assert_eq!(pending_spaces().await, 1);
        block(true).await;
        assert_eq!(pending_spaces().await, 0);
        let (_, second) = space("Second").await;
        let refused = invite(second.clone()).await.err().unwrap();
        assert_eq!(
            (refused.status, refused.message),
            (StatusCode::NOT_FOUND, "user not found")
        );
        block(false).await;
        assert_eq!(pending_spaces().await, 1);
        assert_eq!(invite(second.clone()).await.unwrap().0, StatusCode::CREATED);
        assert_eq!(pending_spaces().await, 2);

        // Private channel invitations inside a shared space follow the same rule.
        let (shared_id, shared) = space("Shared").await;
        sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
            .bind(shared_id)
            .bind(invitee.user.id)
            .execute(&pool)
            .await
            .unwrap();
        let channel = random_id(12);
        sqlx::query("INSERT INTO public.channels(external_id,space_id,name,private) VALUES($1,$2,'quiet',true)")
            .bind(&channel).bind(shared_id).execute(&pool).await.unwrap();
        let invite_channel = || {
            add_channel_member(
                State(state.clone()),
                Extension(owner.clone()),
                Path((shared.clone(), channel.clone())),
                Json(MemberInput {
                    username: "invitee".into(),
                }),
            )
        };
        let pending_channels = || async {
            get_space(
                State(state.clone()),
                Extension(invitee.clone()),
                Path(shared.clone()),
            )
            .await
            .unwrap()
            .0["channelInvitations"]
                .as_array()
                .unwrap()
                .len()
        };
        block(true).await;
        assert_eq!(
            invite_channel().await.err().unwrap().status,
            StatusCode::NOT_FOUND
        );
        block(false).await;
        assert_eq!(invite_channel().await.unwrap().0, StatusCode::CREATED);
        assert_eq!(pending_channels().await, 1);
        block(true).await;
        assert_eq!(pending_channels().await, 0);
        block(false).await;

        // An owner who blocked the invitee after inviting them has withdrawn
        // the invitation as surely as cancelling it.
        sqlx::query("INSERT INTO public.user_blocks(blocker_id,blocked_id) VALUES($1,$2)")
            .bind(owner.user.id)
            .bind(invitee.user.id)
            .execute(&pool)
            .await
            .unwrap();
        let refused = accept_invitation(
            State(state.clone()),
            Extension(invitee.clone()),
            Path(second.clone()),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(refused.status, StatusCode::NOT_FOUND);
        // The listings stop offering what can no longer be accepted, and the
        // private channel invitation is withdrawn with it.
        assert_eq!(pending_spaces().await, 0);
        assert_eq!(pending_channels().await, 0);
        let refused = joining::accept_channel_invitation(
            State(state.clone()),
            Extension(invitee.clone()),
            Path((shared.clone(), channel.clone())),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(refused.status, StatusCode::NOT_FOUND);
        sqlx::query("UPDATE public.user_blocks SET deleted_at=now() WHERE blocker_id=$1 AND blocked_id=$2 AND deleted_at IS NULL")
            .bind(owner.user.id).bind(invitee.user.id).execute(&pool).await.unwrap();
        assert_eq!(pending_channels().await, 1);
        let _ = accept_invitation(
            State(state.clone()),
            Extension(invitee.clone()),
            Path(second.clone()),
        )
        .await
        .unwrap();

        // Outsiders get the same 404 for real and missing spaces.
        for space in [first.clone(), random_id(12)] {
            let removal = remove_space_member(
                State(state.clone()),
                Extension(outsider.clone()),
                Path((space.clone(), owner.user.external_id.clone())),
            )
            .await
            .unwrap_err();
            assert_eq!(removal.status, StatusCode::NOT_FOUND, "{space}");
        }
        sqlx::query("UPDATE public.users SET username=NULL,display_name=NULL WHERE id=$1")
            .bind(outsider.user.id)
            .execute(&pool)
            .await
            .unwrap();
        let accepted = accept_invitation(
            State(state.clone()),
            Extension(outsider.clone()),
            Path(first.clone()),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(accepted.status, StatusCode::NOT_FOUND);
        // The owner still can't remove themselves.
        let own = remove_space_member(
            State(state.clone()),
            Extension(owner.clone()),
            Path((first, owner.user.external_id.clone())),
        )
        .await
        .unwrap_err();
        assert_eq!(own.status, StatusCode::CONFLICT);

        pool.close().await;
        admin
            .execute(sqlx::AssertSqlSafe(format!(
                "DROP DATABASE {database} WITH (FORCE)"
            )))
            .await
            .unwrap();
    }

    #[sqlx::test(migrations = "./migrations")]
    #[ignore = "requires disposable loopback DATABASE_URL"]
    async fn batched_subscriber_checks_match_each_check_alone(pool: PgPool) {
        use sha2::{Digest, Sha256};
        let mut accounts = Vec::new();
        for name in ["allowed", "ungranted", "removed", "signed_out"] {
            let user: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,$2,$2) RETURNING id")
                .bind(random_id(12)).bind(name).fetch_one(&pool).await.unwrap();
            let hash = Sha256::digest(name.as_bytes()).to_vec();
            sqlx::query("INSERT INTO public.account_sessions(token_hash,user_id,expires_at) VALUES($1,$2,now()+interval '1 day')")
                .bind(&hash).bind(user).execute(&pool).await.unwrap();
            accounts.push((Some(hash), Some(user)));
        }
        let [allowed, ungranted, removed, signed_out] = accounts.clone().try_into().unwrap();
        let space: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES($1,'Batch',$2) RETURNING id")
            .bind(random_id(12)).bind(allowed.1).fetch_one(&pool).await.unwrap();
        let private = random_id(12);
        let channel: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,space_id,name,private) VALUES($1,$2,'private',true) RETURNING id")
            .bind(&private).bind(space).fetch_one(&pool).await.unwrap();
        for (_, user) in &accounts {
            sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
                .bind(space)
                .bind(user)
                .execute(&pool)
                .await
                .unwrap();
        }
        for (_, user) in [&allowed, &removed, &signed_out] {
            sqlx::query("INSERT INTO public.channel_members(channel_id,user_id) VALUES($1,$2)")
                .bind(channel)
                .bind(user)
                .execute(&pool)
                .await
                .unwrap();
        }
        sqlx::query("UPDATE public.channel_members SET deleted_at=now() WHERE user_id=$1")
            .bind(removed.1)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE public.account_sessions SET revoked_at=now() WHERE user_id=$1")
            .bind(signed_out.1)
            .execute(&pool)
            .await
            .unwrap();
        let direct = random_id(12);
        let dm: i64 = sqlx::query_scalar("INSERT INTO public.channels(external_id,name,private) VALUES($1,'direct',true) RETURNING id")
            .bind(&direct).fetch_one(&pool).await.unwrap();
        let (low, high) = (allowed.1.min(ungranted.1), allowed.1.max(ungranted.1));
        sqlx::query("INSERT INTO public.direct_conversations(channel_id,low_user_id,high_user_id) VALUES($1,$2,$3)")
            .bind(dm).bind(low).bind(high).execute(&pool).await.unwrap();

        // One batch mixing every outcome, including one session claimed by
        // another account, missing halves and a repeat, in a deliberate order.
        let subscribers = vec![
            removed.clone(),
            allowed.clone(),
            signed_out.clone(),
            (allowed.0.clone(), ungranted.1),
            ungranted.clone(),
            (None, allowed.1),
            (allowed.0.clone(), None),
            allowed.clone(),
        ];
        // (session still valid, can read): private channel, then the DM.
        let expected = [
            [(true, false), (true, false)],
            [(true, true), (true, true)],
            [(false, true), (false, false)],
            [(false, false), (false, true)],
            [(true, false), (true, true)],
            [(true, true), (true, true)],
            [(false, false), (false, false)],
            [(true, true), (true, true)],
        ];
        for (index, (external, space_id)) in [(&private, Some(space)), (&direct, None)]
            .into_iter()
            .enumerate()
        {
            let batch = subscribers_channel_access_info(&pool, external, &subscribers)
                .await
                .unwrap();
            assert_eq!(batch.len(), subscribers.len());
            for ((subscriber, (session, access)), expected) in
                subscribers.iter().zip(&batch).zip(&expected)
            {
                let (alone_session, alone) = session_channel_access_info(
                    &pool,
                    subscriber.0.as_deref(),
                    subscriber.1,
                    external,
                )
                .await
                .unwrap();
                assert_eq!(
                    (*session, access.is_some()),
                    expected[index],
                    "{subscriber:?} in {external}"
                );
                assert_eq!(*session, alone_session, "{subscriber:?} in {external}");
                assert_eq!(
                    access
                        .as_ref()
                        .map(|access| (access.id, access.last_seq, access.space_id)),
                    alone.map(|access| (access.id, access.last_seq, access.space_id)),
                    "{subscriber:?} in {external}"
                );
                if let Some(access) = access {
                    assert_eq!(access.id, if index == 0 { channel } else { dm });
                    assert_eq!(access.space_id, space_id);
                }
            }
        }
    }
}
