//! Shareable invite links, modeled on Discord invites. Owners create a code
//! with an optional expiry, use cap and landing channel; anyone holding a live
//! code can preview the space and join it. Codes are random and unguessable,
//! so the public preview reveals only what the owner chose to share. A space
//! may also choose one vanity link (`/invite/<name>`) that never expires; a
//! name it has used stays reserved for it, so it never moves to another space.
use super::*;
use axum::{extract::Query, http::HeaderMap};
use chrono::{DateTime, Utc};

const CODE_LENGTH: usize = 10;
const DEFAULT_MAX_AGE: i64 = 30 * 24 * 60 * 60;
const DEFAULT_MAX_USES: i32 = 100;
/// Expiry from one minute to a year, in seconds; `None` never expires.
pub(crate) const MAX_AGE: std::ops::RangeInclusive<i64> = 60..=31_536_000;
/// Spaces have no member cap, so this bound is a practical one.
pub(crate) const MAX_USES: std::ops::RangeInclusive<i32> = 1..=10_000;
pub(crate) const ACTIVE_LINKS_PER_SPACE: i64 = 100;
const LIVE: &str = "l.revoked_at IS NULL AND (l.expires_at IS NULL OR l.expires_at > now())
     AND (l.max_uses IS NULL OR l.uses < l.max_uses)";

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct PrepareInput {
    pub(super) channel_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct LinkInput {
    #[serde(default)]
    channel_id: Option<String>,
    /// Seconds until expiry; omitted or null never expires.
    #[serde(default)]
    max_age: Option<i64>,
    /// Omitted or null allows unlimited joins.
    #[serde(default)]
    max_uses: Option<i32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LinkChannel {
    id: String,
    name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Person {
    username: String,
    display_name: String,
    admin: bool,
    avatar_id: i16,
    #[serde(skip_serializing_if = "Option::is_none")]
    avatar_asset: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct InviteLink {
    code: String,
    channel: Option<LinkChannel>,
    created_by: Person,
    uses: i32,
    max_uses: Option<i32>,
    expires_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

type LinkRow = (
    String,
    Option<String>,
    Option<String>,
    String,
    String,
    i16,
    Option<String>,
    bool,
    i32,
    Option<i32>,
    Option<DateTime<Utc>>,
    DateTime<Utc>,
);

fn link(
    (
        code,
        channel_id,
        channel_name,
        username,
        display_name,
        avatar_id,
        avatar_asset,
        admin,
        uses,
        max_uses,
        expires_at,
        created_at,
    ): LinkRow,
) -> InviteLink {
    InviteLink {
        code,
        channel: channel_id
            .zip(channel_name)
            .map(|(id, name)| LinkChannel { id, name }),
        created_by: Person {
            username,
            display_name,
            avatar_id,
            avatar_asset,
            admin,
        },
        uses,
        max_uses,
        expires_at,
        created_at,
    }
}

// Landing channels are shown only while still public; otherwise joins use the
// starter channel, so a link never reveals a private channel's name.
const LINK_SELECT: &str =
    "SELECT l.code,c.external_id,c.name,u.username,u.display_name,u.avatar_id,u.avatar_asset,
        EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=u.id AND f.deleted_at IS NULL),
        l.uses,l.max_uses,l.expires_at,l.created_at
     FROM public.space_invite_links l JOIN public.users u ON u.id=l.created_by
     LEFT JOIN public.channels c ON c.id=l.channel_id AND c.deleted_at IS NULL AND NOT c.private";

pub(super) fn valid_code(code: &str) -> bool {
    code.len() == CODE_LENGTH && code.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// Vanity names: 3 to 32 lowercase letters, digits and hyphens that start and
/// end with a letter or digit. Ten letters and digits read as a generated
/// code, so a ten-character name needs a hyphen.
pub(super) fn valid_vanity(code: &str) -> bool {
    (3..=32).contains(&code.len())
        && code
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !code.starts_with('-')
        && !code.ends_with('-')
        && !valid_code(code)
}

/// The stored code a link names: a generated code exactly, or a vanity name
/// in any letter case.
pub(super) fn link_code(code: &str) -> Option<String> {
    if valid_code(code) {
        return Some(code.to_owned());
    }
    let code = code.to_ascii_lowercase();
    valid_vanity(&code).then_some(code)
}

/// Names that would read as Caper itself speaking, plus `open`, the desktop
/// apps' word for a launch without a link (`apps/native/client/src/app_link.rs`).
const RESERVED_VANITY: &[&str] = &[
    "admin",
    "administrator",
    "api",
    "app",
    "caper",
    "caper-chat",
    "caperchat",
    "help",
    "invite",
    "invites",
    "login",
    "moderator",
    "moderators",
    "official",
    "open",
    "security",
    "settings",
    "staff",
    "support",
    "team",
    "trust-and-safety",
];
/// Each name a space ever used stays reserved for it, so this caps how many
/// names one space can hold. Switching back to an earlier name is free.
pub(crate) const VANITY_NAMES_PER_SPACE: i64 = 5;

fn validate(input: &LinkInput) -> Result<(), ApiError> {
    if input.max_age.is_some_and(|age| !MAX_AGE.contains(&age)) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "invalid maxAge"));
    }
    if input.max_uses.is_some_and(|uses| !MAX_USES.contains(&uses)) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "invalid maxUses"));
    }
    Ok(())
}

pub(super) async fn list_links(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let id = permitted_space(
        pool,
        &space,
        principal.user.id,
        permissions::VIEW_SETTINGS | permissions::CREATE_INVITES | permissions::MANAGE_INVITES,
    )
    .await?;
    let links: Vec<InviteLink> = sqlx::query_as::<_, LinkRow>(sqlx::AssertSqlSafe(format!(
        "{LINK_SELECT} WHERE l.space_id=$1 AND NOT l.vanity AND {LIVE} ORDER BY l.created_at DESC,l.id DESC"
    )))
    .bind(id)
    .fetch_all(pool)
    .await
    .map_err(database_error)?
    .into_iter()
    .map(link)
    .collect();
    Ok(Json(json!({"links":links})))
}

/// Preparing an invitation is idempotent across tabs and devices. The space
/// lock serializes this with creation, revocation and joins; reopening never
/// extends expiry or resets uses. Existing custom links are left alone.
pub(super) async fn default_link(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    Query(input): Query<PrepareInput>,
) -> Result<Json<InviteLink>, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::CREATE_INVITES,
    )
    .await?;
    let channel_id = match input.channel_id.as_deref() {
        Some(channel) => Some(selected_channel(&mut tx, space_id, channel).await?),
        None => landing_channel(&mut tx, space_id, None).await?,
    };
    let existing = sqlx::query_as::<_, LinkRow>(sqlx::AssertSqlSafe(format!(
        "{LINK_SELECT} WHERE l.space_id=$1 AND {LIVE}
         AND l.id=(SELECT newest.id FROM public.space_invite_links newest
             WHERE newest.space_id=$1 AND newest.channel_id IS NOT DISTINCT FROM $4 AND newest.max_uses=$2
             AND newest.expires_at=newest.created_at+make_interval(secs=>$3::double precision)
             ORDER BY newest.id DESC LIMIT 1)"
    )))
    .bind(space_id)
    .bind(DEFAULT_MAX_USES)
    .bind(DEFAULT_MAX_AGE as f64)
    .bind(channel_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    let result = match existing {
        Some(row) => link(row),
        None => {
            // Never resurface an older link after the latest one stops working.
            // Reusing a link doesn't consume the owner's creation budget.
            invite_rate_limit(&mut *tx, principal.user.id).await?;
            insert_link(
                &mut tx,
                space_id,
                principal.user.id,
                channel_id,
                &LinkInput {
                    channel_id: None,
                    max_age: Some(DEFAULT_MAX_AGE),
                    max_uses: Some(DEFAULT_MAX_USES),
                },
            )
            .await?
        }
    };
    tx.commit().await.map_err(database_error)?;
    Ok(Json(result))
}

/// Replace exactly the displayed code, never other links or memberships. Both
/// changes commit together, so a failed insert leaves the old link usable. A
/// second regeneration of the same code fails instead of minting another link.
pub(super) async fn regenerate_link(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, code)): Path<(String, String)>,
) -> Result<(StatusCode, Json<InviteLink>), ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_INVITES,
    )
    .await?;
    let previous: Option<(Option<i64>,)> = sqlx::query_as(
        "UPDATE public.space_invite_links SET revoked_at=now()
         WHERE space_id=$1 AND code=$2 AND NOT vanity AND revoked_at IS NULL RETURNING channel_id",
    )
    .bind(space_id)
    .bind(&code)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    let (previous_channel,) = previous.ok_or_else(not_found)?;
    let channel_id = landing_channel(&mut tx, space_id, previous_channel).await?;
    invite_rate_limit(&mut *tx, principal.user.id).await?;
    let created = insert_link(
        &mut tx,
        space_id,
        principal.user.id,
        channel_id,
        &LinkInput {
            channel_id: None,
            max_age: Some(DEFAULT_MAX_AGE),
            max_uses: Some(DEFAULT_MAX_USES),
        },
    )
    .await?;
    super::roles::audit(
        &mut tx,
        space_id,
        principal.user.id,
        "invite.regenerate",
        (&created.code, &created.code),
        json!([{"key":"code","old":code,"new":created.code}]),
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub(super) async fn create_link(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    Json(input): Json<LinkInput>,
) -> Result<(StatusCode, Json<InviteLink>), ApiError> {
    validate(&input)?;
    let pool = pool(&state)?;
    permitted_space(pool, &space, principal.user.id, permissions::CREATE_INVITES).await?;
    // Share the owner's invitation budget so links cannot be minted in bulk.
    invite_rate_limit(pool, principal.user.id).await?;
    let mut tx = pool.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::CREATE_INVITES,
    )
    .await?;
    let channel_id = match &input.channel_id {
        None => None,
        Some(channel) => Some(selected_channel(&mut tx, space_id, channel).await?),
    };
    let created = insert_link(&mut tx, space_id, principal.user.id, channel_id, &input).await?;
    let mut changes = Vec::new();
    if let Some(max_uses) = created.max_uses {
        changes.push(json!({"key":"maxUses","old":null,"new":max_uses}));
    }
    if let Some(expires_at) = created.expires_at {
        changes.push(json!({"key":"expiresAt","old":null,"new":expires_at}));
    }
    if let Some(channel) = &created.channel {
        changes.push(json!({"key":"channel","old":null,"new":format!("#{}", channel.name)}));
    }
    super::roles::audit(
        &mut tx,
        space_id,
        principal.user.id,
        "invite.create",
        (&created.code, &created.code),
        Value::Array(changes),
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(created)))
}

async fn selected_channel(
    tx: &mut Transaction<'_, Postgres>,
    space_id: i64,
    channel: &str,
) -> Result<i64, ApiError> {
    let (id, private): (i64, bool) = sqlx::query_as("SELECT id,private FROM public.channels WHERE external_id=$1 AND space_id=$2 AND deleted_at IS NULL")
        .bind(channel).bind(space_id).fetch_optional(&mut **tx).await.map_err(database_error)?.ok_or_else(not_found)?;
    if private {
        return Err(conflict("invite links cannot target private channels"));
    }
    Ok(id)
}

/// Keep a valid selected destination, otherwise use the oldest public channel.
async fn landing_channel(
    tx: &mut Transaction<'_, Postgres>,
    space_id: i64,
    preferred: Option<i64>,
) -> Result<Option<i64>, ApiError> {
    sqlx::query_scalar("SELECT id FROM public.channels WHERE space_id=$1 AND NOT private AND deleted_at IS NULL ORDER BY (id IS NOT DISTINCT FROM $2) DESC,id LIMIT 1")
        .bind(space_id).bind(preferred).fetch_optional(&mut **tx).await.map_err(database_error)
}

/// Like [`landing_channel`], restricted to channels `user` can view once they belong to the space.
async fn visible_landing_channel(
    tx: &mut Transaction<'_, Postgres>,
    space_id: i64,
    preferred: Option<i64>,
    user: i64,
) -> Result<Option<i64>, ApiError> {
    sqlx::query_scalar("SELECT id FROM public.channels WHERE space_id=$1 AND NOT private AND deleted_at IS NULL AND public.can_view_channel(id,$3) ORDER BY (id IS NOT DISTINCT FROM $2) DESC,(name='general') DESC,id LIMIT 1")
        .bind(space_id).bind(preferred).bind(user).fetch_optional(&mut **tx).await.map_err(database_error)
}

async fn insert_link(
    tx: &mut Transaction<'_, Postgres>,
    space_id: i64,
    user: i64,
    channel_id: Option<i64>,
    input: &LinkInput,
) -> Result<InviteLink, ApiError> {
    let active: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM public.space_invite_links l WHERE l.space_id=$1 AND NOT l.vanity AND {LIVE}"
    )))
    .bind(space_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(database_error)?;
    if active >= ACTIVE_LINKS_PER_SPACE {
        return Err(conflict("invite link limit reached"));
    }
    let code = random_id(CODE_LENGTH);
    sqlx::query(
        "INSERT INTO public.space_invite_links(code,space_id,channel_id,created_by,max_uses,expires_at)
         VALUES($1,$2,$3,$4,$5,now()+make_interval(secs=>$6::double precision))",
    )
    .bind(&code)
    .bind(space_id)
    .bind(channel_id)
    .bind(user)
    .bind(input.max_uses)
    .bind(input.max_age.map(|age| age as f64))
    .execute(&mut **tx)
    .await
    .map_err(|error| constraint_or_database(error, "invite link code collision; try again"))?;
    let created = sqlx::query_as::<_, LinkRow>(sqlx::AssertSqlSafe(format!(
        "{LINK_SELECT} WHERE l.code=$1"
    )))
    .bind(&code)
    .fetch_one(&mut **tx)
    .await
    .map_err(database_error)?;
    Ok(link(created))
}

pub(super) async fn revoke_link(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, code)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_INVITES,
    )
    .await?;
    let changed = sqlx::query(
        "UPDATE public.space_invite_links SET revoked_at=now()
         WHERE space_id=$1 AND code=$2 AND NOT vanity AND revoked_at IS NULL",
    )
    .bind(id)
    .bind(&code)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    if changed.rows_affected() != 1 {
        return Err(not_found());
    }
    super::roles::audit(
        &mut tx,
        id,
        principal.user.id,
        "invite.revoke",
        (&code, &code),
        json!([]),
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

type PreviewRow = (
    String,
    Option<String>,
    bool,
    Option<String>,
    String,
    String,
    i16,
    Option<String>,
    bool,
    i64,
    Option<DateTime<Utc>>,
    bool,
);

/// Public preview, with the viewer's membership when a valid session is sent.
/// Existing members can also open exhausted/expired links, just like `accept`.
pub(crate) async fn preview(
    State(state): State<AppState>,
    Path(code): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let code = link_code(&code).ok_or_else(invalid_link)?;
    let user = match crate::account_token(&headers) {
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
    let row: Option<PreviewRow> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT s.name,s.icon_asset,s.official,c.name,u.username,u.display_name,u.avatar_id,u.avatar_asset,
                EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=u.id AND f.deleted_at IS NULL),
                (SELECT count(*) FROM public.space_members sm JOIN public.users mu ON mu.id=sm.user_id
                 WHERE sm.space_id=s.id AND sm.deleted_at IS NULL AND mu.deleted_at IS NULL),
                l.expires_at,sm.user_id IS NOT NULL
             FROM public.space_invite_links l JOIN public.spaces s ON s.id=l.space_id
             JOIN public.users u ON u.id=l.created_by
             LEFT JOIN public.channels c ON c.id=l.channel_id AND c.deleted_at IS NULL AND NOT c.private
             LEFT JOIN public.space_members sm ON sm.space_id=s.id AND sm.user_id=$2 AND sm.deleted_at IS NULL
             WHERE l.code=$1 AND s.deleted_at IS NULL AND NOT s.demo AND (({LIVE}) OR sm.user_id IS NOT NULL)"
        )))
        .bind(&code)
        .bind(user)
        .fetch_optional(pool(&state)?)
        .await
        .map_err(database_error)?;
    let (
        space,
        icon_asset,
        official,
        channel,
        username,
        display_name,
        avatar_id,
        avatar_asset,
        admin,
        members,
        expires_at,
        already_member,
    ) = row.ok_or_else(invalid_link)?;
    let mut space = json!({"name": space});
    if let Some(icon) = icon_asset {
        space["iconAsset"] = json!(icon);
    }
    if official {
        space["official"] = json!(true);
    }
    Ok(Json(json!({
        "code": code,
        "space": space,
        "channel": channel.map(|name| json!({"name": name})),
        "inviter": Person { username, display_name, avatar_id, avatar_asset, admin },
        "memberCount": members,
        "expiresAt": expires_at,
        "alreadyMember": already_member,
    })))
}

fn invalid_link() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "invite link is invalid or has expired",
    )
}

/// Joins the space behind a live link. Members who already belong get the same
/// response without consuming a use, so links double as space shortcuts.
pub(crate) async fn accept(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(code): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let code = link_code(&code).ok_or_else(invalid_link)?;
    let user = principal.user.id;
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    // Space first, matching the space -> recipient lock order used by
    // invitation and removal paths; then the link row for its use counter.
    let (space_id, space, name, owner_id, owner, icon_asset, official): (
        i64,
        String,
        String,
        String,
        i64,
        Option<String>,
        bool,
    ) = sqlx::query_as(
            "SELECT s.id,s.external_id,s.name,o.external_id,s.owner_id,s.icon_asset,s.official FROM public.spaces s
         JOIN public.users o ON o.id=s.owner_id
         WHERE s.id=(SELECT space_id FROM public.space_invite_links WHERE code=$1)
           AND s.deleted_at IS NULL AND NOT s.demo FOR UPDATE OF s",
        )
        .bind(&code)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?
        .ok_or_else(invalid_link)?;
    let live: Option<(i64, Option<i64>, bool, bool)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT l.id,c.id,{LIVE},l.vanity FROM public.space_invite_links l
         LEFT JOIN public.channels c ON c.id=l.channel_id AND c.deleted_at IS NULL AND NOT c.private
         WHERE l.code=$1 FOR UPDATE OF l"
        )))
        .bind(&code)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?;
    let (link_id, landing, live, is_vanity) = live.ok_or_else(invalid_link)?;
    let member: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM public.space_members WHERE space_id=$1 AND user_id=$2 AND deleted_at IS NULL)")
        .bind(space_id).bind(user).fetch_one(&mut *tx).await.map_err(database_error)?;
    if !member {
        if !live {
            return Err(invalid_link());
        }
        // An owner removal holds until a new invitation is accepted. A live
        // re-invitation may be fulfilled here instead; one that was cancelled,
        // declined or expired leaves the removal in force. `status='removed'`
        // also covers rows written by code that predates `removed_at`.
        let removed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM public.space_invitations WHERE space_id=$1 AND user_id=$2
            AND (status='removed' OR (removed_at IS NOT NULL AND NOT (status='pending' AND updated_at > now()-interval '7 days'))))")
            .bind(space_id).bind(user).fetch_one(&mut *tx).await.map_err(database_error)?;
        // An owner who blocked this account has excluded them as surely as a
        // removal; answer identically so neither is confirmed to the joiner.
        let blocked: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM public.user_blocks WHERE blocker_id=$1 AND blocked_id=$2 AND deleted_at IS NULL)")
            .bind(owner).bind(user).fetch_one(&mut *tx).await.map_err(database_error)?;
        if removed || blocked {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "you can't join this space with a link; ask the owner to invite you",
            ));
        }
        refuse_review_account(&mut tx, user).await?;
        lock_onboarded_user(&mut tx, user).await?;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM public.space_members sm JOIN public.spaces s ON s.id=sm.space_id WHERE sm.user_id=$1 AND sm.deleted_at IS NULL AND s.deleted_at IS NULL")
            .bind(user).fetch_one(&mut *tx).await.map_err(database_error)?;
        if count >= state.config.space_limits.total_spaces {
            return Err(conflict("membership limit reached"));
        }
        sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
            .bind(space_id)
            .bind(user)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
        sqlx::query("UPDATE public.space_invite_links SET uses=uses+1 WHERE id=$1")
            .bind(link_id)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
        sqlx::query("INSERT INTO public.space_invite_link_uses(link_id,user_id) VALUES($1,$2)")
            .bind(link_id)
            .bind(user)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
        // A pending username invitation is fulfilled by joining.
        sqlx::query("UPDATE public.space_invitations SET status='accepted',updated_at=now(),removed_at=NULL WHERE space_id=$1 AND user_id=$2 AND status='pending'")
            .bind(space_id).bind(user).execute(&mut *tx).await.map_err(database_error)?;
        let joiner_name = principal
            .user
            .display_name
            .as_deref()
            .or(principal.user.username.as_deref())
            .unwrap_or(&principal.user.external_id);
        let via = if is_vanity { "vanity" } else { "invite" };
        super::roles::audit(
            &mut tx,
            space_id,
            user,
            "member.join",
            (&principal.user.external_id, joiner_name),
            json!([
                {"key":"via","old":null,"new":via},
                {"key":"code","old":null,"new":code}
            ]),
        )
        .await?;
    }
    if !member {
        super::official::quiet(&mut tx, space_id, user).await?;
    }
    let announced = !member && crate::chat::announce_join(&mut tx, space_id, user).await?;
    let channel_id = visible_landing_channel(&mut tx, space_id, landing, user).await?;
    if let Some(channel) = channel_id {
        sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2) ON CONFLICT DO NOTHING")
            .bind(channel).bind(user).execute(&mut *tx).await.map_err(database_error)?;
    }
    let channel: Option<String> = match channel_id {
        Some(id) => Some(
            sqlx::query_scalar("SELECT external_id FROM public.channels WHERE id=$1")
                .bind(id)
                .fetch_one(&mut *tx)
                .await
                .map_err(database_error)?,
        ),
        None => None,
    };
    let held = held_permissions(&mut tx, space_id, user).await?;
    tx.commit().await.map_err(database_error)?;
    crate::chat::wake(&state, announced);
    if !member {
        crate::profiles::detail_changed(&state, space_id);
    }
    Ok(Json(json!({
        "space": Space { id: space, name, owner_id, icon_asset, official, permissions: Some(held.to_string()) },
        "channelId": channel,
        "joined": !member,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct VanityInput {
    pub(super) code: String,
}

/// The owner's live vanity code, `{"code": null}` without one.
pub(super) async fn vanity_link(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let space_id = permitted_space(
        pool,
        &space,
        principal.user.id,
        permissions::VIEW_SETTINGS | permissions::MANAGE_INVITES,
    )
    .await?;
    let code = live_vanity(pool, space_id).await?;
    Ok(Json(json!({ "code": code })))
}

async fn live_vanity<'a>(
    executor: impl sqlx::Executor<'a, Database = Postgres>,
    space_id: i64,
) -> Result<Option<String>, ApiError> {
    sqlx::query_scalar(
        "SELECT code FROM public.space_invite_links WHERE space_id=$1 AND vanity AND revoked_at IS NULL",
    )
    .bind(space_id)
    .fetch_optional(executor)
    .await
    .map_err(database_error)
}

/// Claims `code` as the space's vanity link, replacing its current one. The
/// replaced name stays reserved for this space. A name another space ever
/// used is taken for good, so a shared link never changes spaces.
pub(super) async fn set_vanity_link(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    Json(input): Json<VanityInput>,
) -> Result<Json<Value>, ApiError> {
    let code = input.code.trim().to_ascii_lowercase();
    if !valid_vanity(&code) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid vanity link",
        ));
    }
    if RESERVED_VANITY.contains(&code.as_str()) {
        return Err(conflict("vanity link is taken"));
    }
    let pool = pool(&state)?;
    let space_id =
        permitted_space(pool, &space, principal.user.id, permissions::MANAGE_INVITES).await?;
    if live_vanity(pool, space_id).await?.as_deref() == Some(code.as_str()) {
        return Ok(Json(json!({ "code": code })));
    }
    // Shares the owner's invitation budget, so names can't be probed or
    // claimed in bulk. Run outside `tx` so taken-name conflicts do not roll
    // back the counter.
    invite_rate_limit(pool, principal.user.id).await?;
    let mut tx = pool.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_INVITES,
    )
    .await?;
    let old_vanity = live_vanity(&mut *tx, space_id).await?;
    if old_vanity.as_deref() == Some(code.as_str()) {
        tx.commit().await.map_err(database_error)?;
        return Ok(Json(json!({ "code": code })));
    }
    let holder: Option<(i64, bool)> =
        sqlx::query_as("SELECT space_id,vanity FROM public.space_invite_links WHERE code=$1")
            .bind(&code)
            .fetch_optional(&mut *tx)
            .await
            .map_err(database_error)?;
    match holder {
        Some((holder, true)) if holder == space_id => {}
        Some(_) => return Err(conflict("vanity link is taken")),
        None => {
            let held: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM public.space_invite_links WHERE space_id=$1 AND vanity",
            )
            .bind(space_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(database_error)?;
            if held >= VANITY_NAMES_PER_SPACE {
                return Err(conflict("vanity link limit reached"));
            }
        }
    }
    sqlx::query(
        "UPDATE public.space_invite_links SET revoked_at=now()
         WHERE space_id=$1 AND vanity AND revoked_at IS NULL",
    )
    .bind(space_id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    if holder.is_some() {
        sqlx::query("UPDATE public.space_invite_links SET revoked_at=NULL WHERE code=$1")
            .bind(&code)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
    } else {
        sqlx::query(
            "INSERT INTO public.space_invite_links(code,space_id,created_by,vanity) VALUES($1,$2,$3,true)",
        )
        .bind(&code)
        .bind(space_id)
        .bind(principal.user.id)
        .execute(&mut *tx)
        .await
        .map_err(|error| constraint_or_database(error, "vanity link is taken"))?;
    }
    super::roles::audit(
        &mut tx,
        space_id,
        principal.user.id,
        "vanity.set",
        (&space, &code),
        json!([{"key":"vanity","old":old_vanity,"new":code}]),
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    Ok(Json(json!({ "code": code })))
}

/// Turns the vanity link off. The name stays reserved for this space.
pub(super) async fn remove_vanity_link(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_INVITES,
    )
    .await?;
    let removed: Option<String> = sqlx::query_scalar(
        "UPDATE public.space_invite_links SET revoked_at=now()
         WHERE space_id=$1 AND vanity AND revoked_at IS NULL RETURNING code",
    )
    .bind(space_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    if let Some(old) = removed {
        super::roles::audit(
            &mut tx,
            space_id,
            principal.user.id,
            "vanity.remove",
            (&space, &old),
            json!([{"key":"vanity","old":old,"new":null}]),
        )
        .await?;
    }
    tx.commit().await.map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}
