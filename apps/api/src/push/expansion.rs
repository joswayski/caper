//! Outbox expansion: who is notified about one message, and on which devices.
//! The rules are "Who gets a notification" in docs/notifications.md.
use super::{Level, Platform, Workers};
use crate::presence::Presence;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const BATCH: i64 = 16;
/// Presence decides `@here` and the phone hold. After this many failed
/// attempts a job goes out without it rather than never.
const PRESENCE_ATTEMPTS: i16 = 3;
const PRESENCE_CHUNK: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    DirectMessage,
    ChannelMessage,
    MentionUser,
    MentionEveryone,
    /// `@feedback`, for every feedback team member.
    Feedback,
    Invitation,
    DirectRequest,
    VoiceStarted,
}

impl Kind {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::DirectMessage => "direct.message",
            Self::ChannelMessage => "channel.message",
            Self::MentionUser => "mention.user",
            Self::MentionEveryone => "mention.everyone",
            Self::Feedback => "feedback",
            Self::Invitation => "invitation",
            Self::DirectRequest => "direct.request",
            Self::VoiceStarted => "voice.started",
        }
    }
}

/// A recipient's settings for one conversation. For a DM, `channel` is the DM
/// override and the space fields are unset.
#[derive(Clone, Debug, Default)]
pub(super) struct Preferences {
    pub(super) account: Option<Level>,
    pub(super) paused: bool,
    pub(super) channel: Option<Level>,
    pub(super) channel_muted: bool,
    pub(super) space: Option<Level>,
    pub(super) space_muted: bool,
}

/// Resolution steps 1–4: account off or paused, then mutes (which a direct
/// @mention or @feedback ignores), then the first set level of channel, space
/// and account.
pub(super) fn notifies(kind: Kind, preferences: &Preferences) -> bool {
    if preferences.account == Some(Level::Nothing) || preferences.paused {
        return false;
    }
    // Conversation levels/mutes govern messages, not new consent requests.
    if matches!(kind, Kind::Invitation | Kind::DirectRequest) {
        return true;
    }
    if (preferences.channel_muted || preferences.space_muted)
        && !matches!(kind, Kind::MentionUser | Kind::Feedback)
    {
        return false;
    }
    if kind == Kind::DirectMessage {
        return preferences.channel != Some(Level::Nothing);
    }
    let level = preferences
        .channel
        .or(preferences.space)
        .or(preferences.account)
        .unwrap_or(Level::All);
    match kind {
        Kind::ChannelMessage => level == Level::All,
        _ => level != Level::Nothing,
    }
}

#[derive(sqlx::FromRow)]
struct Source {
    channel_id: i64,
    space_id: Option<i64>,
    author: Option<i64>,
    thread_root_id: Option<i64>,
    thread_reply: bool,
    mentions: Option<Value>,
    reply_to_author: Option<String>,
    sendable: bool,
    /// `@feedback`, or a new message in the Caper DM.
    reported: bool,
}

#[derive(sqlx::FromRow)]
struct Candidate {
    id: i64,
    external_id: String,
    /// Joined the channel (always true for DMs). Joining is consent to
    /// receive, so only joined readers hear about ordinary messages.
    joined: bool,
    /// Explicitly following this thread, or participating in it without muting it.
    thread_subscribed: bool,
    /// Explicitly muted this thread.
    thread_muted: bool,
    /// Space custom role external IDs held by this candidate in the message's space.
    role_ids: Vec<String>,
    /// On the feedback team. Visitors (team members who only have feedback
    /// access) hear about @feedback and their own @mentions, both as
    /// `feedback`, and nothing else.
    team: bool,
    visitor: bool,
    /// Blocked the author (still counted in space audience size, never notified).
    blocked: bool,
    account_level: Option<String>,
    paused: bool,
    mobile: String,
    channel_level: Option<String>,
    channel_muted: bool,
    space_level: Option<String>,
    space_muted: bool,
}

impl Candidate {
    fn preferences(&self) -> Preferences {
        let level = |value: &Option<String>| value.as_deref().and_then(Level::parse);
        Preferences {
            account: level(&self.account_level),
            paused: self.paused,
            channel: level(&self.channel_level),
            channel_muted: self.channel_muted,
            space: level(&self.space_level),
            space_muted: self.space_muted,
        }
    }
}

struct Recipient {
    id: i64,
    external_id: String,
    kind: Kind,
    hold: bool,
}

#[derive(Default)]
struct Mentions {
    users: HashSet<String>,
    roles: HashSet<String>,
    everyone: bool,
    here: bool,
}

impl Mentions {
    fn from(value: Option<&Value>) -> Self {
        let mut mentions = Self::default();
        for mention in value.and_then(Value::as_array).into_iter().flatten() {
            match mention["type"].as_str() {
                Some("user") => {
                    if let Some(id) = mention["id"].as_str() {
                        mentions.users.insert(id.to_owned());
                    }
                }
                Some("role") => {
                    if let Some(id) = mention["id"].as_str() {
                        mentions.roles.insert(id.to_owned());
                    }
                }
                Some("everyone") => mentions.everyone = true,
                Some("here") => mentions.here = true,
                _ => {}
            }
        }
        mentions
    }
}

/// Claims due jobs under a lease and expands each. A failed job is released
/// with a backoff; the lease covers a worker that stopped mid-way.
pub(super) async fn expand_pending(workers: &Workers) -> Result<bool, ()> {
    let jobs: Vec<(i64, i64, i16)> = sqlx::query_as(
        "WITH due AS (
             SELECT id FROM public.notification_jobs
             WHERE expanded_at IS NULL AND available_at <= now()
               AND (locked_at IS NULL OR locked_at < now() - interval '2 minutes')
             ORDER BY available_at, id LIMIT $1 FOR UPDATE SKIP LOCKED)
         UPDATE public.notification_jobs j SET locked_at=now(), attempts=LEAST(j.attempts+1, 32767)
         FROM due WHERE j.id=due.id
         RETURNING j.id, j.message_id, j.attempts",
    )
    .bind(BATCH)
    .fetch_all(&workers.pool)
    .await
    .map_err(|_| ())?;
    if jobs.is_empty() {
        return Ok(false);
    }
    use futures_util::{StreamExt, stream};
    stream::iter(jobs)
        .for_each_concurrent(4, |(job, message, attempts)| async move {
            if expand(workers, job, message, attempts).await.is_err() {
                let delay = super::delivery::backoff(attempts);
                let _ = sqlx::query(
                    "UPDATE public.notification_jobs SET locked_at=NULL, available_at=now()+make_interval(secs => $2)
                     WHERE id=$1",
                )
                .bind(job)
                .bind(delay.as_secs_f64())
                .execute(&workers.pool)
                .await;
                tracing::warn!(
                    event_name = "notification_job_retry",
                    attempts,
                    "notification job will retry"
                );
            }
        })
        .await;
    workers.deliveries.notify_one();
    Ok(true)
}

pub(super) async fn expand(
    workers: &Workers,
    job: i64,
    message: i64,
    attempts: i16,
) -> Result<(), ()> {
    let pool = &workers.pool;
    // Edits never enqueue. Guests, demo spaces, deleted conversations and
    // messages older than a day (a stopped worker) notify nobody.
    let source: Option<Source> = sqlx::query_as(
        "SELECT m.channel_id, c.space_id, m.user_id AS author, m.thread_root_id, (m.thread_root_id IS NOT NULL AND NOT m.broadcast) AS thread_reply,
                -- A forward's note shows its mentions but never notifies them.
                CASE WHEN m.forward_source_id IS NULL THEN m.payload->'content'->'mentions' END AS mentions,
                CASE WHEN m.forward_source_id IS NULL THEN m.payload->'replyTo'->'author'->>'id' END AS reply_to_author,
                (c.deleted_at IS NULL AND (c.space_id IS NULL OR (s.deleted_at IS NULL AND NOT s.demo))
                 AND m.deleted_at IS NULL AND m.created_at > now() - interval '24 hours') AS sendable,
                EXISTS(SELECT 1 FROM public.feedback_reports r WHERE r.message_id=m.id) AS reported
         FROM public.messages m
         JOIN public.channels c ON c.id=m.channel_id
         LEFT JOIN public.spaces s ON s.id=c.space_id
         WHERE m.id=$1",
    )
    .bind(message)
    .fetch_optional(pool)
    .await
    .map_err(|_| ())?;
    let presence_required = attempts <= PRESENCE_ATTEMPTS;
    let (source, recipients, held, resolved_audience) = match source {
        Some(source) if source.sendable && source.author.is_some() => {
            let (recipients, held, resolved_audience) =
                resolve(workers, &source, presence_required).await?;
            (Some(source), recipients, held, resolved_audience)
        }
        _ => (None, Vec::new(), Vec::new(), 0),
    };
    let devices = devices(workers, &recipients, presence_required).await?;
    // iPhone titles a channel alert "To you & N others": computed during
    // `resolve()` without a second full-space permission scan. DMs leave it at 0.
    let audience: Option<i64> = match &source {
        Some(source) if !devices.is_empty() => Some(if source.space_id.is_some() {
            resolved_audience
        } else {
            0
        }),
        _ => None,
    };
    let mut tx = pool.begin().await.map_err(|_| ())?;
    if let Some(source) = &source
        && !recipients.is_empty()
    {
        let ids: Vec<i64> = recipients.iter().map(|r| r.id).collect();
        let kinds: Vec<&str> = recipients.iter().map(|r| r.kind.name()).collect();
        // Serialize inserts per recipient before allocating notification IDs.
        // An ID cursor must not skip a lower ID that commits after a higher one.
        // Sorted locks also prevent deadlocks between overlapping fanout jobs.
        sqlx::query("SELECT id FROM public.users WHERE id=ANY($1) ORDER BY id FOR NO KEY UPDATE")
            .bind(&ids)
            .fetch_all(&mut *tx)
            .await
            .map_err(|_| ())?;
        sqlx::query(
            "INSERT INTO public.notifications (user_id,kind,message_id,channel_id,space_id,actor_id,audience)
             SELECT r.user_id, r.kind, $3, $4, $5, $6, $7 FROM UNNEST($1::bigint[], $2::text[]) AS r(user_id, kind)
             ON CONFLICT (message_id,user_id) DO NOTHING",
        )
        .bind(&ids)
        .bind(&kinds)
        .bind(message)
        .bind(source.channel_id)
        .bind(source.space_id)
        .bind(source.author)
        .bind(audience.map(|count| i32::try_from(count).unwrap_or(i32::MAX)))
        .execute(&mut *tx)
        .await
        .map_err(|_| ())?;
        let users: Vec<i64> = devices.iter().map(|d| d.0).collect();
        let device_ids: Vec<i64> = devices.iter().map(|d| d.1).collect();
        let held: Vec<bool> = devices.iter().map(|d| d.2).collect();
        sqlx::query(
            "INSERT INTO public.notification_deliveries (notification_id,device_id,held,available_at)
             SELECT n.id, d.device_id, d.held, now() + CASE WHEN d.held THEN interval '60 seconds' ELSE interval '0' END
             FROM UNNEST($1::bigint[], $2::bigint[], $3::boolean[]) AS d(user_id, device_id, held)
             JOIN public.notifications n ON n.message_id=$4 AND n.user_id=d.user_id
             ON CONFLICT (notification_id,device_id) DO NOTHING",
        )
        .bind(&users)
        .bind(&device_ids)
        .bind(&held)
        .bind(message)
        .execute(&mut *tx)
        .await
        .map_err(|_| ())?;
    }
    sqlx::query(
        "UPDATE public.notification_jobs SET expanded_at=now(), locked_at=NULL WHERE id=$1",
    )
    .bind(job)
    .execute(&mut *tx)
    .await
    .map_err(|_| ())?;
    tx.commit().await.map_err(|_| ())?;
    super::announce(
        workers.chat.as_ref(),
        recipients.iter().map(|r| r.id).collect(),
    );
    super::inbox_changed(workers.chat.as_ref(), held);
    if !recipients.is_empty() {
        tracing::info!(
            event_name = "notifications_created",
            recipients = recipients.len(),
            deliveries = devices.len(),
            "notifications created"
        );
    }
    Ok(())
}

/// Returns who to notify, the readers whose inbox gains the message although
/// their settings hold its alert back (paused, muted, a quieter level), and
/// the audience size.
async fn resolve(
    workers: &Workers,
    source: &Source,
    presence_required: bool,
) -> Result<(Vec<Recipient>, Vec<i64>, i64), ()> {
    // DMs: the other participant of an accepted conversation (not personal
    // notes) unless either blocked the other; in a group, every other member. Feedback team members visit
    // conversations that asked for them; they are also candidates there. Channels: every reader except
    // the author and anyone who blocked them; readers who haven't joined
    // hear only about messages that @mention them by name.
    let mentions = Mentions::from(source.mentions.as_ref());
    let mentioned_roles: Vec<String> = mentions.roles.iter().cloned().collect();
    let candidates: Vec<Candidate> = sqlx::query_as(
        "WITH ch AS MATERIALIZED (
             SELECT c.id, c.space_id, c.private, s.owner_id,
                    COALESCE((SELECT r.permissions FROM public.space_roles r
                              WHERE r.space_id = c.space_id AND r.everyone AND r.deleted_at IS NULL), 33555391::bigint) AS everyone_perms,
                    COALESCE((SELECT max(o.allow) FROM public.channel_overwrites o
                              JOIN public.space_roles r ON r.id = o.role_id AND r.everyone AND r.deleted_at IS NULL
                              WHERE o.channel_id = c.id AND o.deleted_at IS NULL), 0::bigint) AS e_allow,
                    COALESCE((SELECT max(o.deny) FROM public.channel_overwrites o
                              JOIN public.space_roles r ON r.id = o.role_id AND r.everyone AND r.deleted_at IS NULL
                              WHERE o.channel_id = c.id AND o.deleted_at IS NULL), 0::bigint) AS e_deny
             FROM public.channels c
             JOIN public.spaces s ON s.id = c.space_id
             WHERE $2::bigint IS NOT NULL AND c.id = $1
             LIMIT 1
         ), member_roles AS (
             SELECT mr.user_id,
                    COALESCE(bit_or(r.permissions), 0::bigint) AS role_perms,
                    COALESCE(bit_or(CASE WHEN NOT r.everyone THEN o.allow END), 0::bigint) AS ro_allow,
                    COALESCE(bit_or(CASE WHEN NOT r.everyone THEN o.deny END), 0::bigint) AS ro_deny
             FROM ch
             JOIN public.space_member_roles mr ON mr.space_id = ch.space_id AND mr.deleted_at IS NULL
             JOIN public.space_roles r ON r.id = mr.role_id AND r.deleted_at IS NULL
             LEFT JOIN public.channel_overwrites o ON o.channel_id = ch.id AND o.role_id = mr.role_id AND o.deleted_at IS NULL
             GROUP BY mr.user_id
         ), member_ow AS (
             SELECT o.user_id,
                    COALESCE(max(o.allow), 0::bigint) AS allow,
                    COALESCE(max(o.deny), 0::bigint) AS deny
             FROM ch
             JOIN public.channel_overwrites o ON o.channel_id = ch.id AND o.deleted_at IS NULL AND o.user_id IS NOT NULL
             GROUP BY o.user_id
         ), private_grants AS (
             SELECT DISTINCT cm.user_id
             FROM ch
             JOIN public.channel_members cm ON cm.channel_id = ch.id AND cm.deleted_at IS NULL
             WHERE ch.private
         ), thread_authors AS MATERIALIZED (
             SELECT p.user_id
             FROM public.messages p
             WHERE $4::bigint IS NOT NULL AND p.id = $4 AND p.user_id IS NOT NULL
             UNION
             SELECT p.user_id
             FROM public.messages p
             WHERE $4::bigint IS NOT NULL AND p.thread_root_id = $4 AND p.thread_root_id IS NOT NULL AND p.user_id IS NOT NULL
         ), members AS (
             SELECT u.id, true AS joined, false AS blocked FROM public.direct_conversations d
             JOIN public.users u ON u.id = CASE WHEN d.low_user_id=$3 THEN d.high_user_id ELSE d.low_user_id END
             WHERE $2::bigint IS NULL AND d.channel_id=$1 AND d.low_user_id<>d.high_user_id
               AND $3 IN (d.low_user_id,d.high_user_id) AND d.accepted_at IS NOT NULL AND u.deleted_at IS NULL
               AND NOT u.team_account
               AND NOT EXISTS(SELECT 1 FROM public.user_blocks b WHERE b.deleted_at IS NULL
                   AND ((b.blocker_id=u.id AND b.blocked_id=$3) OR (b.blocker_id=$3 AND b.blocked_id=u.id)))
             UNION ALL
             -- The team answering in a DM it visits (the Caper DM, personal
             -- notes, or two people's DM): everyone in it hears, as from a peer.
             SELECT u.id, true AS joined, false AS blocked FROM public.direct_conversations d
             JOIN public.users u ON u.id IN (d.low_user_id,d.high_user_id)
             WHERE $2::bigint IS NULL AND d.channel_id=$1 AND NOT $3 IN (d.low_user_id,d.high_user_id)
               AND d.accepted_at IS NOT NULL AND u.deleted_at IS NULL AND NOT u.team_account
             UNION ALL
             -- Group DMs: every other member, from a member or the team
             -- visiting, unless they blocked the author.
             SELECT u.id, true AS joined, false AS blocked FROM public.direct_group_members gm
             JOIN public.users u ON u.id=gm.user_id
             WHERE $2::bigint IS NULL AND gm.channel_id=$1 AND gm.deleted_at IS NULL
               AND u.id<>$3 AND u.deleted_at IS NULL
               AND (public.direct_group_member($1,$3) OR public.feedback_access($1,$3))
               AND NOT EXISTS(SELECT 1 FROM public.user_blocks b
                   WHERE b.blocker_id=u.id AND b.blocked_id=$3 AND b.deleted_at IS NULL)
             UNION ALL
             SELECT u.id, EXISTS(SELECT 1 FROM public.channel_joins cj
                 WHERE cj.channel_id=ch.id AND cj.user_id=u.id AND cj.deleted_at IS NULL) AS joined,
                 EXISTS(SELECT 1 FROM public.user_blocks b
                     WHERE b.blocker_id=u.id AND b.blocked_id=$3 AND b.deleted_at IS NULL) AS blocked
             FROM ch
             JOIN public.space_members sm ON sm.space_id=ch.space_id AND sm.deleted_at IS NULL
             JOIN public.users u ON u.id=sm.user_id
             LEFT JOIN member_roles mr ON mr.user_id=u.id
             LEFT JOIN member_ow mo ON mo.user_id=u.id
             LEFT JOIN private_grants pg ON pg.user_id=u.id
             WHERE u.deleted_at IS NULL AND u.id<>$3
               AND (ch.owner_id = u.id
                    OR ((ch.everyone_perms | COALESCE(mr.role_perms, 0::bigint)) & 65536::bigint) <> 0
                    OR (((((((ch.everyone_perms | COALESCE(mr.role_perms, 0::bigint))
                              & ~(ch.e_deny | CASE WHEN ch.private THEN 1::bigint ELSE 0::bigint END))
                             | ch.e_allow)
                            & ~COALESCE(mr.ro_deny, 0::bigint))
                           | COALESCE(mr.ro_allow, 0::bigint))
                          & ~COALESCE(mo.deny, 0::bigint))
                         | COALESCE(mo.allow, 0::bigint)
                         | CASE WHEN pg.user_id IS NOT NULL THEN 1::bigint ELSE 0::bigint END) & 1::bigint <> 0)),
         visitors AS (
             SELECT t.user_id AS id, false AS joined, false AS blocked FROM public.feedback_team t
             JOIN public.users u ON u.id=t.user_id
             WHERE t.deleted_at IS NULL AND u.deleted_at IS NULL AND t.user_id<>$3
               AND t.user_id NOT IN (SELECT id FROM members) AND public.feedback_access($1, t.user_id)
               AND NOT EXISTS(SELECT 1 FROM public.user_blocks b
                   WHERE b.blocker_id=u.id AND b.blocked_id=$3 AND b.deleted_at IS NULL)),
         candidates AS (
             SELECT id, joined, false AS visitor, blocked FROM members
             UNION ALL SELECT id, joined, true AS visitor, blocked FROM visitors)
         SELECT u.id, u.external_id, candidates.joined,
                COALESCE($4::bigint IS NOT NULL AND COALESCE(ts.state, 'default') <> 'muted' AND (
                    ts.state = 'following'
                    OR ta.user_id IS NOT NULL
                ), false) AS thread_subscribed,
                COALESCE($4::bigint IS NOT NULL AND ts.state = 'muted', false) AS thread_muted,
                CASE WHEN $2::bigint IS NOT NULL AND cardinality($5::text[]) > 0 THEN ARRAY(
                    SELECT sr.external_id
                    FROM public.space_member_roles smr
                    JOIN public.space_roles sr ON sr.id=smr.role_id
                    WHERE smr.space_id=$2 AND smr.user_id=u.id
                      AND smr.deleted_at IS NULL AND sr.deleted_at IS NULL
                      AND sr.external_id = ANY($5::text[])
                ) ELSE ARRAY[]::text[] END AS role_ids,
                candidates.visitor, candidates.blocked,
                ($6::boolean AND EXISTS(SELECT 1 FROM public.feedback_team t WHERE t.user_id=u.id AND t.deleted_at IS NULL)) AS team,
                ns.default_level AS account_level,
                -- The app-review account's messages reach inboxes but never
                -- alert anyone, as if every reader had Do Not Disturb on.
                (COALESCE(ns.paused_until > now(), false)
                 OR EXISTS(SELECT 1 FROM public.users a WHERE a.id=$3 AND a.review_account)) AS paused,
                COALESCE(ns.mobile, 'whenInactive') AS mobile,
                co.level AS channel_level, COALESCE(co.muted_until > now(), false) AS channel_muted,
                so.level AS space_level, COALESCE(so.muted_until > now(), false) AS space_muted
         FROM candidates JOIN public.users u ON u.id=candidates.id
         LEFT JOIN thread_authors ta ON ta.user_id=u.id
         LEFT JOIN public.thread_subscriptions ts ON ts.thread_root_id=$4 AND ts.user_id=u.id
         LEFT JOIN public.notification_settings ns ON ns.user_id=u.id
         LEFT JOIN public.notification_overrides co ON co.user_id=u.id AND co.channel_id=$1
         LEFT JOIN public.notification_overrides so ON so.user_id=u.id AND so.space_id=$2
         ORDER BY u.id",
    )
    .bind(source.channel_id)
    .bind(source.space_id)
    .bind(source.author)
    .bind(source.thread_root_id)
    .bind(&mentioned_roles)
    .bind(source.reported)
    .fetch_all(&workers.pool)
    .await
    .map_err(|_| ())?;
    let audience = candidates.iter().filter(|c| !c.visitor).count() as i64;
    let mut recipients = Vec::new();
    let mut held = Vec::new();
    let mut here = Vec::new();
    for candidate in candidates {
        if candidate.blocked {
            continue;
        }
        let preferences = candidate.preferences();
        let mentioned_directly = mentions.users.contains(&candidate.external_id)
            || source.reply_to_author.as_deref() == Some(candidate.external_id.as_str());
        let mentioned_for_inbox = mentioned_directly
            || (source.space_id.is_some()
                && (candidate
                    .role_ids
                    .iter()
                    .any(|r| mentions.roles.contains(r))
                    || (candidate.joined
                        && !source.thread_reply
                        && (mentions.everyone || mentions.here))));
        let kind = if source.reported && candidate.team {
            Kind::Feedback
        } else if candidate.visitor {
            // Named where they only visit: still feedback, so it opens there.
            if !mentions.users.contains(&candidate.external_id) {
                continue;
            }
            Kind::Feedback
        } else if source.space_id.is_none() {
            if source.thread_reply && candidate.thread_muted && !mentioned_directly {
                continue;
            }
            Kind::DirectMessage
        } else if mentioned_directly
            || candidate
                .role_ids
                .iter()
                .any(|r| mentions.roles.contains(r))
        {
            Kind::MentionUser
        } else if !candidate.joined {
            continue;
        } else if source.thread_reply {
            if candidate.thread_subscribed {
                Kind::ChannelMessage
            } else {
                continue;
            }
        } else if mentions.everyone {
            Kind::MentionEveryone
        } else if mentions.here && notifies(Kind::MentionEveryone, &preferences) {
            here.push((candidate, preferences, mentioned_for_inbox));
            continue;
        } else {
            Kind::ChannelMessage
        };
        if notifies(kind, &preferences) {
            recipients.push(recipient(candidate, kind));
        } else if in_inbox(kind, mentioned_for_inbox, &preferences) {
            held.push(candidate.id);
        }
    }
    if !here.is_empty() {
        // `@here` reaches readers whose presence is `online`; for everyone
        // else the message is an ordinary channel message.
        let users: Vec<String> = here.iter().map(|(c, _, _)| c.external_id.clone()).collect();
        let online = match online(workers, &users).await {
            Ok(online) => online,
            Err(()) if !presence_required => HashSet::new(),
            Err(()) => return Err(()),
        };
        for (candidate, preferences, mentioned_for_inbox) in here {
            let kind = if online.contains(&candidate.external_id) {
                Kind::MentionEveryone
            } else {
                Kind::ChannelMessage
            };
            if notifies(kind, &preferences) {
                recipients.push(recipient(candidate, kind));
            } else if in_inbox(kind, mentioned_for_inbox, &preferences) {
                held.push(candidate.id);
            }
        }
    }
    Ok((recipients, held, audience))
}

/// Whether the inbox lists a message: a muted conversation lists only
/// mentions (`inbox.sql`, `message_activity`) and feedback items.
fn in_inbox(kind: Kind, mentioned_for_inbox: bool, preferences: &Preferences) -> bool {
    !(preferences.channel_muted || preferences.space_muted)
        || mentioned_for_inbox
        || !matches!(kind, Kind::ChannelMessage | Kind::DirectMessage)
}

fn recipient(candidate: Candidate, kind: Kind) -> Recipient {
    Recipient {
        id: candidate.id,
        external_id: candidate.external_id,
        kind,
        hold: candidate.mobile != "always",
    }
}

async fn presence(workers: &Workers) -> Result<Presence, ()> {
    workers.presence().await.ok_or(())
}

async fn online(workers: &Workers, users: &[String]) -> Result<HashSet<String>, ()> {
    let presence = presence(workers).await?;
    let mut online = HashSet::new();
    for chunk in users.chunks(PRESENCE_CHUNK) {
        for status in presence.statuses(chunk).await.map_err(|_| ())? {
            if status["status"] == "online"
                && let Some(user) = status["userId"].as_str()
            {
                online.insert(user.to_owned());
            }
        }
    }
    Ok(online)
}

/// Session tags and input ages of each user's active gateway connections.
pub(super) async fn active_sessions(
    workers: &Workers,
    users: &[String],
) -> Result<HashMap<String, crate::presence::Sessions>, ()> {
    let presence = presence(workers).await?;
    let mut active = HashMap::new();
    for chunk in users.chunks(PRESENCE_CHUNK) {
        let tags = presence.active_sessions(chunk).await.map_err(|_| ())?;
        active.extend(chunk.iter().cloned().zip(tags));
    }
    Ok(active)
}

/// Session tags of each user's gateway connections with a live lease,
/// idle or not: a browser whose own session has one runs the account feed.
pub(super) async fn connected_sessions(
    workers: &Workers,
    users: &[String],
) -> Result<HashMap<String, crate::presence::Sessions>, ()> {
    let presence = presence(workers).await?;
    let mut connected = HashMap::new();
    for chunk in users.chunks(PRESENCE_CHUNK) {
        let tags = presence.connected_sessions(chunk).await.map_err(|_| ())?;
        connected.extend(chunk.iter().cloned().zip(tags));
    }
    Ok(connected)
}

/// `(user, device, held)` for every active device on a platform that is
/// available now, whose session is still valid. A device is held while its
/// owner (with `mobile = whenInactive`) used a different session more recently
/// than the device's own.
async fn devices(
    workers: &Workers,
    recipients: &[Recipient],
    presence_required: bool,
) -> Result<Vec<(i64, i64, bool)>, ()> {
    if recipients.is_empty() {
        return Ok(Vec::new());
    }
    let platforms: Vec<&str> = workers
        .push
        .platforms()
        .iter()
        .map(|p: &Platform| p.name())
        .collect();
    if platforms.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i64> = recipients.iter().map(|r| r.id).collect();
    let devices: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT d.user_id, d.id, encode(substring(d.account_session_hash FROM 1 FOR 8), 'hex')
         FROM public.notification_devices d
         JOIN public.account_sessions a ON a.token_hash=d.account_session_hash
         WHERE d.user_id=ANY($1) AND d.transport=ANY($2) AND d.revoked_at IS NULL
           AND a.user_id=d.user_id AND a.revoked_at IS NULL AND a.expires_at > now()
         ORDER BY d.id",
    )
    .bind(&ids)
    .bind(&platforms)
    .fetch_all(&workers.pool)
    .await
    .map_err(|_| ())?;
    let device_users: HashSet<i64> = devices.iter().map(|device| device.0).collect();
    let holding: Vec<String> = recipients
        .iter()
        .filter(|r| r.hold && device_users.contains(&r.id))
        .map(|r| r.external_id.clone())
        .collect();
    let active = if holding.is_empty() {
        HashMap::new()
    } else {
        match active_sessions(workers, &holding).await {
            Ok(active) => active,
            Err(()) if !presence_required => HashMap::new(),
            Err(()) => return Err(()),
        }
    };
    let recipients: HashMap<i64, &Recipient> = recipients
        .iter()
        .map(|recipient| (recipient.id, recipient))
        .collect();
    Ok(devices
        .into_iter()
        .map(|(user, device, tag)| {
            let recipient = recipients.get(&user);
            let held = recipient.is_some_and(|r| {
                r.hold
                    && active.get(&r.external_id).is_some_and(|sessions| {
                        crate::presence::used_more_recently_elsewhere(sessions, &tag)
                    })
            });
            (user, device, held)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn levels_mutes_and_mentions_follow_the_resolution_order() {
        let default = Preferences::default();
        assert!(notifies(Kind::ChannelMessage, &default));
        assert!(notifies(Kind::DirectMessage, &default));
        let mentions = Preferences {
            account: Some(Level::Mentions),
            ..Preferences::default()
        };
        assert!(!notifies(Kind::ChannelMessage, &mentions));
        assert!(notifies(Kind::MentionEveryone, &mentions));
        assert!(notifies(Kind::MentionUser, &mentions));
        assert!(
            notifies(Kind::DirectMessage, &mentions),
            "DMs notify under mentions"
        );
        let off = Preferences {
            account: Some(Level::Nothing),
            channel: Some(Level::All),
            ..Preferences::default()
        };
        for kind in [Kind::DirectMessage, Kind::ChannelMessage, Kind::MentionUser] {
            assert!(!notifies(kind, &off), "account off silences {kind:?}");
        }
        let paused = Preferences {
            paused: true,
            ..Preferences::default()
        };
        assert!(!notifies(Kind::MentionUser, &paused));
        // Channel beats space beats account.
        let channel_all = Preferences {
            channel: Some(Level::All),
            space: Some(Level::Nothing),
            ..Preferences::default()
        };
        assert!(notifies(Kind::ChannelMessage, &channel_all));
        let space_mentions = Preferences {
            space: Some(Level::Mentions),
            account: Some(Level::All),
            ..Preferences::default()
        };
        assert!(!notifies(Kind::ChannelMessage, &space_mentions));
        let channel_nothing = Preferences {
            channel: Some(Level::Nothing),
            ..Preferences::default()
        };
        assert!(!notifies(Kind::MentionUser, &channel_nothing));
        assert!(!notifies(Kind::MentionEveryone, &channel_nothing));
        // Mutes silence everything but a direct @mention.
        for muted in [
            Preferences {
                channel_muted: true,
                ..Preferences::default()
            },
            Preferences {
                space_muted: true,
                ..Preferences::default()
            },
        ] {
            assert!(!notifies(Kind::ChannelMessage, &muted));
            assert!(!notifies(Kind::MentionEveryone, &muted));
            assert!(!notifies(Kind::DirectMessage, &muted));
            assert!(notifies(Kind::MentionUser, &muted));
        }
        let dm_off = Preferences {
            channel: Some(Level::Nothing),
            ..Preferences::default()
        };
        assert!(!notifies(Kind::DirectMessage, &dm_off));
    }

    #[test]
    fn muted_conversations_keep_mentions_and_here_in_inbox() {
        let muted = Preferences {
            channel_muted: true,
            ..Preferences::default()
        };
        assert!(!in_inbox(Kind::DirectMessage, false, &muted));
        assert!(in_inbox(Kind::DirectMessage, true, &muted));
        assert!(!in_inbox(Kind::ChannelMessage, false, &muted));
        assert!(in_inbox(Kind::ChannelMessage, true, &muted));
        assert!(in_inbox(
            Kind::ChannelMessage,
            false,
            &Preferences::default()
        ));
    }

    #[test]
    fn reads_user_and_special_mentions() {
        let mentions = Mentions::from(Some(&json!([
            {"type": "user", "id": "abc", "username": "alice"},
            {"type": "here"},
            {"type": "unknown"},
        ])));
        assert!(mentions.users.contains("abc"));
        assert!(mentions.here && !mentions.everyone);
        assert!(Mentions::from(None).users.is_empty());
    }
}
