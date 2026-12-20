//! The official Caper space, offered once to every account: right after
//! onboarding, or on the next visit for accounts that predate it. Joining or
//! "Not now" answers the offer for good; so does ever having been a member.
use super::*;

/// Space id, name, owner id, icon, member count, membership, offer.
type OfferRow = (String, String, String, Option<String>, i64, bool, bool);

/// The official space and whether to offer it. `{"space": null}` when there is
/// none.
pub(super) async fn offer(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let row: Option<OfferRow> = sqlx::query_as(
        "SELECT s.external_id,s.name,o.external_id,s.icon_asset,
                (SELECT count(*) FROM public.space_members sm JOIN public.users mu ON mu.id=sm.user_id
                 WHERE sm.space_id=s.id AND sm.deleted_at IS NULL AND mu.deleted_at IS NULL),
                EXISTS(SELECT 1 FROM public.space_members sm WHERE sm.space_id=s.id AND sm.user_id=$1 AND sm.deleted_at IS NULL),
                -- The app-review account can't join it, so it isn't offered.
                (SELECT u.official_space_answered_at IS NULL AND NOT u.review_account FROM public.users u WHERE u.id=$1)
                  -- Someone who left or was removed already answered.
                  AND NOT EXISTS(SELECT 1 FROM public.space_members sm WHERE sm.space_id=s.id AND sm.user_id=$1)
                  AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.deleted_at IS NULL
                    AND ((b.blocker_id=$1 AND b.blocked_id=s.owner_id) OR (b.blocker_id=s.owner_id AND b.blocked_id=$1)))
         FROM public.spaces s JOIN public.users o ON o.id=s.owner_id
         WHERE s.official AND s.deleted_at IS NULL AND NOT s.demo",
    )
    .bind(principal.user.id)
    .fetch_optional(pool(&state)?)
    .await
    .map_err(database_error)?;
    let Some((id, name, owner_id, icon_asset, members, member, offer)) = row else {
        return Ok(Json(json!({ "space": null })));
    };
    Ok(Json(json!({
        "space": Space { id, name, owner_id, icon_asset, official: true, permissions: None },
        "memberCount": members,
        "member": member,
        "offer": offer && principal.user.onboarded(),
    })))
}

/// Joins the official space, like a live invite link to its join channel.
/// Answers the offer either way; members get the same response again.
pub(super) async fn join(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let user = principal.user.id;
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    // Space first, matching the space -> recipient lock order of invitations.
    let (space_id, space, name, owner_id, owner, icon_asset): (
        i64,
        String,
        String,
        String,
        i64,
        Option<String>,
    ) = sqlx::query_as(
        "SELECT s.id,s.external_id,s.name,o.external_id,s.owner_id,s.icon_asset FROM public.spaces s
         JOIN public.users o ON o.id=s.owner_id
         WHERE s.official AND s.deleted_at IS NULL AND NOT s.demo FOR UPDATE OF s",
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(not_found)?;
    lock_onboarded_user(&mut tx, user).await?;
    let member: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM public.space_members WHERE space_id=$1 AND user_id=$2 AND deleted_at IS NULL)")
        .bind(space_id).bind(user).fetch_one(&mut *tx).await.map_err(database_error)?;
    if !member {
        refuse_review_account(&mut tx, user).await?;
        // The same exclusions as invite links: an owner removal holds until a
        // new invitation is accepted, and a block keeps them out.
        let removed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM public.space_invitations WHERE space_id=$1 AND user_id=$2
            AND (status='removed' OR (removed_at IS NOT NULL AND NOT (status='pending' AND updated_at > now()-interval '7 days'))))")
            .bind(space_id).bind(user).fetch_one(&mut *tx).await.map_err(database_error)?;
        let blocked: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM public.user_blocks WHERE blocker_id=$1 AND blocked_id=$2 AND deleted_at IS NULL)")
            .bind(owner).bind(user).fetch_one(&mut *tx).await.map_err(database_error)?;
        if removed || blocked {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "you can't join this space; ask the owner to invite you",
            ));
        }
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
        sqlx::query("UPDATE public.space_invitations SET status='accepted',updated_at=now(),removed_at=NULL WHERE space_id=$1 AND user_id=$2 AND status='pending'")
            .bind(space_id).bind(user).execute(&mut *tx).await.map_err(database_error)?;
        quiet(&mut tx, space_id, user).await?;
        let joiner_name = principal
            .user
            .display_name
            .as_deref()
            .or(principal.user.username.as_deref())
            .unwrap_or(&principal.user.external_id);
        super::roles::audit(
            &mut tx,
            space_id,
            user,
            "member.join",
            (&principal.user.external_id, joiner_name),
            json!([{"key":"via","old":null,"new":"official"}]),
        )
        .await?;
    }
    // Land where the welcomes are, else in the first public channel.
    let channel: Option<(i64, String)> = sqlx::query_as(
        "SELECT c.id,c.external_id FROM public.channels c JOIN public.spaces s ON s.id=c.space_id
         WHERE c.space_id=$1 AND NOT c.private AND c.deleted_at IS NULL
         ORDER BY (c.id=s.join_channel_id) DESC,(c.name='general') DESC,c.id LIMIT 1",
    )
    .bind(space_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    if let Some((channel, _)) = &channel {
        sqlx::query("INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2) ON CONFLICT DO NOTHING")
            .bind(channel).bind(user).execute(&mut *tx).await.map_err(database_error)?;
    }
    answer(&mut tx, user).await?;
    let announced = !member && crate::chat::announce_join(&mut tx, space_id, user).await?;
    let held = held_permissions(&mut tx, space_id, user).await?;
    tx.commit().await.map_err(database_error)?;
    crate::chat::wake(&state, announced);
    if !member {
        crate::profiles::detail_changed(&state, space_id);
    }
    Ok(Json(json!({
        "space": Space { id: space, name, owner_id, icon_asset, official: true, permissions: Some(held.to_string()) },
        "channelId": channel.map(|(_, id)| id),
        "joined": !member,
    })))
}

/// "Not now": the offer doesn't come back on any device.
pub(super) async fn dismiss(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    answer(&mut tx, principal.user.id).await?;
    tx.commit().await.map_err(database_error)?;
    Ok(StatusCode::NO_CONTENT)
}

/// A new member of the official space hears about mentions, not every message
/// or voice start there. Any way in, including invite links; they can change it.
pub(super) async fn quiet(
    tx: &mut Transaction<'_, Postgres>,
    space: i64,
    user: i64,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO public.notification_overrides (user_id,space_id,level,voice_started)
         SELECT $2,s.id,'mentions',false FROM public.spaces s WHERE s.id=$1 AND s.official
         ON CONFLICT (user_id,space_id) WHERE space_id IS NOT NULL DO NOTHING",
    )
    .bind(space)
    .bind(user)
    .execute(&mut **tx)
    .await
    .map_err(database_error)?;
    Ok(())
}

async fn answer(tx: &mut Transaction<'_, Postgres>, user: i64) -> Result<(), ApiError> {
    sqlx::query("UPDATE public.users SET official_space_answered_at=now() WHERE id=$1 AND official_space_answered_at IS NULL")
        .bind(user)
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;
    Ok(())
}
