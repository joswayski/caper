//! Space roles, member roles, channel permission overwrites and the space
//! audit log (docs/media.md, "Space permissions"). Every change locks the
//! space, checks Manage roles and the role hierarchy, records an audit entry,
//! and tells the space's members to reload their permissions.
use super::{
    channel_for_update, conflict, database_error, not_found, permissions, permitted_channel, pool,
    require_space,
};
use crate::{ApiError, AppState, auth::Principal, auth::random_id};
use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};

pub(crate) const ROLES_PER_SPACE: i64 = 100;
pub(crate) const MAX_ROLE_NAME: usize = 64;
const AUDIT_PAGE: i64 = 50;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Role {
    id: String,
    name: String,
    color: Option<i32>,
    position: i32,
    permissions: String,
    everyone: bool,
}

type RoleRow = (i64, String, String, Option<i32>, i32, i64, bool);

fn role(row: &RoleRow) -> Role {
    Role {
        id: row.1.clone(),
        name: row.2.clone(),
        color: row.3,
        position: row.4,
        permissions: row.5.to_string(),
        everyone: row.6,
    }
}

const ROLE_COLUMNS: &str = "id,external_id,name,color,position,permissions,everyone";

/// A space's roles, highest first with @everyone last. A space created before
/// roles existed shows @everyone with its default bits.
pub(super) async fn space_roles(pool: &PgPool, space: i64) -> Result<Vec<Role>, ApiError> {
    let rows: Vec<RoleRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ROLE_COLUMNS} FROM public.space_roles WHERE space_id=$1 AND deleted_at IS NULL ORDER BY position DESC, id"
    )))
    .bind(space)
    .fetch_all(pool)
    .await
    .map_err(database_error)?;
    let mut roles: Vec<Role> = rows.iter().map(role).collect();
    if !roles.iter().any(|role| role.everyone) {
        let id: String = sqlx::query_scalar("SELECT external_id FROM public.spaces WHERE id=$1")
            .bind(space)
            .fetch_one(pool)
            .await
            .map_err(database_error)?;
        roles.push(Role {
            id,
            name: "@everyone".into(),
            color: None,
            position: 0,
            permissions: permissions::EVERYONE_DEFAULT.to_string(),
            everyone: true,
        });
    }
    Ok(roles)
}

/// The SQL for a member's role ids, highest first; `{space}` and `{user}` are
/// column references in the calling query.
pub(super) fn member_role_ids(space: &str, user: &str) -> String {
    format!(
        "ARRAY(SELECT r.external_id FROM public.space_member_roles mr
               JOIN public.space_roles r ON r.id=mr.role_id AND r.deleted_at IS NULL
               WHERE mr.space_id={space} AND mr.user_id={user} AND mr.deleted_at IS NULL
               ORDER BY r.position DESC, r.id)"
    )
}

/// Creates @everyone for a space that predates roles.
async fn ensure_everyone(tx: &mut Transaction<'_, Postgres>, space: i64) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO public.space_roles(external_id,space_id,name,position,permissions,everyone)
         SELECT external_id,id,'@everyone',0,$2,true FROM public.spaces WHERE id=$1
         ON CONFLICT (space_id) WHERE everyone AND deleted_at IS NULL DO NOTHING",
    )
    .bind(space)
    .bind(permissions::EVERYONE_DEFAULT)
    .execute(&mut **tx)
    .await
    .map_err(database_error)?;
    Ok(())
}

/// Locks the space for a role change and returns its id with the caller's
/// bits and rank.
async fn managing(
    tx: &mut Transaction<'_, Postgres>,
    space: &str,
    user: i64,
) -> Result<(i64, i64, i32), ApiError> {
    let id = require_space(tx, space, user, permissions::MANAGE_ROLES).await?;
    ensure_everyone(tx, id).await?;
    let (held, rank): (i64, i32) =
        sqlx::query_as("SELECT public.space_permissions($1,$2), public.space_rank($1,$2)")
            .bind(id)
            .bind(user)
            .fetch_one(&mut **tx)
            .await
            .map_err(database_error)?;
    Ok((id, held, rank))
}

fn hierarchy() -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "role hierarchy")
}

fn bad_request(message: &'static str) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, message)
}

fn bits(value: &str, mask: i64) -> Result<i64, ApiError> {
    value
        .parse::<i64>()
        .ok()
        .filter(|bits| *bits >= 0 && bits & !mask == 0)
        .ok_or_else(|| bad_request("invalid permissions"))
}

/// Changing a bit you don't hold, as a role's bit or an overwrite, is refused.
fn grantable(changed: i64, held: i64) -> Result<(), ApiError> {
    if changed & !held != 0 {
        return Err(hierarchy());
    }
    Ok(())
}

fn role_name(value: &str) -> Result<String, ApiError> {
    let value = value.trim();
    if value.is_empty()
        || value.chars().count() > MAX_ROLE_NAME
        || !crate::names::visible(value)
        || value.eq_ignore_ascii_case("@everyone")
    {
        return Err(bad_request("invalid role name"));
    }
    Ok(value.to_owned())
}

fn color(value: &Value) -> Result<Option<i32>, ApiError> {
    match value {
        Value::Null => Ok(None),
        value => value
            .as_i64()
            .filter(|color| (0..=0xFF_FFFF).contains(color))
            .map(|color| Some(color as i32))
            .ok_or_else(|| bad_request("invalid color")),
    }
}

async fn role_for_update(
    tx: &mut Transaction<'_, Postgres>,
    space: i64,
    role: &str,
) -> Result<RoleRow, ApiError> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ROLE_COLUMNS} FROM public.space_roles WHERE space_id=$1 AND external_id=$2 AND deleted_at IS NULL FOR UPDATE"
    )))
    .bind(space)
    .bind(role)
    .fetch_optional(&mut **tx)
    .await
    .map_err(database_error)?
    .ok_or_else(not_found)
}

pub(crate) async fn audit_conn(
    conn: &mut sqlx::PgConnection,
    space: i64,
    channel: Option<i64>,
    actor: i64,
    action: &str,
    target: (&str, &str),
    changes: Value,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO public.space_audit_log(space_id,channel_id,actor_id,action,target_id,target_name,changes)
         VALUES($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(space)
    .bind(channel)
    .bind(actor)
    .bind(action)
    .bind(target.0)
    .bind(target.1)
    .bind(changes)
    .execute(conn)
    .await
    .map_err(database_error)?;
    Ok(())
}

pub(crate) async fn audit(
    tx: &mut Transaction<'_, Postgres>,
    space: i64,
    actor: i64,
    action: &str,
    target: (&str, &str),
    changes: Value,
) -> Result<(), ApiError> {
    audit_conn(&mut *tx, space, None, actor, action, target, changes).await
}

pub(crate) async fn audit_channel(
    tx: &mut Transaction<'_, Postgres>,
    space: i64,
    channel: i64,
    actor: i64,
    action: &str,
    target: (&str, &str),
    changes: Value,
) -> Result<(), ApiError> {
    audit_conn(
        &mut *tx,
        space,
        Some(channel),
        actor,
        action,
        target,
        changes,
    )
    .await
}

fn change(key: &str, old: impl Serialize, new: impl Serialize) -> Value {
    json!({"key":key,"old":old,"new":new})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CreateRole {
    #[serde(default)]
    name: String,
    #[serde(default)]
    color: Value,
    permissions: Option<String>,
    template: Option<String>,
}

pub(super) async fn create_role(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    Json(input): Json<CreateRole>,
) -> Result<(StatusCode, Json<Role>), ApiError> {
    let template = match input.template.as_deref() {
        Some(key) => {
            Some(permissions::template(key).ok_or_else(|| bad_request("unknown template"))?)
        }
        None => None,
    };
    let name = match (input.name.trim(), template) {
        ("", Some((name, _))) => name.to_owned(),
        ("", None) => "new role".to_owned(),
        (name, _) => role_name(name)?,
    };
    let color = color(&input.color)?;
    let bits = match (input.permissions.as_deref(), template) {
        (Some(value), _) => bits(value, permissions::ROLE_MASK)?,
        (None, Some((_, bits))) => bits,
        (None, None) => 0,
    };
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let (space_id, held, _) = managing(&mut tx, &space, principal.user.id).await?;
    grantable(bits, held)?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM public.space_roles WHERE space_id=$1 AND NOT everyone AND deleted_at IS NULL",
    )
    .bind(space_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if count >= ROLES_PER_SPACE {
        return Err(conflict("role limit reached"));
    }
    // New roles start just above @everyone, below every existing role.
    sqlx::query("UPDATE public.space_roles SET position=position+1 WHERE space_id=$1 AND NOT everyone AND deleted_at IS NULL")
        .bind(space_id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    let row: RoleRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO public.space_roles(external_id,space_id,name,color,position,permissions) VALUES($1,$2,$3,$4,1,$5) RETURNING {ROLE_COLUMNS}"
    )))
    .bind(random_id(12))
    .bind(space_id)
    .bind(&name)
    .bind(color)
    .bind(bits)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    audit(
        &mut tx,
        space_id,
        principal.user.id,
        "role.create",
        (&row.1, &name),
        json!([change("permissions", Value::Null, bits.to_string())]),
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok((StatusCode::CREATED, Json(role(&row))))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UpdateRole {
    name: Option<String>,
    /// Absent keeps the color; null clears it.
    #[serde(default, deserialize_with = "present")]
    color: Option<Value>,
    permissions: Option<String>,
}

fn present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

pub(super) async fn update_role(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, role_id)): Path<(String, String)>,
    Json(input): Json<UpdateRole>,
) -> Result<Json<Role>, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let (space_id, held, rank) = managing(&mut tx, &space, principal.user.id).await?;
    let old = role_for_update(&mut tx, space_id, &role_id).await?;
    let everyone = old.6;
    if !everyone && old.4 >= rank {
        return Err(hierarchy());
    }
    let name = match input.name.as_deref() {
        Some(_) if everyone => return Err(bad_request("@everyone keeps its name")),
        Some(name) => role_name(name)?,
        None => old.2.clone(),
    };
    let color = match &input.color {
        Some(_) if everyone => return Err(bad_request("@everyone has no color")),
        Some(value) => color(value)?,
        None => old.3,
    };
    let bits = match input.permissions.as_deref() {
        Some(value) => bits(value, permissions::ROLE_MASK)?,
        None => old.5,
    };
    grantable(bits ^ old.5, held)?;
    let row: RoleRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "UPDATE public.space_roles SET name=$2,color=$3,permissions=$4 WHERE id=$1 RETURNING {ROLE_COLUMNS}"
    )))
    .bind(old.0)
    .bind(&name)
    .bind(color)
    .bind(bits)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    let mut changes = Vec::new();
    if name != old.2 {
        changes.push(change("name", &old.2, &name));
    }
    if color != old.3 {
        changes.push(change("color", old.3, color));
    }
    if bits != old.5 {
        changes.push(change("permissions", old.5.to_string(), bits.to_string()));
    }
    if !changes.is_empty() {
        audit(
            &mut tx,
            space_id,
            principal.user.id,
            "role.update",
            (&row.1, &name),
            Value::Array(changes),
        )
        .await?;
    }
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok(Json(role(&row)))
}

pub(super) async fn delete_role(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, role_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let (space_id, _, rank) = managing(&mut tx, &space, principal.user.id).await?;
    let old = role_for_update(&mut tx, space_id, &role_id).await?;
    if old.6 {
        return Err(bad_request("@everyone can't be deleted"));
    }
    if old.4 >= rank {
        return Err(hierarchy());
    }
    for statement in [
        "UPDATE public.space_roles SET deleted_at=now() WHERE id=$1",
        "UPDATE public.space_member_roles SET deleted_at=now() WHERE role_id=$1 AND deleted_at IS NULL",
        "UPDATE public.channel_overwrites SET deleted_at=now(),updated_at=now() WHERE role_id=$1 AND deleted_at IS NULL",
    ] {
        sqlx::query(statement)
            .bind(old.0)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
    }
    sqlx::query("UPDATE public.space_roles SET position=position-1 WHERE space_id=$1 AND NOT everyone AND deleted_at IS NULL AND position>$2")
        .bind(space_id)
        .bind(old.4)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    audit(
        &mut tx,
        space_id,
        principal.user.id,
        "role.delete",
        (&old.1, &old.2),
        json!([change("permissions", old.5.to_string(), Value::Null)]),
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OrderRoles {
    roles: Vec<String>,
}

pub(super) async fn order_roles(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    Json(input): Json<OrderRoles>,
) -> Result<Json<Value>, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let (space_id, _, rank) = managing(&mut tx, &space, principal.user.id).await?;
    let current: Vec<(i64, String, String, i32)> = sqlx::query_as(
        "SELECT id,external_id,name,position FROM public.space_roles WHERE space_id=$1 AND NOT everyone AND deleted_at IS NULL ORDER BY position DESC, id FOR UPDATE",
    )
    .bind(space_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_error)?;
    let mut sorted = input.roles.clone();
    sorted.sort();
    sorted.dedup();
    let mut known: Vec<String> = current.iter().map(|role| role.1.clone()).collect();
    known.sort();
    if sorted.len() != input.roles.len() || sorted != known {
        return Err(bad_request("list every role once"));
    }
    let count = current.len() as i32;
    let mut moved = Vec::new();
    let (mut update_ids, mut update_positions) = (Vec::new(), Vec::new());
    for (index, id) in input.roles.iter().enumerate() {
        let position = count - index as i32;
        let (internal, _, name, old) = current.iter().find(|role| &role.1 == id).unwrap();
        if *old == position {
            continue;
        }
        // Roles at or above your rank keep their places, and nothing moves
        // to or above it.
        if *old >= rank || position >= rank {
            return Err(hierarchy());
        }
        update_ids.push(*internal);
        update_positions.push(position);
        moved.push(change(name, old, position));
    }
    if !update_ids.is_empty() {
        sqlx::query(
            "UPDATE public.space_roles r SET position = u.position
             FROM unnest($1::bigint[], $2::int[]) AS u(id, position)
             WHERE r.id = u.id",
        )
        .bind(&update_ids)
        .bind(&update_positions)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }
    if !moved.is_empty() {
        audit(
            &mut tx,
            space_id,
            principal.user.id,
            "role.order",
            (&space, ""),
            Value::Array(moved),
        )
        .await?;
    }
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok(Json(
        json!({"roles":space_roles(pool(&state)?, space_id).await?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct MemberRoles {
    role_ids: Vec<String>,
}

pub(super) async fn set_member_roles(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, user)): Path<(String, String)>,
    Json(input): Json<MemberRoles>,
) -> Result<Json<Value>, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let (space_id, _, rank) = managing(&mut tx, &space, principal.user.id).await?;
    let (target, name, target_rank): (i64, String, i32) = sqlx::query_as(
        "SELECT u.id,u.display_name,public.space_rank($1,u.id) FROM public.users u
         JOIN public.space_members sm ON sm.user_id=u.id AND sm.space_id=$1 AND sm.deleted_at IS NULL
         WHERE u.external_id=$2 AND u.deleted_at IS NULL",
    )
    .bind(space_id)
    .bind(&user)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(not_found)?;
    if target != principal.user.id && target_rank >= rank {
        return Err(hierarchy());
    }
    let roles: Vec<(i64, String, String, i32, bool)> = sqlx::query_as(
        "SELECT r.id,r.external_id,r.name,r.position,EXISTS(SELECT 1 FROM public.space_member_roles mr
             WHERE mr.role_id=r.id AND mr.user_id=$2 AND mr.deleted_at IS NULL)
         FROM public.space_roles r WHERE r.space_id=$1 AND NOT r.everyone AND r.deleted_at IS NULL
         ORDER BY r.position DESC, r.id",
    )
    .bind(space_id)
    .bind(target)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_error)?;
    if input
        .role_ids
        .iter()
        .any(|id| !roles.iter().any(|role| &role.1 == id))
    {
        return Err(bad_request("unknown role"));
    }
    let (mut old, mut new, mut role_ids) = (Vec::new(), Vec::new(), Vec::new());
    let (mut to_add, mut to_remove) = (Vec::new(), Vec::new());
    for (id, external, role_name, position, held) in &roles {
        // Roles at or above your rank stay as they were.
        let wanted = if *position >= rank {
            *held
        } else {
            input.role_ids.contains(external)
        };
        if *held {
            old.push(role_name);
        }
        if wanted {
            new.push(role_name);
            role_ids.push(external);
        }
        if wanted && !held {
            to_add.push(*id);
        } else if *held && !wanted {
            to_remove.push(*id);
        }
    }
    if !to_add.is_empty() {
        sqlx::query(
            "INSERT INTO public.space_member_roles(space_id,user_id,role_id,granted_by)
             SELECT $1,$2,role_id,$4 FROM unnest($3::bigint[]) AS r(role_id)",
        )
        .bind(space_id)
        .bind(target)
        .bind(&to_add)
        .bind(principal.user.id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }
    if !to_remove.is_empty() {
        sqlx::query(
            "UPDATE public.space_member_roles SET deleted_at=now()
             WHERE role_id=ANY($1) AND user_id=$2 AND deleted_at IS NULL",
        )
        .bind(&to_remove)
        .bind(target)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }
    if old != new {
        audit(
            &mut tx,
            space_id,
            principal.user.id,
            "member.roles",
            (&user, &name),
            json!([change("roles", &old, &new)]),
        )
        .await?;
    }
    let role_ids = json!(role_ids);
    tx.commit().await.map_err(database_error)?;
    if old != new {
        crate::profiles::detail_changed(&state, space_id);
    }
    Ok(Json(json!({ "roleIds": role_ids })))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Overwrite {
    #[serde(rename = "type")]
    kind: String,
    id: String,
    allow: String,
    deny: String,
    name: String,
}

pub(super) async fn list_overwrites(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, channel)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let (_, channel_id) = permitted_channel(
        pool,
        &space,
        &channel,
        principal.user.id,
        permissions::VIEW_SETTINGS | permissions::MANAGE_ROLES,
    )
    .await?;
    let overwrites: Vec<Overwrite> = sqlx::query_as::<_, (String, String, i64, i64, String)>(
        "SELECT CASE WHEN o.role_id IS NULL THEN 'member' ELSE 'role' END,
                COALESCE(r.external_id,u.external_id),o.allow,o.deny,COALESCE(r.name,u.display_name)
         FROM public.channel_overwrites o
         LEFT JOIN public.space_roles r ON r.id=o.role_id AND r.deleted_at IS NULL
         LEFT JOIN public.users u ON u.id=o.user_id AND u.deleted_at IS NULL
         WHERE o.channel_id=$1 AND o.deleted_at IS NULL AND (r.id IS NOT NULL OR u.id IS NOT NULL)
         ORDER BY r.everyone IS NOT TRUE, o.role_id IS NULL, r.position DESC, lower(u.display_name), o.id",
    )
    .bind(channel_id)
    .fetch_all(pool)
    .await
    .map_err(database_error)?
    .into_iter()
    .map(|(kind, id, allow, deny, name)| Overwrite {
        kind,
        id,
        allow: allow.to_string(),
        deny: deny.to_string(),
        name,
    })
    .collect();
    Ok(Json(json!({ "overwrites": overwrites })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OverwriteInput {
    allow: String,
    deny: String,
}

pub(super) async fn put_overwrite(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, channel, kind, id)): Path<(String, String, String, String)>,
    Json(input): Json<OverwriteInput>,
) -> Result<Response, ApiError> {
    let allow = bits(&input.allow, permissions::CHANNEL_MASK)?;
    let deny = bits(&input.deny, permissions::CHANNEL_MASK)?;
    if allow & deny != 0 {
        return Err(bad_request("a bit can't be both allowed and denied"));
    }
    set_overwrite(
        &state,
        &principal,
        (&space, &channel, &kind, &id),
        allow,
        deny,
    )
    .await
}

pub(super) async fn delete_overwrite(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, channel, kind, id)): Path<(String, String, String, String)>,
) -> Result<Response, ApiError> {
    set_overwrite(&state, &principal, (&space, &channel, &kind, &id), 0, 0).await
}

type Response = (StatusCode, Json<Value>);

async fn set_overwrite(
    state: &AppState,
    principal: &Principal,
    (space, channel, kind, id): (&str, &str, &str, &str),
    allow: i64,
    deny: i64,
) -> Result<Response, ApiError> {
    let mut tx = pool(state)?.begin().await.map_err(database_error)?;
    let (space_id, held, rank) = managing(&mut tx, space, principal.user.id).await?;
    let channel_id = channel_for_update(&mut tx, space_id, channel, principal.user.id).await?;
    let channel_name: String = sqlx::query_scalar("SELECT name FROM public.channels WHERE id=$1")
        .bind(channel_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
    let (column, target, name) = match kind {
        "role" => {
            let role = role_for_update(&mut tx, space_id, id).await?;
            if !role.6 && role.4 >= rank {
                return Err(hierarchy());
            }
            ("role_id", role.0, role.2)
        }
        "member" => {
            let (user, name, target_rank): (i64, String, i32) = sqlx::query_as(
                "SELECT u.id,u.display_name,public.space_rank($1,u.id) FROM public.users u
                 JOIN public.space_members sm ON sm.user_id=u.id AND sm.space_id=$1 AND sm.deleted_at IS NULL
                 WHERE u.external_id=$2 AND u.deleted_at IS NULL",
            )
            .bind(space_id)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(database_error)?
            .ok_or_else(not_found)?;
            if user != principal.user.id && target_rank >= rank {
                return Err(hierarchy());
            }
            ("user_id", user, name)
        }
        _ => return Err(not_found()),
    };
    let old: (i64, i64) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT allow,deny FROM public.channel_overwrites WHERE channel_id=$1 AND {column}=$2 AND deleted_at IS NULL FOR UPDATE"
    )))
    .bind(channel_id)
    .bind(target)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .unwrap_or((0, 0));
    grantable((old.0 ^ allow) | (old.1 ^ deny), held)?;
    if old != (allow, deny) {
        let statement = if allow == 0 && deny == 0 {
            format!(
                "UPDATE public.channel_overwrites SET deleted_at=now(),updated_at=now() WHERE channel_id=$1 AND {column}=$2 AND deleted_at IS NULL"
            )
        } else if old == (0, 0) {
            format!(
                "INSERT INTO public.channel_overwrites(channel_id,{column},allow,deny) VALUES($1,$2,$3,$4)"
            )
        } else {
            format!(
                "UPDATE public.channel_overwrites SET allow=$3,deny=$4,updated_at=now() WHERE channel_id=$1 AND {column}=$2 AND deleted_at IS NULL"
            )
        };
        sqlx::query(sqlx::AssertSqlSafe(statement))
            .bind(channel_id)
            .bind(target)
            .bind(allow)
            .bind(deny)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
        audit_channel(
            &mut tx,
            space_id,
            channel_id,
            principal.user.id,
            "channel.overwrite",
            (channel, &format!("#{channel_name} · {name}")),
            json!([
                change("allow", old.0.to_string(), allow.to_string()),
                change("deny", old.1.to_string(), deny.to_string())
            ]),
        )
        .await?;
    }
    tx.commit().await.map_err(database_error)?;
    if old != (allow, deny) {
        crate::profiles::detail_changed(state, space_id);
    }
    if allow == 0 && deny == 0 {
        return Ok((StatusCode::NO_CONTENT, Json(Value::Null)));
    }
    Ok((
        StatusCode::OK,
        Json(json!(Overwrite {
            kind: kind.to_owned(),
            id: id.to_owned(),
            allow: allow.to_string(),
            deny: deny.to_string(),
            name,
        })),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct AuditQuery {
    before: Option<String>,
    action: Option<String>,
    actor_id: Option<String>,
    channel_id: Option<String>,
    limit: Option<i64>,
}

const AUDIT_MAX_PAGE: i64 = 100;

fn valid_action_filter(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'_')
}

pub(super) async fn audit_log(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    Query(query): Query<AuditQuery>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let (space_id, held): (i64, i64) = sqlx::query_as(
        "SELECT id, public.space_permissions(id,$2) FROM public.spaces
         WHERE external_id=$1 AND deleted_at IS NULL AND NOT demo",
    )
    .bind(&space)
    .bind(principal.user.id)
    .fetch_optional(pool)
    .await
    .map_err(database_error)?
    .filter(|(_, held)| held & permissions::VIEW_AUDIT_LOG != 0)
    .ok_or_else(not_found)?;
    let is_admin = held & permissions::ADMINISTRATOR != 0;
    let before = match query.before.as_deref() {
        Some(value) => Some(
            value
                .parse::<i64>()
                .map_err(|_| bad_request("invalid cursor"))?,
        ),
        None => None,
    };
    let page_limit = query.limit.unwrap_or(AUDIT_PAGE).clamp(1, AUDIT_MAX_PAGE);
    let action_filter = query
        .action
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(action) = action_filter
        && !valid_action_filter(action)
    {
        return Err(bad_request("invalid action filter"));
    }
    let actor_filter = query
        .actor_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let channel_filter_ext = query
        .channel_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let channel_filter_id: Option<i64> = if let Some(ext) = channel_filter_ext {
        let found: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM public.channels
             WHERE space_id=$1 AND external_id=$2 AND ($3 OR public.can_view_channel(id,$4))",
        )
        .bind(space_id)
        .bind(ext)
        .bind(is_admin)
        .bind(principal.user.id)
        .fetch_optional(pool)
        .await
        .map_err(database_error)?;
        let Some(found) = found else {
            return Ok(Json(json!({ "entries": [], "next": Value::Null })));
        };
        Some(found)
    } else {
        None
    };

    // Category shortcuts map cleanly onto dot-namespaced action prefixes;
    // any other value matches an exact action string.
    let (category, exact_action): (Option<&str>, Option<&str>) = match action_filter {
        Some(
            cat @ ("members" | "channels" | "roles" | "invites" | "emoji" | "messages" | "space"),
        ) => (Some(cat), None),
        Some(exact) => (None, Some(exact)),
        None => (None, None),
    };

    type Entry = (
        i64,
        String,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Value,
        DateTime<Utc>,
    );
    let rows: Vec<Entry> = sqlx::query_as(
        "SELECT a.id,a.action,u.external_id,u.username,u.display_name,
                a.target_id,a.target_name,c.external_id,c.name,a.changes,a.created_at
         FROM public.space_audit_log a
         JOIN public.users u ON u.id=a.actor_id
         LEFT JOIN public.channels c ON c.id=a.channel_id
            OR (a.channel_id IS NULL AND a.action LIKE 'channel.%' AND c.space_id=a.space_id AND c.external_id=a.target_id)
         WHERE a.space_id=$1
           AND ($2::bigint IS NULL OR a.id<$2)
           AND ($4 OR c.id IS NULL OR public.can_view_channel(c.id,$5))
           AND ($6::text IS NULL OR u.external_id=$6)
           AND ($7::bigint IS NULL OR c.id=$7)
           AND ($8::text IS NULL OR a.action=$8)
           AND ($9::text IS NULL
                OR ($9='members' AND a.action LIKE 'member.%')
                OR ($9='channels' AND (a.action LIKE 'channel.%' OR a.action LIKE 'category.%'))
                OR ($9='roles' AND a.action LIKE 'role.%')
                OR ($9='invites' AND (a.action LIKE 'invite.%' OR a.action LIKE 'vanity.%'))
                OR ($9='emoji' AND (a.action LIKE 'emoji.%' OR (a.action='space.update' AND a.changes @> '[{\"key\":\"emojiSharing\"}]'::jsonb)))
                OR ($9='messages' AND a.action LIKE 'channel.message.%')
                OR ($9='space' AND a.action LIKE 'space.%'))
         ORDER BY a.id DESC LIMIT $3",
    )
    .bind(space_id)
    .bind(before)
    .bind(page_limit)
    .bind(is_admin)
    .bind(principal.user.id)
    .bind(actor_filter)
    .bind(channel_filter_id)
    .bind(exact_action)
    .bind(category)
    .fetch_all(pool)
    .await
    .map_err(database_error)?;
    let next = (rows.len() as i64 == page_limit)
        .then(|| rows.last().map(|row| row.0.to_string()))
        .flatten();
    let entries: Vec<Value> = rows
        .into_iter()
        .map(
            |(
                id,
                action,
                actor,
                username,
                display_name,
                target_id,
                target_name,
                channel_id,
                channel_name,
                changes,
                created_at,
            )| {
                let mut entry = json!({
                    "id": id.to_string(),
                    "action": action,
                    "actor": {"id": actor, "username": username, "displayName": display_name},
                    "targetId": target_id,
                    "targetName": target_name,
                    "changes": changes,
                    "createdAt": created_at,
                });
                if let Some(channel_id) = channel_id {
                    entry["channelId"] = json!(channel_id);
                }
                if let Some(channel_name) = channel_name {
                    entry["channelName"] = json!(channel_name);
                }
                entry
            },
        )
        .collect();
    Ok(Json(json!({ "entries": entries, "next": next })))
}
