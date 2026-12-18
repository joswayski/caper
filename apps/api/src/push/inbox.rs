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

struct Sections {
    visible: &'static str,
    visible_dms: &'static str,
    my_threads: &'static str,
    me: &'static str,
    my_roles: &'static str,
    message_activity: &'static str,
    mine: &'static str,
    reaction_activity: &'static str,
    pending_direct: &'static str,
    pending_invitations: &'static str,
}

fn sections() -> Sections {
    let section = |name: &str| {
        let marker = format!("-- section: {name}\n");
        let start = SOURCES
            .find(&marker)
            .unwrap_or_else(|| panic!("missing inbox.sql section {name}"))
            + marker.len();
        let rest = &SOURCES[start..];
        let end = rest.find("\n-- section: ").unwrap_or(rest.len());
        rest[..end].trim()
    };
    Sections {
        visible: section("visible"),
        visible_dms: section("visible_dms"),
        my_threads: section("my_threads"),
        me: section("me"),
        my_roles: section("my_roles"),
        message_activity: section("message_activity"),
        mine: section("mine"),
        reaction_activity: section("reaction_activity"),
        pending_direct: section("pending_direct"),
        pending_invitations: section("pending_invitations"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Unread,
    ByIds,
}

const UNREAD_MESSAGES: &str = "CROSS JOIN LATERAL (
        SELECT * FROM public.messages m
        WHERE v.last_seq>v.read_seq AND m.channel_id=v.id AND m.channel_seq>v.read_seq AND m.deleted_at IS NULL
        UNION ALL
        SELECT m.* FROM my_threads mt
        JOIN public.messages m ON m.thread_root_id=mt.root_id AND m.thread_root_id IS NOT NULL
            AND m.channel_id=v.id AND m.channel_seq<=v.read_seq AND m.deleted_at IS NULL
        LEFT JOIN public.thread_reads tr ON tr.thread_root_id=mt.root_id AND tr.user_id=$1
        WHERE v.joined AND mt.channel_id=v.id AND m.channel_seq>COALESCE(tr.seq, 0)) m";

const THREAD_PARTICIPATION_UNREAD: &str =
    "EXISTS(SELECT 1 FROM my_threads mt WHERE mt.root_id=m.thread_root_id)";

const THREAD_PARTICIPATION_FULL: &str = "ts.state = 'following'
    OR EXISTS(SELECT 1 FROM public.messages p
              WHERE p.id=m.thread_root_id AND p.user_id=$1)
    OR EXISTS(SELECT 1 FROM public.messages p
              WHERE p.thread_root_id=m.thread_root_id AND p.thread_root_id IS NOT NULL AND p.user_id=$1)";

/// Unread reactions driven from unread channels (branch A) and the tiny partial
/// index on legacy `seq IS NULL` reactions (branch B), so 0 unread channels
/// performs 0 probes against the account's lifetime authored messages.
const UNREAD_REACTION_ACTIVITY: &str = "SELECT 'r:' || r.id AS id, 'reaction'::text AS kind, r.created_at, r.user_id AS actor_id,
    r.message_id, r.channel_id, r.space_id, r.emoji,
    true AS unread
FROM (
    SELECT r.id, r.created_at, r.user_id, r.emoji, m.id AS message_id, v.id AS channel_id, v.space_id
    FROM visible v
    JOIN public.messages m ON m.user_id=$1 AND m.channel_id=v.id AND m.deleted_at IS NULL
    JOIN public.message_reactions r ON r.message_id=m.id AND r.deleted_at IS NULL AND r.user_id<>$1 AND r.seq>v.read_seq
    WHERE NOT v.muted AND v.last_seq>v.read_seq
    UNION ALL
    SELECT r.id, r.created_at, r.user_id, r.emoji, m.id AS message_id, v.id AS channel_id, v.space_id
    FROM public.message_reactions r
    JOIN public.messages m ON m.id=r.message_id AND m.user_id=$1 AND m.deleted_at IS NULL
    JOIN visible v ON v.id=m.channel_id
    WHERE r.seq IS NULL AND r.deleted_at IS NULL AND r.user_id<>$1 AND NOT v.muted
) r
JOIN public.users actor ON actor.id=r.user_id AND actor.deleted_at IS NULL
WHERE NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.blocker_id=$1 AND b.blocked_id=r.user_id AND b.deleted_at IS NULL)
    {reaction_tail}";

/// Activity sources. `Unread` reads only messages that can be unread:
/// those after the conversation's read position (skipped when `last_seq <= read_seq`),
/// and replies in threads the account joined and participated in, as two index ranges
/// instead of the conversation's whole history. `ByIds` targets explicit `m:`/`r:` IDs
/// via primary-key lookups so marking items read never scans full history.
fn sources(scope: Scope) -> String {
    let s = sections();
    let (messages, thread_participation) = match scope {
        Scope::Unread => (UNREAD_MESSAGES, THREAD_PARTICIPATION_UNREAD),
        Scope::ByIds => (
            "JOIN public.messages m ON m.id=ANY($3::bigint[]) AND m.channel_id=v.id AND m.deleted_at IS NULL",
            THREAD_PARTICIPATION_FULL,
        ),
    };
    let mut ctes = vec![format!("visible AS (\n{}\n)", s.visible)];
    if scope == Scope::Unread {
        ctes.push(format!("my_threads AS (\n{}\n)", s.my_threads));
    }
    ctes.push(format!("me AS MATERIALIZED (\n{}\n)", s.me));
    ctes.push(format!("my_roles AS MATERIALIZED (\n{}\n)", s.my_roles));
    ctes.push(format!(
        "message_activity AS (\n{}\n)",
        s.message_activity
            .replace("{messages}", messages)
            .replace("{thread_participation}", thread_participation)
            .replace("{message_tail}", "")
    ));
    if scope == Scope::Unread {
        ctes.push(format!(
            "reaction_activity AS (\n{}\n)",
            UNREAD_REACTION_ACTIVITY.replace("{reaction_tail}", "")
        ));
    } else {
        ctes.push(format!("mine AS MATERIALIZED (\n{}\n)", s.mine));
        ctes.push(format!(
            "reaction_activity AS (\n{}\n)",
            s.reaction_activity
                .replace(
                    "{reaction_join}",
                    "JOIN public.message_reactions r ON r.id=ANY($4::bigint[]) AND r.message_id=m.id AND r.deleted_at IS NULL AND r.user_id<>$1"
                )
                .replace("{reaction_tail}", "")
        ));
    }
    ctes.push(format!(
        "pending AS (\n{}\nUNION ALL\n{}\n)",
        s.pending_direct, s.pending_invitations
    ));
    ctes.push(
        "sources AS (SELECT * FROM message_activity UNION ALL SELECT * FROM reaction_activity UNION ALL SELECT * FROM pending)".to_owned(),
    );
    ctes.push(
        "activity AS (SELECT sources.*, sources.unread AND reads.item_id IS NULL AS is_unread \
         FROM sources LEFT JOIN public.notification_inbox_reads reads \
         ON reads.user_id=$1 AND reads.item_id=sources.id AND reads.revoked_at IS NULL)"
            .to_owned(),
    );
    format!("WITH {}", ctes.join(", "))
}

/// Paginated inbox query pruned to only the source branches `filter` can match.
/// Each branch pushes the exact cursor predicate, unread filter (when `unread`),
/// and `LIMIT 41` before merging so `Scope::All` never materializes full history.
fn list_sql(unread: bool, filter: Filter) -> String {
    let s = sections();
    let needs_messages = matches!(
        filter,
        Filter::All | Filter::Dms | Filter::Mentions | Filter::Threads
    );
    let needs_reactions = matches!(filter, Filter::All | Filter::Dms | Filter::Reactions);
    let needs_pending_direct = matches!(filter, Filter::All | Filter::Dms | Filter::Invitations);
    let needs_pending_invitations = matches!(filter, Filter::All | Filter::Invitations);
    let needs_visible = needs_messages || needs_reactions;

    let mut ctes = Vec::new();
    let mut branches = Vec::new();

    if needs_visible {
        let visible_sql = if matches!(filter, Filter::Dms) {
            s.visible_dms
        } else {
            s.visible
        };
        ctes.push(format!("visible AS (\n{visible_sql}\n)"));
    }
    if unread && needs_messages {
        ctes.push(format!("my_threads AS (\n{}\n)", s.my_threads));
    }
    if needs_messages {
        ctes.push(format!("me AS MATERIALIZED (\n{}\n)", s.me));
        ctes.push(format!("my_roles AS MATERIALIZED (\n{}\n)", s.my_roles));
        let messages = if unread {
            UNREAD_MESSAGES
        } else {
            "JOIN public.messages m ON m.channel_id=v.id AND m.deleted_at IS NULL"
        };
        let mut tail = String::new();
        match filter {
            Filter::Mentions => {
                tail.push_str("\n    AND mention.mentioned");
            }
            Filter::Threads => {
                tail.push_str("\n    AND m.thread_root_id IS NOT NULL");
            }
            _ => {}
        }
        if unread {
            tail.push_str(
                "\n    AND (m.thread_root_id IS NULL OR m.channel_seq>COALESCE(tr.seq,0)) \
                 AND (m.channel_seq>v.read_seq OR (m.thread_root_id IS NOT NULL AND participation.mine)) \
                 AND NOT EXISTS(SELECT 1 FROM public.notification_inbox_reads reads \
                     WHERE reads.user_id=$1 AND reads.item_id='m:' || m.id AND reads.revoked_at IS NULL)",
            );
        }
        tail.push_str(
            "\n    AND ($2::timestamptz IS NULL OR (m.created_at<=$2 AND (m.created_at,'m:' || m.id)<($2,$3::text))) \
             ORDER BY m.created_at DESC,('m:' || m.id) DESC LIMIT 41",
        );
        let thread_participation = if unread {
            THREAD_PARTICIPATION_UNREAD
        } else {
            THREAD_PARTICIPATION_FULL
        };
        ctes.push(format!(
            "message_activity AS (\n{}\n)",
            s.message_activity
                .replace("{messages}", messages)
                .replace("{thread_participation}", thread_participation)
                .replace("{message_tail}", &tail)
        ));
        branches.push("SELECT * FROM message_activity");
    }
    if needs_reactions {
        let mut tail = String::new();
        if unread {
            tail.push_str(
                "\n    AND NOT EXISTS(SELECT 1 FROM public.notification_inbox_reads reads \
                     WHERE reads.user_id=$1 AND reads.item_id='r:' || r.id AND reads.revoked_at IS NULL)",
            );
        }
        tail.push_str(
            "\n    AND ($2::timestamptz IS NULL OR (r.created_at<=$2 AND (r.created_at,'r:' || r.id)<($2,$3::text))) \
             ORDER BY r.created_at DESC,('r:' || r.id) DESC LIMIT 41",
        );
        if unread {
            ctes.push(format!(
                "reaction_activity AS (\n{}\n)",
                UNREAD_REACTION_ACTIVITY.replace("{reaction_tail}", &tail)
            ));
        } else {
            ctes.push(format!("mine AS MATERIALIZED (\n{}\n)", s.mine));
            ctes.push(format!(
                "reaction_activity AS (\n{}\n)",
                s.reaction_activity
                    .replace(
                        "{reaction_join}",
                        "JOIN public.message_reactions r ON r.message_id=m.id AND r.deleted_at IS NULL AND r.user_id<>$1"
                    )
                    .replace("{reaction_tail}", &tail)
            ));
        }
        branches.push("SELECT * FROM reaction_activity");
    }
    if needs_pending_direct || needs_pending_invitations {
        let raw = match (needs_pending_direct, needs_pending_invitations) {
            (true, true) => format!("{}\nUNION ALL\n{}", s.pending_direct, s.pending_invitations),
            (true, false) => s.pending_direct.to_owned(),
            (false, true) => s.pending_invitations.to_owned(),
            (false, false) => unreachable!(),
        };
        let unread_guard = if unread {
            " AND NOT EXISTS(SELECT 1 FROM public.notification_inbox_reads reads \
              WHERE reads.user_id=$1 AND reads.item_id=p.id AND reads.revoked_at IS NULL)"
        } else {
            ""
        };
        ctes.push(format!(
            "pending AS (SELECT * FROM (\n{raw}\n) p \
             WHERE ($2::timestamptz IS NULL OR (p.created_at<=$2 AND (p.created_at,p.id)<($2,$3::text))){unread_guard} \
             ORDER BY p.created_at DESC,p.id DESC LIMIT 41)"
        ));
        branches.push("SELECT * FROM pending");
    }
    ctes.push(format!("sources AS ({})", branches.join(" UNION ALL ")));
    if unread {
        ctes.push("activity AS (SELECT sources.*, true AS is_unread FROM sources)".to_owned());
    } else {
        ctes.push(
            "activity AS (SELECT sources.*, sources.unread AND reads.item_id IS NULL AS is_unread \
             FROM sources LEFT JOIN public.notification_inbox_reads reads \
             ON reads.user_id=$1 AND reads.item_id=sources.id AND reads.revoked_at IS NULL)"
                .to_owned(),
        );
    }
    format!(
        "WITH {}
        SELECT COALESCE((SELECT jsonb_agg(item ORDER BY created_at DESC,id DESC) FROM (
          SELECT a.created_at,a.id,jsonb_build_object(
            'id',a.id,'kind',a.kind,'createdAt',a.created_at,'unread',a.is_unread,
            'actorId',actor.external_id,'actorName',COALESCE(actor.display_name,actor.username,'Caper member'),'avatarId',actor.avatar_id,'avatarAsset',actor.avatar_asset,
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
          WHERE ({})
            AND ($2::timestamptz IS NULL OR (a.created_at,a.id)<($2,$3::text))
          ORDER BY a.created_at DESC,a.id DESC LIMIT 41
        ) page),'[]'::jsonb)",
        ctes.join(", "),
        filter.condition()
    )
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
    [
        FILTERS.map(|filter| list_sql(false, filter)),
        FILTERS.map(|filter| list_sql(true, filter)),
    ]
});

const PAGE_SIZE: usize = 40;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/notifications/inbox", get(list))
        .route("/api/notifications/inbox/read", post(read))
}

pub(crate) async fn count(pool: &PgPool, user: i64) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(COUNT_SQL.as_str())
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
) -> Result<axum::response::Response, ApiError> {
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
    // Run the unread badge total (always Scope::Unread) concurrently with the
    // pruned, branch-limited page query so Scope::All never scans history twice.
    let sql = LIST_SQL[usize::from(query.unread)][query.filter.index()].as_str();
    let (unread_count, mut items_value) = tokio::try_join!(
        count(pool, principal.user.id),
        sqlx::query_scalar::<_, Value>(sql)
            .bind(principal.user.id)
            .bind(cursor.as_ref().map(|c| c.0))
            .bind(cursor.as_ref().map(|c| &c.1))
            .fetch_one(pool),
    )
    .map_err(database_error)?;
    let items = items_value.as_array_mut().expect("SQL returns an array");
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
    Ok(crate::pictures::signed_json(
        json!({
            "unreadCount": unread_count,
            "items": items_value,
            "nextCursor": next,
        }),
        state.chat.as_ref().and_then(|chat| chat.cdn.as_deref()),
    ))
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
    sqlx::query(READ_SQL.as_str())
        .bind(principal.user.id)
        .bind(&input.ids)
        .bind(&message_ids)
        .bind(&reaction_ids)
        .execute(pool)
        .await
        .map_err(database_error)?;
    let (_, unread_count) = tokio::join!(
        super::badge::request(pool, state.chat.as_ref(), principal.user.id),
        count(pool, principal.user.id),
    );
    Ok(Json(
        json!({"unreadCount":unread_count.map_err(database_error)?}),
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
             WHERE m.channel_id=$2 AND m.user_id=$1 AND r.seq>$3 AND r.seq<=$4 AND r.user_id<>$1 AND r.deleted_at IS NULL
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
        assert!(COUNT_SQL.contains("r.seq IS NULL"));
        assert!(!COUNT_SQL.contains("mine AS MATERIALIZED"));
        assert!(COUNT_SQL.contains("m.thread_root_id IS NOT NULL AND v.joined"));
        assert!(READ_SQL.contains("mine AS MATERIALIZED"));
        assert!(READ_SQL.contains("m.id=ANY($3::bigint[])"));
        assert!(READ_SQL.contains("r.id=ANY($4::bigint[])"));
        assert_eq!(LIST_SQL[0].len(), 6);
        assert_eq!(LIST_SQL[1].len(), 6);
        for scope in 0..2 {
            // Invitations skips messages, reactions, and visible channels.
            let inv = &LIST_SQL[scope][Filter::Invitations.index()];
            assert!(!inv.contains("message_activity"));
            assert!(!inv.contains("reaction_activity"));
            assert!(!inv.contains("mine AS MATERIALIZED"));
            assert!(!inv.contains("visible AS"));
            // Reactions skips messages and pending invitations; unread scope
            // avoids materializing all lifetime authored messages.
            let react = &LIST_SQL[scope][Filter::Reactions.index()];
            assert!(!react.contains("message_activity"));
            assert_eq!(react.contains("mine AS MATERIALIZED"), scope == 0);
            assert!(!react.contains("pending AS"));
            // Mentions and Threads skip reactions and pending invitations.
            for filter in [Filter::Mentions, Filter::Threads] {
                let sql = &LIST_SQL[scope][filter.index()];
                assert!(!sql.contains("reaction_activity"));
                assert!(!sql.contains("mine AS MATERIALIZED"));
                assert!(!sql.contains("pending AS"));
            }
            // DMs restricts visible to space_id IS NULL and skips space/channel invitations.
            let dms = &LIST_SQL[scope][Filter::Dms.index()];
            assert!(dms.contains("c.space_id IS NULL"));
            assert!(!dms.contains("space_invitations"));
            assert!(!dms.contains("channel_invitations"));
            // All filters push cursor pre-filter and LIMIT 41 into active branches.
            for filter in FILTERS {
                let sql = &LIST_SQL[scope][filter.index()];
                assert!(sql.contains("LIMIT 41"));
                assert!(sql.contains("<=$2"));
                assert!(!sql.contains("unreadCount"));
            }
        }
    }
}
