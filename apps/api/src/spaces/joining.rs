//! Persistent participation and recipient consent, separate from access grants.
use super::*;

pub(crate) async fn channel_participation<'e>(
    pool: impl sqlx::Executor<'e, Database = Postgres>,
    channel: &str,
    user: Option<i64>,
) -> Result<ChannelAccess, ApiError> {
    check_channel_access(pool, channel, user, true).await
}

// Lock in the same space -> channel order as sends, grants and removal. Check
// membership separately after waiting so a revoked member cannot use old state.
async fn member_channel(
    tx: &mut Transaction<'_, Postgres>,
    space: &str,
    channel: &str,
    user: i64,
) -> Result<(i64, i64, String, bool, bool, Option<String>), ApiError> {
    let space_id: i64 = sqlx::query_scalar("SELECT id FROM public.spaces WHERE external_id=$1 AND deleted_at IS NULL AND NOT demo FOR UPDATE")
        .bind(space).fetch_optional(&mut **tx).await.map_err(database_error)?.ok_or_else(not_found)?;
    // Administrators (the owner among them) read private channels without a grant.
    let row: (i64,String,bool,Option<String>,bool) = sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT c.id,c.name,c.private,{CHANNEL_CATEGORY},public.space_permissions($1,$3)&$4<>0 FROM public.channels c WHERE c.space_id=$1 AND c.external_id=$2 AND c.deleted_at IS NULL AND EXISTS(SELECT 1 FROM public.space_members WHERE space_id=$1 AND user_id=$3 AND deleted_at IS NULL) FOR UPDATE OF c")))
        .bind(space_id).bind(channel).bind(user).bind(permissions::ADMINISTRATOR).fetch_optional(&mut **tx).await.map_err(database_error)?.ok_or_else(not_found)?;
    Ok((space_id, row.0, row.1, row.2, row.4, row.3))
}

pub(super) async fn join_channel(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, channel)): Path<(String, String)>,
) -> Result<Json<Channel>, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let (space_id, id, name, private, _, category_id) =
        member_channel(&mut tx, &space, &channel, principal.user.id).await?;
    // Grants, overwrites and Administrator decide who sees a channel.
    let visible: bool = sqlx::query_scalar("SELECT public.can_view_channel($1,$2)")
        .bind(id)
        .bind(principal.user.id)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
    if !visible {
        return Err(not_found());
    }
    sqlx::query(
        "INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2) ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(principal.user.id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    crate::profiles::own_detail_changed(&state, space_id, principal.user.id);
    Ok(Json(Channel {
        id: channel,
        space_id: space,
        name,
        private,
        joined: true,
        category_id,
        permissions: None,
    }))
}

pub(super) async fn leave_channel(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, channel)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let (space_id, id, _, private, admin, _) =
        member_channel(&mut tx, &space, &channel, principal.user.id).await?;
    if private && !admin {
        let granted: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM public.channel_members WHERE channel_id=$1 AND user_id=$2 AND deleted_at IS NULL)")
            .bind(id).bind(principal.user.id).fetch_one(&mut *tx).await.map_err(database_error)?;
        if !granted {
            return Err(not_found());
        }
    }
    sqlx::query("UPDATE public.channel_joins SET deleted_at=now() WHERE channel_id=$1 AND user_id=$2 AND deleted_at IS NULL")
        .bind(id)
        .bind(principal.user.id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    if private && !admin {
        sqlx::query("UPDATE public.channel_members SET deleted_at=now() WHERE channel_id=$1 AND user_id=$2 AND deleted_at IS NULL")
            .bind(id)
            .bind(principal.user.id)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
        // Keep a tombstone even for legacy grants so leaving cannot be undone
        // by immediately sending another unsolicited invitation.
        sqlx::query("INSERT INTO public.channel_invitations(channel_id,user_id,status) VALUES($1,$2,'revoked') ON CONFLICT(channel_id,user_id) DO UPDATE SET status='revoked',updated_at=now()")
            .bind(id).bind(principal.user.id).execute(&mut *tx).await.map_err(database_error)?;
    }
    tx.commit().await.map_err(database_error)?;
    if private && !admin {
        crate::profiles::detail_changed(&state, space_id);
    } else {
        crate::profiles::own_detail_changed(&state, space_id, principal.user.id);
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn add_channel_member(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, channel)): Path<(String, String)>,
    Json(input): Json<MemberInput>,
) -> Result<(StatusCode, Json<Member>), ApiError> {
    let pool = pool(&state)?;
    permitted_channel(
        pool,
        &space,
        &channel,
        principal.user.id,
        permissions::MANAGE_ROLES,
    )
    .await?;
    // Share the owner's invitation-attempt budget across spaces and channels.
    invite_rate_limit(pool, principal.user.id).await?;
    let mut tx = pool.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_ROLES,
    )
    .await?;
    let id = channel_for_update(&mut tx, space_id, &channel, principal.user.id).await?;
    let (private, channel_name): (bool, String) =
        sqlx::query_as("SELECT private, name FROM public.channels WHERE id=$1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await
            .map_err(database_error)?;
    if !private {
        return Err(conflict("public channels are self-joined"));
    }
    let member = find_user_for_update(&mut tx, &input.username).await?;
    ensure_invitee_allows(&mut tx, member.0, principal.user.id).await?;
    let belongs: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM public.space_members WHERE space_id=$1 AND user_id=$2 AND deleted_at IS NULL)",
    )
    .bind(space_id)
    .bind(member.0)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if !belongs {
        return Err(conflict("user must join the space first"));
    }
    let granted: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM public.channel_members WHERE channel_id=$1 AND user_id=$2 AND deleted_at IS NULL)",
    )
    .bind(id)
    .bind(member.0)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if granted || member.0 == principal.user.id {
        return Err(conflict("user already in channel"));
    }
    let previous: Option<(String,bool,bool)> = sqlx::query_as("SELECT status,updated_at > now()-interval '7 days',updated_at > now()-interval '24 hours' FROM public.channel_invitations WHERE channel_id=$1 AND user_id=$2")
        .bind(id).bind(member.0).fetch_optional(&mut *tx).await.map_err(database_error)?;
    if let Some((status, live, recent)) = previous {
        if status == "pending" && live {
            return Err(conflict("user already invited"));
        }
        if status != "pending" && recent {
            return Err(conflict("invitation cooldown; try again after 24 hours"));
        }
    }
    let (received,sent): (i64,i64) = sqlx::query_as("SELECT count(*) FILTER(WHERE i.user_id=$1 AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.blocker_id=$1 AND b.blocked_id=s.owner_id AND b.deleted_at IS NULL)),count(*) FILTER(WHERE i.channel_id=$2) FROM public.channel_invitations i JOIN public.channels c ON c.id=i.channel_id JOIN public.spaces s ON s.id=c.space_id WHERE i.status='pending' AND i.updated_at > now()-interval '7 days' AND c.deleted_at IS NULL AND s.deleted_at IS NULL AND (i.user_id=$1 OR i.channel_id=$2)")
        .bind(member.0).bind(id).fetch_one(&mut *tx).await.map_err(database_error)?;
    if received >= 50 || sent >= 100 {
        return Err(conflict("pending invitation limit reached"));
    }
    sqlx::query("INSERT INTO public.channel_invitations(channel_id,user_id,status) VALUES($1,$2,'pending') ON CONFLICT(channel_id,user_id) DO UPDATE SET status='pending',updated_at=now()")
        .bind(id).bind(member.0).execute(&mut *tx).await.map_err(database_error)?;
    let notified = crate::push::consent(
        &mut tx,
        member.0,
        principal.user.id,
        "channel.invitation",
        Some(space_id),
        Some(id),
    )
    .await
    .map_err(database_error)?;
    let admin = crate::feedback::team_member(&mut tx, Some(member.0)).await?;
    roles::audit_channel(
        &mut tx,
        space_id,
        id,
        principal.user.id,
        "channel.member.invite",
        (&channel, &format!("#{channel_name} · {}", member.4)),
        json!([{"key":"member","old":null,"new":member.1}]),
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    crate::push::announce(state.chat.as_ref(), notified);
    Ok((
        StatusCode::CREATED,
        Json(Member {
            id: member.1,
            avatar_id: member.2,
            avatar_asset: member.5,
            username: member.3,
            display_name: member.4,
            owner: false,
            admin,
            role_ids: Vec::new(),
        }),
    ))
}

pub(super) async fn remove_channel_member(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, channel, user)): Path<(String, String, String)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let space_id = require_space(
        &mut tx,
        &space,
        principal.user.id,
        permissions::MANAGE_ROLES,
    )
    .await?;
    let id = channel_for_update(&mut tx, space_id, &channel, principal.user.id).await?;
    let channel_name: String = sqlx::query_scalar("SELECT name FROM public.channels WHERE id=$1")
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
    let (target, target_name, target_rank, actor_rank): (i64, String, i32, i32) = sqlx::query_as(
        "SELECT u.id, u.display_name, public.space_rank($2, u.id), public.space_rank($2, $3)
         FROM public.users u WHERE u.external_id=$1 AND u.deleted_at IS NULL FOR UPDATE",
    )
    .bind(&user)
    .bind(space_id)
    .bind(principal.user.id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(not_found)?;
    if target == principal.user.id {
        return Err(conflict("owner cannot be removed"));
    }
    if target_rank >= actor_rank {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "role hierarchy"));
    }
    let changed =
        sqlx::query("UPDATE public.channel_members SET deleted_at=now() WHERE channel_id=$1 AND user_id=$2 AND deleted_at IS NULL")
            .bind(id)
            .bind(target)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
    let pending = sqlx::query("UPDATE public.channel_invitations SET status='revoked',updated_at=now() WHERE channel_id=$1 AND user_id=$2 AND status='pending'")
        .bind(id).bind(target).execute(&mut *tx).await.map_err(database_error)?;
    if changed.rows_affected() == 0 && pending.rows_affected() == 0 {
        return Err(not_found());
    }
    sqlx::query("UPDATE public.channel_joins SET deleted_at=now() WHERE channel_id=$1 AND user_id=$2 AND deleted_at IS NULL")
        .bind(id)
        .bind(target)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    if changed.rows_affected() > 0 {
        sqlx::query("INSERT INTO public.channel_invitations(channel_id,user_id,status) VALUES($1,$2,'revoked') ON CONFLICT(channel_id,user_id) DO UPDATE SET status='revoked',updated_at=now()")
            .bind(id).bind(target).execute(&mut *tx).await.map_err(database_error)?;
    }
    roles::audit_channel(
        &mut tx,
        space_id,
        id,
        principal.user.id,
        "channel.member.remove",
        (&channel, &format!("#{channel_name} · {target_name}")),
        json!([{"key":"member","old":user,"new":null}]),
    )
    .await?;
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn accept_channel_invitation(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, channel)): Path<(String, String)>,
) -> Result<Json<Channel>, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let (space_id, id, name, private, _, category_id) =
        member_channel(&mut tx, &space, &channel, principal.user.id).await?;
    if !private {
        return Err(not_found());
    }
    // An owner who blocked this account has withdrawn the invitation, as for
    // space invitations; answer as for no invitation so the block isn't confirmed.
    let blocked: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM public.user_blocks b JOIN public.spaces s ON s.owner_id=b.blocker_id WHERE s.id=$1 AND b.blocked_id=$2 AND b.deleted_at IS NULL)")
        .bind(space_id).bind(principal.user.id).fetch_one(&mut *tx).await.map_err(database_error)?;
    if blocked {
        return Err(not_found());
    }
    let changed = sqlx::query("UPDATE public.channel_invitations SET status='accepted',updated_at=now() WHERE channel_id=$1 AND user_id=$2 AND status='pending' AND updated_at > now()-interval '7 days'")
        .bind(id).bind(principal.user.id).execute(&mut *tx).await.map_err(database_error)?;
    if changed.rows_affected() != 1 {
        return Err(not_found());
    }
    sqlx::query("INSERT INTO public.channel_members(channel_id,user_id) VALUES($1,$2) ON CONFLICT DO NOTHING")
        .bind(id).bind(principal.user.id).execute(&mut *tx).await.map_err(database_error)?;
    sqlx::query(
        "INSERT INTO public.channel_joins(channel_id,user_id) VALUES($1,$2) ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(principal.user.id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok(Json(Channel {
        id: channel,
        space_id: space,
        name,
        private,
        joined: true,
        category_id,
        permissions: None,
    }))
}

pub(super) async fn decline_channel_invitation(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path((space, channel)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool(&state)?.begin().await.map_err(database_error)?;
    let (space_id, id, _, _, _, _) =
        member_channel(&mut tx, &space, &channel, principal.user.id).await?;
    let changed = sqlx::query("UPDATE public.channel_invitations SET status='declined',updated_at=now() WHERE channel_id=$1 AND user_id=$2 AND status='pending' AND updated_at > now()-interval '7 days'")
        .bind(id).bind(principal.user.id).execute(&mut *tx).await.map_err(database_error)?;
    if changed.rows_affected() != 1 {
        return Err(not_found());
    }
    tx.commit().await.map_err(database_error)?;
    crate::profiles::detail_changed(&state, space_id);
    Ok(StatusCode::NO_CONTENT)
}
