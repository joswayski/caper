//! Messages written now and sent later, and the time zones that help pick
//! when. A scheduled message is checked like a send when it is scheduled, then
//! sent by whichever API replica claims it once it is due, through the same
//! send path and in the same transaction that marks it sent. It is sent even
//! if the device that scheduled it has since signed out, as long as the
//! account can still send there; otherwise it is marked failed with the
//! reason. Message text is never logged.
use crate::{
    ApiError, AppState,
    assets::{self, CdnSigner},
    auth::{Principal, random_id},
    chat::{self, Chat, PROFILE_TOPIC},
    drafts::READABLE,
};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, patch, post, put},
};
use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};
use std::{
    collections::{HashMap, HashSet},
    sync::{Mutex, OnceLock},
    time::Duration,
};
use uuid::Uuid;

/// Pending messages an account may have at once.
pub(crate) const MAX_PENDING: i64 = 100;
/// How far ahead a message may be scheduled: a year.
pub(crate) const MAX_AHEAD_DAYS: i64 = 365;
/// Busy or rate-limited sends are retried this many times before failing.
const MAX_ATTEMPTS: i16 = 8;
/// Senders sleep until the next pending message is due, at least this long
/// so a due message they can't claim yet is not polled in a busy loop...
const POLL: Duration = Duration::from_secs(2);
/// ...and at most this long, in case another replica scheduled one.
const IDLE: Duration = Duration::from_secs(30);
/// Senders per replica. Each holds a pool connection while it sends, so this
/// stays well under the default pool of 5.
const SENDERS: usize = 2;

/// Scheduling needs the conversation's chat session, like sending.
pub(crate) fn chat_routes() -> Router<AppState> {
    Router::new().route("/api/chat/channels/{channel}/scheduled", post(create))
}

/// Account routes, behind sign-in.
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/scheduled-messages", get(list))
        .route("/api/scheduled-messages/{id}", patch(change).delete(cancel))
        .route("/api/conversations/{channel}/time-zones", get(time_zones))
        .route("/api/account/time-zone", put(set_time_zone))
}

fn unavailable() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "scheduled messages unavailable",
    )
}

fn database_error(_: sqlx::Error) -> ApiError {
    tracing::error!(
        event_name = "scheduled_database_failed",
        "scheduled message database operation failed"
    );
    unavailable()
}

fn not_found() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "scheduled message not found")
}

fn pool(state: &AppState) -> Result<&PgPool, ApiError> {
    state.database.as_ref().ok_or_else(unavailable)
}

/// An IANA zone name Postgres knows, such as "America/New_York". Abbreviations
/// and POSIX offsets ("EST", "UTC+3") are refused: they ignore daylight time.
async fn known_zone(pool: &PgPool, zone: &str) -> Result<bool, ApiError> {
    if zone.is_empty()
        || zone.len() > 64
        || !zone
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/_+-".contains(c))
    {
        return Ok(false);
    }
    // pg_timezone_names reads the whole zone database on every query (~15 ms),
    // and every device reports its zone when it starts. Names it confirmed stay
    // valid for the process's life; there are only a few hundred of them.
    static KNOWN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let known = KNOWN.get_or_init(Default::default);
    if known.lock().unwrap().contains(zone) {
        return Ok(true);
    }
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pg_catalog.pg_timezone_names WHERE name=$1)",
    )
    .bind(zone)
    .fetch_one(pool)
    .await
    .map_err(database_error)?;
    if exists {
        known.lock().unwrap().insert(zone.to_owned());
    }
    Ok(exists)
}

async fn require_zone(pool: &PgPool, zone: &str) -> Result<(), ApiError> {
    if known_zone(pool, zone).await? {
        Ok(())
    } else {
        Err(ApiError::new(StatusCode::BAD_REQUEST, "unknown time zone"))
    }
}

/// From now (a minute of clock skew allowed) to `MAX_AHEAD_DAYS` ahead.
fn check_time(at: DateTime<Utc>) -> Result<(), ApiError> {
    let now = Utc::now();
    if at < now - TimeDelta::minutes(1) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "pick a time in the future",
        ));
    }
    if at > now + TimeDelta::days(MAX_AHEAD_DAYS) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "schedule up to a year ahead",
        ));
    }
    Ok(())
}

fn timestamp(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// A scheduled message as the API returns it, with its conversation.
#[derive(sqlx::FromRow)]
struct Row {
    external_id: String,
    channel: String,
    space: Option<String>,
    conversation: String,
    text: String,
    attachment_ids: Vec<String>,
    spoiler_ids: Vec<String>,
    suppress_embeds: bool,
    send_at: DateTime<Utc>,
    time_zone: String,
    status: String,
    failure: Option<String>,
    message: Option<String>,
    reply_to: Option<String>,
    reply_author: Option<String>,
    forward_channel: Option<String>,
    forward_message: Option<String>,
    forward_author: Option<String>,
}

/// `$1` is the author. The conversation is named as the author sees it: a
/// channel's name, the other person in a DM, or a group's title.
const SELECT: &str = "SELECT sm.external_id, c.external_id AS channel, sp.external_id AS space,
        COALESCE(CASE WHEN c.space_id IS NOT NULL THEN c.name END,
                 (SELECT u.display_name FROM public.direct_conversations d JOIN public.users u
                    ON u.id = CASE WHEN d.low_user_id=$1 THEN d.high_user_id ELSE d.low_user_id END
                  WHERE d.channel_id=c.id),
                 (SELECT public.direct_group_title(g.channel_id,$1) FROM public.direct_groups g WHERE g.channel_id=c.id),
                 c.name) AS conversation,
        sm.text, sm.attachment_ids, sm.spoiler_ids, sm.suppress_embeds, sm.send_at, sm.time_zone,
        sm.status, sm.failure, m.external_id AS message,
        sm.reply_to,
        (SELECT COALESCE(ru.display_name, r.payload->'author'->>'name') FROM public.messages r
           LEFT JOIN public.users ru ON ru.id=r.user_id AND ru.deleted_at IS NULL
         WHERE r.channel_id=sm.channel_id AND r.external_id=sm.reply_to AND r.deleted_at IS NULL) AS reply_author,
        sm.forward_channel, sm.forward_message,
        (SELECT COALESCE(fu.display_name, f.payload->'author'->>'name') FROM public.messages f
           JOIN public.channels fc ON fc.id=f.channel_id AND fc.deleted_at IS NULL
           LEFT JOIN public.users fu ON fu.id=f.user_id AND fu.deleted_at IS NULL
         WHERE fc.external_id=sm.forward_channel AND f.external_id=sm.forward_message AND f.deleted_at IS NULL) AS forward_author
    FROM public.scheduled_messages sm
    JOIN public.channels c ON c.id=sm.channel_id
    LEFT JOIN public.spaces sp ON sp.id=c.space_id
    LEFT JOIN public.messages m ON m.id=sm.message_id";

/// Describes rows with their still-staged files, signed like a message's.
async fn describe(
    pool: &PgPool,
    user: i64,
    rows: Vec<Row>,
    signer: Option<&CdnSigner>,
) -> Result<Vec<Value>, ApiError> {
    let ids: Vec<String> = rows
        .iter()
        .filter(|row| row.status != "sent")
        .flat_map(|row| row.attachment_ids.iter().cloned())
        .collect();
    let staged: HashMap<String, Value> = assets::staged(pool, user, None, &ids)
        .await
        .map_err(database_error)?
        .into_iter()
        .collect();
    Ok(rows
        .into_iter()
        .map(|row| {
            let mut files: Vec<Value> = row
                .attachment_ids
                .iter()
                .filter_map(|id| {
                    let mut file = staged.get(id)?.clone();
                    if row.spoiler_ids.contains(id) {
                        file["spoiler"] = json!(true);
                    }
                    Some(file)
                })
                .collect();
            assets::sign_files(&mut files, signer);
            let mut item = json!({
                "id": row.external_id,
                "channelId": row.channel,
                "spaceId": row.space,
                "conversationName": row.conversation,
                "text": row.text,
                "attachments": files,
                "suppressEmbeds": row.suppress_embeds,
                "sendAt": timestamp(row.send_at),
                "timeZone": row.time_zone,
                "status": row.status,
            });
            if let Some(failure) = row.failure {
                item["failure"] = json!(failure);
            }
            if let Some(message) = row.message {
                item["messageId"] = json!(message);
            }
            if let Some(id) = row.reply_to {
                item["replyTo"] = json!({"id": id, "authorName": row.reply_author});
            }
            if let (Some(channel), Some(message)) = (row.forward_channel, row.forward_message) {
                item["forward"] =
                    json!({"channelId": channel, "messageId": message, "authorName": row.forward_author});
            }
            item
        })
        .collect())
}

/// One of the author's scheduled messages, whatever its status.
async fn one(
    pool: &PgPool,
    user: i64,
    id: &str,
    signer: Option<&CdnSigner>,
) -> Result<Value, ApiError> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE sm.user_id=$1 AND sm.external_id=$2"
    )))
    .bind(user)
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(database_error)?;
    describe(pool, user, rows, signer)
        .await?
        .pop()
        .ok_or_else(not_found)
}

/// The author's other devices hear every change as `scheduled.updated`.
/// Best effort: devices also reload the list when they reconnect.
async fn announce(chat: Option<&Chat>, user: i64, item: &Value) {
    if let Some(chat) = chat {
        chat.scheduled.notify_waiters();
        chat.publish(
            PROFILE_TOPIC,
            &json!({"audience":[user],"event":{"type":"scheduled.updated","scheduled":item}}),
        )
        .await;
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct CreateInput {
    client_message_id: Uuid,
    #[serde(default)]
    text: String,
    #[serde(default)]
    attachment_ids: Vec<String>,
    #[serde(default)]
    spoiler_attachment_ids: Vec<String>,
    #[serde(default)]
    suppress_embeds: bool,
    /// A reply to this message in the same conversation, as in a send.
    #[serde(default)]
    reply_to_id: Option<String>,
    /// A forward of this message; `text` is its optional note.
    #[serde(default)]
    forward: Option<ForwardSource>,
    send_at: DateTime<Utc>,
    /// The zone the time was picked in, shown back to the author.
    time_zone: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ForwardSource {
    source_channel_id: String,
    source_message_id: String,
}

/// What a scheduled message sends: a message, maybe a reply, or a forward.
struct Content<'a> {
    text: &'a str,
    files: &'a [String],
    spoilers: &'a [String],
    suppress_embeds: bool,
    reply_to: Option<&'a str>,
    forward: Option<(&'a str, &'a str)>,
}

/// Sends `content` as `sender` inside `tx`, through the send or forward path.
async fn send(
    tx: &mut Transaction<'_, Postgres>,
    sender: chat::Sender,
    channel: &str,
    client_id: Uuid,
    content: &Content<'_>,
) -> Result<(Value, bool, Option<i64>), ApiError> {
    if let Some((source_channel, source_message)) = content.forward {
        let input = chat::ForwardInput {
            source_channel_id: source_channel.to_owned(),
            source_message_id: source_message.to_owned(),
            client_message_id: client_id,
            text: content.text.to_owned(),
        };
        return chat::forward_as(tx, sender, channel, input, false).await;
    }
    chat::send_as(
        tx,
        sender,
        channel,
        client_id,
        content.text,
        content.files,
        content.spoilers,
        None,
        false,
        content.reply_to,
        None,
        content.suppress_embeds,
        false,
    )
    .await
}

/// A scheduled send skips the per-minute send budgets so a burst goes out on
/// time; instead an author may schedule up to the personal budget into one
/// conversation within a minute of `at`. `except` is the message being moved.
async fn check_pace(
    tx: &mut Transaction<'_, Postgres>,
    user: i64,
    channel: &str,
    at: DateTime<Utc>,
    except: Option<&str>,
) -> Result<(), ApiError> {
    let near: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM public.scheduled_messages sm JOIN public.channels c ON c.id=sm.channel_id
         WHERE sm.user_id=$1 AND c.external_id=$2 AND sm.status='pending'
           AND sm.send_at > $3 - interval '1 minute' AND sm.send_at < $3 + interval '1 minute'
           AND sm.external_id IS DISTINCT FROM $4",
    )
    .bind(user)
    .bind(channel)
    .bind(at)
    .bind(except)
    .fetch_one(&mut **tx)
    .await
    .map_err(database_error)?;
    if near >= chat::PERSONAL_MESSAGES_PER_MINUTE {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "you can schedule up to 30 messages a minute in one conversation",
        ));
    }
    Ok(())
}

/// `POST /api/chat/channels/{channel}/scheduled` with the conversation's chat
/// token → the scheduled message. Everything a send checks (access, blocks,
/// text, files) is checked now by sending it in a savepoint that is rolled
/// back, so what is accepted would have sent; `check_pace` stands in for the
/// send rate. Retrying with the same
/// `clientMessageId` returns the message scheduled the first time.
async fn create(
    State(state): State<AppState>,
    Path(channel): Path<String>,
    headers: HeaderMap,
    Json(input): Json<CreateInput>,
) -> Result<Json<Value>, ApiError> {
    let chat = chat::enabled(&state)?;
    let pool = &chat.pool;
    check_time(input.send_at)?;
    if input.forward.is_some()
        && (input.reply_to_id.is_some()
            || !input.attachment_ids.is_empty()
            || input.suppress_embeds)
    {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "a forward can't also reply or carry files",
        ));
    }
    require_zone(pool, &input.time_zone).await?;
    let mut tx = pool.begin().await.map_err(database_error)?;
    let sender = chat::authorize_sender(&mut tx, chat::sender_token(&headers)?).await?;
    let session = sender.0;
    let user = sender
        .3
        .ok_or_else(|| ApiError::new(StatusCode::FORBIDDEN, "sign in to schedule messages"))?;
    // One account's schedules are written one at a time, so the cap holds.
    sqlx::query("SELECT id FROM public.users WHERE id=$1 FOR UPDATE")
        .bind(user)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    let existing: Option<(String, i64, String, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT sm.external_id, sm.user_id, c.external_id, sm.text, sm.send_at
         FROM public.scheduled_messages sm JOIN public.channels c ON c.id=sm.channel_id
         WHERE sm.client_message_id=$1",
    )
    .bind(input.client_message_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    if let Some((id, owner, existing_channel, existing_text, existing_send_at)) = existing {
        // Postgres TIMESTAMPTZ has microsecond resolution, whereas callers may
        // send nanosecond timestamps that round/truncate on insert.
        let same_send_at = (existing_send_at - input.send_at)
            .num_microseconds()
            .is_some_and(|delta| delta.abs() <= 1);
        if owner != user
            || existing_channel != channel
            || existing_text != input.text
            || !same_send_at
        {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "retry key already used for a different message",
            ));
        }
        drop(tx);
        return Ok(Json(one(pool, user, &id, chat.cdn.as_deref()).await?));
    }
    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM public.scheduled_messages WHERE user_id=$1 AND status='pending'",
    )
    .bind(user)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if pending >= MAX_PENDING {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "you can have up to 100 scheduled messages",
        ));
    }
    check_pace(&mut tx, user, &channel, input.send_at, None).await?;
    let mut trial = sqlx::Acquire::begin(&mut *tx)
        .await
        .map_err(database_error)?;
    let forward = input
        .forward
        .as_ref()
        .map(|f| (f.source_channel_id.as_str(), f.source_message_id.as_str()));
    let content = Content {
        text: &input.text,
        files: &input.attachment_ids,
        spoilers: &input.spoiler_attachment_ids,
        suppress_embeds: input.suppress_embeds,
        reply_to: input.reply_to_id.as_deref(),
        forward,
    };
    send(&mut trial, sender, &channel, Uuid::new_v4(), &content).await?;
    trial.rollback().await.map_err(database_error)?;
    let id = random_id(15);
    sqlx::query(
        "INSERT INTO public.scheduled_messages
           (external_id,user_id,session_id,channel_id,client_message_id,text,attachment_ids,spoiler_ids,suppress_embeds,send_at,time_zone,
            reply_to,forward_channel,forward_message)
         SELECT $1,$2,$3,c.id,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14 FROM public.channels c WHERE c.external_id=$4",
    )
    .bind(&id)
    .bind(user)
    .bind(session)
    .bind(&channel)
    .bind(input.client_message_id)
    .bind(&input.text)
    .bind(&input.attachment_ids)
    .bind(
        input
            .attachment_ids
            .iter()
            .filter(|id| input.spoiler_attachment_ids.contains(id))
            .collect::<Vec<_>>(),
    )
    .bind(input.suppress_embeds)
    .bind(input.send_at)
    .bind(&input.time_zone)
    .bind(&input.reply_to_id)
    .bind(forward.map(|f| f.0))
    .bind(forward.map(|f| f.1))
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    let item = one(pool, user, &id, chat.cdn.as_deref()).await?;
    announce(Some(chat), user, &item).await;
    Ok(Json(item))
}

/// `{"scheduled": [...]}`: the account's pending and failed messages in
/// conversations it can still read, soonest first.
async fn list(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let user = principal.user.id;
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE sm.user_id=$1 AND sm.status IN ('pending','failed')
           AND (sm.status = 'failed' OR ({READABLE}))
         ORDER BY sm.send_at, sm.id LIMIT 200"
    )))
    .bind(user)
    .fetch_all(pool)
    .await
    .map_err(database_error)?;
    let signer = state.chat.as_ref().and_then(|chat| chat.cdn.as_deref());
    Ok(Json(
        json!({"scheduled": describe(pool, user, rows, signer).await?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ChangeInput {
    #[serde(default)]
    send_at: Option<DateTime<Utc>>,
    #[serde(default)]
    time_zone: Option<String>,
    #[serde(default)]
    text: Option<String>,
}

type Editing = (
    i64,
    String,
    Vec<String>,
    Vec<String>,
    bool,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// `PATCH /api/scheduled-messages/{id}` `{"sendAt","timeZone"}` and/or
/// `{"text"}` → the message. A new time moves a pending or failed message
/// (the current time sends it now; a failed one is tried again from the
/// start). New text keeps the time and is checked like the original was, by
/// sending it in a savepoint that is rolled back.
async fn change(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(input): Json<ChangeInput>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let user = principal.user.id;
    match (input.send_at, input.time_zone.as_deref()) {
        (Some(at), Some(zone)) => {
            check_time(at)?;
            require_zone(pool, zone).await?;
        }
        (None, None) if input.text.is_some() => {}
        _ => {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "send a new time with its zone, new text, or both",
            ));
        }
    }
    let mut tx = pool.begin().await.map_err(database_error)?;
    if let Some(at) = input.send_at {
        // Like `create`, one account's moves are checked one at a time.
        sqlx::query("SELECT id FROM public.users WHERE id=$1 FOR UPDATE")
            .bind(user)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
        let target: Option<(String, String)> = sqlx::query_as(
            "SELECT c.external_id, sm.status FROM public.scheduled_messages sm JOIN public.channels c ON c.id=sm.channel_id
             WHERE sm.user_id=$1 AND sm.external_id=$2",
        )
        .bind(user)
        .bind(&id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?;
        let (channel, current_status) = target.ok_or_else(not_found)?;
        if current_status == "failed" {
            let pending: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM public.scheduled_messages WHERE user_id=$1 AND status='pending'",
            )
            .bind(user)
            .fetch_one(&mut *tx)
            .await
            .map_err(database_error)?;
            if pending >= MAX_PENDING {
                return Err(ApiError::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    "you can have up to 100 scheduled messages",
                ));
            }
        }
        check_pace(&mut tx, user, &channel, at, Some(&id)).await?;
    }
    if let Some(text) = &input.text {
        let editing: Option<Editing> = sqlx::query_as(
            "SELECT sm.session_id, c.external_id, sm.attachment_ids, sm.spoiler_ids, sm.suppress_embeds,
                    (SELECT r.external_id FROM public.messages r
                     WHERE r.channel_id=sm.channel_id AND r.external_id=sm.reply_to AND r.deleted_at IS NULL),
                    sm.forward_channel, sm.forward_message
             FROM public.scheduled_messages sm JOIN public.channels c ON c.id=sm.channel_id
             WHERE sm.user_id=$1 AND sm.external_id=$2 AND sm.status IN ('pending','failed')
             FOR UPDATE OF sm",
        )
        .bind(user)
        .bind(&id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?;
        let (
            session,
            channel,
            files,
            spoilers,
            suppress,
            reply_to,
            forward_channel,
            forward_message,
        ) = editing.ok_or_else(not_found)?;
        let mut trial = sqlx::Acquire::begin(&mut *tx)
            .await
            .map_err(database_error)?;
        let sender = author(&mut trial, session, user).await?;
        let content = Content {
            text,
            files: &files,
            spoilers: &spoilers,
            suppress_embeds: suppress,
            reply_to: reply_to.as_deref(),
            forward: forward_channel.as_deref().zip(forward_message.as_deref()),
        };
        send(&mut trial, sender, &channel, Uuid::new_v4(), &content).await?;
        trial.rollback().await.map_err(database_error)?;
    }
    let changed = sqlx::query(
        "UPDATE public.scheduled_messages SET text=COALESCE($5,text),
           send_at=COALESCE($3,send_at), time_zone=COALESCE($4,time_zone),
           status=CASE WHEN $3::timestamptz IS NULL THEN status ELSE 'pending' END,
           retry_at=CASE WHEN $3::timestamptz IS NULL THEN retry_at END,
           attempts=CASE WHEN $3::timestamptz IS NULL THEN attempts ELSE 0 END,
           failure=CASE WHEN $3::timestamptz IS NULL THEN failure END,
           updated_at=now()
         WHERE user_id=$1 AND external_id=$2 AND status IN ('pending','failed')",
    )
    .bind(user)
    .bind(&id)
    .bind(input.send_at)
    .bind(&input.time_zone)
    .bind(&input.text)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?
    .rows_affected();
    if changed == 0 {
        return Err(not_found());
    }
    tx.commit().await.map_err(database_error)?;
    let signer = state.chat.as_ref().and_then(|chat| chat.cdn.as_deref());
    let item = one(pool, user, &id, signer).await?;
    announce(state.chat.as_ref(), user, &item).await;
    Ok(Json(item))
}

/// `DELETE /api/scheduled-messages/{id}` → the canceled message. Its files
/// stay staged, so a client can put the message back in the composer.
async fn cancel(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let user = principal.user.id;
    let changed = sqlx::query(
        "UPDATE public.scheduled_messages SET status='canceled', updated_at=now()
         WHERE user_id=$1 AND external_id=$2 AND status IN ('pending','failed')",
    )
    .bind(user)
    .bind(&id)
    .execute(pool)
    .await
    .map_err(database_error)?
    .rows_affected();
    if changed == 0 {
        return Err(not_found());
    }
    let signer = state.chat.as_ref().and_then(|chat| chat.cdn.as_deref());
    let item = one(pool, user, &id, signer).await?;
    announce(state.chat.as_ref(), user, &item).await;
    Ok(Json(item))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct TimeZoneInput {
    time_zone: String,
}

/// `PUT /api/account/time-zone` `{"timeZone"}`: devices report their zone
/// when they start and when it changes.
async fn set_time_zone(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(input): Json<TimeZoneInput>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    require_zone(pool, &input.time_zone).await?;
    sqlx::query(
        "UPDATE public.users SET time_zone=$2 WHERE id=$1 AND time_zone IS DISTINCT FROM $2",
    )
    .bind(principal.user.id)
    .bind(&input.time_zone)
    .execute(pool)
    .await
    .map_err(database_error)?;
    Ok(Json(json!({"timeZone": input.time_zone})))
}

/// `GET /api/conversations/{channel}/time-zones` → who a message here
/// reaches, by time zone, not counting the viewer:
/// `{"recipient": {"name","timeZone"}|null, "zones": [{"timeZone","members","example"}],
///   "unknown": n}`. `recipient` is the other person in a one-to-one DM;
/// `zones` counts everyone else who can read the conversation, largest first,
/// with `example` naming one of them (whoever posted here most recently, so
/// it is likely someone the viewer knows), and `unknown` those whose devices
/// have not reported a zone yet.
async fn time_zones(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(channel): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let user = principal.user.id;
    let channel_id: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT c.id FROM public.channels c WHERE {READABLE} AND c.external_id=$2"
    )))
    .bind(user)
    .bind(&channel)
    .fetch_optional(pool)
    .await
    .map_err(database_error)?
    .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "conversation not found"))?;
    let zones: Vec<(Option<String>, i64, String)> = sqlx::query_as(
        "WITH readers AS (
           SELECT sm.user_id FROM public.channels c
             JOIN public.spaces s ON s.id=c.space_id AND s.deleted_at IS NULL
             JOIN public.space_members sm ON sm.space_id=s.id AND sm.deleted_at IS NULL
           WHERE c.id=$1 AND public.can_view_channel(c.id,sm.user_id)
           UNION SELECT low_user_id FROM public.direct_conversations WHERE channel_id=$1
           UNION SELECT high_user_id FROM public.direct_conversations WHERE channel_id=$1
           UNION SELECT user_id FROM public.direct_group_members WHERE channel_id=$1 AND deleted_at IS NULL),
         recent AS (
           SELECT m.user_id, max(m.channel_seq) AS seq FROM (
             SELECT user_id, channel_seq FROM public.messages
             WHERE channel_id=$1 AND deleted_at IS NULL ORDER BY channel_seq DESC LIMIT 500) m
           GROUP BY m.user_id),
         people AS (
           SELECT u.time_zone, u.display_name, count(*) OVER (PARTITION BY u.time_zone) AS members,
                  row_number() OVER (PARTITION BY u.time_zone
                                     ORDER BY recent.seq DESC NULLS LAST, u.display_name, u.id) AS rank
           FROM readers r JOIN public.users u ON u.id=r.user_id AND u.deleted_at IS NULL
           LEFT JOIN recent ON recent.user_id=u.id
           WHERE u.id<>$2)
         SELECT time_zone, members, display_name FROM people WHERE rank=1
         ORDER BY members DESC, time_zone",
    )
    .bind(channel_id)
    .bind(user)
    .fetch_all(pool)
    .await
    .map_err(database_error)?;
    let recipient: Option<(String, Option<String>, bool)> = sqlx::query_as(
        "SELECT u.display_name, u.time_zone,
                EXISTS(SELECT 1 FROM public.notification_settings ns WHERE ns.user_id=u.id AND ns.paused_until>now())
         FROM public.direct_conversations d JOIN public.users u
           ON u.id = CASE WHEN d.low_user_id=$2 THEN d.high_user_id ELSE d.low_user_id END
         WHERE d.channel_id=$1 AND $2 IN (d.low_user_id,d.high_user_id) AND u.deleted_at IS NULL",
    )
    .bind(channel_id)
    .bind(user)
    .fetch_optional(pool)
    .await
    .map_err(database_error)?;
    let unknown: i64 = zones
        .iter()
        .filter(|(zone, _, _)| zone.is_none())
        .map(|(_, count, _)| count)
        .sum();
    let zones: Vec<Value> = zones
        .into_iter()
        .filter_map(|(zone, members, example)| {
            Some(json!({"timeZone": zone?, "members": members, "example": example}))
        })
        .collect();
    Ok(Json(json!({
        "recipient": recipient.map(|(name, zone, paused)| json!({"name": name, "timeZone": zone, "paused": paused})),
        "zones": zones,
        "unknown": unknown,
    })))
}

/// Each API replica runs `SENDERS` loops that send the messages that are due,
/// each claiming one at a time so no two loops send the same one.
pub(crate) fn spawn_sender(chat: Chat) {
    for _ in 0..SENDERS {
        let chat = chat.clone();
        tokio::spawn(async move {
            loop {
                // Listen before reading the next due time, so a message
                // scheduled in between still wakes this sender.
                let scheduled = chat.scheduled.notified();
                tokio::pin!(scheduled);
                scheduled.as_mut().enable();
                match send_due(&chat).await {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(()) => tracing::warn!(
                        event_name = "scheduled_send_retry",
                        "scheduled send will retry"
                    ),
                }
                // Seconds until the next pending message is due; none pending
                // sleeps the longest, and a failed read looks again soon.
                let due: Option<f64> = sqlx::query_scalar(
                    "SELECT EXTRACT(EPOCH FROM min(COALESCE(retry_at, send_at)) - now())::float8
                     FROM public.scheduled_messages WHERE status='pending'",
                )
                .fetch_one(&chat.pool)
                .await
                .unwrap_or(Some(0.0));
                let wait = due.map_or(IDLE, |seconds| {
                    Duration::from_secs_f64(seconds.clamp(POLL.as_secs_f64(), IDLE.as_secs_f64()))
                });
                tokio::select! {
                    _ = &mut scheduled => {}
                    _ = tokio::time::sleep(wait) => {}
                }
            }
        });
    }
}

type Due = (
    i64,
    String,
    i64,
    i64,
    String,
    Uuid,
    String,
    Vec<String>,
    Vec<String>,
    bool,
    i16,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// Claims the most overdue sendable message outside `skip`'s conversations,
/// with its conversation's row ID.
async fn claim(tx: &mut Transaction<'_, Postgres>, skip: &[i64]) -> Result<Option<(i64, Due)>, ()> {
    type Row = (
        i64,
        i64,
        String,
        i64,
        i64,
        String,
        Uuid,
        String,
        Vec<String>,
        Vec<String>,
        bool,
        i16,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let row: Option<Row> = sqlx::query_as(
        "SELECT sm.channel_id, sm.id, sm.external_id, sm.user_id, sm.session_id, c.external_id, sm.client_message_id,
                sm.text, sm.attachment_ids, sm.spoiler_ids, sm.suppress_embeds, sm.attempts,
                -- A reply whose message was deleted meanwhile is sent as a plain message.
                (SELECT r.external_id FROM public.messages r
                 WHERE r.channel_id=sm.channel_id AND r.external_id=sm.reply_to AND r.deleted_at IS NULL),
                sm.forward_channel, sm.forward_message
         FROM public.scheduled_messages sm JOIN public.channels c ON c.id=sm.channel_id
         WHERE sm.status='pending' AND COALESCE(sm.retry_at, sm.send_at) <= now()
           AND sm.channel_id <> ALL($1)
           AND NOT EXISTS (
             SELECT 1 FROM public.scheduled_messages e
             WHERE e.user_id=sm.user_id AND e.channel_id=sm.channel_id AND e.status='pending'
               AND (e.send_at, e.id) < (sm.send_at, sm.id))
         ORDER BY COALESCE(sm.retry_at, sm.send_at) LIMIT 1
         FOR UPDATE OF sm SKIP LOCKED",
    )
    .bind(skip)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| ())?;
    Ok(row.map(|r| {
        (
            r.0,
            (
                r.1, r.2, r.3, r.4, r.5, r.6, r.7, r.8, r.9, r.10, r.11, r.12, r.13, r.14,
            ),
        )
    }))
}

/// Sends the most overdue message, if any is due. `Ok(true)` when one was
/// handled (sent, failed or put off), so the caller looks for the next.
/// One sender at a time owns a conversation: the others skip to messages in
/// other conversations, so a burst in one doesn't hold up the rest, and
/// senders never queue on one channel's lock. A message also waits while its
/// author's earlier one in the same conversation is still pending, so a
/// retry keeps that author's messages in order.
pub(crate) async fn send_due(chat: &Chat) -> Result<bool, ()> {
    let mut owned_elsewhere: Vec<i64> = Vec::new();
    let (mut tx, due) = loop {
        let mut tx = chat.pool.begin().await.map_err(|_| ())?;
        let due: Option<(i64, Due)> = claim(&mut tx, &owned_elsewhere).await?;
        let Some((channel, due)) = due else {
            return Ok(false);
        };
        let owned: bool =
            sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(731906, hashtext($1::text))")
                .bind(channel)
                .fetch_one(&mut *tx)
                .await
                .map_err(|_| ())?;
        if owned {
            break (tx, due);
        }
        owned_elsewhere.push(channel);
    };
    let (
        row,
        id,
        user,
        session,
        channel,
        client_id,
        text,
        files,
        spoilers,
        suppress,
        attempts,
        reply_to,
        forward_channel,
        forward_message,
    ) = due;
    // The send gets its own savepoint: a refusal leaves the claim usable to
    // record why.
    let mut attempt = sqlx::Acquire::begin(&mut *tx).await.map_err(|_| ())?;
    let sent = match author(&mut attempt, session, user).await {
        Ok(sender) => {
            let content = Content {
                text: &text,
                files: &files,
                spoilers: &spoilers,
                suppress_embeds: suppress,
                reply_to: reply_to.as_deref(),
                forward: forward_channel.as_deref().zip(forward_message.as_deref()),
            };
            send(&mut attempt, sender, &channel, client_id, &content).await
        }
        Err(error) => Err(error),
    };
    let outcome = match sent {
        Ok(sent) => {
            attempt.commit().await.map_err(|_| ())?;
            sqlx::query(
                "UPDATE public.scheduled_messages sm SET status='sent', retry_at=NULL, failure=NULL, updated_at=now(),
                   message_id=(SELECT m.id FROM public.messages m WHERE m.channel_id=sm.channel_id AND m.client_message_id=sm.client_message_id)
                 WHERE sm.id=$1",
            )
            .bind(row)
            .execute(&mut *tx)
            .await
            .map_err(|_| ())?;
            Some(sent)
        }
        Err(error) => {
            attempt.rollback().await.map_err(|_| ())?;
            let busy = matches!(
                error.status,
                StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
            );
            if busy && attempts + 1 < MAX_ATTEMPTS {
                // 15 s, 30 s, 1 min … up to 10 min.
                let wait = (15_i64 << attempts).min(600);
                sqlx::query(
                    "UPDATE public.scheduled_messages SET attempts=attempts+1, updated_at=now(),
                       retry_at=now() + make_interval(secs => $2) WHERE id=$1",
                )
                .bind(row)
                .bind(wait as f64)
                .execute(&mut *tx)
                .await
                .map_err(|_| ())?;
                tx.commit().await.map_err(|_| ())?;
                return Ok(true);
            }
            sqlx::query(
                "UPDATE public.scheduled_messages SET status='failed', attempts=attempts+1,
                   retry_at=NULL, failure=$2, updated_at=now() WHERE id=$1",
            )
            .bind(row)
            .bind(error.message)
            .execute(&mut *tx)
            .await
            .map_err(|_| ())?;
            None
        }
    };
    tx.commit().await.map_err(|_| ())?;
    if let Some((_, written, read_by)) = outcome {
        chat.wake.notify_one();
        chat::after_send(&chat.pool, Some(chat), written, read_by).await;
        tracing::info!(event_name = "scheduled_sent", "scheduled message sent");
    } else {
        tracing::info!(
            event_name = "scheduled_failed",
            "scheduled message could not be sent"
        );
    }
    if let Ok(item) = one(&chat.pool, user, &id, chat.cdn.as_deref()).await {
        announce(Some(chat), user, &item).await;
    }
    Ok(true)
}

/// The author as a send writes them, from the chat session the message was
/// scheduled in. Unlike a live send, an expired or signed-out session still
/// counts: the account scheduled it, not the device. A deleted account does
/// not send.
async fn author(
    connection: &mut sqlx::PgConnection,
    session: i64,
    user: i64,
) -> Result<chat::Sender, ApiError> {
    sqlx::query_as(
        "SELECT s.id, u.external_id, u.display_name, u.id, u.avatar_id, u.avatar_asset
         FROM public.chat_sessions s JOIN public.users u ON u.id=s.user_id
         WHERE s.id=$1 AND u.id=$2 AND u.deleted_at IS NULL AND u.username IS NOT NULL AND u.display_name IS NOT NULL",
    )
    .bind(session)
    .bind(user)
    .fetch_optional(connection)
    .await
    .map_err(|_| chat::unavailable())?
    .ok_or_else(|| ApiError::new(StatusCode::FORBIDDEN, "your account can no longer send this"))
}
