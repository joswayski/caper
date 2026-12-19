//! Account-wide conversations and personal notes. Space owners never acquire DM access.
//!
//! People who share a space can always start a DM. Anyone else's first DM is a
//! message request: the recipient sees it under "Message requests" until they
//! accept, decline or block, and their DM privacy setting can refuse it outright.
use crate::{
    ApiError, AppState,
    auth::{Principal, random_id},
    chat,
};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .merge(groups::routes())
        .route("/api/dms", get(list).post(create))
        .route("/api/dms/lookup", post(lookup))
        .route("/api/dms/{conversation}/read", post(read))
        .route("/api/people", get(list_people))
        .route("/api/dms/{conversation}/accept", post(accept))
        .route("/api/dms/{conversation}/decline", post(decline))
        .route("/api/blocks", get(list_blocks))
        .route("/api/blocks/{user}", put(block).delete(unblock))
        .route("/api/account/privacy", get(privacy).put(set_privacy))
}

/// Shown for both a block and a privacy setting, so neither is revealed.
fn not_accepting() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "this person isn't accepting direct messages",
    )
    .with_code("dm_not_accepted")
}

/// Shown only to the app-review account, which may reach only the Caper team.
fn review_account_limited() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "We got complaints from a few people, so this review account can only message the Caper team. Please message @grok.",
    )
    .with_code("dm_review_account")
}

fn blocked_by_you() -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "unblock this person to message them")
        .with_code("dm_blocked")
}

fn pool(state: &AppState) -> Result<&PgPool, ApiError> {
    state.database.as_ref().ok_or_else(chat::unavailable)
}

/// `status` is `accepted`, `outgoing` (you asked, they haven't accepted) or
/// `incoming` (a request for you). Declined requests are hidden from the
/// recipient only; the sender keeps seeing theirs as waiting.
///
/// Group DMs carry `group` instead of `peer`, so they are listed only for
/// clients that ask (`groups`): earlier app builds require `peer` on every row.
pub(crate) async fn conversations(
    pool: &PgPool,
    user: i64,
    groups: bool,
) -> Result<Vec<Value>, ApiError> {
    listed(pool, user, None, groups).await
}

/// The account's DM list, or just the conversation `only` names.
pub(super) async fn listed(
    pool: &PgPool,
    user: i64,
    only: Option<&str>,
    groups: bool,
) -> Result<Vec<Value>, ApiError> {
    sqlx::query_scalar(
        "SELECT conversation FROM (
         SELECT jsonb_build_object('id',c.external_id,'peer',jsonb_build_object('id',u.external_id,'username',u.username,'displayName',u.display_name,'avatarId',u.avatar_id,'avatarAsset',u.avatar_asset,'team',u.team_account,'admin',EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=u.id AND f.deleted_at IS NULL)),'lastSeq',c.last_seq::text,'readSeq',COALESCE(r.seq,0)::text,
                'unreadCount',CASE WHEN d.accepted_at IS NOT NULL AND NOT blk.blocked AND c.last_seq>COALESCE(r.seq,0) THEN (SELECT count(*) FROM public.messages m
                  WHERE m.channel_id=c.id AND m.channel_seq>COALESCE(r.seq,0)
                    AND m.deleted_at IS NULL AND m.user_id<>$1
                    AND (m.thread_root_id IS NULL OR m.broadcast)
                    AND NOT EXISTS(SELECT 1 FROM public.notification_inbox_reads ir WHERE ir.user_id=$1 AND ir.item_id='m:' || m.id AND ir.revoked_at IS NULL)) ELSE 0 END,
                'status',CASE WHEN d.accepted_at IS NOT NULL THEN 'accepted' WHEN d.requested_by=$1 THEN 'outgoing' ELSE 'incoming' END,
                'blocked',blk.blocked) AS conversation,
           COALESCE((SELECT max(m.created_at) FROM public.messages m WHERE m.channel_id=c.id),d.created_at) AS active, c.id
         FROM public.direct_conversations d JOIN public.channels c ON c.id=d.channel_id
         JOIN public.users u ON u.id=CASE WHEN d.low_user_id=$1 THEN d.high_user_id ELSE d.low_user_id END
         LEFT JOIN public.direct_reads r ON r.channel_id=c.id AND r.user_id=$1
         CROSS JOIN LATERAL (SELECT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.blocker_id=$1 AND b.blocked_id=u.id AND b.deleted_at IS NULL) AS blocked) blk
         WHERE $1 IN (d.low_user_id,d.high_user_id) AND c.deleted_at IS NULL AND u.deleted_at IS NULL
           AND (d.accepted_at IS NOT NULL OR d.requested_by=$1 OR d.declined_at IS NULL)
           AND ($2::text IS NULL OR c.external_id=$2)
         UNION ALL
         -- Members in the order they joined, the caller included.
         SELECT jsonb_build_object('id',c.external_id,
                'group',jsonb_build_object('name',g.name,'title',grp.title,'ownerId',owner.external_id,'members',grp.members),
                'lastSeq',c.last_seq::text,'readSeq',COALESCE(r.seq,0)::text,
                'unreadCount',CASE WHEN c.last_seq>COALESCE(r.seq,0) THEN (SELECT count(*) FROM public.messages m
                  WHERE m.channel_id=c.id AND m.channel_seq>COALESCE(r.seq,0)
                    AND m.deleted_at IS NULL AND m.user_id<>$1
                    AND (m.thread_root_id IS NULL OR m.broadcast)
                    AND NOT EXISTS(SELECT 1 FROM public.notification_inbox_reads ir WHERE ir.user_id=$1 AND ir.item_id='m:' || m.id AND ir.revoked_at IS NULL)
                    AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.blocker_id=$1 AND b.blocked_id=m.user_id AND b.deleted_at IS NULL)) ELSE 0 END,
                'status','accepted','blocked',false),
           COALESCE((SELECT max(m.created_at) FROM public.messages m WHERE m.channel_id=c.id),g.created_at), c.id
         FROM public.direct_group_members mine
         JOIN public.direct_groups g ON g.channel_id=mine.channel_id
         JOIN public.channels c ON c.id=g.channel_id
         JOIN public.users owner ON owner.id=g.owner_id
         LEFT JOIN public.direct_reads r ON r.channel_id=c.id AND r.user_id=$1
         CROSS JOIN LATERAL (
           SELECT jsonb_agg(jsonb_build_object('id',u.external_id,'username',u.username,'displayName',u.display_name,'avatarId',u.avatar_id,'avatarAsset',u.avatar_asset,'admin',EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=u.id AND f.deleted_at IS NULL)) ORDER BY gm.id) AS members,
                  COALESCE(g.name, string_agg(u.display_name, ', ' ORDER BY gm.id) FILTER (WHERE gm.user_id IS DISTINCT FROM $1), 'Empty group') AS title
           FROM public.direct_group_members gm JOIN public.users u ON u.id=gm.user_id AND u.deleted_at IS NULL
           WHERE gm.channel_id=c.id AND gm.deleted_at IS NULL
         ) grp
         WHERE $3 AND mine.user_id=$1 AND mine.deleted_at IS NULL AND c.deleted_at IS NULL AND ($2::text IS NULL OR c.external_id=$2)
         ) listed ORDER BY active DESC, id DESC",
    ).bind(user).bind(only).bind(groups).fetch_all(pool).await.map_err(|_| chat::unavailable())
}

/// People the account already knows: anyone sharing an active space, a DM
/// they can see (declined requests stay hidden, as in the DM list) or a group.
/// Composers suggest them after `@` in DMs; it is not a directory search.
pub(crate) async fn people(pool: &PgPool, user: i64) -> Result<Vec<Value>, ApiError> {
    // Gather the account's contacts first, then look each up by id: testing
    // every account against the three conditions would read all of users.
    sqlx::query_scalar(
        "SELECT jsonb_build_object('id',u.external_id,'username',u.username,'displayName',u.display_name,'avatarId',u.avatar_id,'avatarAsset',u.avatar_asset,'admin',EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=u.id AND f.deleted_at IS NULL))
         FROM public.users u
         WHERE u.id<>$1 AND u.deleted_at IS NULL AND u.username IS NOT NULL AND u.display_name IS NOT NULL
           AND u.id IN (
             SELECT theirs.user_id FROM public.space_members mine
             JOIN public.space_members theirs ON theirs.space_id=mine.space_id AND theirs.deleted_at IS NULL
             JOIN public.spaces s ON s.id=mine.space_id AND s.deleted_at IS NULL AND NOT s.demo
             WHERE mine.user_id=$1 AND mine.deleted_at IS NULL
             UNION
             SELECT CASE WHEN d.low_user_id=$1 THEN d.high_user_id ELSE d.low_user_id END
             FROM public.direct_conversations d JOIN public.channels c ON c.id=d.channel_id AND c.deleted_at IS NULL
             WHERE $1 IN (d.low_user_id,d.high_user_id)
               AND (d.accepted_at IS NOT NULL OR d.requested_by=$1 OR d.declined_at IS NULL)
             UNION
             SELECT theirs.user_id FROM public.direct_group_members mine
             JOIN public.direct_group_members theirs ON theirs.channel_id=mine.channel_id AND theirs.deleted_at IS NULL
             WHERE mine.user_id=$1 AND mine.deleted_at IS NULL)
         ORDER BY lower(u.username),u.id LIMIT 500",
    ).bind(user).fetch_all(pool).await.map_err(|_| chat::unavailable())
}

async fn list_people(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<axum::response::Response, ApiError> {
    Ok(crate::pictures::signed_json(
        json!({"people":people(pool(&state)?,principal.user.id).await?}),
        state.chat.as_ref().and_then(|chat| chat.cdn.as_deref()),
    ))
}

pub(super) async fn conversation(
    pool: &PgPool,
    user: i64,
    id: &str,
) -> Result<Json<Value>, ApiError> {
    listed(pool, user, Some(id), true)
        .await?
        .pop()
        .map(Json)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "conversation not found"))
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    groups: Option<String>,
}

async fn list(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<ListQuery>,
) -> Result<axum::response::Response, ApiError> {
    let groups = matches!(query.groups.as_deref(), Some("1" | "true"));
    Ok(crate::pictures::signed_json(
        json!({"conversations":conversations(pool(&state)?,principal.user.id,groups).await?}),
        state.chat.as_ref().and_then(|chat| chat.cdn.as_deref()),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateInput {
    username: String,
}

/// Confirm an exact recipient without creating a conversation or message request.
async fn lookup(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(input): Json<CreateInput>,
) -> Result<Json<Value>, ApiError> {
    if !principal.user.onboarded() {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "complete profile required",
        ));
    }
    let pool = pool(&state)?;
    let (username, team) =
        normalize_and_limit_recipient(pool, principal.user.id, &input.username).await?;
    let person = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',u.external_id,'username',u.username,'displayName',u.display_name,'avatarId',u.avatar_id,'avatarAsset',u.avatar_asset,'admin',EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=u.id AND f.deleted_at IS NULL))
         FROM public.users u
         WHERE (CASE WHEN $2 THEN u.team_account ELSE u.username=$1 END)
           AND u.display_name IS NOT NULL AND u.deleted_at IS NULL",
    )
    .bind(&username)
    .bind(team)
    .fetch_optional(pool)
    .await
    .map_err(|_| chat::unavailable())?
    .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "account not found"))?;
    Ok(Json(person))
}

async fn create(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(input): Json<CreateInput>,
) -> Result<Json<Value>, ApiError> {
    // Recipients identify a sender by @username; nobody may write anonymously.
    if !principal.user.onboarded() {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "complete profile required",
        ));
    }
    let (id, changed_audience, update_badge) = create_conversation_with_events(
        pool(&state)?,
        state.chat.as_ref(),
        principal.user.id,
        &input.username,
    )
    .await?;
    if update_badge {
        crate::push::badge::request(pool(&state)?, state.chat.as_ref(), principal.user.id).await;
    }
    if !changed_audience.is_empty() {
        crate::profiles::direct_changed(&state, changed_audience, id.clone());
    }
    conversation(pool(&state)?, principal.user.id, &id).await
}

async fn normalize_and_limit_recipient(
    pool: &PgPool,
    user: i64,
    username: &str,
) -> Result<(String, bool), ApiError> {
    let username = username.trim().trim_start_matches('@').to_ascii_lowercase();
    if username.is_empty()
        || username.len() > 32
        || !username
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
    {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "enter an exact username",
        ));
    }
    // Charge the attempt before the lookup, and outside the transaction, so
    // "not found" and "not accepting" answers can't be probed without limit.
    lookup_rate_limit(pool, user).await?;
    // Every team name (@feedback, @caper, @admin, ...) opens the Caper DM.
    let team = crate::mentions::FEEDBACK_ALIASES.contains(&username.as_str());
    Ok((username, team))
}

async fn resolve_recipient(
    pool: &PgPool,
    user: i64,
    username: &str,
) -> Result<(i64, bool), ApiError> {
    let (username, team) = normalize_and_limit_recipient(pool, user, username).await?;
    let peer: i64 = sqlx::query_scalar("SELECT id FROM public.users WHERE (CASE WHEN $2 THEN team_account ELSE username=$1 END) AND display_name IS NOT NULL AND deleted_at IS NULL")
        .bind(&username).bind(team).fetch_optional(pool).await.map_err(|_|chat::unavailable())?
        .ok_or_else(||ApiError::new(StatusCode::NOT_FOUND,"account not found"))?;
    Ok((peer, team))
}

#[cfg(test)]
async fn create_conversation(
    pool: &PgPool,
    broker: Option<&chat::Chat>,
    user: i64,
    username: &str,
) -> Result<String, ApiError> {
    Ok(
        create_conversation_with_events(pool, broker, user, username)
            .await?
            .0,
    )
}

async fn create_conversation_with_events(
    pool: &PgPool,
    broker: Option<&chat::Chat>,
    user: i64,
    username: &str,
) -> Result<(String, Vec<i64>, bool), ApiError> {
    let (peer, team) = resolve_recipient(pool, user, username).await?;
    let low = user.min(peer);
    let high = user.max(peer);
    let mut tx = pool.begin().await.map_err(|_| chat::unavailable())?;
    // A canonical lock order serializes both directions and per-account limits.
    let users: Vec<i64> = sqlx::query_scalar("SELECT id FROM public.users WHERE id IN ($1,$2) AND deleted_at IS NULL ORDER BY id FOR UPDATE")
        .bind(low).bind(high).fetch_all(&mut *tx).await.map_err(|_|chat::unavailable())?;
    if users.len() != if low == high { 1 } else { 2 } {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "account not found"));
    }
    if let Some((id, pending_for_you)) = sqlx::query_as::<_, (String, bool)>("SELECT c.external_id,d.accepted_at IS NULL AND d.requested_by<>$3 FROM public.direct_conversations d JOIN public.channels c ON c.id=d.channel_id WHERE d.low_user_id=$1 AND d.high_user_id=$2")
        .bind(low).bind(high).bind(user).fetch_optional(&mut *tx).await.map_err(|_|chat::unavailable())? {
        // Choosing to message someone who sent you a request accepts it,
        // unless you blocked them: that answers as starting a new one does.
        let mut accepted_peer = None;
        if pending_for_you {
            let you_blocked: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM public.user_blocks WHERE blocker_id=$1 AND blocked_id=$2 AND deleted_at IS NULL)")
                .bind(user).bind(peer).fetch_one(&mut *tx).await.map_err(|_| chat::unavailable())?;
            if you_blocked {
                return Err(blocked_by_you());
            }
            accepted_peer = accept_request_peer(&mut tx, &id, user).await?;
        }
        tx.commit().await.map_err(|_| chat::unavailable())?;
        let audience = match accepted_peer {
            Some(other) if other != user => vec![user, other],
            Some(_) => vec![user],
            None => Vec::new(),
        };
        return Ok((id, audience, accepted_peer.is_some()));
    }
    let accepted = if low == high {
        true
    } else {
        let (you_blocked, they_blocked, limited, reviewer, shared, policy): (bool, bool, bool, bool, bool, String) = sqlx::query_as(
            "SELECT EXISTS(SELECT 1 FROM public.user_blocks WHERE blocker_id=$1 AND blocked_id=$2 AND deleted_at IS NULL),
                    EXISTS(SELECT 1 FROM public.user_blocks WHERE blocker_id=$2 AND blocked_id=$1 AND deleted_at IS NULL),
                    NOT public.direct_contact_allowed($1,$2),
                    (SELECT review_account FROM public.users WHERE id=$1),
                    EXISTS(SELECT 1 FROM public.space_members a JOIN public.space_members b ON b.space_id=a.space_id JOIN public.spaces s ON s.id=a.space_id
                           WHERE a.user_id=$1 AND b.user_id=$2 AND a.deleted_at IS NULL AND b.deleted_at IS NULL AND s.deleted_at IS NULL AND NOT s.demo),
                    (SELECT dm_policy FROM public.users WHERE id=$2)",
        ).bind(user).bind(peer).fetch_one(&mut *tx).await.map_err(|_|chat::unavailable())?;
        if you_blocked {
            return Err(blocked_by_you());
        }
        // The app-review account may reach only the Caper team; everyone
        // else trying to reach it gets the ordinary refusal.
        if limited {
            return Err(if reviewer {
                review_account_limited()
            } else {
                not_accepting()
            });
        }
        // The Caper account takes every conversation; the team answers.
        // Anyone else gets a request, even from someone in their spaces.
        if team {
            true
        } else {
            if they_blocked || policy == "nobody" || (policy == "spaces" && !shared) {
                return Err(not_accepting());
            }
            false
        }
    };
    // Only conversations this account started count, so strangers' requests
    // can't use up someone else's quota.
    let (total,recent,requests): (i64,i64,i64)=sqlx::query_as("SELECT count(*),count(*) FILTER (WHERE created_at>now()-interval '1 minute'),count(*) FILTER (WHERE accepted_at IS NULL AND created_at>now()-interval '1 hour') FROM public.direct_conversations WHERE $1 IN (low_user_id,high_user_id) AND requested_by=$1")
        .bind(user).fetch_one(&mut *tx).await.map_err(|_|chat::unavailable())?;
    if total >= 1000 || recent >= 20 {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many conversations; try again later",
        ));
    }
    if !accepted && requests >= 10 {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many message requests; try again later",
        ));
    }
    let id = random_id(12);
    let channel: i64=sqlx::query_scalar("INSERT INTO public.channels (external_id,name,private) VALUES ($1,'direct',true) RETURNING id")
        .bind(&id).fetch_one(&mut *tx).await.map_err(|_|chat::unavailable())?;
    sqlx::query("INSERT INTO public.direct_conversations (channel_id,low_user_id,high_user_id,requested_by,accepted_at) VALUES ($1,$2,$3,$4,CASE WHEN $5 THEN now() END)")
        .bind(channel).bind(low).bind(high).bind(user).bind(accepted).execute(&mut *tx).await.map_err(|_|chat::unavailable())?;
    let notified = if accepted {
        Vec::new()
    } else {
        crate::push::consent(&mut tx, peer, user, "direct.request", None, Some(channel))
            .await
            .map_err(|_| chat::unavailable())?
    };
    tx.commit().await.map_err(|_| chat::unavailable())?;
    crate::push::announce(broker, notified);
    let audience = if low == high {
        vec![user]
    } else {
        vec![user, peer]
    };
    Ok((id, audience, false))
}

/// Username lookups an account may make starting DMs in an hour, shared across
/// API replicas and counting failed lookups. Opening an existing conversation
/// from the list doesn't come through here.
const LOOKUPS_PER_HOUR: i32 = 300;

async fn lookup_rate_limit(pool: &PgPool, user: i64) -> Result<(), ApiError> {
    lookup_rate_limit_n(pool, user, 1).await
}

async fn lookup_rate_limit_n(pool: &PgPool, user: i64, count: i32) -> Result<(), ApiError> {
    if count <= 0 {
        return Ok(());
    }
    // `attempts=0` leaves the invitation window untouched for a new row.
    let attempts: i32 = sqlx::query_scalar(
        "INSERT INTO public.space_invite_limits(user_id,attempts,direct_attempts) VALUES($1,0,$3)
         ON CONFLICT(user_id) DO UPDATE SET
           direct_attempts=CASE WHEN space_invite_limits.direct_window_start <= now()-interval '1 hour' THEN $3
                                ELSE LEAST(space_invite_limits.direct_attempts+$3,$2+1) END,
           direct_window_start=CASE WHEN space_invite_limits.direct_window_start <= now()-interval '1 hour' THEN now()
                                    ELSE space_invite_limits.direct_window_start END
         RETURNING direct_attempts",
    )
    .bind(user)
    .bind(LOOKUPS_PER_HOUR)
    .bind(count)
    .fetch_one(pool)
    .await
    .map_err(|_| chat::unavailable())?;
    if attempts > LOOKUPS_PER_HOUR {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many conversations; try again later",
        ));
    }
    Ok(())
}

#[cfg(test)]
async fn accept_request(
    connection: &mut sqlx::PgConnection,
    conversation: &str,
    user: i64,
) -> Result<bool, ApiError> {
    Ok(accept_request_peer(connection, conversation, user)
        .await?
        .is_some())
}

/// Accepts a request addressed to `user`. Returns the peer's user id when a
/// pending request was accepted, or `None` when there is none. Refuses when
/// either party has blocked the other.
async fn accept_request_peer(
    connection: &mut sqlx::PgConnection,
    conversation: &str,
    user: i64,
) -> Result<Option<i64>, ApiError> {
    let channel: Option<i64> = sqlx::query_scalar(
        "SELECT c.id FROM public.channels c JOIN public.direct_conversations d ON d.channel_id=c.id
         WHERE c.external_id=$1 AND c.deleted_at IS NULL AND $2 IN (d.low_user_id,d.high_user_id)",
    )
    .bind(conversation)
    .bind(user)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| chat::unavailable())?;
    if let Some(channel_id) = channel {
        authorize_interaction(&mut *connection, channel_id, user).await?;
    }
    let peer: Option<i64> = sqlx::query_scalar(
        "UPDATE public.direct_conversations d SET accepted_at=now(),declined_at=NULL
         FROM public.channels c
         WHERE c.id=d.channel_id AND c.external_id=$1 AND $2 IN (d.low_user_id,d.high_user_id)
           AND d.requested_by<>$2 AND d.accepted_at IS NULL
         RETURNING CASE WHEN d.low_user_id=$2 THEN d.high_user_id ELSE d.low_user_id END",
    )
    .bind(conversation)
    .bind(user)
    .fetch_optional(connection)
    .await
    .map_err(|_| chat::unavailable())?;
    Ok(peer)
}

/// Called with the channel row locked before a message is stored in a DM.
/// Either side's block stops sending; the recipient replying accepts a request.
/// Whether `user` blocked the other person, whether they blocked `user`, and
/// whether the conversation is a request still waiting on `user`.
async fn block_state(
    connection: &mut sqlx::PgConnection,
    channel: i64,
    user: i64,
) -> Result<(bool, bool, bool), ApiError> {
    // Someone outside the conversation got here through feedback access: no
    // blocks apply to them, and their reply never accepts a request. The
    // app-review account can't reach anyone outside the Caper team, in
    // one-to-one and group DMs alike; to everyone else it looks blocked.
    let (you_blocked, they_blocked, pending_for_you, limited, reviewer): (bool, bool, bool, bool, bool) = sqlx::query_as(
        "SELECT COALESCE(d.you_blocked,false),
                COALESCE(d.they_blocked,false),
                COALESCE(d.pending_for_you,false),
                NOT public.direct_channel_contact_allowed($1,$2),
                COALESCE((SELECT review_account FROM public.users WHERE id=$2),false)
         FROM (SELECT 1) AS _ LEFT JOIN (
             SELECT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.blocker_id=$2 AND b.blocked_id=peer AND b.deleted_at IS NULL) AS you_blocked,
                    EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.blocker_id=peer AND b.blocked_id=$2 AND b.deleted_at IS NULL) AS they_blocked,
                    pending_for_you
             FROM (SELECT CASE WHEN low_user_id=$2 THEN high_user_id ELSE low_user_id END AS peer,
                          accepted_at IS NULL AND requested_by<>$2 AS pending_for_you
                   FROM public.direct_conversations WHERE channel_id=$1 AND $2 IN (low_user_id,high_user_id)) p
         ) d ON true",
    )
    .bind(channel)
    .bind(user)
    .fetch_one(connection)
    .await
    .map_err(|_| chat::unavailable())?;
    if limited && reviewer {
        return Err(review_account_limited());
    }
    Ok((you_blocked, they_blocked || limited, pending_for_you))
}

pub(crate) fn check_interaction(
    you_blocked: bool,
    they_blocked: bool,
    limited: bool,
    reviewer: bool,
) -> Result<(), ApiError> {
    if limited && reviewer {
        return Err(review_account_limited());
    }
    refuse_blocked(you_blocked, they_blocked || limited)
}

fn refuse_blocked(you_blocked: bool, they_blocked: bool) -> Result<(), ApiError> {
    if you_blocked {
        return Err(blocked_by_you());
    }
    if they_blocked {
        return Err(not_accepting());
    }
    Ok(())
}

pub(crate) async fn authorize_send(
    connection: &mut sqlx::PgConnection,
    channel: i64,
    user: i64,
) -> Result<(), ApiError> {
    let (you_blocked, they_blocked, pending_for_you) =
        block_state(&mut *connection, channel, user).await?;
    refuse_blocked(you_blocked, they_blocked)?;
    if pending_for_you {
        sqlx::query("UPDATE public.direct_conversations SET accepted_at=now(),declined_at=NULL WHERE channel_id=$1 AND accepted_at IS NULL")
            .bind(channel)
            .execute(connection)
            .await
            .map_err(|_| chat::unavailable())?;
    }
    Ok(())
}

/// Reactions, pins, edits and typing in a DM. A block in either direction
/// stops every interaction, like sending; unlike a reply, none of these
/// accepts a pending request.
pub(crate) async fn authorize_interaction(
    connection: &mut sqlx::PgConnection,
    channel: i64,
    user: i64,
) -> Result<(), ApiError> {
    let (you_blocked, they_blocked, _) = block_state(connection, channel, user).await?;
    refuse_blocked(you_blocked, they_blocked)
}

async fn accept(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let accepted_peer = accept_request_peer(
        &mut *pool.acquire().await.map_err(|_| chat::unavailable())?,
        &id,
        principal.user.id,
    )
    .await?;
    if let Some(peer) = accepted_peer {
        crate::push::badge::request(pool, state.chat.as_ref(), principal.user.id).await;
        let audience = if peer == principal.user.id {
            vec![principal.user.id]
        } else {
            vec![principal.user.id, peer]
        };
        crate::profiles::direct_changed(&state, audience, id.clone());
    }
    // Accepting an accepted conversation is a no-op that still returns it.
    conversation(pool, principal.user.id, &id).await
}

async fn decline(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let pool = pool(&state)?;
    decline_request(pool, principal.user.id, &id).await?;
    crate::push::badge::request(pool, state.chat.as_ref(), principal.user.id).await;
    crate::profiles::direct_changed(&state, vec![principal.user.id], id);
    Ok(StatusCode::NO_CONTENT)
}

/// Hides a request from its recipient. The sender is not told.
async fn decline_request(pool: &PgPool, user: i64, conversation: &str) -> Result<(), ApiError> {
    let found: Option<bool> = sqlx::query_scalar("UPDATE public.direct_conversations d SET declined_at=COALESCE(d.declined_at,now()) FROM public.channels c WHERE c.id=d.channel_id AND c.external_id=$1 AND $2 IN (d.low_user_id,d.high_user_id) AND d.requested_by<>$2 AND d.accepted_at IS NULL RETURNING true")
        .bind(conversation).bind(user).fetch_optional(pool).await.map_err(|_|chat::unavailable())?;
    found
        .map(|_| ())
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "request not found"))
}

async fn list_blocks(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({"blocks":blocks(pool(&state)?,principal.user.id).await?}),
    ))
}

/// Accounts `user` has blocked, newest first. Clients hide their messages.
pub(crate) async fn blocks(pool: &PgPool, user: i64) -> Result<Vec<Value>, ApiError> {
    sqlx::query_scalar(
        "SELECT jsonb_build_object('id',u.external_id,'username',u.username,'displayName',u.display_name,'avatarId',u.avatar_id,'avatarAsset',u.avatar_asset)
         FROM public.user_blocks b JOIN public.users u ON u.id=b.blocked_id
         WHERE b.blocker_id=$1 AND b.deleted_at IS NULL AND u.deleted_at IS NULL
         ORDER BY b.created_at DESC,b.id DESC",
    )
    .bind(user)
    .fetch_all(pool)
    .await
    .map_err(|_| chat::unavailable())
}

async fn block(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(user): Path<String>,
) -> Result<StatusCode, ApiError> {
    if let Some(conversation) = set_block_conversation(
        pool(&state)?,
        state.chat.as_ref(),
        principal.user.id,
        &user,
        true,
    )
    .await?
    {
        crate::profiles::direct_changed(&state, vec![principal.user.id], conversation);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn unblock(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(user): Path<String>,
) -> Result<StatusCode, ApiError> {
    if let Some(conversation) = set_block_conversation(
        pool(&state)?,
        state.chat.as_ref(),
        principal.user.id,
        &user,
        false,
    )
    .await?
    {
        crate::profiles::direct_changed(&state, vec![principal.user.id], conversation);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Idempotent. Blocking also declines any request they sent you.
async fn set_block_conversation(
    pool: &PgPool,
    chat: Option<&chat::Chat>,
    user: i64,
    target: &str,
    blocked: bool,
) -> Result<Option<String>, ApiError> {
    let mut tx = pool.begin().await.map_err(|_| chat::unavailable())?;
    let target: i64 = sqlx::query_scalar(
        "SELECT id FROM public.users WHERE external_id=$1 AND deleted_at IS NULL",
    )
    .bind(target)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| chat::unavailable())?
    .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "account not found"))?;
    if target == user {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "you can't block yourself",
        ));
    }
    // The same canonical lock order as creating a DM, so a block can't race a request.
    sqlx::query("SELECT id FROM public.users WHERE id IN ($1,$2) ORDER BY id FOR UPDATE")
        .bind(user)
        .bind(target)
        .execute(&mut *tx)
        .await
        .map_err(|_| chat::unavailable())?;
    if blocked {
        let team: bool = sqlx::query_scalar("SELECT team_account FROM public.users WHERE id=$1")
            .bind(target)
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| chat::unavailable())?;
        if team || crate::feedback::team_member(&mut tx, Some(target)).await? {
            return Err(
                ApiError::new(StatusCode::FORBIDDEN, "admins can't be blocked")
                    .with_code("admin_block_forbidden"),
            );
        }
        let (active, count): (bool, i64) = sqlx::query_as(
            "SELECT bool_or(blocked_id=$2) IS TRUE,count(*) FROM public.user_blocks WHERE blocker_id=$1 AND deleted_at IS NULL",
        )
        .bind(user)
        .bind(target)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| chat::unavailable())?;
        if !active {
            if count >= 1000 {
                return Err(ApiError::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    "too many blocked accounts",
                ));
            }
            sqlx::query("INSERT INTO public.user_blocks (blocker_id,blocked_id) VALUES ($1,$2)")
                .bind(user)
                .bind(target)
                .execute(&mut *tx)
                .await
                .map_err(|_| chat::unavailable())?;
        }
        sqlx::query("UPDATE public.direct_conversations SET declined_at=COALESCE(declined_at,now()) WHERE low_user_id=LEAST($1::bigint,$2::bigint) AND high_user_id=GREATEST($1::bigint,$2::bigint) AND requested_by=$2 AND accepted_at IS NULL")
            .bind(user).bind(target).execute(&mut *tx).await.map_err(|_|chat::unavailable())?;
    } else {
        sqlx::query("UPDATE public.user_blocks SET deleted_at=now() WHERE blocker_id=$1 AND blocked_id=$2 AND deleted_at IS NULL")
            .bind(user).bind(target).execute(&mut *tx).await.map_err(|_|chat::unavailable())?;
    }
    let conversation: Option<String> = sqlx::query_scalar(
        "SELECT c.external_id FROM public.direct_conversations d
         JOIN public.channels c ON c.id=d.channel_id
         WHERE d.low_user_id=LEAST($1::bigint,$2::bigint)
           AND d.high_user_id=GREATEST($1::bigint,$2::bigint)
           AND c.deleted_at IS NULL",
    )
    .bind(user)
    .bind(target)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| chat::unavailable())?;
    tx.commit().await.map_err(|_| chat::unavailable())?;
    crate::push::badge::request(pool, chat, user).await;
    Ok(conversation)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct PrivacyInput {
    direct_messages: String,
}

async fn privacy(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let policy: String = sqlx::query_scalar("SELECT dm_policy FROM public.users WHERE id=$1")
        .bind(principal.user.id)
        .fetch_one(pool(&state)?)
        .await
        .map_err(|_| chat::unavailable())?;
    Ok(Json(json!({"directMessages":policy})))
}

/// `anyone` (as a request, the default), `spaces` (people who share a space
/// with you) or `nobody`. Conversations that already exist are unaffected.
async fn set_privacy(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(input): Json<PrivacyInput>,
) -> Result<Json<Value>, ApiError> {
    if !["anyone", "spaces", "nobody"].contains(&input.direct_messages.as_str()) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "directMessages must be anyone, spaces or nobody",
        ));
    }
    sqlx::query("UPDATE public.users SET dm_policy=$2,updated_at=now() WHERE id=$1")
        .bind(principal.user.id)
        .bind(&input.direct_messages)
        .execute(pool(&state)?)
        .await
        .map_err(|_| chat::unavailable())?;
    Ok(Json(json!({"directMessages":input.direct_messages})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ReadInput {
    seq: String,
    /// Mark unread: set the position to `seq` even when that moves it back.
    #[serde(default)]
    mark_unread: bool,
}

async fn read(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(conversation): Path<String>,
    Json(input): Json<ReadInput>,
) -> Result<StatusCode, ApiError> {
    let seq = chat::cursor(&input.seq)?;
    if !input.mark_unread {
        let updated: Option<Option<i64>> = sqlx::query_scalar(
            "WITH target AS (
               SELECT c.id, LEAST($3, c.last_seq) AS seq,
                      (SELECT r.seq FROM public.direct_reads r WHERE r.channel_id=c.id AND r.user_id=$2) AS previous
               FROM public.channels c
               WHERE c.external_id=$1 AND c.space_id IS NULL
                 AND (EXISTS(SELECT 1 FROM public.direct_conversations d WHERE d.channel_id=c.id AND $2 IN (d.low_user_id,d.high_user_id))
                      OR public.direct_group_member(c.id,$2))
             ), updated AS (
               INSERT INTO public.direct_reads (channel_id,user_id,seq)
               SELECT t.id, $2, t.seq FROM target t
               WHERE t.previous IS NULL OR t.previous < t.seq
               ON CONFLICT (channel_id,user_id) DO UPDATE SET seq=GREATEST(direct_reads.seq,EXCLUDED.seq)
               WHERE direct_reads.seq < EXCLUDED.seq
               RETURNING seq
             ), badge AS (
               INSERT INTO public.notification_badge_syncs(device_id,pending,requested_at,available_at,attempts)
               SELECT d.id,true,now(),now()+interval '2 seconds',0
               FROM public.notification_devices d
               JOIN public.account_sessions a ON a.token_hash=d.account_session_hash
               WHERE EXISTS(SELECT 1 FROM updated)
                 AND d.user_id=$2 AND d.revoked_at IS NULL AND a.revoked_at IS NULL AND a.expires_at>now()
                 AND d.transport<>'webPush'
               ON CONFLICT (device_id) DO UPDATE SET requested_at=now(),
                 available_at=CASE WHEN notification_badge_syncs.pending THEN notification_badge_syncs.available_at
                                   ELSE EXCLUDED.available_at END,
                 attempts=CASE WHEN notification_badge_syncs.pending THEN notification_badge_syncs.attempts ELSE 0 END,
                 pending=true
             )
             SELECT (SELECT seq FROM updated) FROM target",
        )
        .bind(&conversation)
        .bind(principal.user.id)
        .bind(seq)
        .fetch_optional(pool(&state)?)
        .await
        .map_err(|_| chat::unavailable())?;
        let Some(updated_seq) = updated else {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                "conversation not found",
            ));
        };
        if let Some(seq) = updated_seq {
            crate::push::inbox_changed(state.chat.as_ref(), vec![principal.user.id]);
            crate::profiles::read_changed(&state, principal.user.id, None, conversation, seq, None);
        }
        return Ok(StatusCode::NO_CONTENT);
    }
    if let Some(seq) = mark_read(
        pool(&state)?,
        principal.user.id,
        &conversation,
        seq,
        input.mark_unread,
    )
    .await?
    {
        crate::push::badge::request(pool(&state)?, state.chat.as_ref(), principal.user.id).await;
        crate::profiles::read_changed(&state, principal.user.id, None, conversation, seq, None);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Ordinary reads only ever advance; Mark unread sets the position exactly.
/// Returns `Some(seq)` when the read position changed.
async fn mark_read(
    pool: &PgPool,
    user: i64,
    conversation: &str,
    seq: i64,
    mark_unread: bool,
) -> Result<Option<i64>, ApiError> {
    let mut tx = pool.begin().await.map_err(|_| chat::unavailable())?;
    let target: Option<(i64, i64, Option<i64>)> = sqlx::query_as(
        "SELECT c.id,LEAST($3,c.last_seq),
                (SELECT r.seq FROM public.direct_reads r WHERE r.channel_id=c.id AND r.user_id=$2 FOR UPDATE)
         FROM public.channels c
         WHERE c.external_id=$1 AND c.space_id IS NULL
           AND (EXISTS(SELECT 1 FROM public.direct_conversations d WHERE d.channel_id=c.id AND $2 IN (d.low_user_id,d.high_user_id))
                OR public.direct_group_member(c.id,$2))",
    )
    .bind(conversation)
    .bind(user)
    .bind(seq)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| chat::unavailable())?;
    let Some((channel, seq, previous)) = target else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "conversation not found",
        ));
    };
    if !mark_unread && previous.is_some_and(|p| p >= seq) {
        return Ok(None);
    }
    sqlx::query(
        "INSERT INTO public.direct_reads (channel_id,user_id,seq) VALUES($1,$2,$3)
         ON CONFLICT (channel_id,user_id) DO UPDATE SET seq=CASE WHEN $4 THEN EXCLUDED.seq
           ELSE GREATEST(direct_reads.seq,EXCLUDED.seq) END",
    )
    .bind(channel)
    .bind(user)
    .bind(seq)
    .bind(mark_unread)
    .execute(&mut *tx)
    .await
    .map_err(|_| chat::unavailable())?;
    if mark_unread {
        crate::push::inbox::marked_unread(&mut tx, user, channel, None, seq, previous.unwrap_or(0))
            .await
            .map_err(|_| chat::unavailable())?;
    }
    tx.commit().await.map_err(|_| chat::unavailable())?;
    Ok(Some(seq))
}

pub(crate) mod calls;
pub(crate) mod groups;
#[cfg(test)]
mod tests;
