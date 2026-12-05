//! Takes back phone notifications of deleted messages. Deleting a message
//! writes one row per device its notification reached; this sends each one
//! like a delivery, with the same lease, backoff and provider outcomes.
use super::{Alert, Conversation, Outcome, Platform, Workers, delivery::backoff};
use chrono::{DateTime, TimeDelta, Utc};
use futures_util::{StreamExt, stream};

const BATCH: i64 = 32;
const CONCURRENCY: usize = 8;
/// The original expires from devices and providers a day after it was sent.
const LIFETIME: TimeDelta = TimeDelta::hours(24);

#[derive(sqlx::FromRow)]
struct Claimed {
    id: i64,
    attempts: i16,
    created_at: DateTime<Utc>,
    device_id: i64,
    transport: String,
    address: String,
    web_push_p256dh: Option<String>,
    web_push_auth: Option<String>,
    recipient: String,
    app_id: String,
    device_live: bool,
    kind: String,
    message_id: String,
    channel_id: String,
    channel_name: String,
    space_id: Option<String>,
    space_name: Option<String>,
    sender_id: String,
    sender: String,
    sender_avatar_id: Option<i16>,
    recipient_id: i64,
}

impl Claimed {
    /// The original's title and conversation, so iPhone replaces it in place.
    fn alert(&self) -> Alert {
        let conversation = match (&self.space_id, &self.space_name) {
            (Some(space_id), Some(space_name)) => Conversation::Channel {
                space_id: space_id.clone(),
                channel_id: self.channel_id.clone(),
                title: format!("#{} ({space_name})", self.channel_name),
                recipient_count: 0,
            },
            _ => Conversation::Direct {
                id: self.channel_id.clone(),
            },
        };
        Alert::new(
            &self.kind,
            &self.message_id,
            conversation,
            &self.sender,
            &self.sender_id,
            self.sender_avatar_id,
            "",
        )
        .retraction()
    }
}

pub(super) async fn retract_pending(workers: &Workers) -> Result<bool, ()> {
    let claimed: Vec<Claimed> = sqlx::query_as(
        "WITH due AS (
             SELECT id FROM public.notification_retractions
             WHERE sent_at IS NULL AND abandoned_at IS NULL AND available_at <= now()
               AND (locked_at IS NULL OR locked_at < now() - interval '2 minutes')
             ORDER BY available_at, id LIMIT $1 FOR UPDATE SKIP LOCKED
         ), claimed AS (
             UPDATE public.notification_retractions r SET locked_at=now(), attempts=LEAST(r.attempts+1, 32767)
             FROM due WHERE r.id=due.id
             RETURNING r.id, r.attempts, r.created_at, r.notification_id, r.device_id
         )
         SELECT c.id, c.attempts, c.created_at, c.device_id, dev.transport, dev.address,
                dev.web_push_p256dh, dev.web_push_auth, recipient.external_id AS recipient,
                dev.app_id,
                (dev.revoked_at IS NULL) AS device_live,
                n.kind, m.external_id AS message_id,
                ch.external_id AS channel_id, ch.name AS channel_name,
                s.external_id AS space_id, s.name AS space_name,
                COALESCE(author.external_id, m.payload->'author'->>'id', '') AS sender_id,
                COALESCE(author.display_name, m.payload->'author'->>'name', '') AS sender,
                author.avatar_id AS sender_avatar_id, n.user_id AS recipient_id
         FROM claimed c
         JOIN public.notifications n ON n.id=c.notification_id
         JOIN public.notification_devices dev ON dev.id=c.device_id
         JOIN public.messages m ON m.id=n.message_id
         JOIN public.channels ch ON ch.id=m.channel_id
         LEFT JOIN public.spaces s ON s.id=ch.space_id
         LEFT JOIN public.users author ON author.id=n.actor_id AND author.deleted_at IS NULL
         JOIN public.users recipient ON recipient.id=n.user_id
         ORDER BY c.id",
    )
    .bind(BATCH)
    .fetch_all(&workers.pool)
    .await
    .map_err(|_| ())?;
    if claimed.is_empty() {
        return Ok(false);
    }
    let now = Utc::now();
    let apns_recipients: Vec<i64> = {
        let mut seen = std::collections::HashSet::new();
        claimed
            .iter()
            .filter(|item| {
                item.device_live
                    && now < item.created_at + LIFETIME
                    && matches!(
                        Platform::parse(&item.transport),
                        Some(Platform::Apns | Platform::ApnsSandbox)
                    )
            })
            .filter_map(|item| seen.insert(item.recipient_id).then_some(item.recipient_id))
            .collect()
    };
    let counts: std::collections::HashMap<i64, Option<i64>> = stream::iter(apns_recipients)
        .map(|user_id| async move {
            (
                user_id,
                super::badge::count(&workers.pool, user_id).await.ok(),
            )
        })
        .buffer_unordered(CONCURRENCY)
        .collect()
        .await;
    stream::iter(claimed)
        .for_each_concurrent(CONCURRENCY, |claimed| {
            let badge_count = counts.get(&claimed.recipient_id).copied().flatten();
            async move {
                let outcome = attempt(workers, &claimed, badge_count).await;
                record(workers, &claimed, outcome).await;
            }
        })
        .await;
    Ok(true)
}

async fn attempt(
    workers: &Workers,
    claimed: &Claimed,
    badge_count: Option<i64>,
) -> Result<Outcome, &'static str> {
    if !claimed.device_live {
        return Err("device revoked");
    }
    if Utc::now() >= claimed.created_at + LIFETIME {
        return Err("expired");
    }
    let platform = Platform::parse(&claimed.transport).ok_or("platform unavailable")?;
    let mut alert = claimed.alert();
    if platform == Platform::WebPush {
        // The worker replaces the notification if the browser still shows it.
        let (Some(p256dh), Some(auth)) = (&claimed.web_push_p256dh, &claimed.web_push_auth) else {
            return Err("push keys missing");
        };
        let keys = super::webpush::Keys { p256dh, auth };
        return Ok(workers
            .push
            .send_web(&claimed.address, &keys, &claimed.recipient, &alert)
            .await);
    }
    if matches!(platform, Platform::Apns | Platform::ApnsSandbox) {
        alert.badge_count = badge_count;
    }
    let outcome = workers
        .push
        .send(platform, &claimed.address, &claimed.app_id, &alert)
        .await;
    if outcome == Outcome::Delivered {
        super::badge::given(&workers.pool, claimed.device_id, alert.badge_count).await;
    }
    Ok(outcome)
}

async fn record(workers: &Workers, claimed: &Claimed, result: Result<Outcome, &'static str>) {
    let pool = &workers.pool;
    let error = match result {
        Ok(Outcome::Delivered) => {
            let _ = sqlx::query(
                "UPDATE public.notification_retractions SET sent_at=now(), locked_at=NULL, last_error=NULL WHERE id=$1",
            )
            .bind(claimed.id)
            .execute(pool)
            .await;
            tracing::info!(
                event_name = "push_retracted",
                transport = claimed.transport,
                "push retraction sent"
            );
            return;
        }
        Ok(Outcome::Retry { error, after }) => {
            let wait = backoff(claimed.attempts).max(after.unwrap_or_default());
            let next = Utc::now() + TimeDelta::from_std(wait).unwrap_or(LIFETIME);
            if next < claimed.created_at + LIFETIME {
                let _ = sqlx::query(
                    "UPDATE public.notification_retractions
                     SET locked_at=NULL, available_at=now()+make_interval(secs => $2), last_error=$3
                     WHERE id=$1",
                )
                .bind(claimed.id)
                .bind(wait.as_secs_f64())
                .bind(&error)
                .execute(pool)
                .await;
                return;
            }
            error
        }
        Ok(Outcome::Revoke(error)) => {
            let _ = sqlx::query(
                "UPDATE public.notification_devices SET revoked_at=now(), revoked_reason=$2, updated_at=now()
                 WHERE id=$1 AND revoked_at IS NULL",
            )
            .bind(claimed.device_id)
            .bind(&error)
            .execute(pool)
            .await;
            error
        }
        Ok(Outcome::Abandon(error)) => error,
        Err(reason) => reason.to_owned(),
    };
    let _ = sqlx::query(
        "UPDATE public.notification_retractions SET abandoned_at=now(), locked_at=NULL, last_error=$2 WHERE id=$1",
    )
    .bind(claimed.id)
    .bind(&error)
    .execute(pool)
    .await;
}
