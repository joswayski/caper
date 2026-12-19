//! Channel and direct-message commands. Persist before publishing; content rules
//! belong on this path, never in a gateway or a delete/recreate bot.
#[cfg(test)]
use crate::spaces::channel_access;
use crate::{
    ApiError, AppState, RuntimeEnvironment, account_token,
    assets::{self, CdnSigner},
    auth::random_id,
    mentions::{self, Mention},
    spaces::{permissions, session_user},
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post, put},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::Utc;
use rand::Rng;
use redis::aio::MultiplexedConnection;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};
use tokio::sync::{Mutex, Notify};
use uuid::Uuid;

mod deletion;
mod editing;
pub(crate) mod forwarding;
pub(crate) use forwarding::{ForwardInput, forward_as};
mod message_links;
mod thread_reads;

pub(crate) const TOPIC: &str = "caper:chat:v1:events";
// Separate from durable events: older gateways require a sequence on that topic.
pub(crate) const TYPING_TOPIC: &str = "caper:chat:v1:typing";
/// Profile and space changes, each with the account IDs allowed to see it.
pub(crate) const PROFILE_TOPIC: &str = "caper:profiles:v1";
const PAGE: i64 = 50;
const BROKER_TIMEOUT: Duration = Duration::from_secs(2);
pub(crate) const MAX_TEXT_CHARACTERS: usize = 4_000;
pub(crate) const MAX_REACTION_KINDS: i64 = 50;
pub(crate) const MAX_REACTIONS_TOTAL: i64 = 1_000;
pub(crate) const MAX_PINS_PER_CHANNEL: i64 = 100;
pub(crate) const PERSONAL_MESSAGES_PER_MINUTE: i64 = 30;
pub(crate) const CHANNEL_MESSAGES_PER_MINUTE: i64 = 120;

/// Unsequenced broker events: typing, media processing progress and link
/// previews. Gateways forward them without touching the durable delivery cursor.
pub(crate) fn ephemeral(event: &Value) -> bool {
    matches!(
        event["type"].as_str(),
        Some("typing.updated" | "attachment.progress" | "message.embeds")
    )
}

#[derive(Clone)]
pub(crate) struct Chat {
    pub pool: PgPool,
    pub broker: redis::Client,
    pub wake: Arc<Notify>,
    /// Wakes the scheduled senders when a message is scheduled or rescheduled.
    pub scheduled: Arc<Notify>,
    /// Signs attachment delivery URLs; absent until the CDN is configured.
    pub cdn: Option<Arc<CdnSigner>>,
    /// Link previews; absent until the embed Worker is configured.
    pub embeds: Option<Arc<crate::embeds::Embeds>>,
    /// One multiplexed broker connection shared by outbox publishes and typing
    /// updates, instead of a new TCP/TLS handshake per message. A failed call
    /// drops only the generation it observed so a stale timeout never evicts a
    /// newer healthy connection.
    connection: Arc<Mutex<(u64, Option<MultiplexedConnection>)>>,
}

pub(crate) fn unavailable() -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "messages unavailable")
}
fn database_error(_: sqlx::Error) -> ApiError {
    unavailable()
}

impl Chat {
    pub async fn from_env(
        pool: Option<&PgPool>,
        environment: &RuntimeEnvironment,
    ) -> Result<Option<Self>, String> {
        if !environment
            .get("CHAT_ENABLED")
            .is_some_and(|v| v == "true" || v == "1")
        {
            return Ok(None);
        }
        let pool = pool.ok_or("CHAT_ENABLED requires DATABASE_URL")?.clone();
        let url = environment
            .get("VALKEY_URL")
            .ok_or("CHAT_ENABLED requires VALKEY_URL")?;
        let insecure =
            std::env::var("VALKEY_ALLOW_INSECURE").is_ok_and(|v| v == "true" || v == "1");
        crate::media_store::validate_url(&url, insecure).map_err(|_| "invalid chat VALKEY_URL")?;
        let broker = redis::Client::open(url).map_err(|_| "invalid chat VALKEY_URL")?;
        let mut chat = Self::new(pool, broker);
        chat.cdn = CdnSigner::from_env(environment)?;
        chat.embeds = crate::embeds::Embeds::from_env(environment)?;
        Ok(Some(chat))
    }

    pub(crate) fn new(pool: PgPool, broker: redis::Client) -> Self {
        Self {
            pool,
            broker,
            wake: Arc::new(Notify::new()),
            scheduled: Arc::new(Notify::new()),
            cdn: None,
            embeds: None,
            connection: Arc::new(Mutex::new((0, None))),
        }
    }

    pub(crate) async fn broker_connection(
        &self,
    ) -> redis::RedisResult<(u64, MultiplexedConnection)> {
        let mut cached = self.connection.lock().await;
        if let Some(connection) = cached.1.as_ref() {
            return Ok((cached.0, connection.clone()));
        }
        let connection = self
            .broker
            .get_multiplexed_async_connection_with_config(
                &redis::AsyncConnectionConfig::new()
                    .set_connection_timeout(BROKER_TIMEOUT)
                    .set_response_timeout(BROKER_TIMEOUT),
            )
            .await?;
        cached.0 = cached.0.wrapping_add(1);
        cached.1 = Some(connection.clone());
        Ok((cached.0, connection))
    }

    /// Never replays the failed command; only the next caller reconnects.
    pub(crate) async fn discard_broker_connection(&self, generation: Option<u64>) {
        let mut cached = self.connection.lock().await;
        if generation.is_some_and(|conn_gen| cached.0 == conn_gen) {
            cached.1 = None;
        }
    }

    /// Best-effort publication with no outbox, for updates that the next
    /// load repairs anyway.
    pub(crate) async fn publish(&self, topic: &str, payload: &Value) -> bool {
        let mut generation = None;
        let published = tokio::time::timeout(BROKER_TIMEOUT, async {
            let (conn_gen, mut connection) = self.broker_connection().await?;
            generation = Some(conn_gen);
            redis::cmd("PUBLISH")
                .arg(topic)
                .arg(payload.to_string())
                .query_async::<()>(&mut connection)
                .await
        })
        .await;
        let ok = matches!(published, Ok(Ok(())));
        if !ok {
            self.discard_broker_connection(generation).await;
        }
        ok
    }

    pub(crate) async fn publish_batch(&self, topic: &str, payloads: &[Value]) -> bool {
        if payloads.is_empty() {
            return true;
        }
        let mut pipe = redis::pipe();
        for payload in payloads {
            pipe.cmd("PUBLISH")
                .arg(topic)
                .arg(payload.to_string())
                .ignore();
        }
        let mut generation = None;
        let published = tokio::time::timeout(BROKER_TIMEOUT, async {
            let (conn_gen, mut connection) = self.broker_connection().await?;
            generation = Some(conn_gen);
            pipe.query_async::<()>(&mut connection).await
        })
        .await;
        let ok = matches!(published, Ok(Ok(())));
        if !ok {
            self.discard_broker_connection(generation).await;
        }
        ok
    }
}

/// Serialized startup seeding, with random external IDs generated only once.
#[cfg(test)]
pub(crate) async fn seed(pool: &PgPool) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(731902, 1)")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO public.spaces (external_id, name, demo) SELECT $1, 'Public demo', true WHERE NOT EXISTS (SELECT 1 FROM public.spaces WHERE demo)")
        .bind(random_id(12)).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO public.channels (external_id, space_id, name) SELECT $1, id, 'general' FROM public.spaces WHERE demo AND deleted_at IS NULL AND NOT EXISTS (SELECT 1 FROM public.channels c WHERE c.space_id=spaces.id AND lower(c.name)='general' AND c.deleted_at IS NULL)")
        .bind(random_id(12)).execute(&mut *tx).await?;
    tx.commit().await
}

/// An edit may describe how each of a message's ten files was redrawn, which
/// the app-wide body limit is too small for.
pub(crate) const MESSAGE_BODY_LIMIT: usize =
    assets::MAX_PER_MESSAGE * editing::MAX_EDIT_BYTES + 256 * 1024;

/// Reading, editing and deleting one message. Merged after the app-wide body
/// limit, under `MESSAGE_BODY_LIMIT` instead.
pub(crate) fn message_routes() -> Router<AppState> {
    Router::new().route(
        "/api/chat/channels/{channel}/messages/{message}",
        get(editing::message)
            .put(editing::edit)
            .delete(deletion::delete),
    )
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/chat/session", post(session))
        .route(
            "/api/chat/channels/{channel}/messages",
            get(history).post(send),
        )
        .route(
            "/api/chat/channels/{channel}/messages/{message}/versions",
            get(editing::versions),
        )
        .route(
            "/api/chat/channels/{channel}/messages/{message}/attachment-sources",
            get(editing::attachment_sources),
        )
        .route(
            "/api/chat/channels/{channel}/messages/{message}/reactions",
            get(reactors).put(set_reaction),
        )
        .route(
            "/api/chat/channels/{channel}/messages/{message}/pin",
            put(set_pin),
        )
        .route(
            "/api/chat/channels/{channel}/messages/{message}/thread",
            get(thread_history),
        )
        .route("/api/chat/channels/{channel}/typing", post(typing))
        .merge(forwarding::routes())
        .merge(message_links::routes())
        .merge(thread_reads::routes())
        .merge(crate::scheduled::chat_routes())
}

pub(crate) fn typing_route() -> Router<AppState> {
    Router::new().route("/api/chat/channels/{channel}/typing", post(typing))
}

pub(crate) fn enabled(state: &AppState) -> Result<&Chat, ApiError> {
    state.chat.as_ref().ok_or_else(unavailable)
}

#[derive(Default, Deserialize)]
struct HistoryQuery {
    before: Option<String>,
    after: Option<String>,
    around: Option<String>,
}
impl HistoryQuery {
    fn validate(&self) -> Result<(), ApiError> {
        if [
            self.before.is_some(),
            self.after.is_some(),
            self.around.is_some(),
        ]
        .into_iter()
        .filter(|present| *present)
        .count()
            > 1
        {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "use one history anchor",
            ));
        }
        self.before.as_deref().map(cursor).transpose()?;
        self.after.as_deref().map(cursor).transpose()?;
        Ok(())
    }
}
async fn history(
    State(state): State<AppState>,
    Path(channel): Path<String>,
    Query(query): Query<HistoryQuery>,
    headers: HeaderMap,
) -> Result<axum::response::Response, ApiError> {
    let chat = enabled(&state)?;
    query.validate()?;
    let user = request_user(&chat.pool, &headers).await?;
    Ok(crate::pictures::signed_json(
        signed_conversation_window(
            &chat.pool,
            &channel,
            &query,
            user,
            None,
            chat.cdn.as_deref(),
        )
        .await?,
        chat.cdn.as_deref(),
    ))
}

async fn thread_history(
    State(state): State<AppState>,
    Path((channel, root)): Path<(String, String)>,
    Query(query): Query<HistoryQuery>,
    headers: HeaderMap,
) -> Result<axum::response::Response, ApiError> {
    let chat = enabled(&state)?;
    query.validate()?;
    let user = request_user(&chat.pool, &headers).await?;
    Ok(crate::pictures::signed_json(
        signed_conversation_window(
            &chat.pool,
            &channel,
            &query,
            user,
            Some(&root),
            chat.cdn.as_deref(),
        )
        .await?,
        chat.cdn.as_deref(),
    ))
}

async fn request_user(pool: &PgPool, headers: &HeaderMap) -> Result<Option<i64>, ApiError> {
    match account_token(headers) {
        Some(token) => Ok(Some(
            session_user(pool, Sha256::digest(token.as_bytes()).as_slice()).await?,
        )),
        None => Ok(None),
    }
}
pub(crate) fn cursor(value: &str) -> Result<i64, ApiError> {
    value
        .parse::<i64>()
        .ok()
        .filter(|v| *v >= 0)
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "invalid cursor"))
}
#[cfg(test)]
async fn history_page(
    pool: &PgPool,
    channel: &str,
    before: Option<i64>,
    user: Option<i64>,
) -> Result<Value, ApiError> {
    conversation_page(pool, channel, before, user, None).await
}

#[cfg(test)]
async fn conversation_page(
    pool: &PgPool,
    channel: &str,
    before: Option<i64>,
    user: Option<i64>,
    root: Option<&str>,
) -> Result<Value, ApiError> {
    conversation_window(
        pool,
        channel,
        &HistoryQuery {
            before: before.map(|value| value.to_string()),
            ..HistoryQuery::default()
        },
        user,
        root,
    )
    .await
}

#[cfg(test)]
pub(crate) async fn history_with(
    pool: &PgPool,
    channel: &str,
    before: Option<i64>,
    user: Option<i64>,
    cdn: Option<&CdnSigner>,
) -> Result<Value, ApiError> {
    signed_conversation_window(
        pool,
        channel,
        &HistoryQuery {
            before: before.map(|value| value.to_string()),
            ..HistoryQuery::default()
        },
        user,
        None,
        cdn,
    )
    .await
}

/// Attachment state and fresh delivery URLs for messages leaving the server:
/// history pages, thread roots and replies, pins and single messages.
async fn deliver(
    pool: &PgPool,
    cdn: Option<&CdnSigner>,
    messages: &mut [Value],
) -> Result<(), ApiError> {
    deliver_with_people(pool, cdn, messages, crate::pictures::People::new()).await
}

/// Like [`deliver`], starting from `pictures` already populated by the caller's
/// `LEFT JOIN public.users`, so `public.users` is queried only if secondary
/// people (`replyTo`, `thread.participants`, `pin`, `forward`) are missing.
async fn deliver_with_people(
    pool: &PgPool,
    cdn: Option<&CdnSigner>,
    messages: &mut [Value],
    mut pictures: crate::pictures::People,
) -> Result<(), ApiError> {
    if assets::has_reply_references(messages) {
        let ((), replies) = tokio::try_join!(
            crate::pictures::load_missing_people(pool, messages, &mut pictures),
            assets::load_reply_attachments(pool, messages),
        )
        .map_err(database_error)?;
        crate::pictures::apply_people(messages, &pictures);
        assets::apply_reply_attachments(messages, &replies);
        assets::mark_deleted(pool, messages).await?;
    } else {
        let ((), gone) = tokio::try_join!(
            async {
                crate::pictures::load_missing_people(pool, messages, &mut pictures)
                    .await
                    .map_err(database_error)
            },
            assets::load_deleted(pool, messages),
        )?;
        crate::pictures::apply_people(messages, &pictures);
        assets::apply_deleted(messages, &gone);
    }
    for message in messages.iter_mut() {
        *message = assets::sign_attachments(std::mem::take(message), cdn);
    }
    Ok(())
}

/// Looks up a channel's space and takes a shared space lock in one statement,
/// matching membership mutations' space -> channel lock order so the following
/// statement reads a fresh READ COMMITTED permissions snapshot after waiting.
pub(super) async fn lock_channel_space(
    tx: &mut sqlx::PgConnection,
    channel: &str,
) -> Result<Option<i64>, ApiError> {
    sqlx::query_scalar(
        "WITH target AS (
             SELECT space_id FROM public.channels WHERE external_id=$1
         ), locked AS MATERIALIZED (
             SELECT s.id FROM public.spaces s
             WHERE s.id=(SELECT space_id FROM target) FOR SHARE
         )
         SELECT t.space_id FROM target t
         LEFT JOIN locked l ON l.id=t.space_id
         WHERE t.space_id IS NULL OR l.id IS NOT NULL",
    )
    .bind(channel)
    .fetch_optional(tx)
    .await
    .map_err(database_error)?
    .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "channel not found"))
}

/// A history or thread window without attachment URL signing.
#[cfg(test)]
async fn conversation_window(
    pool: &PgPool,
    channel: &str,
    query: &HistoryQuery,
    user: Option<i64>,
    root: Option<&str>,
) -> Result<Value, ApiError> {
    signed_conversation_window(pool, channel, query, user, root, None).await
}

async fn signed_conversation_window(
    pool: &PgPool,
    channel: &str,
    query: &HistoryQuery,
    user: Option<i64>,
    root: Option<&str>,
    cdn: Option<&CdnSigner>,
) -> Result<Value, ApiError> {
    query.validate()?;
    // A REPEATABLE READ READ ONLY transaction takes one MVCC snapshot across
    // `c.last_seq`, messages, pins, and forwards without taking `FOR SHARE` row
    // locks on `spaces`/`channels` (eliminating reader/writer lock contention
    // and MultiXact WAL). A page can never contain a `reactionSeq` newer than
    // its cursor nor omit one committed at or before that cursor.
    let mut tx = pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await
        .map_err(database_error)?;
    // Members read as usual. The feedback team may also read a conversation
    // where someone asked for it, as a visitor who has not joined.
    #[derive(sqlx::FromRow)]
    struct WindowAccess {
        id: i64,
        last_seq: i64,
        space_id: Option<i64>,
        member: bool,
        space_ext: Option<String>,
        space_title: Option<String>,
        channel_lower: String,
        dm_title: Option<String>,
        dm_group: bool,
    }
    let access: Option<WindowAccess> = sqlx::query_as(
        "SELECT c.id, c.last_seq, c.space_id, a.member,
                s.external_id AS space_ext, s.name AS space_title, lower(c.name) AS channel_lower,
                dm.title AS dm_title, COALESCE(dm.is_group, false) AS dm_group
         FROM public.channels c
         LEFT JOIN public.spaces s ON s.id=c.space_id
         CROSS JOIN LATERAL (SELECT (s.deleted_at IS NULL AND NOT s.demo
                 AND EXISTS(SELECT 1 FROM public.space_members sm WHERE sm.space_id=s.id AND sm.user_id=$2 AND sm.deleted_at IS NULL)
                 AND public.can_view_channel(c.id,$2))
                OR (c.space_id IS NULL AND EXISTS(SELECT 1 FROM public.direct_conversations d
                    JOIN public.users lo ON lo.id=d.low_user_id JOIN public.users hi ON hi.id=d.high_user_id
                    WHERE d.channel_id=c.id AND $2 IN (d.low_user_id,d.high_user_id) AND lo.deleted_at IS NULL AND hi.deleted_at IS NULL))
                OR (c.space_id IS NULL AND public.direct_group_member(c.id,$2)) AS member) a
         LEFT JOIN LATERAL (
             SELECT title, is_group FROM (
                 SELECT u.display_name AS title, false AS is_group
                 FROM public.direct_conversations d
                 JOIN public.users u ON u.id=CASE WHEN d.low_user_id=$2 THEN d.high_user_id ELSE d.low_user_id END
                 WHERE c.space_id IS NULL AND NOT $3 AND d.channel_id=c.id AND $2 IN (d.low_user_id,d.high_user_id) AND u.deleted_at IS NULL
                 UNION ALL
                 SELECT CASE WHEN d.low_user_id=d.high_user_id THEN lo.display_name
                     WHEN lo.team_account THEN hi.display_name || ' → ' || lo.display_name
                     WHEN hi.team_account THEN lo.display_name || ' → ' || hi.display_name
                     ELSE lo.display_name || ' & ' || hi.display_name END AS title, false AS is_group
                 FROM public.direct_conversations d
                 JOIN public.users lo ON lo.id=d.low_user_id JOIN public.users hi ON hi.id=d.high_user_id
                 WHERE c.space_id IS NULL AND NOT $3 AND d.channel_id=c.id AND NOT $2 IN (d.low_user_id,d.high_user_id) AND lo.deleted_at IS NULL AND hi.deleted_at IS NULL
                 UNION ALL
                 SELECT public.direct_group_title(g.channel_id,$2) AS title, true AS is_group
                 FROM public.direct_groups g
                 WHERE c.space_id IS NULL AND NOT $3 AND g.channel_id=c.id
             ) dms LIMIT 1
         ) dm ON true
         WHERE c.external_id=$1 AND c.deleted_at IS NULL AND $2::bigint IS NOT NULL
           AND (a.member OR ((s.id IS NULL OR (s.deleted_at IS NULL AND NOT s.demo)) AND public.feedback_access(c.id,$2)))",
    )
    .bind(channel)
    .bind(user)
    .bind(root.is_some())
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    let WindowAccess {
        id: channel_id,
        last_seq: head,
        space_id,
        member,
        space_ext,
        space_title,
        channel_lower,
        dm_title,
        dm_group,
    } = access.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "channel not found"))?;
    let (space, space_name, channel_name, group): (String, String, String, bool) = if root.is_some()
    {
        (String::new(), String::new(), String::new(), false)
    } else if let (Some(_), Some(space_ext), Some(space_title)) = (space_id, space_ext, space_title)
    {
        (space_ext, space_title, channel_lower, false)
    } else if let Some(title) = dm_title {
        (String::new(), "Direct messages".into(), title, dm_group)
    } else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "channel not found"));
    };
    type MessageRow = (
        Value,
        Option<i16>,
        Option<String>,
        Option<String>,
        Option<String>,
        bool,
    );
    type RootRow = (
        i64,
        Value,
        Option<i16>,
        Option<String>,
        Option<String>,
        Option<String>,
        bool,
    );
    let mut known_people = crate::pictures::People::new();
    let record_person = |people: &mut crate::pictures::People,
                         ext: Option<String>,
                         asset: Option<String>,
                         admin: bool| {
        if let Some(ext) = ext {
            people.insert(ext, crate::pictures::Current { asset, admin });
        }
    };
    let thread_root: Option<RootRow> = if let Some(root) = root {
        Some(sqlx::query_as(
            "SELECT m.id,m.payload,u.avatar_id,u.display_name,u.external_id,u.avatar_asset,
                    (u.id IS NOT NULL AND EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=u.id AND f.deleted_at IS NULL))
             FROM public.messages m LEFT JOIN public.users u ON u.id=m.user_id AND u.deleted_at IS NULL
             WHERE m.channel_id=$1 AND m.external_id=$2 AND m.thread_root_id IS NULL",
        )
        .bind(channel_id).bind(root).fetch_optional(&mut *tx).await.map_err(database_error)?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "thread not found"))?)
    } else {
        None
    };
    let root_id = thread_root.as_ref().map(|row| row.0);
    // Anchors are resolved only inside this authorized conversation. Sequence
    // numbers include edits/reactions, so context limits count rows, not events.
    let anchor: Option<i64> = if let Some(message) = &query.around {
        Some(sqlx::query_scalar("SELECT channel_seq FROM public.messages WHERE channel_id=$1 AND external_id=$2 AND (($3::bigint IS NULL AND (thread_root_id IS NULL OR broadcast)) OR thread_root_id=$3)")
            .bind(channel_id).bind(message).bind(root_id).fetch_optional(&mut *tx).await.map_err(database_error)?
            .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "message not found"))?)
    } else {
        None
    };
    let before = query.before.as_deref().map(cursor).transpose()?;
    let after = query.after.as_deref().map(cursor).transpose()?;
    let limit = if anchor.is_some() { 32 } else { PAGE + 1 };
    // Bound by the captured committed head. Later commits are replayed by WS.
    // Static channel/thread and ASC/DESC queries let PostgreSQL use the partial
    // messages_channel_timeline and messages_thread_timeline btree indexes directly.
    let mut upper = head;
    if let Some(before) = before {
        upper = upper.min(before - 1);
    }
    if let Some(anchor) = anchor {
        upper = upper.min(anchor);
    }
    const MSG_SELECT: &str = "SELECT m.payload,u.avatar_id,u.display_name,u.external_id,u.avatar_asset,(u.id IS NOT NULL AND EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=u.id AND f.deleted_at IS NULL)) FROM public.messages m LEFT JOIN public.users u ON u.id=m.user_id AND u.deleted_at IS NULL";
    let mut rows: Vec<MessageRow> = match (root_id, after) {
        (None, None) => sqlx::query_as(sqlx::AssertSqlSafe(format!("{MSG_SELECT} WHERE m.channel_id=$1 AND m.channel_seq <= $2 AND (m.thread_root_id IS NULL OR m.broadcast) ORDER BY m.channel_seq DESC LIMIT $3")))
            .bind(channel_id).bind(upper).bind(limit).fetch_all(&mut *tx).await.map_err(database_error)?,
        (None, Some(after)) => sqlx::query_as(sqlx::AssertSqlSafe(format!("{MSG_SELECT} WHERE m.channel_id=$1 AND m.channel_seq > $2 AND m.channel_seq <= $3 AND (m.thread_root_id IS NULL OR m.broadcast) ORDER BY m.channel_seq ASC LIMIT $4")))
            .bind(channel_id).bind(after).bind(upper).bind(limit).fetch_all(&mut *tx).await.map_err(database_error)?,
        (Some(root_id), None) => sqlx::query_as(sqlx::AssertSqlSafe(format!("{MSG_SELECT} WHERE m.channel_id=$1 AND m.thread_root_id=$2 AND m.thread_root_id IS NOT NULL AND m.channel_seq <= $3 ORDER BY m.channel_seq DESC LIMIT $4")))
            .bind(channel_id).bind(root_id).bind(upper).bind(limit).fetch_all(&mut *tx).await.map_err(database_error)?,
        (Some(root_id), Some(after)) => sqlx::query_as(sqlx::AssertSqlSafe(format!("{MSG_SELECT} WHERE m.channel_id=$1 AND m.thread_root_id=$2 AND m.thread_root_id IS NOT NULL AND m.channel_seq > $3 AND m.channel_seq <= $4 ORDER BY m.channel_seq ASC LIMIT $5")))
            .bind(channel_id).bind(root_id).bind(after).bind(upper).bind(limit).fetch_all(&mut *tx).await.map_err(database_error)?,
    };
    let page_size = if anchor.is_some() { 31 } else { PAGE as usize };
    let overflow = rows.len() > page_size;
    rows.truncate(page_size);
    let more = after.is_none() && overflow;
    let mut newer = after.is_some() && overflow;
    if after.is_none() {
        rows.reverse();
    }
    if let Some(anchor) = anchor {
        let mut following: Vec<MessageRow> = match root_id {
            None => sqlx::query_as(sqlx::AssertSqlSafe(format!("{MSG_SELECT} WHERE m.channel_id=$1 AND m.channel_seq > $2 AND m.channel_seq <= $3 AND (m.thread_root_id IS NULL OR m.broadcast) ORDER BY m.channel_seq ASC LIMIT 31")))
                .bind(channel_id).bind(anchor).bind(head).fetch_all(&mut *tx).await.map_err(database_error)?,
            Some(root_id) => sqlx::query_as(sqlx::AssertSqlSafe(format!("{MSG_SELECT} WHERE m.channel_id=$1 AND m.thread_root_id=$2 AND m.thread_root_id IS NOT NULL AND m.channel_seq > $3 AND m.channel_seq <= $4 ORDER BY m.channel_seq ASC LIMIT 31")))
                .bind(channel_id).bind(root_id).bind(anchor).bind(head).fetch_all(&mut *tx).await.map_err(database_error)?,
        };
        newer = following.len() > 30;
        following.truncate(30);
        rows.extend(following);
    }
    let mut rows: Vec<Value> = rows
        .into_iter()
        .map(|(payload, avatar, name, ext, asset, admin)| {
            record_person(&mut known_people, ext, asset, admin);
            enrich_author(payload, avatar, name.as_deref())
        })
        .collect();
    if let Some((_, root, avatar, name, ext, asset, admin)) = thread_root {
        record_person(&mut known_people, ext, asset, admin);
        rows.push(enrich_author(root, avatar, name.as_deref()));
        forwarding::hydrate(&mut tx, &mut rows).await?;
        // Release the transaction cleanly before delivery reads assets on the pool.
        let _ = tx.commit().await;
        deliver_with_people(pool, cdn, &mut rows, known_people).await?;
        let root = rows.pop().unwrap_or_default();
        let mut window = json!({"root":root,"messages":rows,"cursor":head.to_string(),"hasMore":more,"hasNewer":newer});
        if !member {
            window["visitor"] = json!(true);
        }
        return Ok(window);
    }
    // All pins are returned independently of the history page. The repeatable
    // snapshot also makes their revisions consistent with this cursor.
    // Older pages only extend the timeline; every client keeps the pins from
    // the first page and live events, so skip rebuilding them per scroll.
    let page = rows.len();
    if before.is_none() && after.is_none() {
        let pin_rows: Vec<MessageRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{MSG_SELECT} WHERE m.channel_id=$1 AND jsonb_typeof(m.payload->'pin')='object' ORDER BY (m.payload->>'pinSeq')::bigint DESC LIMIT 100")))
            .bind(channel_id).fetch_all(&mut *tx).await.map_err(database_error)?;
        rows.extend(
            pin_rows
                .into_iter()
                .map(|(payload, avatar, name, ext, asset, admin)| {
                    record_person(&mut known_people, ext, asset, admin);
                    enrich_author(payload, avatar, name.as_deref())
                }),
        );
    }
    // One forward hydration and one asset lookup for the page and its pins.
    forwarding::hydrate(&mut tx, &mut rows).await?;
    let _ = tx.commit().await;
    deliver_with_people(pool, cdn, &mut rows, known_people).await?;
    let pins = rows.split_off(page);
    let mut channel_identity = json!({"id":channel,"name":channel_name});
    if space_id.is_none() {
        channel_identity["direct"] = json!(true);
    }
    if group {
        channel_identity["group"] = json!(true);
    }
    let mut window = json!({"messages":rows,"pinnedMessages":pins,"cursor":head.to_string(),"hasMore":more,"hasNewer":newer,
        "space":{"id":space,"name":space_name},"channel":channel_identity});
    if !member {
        window["visitor"] = json!(true);
    }
    Ok(window)
}

#[derive(Deserialize)]
struct SessionInput {
    name: String,
}
async fn session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<SessionInput>,
) -> Result<axum::response::Response, ApiError> {
    let chat = enabled(&state)?;
    let token = account_token(&headers)
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "sign in required"))?;
    let account = state.auth.authenticate(token, Some(&chat.pool)).await?.user;
    // Messages always carry the account's own profile name; the requested name
    // is kept in the contract for older clients but never shown to anyone.
    let _ = input.name;
    let Some(name) = account
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|_| account.onboarded())
    else {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "complete profile required",
        ));
    };
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "invalid name"));
    }
    let (token, admin) = mint_session(
        &chat.pool,
        account.id,
        name,
        Sha256::digest(token.as_bytes()).to_vec(),
    )
    .await?;
    Ok(crate::pictures::signed_json(
        json!({"token":token,"author":{"id":account.external_id,"name":name,"isGuest":false,"admin":admin,"avatarId":account.avatar_id,"avatarAsset":account.avatar_asset}}),
        chat.cdn.as_deref(),
    ))
}

/// A chat capability for an onboarded account, bound to the account session
/// whose token hashes to `account_session_hash`. Returns the token and
/// whether the account is on the feedback team.
pub(crate) async fn mint_session(
    pool: &PgPool,
    user_id: i64,
    name: &str,
    account_session_hash: Vec<u8>,
) -> Result<(String, bool), ApiError> {
    let token = URL_SAFE_NO_PAD.encode(rand::rng().random::<[u8; 32]>());
    let id = random_id(12);
    let mut tx = pool.begin().await.map_err(database_error)?;
    // Sessions require an account, so limit each account rather than the whole
    // service: clients mint one per conversation they open, and a site-wide
    // budget let a few busy (or retrying) accounts lock everyone out of chat.
    let (recent, admin): (i64, bool) = sqlx::query_as(
        "WITH locked AS MATERIALIZED (
             SELECT pg_advisory_xact_lock(731905, hashtext($1::bigint::text))
         )
         SELECT (SELECT count(*) FROM public.chat_sessions WHERE user_id = $1 AND created_at > now() - interval '1 minute'),
                EXISTS(SELECT 1 FROM public.feedback_team WHERE user_id = $1 AND deleted_at IS NULL)
         FROM locked",
    )
    .bind(user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if recent >= 60 {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "opening conversations too quickly; try again shortly",
        ));
    }
    sqlx::query("INSERT INTO public.chat_sessions (external_id, token_hash, user_id, name, account_session_hash) VALUES ($1, $2, $3, $4, $5)")
        .bind(&id).bind(Sha256::digest(token.as_bytes()).as_slice()).bind(user_id).bind(name)
        .bind(account_session_hash)
        .execute(&mut *tx).await.map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    Ok((token, admin))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendInput {
    client_message_id: Uuid,
    #[serde(default)]
    text: String,
    /// Uploaded files from `POST /api/assets`, in display order.
    #[serde(default)]
    attachment_ids: Vec<String>,
    /// Per-message spoiler choices; a subset of attachment_ids.
    #[serde(default)]
    spoiler_attachment_ids: Vec<String>,
    thread_root_id: Option<String>,
    #[serde(default)]
    broadcast: bool,
    reply_to_id: Option<String>,
    /// A KLIPY GIF or sticker picked on the device; never with attachments.
    gif: Option<crate::klipy::GifInput>,
    /// The author removed the link previews before sending.
    #[serde(default)]
    suppress_embeds: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReactionInput {
    emoji: String,
    active: bool,
}

pub(crate) fn normalized_emoji(value: &str) -> Result<&'static str, ApiError> {
    emojis::get(value)
        // Keep the API and the bundled web artwork on the same emoji version.
        .filter(|emoji| emoji.emoji_version() <= emojis::EmojiVersion::new(15, 0))
        .map(|emoji| emoji.as_str())
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::BAD_REQUEST,
                "emoji must be one supported Unicode emoji (through Emoji 15.0)",
            )
        })
}

async fn set_reaction(
    State(state): State<AppState>,
    Path((channel, message)): Path<(String, String)>,
    headers: HeaderMap,
    Json(input): Json<ReactionInput>,
) -> Result<Json<Value>, ApiError> {
    let chat = enabled(&state)?;
    let (event, author) = react(
        &chat.pool,
        &channel,
        &message,
        sender_token(&headers)?,
        &crate::emojis::reaction_key(&input.emoji)?,
        input.active,
    )
    .await?;
    chat.wake.notify_one();
    // Reactions count in the author's inbox but send no alert.
    if let Some(author) = author {
        crate::push::badge::request(&chat.pool, Some(chat), author).await;
    }
    Ok(Json(event))
}

async fn reactors(
    State(state): State<AppState>,
    Path((channel, message)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<axum::response::Response, ApiError> {
    let chat = enabled(&state)?;
    let user = request_user(&chat.pool, &headers).await?;
    Ok(crate::pictures::signed_json(
        reactor_list(&chat.pool, &channel, &message, user).await?,
        chat.cdn.as_deref(),
    ))
}

/// Emoji, then the reactor's public ID, username, display name and avatar,
/// then the custom emoji's details.
type ReactorRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    i16,
    Option<String>,
    Option<Value>,
);

/// Who reacted, for hover text and long-press sheets. Snapshots carry only
/// public IDs; names and avatars load on demand with the same read access as
/// history. Emoji keep snapshot order; people are listed in reaction order.
async fn reactor_list(
    pool: &PgPool,
    channel: &str,
    message: &str,
    user: Option<i64>,
) -> Result<Value, ApiError> {
    let access = crate::spaces::channel_access(pool, channel, user).await?;
    let (message_id, payload): (i64, Value) = sqlx::query_as(
        "SELECT id,payload FROM public.messages WHERE channel_id=$1 AND external_id=$2 AND deleted_at IS NULL",
    )
    .bind(access.id)
    .bind(message)
    .fetch_optional(pool)
    .await
    .map_err(database_error)?
    .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "message not found"))?;
    let rows: Vec<ReactorRow> = sqlx::query_as(
        sqlx::AssertSqlSafe(format!("SELECT r.emoji,u.external_id,u.username,u.display_name,u.avatar_id,u.avatar_asset,{}
         FROM public.message_reactions r JOIN public.users u ON u.id=r.user_id AND u.deleted_at IS NULL {}
         WHERE r.message_id=$1 AND r.deleted_at IS NULL ORDER BY r.emoji,r.created_at,r.id",
            crate::emojis::REACTION_DETAILS, crate::emojis::REACTION_JOIN)),
    )
    .bind(message_id)
    .fetch_all(pool)
    .await
    .map_err(database_error)?;
    let mut reactions: Vec<Value> = Vec::new();
    for (emoji, id, username, display_name, avatar_id, avatar_asset, custom) in rows {
        let mut author =
            json!({"id":id,"username":username,"displayName":display_name,"avatarId":avatar_id});
        if let Some(asset) = avatar_asset {
            author["avatarAsset"] = json!(asset);
        }
        match reactions.last_mut() {
            Some(last) if last["emoji"] == emoji.as_str() => last["authors"]
                .as_array_mut()
                .expect("authors")
                .push(author),
            _ => {
                let mut reaction = json!({"emoji":emoji,"authors":[author]});
                if let Some(custom) = custom {
                    reaction["custom"] = custom;
                }
                reactions.push(reaction);
            }
        }
    }
    if let Some(order) = payload["reactions"].as_array() {
        reactions.sort_by_key(|reaction| {
            order
                .iter()
                .position(|previous| previous["emoji"] == reaction["emoji"])
                .unwrap_or(usize::MAX)
        });
    }
    Ok(
        json!({"messageId":message,"reactionSeq":payload["reactionSeq"].as_str().unwrap_or("0"),"reactions":reactions}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PinInput {
    active: bool,
}

async fn set_pin(
    State(state): State<AppState>,
    Path((channel, message)): Path<(String, String)>,
    headers: HeaderMap,
    Json(input): Json<PinInput>,
) -> Result<axum::response::Response, ApiError> {
    let chat = enabled(&state)?;
    let event = persist_pin(
        &chat.pool,
        &channel,
        &message,
        sender_token(&headers)?,
        input.active,
    )
    .await?;
    chat.wake.notify_one();
    // The pinned message leaves like any other: current pictures, fresh URLs.
    Ok(crate::pictures::signed_json(
        assets::sign_attachments(with_pictures(&chat.pool, event).await, chat.cdn.as_deref()),
        chat.cdn.as_deref(),
    ))
}

/// Single pre-publication boundary. Future replacement rules run here before
/// size validation, persistence, outbox creation, or notifications. No BO2 rule
/// is hard-coded: that was an example, not the demo's policy.
fn prepare_text(text: &str) -> Result<Value, ApiError> {
    prepare_content(text, false)
}

/// Text may be empty only when the message carries attachments. Trailing
/// whitespace is dropped: a stray Return would otherwise render as a blank
/// line under the message on every client.
fn prepare_content(text: &str, has_attachments: bool) -> Result<Value, ApiError> {
    let normalized: std::borrow::Cow<'_, str> = if text.contains('\r') {
        std::borrow::Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        std::borrow::Cow::Borrowed(text)
    };
    let normalized = normalized.trim_end();
    if normalized
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "message contains an unsupported character",
        ));
    }
    if (normalized.trim().is_empty() && !has_attachments)
        || normalized.chars().count() > MAX_TEXT_CHARACTERS
    {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "text must contain 1–4000 characters",
        ));
    }
    Ok(json!({"version":1,"type":"text","text":normalized}))
}

async fn send(
    State(state): State<AppState>,
    Path(channel): Path<String>,
    headers: HeaderMap,
    Json(input): Json<SendInput>,
) -> Result<axum::response::Response, ApiError> {
    let chat = enabled(&state)?;
    let gif = input.gif.as_ref().map(crate::klipy::prepare).transpose()?;
    let (mut payload, avatar_asset) = send_message_with_gif(
        &chat.pool,
        Some(chat),
        &channel,
        sender_token(&headers)?,
        input.client_message_id,
        &input.text,
        &input.attachment_ids,
        &input.spoiler_attachment_ids,
        input.thread_root_id.as_deref(),
        input.broadcast,
        input.reply_to_id.as_deref(),
        gif,
        input.suppress_embeds,
    )
    .await?;
    chat.wake.notify_one();
    // A message without a reply names only its author, whose picture the send
    // just read: no lookup. Replies, threads and the rest go through
    // `with_pictures`.
    let author = payload["author"]["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    // The send just stamped the author's current ADMIN status.
    let current = crate::pictures::Current {
        asset: avatar_asset,
        admin: payload["author"]["admin"] == true,
    };
    let payload = if payload.get("replyTo").is_none()
        && crate::pictures::enrich_known(&mut payload, &author, current)
    {
        payload
    } else {
        with_pictures(&chat.pool, payload).await
    };
    Ok(crate::pictures::signed_json(
        assets::sign_attachments(payload, chat.cdn.as_deref()),
        chat.cdn.as_deref(),
    ))
}

/// Current pictures for a response that follows a committed change. Best
/// effort: the change already happened, so a failed lookup only leaves the
/// mascot until the next refresh.
pub(crate) async fn with_pictures(pool: &PgPool, payload: Value) -> Value {
    let mut payload = [payload];
    let (pictures, replies) = tokio::join!(
        crate::pictures::load_people(pool, &payload),
        assets::load_reply_attachments(pool, &payload),
    );
    if let Ok(pictures) = pictures {
        crate::pictures::apply_people(&mut payload, &pictures);
    }
    if let Ok(replies) = replies {
        assets::apply_reply_attachments(&mut payload, &replies);
    }
    let [payload] = payload;
    payload
}

pub(crate) fn sender_token(headers: &HeaderMap) -> Result<&str, ApiError> {
    headers
        .get("x-caper-chat-token")
        .and_then(|v| v.to_str().ok())
        .filter(|v| v.len() <= 128)
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "guest session required"))
}

pub(crate) async fn authorize_sender(
    connection: &mut sqlx::PgConnection,
    token: &str,
) -> Result<Sender, ApiError> {
    sqlx::query_as(
        "SELECT s.id, COALESCE(u.external_id, s.external_id), COALESCE(u.display_name, s.name), s.user_id, u.avatar_id, u.avatar_asset
         FROM public.chat_sessions s LEFT JOIN public.users u ON u.id = s.user_id
         WHERE s.token_hash = $1 AND s.expires_at > now()
           AND (s.user_id IS NULL OR (u.deleted_at IS NULL AND u.username IS NOT NULL AND u.display_name IS NOT NULL AND EXISTS (SELECT 1 FROM public.account_sessions a WHERE a.token_hash = s.account_session_hash AND a.user_id = s.user_id AND a.revoked_at IS NULL AND a.expires_at > now())))")
        .bind(Sha256::digest(token.as_bytes()).as_slice()).fetch_optional(connection).await.map_err(database_error)?
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "guest session expired"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TypingInput {
    pub(crate) typing: bool,
}

async fn typing(
    State(state): State<AppState>,
    Path(channel): Path<String>,
    headers: HeaderMap,
    Json(input): Json<TypingInput>,
) -> Result<StatusCode, ApiError> {
    publish_typing(
        enabled(&state)?,
        &channel,
        sender_token(&headers)?,
        input.typing,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

static TYPING_SCRIPT: LazyLock<redis::Script> = LazyLock::new(|| {
    redis::Script::new(
        r#"
        local personal = redis.call('INCR', KEYS[1])
        if personal == 1 then redis.call('EXPIRE', KEYS[1], 1) end
        if personal > 4 then return 0 end
        local global = redis.call('INCR', KEYS[2])
        if global == 1 then redis.call('EXPIRE', KEYS[2], 1) end
        if global > 120 then return 0 end
        local event = cjson.decode(ARGV[2])
        local clock = redis.call('TIME')
        event.revision = clock[1] .. string.format('%06d', tonumber(clock[2]))
        redis.call('PUBLISH', ARGV[1], cjson.encode(event))
        return 1
    "#,
    )
});

pub(crate) async fn publish_typing(
    chat: &Chat,
    channel: &str,
    token: &str,
    typing: bool,
) -> Result<(), ApiError> {
    let (author_id, name, user_id, avatar_id, avatar_asset, status) = {
        #[derive(sqlx::FromRow)]
        struct TypingSenderRow {
            author_id: String,
            name: String,
            user_id: Option<i64>,
            avatar_id: Option<i16>,
            avatar_asset: Option<String>,
            typing_emojis: Option<Vec<String>>,
            typing_verb: Option<String>,
            reviewer: bool,
            channel_id: Option<i64>,
            space_id: Option<i64>,
            bits: Option<i64>,
            you_blocked: bool,
            they_blocked: bool,
            limited: bool,
        }
        let row: TypingSenderRow = sqlx::query_as(
            "SELECT COALESCE(u.external_id, s.external_id) AS author_id,
                    COALESCE(u.display_name, s.name) AS name,
                    s.user_id, u.avatar_id, u.avatar_asset, u.typing_emojis, u.typing_verb,
                    COALESCE(u.review_account, false) AS reviewer,
                    acc.id AS channel_id, acc.space_id, acc.bits,
                    COALESCE(acc.you_blocked, false) AS you_blocked,
                    COALESCE(acc.they_blocked, false) AS they_blocked,
                    COALESCE(acc.limited, false) AS limited
             FROM public.chat_sessions s
             LEFT JOIN public.users u ON u.id = s.user_id
             LEFT JOIN LATERAL (
                 SELECT c.id, c.space_id, NULLIF(p.bits, 0) AS bits,
                        CASE WHEN c.space_id IS NULL AND dm.peer IS NOT NULL
                             THEN EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.blocker_id = s.user_id AND b.blocked_id = dm.peer AND b.deleted_at IS NULL)
                             ELSE false END AS you_blocked,
                        CASE WHEN c.space_id IS NULL AND dm.peer IS NOT NULL
                             THEN EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.blocker_id = dm.peer AND b.blocked_id = s.user_id AND b.deleted_at IS NULL)
                             ELSE false END AS they_blocked,
                        CASE WHEN c.space_id IS NULL
                             THEN NOT public.direct_channel_contact_allowed(c.id, s.user_id)
                             ELSE false END AS limited
                 FROM public.channels c
                 LEFT JOIN public.spaces sp ON sp.id = c.space_id
                 LEFT JOIN LATERAL (
                     SELECT CASE WHEN d.low_user_id = s.user_id THEN d.high_user_id ELSE d.low_user_id END AS peer
                     FROM public.direct_conversations d
                     WHERE c.space_id IS NULL AND d.channel_id = c.id AND s.user_id IN (d.low_user_id, d.high_user_id)
                     LIMIT 1
                 ) dm ON true
                 CROSS JOIN LATERAL (
                     SELECT CASE WHEN c.space_id IS NULL OR s.user_id IS NULL THEN NULL
                                 ELSE public.channel_permissions(c.id, s.user_id) END AS bits
                     OFFSET 0
                 ) p
                 WHERE c.external_id = $2 AND c.deleted_at IS NULL AND s.user_id IS NOT NULL
                   AND ((sp.deleted_at IS NULL AND NOT sp.demo
                         AND EXISTS(SELECT 1 FROM public.space_members sm WHERE sm.space_id = sp.id AND sm.user_id = s.user_id AND sm.deleted_at IS NULL)
                         AND p.bits & 1 <> 0
                         AND EXISTS(SELECT 1 FROM public.channel_joins cj WHERE cj.channel_id = c.id AND cj.user_id = s.user_id AND cj.deleted_at IS NULL))
                        OR (c.space_id IS NULL AND EXISTS(SELECT 1 FROM public.direct_conversations d
                            JOIN public.users lo ON lo.id = d.low_user_id JOIN public.users hi ON hi.id = d.high_user_id
                            WHERE d.channel_id = c.id AND s.user_id IN (d.low_user_id, d.high_user_id) AND lo.deleted_at IS NULL AND hi.deleted_at IS NULL))
                        OR (c.space_id IS NULL AND public.direct_group_member(c.id, s.user_id))
                        OR ((sp.id IS NULL OR (sp.deleted_at IS NULL AND NOT sp.demo)) AND public.feedback_access(c.id, s.user_id)))
                 LIMIT 1
             ) acc ON true
             WHERE s.token_hash = $1 AND s.expires_at > now()
               AND (s.user_id IS NULL OR (u.deleted_at IS NULL AND u.username IS NOT NULL AND u.display_name IS NOT NULL AND EXISTS (SELECT 1 FROM public.account_sessions a WHERE a.token_hash = s.account_session_hash AND a.user_id = s.user_id AND a.revoked_at IS NULL AND a.expires_at > now())))",
        )
        .bind(Sha256::digest(token.as_bytes()).as_slice())
        .bind(channel)
        .fetch_optional(&chat.pool)
        .await
        .map_err(database_error)?
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "guest session expired"))?;
        let TypingSenderRow {
            author_id,
            name,
            user_id,
            avatar_id,
            avatar_asset,
            typing_emojis,
            typing_verb,
            reviewer,
            channel_id,
            space_id,
            bits,
            you_blocked,
            they_blocked,
            limited,
        } = row;
        let _channel_id =
            channel_id.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "channel not found"))?;
        if let (Some(_), Some(_)) = (space_id, user_id) {
            permissions::require(bits, permissions::SEND_MESSAGES)?;
        }
        if let (None, Some(_)) = (space_id, user_id) {
            crate::direct::check_interaction(you_blocked, they_blocked, limited, reviewer)?;
        }
        let status = typing_emojis
            .as_deref()
            .and_then(|emojis| crate::typing_status::from_row(emojis, typing_verb.as_deref()));
        (author_id, name, user_id, avatar_id, avatar_asset, status)
    };
    let mut event = json!({"type":"typing.updated","channelId":channel,"author":{"id":author_id,"name":name,"isGuest":user_id.is_none(),"avatarId":avatar_id},"typing":typing});
    if let Some(asset) = avatar_asset {
        event["author"]["avatarAsset"] = json!(asset);
    }
    if let Some(status) = status {
        event["author"]["typingStatus"] = status;
    }
    // Atomic shared limits and publication. No draft text, DB write, outbox, or
    // sequence allocation. Broker time orders duplicate/overlapping streams;
    // keep microseconds as a string rather than rounding through Lua/JS numbers.
    let mut generation = None;
    let published = tokio::time::timeout(BROKER_TIMEOUT, async {
        let (conn_gen, mut connection) = chat.broker_connection().await?;
        generation = Some(conn_gen);
        // Channel-local counters share a hash slot. Unrelated spaces do not
        // compete for one global typing budget or receive each other's traffic.
        TYPING_SCRIPT
            .key(format!("{{{TYPING_TOPIC}:{channel}}}:rate:{author_id}"))
            .key(format!("{{{TYPING_TOPIC}:{channel}}}:rate:channel"))
            .arg(format!("{TYPING_TOPIC}:{channel}"))
            .arg(event.to_string())
            .invoke_async::<i64>(&mut connection)
            .await
    })
    .await;
    let Ok(Ok(published)) = published else {
        chat.discard_broker_connection(generation).await;
        return Err(unavailable());
    };
    if published == 0 {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "typing updates too frequent",
        ));
    }
    Ok(())
}

#[cfg(test)]
async fn persist(
    pool: &PgPool,
    channel: &str,
    token: &str,
    client_id: Uuid,
    text: &str,
) -> Result<Value, ApiError> {
    send_message(
        pool,
        channel,
        token,
        client_id,
        text,
        &[],
        None,
        false,
        None,
    )
    .await
}

#[cfg(test)]
async fn persist_message(
    pool: &PgPool,
    channel: &str,
    token: &str,
    client_id: Uuid,
    text: &str,
    root: Option<&str>,
    broadcast: bool,
) -> Result<Value, ApiError> {
    send_message(
        pool,
        channel,
        token,
        client_id,
        text,
        &[],
        root,
        broadcast,
        None,
    )
    .await
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn send_message(
    pool: &PgPool,
    channel: &str,
    token: &str,
    client_id: Uuid,
    text: &str,
    attachment_ids: &[String],
    root: Option<&str>,
    broadcast: bool,
    reply_to: Option<&str>,
) -> Result<Value, ApiError> {
    send_message_with_spoilers(
        pool,
        channel,
        token,
        client_id,
        text,
        attachment_ids,
        &[],
        root,
        broadcast,
        reply_to,
    )
    .await
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn send_message_with_spoilers(
    pool: &PgPool,
    channel: &str,
    token: &str,
    client_id: Uuid,
    text: &str,
    attachment_ids: &[String],
    spoiler_attachment_ids: &[String],
    root: Option<&str>,
    broadcast: bool,
    reply_to: Option<&str>,
) -> Result<Value, ApiError> {
    send_message_with_gif(
        pool,
        None,
        channel,
        token,
        client_id,
        text,
        attachment_ids,
        spoiler_attachment_ids,
        root,
        broadcast,
        reply_to,
        None,
        false,
    )
    .await
    .map(|(payload, _)| payload)
}

/// `gif` is a validated `content.gif` from `klipy::prepare`. Also returns the
/// sender's custom picture (`avatarAsset`), read with their session.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn send_message_with_gif(
    pool: &PgPool,
    chat: Option<&Chat>,
    channel: &str,
    token: &str,
    client_id: Uuid,
    text: &str,
    attachment_ids: &[String],
    spoiler_attachment_ids: &[String],
    root: Option<&str>,
    broadcast: bool,
    reply_to: Option<&str>,
    gif: Option<Value>,
    suppress_embeds: bool,
) -> Result<(Value, Option<String>), ApiError> {
    let mut tx = pool.begin().await.map_err(database_error)?;
    let sender = authorize_sender(&mut tx, token).await?;
    let avatar_asset = sender.5.clone();
    let (payload, written, read_by) = send_as(
        &mut tx,
        sender,
        channel,
        client_id,
        text,
        attachment_ids,
        spoiler_attachment_ids,
        root,
        broadcast,
        reply_to,
        gif,
        suppress_embeds,
        true,
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    after_send(pool, chat, written, read_by).await;
    Ok((payload, avatar_asset))
}

/// Who a message is written as: chat session, author ID, display name,
/// account, avatar, and custom picture.
pub(crate) type Sender = (
    i64,
    String,
    String,
    Option<i64>,
    Option<i16>,
    Option<String>,
);

/// After a commit of `send_as`: `written` is false when a retry returned the
/// message sent before; `read_by` is a DM author whose read position moved.
pub(crate) async fn after_send(
    pool: &PgPool,
    chat: Option<&Chat>,
    written: bool,
    read_by: Option<i64>,
) {
    if written {
        tracing::info!(event_name = "chat_committed", "message committed");
    }
    if let Some(user) = read_by {
        crate::push::badge::request(pool, chat, user).await;
    }
}

/// Writes one message as `sender` inside `tx`; the caller commits, then calls
/// `after_send` with the returned flags.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn send_as(
    tx: &mut sqlx::PgConnection,
    sender: Sender,
    channel: &str,
    client_id: Uuid,
    text: &str,
    attachment_ids: &[String],
    spoiler_attachment_ids: &[String],
    root: Option<&str>,
    broadcast: bool,
    reply_to: Option<&str>,
    gif: Option<Value>,
    suppress_embeds: bool,
    rate_limited: bool,
) -> Result<(Value, bool, Option<i64>), ApiError> {
    if spoiler_attachment_ids
        .iter()
        .enumerate()
        .any(|(i, id)| !attachment_ids.contains(id) || spoiler_attachment_ids[..i].contains(id))
    {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "spoiler files must be distinct attached files",
        ));
    }
    if attachment_ids.len() > assets::MAX_PER_MESSAGE
        || attachment_ids
            .iter()
            .enumerate()
            .any(|(i, id)| attachment_ids[..i].contains(id))
    {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "attach up to 10 different files",
        ));
    }
    let mut content = prepare_content(text, !attachment_ids.is_empty() || gif.is_some())?;
    if let Some(gif) = gif {
        content["gif"] = gif;
    }
    if suppress_embeds {
        content["suppressEmbeds"] = json!(true);
    }
    if broadcast && root.is_none() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "only thread replies can also be sent to the channel",
        ));
    }
    let (session_id, author_id, name, user_id, avatar_id, _) = sender;
    // Membership mutations lock the space first. Take that lock in a separate
    // statement so the access query gets a fresh READ COMMITTED snapshot after
    // waiting; a predicate in the locking query can see pre-removal grants.
    // Shared, so writes in other channels of the space are not serialized
    // behind this one; the channel row lock below orders this channel.
    let space_id = lock_channel_space(&mut *tx, channel).await?;
    // The third column is the sender's channel bits (`permissions::holds`);
    // the fourth avoids a separate `feedback_team` lookup inside the lock;
    // the fifth avoids a separate `feedback::team_conversation` lookup.
    let row: Option<(i64, i64, Option<i64>, bool, bool)> = sqlx::query_as(
        "SELECT c.id,c.last_seq,NULLIF(p.bits,0),
                $2::bigint IS NOT NULL AND EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=$2 AND f.deleted_at IS NULL),
                COALESCE(lo.team_account OR hi.team_account, false)
         FROM public.channels c
         LEFT JOIN public.spaces s ON s.id=c.space_id
         LEFT JOIN public.direct_conversations d ON d.channel_id=c.id AND c.space_id IS NULL
         LEFT JOIN public.users lo ON lo.id=d.low_user_id
         LEFT JOIN public.users hi ON hi.id=d.high_user_id
         CROSS JOIN LATERAL (SELECT CASE WHEN c.space_id IS NULL OR $2::bigint IS NULL THEN NULL ELSE public.channel_permissions(c.id,$2) END AS bits OFFSET 0) p
         WHERE c.external_id=$1 AND c.deleted_at IS NULL AND $2::bigint IS NOT NULL
           AND ((s.deleted_at IS NULL AND NOT s.demo
                 AND EXISTS(SELECT 1 FROM public.space_members sm WHERE sm.space_id=s.id AND sm.user_id=$2 AND sm.deleted_at IS NULL)
                 AND p.bits&1<>0
                 AND EXISTS(SELECT 1 FROM public.channel_joins cj WHERE cj.channel_id=c.id AND cj.user_id=$2 AND cj.deleted_at IS NULL))
                OR (c.space_id IS NULL AND d.channel_id IS NOT NULL
                    AND $2 IN (d.low_user_id,d.high_user_id) AND lo.deleted_at IS NULL AND hi.deleted_at IS NULL)
                OR (c.space_id IS NULL AND public.direct_group_member(c.id,$2))
                OR ((s.id IS NULL OR (s.deleted_at IS NULL AND NOT s.demo)) AND public.feedback_access(c.id,$2)))
         FOR UPDATE OF c",
    )
    .bind(channel)
    .bind(user_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    let (channel_id, head, bits, admin, is_team_dm) =
        row.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "channel not found"))?;
    permissions::require(bits, permissions::SEND_MESSAGES)?;
    if !attachment_ids.is_empty() || content.get("gif").is_some() {
        permissions::require(bits, permissions::ATTACH_FILES)?;
    }
    if let (None, Some(user_id)) = (space_id, user_id) {
        crate::direct::authorize_send(&mut *tx, channel_id, user_id).await?;
    }
    // Preserve all existing nonspoiler retry hashes; replies are also bound to
    // their destination and broadcast choice below, and files to their ids.
    let hash = if let Some(gif) = content.get("gif") {
        let mut hash = Sha256::new();
        if attachment_ids.is_empty() {
            // Preserve the existing standalone-GIF retry hash.
            hash.update(b"\0gif\0");
            hash.update(serde_json::to_vec(&(text, gif)).expect("serializable send request"));
        } else {
            let spoilers: Vec<_> = attachment_ids
                .iter()
                .filter(|id| spoiler_attachment_ids.contains(id))
                .collect();
            hash.update(b"\0gif-attachments\0");
            hash.update(
                serde_json::to_vec(&(text, gif, attachment_ids, spoilers))
                    .expect("serializable send request"),
            );
        }
        hash.finalize().to_vec()
    } else if !spoiler_attachment_ids.is_empty() {
        // Canonical attachment order makes the spoiler list a set, not a sequence.
        let spoilers: Vec<_> = attachment_ids
            .iter()
            .filter(|id| spoiler_attachment_ids.contains(id))
            .collect();
        let mut hash = Sha256::new();
        // Domain separation also prevents a text-only request containing the
        // serialized tuple from sharing this hash. Text cannot contain NUL.
        hash.update(b"\0attachment-spoilers\0");
        hash.update(
            serde_json::to_vec(&(text, attachment_ids, spoilers))
                .expect("serializable send request"),
        );
        hash.finalize().to_vec()
    } else if attachment_ids.is_empty() {
        Sha256::digest(text.as_bytes()).to_vec()
    } else {
        Sha256::digest(format!("{text}\0{}", attachment_ids.join(",")).as_bytes()).to_vec()
    };
    let existing: Option<(i64, Option<i64>, Vec<u8>, Value)> = sqlx::query_as(
        "SELECT m.session_id, m.user_id, m.request_hash, m.payload
         FROM public.messages m
         WHERE m.channel_id = $1 AND m.client_message_id = $2",
    )
    .bind(channel_id)
    .bind(client_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    if let Some((sender, sender_user, original, payload)) = existing {
        let same_sender = match (user_id, sender_user) {
            (Some(current), Some(previous)) => current == previous,
            (None, None) => sender == session_id,
            _ => false,
        };
        return if same_sender
            && original == hash
            && payload.get("threadRootId").and_then(Value::as_str) == root
            && payload["broadcast"].as_bool().unwrap_or(false) == broadcast
            && payload["replyTo"]["id"].as_str() == reply_to
            && payload["content"]["suppressEmbeds"]
                .as_bool()
                .unwrap_or(false)
                == suppress_embeds
        {
            Ok((
                enrich_author(payload, avatar_id, user_id.map(|_| name.as_str())),
                false,
                None,
            ))
        } else {
            Err(ApiError::new(
                StatusCode::CONFLICT,
                "retry key already used for a different message",
            ))
        };
    }
    let thread_root: Option<(i64, Value)> = if let Some(root) = root {
        Some(sqlx::query_as("SELECT id,payload FROM public.messages WHERE channel_id=$1 AND external_id=$2 AND thread_root_id IS NULL AND deleted_at IS NULL")
            .bind(channel_id).bind(root).fetch_optional(&mut *tx).await.map_err(database_error)?
            .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "thread not found"))?)
    } else {
        None
    };
    // A reply is a regular message, not a thread membership or a forward.
    // Resolve its reference inside the already-authorized, locked channel.
    // Keep only a bounded snapshot, never nested quotes, media URLs or mentions;
    // delivery adds the source's current files and mentions.
    let reference = if let Some(reply_to) = reply_to {
        let target: Option<(Value, Option<i16>, Option<String>)> = sqlx::query_as(
            "SELECT m.payload,u.avatar_id,u.display_name FROM public.messages m LEFT JOIN public.users u ON u.id=m.user_id AND u.deleted_at IS NULL
             WHERE m.channel_id=$1 AND m.external_id=$2 AND m.deleted_at IS NULL AND
               (($3::bigint IS NULL AND (m.thread_root_id IS NULL OR m.broadcast)) OR m.id=$3 OR m.thread_root_id=$3)",
        )
        .bind(channel_id)
        .bind(reply_to)
        .bind(thread_root.as_ref().map(|row| row.0))
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?;
        let (target, avatar, name) =
            target.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "message not found"))?;
        let target = enrich_author(target, avatar, name.as_deref());
        let text = target["content"]["text"].as_str().unwrap_or_default();
        let blank = text.trim().is_empty();
        let text = if blank && target.get("forward").is_some() {
            "Forwarded message"
        } else if let Some(gif) = target["content"].get("gif").filter(|_| blank) {
            crate::klipy::label(gif)
        } else {
            text
        };
        // Older clients reject quotes whose legacy preview exceeds 200 scalars.
        let preview = text.chars().take(200).collect::<String>();
        let mut reference = json!({"id":reply_to,"author":target["author"],"text":preview,"hasAttachments":target["content"]["attachments"].as_array().is_some_and(|files| !files.is_empty())});
        if text.chars().count() > 200 {
            reference["fullText"] = json!(text);
        }
        if let Some(root) = target["threadRootId"].as_str() {
            reference["threadRootId"] = json!(root);
        }
        Some(reference)
    } else {
        None
    };
    // The personal budget is per account, not per chat session, so extra
    // sessions can't be used to take a whole channel's budget. Scheduled
    // sends skip both and don't count toward them: scheduling caps their pace
    // instead, so a burst due at one minute goes out on time without
    // blocking people typing.
    if rate_limited {
        let (global, personal): (i64, i64) = sqlx::query_as("SELECT count(*), count(*) FILTER (WHERE m.session_id = $2 OR m.user_id = $3) FROM public.messages m WHERE m.channel_id = $1 AND m.created_at > now() - interval '1 minute' AND NOT m.scheduled")
            .bind(channel_id).bind(session_id).bind(user_id).fetch_one(&mut *tx).await.map_err(database_error)?;
        if global >= CHANNEL_MESSAGES_PER_MINUTE || personal >= PERSONAL_MESSAGES_PER_MINUTE {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "sending too quickly; try again shortly",
            ));
        }
    }
    if !attachment_ids.is_empty() {
        let owner =
            user_id.ok_or_else(|| ApiError::new(StatusCode::FORBIDDEN, "sign in to send files"))?;
        content["attachments"] =
            Value::Array(assets::attach(&mut *tx, attachment_ids, owner, channel_id).await?);
        for file in content["attachments"]
            .as_array_mut()
            .expect("attachment array")
        {
            if file["id"]
                .as_str()
                .is_some_and(|id| spoiler_attachment_ids.iter().any(|spoiler| spoiler == id))
            {
                file["spoiler"] = Value::Bool(true);
            }
        }
    }
    let mut found = mentions::parse(content["text"].as_str().unwrap_or(text), space_id.is_some());
    without_everyone(&mut found, bits);
    // Only accounts can ask the team for help; a guest's @feedback is text.
    // In the Caper DM, every new top-level message is feedback by itself.
    let reported = user_id.is_some()
        && (found.contains(&Mention::Feedback)
            || (!admin && root.is_none() && space_id.is_none() && is_team_dm));
    if user_id.is_none() {
        found.retain(|mention| *mention != Mention::Feedback);
    } else if reported && !found.contains(&Mention::Feedback) {
        // Every client then marks it "Caper team has been notified".
        found.push(Mention::Feedback);
    }
    let content = with_mentions(&mut *tx, content, &found, space_id, user_id).await?;
    let seq = head + 1;
    let id = random_id(15);
    let mut payload = json!({"id":id,"channelId":channel,"seq":seq.to_string(),"author":{"id":author_id,"name":name,"isGuest":user_id.is_none(),"avatarId":avatar_id},"content":content,"createdAt":Utc::now().to_rfc3339(),"clientMessageId":client_id});
    if let Some(reference) = reference {
        payload["replyTo"] = reference;
    }
    // Stamped when sent, so a look-alike display name can never claim it.
    if admin {
        payload["author"]["admin"] = json!(true);
    }
    if let Some((root_id, original)) = &thread_root {
        let mut participants = original["thread"]["participants"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if let Some(participant) = participants
            .iter_mut()
            .find(|person| person["id"] == author_id)
        {
            *participant = payload["author"].clone();
        } else if participants.len() < 5 {
            participants.push(payload["author"].clone());
        }
        let summary = json!({"replyCount":original["thread"]["replyCount"].as_u64().unwrap_or(0)+1,"participants":participants,"seq":seq.to_string()});
        payload["threadRootId"] = json!(root);
        payload["broadcast"] = json!(broadcast);
        payload["thread"] = summary.clone();
        // The summary and reply/outbox share the channel lock and transaction.
        // Every reply carries this revision so replay can refresh its parent
        // without a second event or a gap in the shared channel sequence.
        sqlx::query(
            "UPDATE public.messages SET payload=jsonb_set(payload,'{thread}',$2) WHERE id=$1",
        )
        .bind(root_id)
        .bind(summary)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }
    let message_id: i64 = sqlx::query_scalar("INSERT INTO public.messages (external_id, channel_id, session_id, user_id, client_message_id, request_hash, channel_seq, payload, thread_root_id, broadcast, scheduled) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) RETURNING id")
        .bind(id).bind(channel_id).bind(session_id).bind(user_id).bind(client_id).bind(hash).bind(seq).bind(&payload).bind(thread_root.as_ref().map(|row| row.0)).bind(broadcast).bind(!rate_limited).fetch_one(&mut *tx).await.map_err(database_error)?;
    assets::link(&mut *tx, attachment_ids, message_id).await?;
    if let (true, Some(reporter)) = (reported, user_id) {
        let thread = thread_root.as_ref().map_or(message_id, |row| row.0);
        crate::feedback::record(&mut *tx, message_id, channel_id, thread, reporter).await?;
    }
    // Combine the trailing notification enqueue, DM read cursor advance, outbox
    // event insert, and channel head update into one round trip under the lock.
    let event_payload = json!({"type":"message.created","schemaVersion":1,"channelId":channel,"seq":seq.to_string(),"message":&payload});
    let advances_direct_read = space_id.is_none() && (thread_root.is_none() || broadcast);
    if let (Some(user), true) = (user_id, advances_direct_read) {
        // Only for its members: a feedback-team visitor keeps no read marker.
        // Non-broadcast DM thread replies must not advance the main DM's read cursor.
        sqlx::query(
            "WITH nj AS (
                 INSERT INTO public.notification_jobs (message_id) VALUES ($5)
             ), dr AS (
                 INSERT INTO public.direct_reads (channel_id,user_id,seq)
                 SELECT $1,$4,$2
                 WHERE EXISTS(SELECT 1 FROM public.direct_conversations d WHERE d.channel_id=$1 AND $4 IN (d.low_user_id,d.high_user_id))
                    OR public.direct_group_member($1,$4)
                 ON CONFLICT (channel_id,user_id) DO UPDATE SET seq=GREATEST(direct_reads.seq,EXCLUDED.seq)
             ), ev AS (
                 INSERT INTO public.channel_events (channel_id, seq, payload) VALUES ($1,$2,$3)
             )
             UPDATE public.channels SET last_seq = $2 WHERE id = $1",
        )
        .bind(channel_id)
        .bind(seq)
        .bind(&event_payload)
        .bind(user)
        .bind(message_id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
        crate::push::wake();
    } else if user_id.is_some() {
        sqlx::query(
            "WITH nj AS (
                 INSERT INTO public.notification_jobs (message_id) VALUES ($4)
             ), ev AS (
                 INSERT INTO public.channel_events (channel_id, seq, payload) VALUES ($1,$2,$3)
             )
             UPDATE public.channels SET last_seq = $2 WHERE id = $1",
        )
        .bind(channel_id)
        .bind(seq)
        .bind(&event_payload)
        .bind(message_id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
        crate::push::wake();
    } else {
        sqlx::query(
            "WITH ev AS (
                 INSERT INTO public.channel_events (channel_id, seq, payload) VALUES ($1,$2,$3)
             )
             UPDATE public.channels SET last_seq = $2 WHERE id = $1",
        )
        .bind(channel_id)
        .bind(seq)
        .bind(&event_payload)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }
    // Sending in a DM (or broadcasting a DM thread reply) read it up to here:
    // the sender's phones follow.
    let read_by = user_id.filter(|_| advances_direct_read);
    Ok((payload, true, read_by))
}

/// What older clients show for a join message: they render it as text.
const JOINED_TEXT: &str = "joined the space.";

/// Posts "joined the space" for `user` in the space's join channel: a message
/// from them, marked `content.event = "joined"`, that never notifies anyone or
/// counts as unread. Skipped when the space has no join channel, or when they
/// already announced a join there within a day, so leaving and rejoining can't
/// flood it. The caller holds the space row, matching the space -> channel
/// lock order of sends. Returns whether a message was posted.
pub(crate) async fn announce_join(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    space: i64,
    user: i64,
) -> Result<bool, ApiError> {
    let channel: Option<(i64, String, i64)> = sqlx::query_as(
        "SELECT c.id,c.external_id,c.last_seq FROM public.spaces s
         JOIN public.channels c ON c.id=s.join_channel_id
         WHERE s.id=$1 AND c.deleted_at IS NULL AND NOT c.private FOR UPDATE OF c",
    )
    .bind(space)
    .fetch_optional(&mut **tx)
    .await
    .map_err(database_error)?;
    let Some((channel_id, channel, head)) = channel else {
        return Ok(false);
    };
    let recent: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM public.messages m
         WHERE m.channel_id=$1 AND m.user_id=$2 AND m.created_at > now()-interval '1 day'
           AND m.payload->'content'->>'event'='joined')",
    )
    .bind(channel_id)
    .bind(user)
    .fetch_one(&mut **tx)
    .await
    .map_err(database_error)?;
    if recent {
        return Ok(false);
    }
    let (author_id, name, avatar_id): (String, String, i16) = sqlx::query_as(
        "SELECT external_id,display_name,avatar_id FROM public.users WHERE id=$1 AND display_name IS NOT NULL",
    )
    .bind(user)
    .fetch_one(&mut **tx)
    .await
    .map_err(database_error)?;
    // A session of its own whose token nobody holds: it only attributes the
    // message, the way a send's session does.
    let token = rand::rng().random::<[u8; 32]>();
    let session: i64 = sqlx::query_scalar(
        "INSERT INTO public.chat_sessions (external_id, token_hash, user_id, name) VALUES ($1,$2,$3,$4) RETURNING id",
    )
    .bind(random_id(12))
    .bind(Sha256::digest(token).as_slice())
    .bind(user)
    .bind(&name)
    .fetch_one(&mut **tx)
    .await
    .map_err(database_error)?;
    let seq = head + 1;
    let id = random_id(15);
    let client_id = Uuid::new_v4();
    let mut payload = json!({"id":id,"channelId":channel,"seq":seq.to_string(),
        "author":{"id":author_id,"name":name,"isGuest":false,"avatarId":avatar_id},
        "content":{"version":1,"type":"text","text":JOINED_TEXT,"event":"joined"},
        "createdAt":Utc::now().to_rfc3339(),"clientMessageId":client_id});
    if crate::feedback::team_member(tx, Some(user)).await? {
        payload["author"]["admin"] = json!(true);
    }
    sqlx::query("INSERT INTO public.messages (external_id, channel_id, session_id, user_id, client_message_id, request_hash, channel_seq, payload) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)")
        .bind(&id).bind(channel_id).bind(session).bind(user).bind(client_id)
        .bind(Sha256::digest(b"\0joined\0").as_slice()).bind(seq).bind(&payload)
        .execute(&mut **tx).await.map_err(database_error)?;
    sqlx::query("INSERT INTO public.channel_events (channel_id, seq, payload) VALUES ($1,$2,$3)")
        .bind(channel_id).bind(seq)
        .bind(json!({"type":"message.created","schemaVersion":1,"channelId":channel,"seq":seq.to_string(),"message":payload}))
        .execute(&mut **tx).await.map_err(database_error)?;
    sqlx::query("UPDATE public.channels SET last_seq=$2 WHERE id=$1")
        .bind(channel_id)
        .bind(seq)
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;
    Ok(true)
}

/// Publishes events committed outside a chat request, such as join messages.
pub(crate) fn wake(state: &AppState, committed: bool) {
    if let (true, Some(chat)) = (committed, state.chat.as_ref()) {
        chat.wake.notify_one();
    }
}

/// Without Mention everyone, `@everyone` and `@here` stay plain text: they
/// are not recorded, so they neither notify nor highlight.
fn without_everyone(found: &mut Vec<Mention>, bits: Option<i64>) {
    if !permissions::holds(bits, permissions::MENTION_EVERYONE) {
        found.retain(|mention| !matches!(mention, Mention::Everyone | Mention::Here));
    }
}

/// Adds `content.mentions` for `@everyone`/`@here` and for any existing
/// account named, in channels and DMs alike, so people can point each other at
/// someone. Tagging is not access: notifications must check read access
/// themselves. Unknown names stay plain text and are not recorded.
async fn with_mentions(
    connection: &mut sqlx::PgConnection,
    mut content: Value,
    found: &[Mention],
    space_id: Option<i64>,
    sender_user_id: Option<i64>,
) -> Result<Value, ApiError> {
    let names: Vec<&str> = found
        .iter()
        .filter_map(|mention| match mention {
            Mention::User(name) => Some(name.as_str()),
            Mention::Channel(_) | Mention::Everyone | Mention::Here | Mention::Feedback => None,
        })
        .collect();
    let accounts: Vec<(String, String)> = if names.is_empty() {
        Vec::new()
    } else {
        sqlx::query_as(
            "SELECT username,external_id FROM public.users WHERE username=ANY($1) AND deleted_at IS NULL",
        )
        .bind(&names)
        .fetch_all(&mut *connection)
        .await
        .map_err(database_error)?
    };
    let unmatched_names: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| !accounts.iter().any(|(username, _)| username == name))
        .collect();
    let roles: Vec<(String, String, Option<i32>)> =
        if let (Some(space), false) = (space_id, unmatched_names.is_empty()) {
            sqlx::query_as(
                "SELECT external_id, name, color
                 FROM public.space_roles
                 WHERE space_id=$1 AND deleted_at IS NULL AND NOT everyone
                   AND (LOWER(name)=ANY($2) OR LOWER(REPLACE(name, ' ', '_'))=ANY($2))
                 ORDER BY position DESC, id ASC",
            )
            .bind(space)
            .bind(&unmatched_names)
            .fetch_all(&mut *connection)
            .await
            .map_err(database_error)?
        } else {
            Vec::new()
        };
    let channel_names: Vec<&str> = found
        .iter()
        .filter_map(|mention| match mention {
            Mention::Channel(name) => Some(name.as_str()),
            _ => None,
        })
        .collect();
    let channels: Vec<(String, String)> =
        if let (Some(space), false) = (space_id, channel_names.is_empty()) {
            sqlx::query_as(
                "SELECT external_id, name
                 FROM public.channels
                 WHERE space_id=$1 AND deleted_at IS NULL AND LOWER(name)=ANY($2)
                   AND (($3::bigint IS NULL AND NOT private)
                        OR ($3::bigint IS NOT NULL AND public.can_view_channel(id, $3)))
                 ORDER BY id ASC",
            )
            .bind(space)
            .bind(&channel_names)
            .bind(sender_user_id)
            .fetch_all(&mut *connection)
            .await
            .map_err(database_error)?
        } else {
            Vec::new()
        };
    let entries: Vec<Value> = found
        .iter()
        .filter_map(|mention| match mention {
            Mention::Everyone => Some(json!({"type":"everyone"})),
            Mention::Here => Some(json!({"type":"here"})),
            Mention::Feedback => Some(json!({"type":"feedback"})),
            Mention::User(name) => accounts
                .iter()
                .find(|(username, _)| username == name)
                .map(|(username, id)| json!({"type":"user","id":id,"username":username}))
                .or_else(|| {
                    roles
                        .iter()
                        .find(|(_, role_name, _)| {
                            let lower = role_name.to_ascii_lowercase();
                            lower == *name || lower.replace(' ', "_") == *name
                        })
                        .map(|(id, role_name, color)| {
                            let mut entry = json!({"type":"role","id":id,"name":role_name});
                            if let Some(color) = color {
                                entry["color"] = json!(color);
                            }
                            entry
                        })
                }),
            Mention::Channel(name) => channels
                .iter()
                .find(|(_, ch_name)| ch_name.eq_ignore_ascii_case(name))
                .map(|(id, ch_name)| json!({"type":"channel","id":id,"name":ch_name})),
        })
        .collect();
    if !entries.is_empty() {
        content["mentions"] = Value::Array(entries);
    }
    Ok(content)
}

#[cfg(test)]
async fn persist_reaction(
    pool: &PgPool,
    channel: &str,
    message: &str,
    token: &str,
    emoji: &str,
    active: bool,
) -> Result<Value, ApiError> {
    Ok(react(pool, channel, message, token, emoji, active).await?.0)
}

/// Adds or removes one reaction. Returns its `message.reactions` event and,
/// when the reaction changed on someone else's message, that message's author.
async fn react(
    pool: &PgPool,
    channel: &str,
    message: &str,
    token: &str,
    emoji: &str,
    active: bool,
) -> Result<(Value, Option<i64>), ApiError> {
    let mut tx = pool.begin().await.map_err(database_error)?;
    let (_, _, _, user_id, _, _) = authorize_sender(&mut tx, token).await?;
    // Match message creation's space -> channel lock order. In particular, a
    // membership revocation which won the space lock cannot be bypassed using
    // a snapshot taken while this request was waiting.
    let space_id = lock_channel_space(&mut tx, channel).await?;
    let access: Option<(i64, i64, Option<i64>)> = sqlx::query_as(
        "SELECT c.id,c.last_seq,NULLIF(p.bits,0)
         FROM public.channels c LEFT JOIN public.spaces s ON s.id=c.space_id
         CROSS JOIN LATERAL (SELECT CASE WHEN c.space_id IS NULL OR $2::bigint IS NULL THEN NULL ELSE public.channel_permissions(c.id,$2) END AS bits OFFSET 0) p
         WHERE c.external_id=$1 AND c.deleted_at IS NULL AND $2::bigint IS NOT NULL
           AND ((s.deleted_at IS NULL AND NOT s.demo
                 AND EXISTS(SELECT 1 FROM public.space_members sm WHERE sm.space_id=s.id AND sm.user_id=$2 AND sm.deleted_at IS NULL)
                 AND p.bits&1<>0
                 AND EXISTS(SELECT 1 FROM public.channel_joins cj WHERE cj.channel_id=c.id AND cj.user_id=$2 AND cj.deleted_at IS NULL))
                OR (c.space_id IS NULL AND EXISTS(SELECT 1 FROM public.direct_conversations d
                    JOIN public.users lo ON lo.id=d.low_user_id JOIN public.users hi ON hi.id=d.high_user_id
                    WHERE d.channel_id=c.id AND $2 IN (d.low_user_id,d.high_user_id) AND lo.deleted_at IS NULL AND hi.deleted_at IS NULL))
                OR (c.space_id IS NULL AND public.direct_group_member(c.id,$2))
                OR ((s.id IS NULL OR (s.deleted_at IS NULL AND NOT s.demo)) AND public.feedback_access(c.id,$2)))
         FOR UPDATE OF c")
        .bind(channel).bind(user_id).fetch_optional(&mut *tx).await.map_err(database_error)?;
    let (channel_id, head, bits) =
        access.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "channel not found"))?;
    if active {
        permissions::require(bits, permissions::ADD_REACTIONS)?;
    }
    if let (None, Some(user_id)) = (space_id, user_id) {
        crate::direct::authorize_interaction(&mut tx, channel_id, user_id).await?;
    }
    let row: Option<(i64, Value, Option<i64>)> = sqlx::query_as(
        "SELECT id,payload,user_id FROM public.messages WHERE channel_id=$1 AND external_id=$2 AND deleted_at IS NULL FOR UPDATE",
    )
    .bind(channel_id)
    .bind(message)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    let (message_id, mut payload, author) =
        row.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "message not found"))?;
    let (exists, recent, kinds, actors, total): (bool, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT EXISTS(SELECT 1 FROM public.message_reactions WHERE message_id=$1 AND emoji=$2 AND user_id=$3 AND deleted_at IS NULL),
                (SELECT count(*) FROM public.message_reaction_activity a JOIN public.messages m ON m.id=a.message_id
                 WHERE m.channel_id=$4 AND a.user_id=$3 AND a.created_at > now()-interval '1 minute'),
                r.kinds, r.actors, r.total
         FROM (SELECT count(DISTINCT emoji) AS kinds,
                      count(*) FILTER (WHERE emoji=$2) AS actors,
                      count(*) AS total
               FROM public.message_reactions WHERE message_id=$1 AND deleted_at IS NULL) r",
    )
    .bind(message_id)
    .bind(emoji)
    .bind(user_id)
    .bind(channel_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;

    if exists != active {
        if recent >= 60 {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "reaction updates too frequent",
            ));
        }
        if active {
            if (actors == 0 && kinds >= MAX_REACTION_KINDS) || total >= MAX_REACTIONS_TOTAL {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "reaction limit reached",
                ));
            }
            if actors == 0 {
                crate::emojis::require_usable(&mut tx, emoji, user_id, space_id).await?;
            }
            sqlx::query(
                "WITH ins AS (
                     INSERT INTO public.message_reactions(message_id,emoji,user_id,seq) VALUES($1,$2,$3,$4)
                 ), pruned AS (
                     DELETE FROM public.message_reaction_activity WHERE user_id=$3 AND created_at <= now()-interval '1 minute'
                 )
                 INSERT INTO public.message_reaction_activity(message_id,user_id) VALUES($1,$3)",
            )
            .bind(message_id)
            .bind(emoji)
            .bind(user_id)
            .bind(head + 1)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
        } else {
            sqlx::query(
                "WITH upd AS (
                     UPDATE public.message_reactions SET deleted_at=now() WHERE message_id=$1 AND emoji=$2 AND user_id=$3 AND deleted_at IS NULL
                 ), pruned AS (
                     DELETE FROM public.message_reaction_activity WHERE user_id=$3 AND created_at <= now()-interval '1 minute'
                 )
                 INSERT INTO public.message_reaction_activity(message_id,user_id) VALUES($1,$3)",
            )
            .bind(message_id)
            .bind(emoji)
            .bind(user_id)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
        }
    }

    let rows: Vec<(String, Vec<String>, Option<Value>)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT r.emoji,array_agg(u.external_id ORDER BY u.external_id),{} FROM public.message_reactions r JOIN public.users u ON u.id=r.user_id AND u.deleted_at IS NULL {} WHERE r.message_id=$1 AND r.deleted_at IS NULL GROUP BY r.emoji,e.id ORDER BY r.emoji",
        crate::emojis::REACTION_DETAILS, crate::emojis::REACTION_JOIN)))
        .bind(message_id).fetch_all(&mut *tx).await.map_err(database_error)?;
    // A custom emoji's name and image travel with the snapshot, so every
    // reader can show it without knowing its space.
    let mut reactions: Vec<Value> = rows
        .into_iter()
        .map(|(emoji, author_ids, custom)| {
            let mut reaction = json!({"emoji":emoji,"authorIds":author_ids});
            if let Some(custom) = custom {
                reaction["custom"] = custom;
            }
            reaction
        })
        .collect();
    // Keep surviving groups in place; a newly introduced emoji goes at the end.
    // Using the snapshot also avoids moving a group when its first reactor leaves.
    if let Some(order) = payload["reactions"].as_array() {
        reactions.sort_by_key(|reaction| {
            order
                .iter()
                .position(|previous| previous["emoji"] == reaction["emoji"])
                .unwrap_or(usize::MAX)
        });
    }
    let seq = if exists == active {
        payload
            .get("reactionSeq")
            .and_then(Value::as_str)
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    } else {
        head + 1
    };
    let event = json!({"type":"message.reactions","schemaVersion":1,"channelId":channel,"seq":seq.to_string(),"messageId":message,"reactions":reactions});
    if exists != active {
        payload["reactions"] = event["reactions"].clone();
        payload["reactionSeq"] = json!(seq.to_string());
        sqlx::query(
            "WITH msg AS (
                 UPDATE public.messages SET payload=$2 WHERE id=$1
             ), ev AS (
                 INSERT INTO public.channel_events(channel_id,seq,payload) VALUES($3,$4,$5)
             )
             UPDATE public.channels SET last_seq=$4 WHERE id=$3",
        )
        .bind(message_id)
        .bind(payload)
        .bind(channel_id)
        .bind(seq)
        .bind(&event)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }
    tx.commit().await.map_err(database_error)?;
    let author = author.filter(|author| exists != active && Some(*author) != user_id);
    Ok((event, author))
}

async fn persist_pin(
    pool: &PgPool,
    channel: &str,
    message: &str,
    token: &str,
    active: bool,
) -> Result<Value, ApiError> {
    let mut tx = pool.begin().await.map_err(database_error)?;
    let (_, author_id, name, user_id, avatar_id, _) = authorize_sender(&mut tx, token).await?;
    // Match the space -> channel lock order of membership edits/reactions.
    // Read permissions after waiting, never from a pre-revocation snapshot.
    let space_id = lock_channel_space(&mut tx, channel).await?;
    let access: Option<(i64, i64, String, Option<i64>)> = sqlx::query_as(
        "SELECT c.id,c.last_seq,c.name,NULLIF(p.bits,0)
         FROM public.channels c LEFT JOIN public.spaces s ON s.id=c.space_id
         CROSS JOIN LATERAL (SELECT CASE WHEN c.space_id IS NULL OR $2::bigint IS NULL THEN NULL ELSE public.channel_permissions(c.id,$2) END AS bits OFFSET 0) p
         WHERE c.external_id=$1 AND c.deleted_at IS NULL AND $2::bigint IS NOT NULL
           AND ((s.deleted_at IS NULL AND NOT s.demo
                 AND EXISTS(SELECT 1 FROM public.space_members sm WHERE sm.space_id=s.id AND sm.user_id=$2 AND sm.deleted_at IS NULL)
                 AND p.bits&1<>0
                 AND EXISTS(SELECT 1 FROM public.channel_joins cj WHERE cj.channel_id=c.id AND cj.user_id=$2 AND cj.deleted_at IS NULL))
                OR (c.space_id IS NULL AND EXISTS(SELECT 1 FROM public.direct_conversations d
                    JOIN public.users lo ON lo.id=d.low_user_id JOIN public.users hi ON hi.id=d.high_user_id
                    WHERE d.channel_id=c.id AND $2 IN (d.low_user_id,d.high_user_id) AND lo.deleted_at IS NULL AND hi.deleted_at IS NULL))
                OR (c.space_id IS NULL AND public.direct_group_member(c.id,$2))
                OR ((s.id IS NULL OR (s.deleted_at IS NULL AND NOT s.demo)) AND public.feedback_access(c.id,$2)))
         FOR UPDATE OF c")
        .bind(channel).bind(user_id).fetch_optional(&mut *tx).await.map_err(database_error)?;
    let (channel_id, head, channel_name, bits) =
        access.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "channel not found"))?;
    permissions::require(bits, permissions::PIN_MESSAGES)?;
    if let (None, Some(user_id)) = (space_id, user_id) {
        crate::direct::authorize_interaction(&mut tx, channel_id, user_id).await?;
    }
    type PinTargetRow = (i64, Value, Option<i16>, Option<String>, Option<i64>, bool);
    let row: Option<PinTargetRow> = sqlx::query_as(
        "SELECT m.id,m.payload,u.avatar_id,u.display_name,m.thread_root_id,m.broadcast FROM public.messages m LEFT JOIN public.users u ON u.id=m.user_id AND u.deleted_at IS NULL WHERE m.channel_id=$1 AND m.external_id=$2 AND m.deleted_at IS NULL FOR UPDATE OF m")
        .bind(channel_id).bind(message).fetch_optional(&mut *tx).await.map_err(database_error)?;
    let (message_id, mut payload, message_avatar, message_name, thread_root_id, broadcast) =
        row.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "message not found"))?;
    if active && thread_root_id.is_some() && !broadcast {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "thread replies can't be pinned unless also sent to the channel",
        ));
    }
    let pinned = payload.get("pin").is_some_and(Value::is_object);
    let changed = pinned != active;
    let seq = if changed {
        head + 1
    } else {
        payload
            .get("pinSeq")
            .and_then(Value::as_str)
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    if changed {
        let recent: i64 = sqlx::query_scalar(
            "WITH pruned AS (
                 DELETE FROM public.message_pin_activity
                 WHERE user_id=$2 AND created_at <= now()-interval '1 minute'
             )
             SELECT count(*) FROM public.message_pin_activity a
             JOIN public.messages m ON m.id=a.message_id
             WHERE m.channel_id=$1 AND a.user_id=$2 AND a.created_at > now()-interval '1 minute'",
        )
        .bind(channel_id)
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
        if recent >= 60 {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "pin updates too frequent",
            ));
        }
        if active {
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM public.messages WHERE channel_id=$1 AND jsonb_typeof(payload->'pin')='object'")
                .bind(channel_id).fetch_one(&mut *tx).await.map_err(database_error)?;
            if count >= MAX_PINS_PER_CHANNEL {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "channel pin limit reached (100)",
                ));
            }
        }
        payload["pin"] = if active {
            json!({"author":{"id":author_id,"name":name,"isGuest":false,"avatarId":avatar_id},"createdAt":Utc::now().to_rfc3339()})
        } else {
            Value::Null
        };
    }
    payload["pinSeq"] = json!(seq.to_string());
    let event = json!({"type":"message.pin","schemaVersion":1,"channelId":channel,"seq":seq.to_string(),"message":enrich_author(payload.clone(),message_avatar,message_name.as_deref())});
    if changed {
        sqlx::query(
            "WITH pa AS (
                 INSERT INTO public.message_pin_activity(message_id,user_id) VALUES($1,$6)
             ), msg AS (
                 UPDATE public.messages SET payload=$2 WHERE id=$1
             ), ev AS (
                 INSERT INTO public.channel_events(channel_id,seq,payload) VALUES($3,$4,$5)
             )
             UPDATE public.channels SET last_seq=$4 WHERE id=$3",
        )
        .bind(message_id)
        .bind(payload)
        .bind(channel_id)
        .bind(seq)
        .bind(&event)
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
        if let (Some(space_id), Some(actor_id)) = (space_id, user_id) {
            let (action, changes) = if active {
                (
                    "channel.message.pin",
                    json!([{"key":"messageId","old":null,"new":message}]),
                )
            } else {
                (
                    "channel.message.unpin",
                    json!([{"key":"messageId","old":message,"new":null}]),
                )
            };
            crate::spaces::roles::audit_channel(
                &mut tx,
                space_id,
                channel_id,
                actor_id,
                action,
                (channel, &channel_name),
                changes,
            )
            .await?;
        }
    }
    tx.commit().await.map_err(database_error)?;
    Ok(event)
}

/// How many published events per channel to keep beyond `REPLAY_LIMIT` before
/// the background pruner reclaims old operational replay rows.
const CHANNEL_EVENTS_RETAIN_WINDOW: i64 = 5_000;
const CHANNEL_EVENTS_PRUNE_BATCH: i64 = 2_000;
const CHANNEL_EVENTS_PRUNE_INTERVAL: Duration = Duration::from_secs(15 * 60);

/// API replicas claim disjoint outbox batches. Broker arrival order is not an
/// ordering authority: gateways merge/replay the committed channel sequences.
pub(crate) fn spawn_publisher(chat: Chat) {
    let pruner_pool = chat.pool.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(CHANNEL_EVENTS_PRUNE_INTERVAL);
        interval.tick().await;
        loop {
            interval.tick().await;
            prune_published_events(&pruner_pool).await;
        }
    });
    tokio::spawn(async move {
        let mut backoff = Duration::from_secs(1);
        const MAX_IDLE: Duration = Duration::from_secs(10);
        loop {
            match publish_pending(&chat).await {
                Ok(true) => {
                    backoff = Duration::from_secs(1);
                    continue;
                }
                Ok(false) => {}
                Err(()) => {
                    backoff = Duration::from_secs(1);
                    tracing::warn!(
                        event_name = "chat_publish_retry",
                        "outbox publish will retry"
                    );
                }
            }
            tokio::select! {
                _ = chat.wake.notified() => {
                    backoff = Duration::from_secs(1);
                    crate::push::wake();
                }
                _ = tokio::time::sleep(backoff) => {
                    backoff = (backoff * 2).min(MAX_IDLE);
                }
            }
        }
    });
}

/// Reclaims old operational replay rows from `channel_events` that are both
/// older than 24 hours and well behind `REPLAY_LIMIT` (`2000`) from the
/// channel head, so the outbox table and its expression indexes stay bounded.
async fn prune_published_events(pool: &PgPool) {
    for _ in 0..8 {
        let deleted = sqlx::query(
            "DELETE FROM public.channel_events e
             USING (
                 SELECT e.channel_id, e.seq
                 FROM public.channel_events e
                 JOIN public.channels c ON c.id = e.channel_id
                 WHERE e.published_at IS NOT NULL
                   AND e.published_at < now() - interval '24 hours'
                   AND e.seq <= c.last_seq - $1
                 ORDER BY e.published_at ASC
                 LIMIT $2
             ) old
             WHERE e.channel_id = old.channel_id AND e.seq = old.seq",
        )
        .bind(CHANNEL_EVENTS_RETAIN_WINDOW)
        .bind(CHANNEL_EVENTS_PRUNE_BATCH)
        .execute(pool)
        .await;
        match deleted {
            Ok(result) if result.rows_affected() < CHANNEL_EVENTS_PRUNE_BATCH as u64 => break,
            Ok(_) => continue,
            Err(error) => {
                tracing::warn!(
                    event_name = "chat_outbox_prune_failed",
                    %error,
                    "failed to prune old channel_events rows"
                );
                break;
            }
        }
    }
}

async fn publish_pending(chat: &Chat) -> Result<bool, ()> {
    // Acquire a live broker connection BEFORE claiming rows with `FOR UPDATE`,
    // so a Valkey outage never opens a DB transaction or holds row locks, while
    // leaving `published_at IS NULL` for at-least-once retry once Valkey returns.
    // On outage, still project any pending forwards so Postgres replay stays
    // fresh before returning `Err(())`.
    let (conn_gen, mut connection) =
        match tokio::time::timeout(BROKER_TIMEOUT, chat.broker_connection()).await {
            Ok(Ok(pair)) => pair,
            _ => {
                if let Ok(pending) = sqlx::query_scalar::<_, Value>(
                    "SELECT e.payload FROM public.channel_events e
                     WHERE e.published_at IS NULL ORDER BY e.channel_id, e.seq LIMIT 64",
                )
                .fetch_all(&chat.pool)
                .await
                {
                    let targets = forwarding::event_targets(&pending);
                    if !targets.is_empty()
                        && let Ok(mut project_tx) = chat.pool.begin().await
                        && matches!(
                            forwarding::project_sources(&mut project_tx, &targets).await,
                            Ok(true)
                        )
                    {
                        let _ = project_tx.commit().await;
                    }
                }
                chat.discard_broker_connection(None).await;
                return Err(());
            }
        };
    #[derive(sqlx::FromRow)]
    struct ClaimedEvent {
        channel_id: i64,
        seq: i64,
        payload: Value,
        avatar_id: Option<i16>,
        display_name: Option<String>,
        external_id: Option<String>,
        avatar_asset: Option<String>,
        admin: bool,
    }
    let mut projected = false;
    loop {
        let mut tx = chat.pool.begin().await.map_err(|_| ())?;
        let rows: Vec<ClaimedEvent> = sqlx::query_as(
            "SELECT e.channel_id, e.seq, e.payload, u.avatar_id, u.display_name,
                    u.external_id, u.avatar_asset,
                    (u.id IS NOT NULL AND EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=u.id AND f.deleted_at IS NULL)) AS admin
             FROM public.channel_events e
             LEFT JOIN public.messages m ON m.channel_id=e.channel_id AND m.external_id=e.payload->'message'->>'id'
             LEFT JOIN public.users u ON u.id=m.user_id AND u.deleted_at IS NULL
             WHERE e.published_at IS NULL
             ORDER BY e.channel_id, e.seq
             LIMIT 64
             FOR UPDATE OF e SKIP LOCKED",
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(|_| ())?;
        if rows.is_empty() {
            return Ok(projected);
        }
        if !projected {
            let targets = forwarding::event_targets(rows.iter().map(|r| &r.payload));
            if !targets.is_empty()
                && forwarding::has_live_forwards(&mut *tx, &targets)
                    .await
                    .map_err(|_| ())?
            {
                // Release `channel_events` locks BEFORE projecting forwards so we
                // preserve the global `spaces -> channels -> channel_events`
                // lock order and can never deadlock with deletions.
                drop(tx);
                let mut project_tx = chat.pool.begin().await.map_err(|_| ())?;
                if forwarding::project_sources(&mut project_tx, &targets)
                    .await
                    .map_err(|_| ())?
                {
                    project_tx.commit().await.map_err(|_| ())?;
                }
                projected = true;
                continue;
            }
        }
        let count = rows.len();
        let mut publishes = redis::pipe();
        let (mut channels, mut seqs) = (Vec::with_capacity(count), Vec::with_capacity(count));
        let mut events = Vec::with_capacity(count);
        let mut known_people = crate::pictures::People::new();
        let jobs: Vec<_> = rows
            .iter()
            .filter_map(|row| crate::embeds::Job::from_event(&row.payload))
            .collect();
        for row in rows {
            if let Some(ext) = row.external_id {
                known_people.insert(
                    ext,
                    crate::pictures::Current {
                        asset: row.avatar_asset,
                        admin: row.admin,
                    },
                );
            }
            events.push(enrich_author(
                row.payload,
                row.avatar_id,
                row.display_name.as_deref(),
            ));
            channels.push(row.channel_id);
            seqs.push(row.seq);
        }
        // Enrich any missing people, reply attachments, and retired assets on `tx`
        // so we never check out extra pool connections while holding `FOR UPDATE`.
        if assets::has_reply_references(&events) {
            crate::pictures::load_missing_people(&mut *tx, &events, &mut known_people)
                .await
                .map_err(|_| ())?;
            let replies = assets::load_reply_attachments(&mut *tx, &events)
                .await
                .map_err(|_| ())?;
            crate::pictures::apply_people(&mut events, &known_people);
            assets::apply_reply_attachments(&mut events, &replies);
            // An event committed before a later edit replaced its files never hands
            // them out, including to gateways that do not conceal replays yet.
            assets::conceal_retired(&mut *tx, &mut events)
                .await
                .map_err(|_| ())?;
        } else {
            crate::pictures::load_missing_people(&mut *tx, &events, &mut known_people)
                .await
                .map_err(|_| ())?;
            let retired = assets::load_retired(&mut *tx, &events)
                .await
                .map_err(|_| ())?;
            crate::pictures::apply_people(&mut events, &known_people);
            assets::apply_retired(&mut events, &retired);
        }
        for event in events {
            let topic = format!("{TOPIC}:{}", event["channelId"].as_str().ok_or(())?);
            publishes
                .cmd("PUBLISH")
                .arg(topic)
                .arg(event.to_string())
                .ignore();
        }
        let published =
            tokio::time::timeout(BROKER_TIMEOUT, publishes.query_async::<()>(&mut connection))
                .await;
        if !matches!(published, Ok(Ok(()))) {
            chat.discard_broker_connection(Some(conn_gen)).await;
            return Err(());
        }
        sqlx::query("UPDATE public.channel_events e SET published_at = now() FROM unnest($1::bigint[], $2::bigint[]) AS p(channel_id, seq) WHERE e.channel_id = p.channel_id AND e.seq = p.seq")
            .bind(&channels)
            .bind(&seqs)
            .execute(&mut *tx)
            .await
            .map_err(|_| ())?;
        tx.commit().await.map_err(|_| ())?;
        crate::embeds::spawn(chat, jobs);
        tracing::info!(
            event_name = "chat_published",
            count,
            "outbox batch published"
        );
        return Ok(true);
    }
}

/// Outbox row: channel, sequence, payload, and the author's current avatar and
/// display name (absent for reactions, guests and deleted accounts).
#[cfg(test)]
type PendingEvent = (i64, i64, Value, Option<i16>, Option<String>);

/// Serves stored messages with the author's current avatar and, for accounts
/// that still exist, current display name; the stored name is the fallback.
pub(crate) fn enrich_author(
    mut payload: Value,
    avatar_id: Option<i16>,
    display_name: Option<&str>,
) -> Value {
    let author = if payload.get("message").is_some() {
        payload.pointer_mut("/message/author")
    } else {
        payload.get_mut("author")
    };
    if let Some(author) = author.and_then(Value::as_object_mut) {
        author.insert("avatarId".into(), json!(avatar_id));
        if let Some(name) = display_name {
            author.insert("name".into(), json!(name));
        }
    }
    payload
}

#[cfg(test)]
mod tests;
