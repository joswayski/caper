//! Custom emoji. Members of a space upload small images (still or animated)
//! and name them; anyone in that space can then react with them in that space,
//! or anywhere in Caper (other spaces and DMs) when the space enables emoji
//! sharing. `CREATE_EXPRESSIONS` (members by default) adds emoji and renames or
//! removes your own; `MANAGE_EXPRESSIONS` renames or removes anyone's and
//! changes emoji sharing.
//!
//! An emoji's image is an `assets` row with purpose `emoji`, uploaded like a
//! profile picture (reserve, PUT, complete) and then named here. The image
//! never changes. A reaction stores `custom:{id}` as its emoji, and reaction
//! snapshots carry `custom: {id, name, emojiAsset}`, signed into `emojiUrl` as
//! they leave. Removing an emoji sets `deleted_at`: reactions that used it keep
//! showing it, and people can still join or leave those reactions, but nobody
//! can start a new one with it.
use crate::{
    ApiError, AppState,
    auth::{Principal, random_id},
    spaces::{permissions, require_space},
};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};

/// Uploads are fitted to 128 px on the device and must end at or under this.
pub(crate) const MAX_BYTES: i64 = 256 * 1024;
/// The largest width or height accepted; clients aim for 128.
pub(crate) const MAX_EDGE: u32 = 256;
/// Emoji uploads per person per day, apart from picture changes.
pub(crate) const PER_DAY: i64 = 200;
/// Active custom emoji allowed per space.
pub(crate) const PER_SPACE: i64 = 100;
/// How a reaction refers to a custom emoji: `custom:{id}`.
pub(crate) const PREFIX: &str = "custom:";
const ID_LENGTH: usize = 12;
pub(crate) const NAME_MIN: usize = 2;
pub(crate) const NAME_MAX: usize = 32;

/// A reaction's `custom` object, from `message_reactions r` joined with
/// [`REACTION_JOIN`]. NULL for a Unicode emoji.
pub(crate) const REACTION_DETAILS: &str = "CASE WHEN e.id IS NULL THEN NULL ELSE jsonb_build_object('id',e.external_id,'name',e.name,'emojiAsset',e.asset_id) END";
pub(crate) const REACTION_JOIN: &str = "LEFT JOIN public.space_emojis e ON r.emoji LIKE 'custom:%' AND e.external_id=substr(r.emoji,8)";

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/emojis", get(usable_emojis_signed))
        .route(
            "/api/spaces/{space}/emojis",
            get(space_emojis_signed).post(create),
        )
        .route("/api/spaces/{space}/emoji-sharing", put(set_sharing))
        .route(
            "/api/spaces/{space}/emojis/{emoji}",
            patch(rename).delete(remove),
        )
}

fn database_error(_: sqlx::Error) -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "emoji unavailable")
}

fn pool(state: &AppState) -> Result<&PgPool, ApiError> {
    state
        .database
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "emoji unavailable"))
}

fn valid_id(id: &str) -> bool {
    id.len() == ID_LENGTH && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// A reaction's stored emoji: one Unicode emoji, or `custom:{id}`.
pub(crate) fn reaction_key(value: &str) -> Result<String, ApiError> {
    match value.strip_prefix(PREFIX) {
        Some(id) if valid_id(id) => Ok(value.to_owned()),
        Some(_) => Err(unavailable()),
        None => crate::chat::normalized_emoji(value).map(str::to_owned),
    }
}

fn unavailable() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "that emoji is no longer available")
        .with_code("emoji_unavailable")
}

/// Starting a new reaction with a custom emoji needs the emoji to exist, the
/// reactor to belong to its space, and either the message to be in that space
/// or the space to allow emoji sharing. Joining an existing reaction does not.
pub(crate) async fn require_usable(
    connection: &mut PgConnection,
    key: &str,
    user: Option<i64>,
    space: Option<i64>,
) -> Result<(), ApiError> {
    let Some(id) = key.strip_prefix(PREFIX) else {
        return Ok(());
    };
    let usable: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM public.space_emojis e JOIN public.spaces s ON s.id=e.space_id
           JOIN public.space_members m ON m.space_id=s.id AND m.user_id=$2 AND m.deleted_at IS NULL
         WHERE e.external_id=$1 AND e.deleted_at IS NULL AND s.deleted_at IS NULL AND NOT s.demo
           AND (s.emoji_sharing OR s.id=$3))",
    )
    .bind(id)
    .bind(user)
    .bind(space)
    .fetch_one(connection)
    .await
    .map_err(database_error)?;
    if usable { Ok(()) } else { Err(unavailable()) }
}

/// `CREATE_EXPRESSIONS` in the space an emoji upload is reserved for.
pub(crate) async fn creatable_space(
    pool: &PgPool,
    space: &str,
    user: i64,
) -> Result<i64, ApiError> {
    sqlx::query_scalar(
        "SELECT id FROM public.spaces WHERE external_id=$1 AND deleted_at IS NULL AND NOT demo
           AND public.space_permissions(id,$2) & $3 <> 0",
    )
    .bind(space)
    .bind(user)
    .bind(permissions::CREATE_EXPRESSIONS)
    .fetch_optional(pool)
    .await
    .map_err(database_error)?
    .ok_or_else(crate::spaces::not_found)
}

/// `name`, as typed (`:Party_Parrot:` works): 2–32 lowercase letters, digits
/// or underscores.
fn emoji_name(value: &str) -> Result<String, ApiError> {
    let name = value.trim().trim_matches(':').to_ascii_lowercase();
    if (NAME_MIN..=NAME_MAX).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        Ok(name)
    } else {
        Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "emoji names are 2-32 letters, numbers or underscores",
        )
        .with_code("emoji_name_invalid"))
    }
}

fn name_taken() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "this space already has an emoji with that name",
    )
    .with_code("emoji_name_taken")
}

const COLUMNS: &str = "jsonb_build_object('id',e.external_id,'spaceId',s.external_id,'name',e.name,'emojiAsset',e.asset_id,'createdAt',e.created_at,
    'creator',jsonb_build_object('id',u.external_id,'username',u.username,'displayName',u.display_name))";

/// One emoji as the API shows it.
async fn emoji_json(connection: &mut PgConnection, id: i64) -> Result<Value, ApiError> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM public.space_emojis e JOIN public.spaces s ON s.id=e.space_id
         JOIN public.users u ON u.id=e.created_by WHERE e.id=$1"
    )))
    .bind(id)
    .fetch_one(connection)
    .await
    .map_err(database_error)
}

/// Every space you belong to, with its active emoji (oldest first) and
/// whether you may add more, for reaction pickers and the Add emoji form.
async fn usable_emojis(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let spaces: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',s.external_id,'name',s.name,'iconAsset',s.icon_asset,
            'canCreate',public.space_permissions(s.id,$1) & $2 <> 0,
            'emojiSharing',s.emoji_sharing,
            'emojis',COALESCE((SELECT jsonb_agg(jsonb_build_object('id',e.external_id,'name',e.name,'emojiAsset',e.asset_id)
                ORDER BY e.created_at,e.id) FROM public.space_emojis e WHERE e.space_id=s.id AND e.deleted_at IS NULL),'[]'::jsonb))
         FROM public.spaces s
         JOIN public.space_members m ON m.space_id=s.id AND m.user_id=$1 AND m.deleted_at IS NULL
         WHERE s.deleted_at IS NULL AND NOT s.demo
         ORDER BY m.rail_position NULLS LAST, lower(s.name), s.id",
    )
    .bind(principal.user.id)
    .bind(permissions::CREATE_EXPRESSIONS)
    .fetch_all(pool(&state)?)
    .await
    .map_err(database_error)?;
    Ok(Json(json!({ "spaces": spaces })))
}

async fn usable_emojis_signed(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<axum::response::Response, ApiError> {
    let Json(body) = usable_emojis(State(state.clone()), Extension(principal)).await?;
    Ok(crate::pictures::signed_json(
        body,
        state.chat.as_ref().and_then(|chat| chat.cdn.as_deref()),
    ))
}

async fn space_emojis_signed(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
) -> Result<axum::response::Response, ApiError> {
    let Json(body) = space_emojis(State(state.clone()), Extension(principal), Path(space)).await?;
    Ok(crate::pictures::signed_json(
        body,
        state.chat.as_ref().and_then(|chat| chat.cdn.as_deref()),
    ))
}

/// A space's emoji with who added them, and what you may do, for its settings.
async fn space_emojis(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let pool = pool(&state)?;
    let (space_id, held, emoji_sharing): (i64, i64, bool) = sqlx::query_as(
        "SELECT s.id, public.space_permissions(s.id,$2), s.emoji_sharing FROM public.spaces s
         WHERE s.external_id=$1 AND s.deleted_at IS NULL AND NOT s.demo
           AND (s.owner_id=$2 OR EXISTS(
               SELECT 1 FROM public.space_members m
               WHERE m.space_id=s.id AND m.user_id=$2 AND m.deleted_at IS NULL))",
    )
    .bind(&space)
    .bind(principal.user.id)
    .fetch_optional(pool)
    .await
    .map_err(database_error)?
    .ok_or_else(crate::spaces::not_found)?;
    let emojis: Vec<Value> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM public.space_emojis e JOIN public.spaces s ON s.id=e.space_id
         JOIN public.users u ON u.id=e.created_by
         WHERE e.space_id=$1 AND e.deleted_at IS NULL ORDER BY e.created_at, e.id"
    )))
    .bind(space_id)
    .fetch_all(pool)
    .await
    .map_err(database_error)?;
    Ok(Json(json!({
        "emojis": emojis,
        "canCreate": held & permissions::CREATE_EXPRESSIONS != 0,
        "canManage": held & permissions::MANAGE_EXPRESSIONS != 0,
        "emojiSharing": emoji_sharing,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EmojiSharingInput {
    emoji_sharing: bool,
}

/// Controls whether members can start reactions with this space's emoji in
/// other spaces and DMs. Requires `MANAGE_EXPRESSIONS`.
async fn set_sharing(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    Json(input): Json<EmojiSharingInput>,
) -> Result<Json<Value>, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_EXPRESSIONS,
    )
    .await?;
    let (space_name, old_sharing): (String, bool) =
        sqlx::query_as("SELECT name, emoji_sharing FROM public.spaces WHERE id=$1")
            .bind(space_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(database_error)?;
    if old_sharing != input.emoji_sharing {
        sqlx::query("UPDATE public.spaces SET emoji_sharing=$2 WHERE id=$1")
            .bind(space_id)
            .bind(input.emoji_sharing)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
        crate::spaces::roles::audit(
            &mut tx,
            space_id,
            principal.user.id,
            "space.update",
            (&space, &space_name),
            json!([{"key":"emojiSharing","old":old_sharing,"new":input.emoji_sharing}]),
        )
        .await?;
    }
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok(Json(json!({ "emojiSharing": input.emoji_sharing })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateInput {
    /// A completed `POST /api/assets` upload with purpose `emoji` for this space.
    asset: String,
    name: String,
}

/// Names an uploaded image, adding it to the space's emoji. Retrying with the
/// same upload and name returns the emoji already created.
async fn create(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(space): Path<String>,
    Json(input): Json<CreateInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let name = emoji_name(&input.name)?;
    let user = principal.user.id;
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    // Locks the space: creations and renames in it check names one at a time.
    let space_id = require_space(&mut tx, &space, user, permissions::CREATE_EXPRESSIONS).await?;
    let uploaded: bool = sqlx::query_scalar(
        "SELECT uploaded_at IS NOT NULL FROM public.assets
         WHERE external_id=$1 AND owner_id=$2 AND purpose='emoji' AND space_id=$3 AND deleted_at IS NULL
         FOR UPDATE",
    )
    .bind(&input.asset)
    .bind(user)
    .bind(space_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(crate::assets::not_found)?;
    if !uploaded {
        return Err(ApiError::new(StatusCode::CONFLICT, "upload not finished")
            .with_code("upload_incomplete"));
    }
    let existing: Option<(i64, String)> =
        sqlx::query_as("SELECT id, name FROM public.space_emojis WHERE asset_id=$1")
            .bind(&input.asset)
            .fetch_optional(&mut *tx)
            .await
            .map_err(database_error)?;
    if let Some((id, existing_name)) = existing {
        if existing_name != name {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "that upload is already an emoji",
            ));
        }
        let emoji = emoji_json(&mut tx, id).await?;
        tx.commit().await.map_err(database_error)?;
        return Ok((StatusCode::OK, Json(emoji)));
    }
    if name_used(&mut tx, space_id, &name, None).await? {
        return Err(name_taken());
    }
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM public.space_emojis WHERE space_id=$1 AND deleted_at IS NULL",
    )
    .bind(space_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if count >= PER_SPACE {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "emoji limit reached for this space",
        ));
    }
    let external_id = random_id(ID_LENGTH);
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO public.space_emojis (external_id,space_id,asset_id,name,created_by)
         VALUES ($1,$2,$3,$4,$5) RETURNING id",
    )
    .bind(&external_id)
    .bind(space_id)
    .bind(&input.asset)
    .bind(&name)
    .bind(user)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    crate::spaces::roles::audit(
        &mut tx,
        space_id,
        user,
        "emoji.create",
        (&external_id, &name),
        json!([]),
    )
    .await?;
    let emoji = emoji_json(&mut tx, id).await?;
    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(emoji)))
}

async fn name_used(
    connection: &mut PgConnection,
    space: i64,
    name: &str,
    except: Option<i64>,
) -> Result<bool, ApiError> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM public.space_emojis
         WHERE space_id=$1 AND name=$2 AND deleted_at IS NULL AND id IS DISTINCT FROM $3)",
    )
    .bind(space)
    .bind(name)
    .bind(except)
    .fetch_one(connection)
    .await
    .map_err(database_error)
}

/// The emoji to rename or remove, locked: your own with `CREATE_EXPRESSIONS`,
/// anyone's with `MANAGE_EXPRESSIONS`. Otherwise it is not found.
async fn editable(
    tx: &mut Transaction<'_, Postgres>,
    space: &str,
    emoji: &str,
    user: i64,
) -> Result<(i64, i64), ApiError> {
    let space_id = require_space(
        tx,
        space,
        user,
        permissions::CREATE_EXPRESSIONS | permissions::MANAGE_EXPRESSIONS,
    )
    .await?;
    let id: i64 = sqlx::query_scalar(
        "SELECT e.id FROM public.space_emojis e
         WHERE e.space_id=$1 AND e.external_id=$2 AND e.deleted_at IS NULL
           AND public.space_permissions($1,$3) & (CASE WHEN e.created_by=$3 THEN $4 ELSE 0 END | $5) <> 0
         FOR UPDATE",
    )
    .bind(space_id)
    .bind(emoji)
    .bind(user)
    .bind(permissions::CREATE_EXPRESSIONS)
    .bind(permissions::MANAGE_EXPRESSIONS)
    .fetch_optional(&mut **tx)
    .await
    .map_err(database_error)?
    .ok_or_else(crate::spaces::not_found)?;
    Ok((space_id, id))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameInput {
    name: String,
}

/// Renames an emoji. Reactions keep the name they were added with until they
/// next change; the reactors list always shows the current one.
async fn rename(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, emoji)): Path<(String, String)>,
    Json(input): Json<RenameInput>,
) -> Result<Json<Value>, ApiError> {
    let name = emoji_name(&input.name)?;
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let (space_id, id) = editable(&mut tx, &space, &emoji, principal.user.id).await?;
    let old_name: String = sqlx::query_scalar("SELECT name FROM public.space_emojis WHERE id=$1")
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
    if name_used(&mut tx, space_id, &name, Some(id)).await? {
        return Err(name_taken());
    }
    sqlx::query("UPDATE public.space_emojis SET name=$2 WHERE id=$1")
        .bind(id)
        .bind(&name)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    if old_name != name {
        crate::spaces::roles::audit(
            &mut tx,
            space_id,
            principal.user.id,
            "emoji.rename",
            (&emoji, &name),
            json!([{"key":"name","old":old_name,"new":name}]),
        )
        .await?;
    }
    let emoji = emoji_json(&mut tx, id).await?;
    tx.commit().await.map_err(database_error)?;
    Ok(Json(emoji))
}

/// Removes an emoji from the space. It stays on reactions that used it.
async fn remove(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, emoji)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let (space_id, id) = editable(&mut tx, &space, &emoji, principal.user.id).await?;
    let name: String = sqlx::query_scalar(
        "UPDATE public.space_emojis SET deleted_at=now() WHERE id=$1 RETURNING name",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    crate::spaces::roles::audit(
        &mut tx,
        space_id,
        principal.user.id,
        "emoji.delete",
        (&emoji, &name),
        json!([]),
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cloudflare, Config, accounts::User};
    use std::sync::Arc;

    fn principal(id: i64, external_id: &str) -> Principal {
        Principal {
            user: User {
                id,
                external_id: external_id.to_owned(),
                avatar_id: 1,
                avatar_asset: None,
                email: None,
                username: Some(external_id.to_owned()),
                display_name: Some(external_id.to_owned()),
                country: None,
            },
            token_hash: Vec::new(),
        }
    }

    #[sqlx::test(migrations = "./migrations")]
    #[ignore = "requires disposable Postgres DATABASE_URL"]
    async fn members_add_emoji_and_only_managers_edit_others(pool: PgPool) {
        let mut people = Vec::new();
        for name in ["owner", "member", "other", "outsider"] {
            let id: i64 = sqlx::query_scalar("INSERT INTO public.users(external_id,username,display_name) VALUES($1,$1,$1) RETURNING id")
                .bind(name).fetch_one(&pool).await.unwrap();
            people.push(principal(id, name));
        }
        let (owner, member, other, outsider) = (&people[0], &people[1], &people[2], &people[3]);
        let space_id: i64 = sqlx::query_scalar("INSERT INTO public.spaces(external_id,name,owner_id) VALUES('emoji-space','Emoji',$1) RETURNING id")
            .bind(owner.user.id).fetch_one(&pool).await.unwrap();
        for person in [owner, member, other] {
            sqlx::query("INSERT INTO public.space_members(space_id,user_id) VALUES($1,$2)")
                .bind(space_id)
                .bind(person.user.id)
                .execute(&pool)
                .await
                .unwrap();
        }
        let upload = |person: &Principal, id: &str, uploaded: bool| {
            let pool = pool.clone();
            let (owner, id) = (person.user.id, id.to_owned());
            async move {
                sqlx::query("INSERT INTO public.assets(external_id,owner_id,purpose,space_id,kind,content_type,filename,byte_size,uploaded_at)
                             VALUES($1,$2,'emoji',$3,'image','image/png','emoji.png',100,CASE WHEN $4 THEN now() END)")
                    .bind(id).bind(owner).bind(space_id).bind(uploaded).execute(&pool).await.unwrap();
            }
        };
        let state = AppState::with_database(
            Config::test(true),
            Arc::new(Cloudflare::new()),
            Some(pool.clone()),
        );
        let create = |person: &Principal, asset: &str, name: &str| {
            create(
                State(state.clone()),
                Extension(person.clone()),
                Path("emoji-space".to_owned()),
                Json(CreateInput {
                    asset: asset.into(),
                    name: name.into(),
                }),
            )
        };
        let status =
            |result: Result<StatusCode, ApiError>| result.unwrap_or_else(|error| error.status);

        upload(member, "AAAAAAAAAAAAAAAAAAAA", true).await;
        upload(member, "BBBBBBBBBBBBBBBBBBBB", true).await;
        upload(member, "CCCCCCCCCCCCCCCCCCCC", false).await;
        let (code, Json(parrot)) = create(member, "AAAAAAAAAAAAAAAAAAAA", ":Party_Parrot:")
            .await
            .unwrap();
        assert_eq!(code, StatusCode::CREATED);
        assert_eq!(parrot["name"], "party_parrot");
        assert_eq!(parrot["emojiAsset"], "AAAAAAAAAAAAAAAAAAAA");
        assert_eq!(parrot["creator"]["id"], "member");
        // A retry returns the same emoji; a second name for one upload doesn't.
        let (code, Json(again)) = create(member, "AAAAAAAAAAAAAAAAAAAA", "party_parrot")
            .await
            .unwrap();
        assert_eq!((code, &again["id"]), (StatusCode::OK, &parrot["id"]));
        assert_eq!(
            create(member, "AAAAAAAAAAAAAAAAAAAA", "other_name")
                .await
                .unwrap_err()
                .status,
            StatusCode::CONFLICT
        );
        let taken = create(member, "BBBBBBBBBBBBBBBBBBBB", "party_parrot")
            .await
            .unwrap_err();
        assert_eq!(taken.code, Some("emoji_name_taken"));
        assert_eq!(
            create(member, "CCCCCCCCCCCCCCCCCCCC", "pending")
                .await
                .unwrap_err()
                .code,
            Some("upload_incomplete")
        );
        // Someone else's upload, or someone outside the space, is not found.
        assert_eq!(
            create(other, "BBBBBBBBBBBBBBBBBBBB", "stolen")
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            create(outsider, "BBBBBBBBBBBBBBBBBBBB", "outside")
                .await
                .unwrap_err()
                .status,
            StatusCode::NOT_FOUND
        );

        let id = parrot["id"].as_str().unwrap().to_owned();
        let rename = |person: &Principal, name: &str| {
            rename(
                State(state.clone()),
                Extension(person.clone()),
                Path(("emoji-space".to_owned(), id.clone())),
                Json(RenameInput { name: name.into() }),
            )
        };
        let remove = |person: &Principal| {
            remove(
                State(state.clone()),
                Extension(person.clone()),
                Path(("emoji-space".to_owned(), id.clone())),
            )
        };
        // Members edit their own; another member can't touch it, the owner can.
        assert_eq!(rename(member, "parrot").await.unwrap().0["name"], "parrot");
        assert_eq!(
            rename(other, "mine").await.unwrap_err().status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(status(remove(other).await), StatusCode::NOT_FOUND);
        assert_eq!(rename(owner, "Owned").await.unwrap().0["name"], "owned");

        let listed = space_emojis(
            State(state.clone()),
            Extension(member.clone()),
            Path("emoji-space".into()),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(
            (
                listed["canCreate"].clone(),
                listed["canManage"].clone(),
                listed["emojiSharing"].clone()
            ),
            (json!(true), json!(false), json!(false))
        );
        assert_eq!(listed["emojis"].as_array().unwrap().len(), 1);
        let owned = space_emojis(
            State(state.clone()),
            Extension(owner.clone()),
            Path("emoji-space".into()),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(owned["canManage"], true);
        assert_eq!(owned["emojiSharing"], false);
        // Only people with MANAGE_EXPRESSIONS can change emoji sharing, and
        // changing it records a space.update audit entry.
        assert_eq!(
            set_sharing(
                State(state.clone()),
                Extension(member.clone()),
                Path("emoji-space".into()),
                Json(EmojiSharingInput {
                    emoji_sharing: true,
                }),
            )
            .await
            .unwrap_err()
            .status,
            StatusCode::NOT_FOUND
        );
        let toggled = set_sharing(
            State(state.clone()),
            Extension(owner.clone()),
            Path("emoji-space".into()),
            Json(EmojiSharingInput {
                emoji_sharing: true,
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(toggled["emojiSharing"], true);
        let audit_changes: Value = sqlx::query_scalar(
            "SELECT changes FROM public.space_audit_log
             WHERE space_id=$1 AND action='space.update' ORDER BY id DESC LIMIT 1",
        )
        .bind(space_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            audit_changes,
            json!([{"key": "emojiSharing", "old": false, "new": true}])
        );
        assert_eq!(
            space_emojis(
                State(state.clone()),
                Extension(outsider.clone()),
                Path("emoji-space".into())
            )
            .await
            .unwrap_err()
            .status,
            StatusCode::NOT_FOUND
        );
        let usable =
            |person: &Principal| usable_emojis(State(state.clone()), Extension(person.clone()));
        let spaces = usable(other).await.unwrap().0;
        assert_eq!(spaces["spaces"][0]["id"], "emoji-space");
        assert_eq!(spaces["spaces"][0]["canCreate"], true);
        assert_eq!(spaces["spaces"][0]["emojiSharing"], true);
        assert_eq!(spaces["spaces"][0]["emojis"][0]["name"], "owned");
        assert_eq!(usable(outsider).await.unwrap().0["spaces"], json!([]));

        // Removing frees the name and drops it from both lists; the row stays.
        assert_eq!(status(remove(owner).await), StatusCode::NO_CONTENT);
        assert_eq!(
            usable(member).await.unwrap().0["spaces"][0]["emojis"],
            json!([])
        );
        let (code, _) = create(member, "BBBBBBBBBBBBBBBBBBBB", "owned")
            .await
            .unwrap();
        assert_eq!(code, StatusCode::CREATED);
        let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM public.space_emojis")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(kept, 2);
    }

    #[test]
    fn names_are_normalized_and_limited() {
        assert_eq!(emoji_name(" :Party_Parrot: ").unwrap(), "party_parrot");
        assert_eq!(emoji_name("ok").unwrap(), "ok");
        for bad in ["a", "has space", "dash-ed", "émoji", ":", &"x".repeat(33)] {
            assert!(emoji_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn reaction_keys_are_unicode_emoji_or_custom_ids() {
        assert_eq!(reaction_key("👍").unwrap(), "👍");
        assert_eq!(
            reaction_key("custom:Ab3Cd4Ef5Gh6").unwrap(),
            "custom:Ab3Cd4Ef5Gh6"
        );
        for bad in [
            "custom:",
            "custom:short",
            "custom:Ab3Cd4Ef5Gh6x",
            "custom:Ab3-d4Ef5Gh6",
            "hi",
        ] {
            assert!(reaction_key(bad).is_err(), "{bad}");
        }
    }
}
