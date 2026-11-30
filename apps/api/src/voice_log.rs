//! Durable voice history: one `voice_sessions` row per continuous stay in a
//! channel call. Joins and leaves are diffed from every committed room update,
//! so lease expiry, revocation and explicit leaves are all recorded. Writes run
//! outside the room transaction and are idempotent upserts, so they may land
//! in any order; a periodic pass repairs rows a failed write or exited process
//! left behind.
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

/// Stays that started or ended between two states of one room.
pub(super) struct Changes {
    joined: Vec<Stay>,
    left: Vec<Stay>,
    /// The last stay ended: the room's call is over.
    emptied: bool,
}
impl Changes {
    pub(super) fn between(before: &[Stay], after: &Registry) -> Self {
        let after = stays(after);
        let missing = |from: &[Stay], other: &[Stay]| {
            from.iter()
                .filter(|s| !other.iter().any(|o| o.participant == s.participant))
                .copied()
                .collect()
        };
        Self {
            joined: missing(&after, before),
            left: missing(before, &after),
            emptied: !before.is_empty() && after.is_empty(),
        }
    }
}

impl AppState {
    /// Called once per committed update, never inside a retryable closure.
    pub(super) fn record_voice(&self, changes: Changes) {
        if changes.joined.is_empty() && changes.left.is_empty() {
            return;
        }
        let (Some(pool), Some(channel)) = (self.database.clone(), self.media_channel.clone())
        else {
            return;
        };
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
    for room in state.media_rooms().await.map_err(|_| ())? {
        let Some(channel) = &room.media_channel else {
            continue;
        };
        // One unreadable room would look empty: close nothing this pass.
        let stays = room.read(|r| Ok(stays(r))).await.map_err(|_| ())?;
        if stays.is_empty() {
            continue;
        }
        let rows: Vec<_> = stays.iter().map(|s| (*s, None)).collect();
        write(pool, channel, &rows).await.map_err(|_| ())?;
        active.extend(stays.iter().map(|s| s.participant));
        live.push(channel.clone());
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
