//! Successful joins serialize per space (per conversation for DM calls), not per room. Provisional joins and
//! monitors never count. Occupancy stays in the media store; Postgres owns the
//! cooldown and durable fanout. No notification side effects run in CAS closures.
use crate::{ApiError, AppState, LEASE};
use futures_util::StreamExt;
use uuid::Uuid;

pub(crate) async fn joined(state: &AppState, participant: Uuid) -> Result<(), ApiError> {
    let (Some(pool), Some(channel)) = (&state.database, &state.media_channel) else {
        return Ok(());
    };
    let source: Option<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT c.id,s.id FROM public.channels c LEFT JOIN public.spaces s ON s.id=c.space_id
         WHERE c.external_id=$1 AND c.deleted_at IS NULL
           AND (c.space_id IS NULL OR (s.deleted_at IS NULL AND NOT s.demo))",
    )
    .bind(channel)
    .fetch_optional(pool)
    .await
    .map_err(super::database_error)?;
    let Some((channel_id, space)) = source else {
        return Ok(());
    };
    let actor = state
        .read(|r| {
            Ok(r.participants
                .get(&participant)
                .filter(|p| p.monitor.is_none() && p.lease.elapsed() < LEASE)
                .and_then(|p| p.user_id))
        })
        .await?;
    let Some(actor) = actor else {
        return Ok(());
    };
    let Some(space) = space else {
        return direct_call(state, pool, channel_id, participant, actor).await;
    };
    let mut tx = pool.begin().await.map_err(super::database_error)?;
    let mut notified = Vec::new();
    sqlx::query(
        "INSERT INTO public.voice_notification_state(space_id) VALUES ($1) ON CONFLICT DO NOTHING",
    )
    .bind(space)
    .execute(&mut *tx)
    .await
    .map_err(super::database_error)?;
    let cooled: bool = sqlx::query_scalar(
        "SELECT notified_at IS NULL OR notified_at<=clock_timestamp()-interval '30 minutes'
         FROM public.voice_notification_state WHERE space_id=$1 FOR UPDATE",
    )
    .bind(space)
    .fetch_one(&mut *tx)
    .await
    .map_err(super::database_error)?;
    // Occupancy only decides anything once the cooldown has passed; skip both
    // the channel query and media-store reads under the space's row lock otherwise.
    let mut occupied = false;
    if cooled {
        let mut channels: Vec<String> = sqlx::query_scalar(
            "SELECT external_id FROM public.channels WHERE space_id=$1 AND deleted_at IS NULL",
        )
        .bind(space)
        .fetch_all(&mut *tx)
        .await
        .map_err(super::database_error)?;
        // Intersect with rooms that actually have active participants so spaces
        // with many quiet channels don't HGETALL each one under the space lock.
        let active: std::collections::HashSet<String> =
            state.active_media_channels().await?.into_iter().collect();
        channels.retain(|channel| active.contains(channel));
        let mut reads = futures_util::stream::iter(channels)
            .map(|channel| {
                let mut room = state.clone();
                room.media_channel = Some(channel);
                async move { occupied_by_others(&room, participant).await }
            })
            .buffer_unordered(8);
        while let Some(busy) = reads.next().await {
            if busy? {
                occupied = true;
                break;
            }
        }
        drop(reads);
    }
    // A successful join becomes visible to the next space-serialized join only
    // here, after provider setup, even when no notification can be sent.
    let activated = activate(state, participant).await?;
    if activated && !occupied && cooled {
        let recipients: Vec<i64> = sqlx::query_scalar(
            "SELECT u.id FROM public.users u JOIN public.space_members sm ON sm.user_id=u.id
             WHERE sm.space_id=$1 AND sm.deleted_at IS NULL
               AND public.voice_notification_allowed(u.id,$2,$3)
             ORDER BY u.id FOR NO KEY UPDATE OF u",
        )
        .bind(space)
        .bind(actor)
        .bind(channel_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(super::database_error)?;
        notified = super::consent_all(
            &mut tx,
            &recipients,
            actor,
            "voice.started",
            Some(space),
            Some(channel_id),
        )
        .await
        .map_err(super::database_error)?;
        sqlx::query("UPDATE public.voice_notification_state SET notified_at=clock_timestamp() WHERE space_id=$1")
            .bind(space).execute(&mut *tx).await.map_err(super::database_error)?;
    }
    tx.commit().await.map_err(super::database_error)?;
    super::announce(state.chat.as_ref(), notified);
    Ok(())
}

/// Whether anyone else already holds a working voice connection in `room`.
async fn occupied_by_others(room: &AppState, participant: Uuid) -> Result<bool, ApiError> {
    room.read(|r| {
        Ok(r.participants.values().any(|p| {
            p.id != participant
                && p.monitor.is_none()
                && !p.voice_join_pending
                && p.lease.elapsed() < LEASE
        }))
    })
    .await
}

/// Ends the provisional state of a join; true when it was still pending.
async fn activate(state: &AppState, participant: Uuid) -> Result<bool, ApiError> {
    state
        .update(|r| {
            let Some(p) = r.participants.get_mut(&participant) else {
                return Ok(false);
            };
            let pending = p.voice_join_pending && p.lease.elapsed() < LEASE;
            p.voice_join_pending = false;
            Ok(pending)
        })
        .await
}

/// The first working join of a DM's empty call rings its other members once
/// and posts the call's record; a later one marks the record answered.
/// Joins in one DM serialize on its channel row; a quick hang-up and redial
/// within 15 seconds does not ring again.
async fn direct_call(
    state: &AppState,
    pool: &sqlx::PgPool,
    channel: i64,
    participant: Uuid,
    actor: i64,
) -> Result<(), ApiError> {
    let mut tx = pool.begin().await.map_err(super::database_error)?;
    let mut notified = Vec::new();
    sqlx::query("SELECT 1 FROM public.channels WHERE id=$1 FOR NO KEY UPDATE")
        .bind(channel)
        .execute(&mut *tx)
        .await
        .map_err(super::database_error)?;
    let occupied = occupied_by_others(state, participant).await?;
    let activated = activate(state, participant).await?;
    if activated {
        if occupied {
            crate::direct::calls::answered(&mut tx, channel, actor).await
        } else {
            crate::direct::calls::start(&mut tx, channel, actor).await
        }
        .map_err(super::database_error)?;
    }
    if activated && !occupied {
        let recipients: Vec<i64> = sqlx::query_scalar(
            "SELECT u.id FROM public.users u
             WHERE u.id IN (SELECT low_user_id FROM public.direct_conversations WHERE channel_id=$1
                            UNION SELECT high_user_id FROM public.direct_conversations WHERE channel_id=$1
                            UNION SELECT user_id FROM public.direct_group_members
                                  WHERE channel_id=$1 AND deleted_at IS NULL)
               AND public.voice_notification_allowed(u.id,$2,$1)
               AND NOT EXISTS (SELECT 1 FROM public.notifications n
                   WHERE n.kind='voice.started' AND n.channel_id=$1
                     AND n.created_at > clock_timestamp()-interval '15 seconds')
             ORDER BY u.id FOR NO KEY UPDATE OF u",
        )
        .bind(channel)
        .bind(actor)
        .fetch_all(&mut *tx)
        .await
        .map_err(super::database_error)?;
        notified = super::consent_all(
            &mut tx,
            &recipients,
            actor,
            "voice.started",
            None,
            Some(channel),
        )
        .await
        .map_err(super::database_error)?;
    }
    tx.commit().await.map_err(super::database_error)?;
    super::announce(state.chat.as_ref(), notified);
    if let (true, Some(chat)) = (activated, &state.chat) {
        chat.wake.notify_one();
    }
    Ok(())
}
