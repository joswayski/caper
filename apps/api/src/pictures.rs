//! Custom profile pictures and space icons. They upload through the assets
//! flow with a `purpose`, are verified like attachments plus their real pixel
//! size, and completing one applies it. Responses and socket frames carry only
//! the asset ID (`avatarAsset`, `iconAsset`); URLs are signed as they leave,
//! exactly like attachment URLs. Replaced and removed pictures keep their rows
//! and objects, outside the file storage quota.
use crate::{
    ApiError, AppState,
    assets::{CdnSigner, original_key},
    auth::Principal,
};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use serde_json::{Value, json};
use sqlx::PgPool;

/// Still pictures and space icons share the 5 MiB limit with animated ones.
/// Clients still re-encode everyday photos to a square 512 px WebP, while
/// larger lossless PNGs or direct uploads up to 5 MiB are also accepted.
pub(crate) const STILL_MAX_BYTES: i64 = 5 * 1024 * 1024;
/// GIFs and animated WebP/PNG upload unchanged so they keep their animation.
pub(crate) const ANIMATED_MAX_BYTES: i64 = 5 * 1024 * 1024;
pub(crate) const MAX_DIMENSION: u32 = 1024;
/// Picture uploads (profile and space icons together) per person per day.
pub(crate) const PER_DAY: i64 = 50;
/// Enough of a file to reach a JPEG frame header behind EXIF and ICC segments.
pub(crate) const HEAD_BYTES: u64 = 64 * 1024;
/// Picture IDs are longer than attachment IDs (16), so a stray `avatarAsset`
/// in a payload can never be signed into access to someone's attachment.
pub(crate) const ID_LENGTH: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    Attachment,
    Avatar,
    SpaceIcon,
    /// A space's custom emoji (see `emojis.rs`): uploaded, then named.
    Emoji,
}

impl Purpose {
    pub(crate) fn parse(value: Option<&str>) -> Result<Self, ApiError> {
        match value {
            None | Some("attachment") => Ok(Self::Attachment),
            Some("avatar") => Ok(Self::Avatar),
            Some("spaceIcon") => Ok(Self::SpaceIcon),
            Some("emoji") => Ok(Self::Emoji),
            Some(_) => Err(ApiError::new(StatusCode::BAD_REQUEST, "invalid purpose")),
        }
    }

    pub(crate) fn from_column(value: &str) -> Self {
        match value {
            "avatar" => Self::Avatar,
            "space_icon" => Self::SpaceIcon,
            "emoji" => Self::Emoji,
            _ => Self::Attachment,
        }
    }

    pub(crate) fn column(self) -> &'static str {
        match self {
            Self::Attachment => "attachment",
            Self::Avatar => "avatar",
            Self::SpaceIcon => "space_icon",
            Self::Emoji => "emoji",
        }
    }

    pub(crate) fn is_picture(self) -> bool {
        self != Self::Attachment
    }
}

/// Formats every client can show, still or animated. AVIF and HEIC are left
/// out: clients re-encode stills to WebP/PNG/JPEG first.
pub(crate) fn allowed_type(content_type: &str) -> bool {
    matches!(
        content_type,
        "image/png" | "image/jpeg" | "image/webp" | "image/gif"
    )
}

/// The reservation limit for a picture (profile picture or space icon).
pub(crate) fn max_bytes(content_type: &str) -> i64 {
    if matches!(content_type, "image/gif" | "image/webp" | "image/png") {
        ANIMATED_MAX_BYTES
    } else {
        STILL_MAX_BYTES
    }
}

/// Validates a picture reservation before anything is stored.
pub(crate) fn check_reservation(
    purpose: Purpose,
    content_type: &str,
    byte_size: i64,
    width: Option<i32>,
    height: Option<i32>,
) -> Result<(), ApiError> {
    if !allowed_type(content_type) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "pictures must be PNG, JPEG, WebP or GIF",
        )
        .with_code("picture_type"));
    }
    let edge = max_edge(purpose);
    let fits = |side: Option<i32>| {
        side.and_then(|side| u32::try_from(side).ok())
            .is_some_and(|side| (1..=edge).contains(&side))
    };
    if !fits(width) || !fits(height) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid media dimensions",
        ));
    }
    let limit = if purpose == Purpose::Emoji {
        crate::emojis::MAX_BYTES
    } else {
        max_bytes(content_type)
    };
    if byte_size > limit {
        return Err(
            ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "picture is too large")
                .with_code("picture_too_large"),
        );
    }
    Ok(())
}

pub(crate) fn rejected() -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "that picture could not be used",
    )
    .with_code("picture_invalid")
}

/// Pixel size read from a picture's leading bytes, never from client metadata.
pub(crate) fn dimensions(content_type: &str, bytes: &[u8]) -> Option<(u32, u32)> {
    let u16_le = |at: usize| {
        bytes
            .get(at..at + 2)
            .map(|b| u32::from(u16::from_le_bytes([b[0], b[1]])))
    };
    let u16_be = |at: usize| {
        bytes
            .get(at..at + 2)
            .map(|b| u32::from(u16::from_be_bytes([b[0], b[1]])))
    };
    let u24_le = |at: usize| {
        bytes
            .get(at..at + 3)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], 0]))
    };
    let at = |offset: usize, magic: &[u8]| bytes.get(offset..offset + magic.len()) == Some(magic);
    match content_type {
        // Logical screen descriptor; frames are drawn within it.
        "image/gif" if at(0, b"GIF87a") || at(0, b"GIF89a") => Some((u16_le(6)?, u16_le(8)?)),
        "image/png" if at(0, b"\x89PNG\r\n\x1a\n") && at(12, b"IHDR") => {
            let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
            let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
            Some((width, height))
        }
        "image/webp" if at(0, b"RIFF") && at(8, b"WEBP") => {
            if at(12, b"VP8X") {
                Some((u24_le(24)? + 1, u24_le(27)? + 1))
            } else if at(12, b"VP8L") && bytes.get(20) == Some(&0x2f) {
                let bits = u32::from_le_bytes(bytes.get(21..25)?.try_into().ok()?);
                Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
            } else if at(12, b"VP8 ") && at(23, b"\x9d\x01\x2a") {
                Some((u16_le(26)? & 0x3fff, u16_le(28)? & 0x3fff))
            } else {
                None
            }
        }
        "image/jpeg" if at(0, b"\xff\xd8") => {
            let mut offset = 2;
            loop {
                // Markers may be preceded by any number of fill bytes.
                while bytes.get(offset) == Some(&0xff) && bytes.get(offset + 1) == Some(&0xff) {
                    offset += 1;
                }
                if *bytes.get(offset)? != 0xff {
                    return None;
                }
                let marker = *bytes.get(offset + 1)?;
                match marker {
                    // Start of frame, except DHT (C4), JPG (C8) and DAC (CC).
                    0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                        return Some((u16_be(offset + 7)?, u16_be(offset + 5)?));
                    }
                    // Start of scan or end of image before any frame header.
                    0xd9 | 0xda => return None,
                    0x01 | 0xd0..=0xd7 => offset += 2,
                    _ => offset += 2 + usize::try_from(u16_be(offset + 2)?).ok()?,
                }
            }
        }
        _ => None,
    }
}

/// The largest width or height a picture of this purpose may have.
fn max_edge(purpose: Purpose) -> u32 {
    if purpose == Purpose::Emoji {
        crate::emojis::MAX_EDGE
    } else {
        MAX_DIMENSION
    }
}

/// Whether stored picture bytes have an acceptable real size.
pub(crate) fn fits(purpose: Purpose, content_type: &str, head: &[u8]) -> bool {
    let edge = max_edge(purpose);
    dimensions(content_type, head)
        .is_some_and(|(width, height)| (1..=edge).contains(&width) && (1..=edge).contains(&height))
}

/// An animated WebP (the extended header's animation flag) or APNG (an
/// `acTL` chunk before the first `IDAT`), from a picture's leading bytes.
pub(crate) fn animated(content_type: &str, head: &[u8]) -> bool {
    match content_type {
        "image/webp" => {
            head.get(12..16) == Some(b"VP8X") && head.get(20).is_some_and(|f| f & 0x02 != 0)
        }
        "image/png" => {
            let mut at = 8;
            while let Some(chunk) = head.get(at..at + 8) {
                match &chunk[4..] {
                    b"acTL" => return true,
                    b"IDAT" | b"IEND" => return false,
                    _ => {}
                }
                let length = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                at = at.saturating_add(12).saturating_add(length as usize);
            }
            false
        }
        _ => false,
    }
}

/// Whether stored picture bytes, `size` in all, may be used: within 1024 px,
/// and within 5 MiB for profile pictures and space icons. Emoji have one
/// smaller limit for both.
pub(crate) fn accepts(purpose: Purpose, content_type: &str, head: &[u8], size: i64) -> bool {
    let limit = if purpose == Purpose::Emoji {
        crate::emojis::MAX_BYTES
    } else if content_type == "image/gif" || animated(content_type, head) {
        ANIMATED_MAX_BYTES
    } else {
        STILL_MAX_BYTES
    };
    fits(purpose, content_type, head) && size <= limit
}

/// What completing a picture did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Applied,
    /// A picture reserved after this one already completed, so this one is
    /// kept like a replaced picture without undoing the newer choice.
    Superseded,
    /// The space is no longer the uploader's (or their account is gone), so
    /// the caller discards the upload.
    Gone,
}

/// Applies a just-completed picture unless a newer one already was.
pub(crate) async fn apply(
    tx: &mut sqlx::PgConnection,
    purpose: Purpose,
    asset: &str,
    owner: i64,
    space: Option<i64>,
) -> Result<Outcome, sqlx::Error> {
    // Lock the account or space first: concurrent completions then check for a
    // newer picture one after another, each seeing the other's committed row.
    let locked = match (purpose, space) {
        (Purpose::Avatar, _) => {
            sqlx::query("SELECT 1 FROM public.users WHERE id=$1 AND deleted_at IS NULL FOR UPDATE")
                .bind(owner)
                .fetch_optional(&mut *tx)
                .await?
        }
        (Purpose::SpaceIcon, Some(space)) => {
            let locked = sqlx::query(
                "SELECT 1 FROM public.spaces WHERE id=$1 AND deleted_at IS NULL AND NOT demo FOR UPDATE",
            )
            .bind(space)
            .fetch_optional(&mut *tx)
            .await?;
            // Read permissions after the lock, as every space writer does.
            let permitted: bool =
                sqlx::query_scalar("SELECT public.space_permissions($1,$2)&$3<>0")
                    .bind(space)
                    .bind(owner)
                    .bind(crate::spaces::permissions::MANAGE_SPACE)
                    .fetch_one(&mut *tx)
                    .await?;
            locked.filter(|_| permitted)
        }
        _ => None,
    };
    if locked.is_none() {
        return Ok(Outcome::Gone);
    }
    if purpose == Purpose::Avatar {
        let before_selection: bool = sqlx::query_scalar(
            "SELECT a.created_at <= u.avatar_selected_at FROM public.assets a
             JOIN public.users u ON u.id=$2 WHERE a.external_id=$1",
        )
        .bind(asset)
        .bind(owner)
        .fetch_one(&mut *tx)
        .await
        .map(|value: Option<bool>| value.unwrap_or(false))?;
        if before_selection {
            return Ok(Outcome::Superseded);
        }
    }
    // Reservation order is the order the person chose pictures in. A picture
    // that completed was applied (or discarded and deleted), and a removal
    // after it must not be undone either.
    let newer: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM public.assets n JOIN public.assets a ON a.external_id=$1
         WHERE n.owner_id=$2 AND n.purpose=a.purpose AND n.space_id IS NOT DISTINCT FROM a.space_id
           AND n.uploaded_at IS NOT NULL AND n.deleted_at IS NULL
           AND (n.created_at,n.id) > (a.created_at,a.id))",
    )
    .bind(asset)
    .bind(owner)
    .fetch_one(&mut *tx)
    .await?;
    if newer {
        return Ok(Outcome::Superseded);
    }
    let applied = match (purpose, space) {
        (Purpose::Avatar, _) => {
            sqlx::query(
                "UPDATE public.users SET avatar_asset=$1, updated_at=now()
             WHERE id=$2 AND deleted_at IS NULL",
            )
            .bind(asset)
            .bind(owner)
            .execute(&mut *tx)
            .await?
        }
        (Purpose::SpaceIcon, Some(space)) => {
            let previous: Option<(String, String, Option<String>)> = sqlx::query_as(
                "SELECT external_id, name, icon_asset FROM public.spaces
                 WHERE id=$1 AND deleted_at IS NULL AND NOT demo",
            )
            .bind(space)
            .fetch_optional(&mut *tx)
            .await?;
            let result = sqlx::query(
                "UPDATE public.spaces SET icon_asset=$1 WHERE id=$2 AND deleted_at IS NULL AND NOT demo",
            )
            .bind(asset)
            .bind(space)
            .execute(&mut *tx)
            .await?;
            if result.rows_affected() == 1
                && let Some((space_ext, space_name, old_icon)) = previous
                && old_icon.as_deref() != Some(asset)
            {
                let _ = crate::spaces::roles::audit_conn(
                    tx,
                    space,
                    None,
                    owner,
                    "space.icon.update",
                    (&space_ext, &space_name),
                    json!([{"key":"icon","old":old_icon,"new":asset}]),
                )
                .await;
            }
            result
        }
        _ => return Ok(Outcome::Gone),
    };
    Ok(if applied.rows_affected() == 1 {
        Outcome::Applied
    } else {
        Outcome::Gone
    })
}

/// What a completed picture upload returns besides its description: the
/// caller's account, or the space, as they are now.
pub(crate) async fn applied_body(
    state: &AppState,
    pool: &PgPool,
    purpose: Purpose,
    owner: i64,
    space: Option<i64>,
) -> Result<Option<(&'static str, Value)>, ApiError> {
    match (purpose, space) {
        (Purpose::Avatar, _) => {
            let user = crate::accounts::load(pool, owner)
                .await
                .map_err(|_| crate::assets::unavailable())?
                .ok_or_else(crate::assets::not_found)?;
            Ok(Some(("account", crate::own_account(state, &user).await)))
        }
        (Purpose::SpaceIcon, Some(space)) => {
            Ok(Some(("space", crate::spaces::summary(pool, space).await?)))
        }
        _ => Ok(None),
    }
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/account/avatar", delete(remove_avatar))
        .route("/api/account/avatar/history", get(avatar_history))
        .route("/api/account/avatar/select", post(select_avatar))
        .route("/api/account/avatar/regenerate", post(regenerate_avatar))
        .route("/api/spaces/{space}/icon", delete(remove_icon))
}

fn pool(state: &AppState) -> Result<&PgPool, ApiError> {
    state.database.as_ref().ok_or_else(|| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "account service unavailable",
        )
    })
}

/// Pick one of the other 799 mascots. The guard and choice use the current row,
/// so a concurrent photo upload cannot be replaced by a stale regeneration.
async fn regenerate_avatar(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let user: crate::accounts::User = sqlx::query_as(
        "UPDATE public.users SET avatar_id=(avatar_id + 1 + floor(random()*799)::int)%800,
         updated_at=now() WHERE id=$1 AND deleted_at IS NULL AND avatar_asset IS NULL
         RETURNING id, external_id, avatar_id, avatar_asset, email, username, display_name",
    )
    .bind(principal.user.id)
    .fetch_optional(pool(&state)?)
    .await
    .map_err(|_| crate::assets::unavailable())?
    .ok_or_else(|| {
        ApiError::new(
            StatusCode::CONFLICT,
            "custom picture present or account unavailable",
        )
    })?;
    crate::profiles::account_changed(&state, user.id);
    Ok(Json(crate::own_account(&state, &user).await))
}

/// Back to the same saved mascot: only the custom reference is cleared.
pub(crate) async fn remove_avatar(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    sqlx::query(
        "UPDATE public.users SET avatar_selected_at=clock_timestamp(),
         avatar_asset=NULL, updated_at=now()
         WHERE id=$1 AND deleted_at IS NULL",
    )
    .bind(principal.user.id)
    .execute(pool)
    .await
    .map_err(|_| crate::assets::unavailable())?;
    crate::profiles::account_changed(&state, principal.user.id);
    let user = crate::accounts::load(pool, principal.user.id)
        .await
        .map_err(|_| crate::assets::unavailable())?
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"))?;
    Ok(Json(crate::own_account(&state, &user).await))
}

#[derive(Default, serde::Deserialize)]
pub(crate) struct AvatarHistoryQuery {
    pub cursor: Option<String>,
}

pub(crate) async fn avatar_history(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<AvatarHistoryQuery>,
) -> Result<Json<Value>, ApiError> {
    let mut pictures: Vec<String> = sqlx::query_scalar(
        "SELECT a.external_id FROM public.assets a
         WHERE a.owner_id=$1 AND a.purpose='avatar'
           AND a.uploaded_at IS NOT NULL AND a.deleted_at IS NULL AND a.purged_at IS NULL
           AND ($2::text IS NULL OR (a.created_at,a.id) <
             (SELECT c.created_at,c.id FROM public.assets c
              WHERE c.external_id=$2 AND c.owner_id=$1 AND c.purpose='avatar'))
         ORDER BY a.created_at DESC,a.id DESC LIMIT 41",
    )
    .bind(principal.user.id)
    .bind(query.cursor)
    .fetch_all(pool(&state)?)
    .await
    .map_err(|_| crate::assets::unavailable())?;
    let next = (pictures.len() > 40).then(|| pictures[39].clone());
    pictures.truncate(40);
    Ok(Json(
        json!({"pictures": pictures.into_iter().map(|id| json!({"avatarAsset": id})).collect::<Vec<_>>(), "nextCursor": next}),
    ))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SelectAvatar {
    pub avatar_asset: String,
    // Value keeps the field required while allowing an explicit JSON null.
    pub expected_avatar_asset: Value,
}

/// An explicit profile save, including the picture the editor opened with.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct ProfileAvatar {
    avatar_id: i16,
    avatar_asset: Option<String>,
    expected_avatar_id: Value,
    expected_avatar_asset: Value,
}

pub(crate) async fn save_profile(
    pool: &PgPool,
    owner: i64,
    username: &str,
    display_name: &str,
    avatar: ProfileAvatar,
) -> Result<crate::accounts::User, ApiError> {
    let expected_asset = match &avatar.expected_avatar_asset {
        Value::Null => None,
        Value::String(asset) => Some(asset.as_str()),
        _ => {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "invalid expected avatar",
            ));
        }
    };
    let expected_id = avatar.expected_avatar_id.as_i64();
    if !(0..800).contains(&avatar.avatar_id)
        || (!avatar.expected_avatar_id.is_null()
            && !expected_id.is_some_and(|id| (0..800).contains(&id)))
    {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "invalid avatar"));
    }
    let unavailable = |_| crate::assets::unavailable();
    let mut tx = pool.begin().await.map_err(unavailable)?;
    let current: (i16, Option<String>) = sqlx::query_as(
        "SELECT avatar_id,avatar_asset FROM public.users WHERE id=$1 AND deleted_at IS NULL FOR UPDATE",
    )
    .bind(owner)
    .fetch_optional(&mut *tx)
    .await
    .map_err(unavailable)?
    .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"))?;
    if Some(i64::from(current.0)) != expected_id || current.1.as_deref() != expected_asset {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "Your picture changed elsewhere. Reopen your profile to refresh.",
        )
        .with_code("profile_changed"));
    }
    if let Some(asset) = &avatar.avatar_asset {
        // As in history selection, never lock assets after the user: upload
        // completion takes those locks in the opposite order.
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM public.assets WHERE external_id=$1 AND owner_id=$2
             AND purpose='avatar' AND uploaded_at IS NOT NULL AND deleted_at IS NULL AND purged_at IS NULL)",
        )
        .bind(asset)
        .bind(owner)
        .fetch_one(&mut *tx)
        .await
        .map_err(unavailable)?;
        if !valid {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                "Profile picture is unavailable.",
            ));
        }
    }
    let user = sqlx::query_as(
        "UPDATE public.users SET username=$2,display_name=$3,avatar_id=$4,avatar_asset=$5,
         avatar_selected_at=clock_timestamp(),updated_at=now() WHERE id=$1
         RETURNING id,external_id,avatar_id,avatar_asset,email,username,display_name",
    )
    .bind(owner)
    .bind(username)
    .bind(display_name)
    .bind(avatar.avatar_id)
    .bind(avatar.avatar_asset)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| match error {
        sqlx::Error::Database(error) if error.is_unique_violation() => {
            ApiError::new(StatusCode::CONFLICT, "username unavailable")
        }
        _ => crate::assets::unavailable(),
    })?;
    tx.commit().await.map_err(unavailable)?;
    Ok(user)
}

pub(crate) async fn select_avatar(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Json(request): Json<SelectAvatar>,
) -> Result<Json<Value>, ApiError> {
    let expected = match &request.expected_avatar_asset {
        Value::Null => None,
        Value::String(asset) => Some(asset.as_str()),
        _ => {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "invalid expectedAvatarAsset",
            ));
        }
    };
    let pool = pool(&state)?;
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| crate::assets::unavailable())?;
    let current: Option<String> = sqlx::query_scalar(
        "SELECT avatar_asset FROM public.users WHERE id=$1 AND deleted_at IS NULL FOR UPDATE",
    )
    .bind(principal.user.id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| crate::assets::unavailable())?
    .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized"))?;
    if current.as_deref() != expected {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "Your profile picture changed. Refresh and try again.",
        ));
    }
    // Do not lock assets: completion locks its asset before locking the user.
    let target: Option<String> = sqlx::query_scalar(
        "SELECT external_id FROM public.assets WHERE external_id=$1 AND owner_id=$2
         AND purpose='avatar' AND uploaded_at IS NOT NULL AND deleted_at IS NULL AND purged_at IS NULL",
    )
        .bind(&request.avatar_asset)
        .bind(principal.user.id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| crate::assets::unavailable())?;
    let target = target
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "Profile picture is unavailable."))?;
    sqlx::query(
        "UPDATE public.users SET avatar_asset=$2,
         avatar_selected_at=clock_timestamp(), updated_at=now() WHERE id=$1",
    )
    .bind(principal.user.id)
    .bind(target)
    .execute(&mut *tx)
    .await
    .map_err(|_| crate::assets::unavailable())?;
    tx.commit()
        .await
        .map_err(|_| crate::assets::unavailable())?;
    crate::profiles::account_changed(&state, principal.user.id);
    let user = crate::accounts::load(pool, principal.user.id)
        .await
        .map_err(|_| crate::assets::unavailable())?
        .ok_or_else(crate::assets::not_found)?;
    Ok(Json(crate::own_account(&state, &user).await))
}

pub(crate) async fn remove_icon(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| crate::assets::unavailable())?;
    let id = crate::spaces::require_space(
        &mut tx,
        &space,
        principal.user.id,
        crate::spaces::permissions::MANAGE_SPACE,
    )
    .await?;
    let (space_name, old_icon): (String, Option<String>) =
        sqlx::query_as("SELECT name, icon_asset FROM public.spaces WHERE id=$1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| crate::assets::unavailable())?;
    sqlx::query("UPDATE public.spaces SET icon_asset=NULL WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|_| crate::assets::unavailable())?;
    if old_icon.is_some() {
        crate::spaces::roles::audit(
            &mut tx,
            id,
            principal.user.id,
            "space.icon.remove",
            (&space, &space_name),
            json!([{"key":"icon","old":old_icon,"new":null}]),
        )
        .await?;
    }
    tx.commit()
        .await
        .map_err(|_| crate::assets::unavailable())?;
    crate::profiles::space_changed(&state, id);
    Ok(Json(crate::spaces::summary(pool, id).await?))
}

/// A referenced account as it is now: its custom picture and whether it is on
/// the Caper feedback team (the ADMIN badge).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Current {
    pub(crate) asset: Option<String>,
    pub(crate) admin: bool,
}

/// Current state per account ID, from [`load_people`].
pub(crate) type People = std::collections::HashMap<String, Current>;

/// Loads every existing account referenced in `values` with its current
/// custom picture (`avatarAsset`) and ADMIN status, without mutating
/// `values`, so callers can run it concurrently with independent attachment
/// lookups.
pub(crate) async fn load_people<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    values: &[Value],
) -> Result<People, sqlx::Error> {
    let mut ids = std::collections::HashSet::new();
    for value in values {
        people(value, &mut |id| {
            ids.insert(id.to_owned());
        });
    }
    if ids.is_empty() {
        return Ok(People::new());
    }
    let ids: Vec<String> = ids.into_iter().collect();
    let rows: Vec<(String, Option<String>, bool)> = sqlx::query_as(
        "SELECT u.external_id, u.avatar_asset,
                EXISTS(SELECT 1 FROM public.feedback_team f WHERE f.user_id=u.id AND f.deleted_at IS NULL)
         FROM public.users u
         WHERE u.external_id = ANY($1) AND u.deleted_at IS NULL",
    )
    .bind(&ids)
    .fetch_all(executor)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, asset, admin)| (id, Current { asset, admin }))
        .collect())
}

/// Applies the map returned by [`load_people`] to `values`.
pub(crate) fn apply_people(values: &mut [Value], people: &People) {
    for value in values.iter_mut() {
        set_pictures(value, people);
    }
}

/// Sets every person's current custom picture (`avatarAsset`) in messages
/// and events by account ID, including nested people: thread participants,
/// reply and forward authors. Stored payloads never keep a picture, so a
/// changed or removed one is never shown from an old snapshot. Message
/// authors also take their current ADMIN status. One query.
pub(crate) async fn enrich_people<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    values: &mut [Value],
) -> Result<(), sqlx::Error> {
    let people = load_people(executor, values).await?;
    if !people.is_empty() || values.iter().any(has_person) {
        apply_people(values, &people);
    }
    Ok(())
}

fn has_person(value: &Value) -> bool {
    match value {
        Value::Object(object) => person(object).is_some() || object.values().any(has_person),
        Value::Array(items) => items.iter().any(has_person),
        _ => false,
    }
}

/// `enrich_people` without its query, for a payload whose only person is `id`
/// and whose current state the caller already read. Returns false, leaving
/// `value` untouched, when it names anyone else.
pub(crate) fn enrich_known(value: &mut Value, id: &str, current: Current) -> bool {
    let mut others = false;
    people(value, &mut |found| others |= found != id);
    if others {
        return false;
    }
    set_pictures(value, &People::from([(id.to_owned(), current)]));
    true
}

/// A person in a message: an object with an account ID and a saved avatar.
fn person(object: &serde_json::Map<String, Value>) -> Option<&str> {
    object
        .contains_key("avatarId")
        .then(|| object.get("id").and_then(Value::as_str))
        .flatten()
}

fn people(value: &Value, found: &mut impl FnMut(&str)) {
    match value {
        Value::Object(object) => {
            if let Some(id) = person(object) {
                found(id);
            }
            for child in object.values() {
                people(child, found);
            }
        }
        Value::Array(items) => {
            for item in items {
                people(item, found);
            }
        }
        _ => {}
    }
}

fn set_pictures(value: &mut Value, people: &People) {
    match value {
        Value::Object(object) => {
            if let Some(id) = person(object) {
                let current = people.get(id);
                match current.and_then(|current| current.asset.as_deref()) {
                    Some(asset) => {
                        let asset = json!(asset);
                        object.insert("avatarAsset".into(), asset);
                    }
                    None => {
                        object.remove("avatarAsset");
                    }
                }
                // Message authors (accounts, never guests) show the ADMIN
                // badge for who they are now, not when the message was sent.
                if let Some(current) = current
                    && object.get("isGuest") == Some(&Value::Bool(false))
                {
                    if current.admin {
                        object.insert("admin".into(), Value::Bool(true));
                    } else {
                        object.remove("admin");
                    }
                }
            }
            for child in object.values_mut() {
                set_pictures(child, people);
            }
        }
        Value::Array(items) => {
            for item in items {
                set_pictures(item, people);
            }
        }
        _ => {}
    }
}

/// Cheap check before parsing a response: does it mention a picture at all?
pub(crate) fn mentioned(bytes: &[u8]) -> bool {
    const SUFFIX: &[u8] = b"Asset\"";
    for (i, window) in bytes.windows(SUFFIX.len()).enumerate() {
        if window == SUFFIX
            && ((i >= 7 && &bytes[i - 7..i] == b"\"avatar")
                || (i >= 5 && &bytes[i - 5..i] == b"\"icon")
                || (i >= 6 && &bytes[i - 6..i] == b"\"emoji"))
        {
            return true;
        }
    }
    false
}

/// Marks a response whose handler already signed its pictures, so the
/// `sign_picture_urls` middleware passes it through untouched.
#[derive(Clone, Copy)]
pub(crate) struct Signed;

/// Zero-allocation equivalent of `mentioned(&serde_json::to_vec(value))`:
/// true when any object key or string value is a picture asset key.
fn mentioned_in_value(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.iter().any(|(key, val)| {
            matches!(key.as_str(), "avatarAsset" | "iconAsset" | "emojiAsset")
                || mentioned_in_value(val)
        }),
        Value::Array(items) => items.iter().any(mentioned_in_value),
        Value::String(s) => matches!(s.as_str(), "avatarAsset" | "iconAsset" | "emojiAsset"),
        _ => false,
    }
}

/// Exactly what `sign_picture_urls` makes of `Json(value)`, without buffering
/// and reparsing the body: for handlers that send large pages.
pub(crate) fn signed_json(
    mut value: Value,
    signer: Option<&CdnSigner>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    if let Some(signer) = signer
        && mentioned_in_value(&value)
    {
        sign(&mut value, signer, chrono::Utc::now().timestamp());
    }
    let bytes = serde_json::to_vec(&value).expect("JSON values serialize");
    (
        Extension(Signed),
        [(
            axum::http::header::CONTENT_TYPE,
            axum::http::HeaderValue::from_static("application/json"),
        )],
        bytes,
    )
        .into_response()
}

/// Adds a signed `avatarUrl`/`iconUrl`/`emojiUrl` beside every
/// `avatarAsset`/`iconAsset`/`emojiAsset`. Returns whether `value` changed.
pub(crate) fn sign(value: &mut Value, signer: &CdnSigner, now: i64) -> bool {
    let mut cache = std::collections::HashMap::<String, String>::new();
    sign_cached(value, signer, now, &mut cache)
}

fn sign_cached(
    value: &mut Value,
    signer: &CdnSigner,
    now: i64,
    cache: &mut std::collections::HashMap<String, String>,
) -> bool {
    let mut changed = false;
    match value {
        Value::Object(object) => {
            for (asset, url) in [
                ("avatarAsset", "avatarUrl"),
                ("iconAsset", "iconUrl"),
                ("emojiAsset", "emojiUrl"),
            ] {
                match object.get(asset).and_then(Value::as_str) {
                    Some(id) if valid_id(id) => {
                        let signed = if let Some(cached) = cache.get(id) {
                            cached.clone()
                        } else {
                            let computed = signer.url(&original_key(id), now);
                            cache.insert(id.to_owned(), computed.clone());
                            computed
                        };
                        object.insert(url.into(), Value::String(signed));
                        changed = true;
                    }
                    _ => {
                        // SQL builds `null` for people without a picture.
                        if object.get(asset).is_some_and(Value::is_null) {
                            object.remove(asset);
                            changed = true;
                        }
                        if object.remove(url).is_some() {
                            changed = true;
                        }
                    }
                }
            }
            for child in object.values_mut() {
                changed |= sign_cached(child, signer, now, cache);
            }
        }
        Value::Array(items) => {
            for item in items {
                changed |= sign_cached(item, signer, now, cache);
            }
        }
        _ => {}
    }
    changed
}

fn valid_id(id: &str) -> bool {
    id.len() == ID_LENGTH && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Signs a socket frame on its way out; untouched when it has no pictures.
pub(crate) fn sign_frame(mut frame: Value, signer: Option<&CdnSigner>) -> Value {
    if let Some(signer) = signer {
        sign(&mut frame, signer, chrono::Utc::now().timestamp());
    }
    frame
}

#[cfg(test)]
mod tests;
