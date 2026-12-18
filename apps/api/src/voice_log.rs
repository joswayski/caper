//! Durable voice history: one `voice_sessions` row per continuous stay in a
//! channel call, one `screen_shares` row per screen share and one
//! `screen_share_views` row per person watching one. Starts and ends are
//! diffed from every committed room update, so lease expiry, revocation and
//! explicit leaves are all recorded. Writes run outside the room transaction
//! and are idempotent upserts, so they may land in any order; a periodic pass
//! repairs rows a failed write or exited process left behind.
use super::*;

const RECONCILE_INTERVAL: Duration = Duration::from_secs(60);
/// Joins newer than this before a reconcile pass may be missing from its
/// snapshot, so the pass leaves them open. Also absorbs clock skew.
const RECONCILE_MARGIN: Duration = Duration::from_secs(10);

#[derive(Clone, Copy)]
pub(super) struct Stay {
    participant: Uuid,
    user: i64,
    joined: Timestamp,
}

/// Account participants in a room. Monitors share their parent's stay.
pub(super) fn stays(r: &Registry) -> Vec<Stay> {
    r.participants
        .values()
        .filter(|p| p.monitor.is_none())
        .filter_map(|p| {
            Some(Stay {
                participant: p.id,
                user: p.user_id?,
                joined: p.joined,
            })
        })
        .collect()
}

#[derive(Clone, Copy)]
pub(super) struct ShareStay {
    share: Uuid,
    participant: Uuid,
    user: i64,
    audio: bool,
    started: Timestamp,
}

/// Someone watching a share: one subscription to its video.
#[derive(Clone, Copy)]
pub(super) struct View {
    /// Stable for one subscription: the viewer, the subscription's MID and the share.
    view: Uuid,
    share: Uuid,
    user: i64,
}

/// What a room's history rows describe at one moment.
pub(super) struct Activity {
    stays: Vec<Stay>,
    shares: Vec<ShareStay>,
    views: Vec<View>,
}

pub(super) fn activity(r: &Registry) -> Activity {
    let shares: Vec<_> = r
        .participants
        .values()
        .filter_map(|p| {
            let share = p.share?;
            Some(ShareStay {
                share: share.id,
                participant: p.id,
                user: p.user_id?,
                audio: share.audio,
                started: share.started,
            })
        })
        .collect();
    // Each share's video track, so a subscription finds its share at once.
    let videos: HashMap<Uuid, Uuid> = r
        .participants
        .values()
        .filter_map(|p| Some((p, p.share?)))
        .flat_map(|(p, share)| {
            p.tracks
                .values()
                .filter(|t| t.kind == Kind::Screen)
                .map(move |t| (t.id, share.id))
        })
        .collect();
    let videos = &videos;
    let views = if videos.is_empty() {
        vec![]
    } else {
        r.participants
            .values()
            .filter(|p| p.monitor.is_none())
            .filter_map(|p| Some((p, p.user_id?)))
            .flat_map(|(p, user)| {
                p.subscriptions.iter().filter_map(move |(mid, track)| {
                    let share = *videos.get(track)?;
                    let key = Sha256::digest(format!("{}:{mid}:{share}", p.id));
                    Some(View {
                        view: Uuid::from_slice(&key[..16]).ok()?,
                        share,
                        user,
                    })
                })
            })
            .collect()
    };
    Activity {
        stays: stays(r),
        shares,
        views,
    }
}

/// Stays, shares and views that started or ended between two states of one room.
pub(super) struct Changes {
    joined: Vec<Stay>,
    left: Vec<Stay>,
    /// The last stay ended: the room's call is over.
    emptied: bool,
    shared: Vec<ShareStay>,
    unshared: Vec<ShareStay>,
    watched: Vec<View>,
    unwatched: Vec<View>,
}
impl Changes {
    pub(super) fn between(before: &Activity, after: &Registry) -> Self {
        let after = activity(after);
        fn missing<T: Copy, K: PartialEq>(
            from: &[T],
            other: &[T],
            key: impl Fn(&T) -> K,
        ) -> Vec<T> {
            from.iter()
                .filter(|s| !other.iter().any(|o| key(o) == key(s)))
                .copied()
                .collect()
        }
        let stay = |s: &Stay| s.participant;
        let share = |s: &ShareStay| s.share;
        let view = |v: &View| v.view;
        Self {
            joined: missing(&after.stays, &before.stays, stay),
            left: missing(&before.stays, &after.stays, stay),
            emptied: !before.stays.is_empty() && after.stays.is_empty(),
            // A share that gained its sound (the Mac adds it after the video)
            // is written again, so its row records the sound.
            shared: missing(&after.shares, &before.shares, share)
                .into_iter()
                .chain(after.shares.iter().copied().filter(|s| {
                    s.audio && before.shares.iter().any(|b| b.share == s.share && !b.audio)
                }))
                .collect(),
            unshared: missing(&before.shares, &after.shares, share),
            watched: missing(&after.views, &before.views, view),
            unwatched: missing(&before.views, &after.views, view),
        }
    }
}

impl AppState {
    /// Called once per committed update, never inside a retryable closure.
    pub(super) fn record_voice(&self, changes: Changes) {
        let (Some(pool), Some(channel)) = (self.database.clone(), self.media_channel.clone())
        else {
            return;
        };
        self.record_screens(&pool, &channel, &changes);
        if changes.joined.is_empty() && changes.left.is_empty() {
            return;
        }
        if changes.emptied {
            let (pool, chat, channel) = (pool.clone(), self.chat.clone(), channel.clone());
            let ended = chrono::Utc::now();
            tokio::spawn(async move {
                if crate::direct::calls::finish(&pool, chat.as_ref(), &channel, ended)
                    .await
                    .is_err()
                {
                    tracing::warn!("call record end deferred to reconciliation");
                }
            });
        }
        let now = Timestamp::now();
        let rows: Vec<_> = changes
            .joined
            .into_iter()
            .map(|s| (s, None))
            .chain(changes.left.into_iter().map(|s| (s, Some(now))))
            .collect();
        tokio::spawn(async move {
            if write(&pool, &channel, &rows).await.is_err() {
                tracing::warn!("voice session write deferred to reconciliation");
            }
        });
    }
}

impl AppState {
    fn record_screens(&self, pool: &PgPool, channel: &str, changes: &Changes) {
        let now = Timestamp::now();
        let shares: Vec<_> = (changes.shared.iter().map(|s| (*s, None)))
            .chain(changes.unshared.iter().map(|s| (*s, Some(now))))
            .collect();
        let views: Vec<_> = (changes.watched.iter().map(|v| (*v, now, None)))
            .chain(changes.unwatched.iter().map(|v| (*v, now, Some(now))))
            .collect();
        if shares.is_empty() && views.is_empty() {
            return;
        }
        let (pool, channel) = (pool.clone(), channel.to_owned());
        tokio::spawn(async move {
            if write_screens(&pool, &channel, &shares, &views)
                .await
                .is_err()
            {
                tracing::warn!("screen share write deferred to reconciliation");
            }
        });
    }
}

/// Upserts shares and views like stays: an end time closes a row, and a row is
/// never reopened. A view whose start was never written starts at its end.
async fn write_screens(
    pool: &PgPool,
    channel: &str,
    shares: &[(ShareStay, Option<Timestamp>)],
    views: &[(View, Timestamp, Option<Timestamp>)],
) -> Result<(), sqlx::Error> {
    let millis = |t: Option<Timestamp>| t.map(Timestamp::millis);
    if !shares.is_empty() {
        sqlx::query(
            "INSERT INTO public.screen_shares (share_id,participant_id,channel_id,user_id,audio,started_at,ended_at)
             SELECT s.id, s.participant, c.id, s.user_id, s.audio, to_timestamp(s.started::float8/1000),
                    CASE WHEN s.ended IS NOT NULL
                         THEN greatest(to_timestamp(s.started::float8/1000), to_timestamp(s.ended::float8/1000)) END
             FROM unnest($2::uuid[], $3::uuid[], $4::int8[], $5::bool[], $6::int8[], $7::int8[])
                  AS s(id, participant, user_id, audio, started, ended)
             JOIN public.channels c ON c.external_id=$1
             ON CONFLICT (share_id) DO UPDATE
             SET audio=screen_shares.audio OR EXCLUDED.audio,
                 ended_at=CASE WHEN EXCLUDED.ended_at IS NOT NULL AND screen_shares.ended_at IS NULL
                               THEN greatest(screen_shares.started_at, EXCLUDED.ended_at)
                               ELSE screen_shares.ended_at END
             WHERE (EXCLUDED.ended_at IS NOT NULL AND screen_shares.ended_at IS NULL)
                OR (EXCLUDED.audio AND NOT screen_shares.audio)",
        )
        .bind(channel)
        .bind(shares.iter().map(|(s, _)| s.share).collect::<Vec<_>>())
        .bind(shares.iter().map(|(s, _)| s.participant).collect::<Vec<_>>())
        .bind(shares.iter().map(|(s, _)| s.user).collect::<Vec<_>>())
        .bind(shares.iter().map(|(s, _)| s.audio).collect::<Vec<_>>())
        .bind(shares.iter().map(|(s, _)| s.started.millis()).collect::<Vec<_>>())
        .bind(shares.iter().map(|(_, e)| millis(*e)).collect::<Vec<_>>())
        .execute(pool)
        .await?;
    }
    if !views.is_empty() {
        sqlx::query(
            "INSERT INTO public.screen_share_views (view_id,share_id,channel_id,user_id,started_at,ended_at)
             SELECT v.id, v.share, c.id, v.user_id, to_timestamp(v.started::float8/1000),
                    CASE WHEN v.ended IS NOT NULL
                         THEN greatest(to_timestamp(v.started::float8/1000), to_timestamp(v.ended::float8/1000)) END
             FROM unnest($2::uuid[], $3::uuid[], $4::int8[], $5::int8[], $6::int8[])
                  AS v(id, share, user_id, started, ended)
             JOIN public.channels c ON c.external_id=$1
             ON CONFLICT (view_id) DO UPDATE
             SET ended_at=greatest(screen_share_views.started_at, EXCLUDED.ended_at)
             WHERE EXCLUDED.ended_at IS NOT NULL AND screen_share_views.ended_at IS NULL",
        )
        .bind(channel)
        .bind(views.iter().map(|(v, _, _)| v.view).collect::<Vec<_>>())
        .bind(views.iter().map(|(v, _, _)| v.share).collect::<Vec<_>>())
        .bind(views.iter().map(|(v, _, _)| v.user).collect::<Vec<_>>())
        .bind(views.iter().map(|(_, s, _)| s.millis()).collect::<Vec<_>>())
        .bind(views.iter().map(|(_, _, e)| millis(*e)).collect::<Vec<_>>())
        .execute(pool)
        .await?;
    }
    Ok(())
}

/// Upserts stays; `Some` left time closes one. A row is never reopened, so a
/// join written after its leave changes nothing.
async fn write(
    pool: &PgPool,
    channel: &str,
    rows: &[(Stay, Option<Timestamp>)],
) -> Result<(), sqlx::Error> {
    let ids: Vec<Uuid> = rows.iter().map(|(s, _)| s.participant).collect();
    let users: Vec<i64> = rows.iter().map(|(s, _)| s.user).collect();
    let joined: Vec<i64> = rows.iter().map(|(s, _)| s.joined.millis()).collect();
    let left: Vec<Option<i64>> = rows.iter().map(|(_, l)| l.map(|l| l.millis())).collect();
    sqlx::query(
        "INSERT INTO public.voice_sessions (participant_id,channel_id,user_id,joined_at,left_at)
         SELECT s.id, c.id, s.user_id, to_timestamp(s.joined::float8/1000),
                CASE WHEN s.left_ms IS NOT NULL
                     THEN greatest(to_timestamp(s.joined::float8/1000), to_timestamp(s.left_ms::float8/1000)) END
         FROM unnest($2::uuid[], $3::int8[], $4::int8[], $5::int8[]) AS s(id, user_id, joined, left_ms)
         JOIN public.channels c ON c.external_id=$1
         ON CONFLICT (participant_id) DO UPDATE
         SET left_at=greatest(voice_sessions.joined_at, EXCLUDED.left_at)
         WHERE EXCLUDED.left_at IS NOT NULL",
    )
    .bind(channel)
    .bind(ids)
    .bind(users)
    .bind(joined)
    .bind(left)
    .execute(pool)
    .await?;
    Ok(())
}

/// Makes `voice_sessions` match the live rooms: records stays whose join write
/// failed and closes open rows whose participant is gone (a process exit ends
/// in-memory calls without a leave). Closed rows end at the pass time. DM call
/// records left open the same way end too.
pub(super) async fn reconcile(state: &AppState, pool: &PgPool) -> Result<(), ()> {
    let cutoff = Timestamp::now() - RECONCILE_MARGIN;
    let mut active = Vec::new();
    let mut live = Vec::new();
    let (mut sharing, mut watching) = (Vec::new(), Vec::new());
    for room in state.media_rooms().await.map_err(|_| ())? {
        let Some(channel) = &room.media_channel else {
            continue;
        };
        // One unreadable room would look empty: close nothing this pass.
        let activity = room.read(|r| Ok(activity(r))).await.map_err(|_| ())?;
        if activity.stays.is_empty() {
            continue;
        }
        let rows: Vec<_> = activity.stays.iter().map(|s| (*s, None)).collect();
        write(pool, channel, &rows).await.map_err(|_| ())?;
        let now = Timestamp::now();
        let shares: Vec<_> = activity.shares.iter().map(|s| (*s, None)).collect();
        let views: Vec<_> = activity.views.iter().map(|v| (*v, now, None)).collect();
        write_screens(pool, channel, &shares, &views)
            .await
            .map_err(|_| ())?;
        active.extend(activity.stays.iter().map(|s| s.participant));
        sharing.extend(activity.shares.iter().map(|s| s.share));
        watching.extend(activity.views.iter().map(|v| v.view));
        live.push(channel.clone());
    }
    for (table, key, ids) in [
        ("screen_shares", "share_id", &sharing),
        ("screen_share_views", "view_id", &watching),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE public.{table} SET ended_at=greatest(started_at, now())
             WHERE ended_at IS NULL AND started_at < to_timestamp($1::float8/1000)
               AND {key} <> ALL($2::uuid[])"
        )))
        .bind(cutoff.millis())
        .bind(ids)
        .execute(pool)
        .await
        .map_err(|_| ())?;
    }
    sqlx::query(
        "UPDATE public.voice_sessions SET left_at=greatest(joined_at, now())
         WHERE left_at IS NULL AND joined_at < to_timestamp($1::float8/1000)
           AND participant_id <> ALL($2::uuid[])",
    )
    .bind(cutoff.millis())
    .bind(active)
    .execute(pool)
    .await
    .map_err(|_| ())?;
    let cutoff = chrono::DateTime::from_timestamp_millis(cutoff.millis()).ok_or(())?;
    crate::direct::calls::reconcile(pool, state.chat.as_ref(), &live, cutoff)
        .await
        .map_err(|_| ())?;
    Ok(())
}

pub(super) fn spawn_reconciler(state: AppState) {
    let Some(pool) = state.database.clone() else {
        return;
    };
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(RECONCILE_INTERVAL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut shutdown = state.shutting_down.subscribe();
        while !*shutdown.borrow() {
            tokio::select! {
                _ = shutdown.changed() => break,
                _ = tick.tick() => {},
            }
            if reconcile(&state, &pool).await.is_err() {
                tracing::warn!("voice session reconciliation failed; retrying next pass");
            }
        }
    });
}
