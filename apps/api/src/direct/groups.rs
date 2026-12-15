//! Group DMs: one account-level conversation for up to ten people.
//!
//! Any member adds people they share a space or an accepted DM with (there are
//! no group message requests), renames the group and leaves. Only the owner,
//! who started it, removes others; when the owner leaves, the longest-standing
//! member takes over. Starting a group with exactly the people of an existing
//! one reopens it unless the caller asks for a separate group.
use super::{
    blocked_by_you, conversation, lookup_rate_limit_n, not_accepting, pool, review_account_limited,
};
use crate::{
    ApiError, AppState,
    auth::{Principal, random_id},
    chat,
};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, patch, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

/// Everyone included, as in Discord. Slack allows nine.
pub(crate) const MAX_MEMBERS: usize = 10;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/dms/groups", post(create))
        .route("/api/dms/{conversation}/group", patch(rename))
        .route("/api/dms/{conversation}/members", post(add))
        .route("/api/dms/{conversation}/members/{account}", delete(remove))
}

fn not_allowed() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "you can add people you share a space or a DM with",
    )
    .with_code("group_not_allowed")
}

fn not_found() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "conversation not found")
}

fn too_many() -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, "groups hold up to 10 people").with_code("group_full")
}

fn require_profile(principal: &Principal) -> Result<(), ApiError> {
    if principal.user.onboarded() {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "complete profile required",
        ))
    }
}

pub(crate) const MAX_GROUP_NAME: usize = 80;

/// `None` clears the name, so the group shows its members' names.
fn group_name(value: Option<&str>) -> Result<Option<String>, ApiError> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if value.chars().count() > MAX_GROUP_NAME || !crate::names::visible(value) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "invalid group name"));
    }
    Ok(Some(value.to_owned()))
}

/// Exact usernames, in the order given, without repeats or the caller.
async fn resolve(pool: &PgPool, user: i64, usernames: &[String]) -> Result<Vec<i64>, ApiError> {
    let mut names: Vec<String> = Vec::new();
    for username in usernames {
        let username = username.trim().trim_start_matches('@').to_ascii_lowercase();
        if username.is_empty()
            || username.len() > 32
            || !username
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "enter exact usernames",
            ));
        }
        if !names.contains(&username) {
            names.push(username);
        }
    }
    if names.len() > MAX_MEMBERS {
        return Err(too_many());
    }
    // Each name is charged like starting a DM, so lookups can't be probed
    // without limit through groups.
    lookup_rate_limit_n(pool, user, names.len() as i32).await?;
    // The Caper account answers feedback in its own DM, not in groups.
    let found: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id,username FROM public.users WHERE username=ANY($1) AND display_name IS NOT NULL
           AND deleted_at IS NULL AND NOT team_account",
    )
    .bind(&names)
    .fetch_all(pool)
    .await
    .map_err(|_| chat::unavailable())?;
    let mut ids = Vec::new();
    for name in &names {
        let id = found
            .iter()
            .find(|(_, username)| username == name)
            .map(|(id, _)| *id)
            .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "account not found"))?;
        if id != user {
            ids.push(id);
        }
    }
    Ok(ids)
}

/// Locks the accounts in canonical order, as starting a DM and blocking do,
/// then checks the caller may bring each one into a group.
async fn admit(connection: &mut PgConnection, user: i64, targets: &[i64]) -> Result<(), ApiError> {
    let mut locked: Vec<i64> = targets.to_vec();
    locked.push(user);
    let found: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM public.users WHERE id=ANY($1) AND deleted_at IS NULL ORDER BY id FOR UPDATE",
    )
    .bind(&locked)
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| chat::unavailable())?;
    if found.len() != locked.len() {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "account not found"));
    }
    if !targets.is_empty() {
        let rows: Vec<(bool, bool, bool, bool, bool, String)> = sqlx::query_as(
            "SELECT EXISTS(SELECT 1 FROM public.user_blocks WHERE blocker_id=$1 AND blocked_id=t.target AND deleted_at IS NULL),
                    EXISTS(SELECT 1 FROM public.user_blocks WHERE blocker_id=t.target AND blocked_id=$1 AND deleted_at IS NULL),
                    NOT public.direct_contact_allowed($1,t.target),
                    (SELECT review_account FROM public.users WHERE id=$1),
                    EXISTS(SELECT 1 FROM public.space_members a JOIN public.space_members b ON b.space_id=a.space_id JOIN public.spaces s ON s.id=a.space_id
                           WHERE a.user_id=$1 AND b.user_id=t.target AND a.deleted_at IS NULL AND b.deleted_at IS NULL AND s.deleted_at IS NULL AND NOT s.demo)
                    OR EXISTS(SELECT 1 FROM public.direct_conversations d JOIN public.channels c ON c.id=d.channel_id AND c.deleted_at IS NULL
                           WHERE d.low_user_id=LEAST($1::bigint,t.target) AND d.high_user_id=GREATEST($1::bigint,t.target) AND d.accepted_at IS NOT NULL),
                    u.dm_policy
             FROM unnest($2::bigint[]) WITH ORDINALITY AS t(target, ord)
             JOIN public.users u ON u.id=t.target
             ORDER BY t.ord",
        )
        .bind(user)
        .bind(targets)
        .fetch_all(&mut *connection)
        .await
        .map_err(|_| chat::unavailable())?;
        for (you_blocked, they_blocked, limited, reviewer, known, policy) in rows {
            if you_blocked {
                return Err(blocked_by_you());
            }
            if limited {
                return Err(if reviewer {
                    review_account_limited()
                } else {
                    not_accepting()
                });
            }
            if they_blocked || policy == "nobody" {
                return Err(not_accepting());
            }
            if !known {
                return Err(not_allowed());
            }
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct CreateInput {
    usernames: Vec<String>,
    #[serde(default)]
    name: Option<String>,
    /// Start a separate group even when one with these people exists.
    #[serde(default)]
    new: bool,
}

/// Returns the conversation, with `reused` when an existing group was reopened.
async fn create(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(input): Json<CreateInput>,
) -> Result<Json<Value>, ApiError> {
    require_profile(&principal)?;
    let pool = pool(&state)?;
    let user = principal.user.id;
    let name = group_name(input.name.as_deref())?;
    let targets = resolve(pool, user, &input.usernames).await?;
    if targets.len() < 2 {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "add at least two people to start a group",
        ));
    }
    if targets.len() + 1 > MAX_MEMBERS {
        return Err(too_many());
    }
    let (id, reused) = create_group(pool, user, &targets, name, input.new).await?;
    if !reused {
        let mut audience = vec![user];
        audience.extend_from_slice(&targets);
        crate::profiles::direct_changed(&state, audience, id.clone());
    }
    let Json(mut group) = conversation(pool, user, &id).await?;
    group["reused"] = json!(reused);
    Ok(Json(group))
}

pub(super) async fn create_group(
    pool: &PgPool,
    user: i64,
    targets: &[i64],
    name: Option<String>,
    separate: bool,
) -> Result<(String, bool), ApiError> {
    let mut tx = pool.begin().await.map_err(|_| chat::unavailable())?;
    admit(&mut tx, user, targets).await?;
    if !separate {
        let mut everyone: Vec<i64> = targets.to_vec();
        everyone.push(user);
        everyone.sort_unstable();
        // The most recently active group with exactly these members.
        let existing: Option<String> = sqlx::query_scalar(
            "SELECT c.external_id FROM public.direct_groups g JOIN public.channels c ON c.id=g.channel_id AND c.deleted_at IS NULL
             WHERE g.channel_id IN (SELECT channel_id FROM public.direct_group_members WHERE user_id=$2 AND deleted_at IS NULL)
               AND (SELECT array_agg(m.user_id ORDER BY m.user_id) FROM public.direct_group_members m
                    WHERE m.channel_id=g.channel_id AND m.deleted_at IS NULL)=$1::bigint[]
             ORDER BY COALESCE((SELECT max(m.created_at) FROM public.messages m WHERE m.channel_id=c.id),g.created_at) DESC
             LIMIT 1",
        )
        .bind(&everyone)
        .bind(user)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| chat::unavailable())?;
        if let Some(id) = existing {
            tx.commit().await.map_err(|_| chat::unavailable())?;
            return Ok((id, true));
        }
    }
    let (total, recent): (i64, i64) = sqlx::query_as(
        "SELECT count(*),count(*) FILTER (WHERE created_at>now()-interval '1 minute')
         FROM public.direct_groups WHERE created_by=$1",
    )
    .bind(user)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| chat::unavailable())?;
    if total >= 1000 || recent >= 10 {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many conversations; try again later",
        ));
    }
    let id = random_id(12);
    let channel: i64 = sqlx::query_scalar(
        "INSERT INTO public.channels (external_id,name,private) VALUES ($1,'group',true) RETURNING id",
    )
    .bind(&id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| chat::unavailable())?;
    sqlx::query(
        "INSERT INTO public.direct_groups (channel_id,created_by,owner_id,name) VALUES ($1,$2,$2,$3)",
    )
    .bind(channel)
    .bind(user)
    .bind(&name)
    .execute(&mut *tx)
    .await
    .map_err(|_| chat::unavailable())?;
    // The starter first, then everyone else in the order they were named.
    let mut members = vec![user];
    members.extend_from_slice(targets);
    sqlx::query(
        "INSERT INTO public.direct_group_members (channel_id,user_id,added_by)
         SELECT $1,member,$2 FROM unnest($3::bigint[]) WITH ORDINALITY AS t(member,position) ORDER BY position",
    )
    .bind(channel)
    .bind(user)
    .bind(&members)
    .execute(&mut *tx)
    .await
    .map_err(|_| chat::unavailable())?;
    tx.commit().await.map_err(|_| chat::unavailable())?;
    Ok((id, false))
}

/// Locks the group first in its own statement, then checks membership in a
/// fresh READ COMMITTED snapshot so a concurrent removal cannot slip past
/// Postgres EvalPlanQual: `(channel, owner)`.
async fn locked_group(
    connection: &mut PgConnection,
    conversation: &str,
    user: i64,
) -> Result<(i64, i64), ApiError> {
    let group: Option<(i64, i64)> = sqlx::query_as(
        "SELECT g.channel_id,g.owner_id FROM public.direct_groups g JOIN public.channels c ON c.id=g.channel_id
         WHERE c.external_id=$1 AND c.deleted_at IS NULL
         FOR UPDATE OF g",
    )
    .bind(conversation)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| chat::unavailable())?;
    let (channel, owner) = group.ok_or_else(not_found)?;
    let member: bool = sqlx::query_scalar("SELECT public.direct_group_member($1,$2)")
        .bind(channel)
        .bind(user)
        .fetch_one(connection)
        .await
        .map_err(|_| chat::unavailable())?;
    if !member {
        return Err(not_found());
    }
    Ok((channel, owner))
}

async fn group_audience(pool: &PgPool, conversation: &str) -> Vec<i64> {
    sqlx::query_scalar(
        "SELECT gm.user_id FROM public.direct_group_members gm
         JOIN public.channels c ON c.id=gm.channel_id
         WHERE c.external_id=$1 AND gm.deleted_at IS NULL",
    )
    .bind(conversation)
    .fetch_all(pool)
    .await
    .unwrap_or_default()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameInput {
    name: Option<String>,
}

async fn rename(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(input): Json<RenameInput>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let user = principal.user.id;
    let name = group_name(input.name.as_deref())?;
    let mut tx = pool.begin().await.map_err(|_| chat::unavailable())?;
    let (channel, _) = locked_group(&mut tx, &id, user).await?;
    sqlx::query("UPDATE public.direct_groups SET name=$2 WHERE channel_id=$1")
        .bind(channel)
        .bind(&name)
        .execute(&mut *tx)
        .await
        .map_err(|_| chat::unavailable())?;
    tx.commit().await.map_err(|_| chat::unavailable())?;
    let audience = group_audience(pool, &id).await;
    crate::profiles::direct_changed(&state, audience, id.clone());
    conversation(pool, user, &id).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddInput {
    usernames: Vec<String>,
}

async fn add(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
    Json(input): Json<AddInput>,
) -> Result<Json<Value>, ApiError> {
    require_profile(&principal)?;
    let pool = pool(&state)?;
    let user = principal.user.id;
    let targets = resolve(pool, user, &input.usernames).await?;
    add_members(pool, user, &id, &targets).await?;
    let audience = group_audience(pool, &id).await;
    crate::profiles::direct_changed(&state, audience, id.clone());
    conversation(pool, user, &id).await
}

pub(super) async fn add_members(
    pool: &PgPool,
    user: i64,
    conversation: &str,
    targets: &[i64],
) -> Result<(), ApiError> {
    let mut tx = pool.begin().await.map_err(|_| chat::unavailable())?;
    let (channel, _) = locked_group(&mut tx, conversation, user).await?;
    let current: Vec<i64> = sqlx::query_scalar(
        "SELECT user_id FROM public.direct_group_members WHERE channel_id=$1 AND deleted_at IS NULL",
    )
    .bind(channel)
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| chat::unavailable())?;
    let joining: Vec<i64> = targets
        .iter()
        .copied()
        .filter(|target| !current.contains(target))
        .collect();
    if joining.is_empty() {
        return Ok(());
    }
    if current.len() + joining.len() > MAX_MEMBERS {
        return Err(too_many());
    }
    admit(&mut tx, user, &joining).await?;
    sqlx::query(
        "INSERT INTO public.direct_group_members (channel_id,user_id,added_by)
         SELECT $1,member,$2 FROM unnest($3::bigint[]) WITH ORDINALITY AS t(member,position) ORDER BY position",
    )
    .bind(channel)
    .bind(user)
    .bind(&joining)
    .execute(&mut *tx)
    .await
    .map_err(|_| chat::unavailable())?;
    tx.commit().await.map_err(|_| chat::unavailable())
}

/// Your own account ID leaves; the owner may name anyone else to remove them.
async fn remove(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((id, account)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let pool = pool(&state)?;
    let target: i64 = sqlx::query_scalar("SELECT id FROM public.users WHERE external_id=$1")
        .bind(&account)
        .fetch_optional(pool)
        .await
        .map_err(|_| chat::unavailable())?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "account not found"))?;
    remove_member(pool, principal.user.id, &id, target).await?;
    let mut audience = group_audience(pool, &id).await;
    if !audience.contains(&target) {
        audience.push(target);
    }
    crate::profiles::direct_changed(&state, audience, id);
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn remove_member(
    pool: &PgPool,
    user: i64,
    conversation: &str,
    target: i64,
) -> Result<(), ApiError> {
    let mut tx = pool.begin().await.map_err(|_| chat::unavailable())?;
    let (channel, owner) = locked_group(&mut tx, conversation, user).await?;
    if target != user && owner != user {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "only the group's owner can remove people",
        )
        .with_code("group_owner_only"));
    }
    let removed = sqlx::query(
        "UPDATE public.direct_group_members SET deleted_at=now(),removed_by=$3
         WHERE channel_id=$1 AND user_id=$2 AND deleted_at IS NULL",
    )
    .bind(channel)
    .bind(target)
    .bind((target != user).then_some(user))
    .execute(&mut *tx)
    .await
    .map_err(|_| chat::unavailable())?;
    if removed.rows_affected() == 0 {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "member not found"));
    }
    if target == owner {
        sqlx::query(
            "UPDATE public.direct_groups g SET owner_id=m.user_id
             FROM (SELECT gm.user_id FROM public.direct_group_members gm JOIN public.users u ON u.id=gm.user_id AND u.deleted_at IS NULL
                   WHERE gm.channel_id=$1 AND gm.deleted_at IS NULL ORDER BY gm.id LIMIT 1) m
             WHERE g.channel_id=$1",
        )
        .bind(channel)
        .execute(&mut *tx)
        .await
        .map_err(|_| chat::unavailable())?;
    }
    tx.commit().await.map_err(|_| chat::unavailable())?;
    crate::push::badge::request(pool, target).await;
    Ok(())
}
