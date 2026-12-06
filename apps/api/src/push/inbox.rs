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

use std::sync::LazyLock;

const SOURCES: &str = include_str!("inbox.sql");

enum Scope {
    All,
    Unread,
    ByIds,
}

/// Activity sources. `Unread` reads only messages that can be unread:
/// those after the conversation's read position (skipped when `last_seq <= read_seq`),
/// and replies in threads the account joined and participated in, as two index ranges
/// instead of the conversation's whole history. `ByIds` targets explicit `m:`/`r:` IDs
/// via primary-key lookups so marking items read never scans full history.
fn sources(scope: Scope) -> String {
    let (messages, reaction) = match scope {
        Scope::Unread => (
            "CROSS JOIN LATERAL (
        SELECT * FROM public.messages m
        WHERE v.last_seq>v.read_seq AND m.channel_id=v.id AND m.channel_seq>v.read_seq AND m.deleted_at IS NULL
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
        ),
        Scope::All => (
            "JOIN public.messages m ON m.channel_id=v.id AND m.deleted_at IS NULL",
            "true",
        ),
        Scope::ByIds => (
            "JOIN public.messages m ON m.id=ANY($3::bigint[]) AND m.channel_id=v.id AND m.deleted_at IS NULL",
            "r.id=ANY($4::bigint[])",
        ),
    };
    SOURCES
        .replace("{messages}", messages)
        .replace("{reaction_scope}", reaction)
}

static COUNT_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "{} SELECT count(*) FROM activity WHERE is_unread",
        sources(Scope::Unread)
    )
});

static READ_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "{}
        INSERT INTO public.notification_inbox_reads(user_id,item_id)
        SELECT $1,id FROM activity WHERE id=ANY($2)
        ON CONFLICT(user_id,item_id) DO UPDATE SET read_at=now(),revoked_at=NULL
        WHERE notification_inbox_reads.revoked_at IS NOT NULL",
        sources(Scope::ByIds)
    )
});

const FILTERS: [Filter; 6] = [
    Filter::All,
    Filter::Dms,
    Filter::Mentions,
    Filter::Threads,
    Filter::Reactions,
    Filter::Invitations,
];

static LIST_SQL: LazyLock<[[String; 6]; 2]> = LazyLock::new(|| {
    let build = |unread: bool| {
        let base = sources(if unread { Scope::Unread } else { Scope::All });
        FILTERS.map(|filter| {
            format!(
                "{base}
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
          ) page),'[]'::jsonb))",
                filter.condition()
            )
        })
    };
    [build(false), build(true)]
});

const PAGE_SIZE: usize = 40;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/notifications/inbox", get(list))
        .route("/api/notifications/inbox/read", post(read))
}

pub(crate) async fn count(pool: &PgPool, user: i64) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(&COUNT_SQL)
        .bind(user)
        .fetch_one(pool)
        .await
}

#[derive(Clone, Copy, Default, Deserialize)]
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
    fn index(self) -> usize {
        match self {
            Self::All => 0,
            Self::Dms => 1,
            Self::Mentions => 2,
            Self::Threads => 3,
            Self::Reactions => 4,
            Self::Invitations => 5,
        }
    }

    fn condition(self) -> &'static str {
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
    let sql = &LIST_SQL[usize::from(query.unread)][query.filter.index()];
    let result: Value = sqlx::query_scalar(sql)
        .bind(principal.user.id)
        .bind(query.unread)
        .bind(cursor.as_ref().map(|c| c.0))
        .bind(cursor.as_ref().map(|c| &c.1))
        .fetch_one(pool)
        .await
        .map_err(database_error)?;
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

fn extract_read_ids(ids: &[String]) -> (Vec<i64>, Vec<i64>) {
    let mut message_ids = Vec::new();
    let mut reaction_ids = Vec::new();
    for id in ids {
        if let Some(rest) = id.strip_prefix("m:")
            && let Ok(parsed) = rest.parse::<i64>()
            && parsed.to_string() == rest
        {
            message_ids.push(parsed);
        } else if let Some(rest) = id.strip_prefix("r:")
            && let Ok(parsed) = rest.parse::<i64>()
            && parsed.to_string() == rest
        {
            reaction_ids.push(parsed);
        }
    }
    (message_ids, reaction_ids)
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
    let (message_ids, reaction_ids) = extract_read_ids(&input.ids);
    // Recheck visibility; opaque IDs from another account cannot acknowledge its
    // activity. Do not advance a channel past other messages the reader never saw.
    sqlx::query(&READ_SQL)
        .bind(principal.user.id)
        .bind(&input.ids)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_read_ids_parses_only_numeric_message_and_reaction_ids() {
        let ids: Vec<String> = [
            "m:42",
            "m:01",
            "m:+5",
            "r:99",
            "d:7:1700000000",
            "s:5:1700000000",
            "c:9:1700000000",
            "m:notanumber",
            "r:",
            "m:100",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(extract_read_ids(&ids), (vec![42, 100], vec![99]));
        assert!(COUNT_SQL.contains("v.last_seq>v.read_seq"));
        assert!(READ_SQL.contains("m.id=ANY($3::bigint[])"));
        assert!(READ_SQL.contains("r.id=ANY($4::bigint[])"));
        assert_eq!(LIST_SQL[0].len(), 6);
        assert_eq!(LIST_SQL[1].len(), 6);
    }
}
