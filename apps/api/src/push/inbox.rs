//! Durable activity is derived from accessible sources, not best-effort push jobs.
//! Listing never acknowledges anything; read receipts apply only to explicit IDs.
use super::{bad_request, database_error, pool};
use crate::{ApiError, AppState, auth::Principal};
use axum::{
    Extension, Json, Router,
    extract::{Query, State},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

const SOURCES: &str = include_str!("inbox.sql");

/// Activity sources. `unread_only` reads only messages that can be unread:
/// those after the conversation's read position, and thread replies (read per
/// thread), as two index ranges instead of the conversation's whole history.
/// The branches never overlap. It also skips reactions the read position passed.
fn sources(unread_only: bool) -> String {
    let (messages, reaction) = if unread_only {
        (
            "CROSS JOIN LATERAL (
        SELECT * FROM public.messages m
        WHERE m.channel_id=v.id AND m.channel_seq>v.read_seq AND m.deleted_at IS NULL
        UNION ALL
        SELECT m.* FROM public.messages m
        WHERE v.joined AND m.channel_id=v.id AND m.thread_root_id IS NOT NULL
            AND m.channel_seq<=v.read_seq AND m.deleted_at IS NULL
            AND m.thread_root_id IN (
                SELECT DISTINCT COALESCE(p.thread_root_id, p.id)
                FROM public.chat_sessions ps
                JOIN public.messages p ON p.session_id=ps.id
                WHERE ps.user_id=$1 AND p.channel_id=v.id)
            AND m.channel_seq>COALESCE(
                (SELECT tr.seq FROM public.thread_reads tr
                 WHERE tr.thread_root_id=m.thread_root_id AND tr.user_id=$1), 0)) m",
            "r.seq IS NULL OR r.seq>v.read_seq",
        )
    } else {
        (
            "JOIN public.messages m ON m.channel_id=v.id AND m.deleted_at IS NULL",
            "true",
        )
    };
    SOURCES
        .replace("{messages}", messages)
        .replace("{reaction_scope}", reaction)
}

/// Activity sources narrowed to specific message/reaction primary keys so
/// `POST /api/notifications/inbox/read` does not scan a user's entire history.
fn sources_for_ids() -> String {
    SOURCES
        .replace(
            "{messages}",
            "JOIN public.messages m ON m.channel_id=v.id AND m.deleted_at IS NULL AND m.id=ANY($3)",
        )
        .replace("{reaction_scope}", "r.id=ANY($4)")
}

const PAGE_SIZE: usize = 40;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/notifications/inbox", get(list))
        .route("/api/notifications/inbox/read", post(read))
}

pub(crate) async fn count(pool: &PgPool, user: i64) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "{} SELECT count(*) FROM activity WHERE is_unread",
        sources(true)
    ))
    .bind(user)
    .fetch_one(pool)
    .await
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Filter {
    #[default]
    All,
    Dms,
    Mentions,
    Threads,
    Reactions,
    Invitations,
}

impl Filter {
    fn condition(&self) -> &'static str {
        match self {
            Self::All => "true",
            Self::Dms => "a.space_id IS NULL",
            Self::Mentions => "a.kind='mention'",
            Self::Threads => "m.thread_root_id IS NOT NULL AND a.kind<>'reaction'",
            Self::Reactions => "a.kind='reaction'",
            Self::Invitations => {
                "a.kind IN ('space.invitation','channel.invitation','direct.request')"
            }
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListQuery {
    #[serde(default)]
    filter: Filter,
    #[serde(default)]
    unread: bool,
    cursor: Option<String>,
}

async fn list(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    let cursor: Option<(DateTime<Utc>, String)> = query
        .cursor
        .as_deref()
        .map(|cursor| {
            if cursor.len() > 512 {
                return Err(bad_request("invalid inbox cursor"));
            }
            serde_json::from_str(cursor).map_err(|_| bad_request("invalid inbox cursor"))
        })
        .transpose()?;
    let pool = pool(&state)?;
    // Count and page share one statement/snapshot, including concurrent reads.
    let result: Value = sqlx::query_scalar(&format!("{}
        SELECT jsonb_build_object('unreadCount',(SELECT count(*) FROM activity WHERE is_unread),
          'items',COALESCE((SELECT jsonb_agg(item ORDER BY created_at DESC,id DESC) FROM (
            SELECT a.created_at,a.id,jsonb_build_object(
              'id',a.id,'kind',a.kind,'createdAt',a.created_at,'unread',a.is_unread,
              'actorId',actor.external_id,'actorName',COALESCE(actor.display_name,actor.username,'Caper member'),'avatarId',actor.avatar_id,
              'body',left(COALESCE(m.payload->'content'->>'text',''),280),'emoji',a.emoji,
              'customEmoji',CASE WHEN e.id IS NOT NULL THEN jsonb_build_object('id',e.external_id,'name',e.name,'emojiAsset',e.asset_id) END,
              'spaceId',s.external_id,'spaceName',s.name,
              'channelId',CASE WHEN a.space_id IS NOT NULL THEN c.external_id END,'channelName',c.name,
              'conversationId',CASE WHEN a.space_id IS NULL THEN c.external_id END,
              'messageId',m.external_id,'threadRootId',root.external_id) AS item
            FROM activity a JOIN public.users actor ON actor.id=a.actor_id
            LEFT JOIN public.messages m ON m.id=a.message_id
            LEFT JOIN public.messages root ON root.id=m.thread_root_id
            LEFT JOIN public.channels c ON c.id=a.channel_id
            LEFT JOIN public.spaces s ON s.id=a.space_id
            LEFT JOIN public.space_emojis e ON a.emoji LIKE 'custom:%' AND e.external_id=substr(a.emoji,8)
            WHERE ({}) AND (NOT $2 OR a.is_unread)
              AND ($3::timestamptz IS NULL OR (a.created_at,a.id)<($3,$4::text))
            ORDER BY a.created_at DESC,a.id DESC LIMIT 41
          ) page),'[]'::jsonb))",sources(query.unread),query.filter.condition()))
        .bind(principal.user.id).bind(query.unread)
        .bind(cursor.as_ref().map(|c| c.0)).bind(cursor.as_ref().map(|c| &c.1))
        .fetch_one(pool).await.map_err(database_error)?;
    let mut result = result;
    let items = result["items"]
        .as_array_mut()
        .expect("SQL returns an array");
    let next = if items.len() > PAGE_SIZE {
        items.truncate(PAGE_SIZE);
        let last = &items[PAGE_SIZE - 1];
        Some(
            serde_json::to_string(&(last["createdAt"].as_str(), last["id"].as_str()))
                .expect("cursor serializes"),
        )
    } else {
        None
    };
    result["nextCursor"] = json!(next);
    Ok(Json(result))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadInput {
    ids: Vec<String>,
}

async fn read(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(input): Json<ReadInput>,
) -> Result<Json<Value>, ApiError> {
    if input.ids.is_empty() || input.ids.len() > 100 || input.ids.iter().any(|id| id.len() > 200) {
        return Err(bad_request("provide between 1 and 100 inbox IDs"));
    }
    let pool = pool(&state)?;
    let mut message_ids = Vec::new();
    let mut reaction_ids = Vec::new();
    for id in &input.ids {
        if let Some(raw) = id.strip_prefix("m:")
            && let Ok(parsed) = raw.parse::<i64>()
        {
            message_ids.push(parsed);
        } else if let Some(raw) = id.strip_prefix("r:")
            && let Ok(parsed) = raw.parse::<i64>()
        {
            reaction_ids.push(parsed);
        }
    }
    // Recheck visibility; opaque IDs from another account cannot acknowledge its
    // activity. Do not advance a channel past other messages the reader never saw.
    sqlx::query(&format!(
        "{}
        INSERT INTO public.notification_inbox_reads(user_id,item_id)
        SELECT $1,id FROM activity WHERE id=ANY($2)
        ON CONFLICT(user_id,item_id) DO UPDATE SET read_at=now(),revoked_at=NULL
        WHERE notification_inbox_reads.revoked_at IS NOT NULL",
        sources_for_ids()
    ))
    .bind(principal.user.id)
    .bind(input.ids)
    .bind(&message_ids)
    .bind(&reaction_ids)
    .execute(pool)
    .await
    .map_err(database_error)?;
    super::badge::request(pool, principal.user.id).await;
    Ok(Json(
        json!({"unreadCount":count(pool,principal.user.id).await.map_err(database_error)?}),
    ))
}

/// Mark unread moved a read position back to `seq`. Messages after it show
/// again in the inbox and unread counts, so revoke their acknowledgements;
/// reactions the old position (`previous`) had read stay read. `thread`
/// scopes it to one thread's replies, otherwise to the channel's own
/// messages and broadcast replies.
pub(crate) async fn marked_unread(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user: i64,
    channel: i64,
    thread: Option<i64>,
    seq: i64,
    previous: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE public.notification_inbox_reads SET revoked_at=now()
         WHERE user_id=$1 AND revoked_at IS NULL AND item_id IN(
           SELECT 'm:' || m.id FROM public.messages m WHERE m.channel_id=$2 AND m.channel_seq>$4
             AND CASE WHEN $3::bigint IS NULL THEN m.thread_root_id IS NULL OR m.broadcast
                      ELSE m.thread_root_id=$3 END)",
    )
    .bind(user)
    .bind(channel)
    .bind(thread)
    .bind(seq)
    .execute(&mut **tx)
    .await?;
    if thread.is_none() && previous > seq {
        sqlx::query(
            "INSERT INTO public.notification_inbox_reads(user_id,item_id)
             SELECT $1,'r:' || r.id FROM public.message_reactions r
             JOIN public.messages m ON m.id=r.message_id
             JOIN public.chat_sessions author ON author.id=m.session_id AND author.user_id=$1
             WHERE m.channel_id=$2 AND r.seq>$3 AND r.seq<=$4 AND r.user_id<>$1 AND r.deleted_at IS NULL
             ON CONFLICT DO NOTHING",
        )
        .bind(user)
        .bind(channel)
        .bind(seq)
        .bind(previous)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}
